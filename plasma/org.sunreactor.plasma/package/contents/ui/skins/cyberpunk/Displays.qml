/*
 * Displays, cyberpunk: one titled panel for the displays. Its rows share the panel
 * and are ruled apart: an "all displays" master row once there is more than one,
 * then one row per display. When the theme lists the automation module, its
 * controls close the same panel (ModeRows), so the brightness page has one frame
 * for the displays and the mode. The slider writes overrides only; keyboard, click
 * and drag work as in skins/instrument/Displays.qml.
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import QtQuick.Layouts
import org.sunreactor.plasma

import "../../engine"
import "../../modules"
import "../../modules/Monitors.js" as Monitors

ColumnLayout {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property string domain: settings.domain
    readonly property CyberStyle style: CyberStyle {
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
    readonly property bool showAll: list.showAll
    /*! The automation controls close this panel when the theme lists them; Automation.qml then stays away. */
    readonly property bool hostsModes: root.theme.modules.indexOf("automation") >= 0
    readonly property bool available: Monitors.hasStatus(client) && (list.count > 0 || hostsModes)

    spacing: style.rowGap

    CyberFrame {
        Layout.fillWidth: true
        style: root.style
        title: Tr.srI18ndc(root.domain, "Panel title: the display channels", "Displays")
        tag: list.count > 0 ? Tr.srI18ndc(root.domain, "Number of display channels", "%1 CH", list.count) : ""
        contentSpacing: 0

        CyberChannel {
            entry: all
            visible: root.showAll
            Layout.fillWidth: true
            style: root.style
            domain: root.domain
            channel: ""
        }

        Repeater {
            model: list.count

            delegate: CyberChannel {
                id: strip

                required property int index
                entry: DisplayRowModel {
                    displays: list
                    index: strip.index
                }

                Layout.fillWidth: true
                style: root.style
                domain: root.domain
                channel: String(index + 1).padStart(2, "0")
                ruled: root.showAll || index > 0
                hasOverride: entry.manual
                canClear: entry.manual || entry.held
                stateText: entry.stateShort.toLocaleUpperCase()
                stateTone: entry.off || entry.waiting ? root.style.faint
                    : ((entry.held || entry.tag.length > 0) ? root.style.yellow : root.style.red)
            }
        }

        ModeRows {
            visible: root.hostsModes
            Layout.fillWidth: true
            theme: root.theme
            client: root.client
            settings: root.settings
        }
    }
}
