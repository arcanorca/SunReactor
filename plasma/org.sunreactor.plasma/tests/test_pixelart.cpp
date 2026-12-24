#include <QColor>
#include <QDir>
#include <QFontDatabase>
#include <QImage>
#include <QTest>
#include <QVariantMap>

#include <climits>
#include <ctime>
#include <limits>

#include "glyphtables.h"
#include "pixelart.h"
#include "pixelitems.h"

class TestPixelArt : public QObject
{
    Q_OBJECT

private Q_SLOTS:
    void longElisionIsLinearEnough();
    void aLongWordWrapsInLinearTime();
    void ditherSurvivesHostileInputs();
    void hostileInputsStayBounded();
    void pixelTextOversizedInputsStayBounded();
    void tileLettersHaveThinStrokes();
    void accentedCapitalsKeepTheCapitalBelowTheMark();
    void everyFaceHasTheTurkishLetters();
    void anArtPixelIsAWholeNumberOfScreenPixels();
    void orderedDitherFollowsItsMatrixAndPhase();
    void aGradientRunsAlongItsOrientation();
    void noMoreThanEightLines();
    void aSmallFallbackLabelUsesTheDesignSize();
};

class TestGlyphs : public PixelGlyphs
{
public:
    using PixelGlyphs::PixelGlyphs;

    QImage renderForTest() const
    {
        return render();
    }
};

class TestCurve : public PixelCurve
{
public:
    using PixelCurve::PixelCurve;

    QImage renderForTest() const
    {
        return render();
    }
};

class TestDither : public PixelDither
{
public:
    using PixelDither::PixelDither;

    QImage renderForTest() const
    {
        return render();
    }
};

class TestText : public PixelText
{
public:
    QImage renderForTest() const
    {
        return render();
    }
};

class TestSprite : public PixelSprite
{
public:
    using PixelSprite::PixelSprite;

    QImage renderForTest() const
    {
        return render();
    }
};

void TestPixelArt::longElisionIsLinearEnough()
{
    TestGlyphs glyphs;
    glyphs.setMaximumArtWidth(64);
    glyphs.setText(QString(60000, QLatin1Char('A')));

    // CPU time, not wall time: a busy machine must not fail this.
    const std::clock_t start = std::clock();
    const QImage image = glyphs.renderForTest();
    const double ms = 1000.0 * double(std::clock() - start) / CLOCKS_PER_SEC;

    QVERIFY(!image.isNull());
    QVERIFY(image.width() <= 64);
    QVERIFY2(ms < 50, qPrintable(QStringLiteral("layout took %1 ms").arg(ms)));
}

void TestPixelArt::aLongWordWrapsInLinearTime()
{
    TestGlyphs glyphs;
    glyphs.setMaximumArtWidth(64);
    glyphs.setMaximumLines(8);
    glyphs.setText(QString(16000, QLatin1Char('A')));

    const std::clock_t start = std::clock();
    const QImage image = glyphs.renderForTest();
    const double ms = 1000.0 * double(std::clock() - start) / CLOCKS_PER_SEC;

    QCOMPARE(glyphs.lineCount(), 8);
    QVERIFY(glyphs.elided());
    QVERIFY(image.width() <= 64);
    // Quadratic took minutes here; the margin is for sanitiser builds.
    QVERIFY2(ms < 1000, qPrintable(QStringLiteral("layout took %1 ms").arg(ms)));
}

void TestPixelArt::ditherSurvivesHostileInputs()
{
    const qreal nan = std::numeric_limits<qreal>::quiet_NaN();
    TestDither dither;
    dither.setColors({QVariant(), QColor(Qt::black), QColor(Qt::white)});

    dither.setWidth(1e9);
    dither.setHeight(4);
    QCOMPARE(dither.renderForTest().size(), QSize(4096, 4));

    // colorAt and the image come from the same ramp: the invalid entry is skipped.
    dither.setWidth(4);
    dither.setPhaseX(INT_MAX);
    dither.setPhaseY(INT_MIN);
    const QImage image = dither.renderForTest();
    for (int y = 0; y < 4; ++y) {
        for (int x = 0; x < 4; ++x) {
            QCOMPARE(image.pixelColor(x, y), dither.colorAt(0.5, x, y));
        }
    }
    QVERIFY(dither.colorAt(0.5, INT_MAX, INT_MIN).isValid());

    PixelGrid grid;
    QCOMPARE(grid.cells(nan), 0);
    QCOMPARE(grid.cells(-1e300), 0);
    QCOMPARE(grid.cells(1e300), INT_MAX);

    // Not a number is the bottom of the ramp.
    dither.setLevel(nan);
    QCOMPARE(dither.renderForTest().pixelColor(3, 3), QColor(Qt::black));
    QCOMPARE(dither.colorAt(nan, 0, 0), QColor(Qt::black));
    dither.setLevel(0.0);
    dither.setLevelTo(std::numeric_limits<qreal>::infinity());
    QCOMPARE(dither.renderForTest().pixelColor(0, 0), QColor(Qt::black));
}

