/*
 * 0..100 % in the machine's own control (inside a PixelSurface, art px): a
 * System 6 scroll bar, a Workbench proportional gadget, a row of C64 blocks, a
 * Game Boy energy bar, or discrete cells. With `gauge` it only shows a level.
 * The range outside minMark..maxMark is visibly not usable.
 *
 * Keyboard: Left/Down -1, Right/Up +1, Page Up/Down +-10, Home/End.
 * Mouse: press or drag picks the value under the pointer; the scroll bar's arrows
 * step by 5. Changes are emitted as `committed(value)` at most every 250 ms while
 * the user is still moving (DDC/CI dislikes request storms) and once on release.
 */

pragma ComponentBehavior: Bound

import QtQuick
import org.sunreactor.plasma

import "../../components"
import "../../engine"
import "PixelChrome.js" as Chrome

Item {
    id: root

    required property Theme theme
    required property PixelStyle style
    /*! Current value 0..100, or -1 when unknown (then the control is inert). */
    property int value: -1
    property int from: 0
    property int to: 100
    property int minMark: -1
    property int maxMark: -1
    property bool gauge: false
    property bool interactive: true
    property string accessibleName: ""

    signal committed(int value)

    // Accessible value interface (read by QAccessibleQuickItem for sliders).
    readonly property int minimumValue: from
    readonly property int maximumValue: to
    readonly property int stepSize: 1

    property bool editing: false
    property int localValue: 0
    readonly property bool known: value >= 0
    readonly property int shown: editing ? localValue : Math.max(0, value)
    readonly property bool live: interactive && !gauge && known && enabled
    readonly property bool touched: activeFocus || editing

    /*! The scroll bar keeps an arrow box at each end. */
    readonly property int endWidth: style.mac && !gauge ? 16 : 0
    readonly property int thumbWidth: gauge ? 0 : (style.mac ? 16 : (style.amiga ? 14 : 0))
    /*! Art x of 0 % and the pixels from there to 100 %. */
    readonly property int zero: style.mac && !gauge ? 15 : (style.c64 ? 0 : 2)
    readonly property int travel: Math.max(1, style.mac && !gauge ? width - 46
                                              : (style.c64 ? width : width - 4 - thumbWidth))

    implicitHeight: style.sliderHeight
    height: implicitHeight
    activeFocusOnTab: live

    Accessible.role: gauge ? Accessible.ProgressBar : Accessible.Slider
    Accessible.name: accessibleName
    Accessible.description: known ? shown + "%" : ""
    Accessible.focusable: live
    Accessible.onIncreaseAction: step(1)
    Accessible.onDecreaseAction: step(-1)

    function setLocal(v, fromKey) {
        const clamped = Math.max(from, Math.min(to, Math.round(v)));
        if (!editing) {
            editing = true;
            localValue = Math.max(0, value);
        }
        if (clamped === localValue && throttle.pending) {
            return;
        }
        localValue = clamped;
        if (fromKey) {
            throttle.nudge(clamped);
            settle.restart();
        } else {
            throttle.schedule(clamped);
        }
    }

    function step(delta) {
        if (live) {
            setLocal((editing ? localValue : value) + delta, true);
        }
    }

    function finish() {
        throttle.release(editing ? localValue : undefined);
        settle.restart();
    }

    function valueAt(x) {
        return Math.max(from, Math.min(to, Math.round((x - zero - thumbWidth / 2) / travel * 100)));
    }

    // While the daemon catches up, keep showing what the user picked.
    CommitThrottle {
        id: throttle

        reportedValue: root.value
        onCommitted: val => root.committed(val)
    }

    Timer {
        id: settle

        interval: 1500
        onTriggered: {
            if (!mouse.pressed && !throttle.pending) {
                root.editing = false;
            }
        }
    }

    Keys.onPressed: event => {
        const deltas = {};
        deltas[Qt.Key_Left] = -1;
        deltas[Qt.Key_Down] = -1;
        deltas[Qt.Key_Right] = 1;
        deltas[Qt.Key_Up] = 1;
        deltas[Qt.Key_PageDown] = -10;
        deltas[Qt.Key_PageUp] = 10;
        deltas[Qt.Key_Home] = -100;
        deltas[Qt.Key_End] = 100;
        if (deltas[event.key] !== undefined) {
            event.accepted = true;
            root.step(deltas[event.key]);
        }
    }

    /*! Art x of a percentage along the track. */
    function xOf(percent) {
        return zero + Math.round(Math.max(0, Math.min(100, percent)) * travel / 100);
    }

    readonly property int lowX: minMark >= 0 ? xOf(minMark) : xOf(0)
    readonly property int highX: maxMark >= 0 ? xOf(maxMark) + thumbWidth : xOf(100) + thumbWidth

    /*! The pattern of the usable range: a dithered scroll bar track or C64 shade. */
    PixelDither {
        visible: (root.style.mac && !root.gauge) || root.style.c64
        x: root.style.c64 ? root.lowX : Math.max(16, root.lowX)
        y: root.style.c64 ? 0 : 1
        width: Math.max(0, Math.min(root.style.c64 ? root.width : root.width - 16, root.highX) - x)
        height: root.style.c64 ? 7 : root.height - 2
        colors: [root.style.paper, root.style.c64 ? root.theme.borderInactive : root.style.ink]
        level: 0.25
        pattern: "bayer2"
    }

    /*! The Workbench gadget ghosts what is out of range. */
    Repeater {
        model: root.style.amiga && !root.gauge ? [[2, root.lowX], [root.highX, root.width - 2]] : []

        delegate: PixelDither {
            required property var modelData

            x: modelData[0]
            y: 2
            width: Math.max(0, modelData[1] - modelData[0])
            height: root.height - 4
            colors: [root.style.paper, root.style.ink]
            level: 0.25
            pattern: "bayer2"
        }
    }

    function chrome() {
        const out = [];
        const W = width;
        const H = height;
        const s = style;
        const at = xOf(shown);
        if (s.mac && gauge) {
            Chrome.ring(out, 0, 4, W, 8, s.ink);
            Chrome.push(out, 2, 6, at - 2, 4, s.ink);
        } else if (s.mac) {
            Chrome.push(out, 16, 0, W - 32, 1, s.ink);
            Chrome.push(out, 16, H - 1, W - 32, 1, s.ink);
            // Arrow boxes with their hollow arrows.
            for (const [bx, dir] of [[0, -1], [W - 16, 1]]) {
                Chrome.push(out, bx, 0, 16, H, s.paper);
                Chrome.ring(out, bx, 0, 16, H, s.ink);
                const tip = dir < 0 ? bx + 4 : bx + 11;
                for (let i = 0; i < 5; ++i) {
                    Chrome.push(out, tip - dir * i, 7 - i, 1, 1, s.ink);
                    Chrome.push(out, tip - dir * i, 8 + i, 1, 1, s.ink);
                }
                Chrome.push(out, tip - dir * 4 - (dir < 0 ? 0 : 3), 5, 4, 1, s.ink);
                Chrome.push(out, tip - dir * 4 - (dir < 0 ? 0 : 3), 10, 4, 1, s.ink);
                Chrome.push(out, tip - dir * 7, 5, 1, 6, s.ink);
            }
            if (known) {
                Chrome.push(out, at, 0, 16, H, touched ? s.ink : s.paper);
                Chrome.ring(out, at, 0, 16, H, s.ink);
            }
        } else if (s.amiga) {
            Chrome.ring(out, 0, 0, W, H, s.ink);
            if (gauge) {
                Chrome.push(out, 2, 2, at - 2, H - 4, s.select);
            } else if (known) {
                Chrome.push(out, at, 2, thumbWidth, H - 4, touched ? s.select : s.ink);
            }
        } else if (s.c64) {
            // Character cells; the last one fills in eighths.
            const lit = known ? at : 0;
            for (let x = 0; x < lit; x += 8) {
                Chrome.push(out, x, 0, Math.min(7, lit - x), 7, touched || gauge ? s.hot : s.ink);
            }
        } else if (s.dmg) {
            Chrome.ring(out, 0, 0, W, H, s.ink, 2);
            // In use: a second frame, as the chosen menu box has.
            if (touched) {
                Chrome.ring(out, -2, -2, W + 4, H + 4, s.ink, 3);
            }
            if (known) {
                Chrome.push(out, 2, 2, at - 2, H - 4, s.ink);
            }
            for (const mark of [minMark, maxMark]) {
                if (mark >= 0) {
                    Chrome.push(out, xOf(mark) - 1, 1, 1, H - 2, s.mid);
                }
            }
        } else {
            for (let x = 0; x < W - 2; x += 4) {
                const on = known && x < at - zero;
                const outside = x + 3 <= lowX - zero || x >= highX - zero;
                Chrome.push(out, x, on || !outside ? 0 : H - 1, 3, on || !outside ? H : 1,
                            on ? (touched ? s.hot : s.ink) : s.frame);
            }
        }
        return out;
    }

    PixelRects {
        rects: root.width > 40 ? root.chrome() : []
    }

    MouseArea {
        id: mouse

        property bool onArrow: false

        anchors.fill: parent
        enabled: root.live
        cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
        preventStealing: true
        onPressed: event => {
            root.forceActiveFocus(Qt.MouseFocusReason);
            onArrow = event.x < root.endWidth || event.x >= root.width - root.endWidth;
            if (onArrow) {
                root.step(event.x < root.endWidth ? -5 : 5);
            } else {
                root.setLocal(root.valueAt(event.x), false);
            }
        }
        onPositionChanged: event => {
            if (pressed && !onArrow) {
                root.setLocal(root.valueAt(event.x), false);
            }
        }
        onReleased: if (!onArrow) root.finish()
        onCanceled: if (!onArrow) root.finish()
    }
}
