/*
 * Text inside a PixelSurface (art pixels). Uses a built-in glyph face when it
 * can show every character, otherwise the theme's bitmap font through
 * BitmapText - so a script the face lacks still renders crisply, just wider.
 * `pitch` 2 is the display size.
 */

pragma ComponentBehavior: Bound

import QtQuick
import org.sunreactor.plasma

import "../../engine"

Item {
    id: root

    required property Theme theme
    required property PixelStyle style
    property string text: ""
    property color color: style.ink
    property string face: style.face
    property bool capitals: style.capitals
    property int pitch: 1
    /*! Elide (one line) / wrap width (maximumLines > 1) in art px; 0 = none. */
    property int maximumArtWidth: 0
    property int maximumLines: 1

    readonly property string plain: text.replace(/[\u2009\u202f]/g, " ")
    readonly property string shownText: capitals ? plain.toLocaleUpperCase() : plain
    readonly property bool builtin: glyphs.covers(shownText, face)
    readonly property int artWidth: builtin ? glyphs.artWidth : bitmap.artWidth
    /*! Width of the whole text on one line, before any elision or wrap. */
    readonly property int naturalWidth: builtin && face.length > 0 ? glyphs.measure(shownText) : artWidth
    readonly property int artHeight: builtin ? glyphs.artHeight : bitmap.artHeight
    /*! Ink above the label's box: a mark over a capital. */
    readonly property int rise: builtin ? glyphs.rise : 0
    readonly property int capHeight: builtin ? glyphs.capHeight : 8 * pitch
    readonly property bool elided: builtin && glyphs.elided

    /*! Width of one line of `words` as the face draws them; 0 where it cannot. */
    function measure(words) {
        return builtin ? glyphs.measure(capitals ? words.toLocaleUpperCase() : words) : 0;
    }

    implicitWidth: artWidth
    implicitHeight: artHeight
    width: artWidth
    height: artHeight

    Accessible.role: Accessible.StaticText
    Accessible.name: text
    Accessible.ignored: text.length === 0

    PixelGlyphs {
        id: glyphs

        visible: root.builtin
        text: root.builtin ? root.shownText : ""
        face: root.face
        color: root.color
        pitch: root.pitch
        letterSpacing: root.face === "rom8" || root.face === "tile" ? 0 : 1
        lineSpacing: root.maximumLines > 1 ? (root.style.linePitch - root.style.textHeight) * root.pitch : 0
        maximumArtWidth: root.maximumArtWidth
        maximumLines: root.maximumLines
    }

    BitmapText {
        id: bitmap

        visible: !root.builtin
        theme: root.theme
        inSurface: true
        text: root.builtin ? "" : root.shownText
        color: root.color
        magnification: root.pitch
        maximumArtWidth: root.maximumArtWidth
    }
}
