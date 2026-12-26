/*
 * Nintendo DS top screen, brightness page: the day's curve on a white card over
 * the sky wallpaper, the target as a large rounded percentage, the display's
 * name (a click cycles the displays and All) and the console's status bar. The
 * hinge sits under the screen. Hover scrubs the curve (time -> target); it never
 * sets brightness. Module contract: modules/Modules.js.
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import QtQuick.Shapes
import org.sunreactor.plasma

import "../../components"
import "../../engine"
import "../../modules"
import "../../Format.js" as Format

Item {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property NdsStyle style: NdsStyle {
        theme: root.theme
    }
    readonly property string domain: settings.domain
    readonly property bool available: day.available

    CurveModel {
        id: day
        client: root.client
    }
    property alias selected: day.selected
    readonly property var samples: day.showAll ? [] : day.samples
    readonly property real targetNow: day.showAll ? -1 : day.targetNow
    property alias scrubTime: day.scrubTime
    readonly property real heroValue: day.scrubbing ? day.readTarget : targetNow
    readonly property int applied: day.showAll ? -1 : day.appliedNow
    readonly property string title: day.showAll
        ? Tr.srI18ndc(domain, "Show the curves of every display", "All")
        : (day.current ? String(day.current.monitorId) : "")
    readonly property string heroText: heroValue >= 0 ? Format.percent(Math.round(heroValue)) : Format.percent("--")

    // Glass layout, in grid units from the top of the glass.
    readonly property real gu: style.gu
    readonly property real pad: Math.round(gu * 0.75)
    readonly property real glassW: root.width - 2 * style.bezel
    readonly property real topBarH: Math.round(gu * 1.4)
    readonly property real clockSize: Math.round(gu * 3.55)
    readonly property real cardTop: Math.round(gu * 5.4)
    readonly property real cardH: Math.round(gu * 3.5)
    readonly property real glassH: Math.round(cardTop + cardH + gu * 0.4)
    // The plot inside the card: an inset, and a row of hour labels at its foot.
    readonly property real plotX0: pad + gu * 0.6
    readonly property real plotX1: glassW - pad - gu * 0.6
    readonly property real plotY0: cardTop + gu * 0.45
    readonly property real plotY1: cardTop + cardH - gu * 0.95

    readonly property var linePath: samples.length > 1 ? polyline(samples, "pct") : []
    readonly property var clearPath: samples.length > 1 ? polyline(samples, "pctNoWeather") : []
    readonly property var areaPath: samples.length > 1
        ? polyline(samples, "pct").concat([
            Qt.point(xAt(samples[samples.length - 1].t), plotY1),
            Qt.point(xAt(samples[0].t), plotY1)])
        : []
    readonly property real riseX: samples.length > 1 && day.sun.sunrise > 0
        ? Math.max(plotX0, Math.min(plotX1, xAt(day.sun.sunrise))) : plotX0
    readonly property real setX: samples.length > 1 && day.sun.sunset > 0
        ? Math.max(plotX0, Math.min(plotX1, xAt(day.sun.sunset))) : plotX1

    function xAt(t) {
        return plotX0 + (t - day.t0) / Math.max(1, day.t1 - day.t0) * (plotX1 - plotX0);
    }

    function timeAt(x) {
        const t = day.t0 + (x - plotX0) / Math.max(1, plotX1 - plotX0) * (day.t1 - day.t0);
        return Math.max(day.t0, Math.min(day.t1, t));
    }

    function yAt(pct) {
        return plotY1 - Math.max(0, Math.min(100, pct)) / 100 * (plotY1 - plotY0);
    }

    function polyline(list, field) {
        return list.map(s => Qt.point(xAt(s.t), yAt(s[field])));
    }

    /*! Local midnight of the curve's first day, plus `hour` hours (epoch seconds). */
    function hourTime(hour) {
        const date = new Date(day.t0 * 1000);
        date.setHours(0, 0, 0, 0);
        return date.getTime() / 1000 + hour * 3600;
    }

    /*! The header click: displays 0..n-1, then All (-1), wrapping. */
    function cycle() {
        if (day.curves.length < 2) {
            return;
        }
        const order = day.curves.map((c, i) => i).concat([-1]);
        const i = Math.max(0, order.indexOf(selected));
        selected = order[(i + 1) % order.length];
    }

    implicitHeight: screen.implicitHeight

    Accessible.role: Accessible.Chart
    Accessible.name: Tr.srI18nd(domain, "Today's brightness curve")
    Accessible.description: day.current && targetNow >= 0
        ? Tr.srI18ndc(domain, "Display name, then the brightness the curve targets now", "%1: %2% now",
                 day.current.monitorId, Math.round(targetNow))
        : ""

    NdsScreen {
        id: screen

        width: parent.width
        theme: root.theme
        style: root.style
        wallpaper: "sky"
        hinge: true
        daemonMode: root.client.mode
        glassHeight: root.glassH

        // Authentic NTR IPL-colored top bar with crisp 1px black bottom rule
        Rectangle {
            id: topBar

            x: 0
            y: 0
            width: root.glassW
            height: root.topBarH
            color: root.style.blue

            NdsStatusBar {
                x: root.pad
                anchors.verticalCenter: parent.verticalCenter
                width: root.glassW - 2 * root.pad
                theme: root.theme
                style: root.style
                client: root.client
                onAccentBar: true
            }

            Rectangle {
                x: 0
                y: parent.height - 1
                width: parent.width
                height: 1
                color: root.style.frameBlack
            }
        }

        // Authentic NTR Home Menu square analog clock on the right
        NdsAnalogClock {
            id: analogClock

            x: root.glassW - root.pad - width
            y: root.topBarH + Math.round(root.gu * 0.25)
            size: root.clockSize
            style: root.style
            client: root.client
        }

        // The display's name; a click cycles through the displays and All.
        Text {
            textFormat: Text.PlainText
            id: titleText

            x: root.pad
            y: root.topBarH + Math.round(root.gu * 0.28)
            width: Math.max(1, analogClock.x - x - Math.round(root.gu * 0.5))
            elide: Text.ElideRight
            text: root.title
            font.family: root.style.family
            font.weight: Font.Bold
            font.pixelSize: Math.round(root.gu * 0.82)
            color: root.style.ink
        }
        KeyTarget {
            x: root.pad
            y: root.topBarH + Math.round(root.gu * 0.2)
            width: Math.max(1, analogClock.x - x - Math.round(root.gu * 0.4))
            height: Math.round(root.gu * 1.15)
            enabled: day.curves.length > 1
            name: Tr.srI18ndc(root.domain, "@action:button", "Show the next display's curve")
            ring: root.style.ink
            onActivated: root.cycle()
        }

        // The target now (or the point the scrub cursor shows).
        Text {
            textFormat: Text.PlainText
            id: hero

            x: root.pad
            y: root.topBarH + Math.round(root.gu * 1.45)
            text: day.showAll ? Format.percent("--") : root.heroText
            font.family: root.style.family
            font.weight: Font.Bold
            font.pixelSize: Math.round(root.gu * 1.65)
            color: root.style.ink
        }
        Text {
            textFormat: Text.PlainText
            x: hero.x + hero.implicitWidth + Math.round(root.gu * 0.55)
            y: root.topBarH + Math.round(root.gu * 1.52)
            width: Math.max(0, analogClock.x - x - Math.round(root.gu * 0.35))
            elide: Text.ElideRight
            text: day.scrubbing ? Format.timeText(root.scrubTime)
                : Tr.srI18ndc(root.domain, "The curve's brightness right now", "Now")
            font.family: root.style.family
            font.pixelSize: Math.round(root.gu * 0.62)
            color: root.style.muted
        }
        Text {
            textFormat: Text.PlainText
            x: hero.x + hero.implicitWidth + Math.round(root.gu * 0.55)
            y: root.topBarH + Math.round(root.gu * 2.42)
            width: Math.max(0, analogClock.x - x - Math.round(root.gu * 0.35))
            elide: Text.ElideRight
            visible: !day.scrubbing && root.applied >= 0
            text: Tr.srI18ndc(root.domain, "Brightness the display has right now", "Set %1%", root.applied)
            font.family: root.style.family
            font.weight: Font.Bold
            font.pixelSize: Math.round(root.gu * 0.72)
            color: root.style.accentInk
        }

        // The chart card: crisp NTR #000000-framed card with inner grid ticks and hour axis.
        Rectangle {
            id: card

            x: root.pad
            y: root.cardTop
            width: root.glassW - 2 * root.pad
            height: root.cardH
            radius: 0
            color: root.style.cardSurface
            border.width: 1
            border.color: root.style.frameBlack
        }
        Repeater {
            model: [6, 12, 18]

            delegate: Rectangle {
                required property int modelData

                readonly property real at: root.hourTime(modelData)

                visible: root.samples.length > 1 && at >= day.t0 && at <= day.t1
                x: Math.round(root.xAt(at))
                y: root.plotY0
                width: 1
                height: root.plotY1 - root.plotY0
                color: root.style.gridInner
            }
        }
        Rectangle {
            visible: root.samples.length > 1 && day.sun.sunrise > 0
            x: root.plotX0
            y: root.plotY0
            width: Math.max(0, root.riseX - root.plotX0)
            height: root.plotY1 - root.plotY0
            color: root.style.alpha(root.style.ink, 0.07)
        }
        Rectangle {
            visible: root.samples.length > 1 && day.sun.sunset > 0
            x: root.setX
            y: root.plotY0
            width: Math.max(0, root.plotX1 - root.setX)
            height: root.plotY1 - root.plotY0
            color: root.style.alpha(root.style.ink, 0.07)
        }

        CurveShape {
            x: 0
            y: 0
            width: root.glassW
            height: root.glassH

            ShapePath {
                strokeColor: "transparent"
                strokeWidth: 0
                fillColor: root.style.alpha(root.style.blue, 0.2)
                PathPolyline { path: root.areaPath }
            }
            ShapePath {
                strokeColor: root.style.muted
                strokeWidth: 1.5
                fillColor: "transparent"
                strokeStyle: ShapePath.DashLine
                dashPattern: [4, 4]
                PathPolyline { path: root.clearPath }
            }
            ShapePath {
                strokeColor: root.style.accentInk
                strokeWidth: 2.5
                fillColor: "transparent"
                capStyle: ShapePath.RoundCap
                joinStyle: ShapePath.RoundJoin
                PathPolyline { path: root.linePath }
            }
        }

        // Now (or the scrub point): a line down the plot and a dot on the curve.
        Rectangle {
            visible: root.samples.length > 1
            x: Math.round(root.xAt(day.scrubbing ? root.scrubTime : day.now))
            y: root.plotY0
            width: 1
            height: root.plotY1 - root.plotY0
            color: root.style.alpha(root.style.ink, 0.35)
        }
        Rectangle {
            visible: root.samples.length > 1 && root.heroValue >= 0
            x: Math.round(root.xAt(day.scrubbing ? root.scrubTime : day.now)) - 4
            y: Math.round(root.yAt(root.heroValue)) - 4
            width: 8
            height: 8
            radius: 0
            color: root.style.white
            border.width: 2
            border.color: root.style.accentInk
        }

        Repeater {
            model: [0, 6, 12, 18, 24]

            delegate: Text {
                textFormat: Text.PlainText
                required property int modelData

                readonly property real at: root.hourTime(modelData)

                visible: root.samples.length > 1 && at >= day.t0 && at <= day.t1
                x: Math.round(root.xAt(at) - implicitWidth / 2)
                y: Math.round(root.cardTop + root.cardH - root.gu * 0.9)
                text: String(modelData)
                font.family: root.style.family
                font.weight: Font.Bold
                font.pixelSize: Math.round(root.gu * 0.6)
                color: root.style.muted
            }
        }

        MouseArea {
            x: root.pad
            y: root.cardTop
            width: card.width
            height: card.height
            hoverEnabled: true
            acceptedButtons: Qt.NoButton
            onPositionChanged: mouse => root.scrubTime = root.timeAt(mouse.x + x)
            onExited: root.scrubTime = -1
        }
    }
}
