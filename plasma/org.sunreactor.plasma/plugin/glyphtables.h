#pragma once

#include <QHash>
#include <QtGlobal>

#include <array>

/*
 * Glyph bitmaps shared by the pixel renderer (PixelGlyphs in pixelart.cpp) and
 * the dot-matrix renderer (DotText in dotmatrix.cpp), so both draw the same
 * letters from one table. A glyph is `rows` rows of `width` columns; bit
 * (width - 1 - x) of bits[y] is the cell at column x, row y. Rows past `rows`
 * are zero. The 8x8 and Chicago faces compose accented Latin letters.
 */
namespace GlyphTables {

constexpr int kMaxRows = 12;
/*! Rows of a mark that stands above a capital. */
constexpr int kMarkRows = 2;

struct Glyph {
    int width = 0;
    int rows = 0;
    std::array<quint16, kMaxRows> bits{};
    /*! Drawn above the glyph's top row, so an accented capital keeps its height. */
    std::array<quint16, kMarkRows> mark{};
};

using Face = QHash<char32_t, Glyph>;

/*! 5x7 proportional: capitals, lower case (x-height 5), digits, punctuation,
 *  Turkish and German letters. Rows 7..8 hold descenders. */
const Face &smallFace();
/*! 3x5 capitals, digits and the few symbols axis labels need. */
const Face &tinyFace();
/*! Chicago-style proportional face (cap 9, x-height 7, descenders to row 11),
 *  the classic Macintosh skin. */
const Face &chicagoFace();
/*! Bold 8x8 monospace ROM face (cap rows 0..6): the Commodore 64 and Amiga skins. */
const Face &rom8Face();
/*! Light 8x8 monospace tile face: the Game Boy skin. */
const Face &tileFace();
/*! Seven-segment cells: bit 0 a (top) .. bit 6 g (middle). */
const QHash<char32_t, quint8> &segFace();
/*! Narrow seven-segment cells (colon and full stop). */
bool isSegNarrow(char32_t c);

} // namespace GlyphTables
