/*
 * The hero: a memory unit's glass. The target now in the unit's own digits three
 * times their size, the plotted display inverted as the unit marks a choice, the
 * day as columns of dots (the weather's share faint above them), the column of
 * the present under an arrow, and the next step. Everything sits on one dot grid
 * that lands on whole device pixels (engine/PixelSurface.qml). Hovering the
 * graph reads any time of the day; it never sets brightness.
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

ColumnLayout {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property string domain: settings.domain
    readonly property DcStyle style: DcStyle {
        theme: root.theme
    }
    readonly property bool available: day.available

    CurveModel {
        id: day
        client: root.client
    }
    property alias selected: day.selected
    readonly property ModeControl control: ModeControl {
        client: root.client
        settings: root.settings
    }

    spacing: 0

    Accessible.role: Accessible.Chart
    Accessible.name: Tr.srI18nd(domain, "Today's brightness curve")
    Accessible.description: day.current && day.readTarget >= 0
        ? Tr.srI18ndc(domain, "Display name, then the brightness the curve targets now",
                 "%1: %2% now", day.current.monitorId, Math.round(day.readTarget))
        : ""

    Rectangle {
        id: glass

        readonly property real margin: root.style.snap(root.style.unit * 0.36)

        Layout.fillWidth: true
        implicitHeight: lcd.implicitHeight + 2 * margin
        radius: 4 * root.style.px
        color: root.style.glass
        border.width: 2 * root.style.px
        border.color: root.style.glassRim

        PixelSurface {
            id: lcd

            // The unit's text box has three empty rows over its capitals.
            readonly property int capsAt: 3
            readonly property int graphTop: 29
            readonly property int cell: 3
            readonly property int levels: 7
            readonly property int graphBottom: graphTop + levels * cell
            readonly property int columns: Math.floor(artWidth / cell)
            readonly property int graphLeft: Math.floor((artWidth - columns * cell + 1) / 2)
            readonly property color ink: root.style.glassInk

            grid: root.theme.grid
            fillsWidth: true
            // Letters from another font stand taller than the unit's own.
            readonly property int pitch: root.style.draws(next.join("")) ? 11 : 14
            artHeight: graphBottom + 12 + pitch * next.length
            regionName: "lcd"
            x: root.style.snap((glass.width - artWidth * unit) / 2)
            y: glass.margin
            width: glass.width - 2 * glass.margin

            readonly property var next: (root.control.nextText || root.control.policyText).replace(/[\u00a0\u2009\u202f]/g, " ").split(" · ").slice(0, 2)

            component Say: PixelText {
                id: say
                fontFamily: "DC LCD"
                pixelSize: 8
                color: lcd.ink
                // A fallback font's box has no empty rows over its capitals.
                transform: Translate { y: say.implicitHeight < 10 ? lcd.capsAt : 0 }
            }

            // The hero: the number, its sign on the side the language puts it.
            readonly property string sign: Format.percent("0").replace("0", "").trim()
            readonly property bool signFirst: Format.percent("0").indexOf("0") > 0

            Say {
                id: leading
                visible: lcd.signFirst
                y: 14 - lcd.capsAt
                text: lcd.signFirst ? lcd.sign : ""
            }
            PixelText {
                id: hero
                x: lcd.signFirst ? leading.width + 1 : 0
                y: -3 * lcd.capsAt
                fontFamily: "DC LCD"
                pixelSize: 24
                color: lcd.ink
                text: Format.pctText(day.readTarget, "--")
            }
            Say {
                visible: !lcd.signFirst
                x: hero.x + hero.width
                y: 14 - lcd.capsAt
                text: lcd.signFirst ? "" : lcd.sign
            }

            // Which display's curve, when there are several: the chosen one inverted.
            Row {
                id: chips

                visible: day.curves.length > 1
                x: lcd.artWidth - width
                spacing: 2

                Repeater {
                    model: day.curves.length > 1 ? day.curves : []

                    delegate: Rectangle {
                        id: channel

                        required property var modelData
                        required property int index
                        readonly property bool current: index === root.selected

                        width: word.width + 3
                        height: 10
                        color: current ? lcd.ink : root.style.glass
                        activeFocusOnTab: true
                        Accessible.role: Accessible.RadioButton
                        Accessible.name: modelData.monitorId
                        Accessible.checkable: true
                        Accessible.checked: channel.current
                        Accessible.onPressAction: root.selected = channel.index
                        Keys.onSpacePressed: root.selected = channel.index
                        Keys.onReturnPressed: root.selected = channel.index

                        Say {
                            id: word
                            x: 2
                            y: 1 - lcd.capsAt + 1
                            text: DayCurve.shortName(channel.modelData.monitorId)
                            color: channel.current ? root.style.glass : lcd.ink
                        }
                        Rectangle {
                            visible: channel.activeFocus
                            y: parent.height + 1
                            width: parent.width
                            height: 1
                            color: lcd.ink
                        }
                        MouseArea {
                            anchors.fill: parent
                            anchors.margins: -1
                            cursorShape: Qt.PointingHandCursor
                            onClicked: root.selected = channel.index
                        }
                    }
                }
            }
            // What the number is: the time under the pointer, a value still on its way, or now.
            Say {
                x: lcd.artWidth - width
                y: 14 - lcd.capsAt
                maximumArtWidth: lcd.artWidth - 60
                text: day.scrubbing ? Format.timeText(day.readTime).replace(/[\u2009\u202f]/g, " ")
                    : day.appliedNow >= 0 && day.appliedNow !== Math.round(day.readTarget)
                    ? Tr.srI18ndc(root.domain, "What the daemon last wrote, in percent", "Applied %1", day.appliedNow)
                    : Tr.srI18ndc(root.domain, "Brightness the curve targets at the current time", "Target now")
            }

            // The present: an arrow over its column.
            Repeater {
                model: 3

                delegate: Rectangle {
                    required property int index

                    readonly property int column: Math.min(lcd.columns - 1, Math.floor(
                        (day.now - day.t0) / Math.max(1, day.t1 - day.t0) * lcd.columns))

                    visible: day.nowInDay
                    x: lcd.graphLeft + column * lcd.cell - 2 + index
                    y: lcd.graphTop - 5 + index
                    width: 6 - 2 * index
                    height: 1
                    color: lcd.ink
                }
            }

            // Six, noon, eighteen under their columns.
            Repeater {
                model: [0.25, 0.5, 0.75]

                delegate: Item {
                    id: tick

                    required property real modelData

                    x: lcd.graphLeft + Math.floor(modelData * lcd.columns) * lcd.cell

                    Rectangle {
                        y: lcd.graphBottom
                        width: 2
                        height: 2
                        color: lcd.ink
                    }
                    Say {
                        x: -Math.floor(width / 2)
                        y: lcd.graphBottom + 3 - lcd.capsAt
                        text: Format.timeShortText(day.t0 + tick.modelData * (day.t1 - day.t0))
                    }
                }
            }

            Repeater {
                model: lcd.next

                delegate: Say {
                    required property string modelData
                    required property int index

                    x: Math.floor((lcd.artWidth - width) / 2)
                    y: lcd.graphBottom + 14 - lcd.capsAt + lcd.pitch * index
                    maximumArtWidth: lcd.artWidth
                    text: modelData
                }
            }

            MouseArea {
                y: lcd.graphTop
                width: lcd.artWidth
                height: lcd.levels * lcd.cell
                acceptedButtons: Qt.NoButton
                hoverEnabled: true
                onExited: day.scrubTime = -1
                onPositionChanged: mouse => {
                    day.scrubTime = day.timeAt((mouse.x - lcd.graphLeft) / Math.max(1, lcd.columns * lcd.cell));
                }
            }
        }

        // The graph, one picture beside the surface: a Canvas inside it would be drawn at the
        // screen's ratio and shrunk to dots of uneven strength. `dot` is whole device pixels.
        Canvas {
            id: film

            readonly property real dot: lcd.unit

            x: lcd.x + lcd.graphLeft * dot
            y: lcd.y + lcd.graphTop * dot
            width: lcd.columns * lcd.cell * dot
            height: lcd.levels * lcd.cell * dot
            renderTarget: Canvas.Image
            smooth: false
            canvasSize: Qt.size(width, height)

            readonly property var scene: [width, lcd.ink, day.samples, day.t0, day.now, day.scrubTime]
            onSceneChanged: requestPaint()

            onPaint: {
                const c = getContext("2d");
                c.clearRect(0, 0, width, height);
                const n = lcd.columns;
                const span = Math.max(1, day.t1 - day.t0);
                const column = t => Math.floor((t - day.t0) / span * n);
                const nowAt = day.nowInDay ? Math.min(n - 1, column(day.now)) : -1;
                const readAt = day.scrubbing ? Math.min(n - 1, column(day.scrubTime)) : -1;
                c.fillStyle = lcd.ink;
                for (let i = 0; i < n; ++i) {
                    const t = day.t0 + (i + 0.5) / n * span;
                    const value = day.valueAt(t, "pct");
                    const clear = day.valueAt(t, "pctNoWeather");
                    const lit = value < 0 ? 0 : Math.max(1, Math.round(value / 100 * lcd.levels));
                    const open = clear < 0 ? 0 : Math.round(clear / 100 * lcd.levels);
                    for (let k = 0; k < lcd.levels; ++k) {
                        c.globalAlpha = k < lit ? 1 : (k < open ? 0.42
                            : (i === nowAt || i === readAt ? 0.42 : (root.style.day ? 0.13 : 0.16)));
                        c.fillRect(i * lcd.cell * dot, (lcd.levels - 1 - k) * lcd.cell * dot,
                                       (lcd.cell - 1) * dot, (lcd.cell - 1) * dot);
                    }
                }
            }
        }
    }
}
