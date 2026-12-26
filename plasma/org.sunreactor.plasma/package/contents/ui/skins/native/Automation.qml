/*
 * Automation, native renderer: the mode as three buttons,
 * Automatic | Manual | Paused, with an arrow beside Paused for other durations;
 * under them, what the daemon is doing and until when. The rules are in
 * ModeControl.qml, shared with every skin.
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import QtQuick.Layouts
import org.kde.plasma.components as PlasmaComponents3
import org.kde.kirigami as Kirigami
import org.sunreactor.plasma

import "../../engine"
import "../../modules"
import "../../components"

ColumnLayout {
    id: root

    required property Theme theme
    readonly property NativeStyle style: theme.nativeStyle
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property bool available: client.isConnected || client.statusStale

    readonly property ModeControl control: ModeControl {
        client: root.client
        settings: root.settings
    }

    spacing: root.theme.spacing

    Accessible.role: Accessible.Grouping
    Accessible.name: Tr.srI18ndc(control.domain, "Accessible name of the automation mode buttons", "Automation mode")

    RowLayout {
        Layout.fillWidth: true
        spacing: root.style.drawn ? root.style.modeSpacing : root.theme.spacing

        NativeButton {
            id: automaticButton

            readonly property int segment: 0
            readonly property int segments: 3
            style: root.style
            frame: root.style.modeBackground
            Layout.fillWidth: true
            text: root.control.choices[0].label
            // Not checkable: the state comes from the daemon, not from the click.
            checked: root.control.choice === "automatic"
            highlighted: root.control.choice !== "automatic" && root.control.choice !== ""
            Accessible.role: Accessible.RadioButton
            Accessible.checkable: true
            Accessible.checked: checked
            Accessible.description: root.control.choices[0].tip
            KeyNavigation.right: manualButton
            onClicked: root.control.pick("automatic", root)
            Keys.onReturnPressed: root.control.pick("automatic", root)
        }

        NativeButton {
            id: manualButton

            readonly property int segment: 1
            readonly property int segments: 3
            style: root.style
            frame: root.style.modeBackground
            Layout.fillWidth: true
            text: root.control.choices[1].label
            checked: root.control.choice === "manual"
            Accessible.role: Accessible.RadioButton
            Accessible.checkable: true
            Accessible.checked: checked
            Accessible.description: root.control.choices[1].tip
            KeyNavigation.left: automaticButton
            KeyNavigation.right: pausedButton
            onClicked: root.control.pick("manual", root)
            Keys.onReturnPressed: root.control.pick("manual", root)
        }

        NativeButton {
            id: pausedButton

            readonly property int segment: 2
            readonly property int segments: 3
            style: root.style
            frame: root.style.modeBackground
            Layout.fillWidth: true
            text: root.control.choices[2].label
            checked: root.control.choice === "paused"
            Accessible.role: Accessible.RadioButton
            Accessible.checkable: true
            Accessible.checked: checked
            Accessible.description: root.control.choices[2].tip
            KeyNavigation.left: manualButton
            KeyNavigation.right: durationsButton
            onClicked: root.control.pick("paused", root)
            Keys.onReturnPressed: root.control.pick("paused", root)
            Keys.onDownPressed: durations.open()
        }

        NativeToolButton {
            id: durationsButton

            // Apart from the segments, also when they touch.
            Layout.leftMargin: root.theme.spacing - parent.spacing
            style: root.style
            icon.name: "arrow-down"
            text: Tr.srI18ndc(root.control.domain, "Accessible name of the pause durations arrow", "Pause durations")
            display: PlasmaComponents3.AbstractButton.IconOnly
            checked: durations.visible
            KeyNavigation.left: pausedButton
            onClicked: durations.visible ? durations.close() : durations.open()

            ModeDurationMenu {
                id: durations

                parent: durationsButton
                control: root.control
                // A menu is its own window: it inherits no font.
                font: durationsButton.font
                y: durationsButton.height
            }
        }
    }

    ColumnLayout {
        Layout.fillWidth: true
        spacing: Math.max(2, Kirigami.Units.smallSpacing / 2)

        PlasmaComponents3.Label {
            Layout.fillWidth: true
            visible: text.length > 0
            text: root.control.primaryText
            textFormat: Text.PlainText
            font.pixelSize: root.theme.fontSizeBody
            wrapMode: Text.WordWrap
            maximumLineCount: 2
            elide: Text.ElideRight
            color: root.control.hinting ? root.theme.warning : root.theme.fg
        }

        PlasmaComponents3.Label {
            Layout.fillWidth: true
            visible: text.length > 0
            text: root.control.scheduleText
            textFormat: Text.PlainText
            font.pixelSize: root.theme.fontSizeSmall
            wrapMode: Text.WordWrap
            maximumLineCount: 2
            elide: Text.ElideRight
            color: root.style.secondaryText
        }

        PlasmaComponents3.Label {
            textFormat: Text.PlainText
            color: root.style.secondaryText
            Layout.fillWidth: true
            visible: text.length > 0
            text: root.control.note
            font.pixelSize: root.theme.fontSizeSmall
            wrapMode: Text.WordWrap
        }
    }
}
