/*
 * Light cycle, Wii style (the hero): today's brightness policy on a channel
 * tile. The target now is the big rounded numeral; the curve is Wii blue over a
 * light blue area, the night is a pale band, and a round white "now" marker with
 * a blue ring carries a small sun. Hovering the chart reads any time of the day.
 * It never sets brightness.
 *
 *   ( 41 %  Target now )                       [MI] [LEN]
 *   ┌──────────────────────────────────────────────────────┐
 *   │ night ░ ╱‾‾‾‾‾‾‾‾‾‾╲  ◉ now               ░ night    │
 *   └──────────────────────────────────────────────────────┘
 *    00:00        06:00        12:00        18:00      24:00
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtQuick.Shapes
import org.sunreactor.plasma

import "../../engine"
import "../../components/weathericons"
import "../../modules"
import "../../Format.js" as Format
import "../../modules/DayCurve.js" as DayCurve

ColumnLayout {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property string domain: settings.domain
    readonly property WiiStyle style: WiiStyle {
        theme: root.theme
    }

    readonly property var curve: day.curve
    readonly property bool available: day.available

    CurveModel {
        id: day
        client: root.client
    }
    property alias selected: day.selected
    readonly property var current: day.current
    readonly property var sun: day.sun
    readonly property real now: day.now

    readonly property real readTarget: day.readTarget

    function pctText(v) {
        return v >= 0 ? String(Math.round(v)) : "—";
    }

    spacing: style.rowGap

    Accessible.role: Accessible.Chart
    Accessible.name: i18nd(domain, "Today's brightness curve")
    Accessible.description: current && readTarget >= 0
        ? i18ndc(domain, "Display name, then the brightness the curve targets now",
                 "%1: %2% now", current.monitorId, Math.round(readTarget))
        : ""

    WiiTile {
        id: tile

        style: root.style
        Layout.fillWidth: true
        implicitHeight: inner.implicitHeight + 2 * tile.pad

        ColumnLayout {
            id: inner

            anchors.fill: parent
            spacing: root.style.gap

            // The hero: the target now, with the time it is read at and what is applied.
            RowLayout {
                Layout.fillWidth: true
                Layout.minimumWidth: 0
                Layout.preferredWidth: 0
                spacing: 0

                Text {
                    Layout.alignment: Qt.AlignBaseline
                    text: root.pctText(root.readTarget)
                    textFormat: Text.PlainText
                    font: root.style.heroFont
                    color: root.style.accentInk
                }
                Text {
                    Layout.alignment: Qt.AlignBaseline
                    Layout.leftMargin: root.style.gap
                    text: "%"
                    textFormat: Text.PlainText
                    font: root.style.titleFont
                    color: root.style.accentInk
                }
                ColumnLayout {
                    Layout.alignment: Qt.AlignVCenter
                    Layout.leftMargin: root.style.gap2
                    spacing: 0

                    Text {
                        text: day.scrubbing
                            ? Format.timeText(day.readTime)
                            : i18ndc(root.domain, "Brightness the curve targets at the current time", "Target now")
                        textFormat: Text.PlainText
                        font: root.style.captionBoldFont
                        color: root.style.inkSoft
                    }
                    Text {
                        visible: day.appliedNow >= 0
                        opacity: day.scrubbing ? 0 : 1
                        text: i18ndc(root.domain, "What the daemon last wrote, in percent", "Applied %1", day.appliedNow)
                        textFormat: Text.PlainText
                        font: root.style.captionFont
                        color: root.style.inkSoft
                    }
                }

                Item {
                    Layout.fillWidth: true
                }

                // Which display's curve: one pill per display, when there are several.
                Repeater {
                    model: day.curves.length > 1 ? day.curves : []

                    delegate: WiiPill {
                        id: channel

                        required property var modelData
                        required property int index

                        Layout.alignment: Qt.AlignVCenter
                        style: root.style
                        label: DayCurve.shortName(modelData.monitorId)
                        variant: "outline"
                        current: index === root.selected
                        Accessible.role: Accessible.Button
                        Accessible.name: modelData.monitorId
                        Accessible.checkable: true
                        Accessible.checked: channel.current
                        Accessible.onPressAction: root.selected = channel.index

                        onClicked: root.selected = channel.index
                    }
                }
            }

            // The chart: night bands, the area and the curve, the now marker.
            Item {
                id: plot

                Layout.fillWidth: true
                Layout.preferredHeight: root.style.snap(root.style.unit * 2.75)

                function xAt(t) {
                    return (t - day.t0) / Math.max(1, day.t1 - day.t0) * width;
                }
                function yAt(pct) {
                    return (1 - Math.max(0, Math.min(100, pct)) / 100) * height;
                }
                function linePath() {
                    const out = [];
                    for (const s of day.samples) {
                        out.push(Qt.point(xAt(s.t), yAt(s.pct)));
                    }
                    return out;
                }
                function areaPath() {
                    const out = linePath();
                    if (out.length > 0) {
                        out.push(Qt.point(width, height));
                        out.push(Qt.point(0, height));
                    }
                    return out;
                }

                // Night is a pale band, twilight a lighter one.
                Repeater {
                    model: root.sun.sunrise > 0 && root.sun.sunset > 0 ? [
                        { from: day.t0, to: root.sun.dawn > 0 ? root.sun.dawn : root.sun.sunrise, shade: 1.0 },
                        { from: root.sun.dawn > 0 ? root.sun.dawn : root.sun.sunrise, to: root.sun.sunrise, shade: 0.5 },
                        { from: root.sun.sunset, to: root.sun.dusk > 0 ? root.sun.dusk : root.sun.sunset, shade: 0.5 },
                        { from: root.sun.dusk > 0 ? root.sun.dusk : root.sun.sunset, to: day.t1, shade: 1.0 },
                    ] : []

                    delegate: Rectangle {
                        required property var modelData

                        x: plot.xAt(modelData.from)
                        width: Math.max(0, plot.xAt(modelData.to) - x)
                        height: plot.height
                        color: root.style.alpha(root.style.ink, 0.07 * modelData.shade)
                    }
                }

                // Quarter gridlines, hairline.
                Repeater {
                    model: [25, 50, 75]

                    delegate: Rectangle {
                        required property int modelData

                        y: plot.yAt(modelData)
                        width: plot.width
                        height: root.style.line
                        color: root.style.alpha(root.style.ink, 0.08)
                    }
                }

                Shape {
                    anchors.fill: parent
                    preferredRendererType: Shape.CurveRenderer

                    ShapePath {
                        strokeWidth: -1
                        fillColor: root.style.alpha(root.style.sky, 0.6)

                        PathPolyline {
                            path: day.samples.length > 1 ? plot.areaPath() : []
                        }
                    }
                    ShapePath {
                        strokeColor: root.style.accentLine
                        strokeWidth: root.style.stroke
                        fillColor: "transparent"
                        capStyle: ShapePath.RoundCap
                        joinStyle: ShapePath.RoundJoin

                        PathPolyline {
                            path: day.samples.length > 1 ? plot.linePath() : []
                        }
                    }
                }

                // The "now" marker: a round white disc, a blue ring, a small sun.
                Item {
                    id: nowMarker

                    readonly property real d: root.style.snap(root.style.unit * 1.2)

                    visible: day.nowInDay && !day.scrubbing && day.targetNow >= 0
                    width: d
                    height: d
                    x: Math.max(0, Math.min(plot.width - d, plot.xAt(root.now) - d / 2))
                    y: Math.max(0, Math.min(plot.height - d, plot.yAt(day.targetNow) - d / 2))

                    Rectangle {
                        anchors.fill: parent
                        radius: width / 2
                        antialiasing: true
                        color: root.style.paper
                        border.width: root.style.line2
                        border.color: root.style.accentLine
                    }
                    ThemedWeatherIcon {
                        theme: root.theme
                        size: nowMarker.d * 0.62
                        condition: "clear"
                        night: false
                        anchors.centerIn: parent
                        WeatherGlyph {
                            anchors.centerIn: parent
                            size: nowMarker.d * 0.62
                            condition: "clear"
                            night: false
                            glyphStyle: "solid"
                            palette: root.style.glyphPalette
                        }
                    }
                }

                // The hover read-out: a small dot on the curve at the pointer's time.
                Rectangle {
                    visible: day.scrubbing && root.readTarget >= 0
                    width: root.style.snap(root.style.unit * 0.5)
                    height: width
                    radius: width / 2
                    x: plot.xAt(day.readTime) - width / 2
                    y: plot.yAt(root.readTarget) - height / 2
                    antialiasing: true
                    color: root.style.accentLine
                    border.width: root.style.line2
                    border.color: root.style.paper
                }

                MouseArea {
                    anchors.fill: parent
                    acceptedButtons: Qt.NoButton
                    hoverEnabled: true
                    onExited: day.scrubTime = -1
                    onPositionChanged: mouse => {
                        const f = Math.max(0, Math.min(1, mouse.x / Math.max(1, plot.width)));
                        day.scrubTime = day.timeAt(f);
                    }
                }
            }

            // The time scale under the chart: five labels, the ends flush.
            Item {
                id: axis

                Layout.fillWidth: true
                Layout.bottomMargin: root.style.gap * 0.2
                implicitHeight: root.style.sizeCaption * 1.4

                Repeater {
                    model: [0, 0.25, 0.5, 0.75, 1]

                    delegate: Text {
                        required property real modelData
                        required property int index

                        y: 0
                        x: index === 0 ? 0 : (index === 4 ? axis.width - width : modelData * axis.width - width / 2)
                        text: Format.timeText(day.t0 + modelData * (day.t1 - day.t0))
                        textFormat: Text.PlainText
                        font: root.style.captionFont
                        color: root.style.inkSoft
                    }
                }
            }
        }
    }
}
