/*
 * hackergreen: the ASCII sky of the popup (Hg.js), in the phosphor of its
 * condition: the accent for a clear sky, the muted ink for mist, the ink
 * otherwise. The four rows where the font reaches 9 device px; below that, the
 * popup's compact three rows, set narrow to fit the square.
 */

pragma ComponentBehavior: Bound

import QtQuick
import "../../panel/PanelData.js" as PanelData
import "../../skins/hackergreen/Hg.js" as Hg

Item {
    id: root

    required property string condition
    required property bool night
    required property var theme
    property real size: 22
    property color surface: theme.bg
    property color ink: theme.fg

    width: size
    height: size
    implicitWidth: size
    implicitHeight: size

    readonly property bool large: Math.floor(size / 5.4) * theme.grid.devicePixelRatio >= 9
    readonly property var rows: large ? Hg.art(condition, night) : Hg.artCompact(condition, night)
    /*! Height of a row, and the font that fills it. */
    readonly property int fontPx: large ? Math.floor(size / 5.4) : Math.floor(size / 2.9)
    readonly property real rowHeight: large ? Math.round(fontPx * 1.2) : size / 3
    readonly property color artColour: PanelData.ink(condition === "clear" ? theme.accent
        : (condition === "mist" || condition === "fog" || condition === "atmospheric" ? theme.textMuted : theme.fg),
        surface, ink, 4.5) // more than 3:1: the strokes are thin

    FontMetrics {
        id: metrics

        font.family: root.theme.monoFont
        font.pixelSize: root.fontPx
        font.bold: !root.large
    }

    Column {
        id: art

        anchors.centerIn: parent
        transform: Scale {
            origin.x: art.width / 2
            xScale: Math.min(1, root.size / Math.max(1, art.width))
        }

        Repeater {
            model: root.rows

            delegate: Text {
                required property string modelData

                text: modelData
                textFormat: Text.PlainText
                font: metrics.font
                // Hinted: thin strokes stay whole pixels at panel sizes.
                renderType: Text.NativeRendering
                style: root.large ? Text.Normal : Text.Outline
                styleColor: Qt.alpha(root.artColour, 0.5)
                color: root.artColour
                height: root.rowHeight
                verticalAlignment: Text.AlignVCenter
            }
        }
    }
}
