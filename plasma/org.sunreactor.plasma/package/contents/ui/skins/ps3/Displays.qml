/*
 * Displays, PlayStation 3: the XMB item list of the brightness page. One item
 * per display, and an "All displays" item once there is more than one. Each
 * item shows its name and value, a thin slider and its state; the item the
 * pointer or focus is on is emphasised (see DisplayRow.qml). Sliders write
 * overrides, never on scroll.
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import org.sunreactor.plasma

import "../../engine"
import "../../modules"

ColumnLayout {
    id: root

    // The PS3 side margin: the module's content keeps clear of the popup's edges.
    anchors.left: parent.left
    anchors.right: parent.right
    anchors.leftMargin: root.style.sideMargin
    anchors.rightMargin: root.style.sideMargin

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property string domain: settings.domain
    readonly property XmbStyle style: XmbStyle {
        theme: root.theme
    }
    DisplaysModel {
        id: list
        client: root.client
        settings: root.settings
    }
    DisplayRowModel {
        id: all
        displays: list
        index: -1
    }
    readonly property bool showAllDisplays: list.showAll
    readonly property bool available: list.available

    spacing: 0

    // The emphasised item's halo reaches a gap past the first and last row:
    // the module keeps that room so its clip never cuts the halo.
    Item {
        Layout.fillWidth: true
        implicitHeight: root.style.gap
    }

    DisplayRow {
        entry: all
        visible: root.showAllDisplays
        style: root.style
        stateText: all.manual
            ? i18ndc(root.domain, "This brightness was set by hand", "Manual") : ""
    }

    Repeater {
        model: list.count

        delegate: DisplayRow {
            id: display

            required property int index
            entry: DisplayRowModel {
                displays: list
                index: display.index
            }

            style: root.style
            hasOverride: entry.manual || entry.held
            stateText: {
                if (entry.off) {
                    return i18ndc(root.domain, "This display is excluded from automation", "Off");
                }
                if (entry.unavailable) {
                    return i18ndc(root.domain, "This display is not answering", "Unavailable");
                }
                if (entry.notice.length > 0) {
                    return entry.notice;
                }
                if (entry.manual) {
                    return i18ndc(root.domain, "This brightness was set by hand", "Manual");
                }
                if (entry.held) {
                    return i18ndc(root.domain, "External brightness hold badge", "Ext · %1",
                                  entry.holdAge);
                }
                return "";
            }
        }
    }

    Item {
        Layout.fillWidth: true
        implicitHeight: root.style.gap
    }
}
