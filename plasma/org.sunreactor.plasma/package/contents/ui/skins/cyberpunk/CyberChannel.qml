/*
 * One display's row in the Displays panel, cyberpunk. Line one: the channel, the
 * root.entry.name (it elides first), the state tag and the value in brackets. Line two: the
 * slanted-cell bar, with the automatic root.entry.target and range in tiny type at its right
 * end. The root.entry.target is left out when the curve asks for what is already root.entry.applied.
 * The master row (all displays, no channel) is the bar alone. A ruled row sits
 * under a hairline: the rows share one panel.
 *
 *   01 MI-MONITOR                            MAN [39%]
 *   ▰▰▰▰▰▰▰▰▰▰▰▰▱▱▱▱▱▱▱▱▱▱▱▱▱▱▱▱▱▱▱▱   TARGET [41] RANGE [15–60]
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import "../../components"
import "../../modules"
import org.kde.kirigami as Kirigami
import "../../Format.js" as Format

ColumnLayout {
    id: root

    required property DisplayRowModel entry
    required property CyberStyle style
    property string domain: ""
    property string channel: ""
    property bool hasOverride: false
    property string stateText: ""
    property color stateTone: style.red
    property bool canClear: false
    /*! A hairline above the row: the row follows another one in the panel. */
    property bool ruled: false

    readonly property bool master: channel.length === 0
    readonly property bool showTarget: !master && root.entry.target >= 0 && Math.round(root.entry.target) !== root.entry.applied
    readonly property bool showRange: !master && root.entry.hasLimits && root.entry.minPct >= 0 && root.entry.maxPct >= 0


    spacing: style.gap * 0.5

    Rectangle {
        visible: root.ruled
        Layout.fillWidth: true
        Layout.topMargin: root.style.gap * 0.5
        implicitHeight: root.style.hairline
        color: root.style.ruleFaint
    }

    RowLayout {
        Layout.fillWidth: true
        spacing: root.style.gap

        Text {
            visible: !root.master
            text: root.channel
            textFormat: Text.PlainText
            font: root.style.techFont
            color: root.style.cyan
        }
        Text {
            // The name gives way first: it elides rather than push the value off the row.
            Layout.fillWidth: true
            Layout.minimumWidth: 0
            Layout.preferredWidth: 0
            text: root.master ? root.entry.name.toLocaleUpperCase() : root.entry.name.toUpperCase()
            textFormat: Text.PlainText
            font: root.style.headFont
            color: root.style.ink
            elide: Text.ElideMiddle

            ElideTip {
                theme: root.style.theme
            }
        }
        Text {
            visible: root.stateText.length > 0
            text: root.stateText.toLocaleUpperCase()
            textFormat: Text.PlainText
            font: root.style.labelFont
            color: root.stateTone

            HoverHandler {
                id: stateHover
            }

            QQC2.ToolTip.visible: stateHover.hovered && root.entry.notice.length > 0
            QQC2.ToolTip.text: Format.literal(root.entry.notice)
            QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay

            KeyTarget {
                anchors.fill: parent
                enabled: root.canClear
                name: Tr.srI18ndc(root.entry.displays.settings.domain, "@action:button", "Automatic brightness for %1",
                             root.entry.name)
                ring: root.style.cyan
                onActivated: root.entry.clear()
            }
        }
        Bracket {
            style: root.style
            value: root.entry.percent >= 0 ? Format.percent(root.entry.percent) : "--"
            font: root.style.figFont
            color: root.style.ink
            bracketColor: root.style.muted
        }
    }

    RowLayout {
        Layout.fillWidth: true
        spacing: root.style.gap

        CellBar {
            Layout.fillWidth: true
            style: root.style
            value: root.entry.percent
            target: root.entry.target
            minMark: root.entry.hasLimits ? root.entry.minPct : -1
            maxMark: root.entry.hasLimits ? root.entry.maxPct : -1
            interactive: root.entry.controllable
            litColor: root.hasOverride ? root.style.red : root.style.yellow
            accessibleName: root.entry.spokenName
            onCommitted: v => root.entry.request(v)
        }

        // The tiny readouts at the bar's right end; each drops out when it adds nothing.
        RowLayout {
            visible: root.showTarget || root.showRange
            Layout.alignment: Qt.AlignVCenter
            spacing: root.style.gap

            Text {
                visible: root.showTarget
                Layout.alignment: Qt.AlignVCenter
                text: root.domain.length > 0
                    ? Tr.srI18ndc(root.domain, "Label before the automatic target value", "TARGET") : "TARGET"
                textFormat: Text.PlainText
                font: root.style.tinyFont
                color: root.style.muted
            }
            Bracket {
                visible: root.showTarget
                Layout.alignment: Qt.AlignVCenter
                style: root.style
                value: String(Math.round(root.entry.target))
                font: root.style.tinyFont
                color: root.style.cyan
                bracketColor: root.style.muted
            }
            Text {
                visible: root.showRange
                Layout.alignment: Qt.AlignVCenter
                text: root.domain.length > 0
                    ? Tr.srI18ndc(root.domain, "Label before the automatic minimum and maximum", "RANGE") : "RANGE"
                textFormat: Text.PlainText
                font: root.style.tinyFont
                color: root.entry.limitsOpen ? root.style.cyan : root.style.muted
            }
            Item {
                visible: root.showRange
                Layout.alignment: Qt.AlignVCenter
                implicitWidth: rangeBracket.implicitWidth
                implicitHeight: rangeBracket.implicitHeight

                Bracket {
                    id: rangeBracket

                    style: root.style
                    value: root.entry.minPct + "–" + root.entry.maxPct
                    font: root.style.tinyFont
                    color: root.entry.limitsOpen ? root.style.cyan : root.style.ink
                    bracketColor: root.entry.limitsOpen ? root.style.cyan : root.style.muted
                }

                KeyTarget {
                    anchors.fill: parent
                    name: Tr.srI18ndc(root.entry.displays.settings.domain, "@action:button", "Limits for %1: %2%–%3%",
                                 root.entry.name, root.entry.minPct, root.entry.maxPct)
                    ring: root.style.cyan
                    onActivated: root.entry.toggleLimits()
                }
            }
        }
    }

    ColumnLayout {
        visible: root.showRange && root.entry.limitsOpen
        Layout.fillWidth: true
        spacing: root.style.gap * 0.5

        RowLayout {
            Layout.fillWidth: true
            spacing: root.style.gap

            Text {
                Layout.preferredWidth: root.style.snap(root.style.unit * 2.8)
                text: root.domain.length > 0
                    ? Tr.srI18ndc(root.domain, "Night minimum boundary, compact", "MIN") : "MIN"
                textFormat: Text.PlainText
                font: root.style.tinyFont
                color: root.style.cyan
            }
            CellBar {
                id: minBar

                Layout.fillWidth: true
                style: root.style
                from: 0
                to: Math.max(0, maxBar.shown)
                value: root.entry.minPct
                interactive: root.entry.controllable && root.showRange
                litColor: root.style.cyan
                accessibleName: root.domain.length > 0
                    ? Tr.srI18ndc(root.domain, "Night minimum boundary", "Night minimum") : "Night minimum"
                onCommitted: v => root.entry.setMin(v)
            }
            Bracket {
                style: root.style
                value: Format.percent(minBar.shown)
                font: root.style.tinyFont
                color: root.style.ink
                bracketColor: root.style.muted
            }
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: root.style.gap

            Text {
                Layout.preferredWidth: root.style.snap(root.style.unit * 2.8)
                text: root.domain.length > 0
                    ? Tr.srI18ndc(root.domain, "Day maximum boundary, compact", "MAX") : "MAX"
                textFormat: Text.PlainText
                font: root.style.tinyFont
                color: root.style.cyan
            }
            CellBar {
                id: maxBar

                Layout.fillWidth: true
                style: root.style
                from: Math.min(100, minBar.shown)
                to: 100
                value: root.entry.maxPct
                interactive: root.entry.controllable && root.showRange
                litColor: root.style.cyan
                accessibleName: root.domain.length > 0
                    ? Tr.srI18ndc(root.domain, "Day maximum boundary", "Day maximum") : "Day maximum"
                onCommitted: v => root.entry.setMax(v)
            }
            Bracket {
                style: root.style
                value: Format.percent(maxBar.shown)
                font: root.style.tinyFont
                color: root.style.ink
                bracketColor: root.style.muted
            }
        }
    }

    ProblemNote {
        Layout.fillWidth: true
        entry: root.entry
        ink: root.style.ink
        tone: root.style.yellow
        family: root.style.tinyFont.family
        pixelSize: root.style.tinyFont.pixelSize
        radius: 0
    }
}