void TestPixelArt::hostileInputsStayBounded()
{
    TestGlyphs glyphs;
    glyphs.setText(QString(100000, QLatin1Char('A')));
    glyphs.setMaximumArtWidth(INT_MAX);
    glyphs.setPitch(INT_MAX);
    glyphs.setSegmentLength(INT_MAX);
    glyphs.setSegmentWidth(INT_MAX);
    const QImage glyphImage = glyphs.renderForTest();
    QVERIFY(glyphImage.width() <= 4096);
    QVERIFY(glyphImage.height() <= 4096);

    TestCurve curve;
    curve.setWidth(1000000000.0);
    curve.setHeight(3.0);
    curve.setArtScale(std::numeric_limits<qreal>::quiet_NaN());
    curve.setSamples({QVariantMap{{QStringLiteral("t"), 1.0}, {QStringLiteral("pct"), 50.0}},
                      QVariantMap{{QStringLiteral("t"), std::numeric_limits<qreal>::infinity()},
                                  {QStringLiteral("pct"), 20.0}}});
    const QImage curveImage = curve.renderForTest();
    QVERIFY(curveImage.width() <= 4096);
    QVERIFY(curveImage.height() <= 4096);
    curve.setWidth(3.0);
    curve.setHeight(1000000000.0);
    const QImage curveImageTall = curve.renderForTest();
    QVERIFY(curveImageTall.width() <= 4096);
    QVERIFY(curveImageTall.height() <= 4096);

    TestSprite sprite;
    sprite.setFrame(INT_MAX);
    sprite.setFrameWidth(INT_MAX);
    sprite.setFrameHeight(INT_MAX);
    sprite.setColors(QVariantList(10000, QColor(Qt::white)));
    QVERIFY(sprite.renderForTest().isNull());

    quint32 state = 0x9e3779b9u;
    const auto next = [&state]() {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        return state;
    };
    for (int i = 0; i < 32; ++i) {
        glyphs.setMaximumArtWidth(static_cast<int>(next()));
        glyphs.setMaximumLines(static_cast<int>(next()));
        glyphs.setText(QString(static_cast<int>(next() % 512), QLatin1Char('Z')));
        const QImage image = glyphs.renderForTest();
        QVERIFY(image.width() <= 4096);
        QVERIFY(image.height() <= 4096);

        QVariantList samples;
        for (int j = 0; j < 16; ++j) {
            samples.append(QVariantMap{{QStringLiteral("t"), static_cast<double>(j + 1)},
                                       {QStringLiteral("pct"), static_cast<double>(next() % 101)}});
        }
        curve.setSamples(samples);
        curve.setWidth(static_cast<qreal>(next() % 1024));
        curve.setHeight(static_cast<qreal>(next() % 1024));
        const QImage image2 = curve.renderForTest();
        QVERIFY(image2.width() <= 4096);
        QVERIFY(image2.height() <= 4096);
    }
}

namespace {
class TestPixelText : public PixelText
{
public:
    using PixelText::PixelText;
    QImage renderForTest() const { return render(); }
};
} // namespace

void TestPixelArt::pixelTextOversizedInputsStayBounded()
{
    TestPixelText item;
    item.setText(QString(100000, QLatin1Char('X')));
    QCOMPARE(item.text().size(), 16 * 1024);

    item.setPixelSize(99999);
    QCOMPARE(item.pixelSize(), 512);
    item.setPixelSize(-10);
    QCOMPARE(item.pixelSize(), 1);
    item.setPixelSize(512);

    item.setMaximumArtWidth(99999);
    QCOMPARE(item.maximumArtWidth(), 4096);

    const QImage image = item.renderForTest();
    QVERIFY(!image.isNull());
    QVERIFY(image.width() >= 1 && image.width() <= 4096);
    QVERIFY(image.height() >= 1 && image.height() <= 4096);

    // Without maximumArtWidth elision, rendered surface width must still be capped at 4096.
    item.setMaximumArtWidth(0);
    const QImage unelided = item.renderForTest();
    QVERIFY(!unelided.isNull());
    QVERIFY(unelided.width() >= 1 && unelided.width() <= 4096);
    QVERIFY(unelided.height() >= 1 && unelided.height() <= 4096);
}

/*! The Game Boy face is light: a 2 x 2 lit block reads as a bold letter. */
void TestPixelArt::everyFaceHasTheTurkishLetters()
{
    PixelGlyphs glyphs;
    for (const char *face : {"small", "tiny", "chicago", "rom8", "tile"}) {
        for (const QChar letter : QString::fromUtf8("çÇğĞıİöÖşŞüÜ")) {
            // The tiny face draws capitals only.
            const bool tinyLower = QLatin1String(face) == QLatin1String("tiny") && letter.isLower();
            QVERIFY2(tinyLower || glyphs.covers(QString(letter), QString::fromLatin1(face)),
                     qPrintable(QString::fromLatin1(face) + u' ' + letter));
        }
    }
}

