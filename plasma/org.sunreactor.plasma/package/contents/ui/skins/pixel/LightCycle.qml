/*
 * Pixel LightCycle: the brightness now in display type, today's policy curve
 * under it and the hour axis. Desktop machines draw the curve with PixelCurve
 * (line, patterned area, the weather-cost band, limit lines, now marker); the
 * C64 draws it as columns of characters, filled in eighths. Display choice when
 * there are two or more (plus All). Hover scrubs (time -> target); it never
 * sets brightness. Module contract: modules/Modules.js.
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import org.sunreactor.plasma

import "../../engine"
import "../../modules"
import "PixelFormat.js" as PixelFormat
import "../../modules/DayCurve.js" as DayCurve
import "../../Format.js" as Format

Item {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property string domain: settings.domain
    readonly property var curve: client.dayCurve
    readonly property var curves: curve && curve.monitors ? curve.monitors : []
    readonly property bool available: (client.isConnected || client.statusStale) && curves.length > 0 && curves[0].samples.length > 1

    property int selected: 0
    readonly property bool showAll: selected < 0 && curves.length > 1
    readonly property var current: curves.length > 0 ? curves[Math.max(0, Math.min(selected, curves.length - 1))] : null
    readonly property real now: client.nowEpochS
    readonly property var sun: available && curve.sun ? curve.sun : ({})

    readonly property var firstSamples: curves.length > 0 ? curves[0].samples : []
    readonly property real t0: firstSamples.length > 0 ? firstSamples[0].t : 0
    readonly property real t1: firstSamples.length > 0 ? firstSamples[firstSamples.length - 1].t : 0
    readonly property int applied: current && !showAll ? DayCurve.appliedFor(client.monitors, current.monitorId) : -1

    property real scrubTime: -1
    readonly property bool scrubbing: scrubTime >= 0 && current !== null
    readonly property real targetNow: current && !showAll ? valueAt(current.samples, now, "pct") : -1
    readonly property real costNow: targetNow >= 0 ? valueAt(current.samples, now, "noWeather") - targetNow : 0
    readonly property real shownPct: scrubbing && !showAll ? valueAt(current.samples, scrubTime, "pct") : targetNow

    /*! Linear interpolation of the samples at time t; -1 outside the day. */
    function valueAt(samples, t, key) {
        for (let i = 0; i < samples.length; ++i) {
            const b = samples[i];
            if (b.t < t) {
                continue;
            }
            const bv = key === "noWeather" && b.pctNoWeather !== undefined ? b.pctNoWeather : b.pct;
            if (i === 0) {
                return b.t === t ? bv : -1;
            }
            const a = samples[i - 1];
            const av = key === "noWeather" && a.pctNoWeather !== undefined ? a.pctNoWeather : a.pct;
            return av + (bv - av) * (t - a.t) / Math.max(1, b.t - a.t);
        }
        return -1;
    }

    /*! Choices run display 0..n-1, then All (-1). */
    function moveTab(delta) {
        const order = curves.map((c, i) => i).concat([-1]);
        const i = Math.max(0, order.indexOf(selected));
        selected = order[Math.max(0, Math.min(order.length - 1, i + delta))];
    }

    PixelStyle {
        id: pstyle
        theme: root.theme
    }

    implicitHeight: surface.implicitHeight

    Accessible.role: Accessible.Chart
    Accessible.name: Tr.srI18nd(domain, "Today's brightness curve")
    Accessible.description: current && targetNow >= 0
        ? Tr.srI18ndc(domain, "Display name, then the brightness the curve targets now", "%1: %2% now",
                 current.monitorId, Math.round(targetNow))
        : ""

    PixelSurface {
        id: surface

        width: parent.width
        grid: pstyle.grid
        fillsWidth: true
        artHeight: panel.implicitHeight
        regionName: "curve"

        PixelPanel {
            id: panel

            theme: root.theme
            style: pstyle
            width: surface.artWidth
            title: Tr.srI18ndc(root.domain, "Title of the day curve panel", "Today")
            contentHeight: column.height

            Column {
                id: column
                width: panel.contentWidth
                spacing: pstyle.gap

                Flow {
                    visible: root.curves.length > 1
                    width: column.width
                    spacing: pstyle.mac ? 2 : (pstyle.amiga ? 4 : 8)

                    Repeater {
                        model: root.curves.length > 1 ? root.curves.length + 1 : 0

                        delegate: PixelButton {
                            required property int index
                            readonly property bool isAll: index === root.curves.length
                            readonly property int value: isAll ? -1 : index

                            theme: root.theme
                            style: pstyle
                            // Radio buttons stand apart sideways, not between lines.
                            width: implicitWidth + (pstyle.mac ? 14 : 0)
                            choice: true
                            checked: root.selected === value
                            text: isAll ? Tr.srI18ndc(root.domain, "Show the curves of every display", "All")
                                        : DayCurve.shortName(root.curves[index]?.monitorId ?? "", root.curves)
                            accessibleName: isAll ? text : root.curves[index]?.monitorId ?? ""
                            onClicked: root.selected = value
                            Keys.onLeftPressed: root.moveTab(-1)
                            Keys.onRightPressed: root.moveTab(1)
                        }
                    }
                }

                // The figure, and beside it what it means.
                Item {
                    id: readout

                    width: column.width
                    height: Math.max(hero.height, facts.height)

                    PixelLabel {
                        id: hero
                        theme: root.theme
                        style: pstyle
                        pitch: 2
                        text: root.shownPct >= 0 ? Format.percent(Math.round(root.shownPct)) : Format.percent("--")
                        color: pstyle.hot
                    }

                    Column {
                        id: facts

                        x: hero.width + 8
                        width: readout.width - x
                        spacing: pstyle.linePitch - pstyle.textHeight

                        PixelLabel {
                            theme: root.theme
                            style: pstyle
                            maximumArtWidth: facts.width
                            text: root.scrubbing ? PixelFormat.time(root.scrubTime)
                                : (root.showAll ? Tr.srI18ndc(root.domain, "Show the curves of every display", "All")
                                                : Tr.srI18ndc(root.domain, "The curve's brightness right now", "Now"))
                        }
                        PixelLabel {
                            theme: root.theme
                            style: pstyle
                            maximumArtWidth: facts.width
                            color: pstyle.dim
                            text: {
                                if (root.scrubbing) {
                                    return "";
                                }
                                if (root.costNow >= 1) {
                                    return Tr.srI18ndc(root.domain, "Brightness the weather takes away", "Weather −%1%",
                                                  Math.round(root.costNow));
                                }
                                return root.applied >= 0
                                    ? Tr.srI18ndc(root.domain, "Brightness the display has right now", "Set %1%", root.applied)
                                    : "";
                            }
                        }
                    }
                }

                Item {
                    id: plot

                    width: column.width
                    height: pstyle.dmg || pstyle.kind === "plain" ? 32 : 40

                    /*! Art x of a time. */
                    function xAt(t) {
                        const span = root.t1 - root.t0;
                        if (span <= 0) {
                            return 0;
                        }
                        const f = (t - root.t0) / span;
                        return pstyle.c64 ? Math.round(f * chart.columns * 8)
                                          : (frame.drawn ? 1 : 0) + Math.floor(f * line.width);
                    }

                    // System 6 and Workbench frame their plot.
                    PixelRects {
                        id: frame
                        readonly property bool drawn: pstyle.mac || pstyle.amiga
                        rects: drawn && plot.width > 2 ? [
                            { x: 0, y: 0, w: plot.width, h: 1, c: String(pstyle.ink) },
                            { x: 0, y: plot.height - 1, w: plot.width, h: 1, c: String(pstyle.ink) },
                            { x: 0, y: 1, w: 1, h: plot.height - 2, c: String(pstyle.ink) },
                            { x: plot.width - 1, y: 1, w: 1, h: plot.height - 2, c: String(pstyle.ink) },
                        ] : []
                    }

                    PixelCurve {
                        id: line

                        visible: !pstyle.c64
                        x: frame.drawn ? 1 : 0
                        y: x
                        width: plot.width - 2 * x
                        // A pixel of paper between the night floor and the frame.
                        height: plot.height - 3 * x
                        artScale: 1

                        samples: root.showAll || !root.current ? [] : root.current.samples
                        overlays: root.showAll ? root.curves.map(c => c.samples) : []
                        overlayColors: [pstyle.ink, pstyle.select, pstyle.dim, pstyle.select]
                        now: root.now
                        applied: root.applied
                        minPct: root.current && !root.showAll ? root.current.minPct : -1
                        maxPct: root.current && !root.showAll ? root.current.maxPct : -1
                        t0: root.t0
                        t1: root.t1

                        paperColor: pstyle.paper
                        lineColor: pstyle.amiga ? pstyle.select : pstyle.ink
                        lineWeight: pstyle.mac || pstyle.amiga ? 2 : 1
                        areaColor: pstyle.dmg ? pstyle.mid : pstyle.ink
                        areaPattern: pstyle.dmg ? "checker" : "dots"
                        costColor: pstyle.kind === "plain" ? root.theme.secondaryAccent : pstyle.dim
                        costPattern: "hatch"
                        bandColor: pstyle.dim
                        nightColor: "transparent"
                        tickColor: pstyle.ink
                        sunColor: "transparent"
                        markerColor: pstyle.ink
                        targetColor: pstyle.ink
                        appliedColor: pstyle.ink
                    }

                    Item {
                        id: chart

                        visible: pstyle.c64
                        anchors.fill: parent
                        /*! One character cell per column, at least a column per hour. */
                        readonly property int columns: Math.max(1, Math.floor(plot.width / 8))

                        function bars() {
                            const out = [];
                            if (!pstyle.c64 || root.t1 <= root.t0) {
                                return out;
                            }
                            const H = plot.height;
                            const step = (root.t1 - root.t0) / columns;
                            const px = v => Math.round(Math.max(0, Math.min(100, v)) * H / 100);
                            const series = root.showAll ? root.curves.map(c => c.samples)
                                : [root.current ? root.current.samples : []];
                            for (let i = 0; i < columns; ++i) {
                                const t = root.t0 + (i + 0.5) * step;
                                const isNow = root.now >= root.t0 + i * step && root.now < root.t0 + (i + 1) * step;
                                const night = t < (root.sun.sunrise || 0) || t > (root.sun.sunset || 0);
                                let top = 0;
                                for (const samples of series) {
                                    top = Math.max(top, px(root.valueAt(samples, t, "pct")));
                                }
                                // The night is a floor line, so dawn and dusk read at a glance.
                                out.push({ x: i * 8, y: H - 1, w: night ? 3 : 7, h: 1, c: String(pstyle.frame) });
                                if (top > 0) {
                                    out.push({ x: i * 8, y: H - top, w: 7, h: top,
                                               c: String(isNow ? pstyle.hot : pstyle.ink) });
                                }
                                if (!root.showAll && root.current) {
                                    const clear = px(root.valueAt(root.current.samples, t, "noWeather"));
                                    if (clear > top) {
                                        out.push({ x: i * 8, y: H - clear, w: 7, h: clear - top,
                                                   c: String(root.theme.secondaryAccent) });
                                    }
                                }
                            }
                            if (!root.showAll && root.current) {
                                for (const limit of [root.current.minPct, root.current.maxPct]) {
                                    for (let x = 0; limit >= 0 && x < columns * 8; x += 8) {
                                        out.push({ x: x + 2, y: H - Math.max(1, px(limit)), w: 3, h: 1,
                                                   c: String(root.theme.textMuted) });
                                    }
                                }
                            }
                            return out;
                        }

                        PixelRects {
                            rects: chart.bars()
                        }
                    }

                    Rectangle {
                        visible: root.scrubbing
                        x: Math.max(0, Math.min(plot.width - 1, plot.xAt(root.scrubTime)))
                        width: 1
                        height: plot.height
                        antialiasing: false
                        color: pstyle.hot
                    }

                    MouseArea {
                        anchors.fill: parent
                        hoverEnabled: true
                        acceptedButtons: Qt.NoButton
                        onPositionChanged: event => {
                            const w = pstyle.c64 ? chart.columns * 8 : plot.width;
                            const f = Math.max(0, Math.min(1, (event.x + 0.5) / w));
                            root.scrubTime = root.t0 + f * (root.t1 - root.t0);
                        }
                        onExited: root.scrubTime = -1
                    }
                }

                // Hour axis: each label centred on its hour, six hours apart. A label
                // that would have to move to fit (midnight, at both ends) is left out.
                Item {
                    id: axis

                    width: column.width
                    height: pstyle.textHeight - (pstyle.mac ? 3 : 0)

                    Repeater {
                        model: [0, 6, 12, 18, 24]
                        delegate: PixelLabel {
                            required property int modelData
                            theme: root.theme
                            style: pstyle
                            color: pstyle.dim
                            text: PixelFormat.hour(modelData)
                            x: plot.xAt(root.t0 + modelData * 3600) - Math.floor(artWidth / 2)
                            visible: x >= 0 && x + artWidth <= axis.width
                        }
                    }
                }
            }
        }
    }
}
