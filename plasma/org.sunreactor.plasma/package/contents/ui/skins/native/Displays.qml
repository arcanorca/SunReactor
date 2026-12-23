/*
 * Displays module: one row per display (name, value, override, limits) and an
 * "All displays" master row once there is more than one. Unknown values stay
 * "—" with a disabled slider; sliders write overrides, never on scroll.
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import org.sunreactor.plasma

import "../../engine"
import "../../modules"

NativeCard {
    id: root

    required property Theme theme
    style: theme.nativeStyle
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property string domain: settings.domain
    DisplaysModel {
        id: list
        client: root.client
        settings: root.settings
    }
    readonly property bool available: list.available

    spacing: root.theme.spacing

    DisplayRowModel {
        id: all
        displays: list
        index: -1
    }
    DisplayItem {
        visible: list.showAll
        theme: root.theme
        text: root.settings.allDisplaysLabel
        iconName: "brightness-high"
        percent: all.percent
        controllable: all.controllable
        hint: all.manual ? i18ndc(root.domain, "This brightness was set by hand", "Manual") : ""
        onRequested: percent => all.request(percent)
    }

    // In a boxed list the lines run from edge to edge of the card.
    component Separator: Rectangle {
        Layout.fillWidth: true
        Layout.leftMargin: root.style.rowSeparators ? -root.padding : root.theme.spacing
        Layout.rightMargin: root.style.rowSeparators ? -root.padding : root.theme.spacing
        implicitHeight: root.theme.hairline
        color: root.style.separator
    }

    Separator {
        visible: list.showAll
    }

    Repeater {
        // By count, not by the array: every status brings a new one, and a row
        // rebuilt under the pointer loses the drag and the keyboard focus.
        model: list.count

        delegate: DisplayItem {
            id: display

            required property int index
            readonly property DisplayRowModel entry: DisplayRowModel {
                displays: list
                index: display.index
            }
            divided: root.style.drawn && root.style.rowSeparators && index > 0

            theme: root.theme
            text: entry.logicalId
            iconName: "video-display-brightness"
            percent: entry.percent
            minPct: entry.minPct
            maxPct: entry.maxPct
            hasLimits: entry.hasLimits
            limitsExpanded: entry.limitsOpen
            externalHold: entry.monitor && entry.monitor.externalHold !== undefined ? entry.monitor.externalHold : null
            hasOverride: entry.manual
            controllable: entry.controllable
            notice: entry.notice
            hint: {
                if (entry.off) {
                    return i18ndc(root.domain, "This display is excluded from automation", "Off");
                }
                if (entry.unavailable) {
                    return i18ndc(root.domain, "This display is not answering", "Unavailable");
                }
                if (entry.tag.length > 0) {
                    return entry.tag;
                }
                return entry.manual ? i18ndc(root.domain, "This brightness was set by hand", "Manual") : "";
            }

            onRequested: percent => entry.request(percent)
            onLimitsToggled: entry.toggleLimits()
            onLimitsRequested: (minVal, maxVal) => entry.setLimits(minVal, maxVal)
            onClearOverrideRequested: () => entry.clear()
            onClearExternalHoldRequested: () => root.client.clearExternalHold(entry.logicalId)

            Connections {
                target: root.client

                function resetExternalHoldDismissal() {
                    display.externalHoldDismissed = false;
                }

                function onMonitorsChanged() {
                    resetExternalHoldDismissal();
                }

                function onNowChanged() {
                    resetExternalHoldDismissal();
                }
            }
        }
    }
}
