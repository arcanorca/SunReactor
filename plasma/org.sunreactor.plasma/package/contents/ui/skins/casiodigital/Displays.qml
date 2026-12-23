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

import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.sunreactor.plasma

import "../../engine"
import "../../modules"
import "Casio.js" as Casio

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

        property string name: ""
        property int percent: -1
        property int minPct: -1
        property int maxPct: -1
        property int targetPct: -1
        property bool controllable: true
        property bool hasOverride: false
        property bool hasLimits: false
        property bool limitsOpen: false
        property string stateText: ""
        property string notice: ""

        signal requested(int percent)
        signal limitsRequested(int minPct, int maxPct)
        signal limitsToggled()
        signal clearRequested()

        Layout.fillWidth: true
        spacing: root.style.gap

        RowLayout {
            Layout.fillWidth: true
            spacing: root.style.gap

            Text {
                Layout.fillWidth: true
                text: channel.name
                textFormat: Text.PlainText
                font: root.style.cap(root.style.sizeCap * 1.15)
                color: root.style.ink
                elide: Text.ElideRight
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
                MouseArea {
                    anchors.fill: parent
                    enabled: channel.hasOverride && root.client.isConnected
                    cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
                    onClicked: channel.clearRequested()
                }
                HoverHandler {
                    id: stateFlagHover
                }
                QQC2.ToolTip.visible: stateFlagHover.hovered && channel.notice.length > 0
                QQC2.ToolTip.text: channel.notice
                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
            }

            // Range toggle flag: opens the night-min / day-max bars below.
            Item {
                visible: channel.hasLimits && channel.minPct >= 0 && channel.maxPct >= 0
                implicitWidth: rangeFlag.implicitWidth
                implicitHeight: rangeFlag.implicitHeight

                CasioFlag {
                    id: rangeFlag

                    style: root.style
                    text: channel.minPct + "-" + channel.maxPct
                    lit: channel.limitsOpen
                    interactive: root.client.isConnected && channel.hasLimits
                    hovered: rangeHover.containsMouse
                }
                MouseArea {
                    id: rangeHover

                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: channel.limitsToggled()
                }
            }

            CasioDigits {
                style: root.style
                size: root.style.digitMedium
                text: Casio.numberText(channel.percent, 3)
                Accessible.name: channel.name + ": " + (channel.percent >= 0 ? channel.percent + "%" : "")
            }
            Text {
                Layout.alignment: Qt.AlignBottom
                text: "%"
                textFormat: Text.PlainText
                font: root.style.cap(root.style.sizeBody)
                color: root.style.inkMuted
            }
        }

        CasioBar {
            Layout.fillWidth: true
            style: root.style
            value: channel.percent
            minPct: channel.minPct
            maxPct: channel.maxPct
            targetPct: channel.targetPct
            interactive: channel.controllable
            accessibleName: channel.name
            onCommitted: value => channel.requested(value)
        }

        ColumnLayout {
            Layout.fillWidth: true
            visible: channel.hasLimits && channel.limitsOpen && channel.minPct >= 0 && channel.maxPct >= 0
            spacing: root.style.gap

            RowLayout {
                Layout.fillWidth: true
                spacing: root.style.gap

                Text {
                    Layout.preferredWidth: root.style.snap(root.style.unit * 2.4)
                    text: i18ndc(root.domain, "Night minimum boundary, compact", "MIN")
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
                    value: channel.minPct
                    interactive: root.client.isConnected && channel.hasLimits
                    accessibleName: i18ndc(root.domain, "Night minimum boundary", "Night minimum")
                    onCommitted: v => channel.limitsRequested(Math.min(v, channel.maxPct), channel.maxPct)
                }
                Text {
                    Layout.preferredWidth: root.style.snap(root.style.unit * 2.2)
                    horizontalAlignment: Text.AlignRight
                    text: minBar.shown + "%"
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
                    text: i18ndc(root.domain, "Day maximum boundary, compact", "MAX")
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
                    value: channel.maxPct
                    interactive: root.client.isConnected && channel.hasLimits
                    accessibleName: i18ndc(root.domain, "Day maximum boundary", "Day maximum")
                    onCommitted: v => channel.limitsRequested(channel.minPct, Math.max(v, channel.minPct))
                }
                Text {
                    Layout.preferredWidth: root.style.snap(root.style.unit * 2.2)
                    horizontalAlignment: Text.AlignRight
                    text: maxBar.shown + "%"
                    textFormat: Text.PlainText
                    font: root.style.cap(root.style.sizeCap)
                    color: root.style.ink
                }
            }
        }
    }

    CasioBezel {
        id: bezel

        anchors.left: parent.left
        anchors.right: parent.right
        style: root.style
        title: i18nd(root.domain, "Displays")
        trailing: list.count > 1
            ? i18ndc(root.domain, "Number of display channels", "%1 CH", list.count) : ""

        ChannelRow {
            visible: root.showAllDisplays
            name: all.name
            percent: all.percent
            controllable: root.client.isConnected
            hasOverride: all.manual
            stateText: all.manual
                ? i18ndc(root.domain, "Tag: this brightness was set by hand", "MAN") : ""
            onRequested: value => all.request(value)
            onClearRequested: all.clear()
        }

        Repeater {
            model: list.count

            delegate: ChannelRow {
                id: display

                required property int index
                readonly property DisplayRowModel entry: DisplayRowModel {
                    displays: list
                    index: display.index
                }


                name: entry.logicalId
                percent: entry.percent
                minPct: entry.minPct
                maxPct: entry.maxPct
                targetPct: Math.round(entry.target)
                controllable: entry.controllable
                hasLimits: entry.hasLimits
                limitsOpen: entry.limitsOpen
                hasOverride: entry.manual || entry.held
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

                onRequested: value => entry.request(value)
                onLimitsToggled: entry.toggleLimits()
                onLimitsRequested: (lo, hi) => entry.setLimits(lo, hi)
                onClearRequested: entry.clear()
            }
        }
    }
}
