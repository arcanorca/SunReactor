/*
 * A tooltip in the theme's style: Plasma's own on every theme but the pixel
 * machines, which get a square box in their ink and type.
 * Place it inside the item it describes and bind `show`.
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami

import "../Format.js" as Format
import "../engine"

Loader {
    id: root

    required property Theme theme
    property bool show: false
    property string text: ""

    anchors.fill: parent
    active: show && text.length > 0
    sourceComponent: theme.isPixel ? machine : plain

    Component {
        id: plain

        Item {
            QQC2.ToolTip.visible: true
            QQC2.ToolTip.text: Format.literal(root.text)
            QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
        }
    }

    Component {
        id: machine

        Item {
            QQC2.ToolTip {
                id: tip

                visible: true
                delay: Kirigami.Units.toolTipDelay
                padding: root.theme.grid.unit * 3

                contentItem: Text {
                    text: root.text
                    textFormat: Text.PlainText
                    wrapMode: Text.WordWrap
                    font.family: root.theme.bodyFont
                    font.pixelSize: root.theme.fontSizeBody
                    color: root.theme.fg
                    renderType: Text.NativeRendering
                }
                background: Rectangle {
                    color: root.theme.bg
                    border.width: root.theme.grid.unit
                    border.color: root.theme.fg
                }
            }
        }
    }
}
