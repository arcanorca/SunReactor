/*
 * Light cycle, Nothing: today's target as a dotted ring with the 5x7 percentage
 * inside it, the readings beside the ring, and the day below as a sparse dot plot.
 *
 *   TARGET                                   (MI) (LEN) (ALL)
 *   (dotted ring) APPLIED                              39
 *   ( 39%       ) WEATHER                              -5
 *   (  ring     ) RANGE                              1-50
 *   . . . . . . . . . . .     clear-sky dots: the weather cost
 *       o o o o ●             one dot per column, red at now
 *   . . . . . . . . . . .     dotted baseline
 *   00      06      12      18      00
 *
 * Hover scrubs the readings (time, clear-sky target, weather cost) and never
 * sets brightness. The display pills choose which day curve is drawn; ALL
 * overlays every display, the first one in white and the rest in grey.
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import QtQuick.Layouts
import org.sunreactor.plasma

import "../../engine"
import "../../modules"
import "../../Format.js" as Format
import "../../modules/DayCurve.js" as DayCurve

Rectangle {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property string domain: settings.domain
    readonly property NothingStyle style: NothingStyle {
        theme: root.theme
    }

    readonly property bool available: day.available

    CurveModel {
        id: day
        client: root.client
        scrubTime: hover.containsMouse ? hover.time : -1
    }
    property alias selected: day.selected
    /*! The curves drawn: one, or every display for ALL. */
    readonly property var plotted: available ? (day.showAll ? day.curves : [day.current]) : []

    /*! Dot rows of the day plot. */
    readonly property int plotRows: 12
    readonly property int ringDiameter: 19

    readonly property string caption: day.showAll
        ? Tr.srI18ndc(root.domain, "Caption over the plot when every display is plotted", "Today")
        : (day.scrubbing
            ? Tr.srI18ndc(root.domain, "Caption: the time under the pointer", "Target · %1", Format.timeText(day.readTime))
            : Tr.srI18ndc(root.domain, "Caption: what the curve targets right now", "Target"))

    /*! Clock ticks every six local hours: { f: 0..1 along the day, label }. */
    readonly property var ticks: {
        const out = [];
        if (!available) {
            return out;
        }
        const span = Math.max(1, day.t1 - day.t0);
        for (let t = Math.ceil(day.t0 / 3600) * 3600; t <= day.t1; t += 3600) {
            const hour = new Date(t * 1000).getHours();
            if (hour % 6 === 0) {
                out.push({ f: (t - day.t0) / span, label: String(hour).padStart(2, "0") });
            }
        }
        return out;
    }

    implicitHeight: content.implicitHeight + 2 * style.pad
    radius: style.radius
    antialiasing: true
    color: style.surface
    border.width: style.hairline
    border.color: style.outline

    Accessible.role: Accessible.Chart
    Accessible.name: Tr.srI18nd(root.domain, "Today's brightness curve")
    Accessible.description: day.current && day.readTarget >= 0
        ? Tr.srI18ndc(root.domain, "Display name, then the brightness the curve targets now",
                 "%1: %2% now", day.current.monitorId, Math.round(day.readTarget))
        : ""

    TextMetrics {
        id: tickMetrics

        font: root.style.label
        text: "00"
    }

    /*! One reading: a label flush left, its figure flush right. */
    component Reading: RowLayout {
        id: reading

        required property string caption
        required property string value

        Layout.fillWidth: true
        spacing: root.style.gap

        Text {
            Layout.fillWidth: true
            text: reading.caption.toLocaleUpperCase()
            textFormat: Text.PlainText
            font: root.style.label
            color: root.style.muted
            elide: Text.ElideRight
        }
        Text {
            text: reading.value
            textFormat: Text.PlainText
            font: root.style.figure
            color: root.style.ink
        }
    }

    ColumnLayout {
        id: content

        x: root.style.pad
        y: root.style.pad
        width: root.width - 2 * root.style.pad
        spacing: Math.round(root.style.gap * 0.75)

        // --- the caption and the display pills ------------------------------------------
        RowLayout {
            Layout.fillWidth: true
            Layout.minimumWidth: 0
            Layout.preferredWidth: 0
            spacing: root.style.gap * 0.5

            Text {
                Layout.fillWidth: true
                text: root.caption.toLocaleUpperCase()
                textFormat: Text.PlainText
                font: root.style.heading
                color: root.style.ink
                elide: Text.ElideRight
            }

            Repeater {
                model: day.curves.length > 1 ? day.curves.length + 1 : 0

                delegate: Pill {
                    id: channel

                    required property int index

                    readonly property bool isAll: index === day.curves.length
                    readonly property int value: isAll ? -1 : index

                    style: root.style
                    radio: true
                    active: root.selected === value
                    text: isAll ? Tr.srI18ndc(root.domain, "Display selector: every display", "ALL")
                                : DayCurve.shortName(day.curves[index]?.monitorId ?? "", day.curves)
                    accessibleName: isAll ? text : day.curves[index]?.monitorId ?? ""
                    onClicked: root.selected = value
                }
            }
        }

        // --- the dial and the readings beside it ----------------------------------------
        RowLayout {
            Layout.fillWidth: true
            Layout.minimumWidth: 0
            Layout.preferredWidth: 0
            spacing: root.style.gap * 2

            NothingDial {
                id: dial

                Layout.alignment: Qt.AlignVCenter
                style: root.style
                known: day.readTarget >= 0 && !day.showAll
                value: known ? day.readTarget / 100 : 0
                digits: known ? String(Math.round(day.readTarget)) : "--"
            }

            ColumnLayout {
                Layout.fillWidth: true
                Layout.alignment: Qt.AlignVCenter
                visible: !day.showAll
                spacing: root.style.gap * 0.9

                Reading {
                    caption: day.scrubbing
                        ? Tr.srI18ndc(root.domain, "Readout: target with a clear sky, under the pointer", "CLEAR SKY")
                        : Tr.srI18ndc(root.domain, "Readout: brightness the daemon last applied", "APPLIED")
                    value: day.scrubbing
                        ? (day.readClear >= 0 ? String(Math.round(day.readClear)) : "—")
                        : (day.appliedNow >= 0 ? String(day.appliedNow) : "—")
                }

                Reading {
                    caption: Tr.srI18ndc(root.domain, "Readout: brightness the weather takes away", "WEATHER")
                    value: Math.round(day.readCost) >= 1 ? "−" + Math.round(day.readCost) : "0"
                }

                Reading {
                    caption: Tr.srI18ndc(root.domain, "Readout: the display's automatic minimum and maximum", "RANGE")
                    value: day.current ? day.current.minPct + "–" + day.current.maxPct : "—"
                }
            }
        }

        // --- the day: a sparse dot plot ---------------------------------------------------
        Item {
            id: plot

            Layout.fillWidth: true
            Layout.topMargin: root.style.gap * 0.5
            implicitHeight: root.plotRows * root.style.pitch

            DotPlot {
                anchors.fill: parent
                style: root.style
                curves: root.plotted
                t0: day.t0
                t1: day.t1
                nowT: day.nowInDay ? day.now : -1
                rows: root.plotRows
            }

            // Scrub cursor: one hairline under the pointer, only while hovering.
            Rectangle {
                visible: day.scrubbing
                x: root.style.snap(hover.mouseX)
                y: 0
                width: root.style.hairline
                height: plot.height
                color: root.style.theme.alpha(root.style.ink, 0.5)
            }

            MouseArea {
                id: hover

                readonly property real time: day.t0 + Math.max(0, Math.min(1, mouseX / Math.max(1, width)))
                    * (day.t1 - day.t0)

                anchors.fill: parent
                hoverEnabled: true
                // Looking only: a click here must never change brightness.
                acceptedButtons: Qt.NoButton
            }
        }

        // --- hour ticks ----------------------------------------------------------------
        Item {
            Layout.fillWidth: true
            implicitHeight: tickMetrics.height

            Repeater {
                model: root.ticks

                delegate: Text {
                    required property var modelData

                    x: Math.max(0, Math.min(plot.width - implicitWidth,
                                            modelData.f * plot.width - implicitWidth / 2))
                    text: modelData.label.toLocaleUpperCase()
                    textFormat: Text.PlainText
                    font: root.style.label
                    color: root.style.muted
                }
            }
        }
    }
}
