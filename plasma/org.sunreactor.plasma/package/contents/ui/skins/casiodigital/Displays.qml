/*
 * Displays, casiodigital: one row per display on the glass. Each row is the
 * display's name printed in caps, a state flag when it is overridden, off or not
 * answering, the percentage in seven segments, and a 20-cell bar to set it.
 * An "All displays" bar leads when there is more than one display.
 *
 * Bars write overrides, never on scroll; a click on a flag of a display that was
 * set by hand gives it back to automation.
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.sunreactor.plasma

import "../../components"
import "../../engine"
import "../../modules"
import "Casio.js" as Casio
import "../../Format.js" as Format

Item {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property CasioStyle style: CasioStyle {
        theme: root.theme
    }
    readonly property string domain: settings.domain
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

    implicitWidth: bezel.implicitWidth
    implicitHeight: bezel.implicitHeight

    /*! One display (or the master) as a row: caption, flag, figure, bar. */
    component ChannelRow: ColumnLayout {
        id: channel

        required property DisplayRowModel entry
        property bool hasOverride: false
        property string stateText: ""


        Layout.fillWidth: true
        spacing: root.style.gap

        RowLayout {
            Layout.fillWidth: true
            spacing: root.style.gap

            Text {
                Layout.fillWidth: true
                text: channel.entry.master ? channel.entry.name.toLocaleUpperCase() : channel.entry.name.toUpperCase()
                textFormat: Text.PlainText
                font: root.style.cap(root.style.sizeCap * 1.15)
                color: root.style.ink
                elide: Text.ElideMiddle

                ElideTip {
                    theme: root.theme
                }
            }

            // A flag that says why: set by hand (click to give it back), off, or silent.
            Item {
                visible: channel.stateText.length > 0
                implicitWidth: stateFlag.implicitWidth
                implicitHeight: stateFlag.implicitHeight

                CasioFlag {
                    id: stateFlag

                    style: root.style
                    text: channel.stateText
                    lit: true
                }
                KeyTarget {
                    anchors.fill: parent
                    enabled: channel.hasOverride && root.client.isConnected
                    name: Tr.srI18ndc(root.domain, "@action:button", "Automatic brightness for %1", channel.entry.name)
                    ring: root.style.ink
                    onActivated: channel.entry.clear()
                }
                HoverHandler {
                    id: stateFlagHover
                }
                QQC2.ToolTip.visible: stateFlagHover.hovered && channel.entry.notice.length > 0
                QQC2.ToolTip.text: Format.literal(channel.entry.notice)
                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
            }

            // Range toggle flag: opens the night-min / day-max bars below.
            Item {
                visible: channel.entry.hasLimits && channel.entry.minPct >= 0 && channel.entry.maxPct >= 0
                implicitWidth: rangeFlag.implicitWidth
                implicitHeight: rangeFlag.implicitHeight

                CasioFlag {
                    id: rangeFlag

                    style: root.style
                    text: channel.entry.minPct + "-" + channel.entry.maxPct
                    lit: channel.entry.limitsOpen
                    interactive: root.client.isConnected && channel.entry.hasLimits
                    hovered: rangeHover.containsMouse
                }
                KeyTarget {
                    id: rangeHover

                    anchors.fill: parent
                    hoverEnabled: true
                    name: Tr.srI18ndc(root.domain, "@action:button", "Limits for %1: %2%–%3%", channel.entry.name,
                                 channel.entry.minPct, channel.entry.maxPct)
                    ring: root.style.ink
                    onActivated: channel.entry.toggleLimits()
                }
            }

            CasioDigits {
                style: root.style
                size: root.style.digitMedium
                text: Casio.numberText(channel.entry.known ? channel.entry.percent : null, 3)
                Accessible.name: channel.entry.known ? channel.entry.name + ": " + channel.entry.valueText
                                                     : channel.entry.spokenName
            }
            Text {
                Layout.alignment: Qt.AlignBottom
                text: ("%").toLocaleUpperCase()
                textFormat: Text.PlainText
                font: root.style.cap(root.style.sizeBody)
                color: root.style.inkMuted
            }
        }

        CasioBar {
            Layout.fillWidth: true
            style: root.style
            value: channel.entry.percent
            minPct: channel.entry.minPct
            maxPct: channel.entry.maxPct
            targetPct: Math.round(channel.entry.target)
            interactive: channel.entry.controllable
            accessibleName: channel.entry.spokenName
            onCommitted: value => channel.entry.request(value)
        }

        ColumnLayout {
            Layout.fillWidth: true
            visible: channel.entry.hasLimits && channel.entry.limitsOpen && channel.entry.minPct >= 0 && channel.entry.maxPct >= 0
            spacing: root.style.gap

            RowLayout {
                Layout.fillWidth: true
                spacing: root.style.gap

                Text {
                    Layout.preferredWidth: root.style.snap(root.style.unit * 2.4)
                    text: Tr.srI18ndc(root.domain, "Night minimum boundary, compact", "MIN").toLocaleUpperCase()
                    textFormat: Text.PlainText
                    font: root.style.cap(root.style.sizeCap)
                    color: root.style.inkMuted
                }
                CasioBar {
                    id: minBar

                    Layout.fillWidth: true
                    style: root.style
                    from: 0
                    to: Math.max(0, maxBar.shown)
                    value: channel.entry.minPct
                    interactive: root.client.isConnected && channel.entry.hasLimits
                    accessibleName: Tr.srI18ndc(root.domain, "Night minimum boundary", "Night minimum")
                    onCommitted: v => channel.entry.setMin(v)
                }
                Text {
                    Layout.preferredWidth: root.style.snap(root.style.unit * 2.2)
                    horizontalAlignment: Text.AlignRight
                    text: Format.percent(minBar.shown).toLocaleUpperCase()
                    textFormat: Text.PlainText
                    font: root.style.cap(root.style.sizeCap)
                    color: root.style.ink
                }
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: root.style.gap

                Text {
                    Layout.preferredWidth: root.style.snap(root.style.unit * 2.4)
                    text: Tr.srI18ndc(root.domain, "Day maximum boundary, compact", "MAX").toLocaleUpperCase()
                    textFormat: Text.PlainText
                    font: root.style.cap(root.style.sizeCap)
                    color: root.style.inkMuted
                }
                CasioBar {
                    id: maxBar

                    Layout.fillWidth: true
                    style: root.style
                    from: Math.min(100, minBar.shown)
                    to: 100
                    value: channel.entry.maxPct
                    interactive: root.client.isConnected && channel.entry.hasLimits
                    accessibleName: Tr.srI18ndc(root.domain, "Day maximum boundary", "Day maximum")
                    onCommitted: v => channel.entry.setMax(v)
                }
                Text {
                    Layout.preferredWidth: root.style.snap(root.style.unit * 2.2)
                    horizontalAlignment: Text.AlignRight
                    text: Format.percent(maxBar.shown).toLocaleUpperCase()
                    textFormat: Text.PlainText
                    font: root.style.cap(root.style.sizeCap)
                    color: root.style.ink
                }
            }
        }

        ProblemNote {
            Layout.fillWidth: true
            entry: channel.entry
            ink: root.style.ink
            family: root.style.cap(root.style.sizeCap).family
            pixelSize: root.style.cap(root.style.sizeCap).pixelSize
            capitals: true
            radius: 1
        }
    }

    CasioBezel {
        id: bezel

        anchors.left: parent.left
        anchors.right: parent.right
        style: root.style
        title: Tr.srI18nd(root.domain, "Displays")
        trailing: list.count > 1
            ? Tr.srI18ndc(root.domain, "Number of display channels", "%1 CH", list.count) : ""

        ChannelRow {
            entry: all
            visible: root.showAllDisplays
            hasOverride: all.manual
            stateText: all.stateShort.toLocaleUpperCase()
        }

        Repeater {
            model: list.count

            delegate: ChannelRow {
                id: display

                required property int index
                entry: DisplayRowModel {
                    displays: list
                    index: display.index
                }

                hasOverride: entry.manual || entry.held
                stateText: entry.stateShort.toLocaleUpperCase()
            }
        }
    }
}
