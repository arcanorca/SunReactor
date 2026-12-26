/*
 * One display as a channel strip:
 *
 *   01  mi-monitor                              [MAN] [AUTO]   39 %
 *       ├────┼────┼────┼────┼────┼────┼────┼────┼────┼────┤
 *       ══════════════▮═════════▽════════════════════════   fader
 *       TARGET 41 · APPLIED 39                       RANGE 1–50 ▾
 *
 * The fader writes a manual override (throttled for DDC/CI); the triangle is
 * where the automatic curve wants to be; the range opens the day-maximum /
 * night-minimum faders. Knows nothing about the daemon: it reports what the
 * user asked for and the Displays module decides what that means. Unknown
 * values stay "—" and the fader shows no thumb.
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import QtQuick.Layouts

import "../../components"
import "../../modules"
import "../../Format.js" as Format

ColumnLayout {
    id: root

    required property DisplayRowModel entry
    required property InstrumentStyle style
    property string channel: ""
    property bool hasOverride: false
    property real overrideUntil: 0
    /*! Short state tag ("OFF", "NO LINK", "MAN"), empty for none. */
    property string stateText: ""
    property color stateTone: style.warning


    readonly property string domain: "plasma_applet_org.sunreactor.plasma"
    readonly property bool hasValue: root.entry.percent >= 0

    spacing: style.snap(style.gap * 0.5)
    Layout.fillWidth: true

    RowCommit {
        target: fader
        entry: root.entry
    }

    RowCommit {
        target: minFader
        entry: root.entry
        field: "minPct"
    }

    RowCommit {
        target: maxFader
        entry: root.entry
        field: "maxPct"
    }

    TextMetrics {
        id: channelMetrics
        font: root.style.dataSmallFont
        text: Tr.srI18ndc(root.domain, "Channel label of the master fader for every display", "All").toLocaleUpperCase()
    }

    readonly property real indent: style.snap(channelMetrics.width + style.gap2)

    // --- name row ------------------------------------------------------------------
    RowLayout {
        Layout.fillWidth: true
        spacing: root.style.gap

        Text {
            Layout.preferredWidth: root.indent - root.style.gap
            Layout.alignment: Qt.AlignBaseline
            text: root.channel
            textFormat: Text.PlainText
            font: root.style.dataSmallFont
            color: root.style.inkMuted
        }

        Text {
            Layout.fillWidth: true
            Layout.minimumWidth: 0
            Layout.preferredWidth: 0
            Layout.alignment: Qt.AlignBaseline
            text: root.entry.name
            textFormat: Text.PlainText
            font: root.style.bodyFont
            color: root.entry.controllable ? root.style.ink : root.style.inkMuted
            elide: Text.ElideMiddle

            ElideTip {
                theme: root.style.theme
            }
        }

        Tag {
            Layout.alignment: Qt.AlignVCenter
            visible: root.stateText.length > 0
            style: root.style
            text: root.stateText
            tone: root.stateTone
            filled: root.hasOverride
        }

        Text {
            Layout.alignment: Qt.AlignBaseline
            visible: root.hasOverride && root.overrideUntil > 0
            text: Tr.srI18ndc(root.domain, "Placeholder is a time of day", "Until %1", Format.timeText(root.overrideUntil)).toLocaleUpperCase()
            textFormat: Text.PlainText
            font: root.style.legendFont
            color: root.style.inkMuted
        }

        PushButton {
            Layout.alignment: Qt.AlignVCenter
            visible: root.hasOverride
            style: root.style
            text: Tr.srI18ndc(root.domain, "Return to automatic solar tracking", "Auto")
            onClicked: root.entry.clear()
        }

        Row {
            Layout.alignment: Qt.AlignBaseline
            Layout.leftMargin: root.style.gap
            spacing: root.style.snap(root.style.gap * 0.5)

            Digits {
                id: valueDigits

                style: root.style
                size: Math.round(root.style.sizeMid * 0.74)
                font: root.style.midFont
                text: root.hasValue ? String(root.entry.percent) : "--"
                color: !root.hasValue ? root.style.inkMuted
                    : (fader.pressed || fader.visualFocus ? root.style.accent : root.style.ink)
            }

            Text {
                anchors.baseline: valueDigits.baseline
                text: ("%").toLocaleUpperCase()
                textFormat: Text.PlainText
                font: root.style.legendFont
                color: root.style.inkMuted
            }
        }
    }

    // --- fader ---------------------------------------------------------------------
    Fader {
        id: fader

        Layout.fillWidth: true
        Layout.leftMargin: root.indent
        style: root.style
        known: root.hasValue
        enabled: root.entry.controllable && root.hasValue
        target: root.entry.target
        limitMin: root.entry.hasLimits ? root.entry.minPct : -1
        limitMax: root.entry.hasLimits ? root.entry.maxPct : -1
        value: root.hasValue ? root.entry.percent : 0

        Accessible.name: root.entry.spokenName
        Accessible.description: root.hasValue ? Tr.srI18ndc(root.domain, "Brightness percentage", "%1%", root.entry.percent)
                                              : Tr.srI18ndc(root.domain, "No value is known yet", "—")
    }

    // --- legend row ------------------------------------------------------------------
    RowLayout {
        Layout.fillWidth: true
        Layout.leftMargin: root.indent
        spacing: root.style.gap2

        Text {
            Layout.fillWidth: true
            Layout.alignment: Qt.AlignVCenter
            visible: root.entry.notice.length > 0 && root.entry.reason.length === 0
            text: root.entry.notice.toLocaleUpperCase()
            textFormat: Text.PlainText
            font: root.style.legendFont
            color: root.style.warning
            elide: Text.ElideRight
        }

        Row {
            Layout.alignment: Qt.AlignVCenter
            spacing: root.style.gap
            visible: root.entry.notice.length === 0 && root.entry.target >= 0

            Text {
                anchors.baseline: targetValue.baseline
                text: Tr.srI18ndc(root.domain, "Strip legend: where the automatic curve is now", "Target").toLocaleUpperCase()
                textFormat: Text.PlainText
                font: root.style.legendFont
                color: root.style.inkMuted
            }
            Text {
                id: targetValue
                text: String(Math.round(root.entry.target))
                textFormat: Text.PlainText
                font: root.style.dataSmallFont
                color: root.style.accent2Ink
            }
        }

        Row {
            Layout.alignment: Qt.AlignVCenter
            spacing: root.style.gap
            visible: root.entry.notice.length === 0 && root.entry.applied >= 0 && root.entry.applied !== root.entry.percent

            Text {
                anchors.baseline: appliedValue.baseline
                text: Tr.srI18ndc(root.domain, "Strip legend: what the daemon last wrote", "Applied").toLocaleUpperCase()
                textFormat: Text.PlainText
                font: root.style.legendFont
                color: root.style.inkMuted
            }
            Text {
                id: appliedValue
                text: String(root.entry.applied)
                textFormat: Text.PlainText
                font: root.style.dataSmallFont
                color: root.style.ink
            }
        }

        Text {
            Layout.alignment: Qt.AlignVCenter
            visible: root.entry.notice.length === 0 && !root.hasValue
            text: Tr.srI18ndc(root.domain, "Strip legend: the display has not reported a value", "No reading").toLocaleUpperCase()
            textFormat: Text.PlainText
            font: root.style.legendFont
            color: root.style.inkMuted
        }

        Item {
            Layout.fillWidth: true
            visible: root.entry.notice.length === 0
        }

        Tag {
            Layout.alignment: Qt.AlignVCenter
            visible: root.entry.hasLimits
            style: root.style
            interactive: true
            bare: !root.entry.limitsOpen
            filled: root.entry.limitsOpen
            tone: root.entry.limitsOpen ? root.style.ink : root.style.inkMuted
            text: Tr.srI18ndc(root.domain, "Strip control: automatic range, opens the limit faders", "Range %1–%2 %3",
                         root.entry.minPct, root.entry.maxPct, root.entry.limitsOpen ? "▴" : "▾")
            Accessible.name: Tr.srI18ndc(root.domain, "Range limits", "%1%–%2%", root.entry.minPct, root.entry.maxPct)
            onClicked: root.entry.toggleLimits()
        }
    }

    // --- limits: day maximum and night minimum ------------------------------------------
    GridLayout {
        Layout.fillWidth: true
        Layout.leftMargin: root.indent
        Layout.topMargin: root.style.gap
        visible: root.entry.hasLimits && root.entry.limitsOpen
        columns: 3
        columnSpacing: root.style.gap2
        rowSpacing: root.style.gap

        Text {
            Layout.alignment: Qt.AlignVCenter
            text: Tr.srI18ndc(root.domain, "Day maximum boundary", "Day max").toLocaleUpperCase()
            textFormat: Text.PlainText
            font: root.style.legendFont
            color: root.style.inkMuted
        }
        Fader {
            id: maxFader

            Layout.fillWidth: true
            style: root.style
            showScale: false
            enabled: root.entry.controllable && root.entry.hasLimits
            from: Math.max(0, Math.round(minFader.value))
            to: 100
            value: root.entry.maxPct >= 0 ? root.entry.maxPct : 100
            Accessible.name: Tr.srI18ndc(root.domain, "Day maximum boundary", "Day maximum")
        }
        Text {
            Layout.alignment: Qt.AlignVCenter
            Layout.minimumWidth: limitMetrics.width
            horizontalAlignment: Text.AlignRight
            text: Math.round(maxFader.value)
            textFormat: Text.PlainText
            font: root.style.dataSmallFont
            color: root.style.ink
        }

        Text {
            Layout.alignment: Qt.AlignVCenter
            text: Tr.srI18ndc(root.domain, "Night minimum boundary", "Night min").toLocaleUpperCase()
            textFormat: Text.PlainText
            font: root.style.legendFont
            color: root.style.inkMuted
        }
        Fader {
            id: minFader

            Layout.fillWidth: true
            style: root.style
            showScale: false
            enabled: root.entry.controllable && root.entry.hasLimits
            from: 0
            to: Math.min(100, Math.round(maxFader.value))
            value: root.entry.minPct >= 0 ? root.entry.minPct : 0
            Accessible.name: Tr.srI18ndc(root.domain, "Night minimum boundary", "Night minimum")
        }
        Text {
            Layout.alignment: Qt.AlignVCenter
            Layout.minimumWidth: limitMetrics.width
            horizontalAlignment: Text.AlignRight
            text: Math.round(minFader.value)
            textFormat: Text.PlainText
            font: root.style.dataSmallFont
            color: root.style.ink
        }

        TextMetrics {
            id: limitMetrics
            font: root.style.dataSmallFont
            text: "100"
        }
    }

    ProblemNote {
        Layout.fillWidth: true
        entry: root.entry
        Layout.leftMargin: root.indent
        ink: root.style.ink
        tone: root.style.warning
        family: root.style.legendFont.family
        pixelSize: root.style.legendFont.pixelSize
    }
}
