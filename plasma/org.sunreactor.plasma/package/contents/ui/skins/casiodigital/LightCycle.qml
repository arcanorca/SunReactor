/*
 * Light cycle, casiodigital: the day's curve as a chronograph bar graph. Thirty
 * columns of LCD segments cover midnight to midnight, each filled to the target
 * brightness of its half hour; the column of now is lit by the backlight. The
 * hero figure is the target now (seven segments, about 2.4 times the body text),
 * with the clock and what the display actually shows.
 *
 * Several displays: one flag each picks the curve shown. Vector only.
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import QtQuick.Layouts
import QtQuick.Shapes
import org.sunreactor.plasma

import "../../components"
import "../../engine"
import "../../modules"
import "../../Clock.js" as Clock
import "../../modules/DayCurve.js" as DayCurve
import "Casio.js" as Casio

Item {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property CasioStyle style: CasioStyle {
        theme: root.theme
    }
    readonly property bool available: day.available

    CurveModel {
        id: day
        client: root.client
    }
    property alias selected: day.selected
    readonly property var clock: Clock.parts(day.now)

    readonly property int slots: 30
    /*! Target brightness at the middle of each slot, -1 where the day has no sample. */
    readonly property var levels: {
        const out = [];
        const span = Math.max(1, day.t1 - day.t0);
        for (let i = 0; i < slots; ++i) {
            const v = DayCurve.valueAt(day.samples, day.t0 + (i + 0.5) * span / slots, "pct");
            out.push(v < 0 ? -1 : v);
        }
        return out;
    }
    /*! The slot of now, or -1 outside the day. */
    readonly property int nowSlot: day.now >= day.t0 && day.now <= day.t1 && day.t1 > day.t0
        ? Math.min(slots - 1, Math.floor((day.now - day.t0) / (day.t1 - day.t0) * slots)) : -1

    implicitWidth: bezel.implicitWidth
    implicitHeight: bezel.implicitHeight

    CasioBezel {
        id: bezel

        anchors.left: parent.left
        anchors.right: parent.right
        style: root.style
        title: Tr.srI18nd(root.settings.domain, "Light cycle")
        trailing: Tr.srI18nd(root.settings.domain, "Today")

        titleItems: Repeater {
            // One flag per display, on the title row, when there is more than one.
            model: day.curves.length > 1 ? day.curves : []

            delegate: Item {
                id: chip

                required property var modelData
                required property int index

                width: flag.width
                height: flag.height

                CasioFlag {
                    id: flag

                    style: root.style
                    onCase: true
                    text: DayCurve.shortName(chip.modelData.monitorId, day.curves)
                    lit: root.selected === chip.index
                }
                KeyTarget {
                    anchors.fill: parent
                    name: Tr.srI18ndc(root.settings.domain, "@action:button", "Show the curve of %1", chip.modelData.monitorId)
                    ring: root.style.legend
                    onActivated: root.selected = chip.index
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: root.style.gapWide

            ColumnLayout {
                spacing: 0

                RowLayout {
                    spacing: root.style.gap

                    CasioDigits {
                        id: hero

                        style: root.style
                        size: root.style.digitHero
                        text: Casio.numberText(Math.round(day.targetNow), 3)
                        Accessible.name: Tr.srI18nd(root.settings.domain, "Brightness the curve targets now")
                    }
                    Text {
                        Layout.alignment: Qt.AlignBottom
                        text: ("%").toLocaleUpperCase()
                        textFormat: Text.PlainText
                        font: root.style.cap(root.style.sizeBody)
                        color: root.style.inkMuted
                    }
                }
                Text {
                    text: Tr.srI18nd(root.settings.domain, "Target now").toLocaleUpperCase()
                    textFormat: Text.PlainText
                    font: root.style.cap(root.style.sizeCap)
                    color: root.style.inkMuted
                }
            }

            Item {
                Layout.fillWidth: true
            }

            ColumnLayout {
                spacing: 0

                RowLayout {
                    Layout.alignment: Qt.AlignRight
                    spacing: root.style.gap
                    layoutDirection: root.clock.periodFirst ? Qt.RightToLeft : Qt.LeftToRight

                    CasioDigits {
                        style: root.style
                        size: root.style.digitSmall
                        text: root.clock.digits.padStart(5, " ")
                    }
                    Text {
                        Layout.alignment: Qt.AlignBottom
                        visible: root.clock.period.length > 0
                        text: root.clock.period.toLocaleUpperCase()
                        textFormat: Text.PlainText
                        font: root.style.cap(root.style.sizeCap)
                        color: root.style.inkMuted
                    }
                }
                Text {
                    Layout.alignment: Qt.AlignRight
                    text: (day.appliedNow >= 0
                        ? Tr.srI18nd(root.settings.domain, "Applied %1%", Math.round(day.appliedNow))
                        : Tr.srI18nd(root.settings.domain, "Applied: unknown")).toLocaleUpperCase()
                    textFormat: Text.PlainText
                    font: root.style.cap(root.style.sizeCap)
                    color: root.style.inkMuted
                }
            }
        }

        // The bar graph: thirty columns, ten segments high.
        Item {
            id: plot

            Layout.fillWidth: true
            implicitHeight: root.style.snap(root.style.unit * 2.8)
            Accessible.role: Accessible.Chart
            Accessible.name: Tr.srI18nd(root.settings.domain, "Today's brightness curve")

            readonly property var paths: Casio.bars(root.levels, 10, width, height, root.style.dpr, root.nowSlot)

            Rectangle {
                visible: root.nowSlot >= 0
                x: root.nowSlot * plot.width / root.slots
                y: 0
                width: plot.width / root.slots
                height: plot.height
                color: root.style.backlightSoft
            }

            CurveShape {
                anchors.fill: parent

                ShapePath {
                    strokeWidth: -1
                    fillColor: root.style.ghost
                    PathSvg { path: plot.paths.ghost }
                }
                ShapePath {
                    strokeWidth: -1
                    fillColor: root.style.ink
                    PathSvg { path: plot.paths.lit }
                }
                ShapePath {
                    strokeWidth: -1
                    fillColor: root.style.backlight
                    PathSvg { path: plot.paths.hot }
                }
            }

            Rectangle {
                y: plot.height - root.style.hairline
                width: plot.width
                height: root.style.hairline
                color: root.style.inkMuted
            }
        }

        // Hours from midnight of the curve's day.
        Item {
            Layout.fillWidth: true
            implicitHeight: axisSize.implicitHeight

            Text {
                textFormat: Text.PlainText
                id: axisSize

                visible: false
                text: ("00").toLocaleUpperCase()
                font: root.style.cap(root.style.sizeCap)
            }

            Repeater {
                id: hours

                model: [0, 6, 12, 18, 24]

                delegate: Text {
                    id: hourLabel

                    required property int modelData

                    readonly property real fraction: day.t1 > day.t0
                        ? Math.min(1, modelData * 3600 / (day.t1 - day.t0)) : 0

                    x: Math.max(0, Math.min(parent.width - width, fraction * parent.width
                        - (modelData === 0 ? 0 : (modelData === 24 ? width : width / 2))))
                    text: (String(modelData).padStart(2, "0")).toLocaleUpperCase()
                    textFormat: Text.PlainText
                    font: root.style.cap(root.style.sizeCap)
                    color: root.style.inkMuted
                }
            }
        }
    }
}
