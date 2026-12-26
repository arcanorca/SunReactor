/*
 * Displays, Nothing: a card with one block per display. The name in small caps
 * with its level in dot numerals, a row of round dots as the slider (the red head
 * is the level), and the target and range in tiny grey mono. A hairline separates
 * the blocks. An override replaces the target line with its badge and AUTO.
 *
 *   DISPLAYS
 *   ALL DISPLAYS                                        44%
 *   ●●●●●●●●●●●●●●●●●●○○○○○○○○○○○○○○○○○○○○○○○○○○○○○○○○
 *   ─────────────────────────────────────────────────────
 *   MI-MONITOR                                          39%
 *   ●●●●●●●●●●●●●●●●●●●○○○○○○○○○○○○○○○○○○○○○○○○○○○○○○○○
 *   TARGET 39 · RANGE 1–50
 *
 * Dragging, clicking and the arrow, Page, Home and End keys write a manual
 * override exactly like the instrument skin does (same client calls, same
 * throttle, same accessible names). AUTO returns one display to the sun; the
 * ALL row sets every display, and its way back is the Automation module's.
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import QtQuick.Layouts
import org.sunreactor.plasma

import "../../components"
import "../../engine"
import "../../modules"
import "../../Format.js" as Format

Rectangle {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property string domain: settings.domain
    readonly property NothingStyle style: NothingStyle {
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

    implicitHeight: content.implicitHeight + 2 * style.pad
    radius: style.radius
    antialiasing: true
    color: style.surface
    border.width: style.hairline
    border.color: style.outline

    Accessible.role: Accessible.Grouping
    Accessible.name: Tr.srI18nd(root.domain, "Displays")

    /*! One block: name and level, the slider, then the target, range and override. */
    component Channel: ColumnLayout {
        id: channel

        required property DisplayRowModel entry
        required property string detail
        property bool hasOverride: false
        property string overrideBadge: ""
        property string accessibleValue: ""
        /*! A hairline above the block, between two displays. */
        property bool ruled: false


        Layout.fillWidth: true
        spacing: root.style.gap * 0.35

        Rectangle {
            visible: channel.ruled
            Layout.fillWidth: true
            Layout.topMargin: root.style.gap * 0.5
            implicitHeight: root.style.hairline
            color: root.style.outline
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: root.style.gap

            Text {
                Layout.fillWidth: true
                text: channel.entry.name
                textFormat: Text.PlainText
                font: root.style.body
                color: channel.entry.controllable ? root.style.ink : root.style.muted
                elide: Text.ElideMiddle

                ElideTip {
                    theme: root.theme
                }
            }

            RowLayout {
                Layout.alignment: Qt.AlignVCenter
                spacing: 2

                Text {
                    Layout.alignment: Qt.AlignBaseline
                    text: channel.entry.percent >= 0 ? String(channel.entry.percent) : "--"
                    textFormat: Text.PlainText
                    font: root.style.dotValue
                    color: channel.entry.percent >= 0 ? root.style.ink : root.style.muted
                }
                Text {
                    Layout.alignment: Qt.AlignBaseline
                    text: ("%").toLocaleUpperCase()
                    textFormat: Text.PlainText
                    font: root.style.label
                    color: root.style.muted
                }
            }
        }

        DotSlider {
            Layout.fillWidth: true
            style: root.style
            value: channel.entry.percent
            enabled: channel.entry.controllable
            accessibleName: channel.entry.spokenName
            accessibleDescription: channel.accessibleValue
            onRequested: percent => channel.entry.request(percent)
        }

        // Only when there is something to say: the master row has no detail line. A
        // manual override replaces the target line with its badge and the way back.
        RowLayout {
            Layout.fillWidth: true
            visible: channel.detail.length > 0 || channel.entry.notice.length > 0 || channel.hasOverride
                || (channel.entry.hasLimits && channel.entry.minPct >= 0 && channel.entry.maxPct >= 0)
            spacing: root.style.gap * 0.5

            Text {
                Layout.fillWidth: true
                text: (channel.entry.notice.length > 0 && channel.entry.reason.length === 0 ? channel.entry.notice
                    : (channel.hasOverride ? channel.overrideBadge : channel.detail)).toLocaleUpperCase()
                textFormat: Text.PlainText
                font: root.style.label
                color: channel.entry.notice.length > 0 ? root.style.accent
                    : (channel.hasOverride ? root.style.ink : root.style.muted)
                elide: Text.ElideRight
            }

            Pill {
                Layout.alignment: Qt.AlignVCenter
                visible: channel.entry.hasLimits && channel.entry.minPct >= 0 && channel.entry.maxPct >= 0
                style: root.style
                active: channel.entry.limitsOpen
                text: Tr.srI18ndc(root.domain, "Range limits", "RANGE %1–%2", channel.entry.minPct, channel.entry.maxPct)
                accessibleDescription: Tr.srI18nd(root.domain, "Open brightness range limits")
                onClicked: channel.entry.toggleLimits()
            }

            Pill {
                Layout.alignment: Qt.AlignVCenter
                visible: channel.hasOverride
                style: root.style
                text: Tr.srI18ndc(root.domain, "Return to automatic solar tracking", "AUTO")
                accessibleDescription: Tr.srI18nd(root.domain, "Return this display to automatic brightness")
                onClicked: channel.entry.clear()
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            visible: channel.entry.hasLimits && channel.entry.limitsOpen && channel.entry.minPct >= 0 && channel.entry.maxPct >= 0
            spacing: root.style.gap * 0.5

            RowLayout {
                Layout.fillWidth: true
                spacing: root.style.gap

                Text {
                    Layout.preferredWidth: root.style.unit * 2.2
                    text: Tr.srI18ndc(root.domain, "Night minimum boundary, compact", "MIN").toLocaleUpperCase()
                    textFormat: Text.PlainText
                    font: root.style.label
                    color: root.style.muted
                }
                DotSlider {
                    id: minDotSlider

                    Layout.fillWidth: true
                    style: root.style
                    from: 0
                    to: Math.max(0, maxDotSlider.shown)
                    value: channel.entry.minPct
                    enabled: channel.entry.controllable && channel.entry.hasLimits && channel.entry.minPct >= 0 && channel.entry.maxPct >= 0
                    accessibleName: Tr.srI18ndc(root.domain, "Night minimum boundary", "Night minimum")
                    onRequested: p => channel.entry.setMin(p)
                }
                Text {
                    Layout.preferredWidth: root.style.unit * 2.0
                    horizontalAlignment: Text.AlignRight
                    text: Format.percent(minDotSlider.shown).toLocaleUpperCase()
                    textFormat: Text.PlainText
                    font: root.style.label
                    color: root.style.ink
                }
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: root.style.gap

                Text {
                    Layout.preferredWidth: root.style.unit * 2.2
                    text: Tr.srI18ndc(root.domain, "Day maximum boundary, compact", "MAX").toLocaleUpperCase()
                    textFormat: Text.PlainText
                    font: root.style.label
                    color: root.style.muted
                }
                DotSlider {
                    id: maxDotSlider

                    Layout.fillWidth: true
                    style: root.style
                    from: Math.min(100, minDotSlider.shown)
                    to: 100
                    value: channel.entry.maxPct
                    enabled: channel.entry.controllable && channel.entry.hasLimits && channel.entry.minPct >= 0 && channel.entry.maxPct >= 0
                    accessibleName: Tr.srI18ndc(root.domain, "Day maximum boundary", "Day maximum")
                    onRequested: p => channel.entry.setMax(p)
                }
                Text {
                    Layout.preferredWidth: root.style.unit * 2.0
                    horizontalAlignment: Text.AlignRight
                    text: Format.percent(maxDotSlider.shown).toLocaleUpperCase()
                    textFormat: Text.PlainText
                    font: root.style.label
                    color: root.style.ink
                }
            }
        }

        ProblemNote {
            Layout.fillWidth: true
            entry: channel.entry
            ink: root.style.ink
            tone: root.style.accent
            family: root.style.label.family
            pixelSize: root.style.label.pixelSize
            capitals: true
            radius: root.style.gap
        }
    }

    ColumnLayout {
        id: content

        x: root.style.pad
        y: root.style.pad
        width: root.width - 2 * root.style.pad
        spacing: root.style.gap

        Text {
            Layout.fillWidth: true
            text: Tr.srI18nd(root.domain, "Displays").toLocaleUpperCase()
            textFormat: Text.PlainText
            font: root.style.heading
            color: root.style.ink
        }

        // --- the master row: every display at once -------------------------------------
        Channel {
            entry: all
            visible: root.showAllDisplays
            detail: ""
            accessibleValue: all.percent >= 0 ? Tr.srI18ndc(root.domain, "Brightness percentage", "%1%", all.percent)
                                          : Tr.srI18ndc(root.domain, "No value is known yet", "—")
        }

        // --- one block per display ------------------------------------------------------
        Repeater {
            model: list.count

            delegate: Channel {
                id: strip

                required property int index
                entry: DisplayRowModel {
                    displays: list
                    index: strip.index
                }


                ruled: root.showAllDisplays || index > 0
                hasOverride: entry.manual || entry.held
                overrideBadge: (entry.held || entry.overrideUntil <= root.client.nowEpochS
                    ? entry.stateText
                    : Tr.srI18ndc(root.domain, "Override badge: set by hand until a time of day", "Manual until %1",
                             Format.timeText(entry.overrideUntil))).toLocaleUpperCase()
                detail: {
                    if (entry.off || entry.unavailable) {
                        return entry.stateText.toLocaleUpperCase();
                    }
                    const aim = entry.target >= 0 ? String(Math.round(entry.target)) : "—";
                    return Tr.srI18ndc(root.domain, "Target of a display, in small caps", "TARGET %1", aim);
                }
                accessibleValue: entry.percent >= 0 ? Tr.srI18ndc(root.domain, "Brightness percentage", "%1%", entry.percent)
                                            : Tr.srI18ndc(root.domain, "No value is known yet", "—")
            }
        }
    }
}
