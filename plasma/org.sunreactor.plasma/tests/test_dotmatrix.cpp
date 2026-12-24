// Dot-matrix text: glyph coverage, pitch snapping and the cell map. No window
// is created; the scene graph is only exercised by the headless gallery.

#include "dotmatrix.h"
#include "pixelfallback.h"

#include <QDir>
#include <QFontDatabase>
#include <QSet>
#include <QSGGeometryNode>
#include <QTest>

#include <algorithm>
#include <memory>
#include <QVariantMap>

#include <climits>
#include <limits>

class TestDotMatrix : public QObject
{
    Q_OBJECT

private Q_SLOTS:
    void smallFaceCoversTheReadout();
    void tinyFaceUppercasesAndCoversDigits();
    void pitchSnapsToWholeDevicePixels();
    void theSmallestDotIsStillAPixel();
    void capitalIMapsToItsGlyph();
    void descendersAddRows();
    void accentIndexMarksOneCharacter();
    void otherScriptsAreDrawnWholeFromAPixelFont();
    void bidiMarksNeitherShowNorSwitchFonts();
    void aMarkStandsAboveTheBox();
    void aLongFontLabelEndsInAnEllipsis();
    void descentRowsIsCurrentWhenTheTextSaysItChanged();
    void hostileInputsStayBounded();
};

void TestDotMatrix::smallFaceCoversTheReadout()
{
    DotText text;
    QVERIFY(text.covers(QStringLiteral("0123456789")));
    QVERIFY(text.covers(QStringLiteral("ABCDEFGHIJKLMNOPQRSTUVWXYZ")));
    QVERIFY(text.covers(QStringLiteral("abcdefghijklmnopqrstuvwxyz")));
    QVERIFY(text.covers(QStringLiteral(".,:;!?-+/()%'\"<>=_*&@|~^$#[]")));
    QVERIFY(text.covers(QString::fromUtf8("NEXT 16:20 -> 23% · 15°")));
    QVERIFY(text.covers(QString::fromUtf8("ÇĞİÖŞÜçğıöşüÄäÖöÜüßéÉ")));
    QVERIFY(!text.covers(QString::fromUtf8("€")));
}

void TestDotMatrix::tinyFaceUppercasesAndCoversDigits()
{
    DotText text;
    text.setFace(QStringLiteral("tiny"));
    QVERIFY(text.covers(QStringLiteral("0123456789 ABC:.%-")));
    QVERIFY(text.covers(QStringLiteral("abc")));
    QVERIFY(text.covers(QString::fromUtf8("şğ")));
    QVERIFY(!text.covers(QStringLiteral("@")));
    QCOMPARE(text.rowsPerGlyph(), 5);
}

void TestDotMatrix::pitchSnapsToWholeDevicePixels()
{
    QCOMPARE(DotField::devicePitch(6.0, 1.0), 6);
    QCOMPARE(DotField::devicePitch(6.0, 1.35), 8);
    QCOMPARE(DotField::devicePitch(6.0, 2.0), 12);
    QCOMPARE(DotField::devicePitch(4.0, 1.35), 5);
    QCOMPARE(DotField::devicePitch(1.0, 1.0), 3);
    QCOMPARE(DotField::devicePitch(3.9, 1.0), 4); // to the nearest, not down
}

namespace
{
class TestField : public DotField
{
public:
    QSGNode *paintForTest()
    {
        return updatePaintNode(nullptr, nullptr);
    }
};
}

void TestDotMatrix::theSmallestDotIsStillAPixel()
{
    TestField field;
    field.setCols(1);
    field.setRows(1);
    field.setPitch(3.0);
    field.setDotScale(0.1);
    field.fill(DotField::Lit);
    const std::unique_ptr<QSGNode> node(field.paintForTest());
    QVERIFY(node);
    const QSGGeometry *geometry = static_cast<QSGGeometryNode *>(node.get())->geometry();
    const auto *vertices = geometry->vertexDataAsColoredPoint2D();
    const auto [left, right] = std::minmax_element(vertices, vertices + geometry->vertexCount(),
                                                   [](const auto &a, const auto &b) { return a.x < b.x; });
    // One device pixel of dot, and one of faded edge around it.
    QCOMPARE(qRound((right->x - left->x) * 10), 20);
}

