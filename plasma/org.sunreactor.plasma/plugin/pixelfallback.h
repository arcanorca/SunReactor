#pragma once

#include <QFont>
#include <QFontMetrics>
#include <QImage>
#include <QLocale>
#include <QPainter>
#include <QRawFont>
#include <QStringList>

#include <algorithm>

/*
 * What the pixel renderers do with a label their own glyphs cannot draw: the
 * whole label goes to one of the open pixel fonts in contents/fonts (subsets
 * made by tools/build_pixel_fonts.py, loaded by engine/Theme.qml), and to the
 * system's font when none of them has every character. Header only, so the
 * glyph tests need no extra source.
 */
namespace PixelFallback {

/*! No art image the pixel renderers make is wider or taller than this. */
constexpr int kMaxArtDimension = 4096;
constexpr int kDesignSize = 8; // of every pixel font here: draw at whole multiples only

/*!
 * `text` without bidi marks and isolates. The glyph tables draw left to right
 * glyph by glyph, so the marks have nothing to do there and no glyph.
 */
inline QString withoutBidiMarks(const QString &text)
{
    QString out;
    out.reserve(text.size());
    for (const QChar c : text) {
        const char16_t u = c.unicode();
        if (u != u'\u200e' && u != u'\u200f' && (u < u'\u2066' || u > u'\u2069')) {
            out.append(c);
        }
    }
    return out;
}

inline QFont pixelFont(const QString &family, int pixelSize)
{
    QFont font(family);
    font.setPixelSize(pixelSize);
    font.setStyleStrategy(static_cast<QFont::StyleStrategy>(QFont::NoAntialias | QFont::NoSubpixelAntialias));
    font.setHintingPreference(QFont::PreferFullHinting);
    font.setKerning(false);
    return font;
}

/*! True when the family is loaded and draws every visible character itself. */
inline bool draws(const QString &family, int pixelSize, const QString &text)
{
    const QRawFont raw = QRawFont::fromFont(pixelFont(family, pixelSize));
    // Without any system font Qt's box engine stands in, nameless and claiming every character.
    if (family.isEmpty() || raw.familyName() != family) {
        return false;
    }
    for (const uint c : text.toUcs4()) {
        if (QChar::isPrint(c) && !QChar::isSpace(c) && !raw.supportsCharacter(c)) {
            return false;
        }
    }
    return true;
}

/*!
 * The pixel font for `text`, Han characters in the shapes of the user's
 * language; empty when none has every character (Arabic, Hebrew and Devanagari
 * have no pixel font that fits an 8 px line), and the system's font draws it.
 */
inline QString familyFor(const QString &text)
{
    const QLocale locale;
    QStringList families{QStringLiteral("SunReactor Pixel SC"), QStringLiteral("SunReactor Pixel TC"),
                         QStringLiteral("SunReactor Pixel JA")};
    if (locale.language() == QLocale::Japanese) {
        families.prepend(families.takeLast());
    } else if (locale.language() == QLocale::Chinese && locale.script() == QLocale::TraditionalHanScript) {
        families.swapItemsAt(0, 1);
    }
    families.append(QStringLiteral("SunReactor Pixel KV"));
    // Cyrillic and Greek: the bundled bitmap font has them whole.
    families.prepend(QStringLiteral("Press Start 2P"));
    for (const QString &family : std::as_const(families)) {
        if (draws(family, kDesignSize, text)) {
            return family;
        }
    }
    return {};
}

/*! One line of `text`, in reading order for its own direction. */
inline QImage draw(const QFont &font, const QString &text, const QColor &color, int maximumWidth)
{
    // Metrics against an image (dpr 1), never against the screen.
    QImage probe(1, 1, QImage::Format_ARGB32_Premultiplied);
    const QFontMetrics metrics(font, &probe);
    const QString shown = maximumWidth > 0 ? metrics.elidedText(text, Qt::ElideRight, maximumWidth) : text;
    QImage image(std::clamp(metrics.horizontalAdvance(shown), 1, kMaxArtDimension),
                 std::clamp(metrics.height(), 1, kMaxArtDimension), QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::transparent);
    QPainter painter(&image);
    painter.setRenderHint(QPainter::Antialiasing, false);
    painter.setRenderHint(QPainter::TextAntialiasing, false);
    painter.setFont(font);
    painter.setPen(color);
    // A right-to-left desktop must not move a left-anchored line off the image.
    painter.setLayoutDirection(shown.isRightToLeft() ? Qt::RightToLeft : Qt::LeftToRight);
    painter.drawText(image.rect(), Qt::AlignLeft | Qt::AlignTop | Qt::AlignAbsolute | Qt::TextDontClip
                                       | Qt::TextSingleLine, shown);
    return image;
}

/*!
 * The rows of `image` that hold ink, and at least the box the skin's own
 * capitals stand in (`capRows` above the baseline): a fallback font's taller
 * line box would push the label off its row. `rise` gets the rows of ink above
 * that box.
 */
inline QImage trimmed(const QImage &image, int baseline, int capRows, int *rise = nullptr)
{
    if (image.isNull()) {
        return image; // out of memory
    }
    int top = std::clamp(baseline - capRows, 0, image.height() - 1);
    int bottom = std::clamp(baseline, top + 1, image.height());
    for (int y = 0; y < image.height(); ++y) {
        for (int x = 0; x < image.width(); ++x) {
            if (qAlpha(image.pixel(x, y)) > 0) {
                top = std::min(top, y);
                bottom = std::max(bottom, y + 1);
                break;
            }
        }
    }
    if (rise) {
        *rise = std::max(0, baseline - capRows - top);
    }
    return image.copy(0, top, image.width(), bottom - top);
}

} // namespace PixelFallback
