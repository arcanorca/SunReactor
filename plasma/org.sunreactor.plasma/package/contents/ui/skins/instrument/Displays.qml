/*
 * Displays, instrument family: one channel strip per display (label, applied
 * vs target, fader with scale ticks and the automatic range, override state,
 * limit faders) and an "All" master strip once there is more than one.
 * Emissive flavours put the strips behind one pane of display glass, the way
 * a hi-fi deck shows every channel in a single VFD window.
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
    readonly property InstrumentStyle style: InstrumentStyle {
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

    spacing: style.rowGap

    Legend {
        Layout.fillWidth: true
        style: root.style
        text: i18ndc(root.domain, "Instrument legend over the brightness faders", "Displays")
        trailing: list.count > 1
            ? i18ndc(root.domain, "Number of display channels", "%1 ch", list.count) : ""
    }

    DisplayWindow {
        Layout.fillWidth: true
        style: root.style
        spacing: root.style.snap(root.style.rowGap * 0.75)

        ChannelStrip {
            visible: root.showAllDisplays
            style: root.style
            channel: i18ndc(root.domain, "Channel label of the master fader for every display", "All")
            name: all.name
            percent: all.percent
            applied: -1
            controllable: root.client.isConnected
            // The way back from a global override is the Automation module's.
            hasOverride: false
            stateText: ""
            onRequested: percent => all.request(percent)
        }

        Rectangle {
            Layout.fillWidth: true
            visible: root.showAllDisplays
            implicitHeight: root.style.hairline
            color: root.style.emissive ? root.style.glassEdge : root.style.ruleFaint
        }

        Repeater {
            model: list.count

            delegate: ChannelStrip {
                id: strip

                required property int index
                readonly property DisplayRowModel entry: DisplayRowModel {
                    displays: list
                    index: strip.index
                }


                style: root.style
                channel: String(index + 1).padStart(2, "0")
                name: entry.logicalId
                percent: entry.percent
                applied: entry.applied
                target: entry.target
                minPct: entry.minPct
                maxPct: entry.maxPct
                hasLimits: entry.hasLimits
                limitsExpanded: entry.limitsOpen
                hasOverride: entry.manual || entry.held
                overrideUntil: entry.manual ? root.client.overrideUntilEpochS : 0
                controllable: entry.controllable
                noticeText: entry.notice
                stateText: {
                    if (entry.off) {
                        return i18ndc(root.domain, "Tag: this display is excluded from automation", "Off");
                    }
                    if (entry.unavailable) {
                        return i18ndc(root.domain, "Tag: this display is not answering", "No link");
                    }
                    if (entry.manual) {
                        return i18ndc(root.domain, "Tag: this brightness was set by hand", "Man");
                    }
                    if (entry.held) {
                        return i18ndc(root.domain, "External brightness hold badge", "Ext · %1",
                                      entry.holdAge);
                    }
                    return "";
                }
                stateTone: entry.off ? root.style.inkMuted
                    : (entry.unavailable ? root.style.danger : root.style.warning)

                onRequested: percent => entry.request(percent)
                onLimitsToggled: entry.toggleLimits()
                onLimitsRequested: (minVal, maxVal) => entry.setLimits(minVal, maxVal)
                onClearOverrideRequested: () => entry.clear()
            }
        }
    }
}
