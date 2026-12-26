/*
 * One display in the brightness list: its root.entry.name above a tall pill slider, the
 * value on the slider's right, and the small gray controls. Auto gives a value
 * set by hand back to the curve; Range opens the day-maximum and night-minimum
 * sliders underneath. A hairline separates it from the next row.
 *
 *   Name                                     [Auto] [Range 15–60 ▾]
 *   ████████████████████████████░░░░░░░░░░░░  39%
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

Item {
    id: root

    required property DisplayRowModel entry
    required property MacStyle style
    /*! The translation domain of the widget (ModuleSettings.domain). */
    required property string domain
    property bool hasOverride: false
    /*! Short state word in the name row ("Off", "No link", "Manual"); empty for none. */
    property string stateText: ""
    property color stateTone: style.inkSecondary
    property bool divided: false


    readonly property bool hasValue: root.entry.percent >= 0

    implicitWidth: 0
    implicitHeight: body.implicitHeight + 2 * style.snap(7)

    ColumnLayout {
        id: body

        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.leftMargin: root.style.padRow
        anchors.rightMargin: root.style.padRow
        anchors.topMargin: root.style.snap(7)
        spacing: root.style.snap(3)

        // --- name row -----------------------------------------------------
        RowLayout {
            Layout.fillWidth: true
            spacing: root.style.gap

            Text {
                Layout.fillWidth: true
                Layout.minimumWidth: 0
                Layout.preferredWidth: 0
                text: root.entry.name
                textFormat: Text.PlainText
                font: root.style.caption
                color: root.style.inkSecondary
                // The name tells the rows apart: it wraps before it is cut.
                wrapMode: Text.Wrap
                maximumLineCount: 3
                elide: Text.ElideMiddle
                opacity: root.entry.controllable ? 1 : 0.6

                ElideTip {
                    theme: root.style.theme
                }
            }

            Text {
                visible: root.stateText.length > 0
                text: root.stateText
                textFormat: Text.PlainText
                font: root.style.captionMedium
                color: root.stateTone

                HoverHandler {
                    id: stateHover
                }

                QQC2.ToolTip.visible: stateHover.hovered && root.entry.notice.length > 0
                QQC2.ToolTip.text: Format.literal(root.entry.notice)
                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
            }

            Chip {
                visible: root.hasOverride
                style: root.style
                text: Tr.srI18ndc(root.domain,
                             "Return to automatic solar tracking", "Auto")
                onClicked: root.entry.clear()
            }

            Chip {
                visible: root.entry.hasLimits
                style: root.style
                chevron: true
                open: root.entry.limitsOpen
                text: Tr.srI18ndc(root.domain,
                             "Range button: the automatic minimum and maximum", "Range %1–%2",
                             root.entry.minPct, root.entry.maxPct)
                onClicked: root.entry.toggleLimits()
            }
        }

        // --- slider and value -------------------------------------------------
        RowLayout {
            Layout.fillWidth: true
            spacing: root.style.snap(10)

            DisplaySlider {
                id: fader

                Layout.fillWidth: true
                style: root.style
                percent: root.entry.percent
                enabled: root.entry.controllable && root.hasValue
                Accessible.name: root.entry.spokenName
                Accessible.description: root.hasValue
                    ? Tr.srI18ndc(root.domain, "Brightness percentage", "%1%", root.entry.percent)
                    : Tr.srI18ndc(root.domain, "No value is known yet", "—")

                onRequested: p => root.entry.request(p)
            }

            Text {
                Layout.preferredWidth: Math.max(implicitWidth, root.style.snap(38))
                horizontalAlignment: Text.AlignRight
                text: root.hasValue ? Format.percent(root.entry.percent) : "—"
                textFormat: Text.PlainText
                font: root.style.value
                color: root.hasValue ? root.style.ink : root.style.inkSecondary
            }
        }

        // --- automatic range: day maximum and night minimum -----------------
        ColumnLayout {
            Layout.fillWidth: true
            visible: root.entry.hasLimits && root.entry.limitsOpen
            spacing: root.style.snap(6)

            RowLayout {
                Layout.fillWidth: true
                spacing: root.style.snap(10)

                Text {
                    Layout.preferredWidth: root.style.snap(58)
                    text: Tr.srI18ndc(root.domain, "Day maximum boundary", "Day max")
                    textFormat: Text.PlainText
                    font: root.style.caption
                    color: root.style.inkSecondary
                }
                DisplaySlider {
                    id: dayMax

                    Layout.fillWidth: true
                    style: root.style
                    trackHeight: root.style.snap(18)
                    showSun: false
                    enabled: root.entry.controllable && root.entry.hasLimits
                    percent: root.entry.maxPct
                    from: Math.round(nightMin.value)
                    onRequested: p => root.entry.setMax(p)
                    Accessible.name: Tr.srI18ndc(root.domain, "Day maximum boundary", "Day maximum")
                }
                Text {
                    Layout.preferredWidth: root.style.snap(30)
                    horizontalAlignment: Text.AlignRight
                    text: Format.percent(Math.round(dayMax.value))
                    textFormat: Text.PlainText
                    font: root.style.caption
                    color: root.style.ink
                }
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: root.style.snap(10)

                Text {
                    Layout.preferredWidth: root.style.snap(58)
                    text: Tr.srI18ndc(root.domain, "Night minimum boundary", "Night min")
                    textFormat: Text.PlainText
                    font: root.style.caption
                    color: root.style.inkSecondary
                }
                DisplaySlider {
                    id: nightMin

                    Layout.fillWidth: true
                    style: root.style
                    trackHeight: root.style.snap(18)
                    showSun: false
                    enabled: root.entry.controllable && root.entry.hasLimits
                    percent: root.entry.minPct
                    to: Math.round(dayMax.value)
                    onRequested: p => root.entry.setMin(p)
                    Accessible.name: Tr.srI18ndc(root.domain, "Night minimum boundary", "Night minimum")
                }
                Text {
                    Layout.preferredWidth: root.style.snap(30)
                    horizontalAlignment: Text.AlignRight
                    text: Format.percent(Math.round(nightMin.value))
                    textFormat: Text.PlainText
                    font: root.style.caption
                    color: root.style.ink
                }
            }
        }

        ProblemNote {
            Layout.fillWidth: true
            entry: root.entry
            ink: root.style.ink
            tone: root.style.inkSecondary
            family: root.style.caption.family
            pixelSize: root.style.caption.pixelSize
            radius: root.style.snap(6)
        }
    }

    // The separator is indented to the text, like an inset list's.
    Rectangle {
        visible: root.divided
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        anchors.leftMargin: root.style.padRow
        height: root.style.hairline
        color: root.style.separator
    }
}