void TestDotMatrix::capitalIMapsToItsGlyph()
{
    DotText text;
    text.setText(QStringLiteral("I"));
    // 'I' is "###|.#.|.#.|.#.|.#.|.#.|###": three columns, seven rows.
    QCOMPARE(text.cols(), 3);
    QCOMPARE(text.rows(), 7);
    QCOMPARE(text.cell(0, 0), static_cast<int>(DotField::Lit));
    QCOMPARE(text.cell(1, 0), static_cast<int>(DotField::Lit));
    QCOMPARE(text.cell(0, 1), static_cast<int>(DotField::Off));
    QCOMPARE(text.cell(1, 1), static_cast<int>(DotField::Lit));
    QCOMPARE(text.cell(0, 6), static_cast<int>(DotField::Lit));

    text.setSize(2);
    QCOMPARE(text.cols(), 6);
    QCOMPARE(text.rows(), 14);
    QCOMPARE(text.cell(5, 13), static_cast<int>(DotField::Lit));
}

void TestDotMatrix::descendersAddRows()
{
    DotText text;
    text.setText(QStringLiteral("g"));
    QCOMPARE(text.descentRows(), 2);
    QCOMPARE(text.rows(), 9);

    text.setText(QStringLiteral("A"));
    QCOMPARE(text.descentRows(), 0);
    QCOMPARE(text.rows(), 7);
}

void TestDotMatrix::accentIndexMarksOneCharacter()
{
    DotText text;
    text.setText(QStringLiteral("AB"));
    text.setAccentIndex(1);
    // 'A' occupies columns 0..4, one spacing column, then 'B' from column 6.
    QCOMPARE(text.cell(1, 0), static_cast<int>(DotField::Lit));
    QCOMPARE(text.cell(6, 0), static_cast<int>(DotField::Accent));
    QCOMPARE(text.cell(7, 0), static_cast<int>(DotField::Accent));
    QCOMPARE(text.cell(5, 0), static_cast<int>(DotField::Blank));
}

static void loadPixelFonts()
{
    const QDir fonts(QStringLiteral(FONTS_DIR));
    for (const QString &name : fonts.entryList({QStringLiteral("pixel-*"), QStringLiteral("PressStart*")})) {
        QVERIFY(QFontDatabase::addApplicationFont(fonts.filePath(name)) >= 0);
    }
}

void TestDotMatrix::aLongFontLabelEndsInAnEllipsis()
{
    loadPixelFonts();
    const QString character = QString::fromUtf8("亮");
    for (const int size : {1, 4}) {
        DotText one;
        one.setSize(size);
        one.setText(character);
        DotText text;
        text.setSize(size);
        text.setText(character.repeated(300));
        QVERIFY(text.cols() > 0 && text.cols() <= 512);
        // Cut by the column bound, not by the cell bound: the bottom is whole.
        QCOMPARE(text.rows(), one.rows());

        // The label ends in the dots of an ellipsis, not in half a letter.
        int right = -1;
        for (int row = 0; row < text.rows(); ++row) {
            for (int col = text.cols() - 1; col > right; --col) {
                if (text.cell(col, row) == DotField::Lit) {
                    right = col;
                    break;
                }
            }
        }
        QSet<int> rows;
        for (int row = 0; row < text.rows(); ++row) {
            for (int col = right - 6 * size; col <= right; ++col) {
                if (text.cell(col, row) == DotField::Lit) {
                    rows.insert(row);
                }
            }
        }
        QVERIFY2(!rows.isEmpty() && rows.size() <= 2 * size, qPrintable(QString::number(rows.size())));
    }
}

void TestDotMatrix::descentRowsIsCurrentWhenTheTextSaysItChanged()
{
    DotText text;
    int seen = -1;
    connect(&text, &DotText::textChanged, this, [&]() { seen = text.descentRows(); });
    text.setText(QStringLiteral("g"));
    QCOMPARE(seen, 2);
    text.setSize(2);
    QCOMPARE(seen, 4);
    text.setText(QStringLiteral("A"));
    QCOMPARE(seen, 0);
}

