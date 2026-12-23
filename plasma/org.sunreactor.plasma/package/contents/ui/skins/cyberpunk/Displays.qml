/*
 * Displays, cyberpunk: one titled panel for the displays. Its rows share the panel
 * and are ruled apart: an "all displays" master row once there is more than one,
 * then one row per display. When the theme lists the automation module, its
 * controls close the same panel (ModeRows), so the brightness page has one frame
 * for the displays and the mode. The slider writes overrides only; keyboard, click
 * and drag work as in skins/instrument/Displays.qml.
 */

pragma ComponentBehavior: Bound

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
        title: i18ndc(root.domain, "Panel title: the display channels", "Displays")
        tag: list.count > 0 ? i18ndc(root.domain, "Number of display channels", "%1 CH", list.count) : ""
        contentSpacing: 0

        CyberChannel {
            visible: root.showAll
            Layout.fillWidth: true
            style: root.style
            domain: root.domain
            channel: ""
            name: all.name
            percent: all.percent
            controllable: root.client.isConnected
            onRequested: v => all.request(v)
        }

        Repeater {
            model: list.count

            delegate: CyberChannel {
                id: strip

                required property int index
                readonly property DisplayRowModel entry: DisplayRowModel {
                    displays: list
                    index: strip.index
                }


                Layout.fillWidth: true
                style: root.style
                domain: root.domain
                channel: String(index + 1).padStart(2, "0")
                ruled: root.showAll || index > 0
                name: entry.logicalId
                percent: entry.percent
                applied: entry.applied
                target: entry.target
                minPct: entry.minPct
                maxPct: entry.maxPct
                hasLimits: entry.hasLimits
                limitsOpen: entry.limitsOpen
                hasOverride: entry.manual
                canClear: entry.manual || entry.held
                controllable: entry.controllable
                notice: entry.notice
                stateText: {
                    if (entry.off) {
                        return i18ndc(root.domain, "Tag: this display is excluded from automation", "OFF");
                    }
                    if (entry.unavailable) {
                        return i18ndc(root.domain, "Tag: this display is not answering", "NO LINK");
                    }
                    if (entry.tag.length > 0) {
                        return entry.tag;
                    }
                    if (entry.manual) {
                        return i18ndc(root.domain, "Tag: this brightness was set by hand", "MAN");
                    }
                    if (entry.held) {
                        return i18ndc(root.domain, "External brightness hold badge, compact", "EXT %1",
                                      entry.holdAge);
                    }
                    return "";
                }
                stateTone: entry.off ? root.style.faint
                    : ((entry.held || entry.tag.length > 0) ? root.style.yellow : root.style.red)

                onRequested: v => entry.request(v)
                onLimitsToggled: entry.toggleLimits()
                onLimitsRequested: (lo, hi) => entry.setLimits(lo, hi)
                onClearRequested: entry.clear()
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
