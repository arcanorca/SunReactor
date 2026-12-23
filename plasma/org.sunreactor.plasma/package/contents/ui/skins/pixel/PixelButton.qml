/*
 * A button inside a PixelSurface (art px), in the machine's idiom:
 *
 *   choice false  a push button (System 6 rounded rect, 1.3 outline gadget,
 *                 [bracketed] C64 text, menu box); `checked` = held down
 *   choice true   one of a set (radio button, lit gadget, reverse video,
 *                 the menu cursor); `checked` = the chosen one
 *
 * `callOut` marks the way back (the System 6 default button's heavy ring, a
 * doubled outline elsewhere); `caret` adds the drop-down triangle. Space, Enter
 * and Return activate; keyboard focus is underlined.
 */

pragma ComponentBehavior: Bound

import QtQuick

import "../../engine"
import "PixelChrome.js" as Chrome

Item {
    id: root

    required property Theme theme
    required property PixelStyle style
    property string text: ""
    property bool choice: false
    property bool checked: false
    property bool callOut: false
    property bool caret: false
    property string accessibleName: text

    signal clicked()

    readonly property bool radio: choice && style.mac
    readonly property bool cursor: choice && style.dmg
    readonly property bool framed: !radio && !cursor && !style.c64 && !(choice && style.kind === "plain")
    /*! On the C64 a button is a key in brackets; reverse video means pressed. */
    readonly property bool bracketed: style.c64 && !choice
    readonly property bool down: mouse.pressed || (checked && !radio && !cursor)
    readonly property int padX: style.c64 ? (choice ? 8 : 2) : (radio ? 0 : (cursor ? 0 : (style.mac ? 9 : (style.amiga ? 5 : 4))))
    readonly property int lead: radio ? 18 : (cursor ? 8 : 0)
    readonly property int caretWidth: caret && !style.c64 ? (label.text.length > 0 ? 12 : 8) : 0

    implicitWidth: lead + label.artWidth + caretWidth + 2 * padX
    implicitHeight: radio ? 16 : (cursor ? 10 : style.buttonHeight)
    width: implicitWidth
    height: implicitHeight
    activeFocusOnTab: enabled

    Accessible.role: choice ? Accessible.RadioButton : Accessible.Button
    Accessible.name: accessibleName
    Accessible.checkable: choice
    Accessible.checked: checked
    Accessible.onPressAction: root.clicked()

    Keys.onPressed: event => {
        if (event.key === Qt.Key_Space || event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
            event.accepted = true;
            root.clicked();
        }
    }

    function chrome() {
        const out = [];
        const W = width;
        const H = height;
        const s = style;
        if (radio) {
            // A 12 px circle, its dot when chosen; a press thickens the ring.
            const rows = [[4, 4], [2, 2, 8, 2], [1, 1, 10, 1], [1, 1, 10, 1], [0, 0, 12, 0]];
            const top = Math.floor((H - 12) / 2);
            const edge = [[4, 0, 4, 1], [2, 1, 2, 1], [8, 1, 2, 1], [1, 2, 1, 2], [10, 2, 1, 2], [0, 4, 1, 4],
                          [11, 4, 1, 4], [1, 8, 1, 2], [10, 8, 1, 2], [2, 10, 2, 1], [8, 10, 2, 1], [4, 11, 4, 1]];
            for (const [x, y, w, h] of edge) {
                Chrome.push(out, x, top + y, w, h, s.ink);
            }
            if (mouse.pressed) {
                for (const [x, y, w, h] of [[4, 1, 4, 1], [1, 4, 1, 4], [10, 4, 1, 4], [4, 10, 4, 1]]) {
                    Chrome.push(out, x, top + y, w, h, s.ink);
                }
            }
            if (checked) {
                Chrome.push(out, 4, top + 3, 4, 6, s.ink);
                Chrome.push(out, 3, top + 4, 6, 4, s.ink);
            }
        } else if (!cursor) {
            if (down) {
                Chrome.push(out, s.mac ? 2 : 0, 0, s.mac ? W - 4 : W, H, s.select);
                if (s.mac) {
                    Chrome.push(out, 1, 1, W - 2, H - 2, s.select);
                    Chrome.push(out, 0, 2, W, H - 4, s.select);
                }
            } else if (framed) {
                Chrome.ring(out, 0, 0, W, H, s.kind === "plain" ? s.hot : s.ink, s.mac ? 3 : (s.dmg ? 1 : 0));
            }
            if (callOut && !down && framed) {
                if (s.mac) {
                    Chrome.ring(out, -4, -4, W + 8, H + 8, s.ink, 5);
                    Chrome.ring(out, -3, -3, W + 6, H + 6, s.ink, 4);
                    Chrome.ring(out, -2, -2, W + 4, H + 4, s.ink, 3);
                } else {
                    Chrome.ring(out, 1, 1, W - 2, H - 2, s.ink, s.dmg ? 1 : 0);
                }
            }
        }
        if (caret && !s.c64) {
            const color = down ? s.selectInk : s.ink;
            const x = W - padX - 7 + (label.text.length > 0 ? 0 : 3);
            const y = Math.floor((H - 4) / 2);
            for (let i = 0; i < 4; ++i) {
                Chrome.push(out, x - 3 + i + (label.text.length > 0 ? 3 : 0), y + i, 7 - 2 * i, 1, color);
            }
        }
        if (activeFocus && enabled) {
            // On the C64 under the key: inside, it would run into the reversed glyphs.
            Chrome.push(out, padX + lead, framed ? H - 3 : (s.c64 ? H + 1 : H - 1), label.artWidth, 1,
                        down && !s.c64 ? s.selectInk : s.hot);
        }
        return out;
    }

    PixelRects {
        rects: root.chrome()
    }

    PixelLabel {
        theme: root.theme
        style: root.style
        visible: root.cursor && (root.checked || root.activeFocus || mouse.pressed)
        y: Math.floor((root.height - capHeight) / 2)
        text: "▶"
        color: root.checked ? root.style.ink : root.style.dim
    }

    PixelLabel {
        id: label

        theme: root.theme
        style: root.style
        x: root.padX + root.lead
        y: Math.floor((root.height - capHeight) / 2)
        text: root.bracketed ? "[" + (root.caret ? root.text + "▼" : root.text) + "]" : root.text
        color: {
            if (root.down && !root.radio && !root.cursor) {
                return root.style.selectInk;
            }
            return root.bracketed ? root.theme.accent : root.style.ink;
        }
    }

    MouseArea {
        id: mouse

        anchors.fill: parent
        cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
        onClicked: {
            root.forceActiveFocus(Qt.MouseFocusReason);
            root.clicked();
        }
    }
}