/*! A capital with a mark keeps its height, or İ reads as i. */
void TestPixelArt::accentedCapitalsKeepTheCapitalBelowTheMark()
{
    for (const GlyphTables::Face *face : {&GlyphTables::smallFace(), &GlyphTables::tinyFace(), &GlyphTables::chicagoFace(),
                                          &GlyphTables::rom8Face(), &GlyphTables::tileFace()}) {
        for (const auto &[accented, plain] : {std::pair{U'\u0130', U'I'}, std::pair{U'\u00d6', U'O'},
                                              std::pair{U'\u00dc', U'U'}, std::pair{U'\u011e', U'G'}}) {
            const GlyphTables::Glyph glyph = face->value(accented);
            QVERIFY(glyph.bits == face->value(plain).bits);
            QVERIFY(glyph.mark[0] != 0);
        }
    }
    QVERIFY(GlyphTables::chicagoFace().value(U'I').bits != GlyphTables::chicagoFace().value(U'l').bits);
}

void TestPixelArt::tileLettersHaveThinStrokes()
{
    const GlyphTables::Face &face = GlyphTables::tileFace();
    const QString letters = QStringLiteral("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789");
    for (const QChar c : letters) {
        const GlyphTables::Glyph glyph = face.value(char32_t(c.unicode()));
        QVERIFY2(glyph.rows > 0, qPrintable(QString(c)));
        for (int y = 0; y + 1 < glyph.rows; ++y) {
            const uint both = glyph.bits[size_t(y)] & glyph.bits[size_t(y + 1)];
            QVERIFY2((both & (both >> 1)) == 0, qPrintable(QStringLiteral("%1 is bold at row %2").arg(c).arg(y)));
        }
    }
}

void TestPixelArt::anArtPixelIsAWholeNumberOfScreenPixels()
{
    PixelGrid grid; // no window: one screen pixel per logical one
    grid.setPreferredScale(1);
    QCOMPARE(grid.deviceScale(), 2); // never finer than two on a handheld grid
    grid.setPreferredScale(4);
    QCOMPARE(grid.deviceScale(), 4);
    grid.setFine(true);
    QCOMPARE(grid.deviceScale(), 3); // a desktop grid is three quarters as coarse
}

void TestPixelArt::orderedDitherFollowsItsMatrixAndPhase()
{
    PixelDither dither;
    dither.setColors({QColor(Qt::black), QColor(Qt::white)});
    // The lowest cell of the 4x4 matrix sits half a step above nothing.
    QCOMPARE(dither.colorAt(0.02, 0, 0), QColor(Qt::black));
    QCOMPARE(dither.colorAt(0.05, 0, 0), QColor(Qt::white));
    QCOMPARE(dither.colorAt(0.5, 0, 0), QColor(Qt::white));
    dither.setPhaseX(1);
    QCOMPARE(dither.colorAt(0.5, 0, 0), QColor(Qt::black));
}

void TestPixelArt::aGradientRunsAlongItsOrientation()
{
    TestDither dither;
    dither.setColors({QColor(Qt::black), QColor(Qt::white)});
    dither.setLevel(0.0);
    dither.setLevelTo(1.0);
    dither.setWidth(16);
    dither.setHeight(16);
    for (const Qt::Orientation orientation : {Qt::Horizontal, Qt::Vertical}) {
        dither.setOrientation(orientation);
        const QImage image = dither.renderForTest();
        const int end = image.width() - 1;
        for (int across = 0; across <= end; ++across) {
            const bool across_x = orientation == Qt::Vertical;
            QCOMPARE(image.pixelColor(across_x ? across : 0, across_x ? 0 : across), QColor(Qt::black));
            QCOMPARE(image.pixelColor(across_x ? across : end, across_x ? end : across), QColor(Qt::white));
        }
    }
}

void TestPixelArt::noMoreThanEightLines()
{
    TestGlyphs glyphs;
    glyphs.setMaximumArtWidth(16);
    glyphs.setMaximumLines(64);
    glyphs.setText(QString(400, QLatin1Char('A')));
    QVERIFY(!glyphs.renderForTest().isNull());
    QCOMPARE(glyphs.lineCount(), 8);
}

void TestPixelArt::aSmallFallbackLabelUsesTheDesignSize()
{
    const QDir fonts(QStringLiteral(FONTS_DIR));
    for (const QString &name : fonts.entryList({QStringLiteral("pixel-*")})) {
        QVERIFY(QFontDatabase::addApplicationFont(fonts.filePath(name)) >= 0);
    }
    const auto width = [](int pixelSize) {
        TestText text;
        text.setPixelSize(pixelSize);
        text.setText(QString::fromUtf8("亮度"));
        return text.renderForTest().width();
    };
    // Below its design size a pixel font is not shrunk (or swapped for another).
    QCOMPARE(width(6), width(8));
}

QTEST_MAIN(TestPixelArt)
#include "test_pixelart.moc"
