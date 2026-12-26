/*
 * The mode switch of the terminal family without its drawing (terminal and
 * hackergreen draw it differently, they act the same): one focus stop, Left and
 * Right move the cursor, Enter or Space picks the cell under it, Down opens the
 * pause durations on Paused. The rules are in modules/ModeControl.qml; the
 * skin draws the cells (TermModeCell) and hands their Repeater in as `cells`.
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import org.sunreactor.plasma

import "../../engine"
import "../../modules"
import "../../components"

FocusScope {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings
    required property Repeater cells

    readonly property ModeControl control: ModeControl {
        client: root.client
        settings: root.settings
    }
    readonly property string domain: settings.domain
    readonly property bool available: client.isConnected || client.statusStale

    /*! The cell the keys act on: 0 automatic, 1 manual, 2 paused. */
    property int cursor: 0
    readonly property string keyHint: Tr.srI18ndc(domain, "Key hint for the automation mode switch",
                                             "← → choose · ⏎ select · ↓ durations")

    activeFocusOnTab: true

    Accessible.role: Accessible.Grouping
    Accessible.name: Tr.srI18ndc(domain, "Accessible name of the automation mode switch", "Automation mode")

    function pick(index) {
        root.cursor = index;
        root.control.pick(root.control.order[index], root);
    }
    function openDurations(cell) {
        durations.openBelow(cell, root);
    }

    Keys.onLeftPressed: root.cursor = (root.cursor + root.control.order.length - 1) % root.control.order.length
    Keys.onRightPressed: root.cursor = (root.cursor + 1) % root.control.order.length
    Keys.onPressed: event => {
        if (event.key === Qt.Key_Space || event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
            root.pick(root.cursor);
            event.accepted = true;
        } else if (event.key === Qt.Key_Down && root.cursor === 2) {
            root.openDurations(root.cells.itemAt(2));
            event.accepted = true;
        }
    }

    ModeDurationMenu {
        id: durations

        control: root.control
    }
}
