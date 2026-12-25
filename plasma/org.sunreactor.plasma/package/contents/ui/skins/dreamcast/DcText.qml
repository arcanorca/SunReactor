/*
 * The console's lettering: its own bitmap face at whole multiples of its size, set
 * as tight as the menu sets it, with the hard shadow one of its pixels to the right
 * and down. Wraps between words up to `lines`.
 */

pragma ComponentBehavior: Bound

import QtQuick
import org.sunreactor.plasma

Item {
    id: root

    required property DcStyle style
    property string text: ""
    property color color: style.white
    property bool shadow: true
    /*! Logical px; 0 = as wide as the text. */
    property real maximumWidth: 0
    property int lines: 1
    property bool centered: false

    readonly property int maximumArt: maximumWidth > 0 ? Math.max(24, Math.floor(maximumWidth / style.px)) : 0
    /*! Logical px the whole text asks for, before any limit. */
    readonly property real natural: extent(text)
    /*! The console's face has every letter; if not, the whole text is the system font's. */
    readonly property bool own: style.draws(plain)

    // Straight from the text: through `own` and `plain` a width would be told of twice, and loop.
    function extent(t: string): real {
        const words = bare(t);
        // Hinting at a fractional ratio may widen each letter by a part of a pixel.
        return style.draws(words) ? measure(words) * style.px : Math.ceil(ruler.advanceWidth(words) + 0.6 * words.length) + 2;
    }
    /*! Without the thin spaces of clock times ("7:13\u202fAM"), which the face has not; and
        without direction marks where only its own letters are left, which run left to right. */
    function bare(t: string): string {
        const words = t.replace(/[\u00a0\u2009\u202f]/g, " ");
        const latin = words.replace(/[\u200e\u200f\u2066-\u2069]/g, "");
        return style.draws(latin) ? latin : words;
    }
    /*! Console pixels a text takes, 11 to a letter. */
    function measure(t: string): int {
        return 11 * t.length + 1;
    }
    readonly property string plain: bare(text)
    readonly property var rows: {
        if (!own) {
            return [];
        }
        if (lines < 2 || maximumArt === 0 || measure(plain) <= maximumArt) {
            return [plain];
        }
        const out = [];
        let line = "";
        for (const word of plain.split(" ")) {
            const longer = line.length > 0 ? line + " " + word : word;
            if (line.length > 0 && out.length < lines - 1 && measure(longer) > maximumArt) {
                out.push(line);
                line = word;
            } else {
                line = longer;
            }
        }
        out.push(line);
        return out;
    }

    /*! From the letters, not from the items that draw them, or the width would wait on itself. */
    implicitWidth: natural
    /*! As wide as it is drawn. A layout gives the width and takes the limit from it; anyone else
        sets the limit and takes this. */
    readonly property real shownWidth: maximumWidth > 0 ? Math.min(implicitWidth, maximumWidth) : implicitWidth
    implicitHeight: (own ? rows.length : Math.max(1, other.lineCount)) * 24 * style.px
    baselineOffset: 20 * style.px

    Accessible.role: Accessible.StaticText
    Accessible.name: text

    readonly property font otherFont: Qt.font({ family: Application.font.family, pixelSize: Math.round(18 * style.px) })
    FontMetrics {
        id: ruler
        font: root.otherFont
    }

    // A text the face cannot write: whole in the system's font, in the face's rows.
    component Other: Text {
        visible: !root.own
        text: root.own ? "" : root.plain
        textFormat: Text.PlainText
        width: root.maximumWidth > 0 ? root.width : root.natural
        height: root.implicitHeight
        font: root.otherFont
        lineHeightMode: Text.FixedHeight
        lineHeight: 24 * root.style.px
        verticalAlignment: Text.AlignVCenter
        horizontalAlignment: root.centered ? Text.AlignHCenter : Text.AlignLeft
        wrapMode: root.lines > 1 ? Text.Wrap : Text.NoWrap
        maximumLineCount: root.lines
        // Only where it is needed: Text keeps its ellipsis when a layout widens it afterwards.
        elide: root.lines > 1 || (root.maximumWidth > 0 && root.natural > root.maximumWidth) ? Text.ElideRight : Text.ElideNone
    }

    Other {
        visible: !root.own && root.shadow
        x: root.style.px
        y: root.style.px
        color: root.style.hardShadow
        Accessible.ignored: true
        property bool auditIgnore: true
    }
    Other {
        id: other
        color: root.color
        Accessible.ignored: true
    }

    component Line: PixelText {
        property string body: ""
        text: body + " "
        artScale: root.style.px
        fontFamily: "DC System"
        // The tight pitch would cut the last letter by a pixel: a space after it takes the cut.
        readonly property real inkWidth: Math.max(0, implicitWidth - 10 * artScale)
        pixelSize: 24
        letterSpacing: -1
        // That space may stand past the limit, letters may not.
        maximumArtWidth: root.maximumArt === 0 ? 0 : root.measure(body) > root.maximumArt ? root.maximumArt : root.maximumArt + 10
    }

    Column {
        id: column

        width: parent.width

        Repeater {
            model: root.rows

            delegate: Item {
                id: row

                required property string modelData

                implicitWidth: face.inkWidth
                implicitHeight: 24 * root.style.px
                x: root.centered ? root.style.snap((root.width - face.inkWidth) / 2) : 0

                Line {
                    visible: root.shadow
                    property bool auditIgnore: true // the letters' own shadow
                    x: root.style.px
                    y: root.style.px
                    body: row.modelData
                    color: root.style.hardShadow
                }
                Line {
                    id: face
                    body: row.modelData
                    color: root.color
                }
            }
        }
    }
}
