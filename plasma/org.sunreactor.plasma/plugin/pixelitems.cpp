#include "pixelitems.h"
#include "pixelfallback.h"

#include <QFont>
#include <QFontMetrics>
#include <QGuiApplication>
#include <QPainter>
#include <QQuickWindow>
#include <QSGImageNode>
#include <QSGTexture>

#include <algorithm>
#include <cmath>
#include <limits>

// --- PixelGrid ---------------------------------------------------------------

PixelGrid::PixelGrid(QQuickItem *parent)
    : QQuickItem(parent)
{
    updateRatio();
}

int PixelGrid::deviceScale() const
{
    const int preferred = m_preferredScale > 0 ? m_preferredScale : 2;
    if (m_fine) {
        return std::max(1, static_cast<int>(std::lround(preferred * 0.75 * m_dpr)));
    }
    return std::max(2, static_cast<int>(std::lround(preferred * m_dpr)));
}

void PixelGrid::setFine(bool fine)
{
    if (m_fine == fine) {
        return;
    }
    m_fine = fine;
    Q_EMIT gridChanged();
}

bool PixelGrid::harness() const
{
#ifdef SUNREACTOR_ENABLE_HARNESS
    return qEnvironmentVariableIsSet("SUNREACTOR_HARNESS");
#else
    return false;
#endif
}

void PixelGrid::setPreferredScale(int scale)
{
    scale = std::clamp(scale, 0, 6);
    if (m_preferredScale == scale) {
        return;
    }
    m_preferredScale = scale;
    Q_EMIT gridChanged();
}

qreal PixelGrid::snap(qreal logical) const
{
    return std::round(logical * m_dpr) / m_dpr;
}

int PixelGrid::cells(qreal logical) const
{
    const qreal n = std::floor(logical / unit() + 1e-6);
    // Not a number is no cells; the cast is only defined inside int.
    return n > 0.0 ? static_cast<int>(std::min<qreal>(n, std::numeric_limits<int>::max())) : 0;
}

QVariantMap PixelGrid::deviceRect(QQuickItem *item) const
{
    if (!item) {
        return {};
    }
    const QRectF scene = item->mapRectToScene(QRectF(0, 0, item->width(), item->height()));
    // Inward rounding: an edge that falls between device pixels belongs to
    // whichever side the rasteriser picked, so it is not part of the claim.
    const int x0 = static_cast<int>(std::ceil(scene.left() * m_dpr - 1e-6));
    const int y0 = static_cast<int>(std::ceil(scene.top() * m_dpr - 1e-6));
    const int x1 = static_cast<int>(std::floor(scene.right() * m_dpr + 1e-6));
    const int y1 = static_cast<int>(std::floor(scene.bottom() * m_dpr + 1e-6));
    return {{QStringLiteral("x"), x0},
            {QStringLiteral("y"), y0},
            {QStringLiteral("w"), std::max(0, x1 - x0)},
            {QStringLiteral("h"), std::max(0, y1 - y0)}};
}

void PixelGrid::itemChange(ItemChange change, const ItemChangeData &value)
{
    QQuickItem::itemChange(change, value);
    if (change == ItemSceneChange || change == ItemDevicePixelRatioHasChanged) {
        updateRatio();
    }
}

void PixelGrid::updateRatio()
{
    qreal ratio = window() ? window()->effectiveDevicePixelRatio() : qApp->devicePixelRatio();
    if (ratio <= 0.0) {
        ratio = 1.0;
    }
    if (!qFuzzyCompare(ratio, m_dpr)) {
        m_dpr = ratio;
        Q_EMIT gridChanged();
    }
}

// --- PixelRaster -------------------------------------------------------------

PixelRaster::PixelRaster(QQuickItem *parent)
    : QQuickItem(parent)
{
    setFlag(ItemHasContents, true);
}

void PixelRaster::setArtScale(qreal scale)
{
    if (!std::isfinite(scale) || scale <= 0.0 || qFuzzyCompare(scale, m_artScale)) {
        return;
    }
    m_artScale = scale;
    Q_EMIT artScaleChanged();
    invalidate();
}

int PixelRaster::artCells(qreal logical) const
{
    const qreal cells = logical / m_artScale;
    if (!(cells > 0.0)) {
        return 0; // also not a number
    }
    return cells >= kMaxArtDimension ? kMaxArtDimension : static_cast<int>(cells + 1e-6);
}

void PixelRaster::invalidate()
{
    m_imageDirty = true;
    const bool hasGeometry = width() > 0.0 && height() > 0.0;
    if (!isComponentComplete() || !isVisible() || (!hasGeometry && !sizesToContent()) || m_rerenderPending) {
        return;
    }
    m_rerenderPending = true;
    QMetaObject::invokeMethod(this, [this]() {
        m_rerenderPending = false;
        const bool hasGeometry = width() > 0.0 && height() > 0.0;
        if (!isComponentComplete() || !isVisible() || (!hasGeometry && !sizesToContent())) {
            return;
        }
        rerender();
    }, Qt::QueuedConnection);
}