void TestDotMatrix::otherScriptsAreDrawnWholeFromAPixelFont()
{
    loadPixelFonts();
    // Russian, Japanese, Korean, Chinese: "brightness".
    for (const char *word : {"Яркость", "明るさ", "밝기", "亮度"}) {
        const QString string = QString::fromUtf8(word);
        QVERIFY2(!PixelFallback::familyFor(string).isEmpty(), word);

        DotText text;
        text.setText(string);
        int lit = 0;
        for (int row = 0; row < text.rows(); ++row) {
            for (int col = 0; col < text.cols(); ++col) {
                lit += text.cell(col, row) == DotField::Lit;
            }
        }
        QVERIFY2(lit > 8, word);
        QCOMPARE(text.rows(), text.rowsPerGlyph() + text.descentRows());
    }
}

void TestDotMatrix::bidiMarksNeitherShowNorSwitchFonts()
{
    DotText plain;
    plain.setText(QStringLiteral("15%"));
    DotText marked;
    marked.setText(QString::fromUtf8("\u206615%\u2069"));
    QVERIFY(marked.covers(marked.text()));
    QCOMPARE(marked.cols(), plain.cols());
}

void TestDotMatrix::aMarkStandsAboveTheBox()
{
    DotText plain;
    plain.setText(QStringLiteral("I"));
    DotText dotted;
    dotted.setText(QString::fromUtf8("\u0130"));
    QCOMPARE(dotted.rows(), plain.rows() + 2);
    QCOMPARE(dotted.implicitHeight(), plain.implicitHeight());
}

void TestDotMatrix::hostileInputsStayBounded()
{
    // A failed image allocation: no rows to trim, and no empty range to clamp to.
    QVERIFY(PixelFallback::trimmed(QImage(), 6, 7).isNull());

    DotField field;
    field.setCols(INT_MAX);
    field.setRows(INT_MAX);
    QVERIFY(field.cols() <= 512);
    QVERIFY(field.rows() <= 512);
    QVERIFY(static_cast<qint64>(field.cols()) * field.rows() <= 16 * 1024);
    QCOMPARE(DotField::devicePitch(std::numeric_limits<qreal>::quiet_NaN(), 1.0), 3);
    QCOMPARE(DotField::devicePitch(std::numeric_limits<qreal>::infinity(), 1.0), 3);

    DotText text;
    text.setText(QString(100000, QLatin1Char('A')));
    QVERIFY(text.cols() <= 512);
    QVERIFY(text.rows() <= 512);
    QVERIFY(text.covers(QString(100000, QLatin1Char('A'))) == false);

    DotCurve curve;
    QVariantList samples;
    for (int i = 0; i < 10000; ++i) {
        samples.append(QVariantMap{{QStringLiteral("t"), static_cast<double>(i + 1)},
                                   {QStringLiteral("pct"), static_cast<double>(i % 101)}});
    }
    samples.append(QVariantMap{{QStringLiteral("t"), std::numeric_limits<qreal>::quiet_NaN()},
                               {QStringLiteral("pct"), 50.0}});
    curve.setSamples(samples);
    curve.setT0(std::numeric_limits<qreal>::infinity());
    curve.setT1(std::numeric_limits<qreal>::quiet_NaN());
    curve.setNowT(std::numeric_limits<qreal>::quiet_NaN());
    curve.setMaxPct(std::numeric_limits<qreal>::infinity());
    QVERIFY(curve.cols() <= 512);
    QVERIFY(curve.rows() <= 512);

    DotRing ring;
    ring.setDiameter(INT_MAX);
    ring.setDots(INT_MAX);
    ring.setValue(std::numeric_limits<qreal>::quiet_NaN());
    QVERIFY(ring.cols() <= 64);
    QVERIFY(ring.rows() <= 64);

    DotBar bar;
    bar.setValue(std::numeric_limits<qreal>::infinity());
    QVERIFY(bar.cols() <= 512);

    DotIcon icon;
    icon.setCondition(QString(100000, QLatin1Char('x')));
    QVERIFY(icon.cols() == 12);
    QVERIFY(icon.rows() == 12);

    quint32 state = 0x243f6a88u;
    const auto next = [&state]() {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        return state;
    };
    for (int i = 0; i < 256; ++i) {
        field.setCols(static_cast<int>(next()));
        field.setRows(static_cast<int>(next()));
        field.setPitch(static_cast<qreal>(next()) / 1000.0);
        field.setDotScale(static_cast<qreal>(next()) / 1000.0);
        QVERIFY(static_cast<qint64>(field.cols()) * field.rows() <= 16 * 1024);
    }
}

QTEST_MAIN(TestDotMatrix)
#include "test_dotmatrix.moc"
