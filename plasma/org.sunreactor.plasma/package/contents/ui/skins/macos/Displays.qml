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

import "../../Translate.js" as Tr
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
    Accessible.name: Tr.srI18ndc(root.domain, "Accessible name of the brightness list", "Displays")

    Surface {
        Layout.fillWidth: true
        style: root.style
        radius: root.style.radiusList
        padding: 0
        spacing: 0

        DisplayRow {
            entry: all
            visible: root.showAllDisplays
            Layout.fillWidth: true
            style: root.style
            domain: root.domain
            hasOverride: false
            divided: true
        }

        Repeater {
            model: list.count

            delegate: DisplayRow {
                id: row

                required property int index
                entry: DisplayRowModel {
                    displays: list
                    index: row.index
                }

                Layout.fillWidth: true
                style: root.style
                domain: root.domain
                hasOverride: entry.manual || entry.held
                divided: index < list.count - 1
                stateText: entry.stateText
                stateTone: entry.unavailable && !entry.off ? root.style.danger
                    : (entry.tag.length > 0 ? root.style.accent : root.style.inkSecondary)
            }
        }
    }
}