void PixelRaster::componentComplete()
{
    QQuickItem::componentComplete();
    if (isVisible() && (sizesToContent() || (width() > 0.0 && height() > 0.0))) {
        rerender();
    }
}

void PixelRaster::itemChange(ItemChange change, const ItemChangeData &value)
{
    QQuickItem::itemChange(change, value);
    if (change == ItemVisibleHasChanged && value.boolValue && m_imageDirty) {
        invalidate();
    }
}

void PixelRaster::rerender()
{
    if (!m_imageDirty) {
        return;
    }
    m_imageDirty = false;
    const QSize before = m_image.size();
    m_image = render();
    m_textureDirty = true;
    if (sizesToContent()) {
        setImplicitSize(m_image.width() * m_artScale, artHeight() * m_artScale);
    }
    if (m_image.size() != before) {
        Q_EMIT rasterChanged();
    }
    update();
}

void PixelRaster::geometryChange(const QRectF &newGeometry, const QRectF &oldGeometry)
{
    QQuickItem::geometryChange(newGeometry, oldGeometry);
    if (!sizesToContent() && newGeometry.size() != oldGeometry.size()) {
        invalidate();
    }
}

QSGNode *PixelRaster::updatePaintNode(QSGNode *oldNode, UpdatePaintNodeData *)
{
    auto *node = static_cast<QSGImageNode *>(oldNode);
    if (m_image.isNull() || !window()) {
        delete node;
        return nullptr;
    }
    if (!node) {
        node = window()->createImageNode();
        node->setOwnsTexture(true);
        // The whole point: one art pixel becomes a block of identical device
        // pixels, never a blend of neighbours.
        node->setFiltering(QSGTexture::Nearest);
        node->setMipmapFiltering(QSGTexture::None);
        m_textureDirty = true;
    }
    if (m_textureDirty) {
        node->setTexture(window()->createTextureFromImage(m_image));
        m_textureDirty = false;
    }
    node->setSourceRect(QRectF(0, 0, m_image.width(), m_image.height()));
    node->setRect(QRectF(0, -m_rise * m_artScale, m_image.width() * m_artScale, m_image.height() * m_artScale));
    return node;
}

// --- PixelText ---------------------------------------------------------------

PixelText::PixelText(QQuickItem *parent)
    : PixelRaster(parent)
{
}

namespace
{
constexpr qsizetype kMaxPixelTextCodeUnits = 16 * 1024;
constexpr int kMaxPixelTextSize = 512;
constexpr int kMaxPixelTextSpacing = 64;
} // namespace

void PixelText::setText(const QString &text)
{
    const QString bounded = text.size() <= kMaxPixelTextCodeUnits ? text : text.left(kMaxPixelTextCodeUnits);
    if (m_text == bounded) {
        return;
    }
    m_text = bounded;
    Q_EMIT textChanged();
    invalidate();
}

void PixelText::setColor(const QColor &color)
{
    if (m_color == color) {
        return;
    }
    m_color = color;
    Q_EMIT textChanged();
    invalidate();
}

void PixelText::setFontFamily(const QString &family)
{
    if (m_fontFamily == family) {
        return;
    }
    m_fontFamily = family;
    Q_EMIT textChanged();
    invalidate();
}

void PixelText::setPixelSize(int size)
{
    size = std::clamp(size, 1, kMaxPixelTextSize);
    if (m_pixelSize == size) {
        return;
    }
    m_pixelSize = size;
    Q_EMIT textChanged();
    invalidate();
}

void PixelText::setMaximumArtWidth(int width)
{
    width = std::clamp(width, 0, kMaxArtDimension);
    if (m_maximumArtWidth == width) {
        return;
    }
    m_maximumArtWidth = width;
    Q_EMIT textChanged();
    invalidate();
}

void PixelText::setLetterSpacing(int spacing)
{
    spacing = std::clamp(spacing, -kMaxPixelTextSpacing, kMaxPixelTextSpacing);
    if (m_letterSpacing == spacing) {
        return;
    }
    m_letterSpacing = spacing;
    Q_EMIT textChanged();
    invalidate();
}

QImage PixelText::render() const
{
    m_boxHeight = 0;
    m_rise = 0;
    if (m_text.isEmpty()) {
        return {};
    }
    QString family = m_fontFamily;
    int pixelSize = m_pixelSize;
    const bool fallback = !PixelFallback::draws(family, pixelSize, m_text);
    const int box = pixelSize;
    if (fallback) {
        const QString pixel = PixelFallback::familyFor(m_text);
        if (!pixel.isEmpty()) {
            family = pixel;
            pixelSize = PixelFallback::kDesignSize * std::max(1, pixelSize / PixelFallback::kDesignSize);
        } else {
            // The system's font needs a quarter more to be read without smoothing.
            family = QFont().family();
            pixelSize += pixelSize / 4;
        }
    }
    QFont font = PixelFallback::pixelFont(family, pixelSize);
    // Spacing would pull apart the joined letters of a cursive script.
    if (m_letterSpacing != 0 && !m_text.isRightToLeft()) {
        font.setLetterSpacing(QFont::AbsoluteSpacing, m_letterSpacing);
    }
    const QImage image = PixelFallback::draw(font, m_text, m_color, m_maximumArtWidth);
    if (!fallback) {
        return image;
    }
    // The label keeps the box of the skin's own font, on the same baseline.
    m_boxHeight = box;
    return PixelFallback::trimmed(image, QFontMetrics(font).ascent(), box * 7 / 8, &m_rise);
}

