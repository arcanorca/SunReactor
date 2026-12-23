/*
 * Displays, macos: Control Center's brightness sliders in one inset list. A row
 * per display, and an All row once there is more than one. The module reports
 * what the user asked for; the daemon decides what that means.
 *
 *   ╭──────────────────────────────────────────────╮
 *   │ All displays                                 │
 *   │ ██████████████████████░░░░░░░░░░░░░░░░  39%  │
 *   │ ──────────────────────────────────────────── │
 *   │ mi-monitor                    [Auto] [Range] │
 *   │ ████████████████░░░░░░░░░░░░░░░░░░░░░░  41%  │
 *   ╰──────────────────────────────────────────────╯
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import org.sunreactor.plasma

import "../../engine"
import "../../modules"

ColumnLayout {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property string domain: settings.domain
    readonly property MacStyle style: MacStyle {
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

    spacing: style.gap

    Accessible.role: Accessible.Grouping
    Accessible.name: i18ndc(root.domain, "Accessible name of the brightness list", "Displays")

    Surface {
        Layout.fillWidth: true
        style: root.style
        radius: root.style.radiusList
        padding: 0
        spacing: 0

        DisplayRow {
            visible: root.showAllDisplays
            Layout.fillWidth: true
            style: root.style
            domain: root.domain
            name: all.name
            percent: all.percent
            controllable: root.client.isConnected
            hasLimits: false
            hasOverride: false
            divided: true

            onRequested: percent => all.request(percent)
        }

        Repeater {
            model: list.count

            delegate: DisplayRow {
                id: row

                required property int index
                readonly property DisplayRowModel entry: DisplayRowModel {
                    displays: list
                    index: row.index
                }


                Layout.fillWidth: true
                style: root.style
                domain: root.domain
                name: entry.logicalId
                percent: entry.percent
                minPct: entry.minPct
                maxPct: entry.maxPct
                hasLimits: entry.hasLimits
                limitsExpanded: entry.limitsOpen
                hasOverride: entry.manual || entry.held
                controllable: entry.controllable
                divided: index < list.count - 1
                notice: entry.notice
                stateText: {
                    if (entry.off) {
                        return i18ndc(root.domain, "Tag: this display is excluded from automation", "Off");
                    }
                    if (entry.unavailable) {
                        return i18ndc(root.domain, "Tag: this display is not answering", "No link");
                    }
                    if (entry.tag.length > 0) {
                        return entry.tag;
                    }
                    if (entry.manual) {
                        return i18ndc(root.domain, "Tag: this brightness was set by hand", "Manual");
                    }
                    if (entry.held) {
                        return i18ndc(root.domain, "External brightness hold badge", "Ext · %1",
                                      entry.holdAge);
                    }
                    return "";
                }
                stateTone: entry.unavailable && !entry.off ? root.style.danger
                    : (entry.tag.length > 0 ? root.style.accent : root.style.inkSecondary)

                onRequested: percent => entry.request(percent)
                onLimitsToggled: entry.toggleLimits()
                onLimitsRequested: (minVal, maxVal) => entry.setLimits(minVal, maxVal)
                onClearOverrideRequested: () => entry.clear()
            }
        }
    }
}
