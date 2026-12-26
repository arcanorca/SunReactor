/*
 * Tab bar, PlayStation 3: the XMB category row. Each page is an icon over its
 * label, centred; the selected one is larger and bright with a soft underline
 * glow, the others dim. Left and Right move the selection while the bar has
 * focus (the same contract as components/tabs).
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import QtQuick.Effects

import "../../engine"
import "../../modules/Modules.js" as Modules

FocusScope {
    id: root

    required property Theme theme
    property var tabs: []
    property string current: ""

    signal picked(string id)

    readonly property XmbStyle style: XmbStyle {
        theme: root.theme
    }

    implicitWidth: row.implicitWidth
    implicitHeight: row.implicitHeight
    activeFocusOnTab: tabs.length > 1

    Accessible.role: Accessible.PageTabList
    Accessible.name: Tr.srI18nd("plasma_applet_org.sunreactor.plasma", "Pages")

    Keys.onLeftPressed: root.picked(Modules.step(root.current, -1))
    Keys.onRightPressed: root.picked(Modules.step(root.current, 1))

    Row {
        id: row

        anchors.horizontalCenter: parent.horizontalCenter
        spacing: root.style.gap3 * 2

        Repeater {
            model: root.tabs

            delegate: Item {
                id: tab

                required property var modelData
                readonly property bool selected: modelData.id === root.current
                readonly property bool lit: selected || mouse.containsMouse
                readonly property real iconSize: root.style.snap(root.style.unit * (selected ? 1.48 : 1.12))
                property real glowPulse: 0.78

                SequentialAnimation on glowPulse {
                    running: tab.selected && root.style.animateUi && root.Window.window !== null && root.Window.window.visible
                    loops: Animation.Infinite
                    NumberAnimation { to: 0.96; duration: 1600; easing.type: Easing.InOutSine }
                    NumberAnimation { to: 0.56; duration: 1600; easing.type: Easing.InOutSine }
                }

                implicitWidth: Math.max(glyph.width, label.implicitWidth) + root.style.gap2
                implicitHeight: glyph.height + label.height + root.style.gap * 1.5

                Accessible.role: Accessible.PageTab
                Accessible.name: modelData.text
                Accessible.description: modelData.hint || ""
                Accessible.checkable: true
                Accessible.checked: selected
                Accessible.onPressAction: root.picked(tab.modelData.id)

                XmbIcon {
                    id: glyph

                    anchors.horizontalCenter: parent.horizontalCenter
                    kind: tab.modelData.id === "weather" ? "cloud" : "sun"
                    size: tab.iconSize
                    lit: tab.lit
                    color: tab.lit ? root.style.ink : root.style.inkDim

                    Behavior on size {
                        enabled: root.style.animateUi
                        NumberAnimation { duration: 150; easing.type: Easing.OutCubic }
                    }
                }

                // Authentic PS3 XMB luminous white text glow on the active category label.
                MultiEffect {
                    property bool auditIgnore: true
                    anchors.fill: label
                    visible: opacity > 0.01 && label.width > 0 && label.height > 0
                    source: label // never null: see instrument/Glow.qml
                    autoPaddingEnabled: true
                    blurEnabled: true
                    blurMax: 16
                    blur: 1.0
                    colorization: 1.0
                    colorizationColor: "#d8eeff"
                    opacity: tab.selected ? tab.glowPulse : (mouse.containsMouse ? 0.38 : 0.0)

                    Behavior on opacity {
                        enabled: root.style.animateUi
                        NumberAnimation { duration: 150; easing.type: Easing.OutCubic }
                    }
                }

                Text {
                    id: label

                    anchors.top: glyph.bottom
                    anchors.topMargin: root.style.gap * 0.5
                    anchors.horizontalCenter: parent.horizontalCenter
                    text: tab.modelData.text
                    textFormat: Text.PlainText
                    font: tab.selected ? root.style.tabFont : root.style.legendFont
                    color: tab.lit ? root.style.ink : root.style.inkDim
                    style: Text.Raised
                    styleColor: root.style.textShadow
                    lineHeightMode: Text.FixedHeight
                    lineHeight: (tab.selected ? root.style.sizeTab : root.style.sizeLegend)
                    Accessible.ignored: true
                }

                // Keyboard focus on the selected page: a hairline ring of light.
                Rectangle {
                    visible: tab.selected && root.activeFocus
                    anchors.fill: parent
                    anchors.margins: -root.style.gap
                    radius: root.style.snap(root.style.unit * 0.6)
                    color: "transparent"
                    border.width: root.style.hairline
                    border.color: root.style.alpha(root.style.ink, 0.35)
                    antialiasing: true
                }

                MouseArea {
                    id: mouse

                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: root.picked(tab.modelData.id)
                }
            }
        }
    }
}