// --- PixelDither -------------------------------------------------------------

namespace
{
constexpr int kBayer2[2][2] = {{0, 2}, {3, 1}};
constexpr int kBayer4[4][4] = {{0, 8, 2, 10}, {12, 4, 14, 6}, {3, 11, 1, 9}, {15, 7, 13, 5}};
} // namespace

PixelDither::PixelDither(QQuickItem *parent)
    : PixelRaster(parent)
{
}

void PixelDither::setColors(const QVariantList &colors)
{
    if (m_colors == colors) {
        return;
    }
    m_colors = colors;
    Q_EMIT ditherChanged();
    invalidate();
}

void PixelDither::setLevel(qreal level)
{
    if (qFuzzyCompare(m_level, level)) {
        return;
    }
    m_level = level;
    Q_EMIT ditherChanged();
    invalidate();
}

void PixelDither::setLevelTo(qreal level)
{
    if (qFuzzyCompare(m_levelTo, level)) {
        return;
    }
    m_levelTo = level;
    Q_EMIT ditherChanged();
    invalidate();
}

void PixelDither::setOrientation(Qt::Orientation orientation)
{
    // QML can assign any number to an enum property.
    orientation = orientation == Qt::Vertical ? Qt::Vertical : Qt::Horizontal;
    if (m_orientation == orientation) {
        return;
    }
    m_orientation = orientation;
    Q_EMIT ditherChanged();
    invalidate();
}

void PixelDither::setPattern(const QString &pattern)
{
    if (m_pattern == pattern) {
        return;
    }
    m_pattern = pattern;
    Q_EMIT ditherChanged();
    invalidate();
}

void PixelDither::setPhaseX(int phase)
{
    if (m_phaseX == phase) {
        return;
    }
    m_phaseX = phase;
    Q_EMIT ditherChanged();
    invalidate();
}

void PixelDither::setPhaseY(int phase)
{
    if (m_phaseY == phase) {
        return;
    }
    m_phaseY = phase;
    Q_EMIT ditherChanged();
    invalidate();
}

QRgb PixelDither::pick(qreal level, int x, int y, const QList<QRgb> &ramp) const
{
    const qsizetype n = ramp.size();
    if (n == 1) {
        return ramp.first();
    }
    // Not a number is the bottom of the ramp.
    const qreal v = (level > 0.0 ? std::min(level, 1.0) : 0.0) * static_cast<qreal>(n - 1);
    const int base = static_cast<int>(v);
    if (base >= n - 1) {
        return ramp.last();
    }
    const qreal frac = v - base;
    // Reduced before adding: any int is a valid position and phase.
    const int px = (x % 4 + m_phaseX % 4 + 8) % 4;
    const int py = (y % 4 + m_phaseY % 4 + 8) % 4;
    qreal threshold = 0.5;
    if (m_pattern == QLatin1String("bayer4")) {
        threshold = (kBayer4[py][px] + 0.5) / 16.0;
    } else if (m_pattern == QLatin1String("bayer2")) {
        threshold = (kBayer2[py % 2][px % 2] + 0.5) / 4.0;
    }
    return frac > threshold ? ramp.at(base + 1) : ramp.at(base);
}

QList<QRgb> PixelDither::ramp() const
{
    QList<QRgb> out;
    for (const QVariant &c : m_colors) {
        const QColor colour = c.value<QColor>();
        if (colour.isValid()) {
            out.append(colour.rgba());
        }
    }
    return out;
}

QColor PixelDither::colorAt(qreal level, int x, int y) const
{
    const QList<QRgb> colours = ramp();
    return colours.isEmpty() ? QColor() : QColor::fromRgba(pick(level, x, y, colours));
}

QImage PixelDither::render() const
{
    QList<QRgb> colours = ramp();
    for (QRgb &colour : colours) {
        colour = qPremultiply(colour);
    }
    const int w = artCells(width());
    const int h = artCells(height());
    if (colours.isEmpty() || w <= 0 || h <= 0) {
        return {};
    }
    QImage image(w, h, QImage::Format_ARGB32_Premultiplied);
    if (image.isNull()) {
        return {}; // out of memory
    }
    const bool gradient = m_levelTo >= 0.0;
    for (int y = 0; y < h; ++y) {
        auto *line = reinterpret_cast<QRgb *>(image.scanLine(y));
        for (int x = 0; x < w; ++x) {
            qreal level = m_level;
            if (gradient) {
                const qreal t = m_orientation == Qt::Horizontal ? (w > 1 ? qreal(x) / (w - 1) : 0.0)
                                                                : (h > 1 ? qreal(y) / (h - 1) : 0.0);
                level = m_level + (m_levelTo - m_level) * t;
            }
            line[x] = pick(level, x, y, colours);
        }
    }
    return image;
}
