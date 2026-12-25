/*
 * The automation controls, cyberpunk, without a frame: a thin hazard band, the
 * mode as three chamfered buttons, the alert hazard while the daemon is manual or
 * paused, then what the daemon is doing. Drawn inside the Displays panel when the
 * theme lists both modules, or inside the Automation panel alone (Automation.qml).
 *
 *   ░░░ hazard band ░░░
 *   [ AUTOMATIC ] [ MANUAL ] [ PAUSED ▾ ]
 *   Following the sun and the weather · Next 4:20 PM · Set 50% → 23%
 *
 * Left and Right move between buttons, Space or Enter picks one, Down opens the
 * pause durations on PAUSED. The rules are in modules/ModeControl.qml.
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.sunreactor.plasma

import "../../engine"
import "../../modules"
import "../../components"

ColumnLayout {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property CyberStyle style: CyberStyle {
        theme: root.theme
    }
    readonly property ModeControl control: ModeControl {
        client: root.client
        settings: root.settings
    }
    readonly property bool alert: control.choice === "manual" || control.choice === "paused"
    readonly property color statusTone: control.hinting || control.choice === "manual"
        ? style.red : (control.choice === "paused" ? style.yellow : style.ink)

    spacing: style.gap * 0.5

    Accessible.role: Accessible.Grouping
    Accessible.name: i18ndc(control.domain, "Accessible name of the automation mode switch", "Automation mode")

    function focusCell(index) {
        const count = control.order.length;
        const cell = cells.itemAt((index + count) % count);
        if (cell) {
            cell.forceActiveFocus(Qt.TabFocusReason);
        }
    }

    // The band: a thin stripe of hazard, the rule above the controls.
    HazardStrip {
        Layout.fillWidth: true
        Layout.topMargin: root.style.gap * 0.25
        style: root.style
    }

    RowLayout {
        Layout.fillWidth: true
        spacing: root.style.gap

        Repeater {
            id: cells

            model: root.control.choices

            delegate: ChamferButton {
                id: cell

                required property var modelData
                required property int index

                readonly property string choiceId: modelData.id
                readonly property bool lit: root.control.choice === choiceId
                readonly property bool wayBack: choiceId === "automatic" && root.control.choice !== ""
                    && root.control.choice !== "automatic"

                style: root.style
                text: modelData.label
                // The paused arrow takes room at the right: centre the label in what is left.
                labelOffset: choiceId === "paused" ? -root.style.snap(root.style.unit * 0.9) : 0
                active: lit
                call: wayBack
                font: root.style.labelFont
                Layout.fillWidth: true
                Layout.preferredWidth: 1
                Layout.preferredHeight: root.style.tabHeight + root.style.gap * 0.5
                activeFocusOnTab: true

                Accessible.role: Accessible.RadioButton
                Accessible.name: modelData.label
                Accessible.description: modelData.tip
                Accessible.checkable: true
                Accessible.checked: lit
                Accessible.onPressAction: root.control.pick(choiceId, root)

                Keys.onLeftPressed: root.focusCell(index - 1)
                Keys.onRightPressed: root.focusCell(index + 1)
                Keys.onPressed: event => {
                    if (event.key === Qt.Key_Space || event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
                        root.control.pick(choiceId, root);
                        event.accepted = true;
                    } else if (event.key === Qt.Key_Down && choiceId === "paused") {
                        durations.openBelow(cell, root);
                        event.accepted = true;
                    }
                }

                onClicked: {
                    cell.forceActiveFocus(Qt.MouseFocusReason);
                    root.control.pick(choiceId, root);
                }

                // The arrow has its own hit area: a click there opens the durations.
                Kirigami.Icon {
                    visible: cell.choiceId === "paused"
                    anchors.right: parent.right
                    anchors.rightMargin: root.style.cut * 2
                    anchors.verticalCenter: parent.verticalCenter
                    width: root.style.snap(root.style.unit * 0.75)
                    height: width
                    source: "arrow-down"
                    isMask: true
                    color: cell.active ? root.style.inkOnYellow : root.style.muted
                }
                MouseArea {
                    visible: cell.choiceId === "paused"
                    anchors.right: parent.right
                    anchors.top: parent.top
                    anchors.bottom: parent.bottom
                    width: root.style.snap(root.style.unit * 2)
                    cursorShape: Qt.PointingHandCursor
                    onClicked: durations.openBelow(cell, root)
                }
            }
        }
    }

    // The alert for a manual or paused daemon: a thin hazard stripe under the buttons.
    HazardStrip {
        Layout.fillWidth: true
        visible: root.alert
        Layout.preferredHeight: root.style.snap(root.style.unit * 0.4)
        style: root.style
    }

    ColumnLayout {
        Layout.fillWidth: true
        spacing: root.style.gap * 0.5

        Text {
            Layout.fillWidth: true
            text: root.control.primaryText.toLocaleUpperCase()
            textFormat: Text.PlainText
            font: root.style.labelFont
            color: root.statusTone
            wrapMode: Text.WordWrap
            maximumLineCount: 2
            elide: Text.ElideRight
        }

        Text {
            Layout.fillWidth: true
            visible: text.length > 0
            text: root.control.scheduleText
            textFormat: Text.PlainText
            font: root.style.techFont
            color: root.style.cyan
            wrapMode: Text.WordWrap
            maximumLineCount: 2
            elide: Text.ElideRight
        }

        Text {
            Layout.fillWidth: true
            visible: text.length > 0
            text: root.control.note
            textFormat: Text.PlainText
            font: root.style.techFont
            color: root.style.muted
        }
    }

    ModeDurationMenu {
        id: durations

        control: root.control
    }
}
