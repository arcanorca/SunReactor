/*
 * The three modes as the menu's pills, each in its own colour: green automatic,
 * orange manual, pink paused, and what is going on in a sentence on the water. What
 * each choice does is in modules/ModeControl.qml.
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import QtQuick.Layouts
import org.sunreactor.plasma

import "../../engine"
import "../../modules"
import "../../components"

ColumnLayout {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property DcStyle style: DcStyle {
        theme: root.theme
    }
    readonly property ModeControl control: ModeControl {
        client: root.client
        settings: root.settings
    }
    readonly property bool available: client.isConnected || client.statusStale

    spacing: style.gap

    Accessible.role: Accessible.Grouping
    Accessible.name: Tr.srI18ndc(control.domain, "Accessible name of the automation mode switch", "Automation mode")

    function focusChoice(index) {
        const count = control.order.length;
        const choice = choices.itemAt((index + count) % count);
        if (choice) {
            choice.forceActiveFocus(Qt.TabFocusReason);
        }
    }

    RowLayout {
        Layout.fillWidth: true
        spacing: root.style.gap

        Repeater {
            id: choices

            model: root.control.choices

            delegate: DcPill {
                id: choice

                required property var modelData
                required property int index

                readonly property string choiceId: modelData.id

                // Each as wide as its word asks, the rest shared: the row always fills the page.
                Layout.fillWidth: true
                Layout.minimumWidth: 0
                Layout.preferredWidth: implicitWidth
                style: root.style
                label: modelData.label
                tone: ({ automatic: root.style.green, manual: root.style.orange, paused: root.style.pink })[choiceId]
                current: root.control.choice === choiceId
                arrow: choiceId === "paused"
                focused: activeFocus
                activeFocusOnTab: true

                Accessible.role: Accessible.RadioButton
                Accessible.name: modelData.label
                Accessible.description: modelData.tip
                Accessible.checkable: true
                Accessible.checked: choice.current
                Accessible.onPressAction: root.control.pick(choiceId, root)

                Keys.onLeftPressed: root.focusChoice(choice.index - 1)
                Keys.onRightPressed: root.focusChoice(choice.index + 1)
                Keys.onPressed: event => {
                    if (event.key === Qt.Key_Space || event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
                        root.control.pick(choiceId, root);
                        event.accepted = true;
                    } else if (event.key === Qt.Key_Down && choiceId === "paused") {
                        durations.openBelow(choice, root);
                        event.accepted = true;
                    }
                }

                onClicked: {
                    choice.forceActiveFocus(Qt.MouseFocusReason);
                    root.control.pick(choiceId, root);
                }
                onArrowClicked: durations.openBelow(choice, root)
            }
        }
    }

    // What comes next stands on the glass; here the state in words.
    DcText {
        Layout.fillWidth: true
        style: root.style
        text: root.control.note.length > 0 ? root.control.note : root.control.primaryText
        maximumWidth: width
        lines: 2
        centered: true
        Layout.bottomMargin: root.style.gap
    }

    ModeDurationMenu {
        id: durations

        control: root.control
    }
}
