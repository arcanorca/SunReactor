/*
 * Automation, Windows XP: the mode as XP radio buttons in a group box captioned
 * Mode. Automatic is the default choice, ringed. Paused has the arrow that opens
 * the durations. The status line under it says what the daemon is doing and until
 * when. The rules are in modules/ModeControl.qml.
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import QtQuick.Layouts
import org.sunreactor.plasma

import "../../engine"
import "../../modules"
import "../../components"

WinWindow {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property WinStyle ui: WinStyle {
        theme: root.theme
    }
    style: ui
    width: parent ? parent.width : 0

    readonly property ModeControl control: ModeControl {
        client: root.client
        settings: root.settings
    }
    readonly property bool available: client.isConnected || client.statusStale
    title: Tr.srI18ndc(control.domain, "Window title of the automation mode", "Automation")

    WinGroupBox {
        Layout.fillWidth: true
        style: root.ui
        caption: Tr.srI18ndc(root.control.domain, "Group box caption over the mode radio buttons", "Mode")

        // One row; one choice to a row when the words do not fit beside each other.
        GridLayout {
            Layout.fillWidth: true
            columnSpacing: root.ui.gap2
            rowSpacing: root.ui.gap
            columns: needed > width ? 1 : radios.count + 1

            readonly property real needed: {
                let total = 0;
                for (let i = 0; i < radios.count; ++i) {
                    total += (radios.itemAt(i)?.implicitWidth ?? 0) + (i > 0 ? columnSpacing : 0);
                }
                return total;
            }

            Repeater {
                id: radios

                model: root.control.choices

                delegate: RowLayout {
                    id: choice

                    required property var modelData

                    spacing: root.ui.gap

                    WinRadio {
                        id: radio

                        style: root.ui
                        text: choice.modelData.label
                        checked: root.control.choice === choice.modelData.id
                        isDefault: choice.modelData.id === "automatic"
                        onClicked: root.control.pick(choice.modelData.id, radio)
                    }
                    WinButton {
                        id: arrow

                        visible: choice.modelData.id === "paused"
                        style: root.ui
                        text: "▾"
                        implicitWidth: root.ui.snap(root.ui.sizeBody * 1.6)
                        onClicked: durations.openBelow(arrow, root)
                    }
                }
            }
            Item {
                Layout.fillWidth: true
            }
        }
    }

    ColumnLayout {
        Layout.fillWidth: true
        spacing: Math.max(2, Math.round(root.ui.gap * 0.35))

        Text {
            Layout.fillWidth: true
            text: root.control.primaryText
            textFormat: Text.PlainText
            font: root.ui.bodyFont
            color: root.control.hinting ? root.ui.frame : root.ui.ink
            wrapMode: Text.WordWrap
            maximumLineCount: 2
            elide: Text.ElideRight
        }
        Text {
            Layout.fillWidth: true
            visible: text.length > 0
            text: root.control.scheduleText
            textFormat: Text.PlainText
            font: root.ui.smallFont
            color: root.ui.inkMuted
            wrapMode: Text.WordWrap
            maximumLineCount: 2
            elide: Text.ElideRight
        }
        Text {
            Layout.fillWidth: true
            visible: text.length > 0
            text: root.control.note
            textFormat: Text.PlainText
            font: root.ui.smallFont
            color: root.ui.inkMuted
        }
    }

    ModeDurationMenu {
        id: durations

        parent: root
        control: root.control
    }
}
