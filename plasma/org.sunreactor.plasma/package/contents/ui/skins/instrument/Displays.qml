/*
 * Displays, instrument family: one channel strip per display (label, applied
 * vs target, fader with scale ticks and the automatic range, override state,
 * limit faders) and an "All" master strip once there is more than one.
 * Emissive flavours put the strips behind one pane of display glass, the way
 * a hi-fi deck shows every channel in a single VFD window.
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
        text: Tr.srI18ndc(root.domain, "Instrument legend over the brightness faders", "Displays")
        trailing: list.count > 1
            ? Tr.srI18ndc(root.domain, "Number of display channels", "%1 ch", list.count) : ""
    }

    DisplayWindow {
        Layout.fillWidth: true
        style: root.style
        spacing: root.style.snap(root.style.rowGap * 0.75)

        ChannelStrip {
            entry: all
            visible: root.showAllDisplays
            style: root.style
            channel: Tr.srI18ndc(root.domain, "Channel label of the master fader for every display", "All")
            // The way back from a global override is the Automation module's.
            hasOverride: false
            stateText: ""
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
                entry: DisplayRowModel {
                    displays: list
                    index: strip.index
                }

                style: root.style
                channel: String(index + 1).padStart(2, "0")
                hasOverride: entry.manual || entry.held
                overrideUntil: entry.overrideUntil
                stateText: entry.stateShort
                stateTone: entry.off || entry.waiting ? root.style.inkMuted
                    : (entry.unavailable ? root.style.danger : root.style.warning)
            }
        }
    }
}
