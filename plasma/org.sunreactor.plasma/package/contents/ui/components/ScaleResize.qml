/*
 * The popup's size by its edges and corners: a second way to set "Interface
 * scale" (uiScale). The resize itself is Plasma's (the compositor's), found by
 * PopupResize. While it lasts the widget writes no window size: its size limits
 * are fixed at the press, so the compositor stops at them like at any window's,
 * and the content's scale follows the window - its width for a side or a
 * corner, its height for the top or bottom edge. The scale is stored, and the
 * window fitted to the content, when the pointer lets go: released() says so for
 * sure, rested() (let go over another program's window) after a short quiet.
 */

import QtQuick
import org.sunreactor.plasma

import "../engine/ScaleHelper.js" as ScaleHelper

Item {
    id: root

    /*! The popup's content; its window is the one resized. */
    property Item target
    /*! The scale on screen and the range a resize may reach, percent. */
    property int current: 100
    property int lowest: 60
    property int highest: 250
    /*! The preferred size to hold while resizing, and the smallest either side may get. */
    property size preferred
    property real floor: 0

    readonly property bool active: startScale > 0
    /*! The scale to draw at while resizing; 0 = the stored one. */
    property int liveScale: 0
    property int startScale: 0
    property int storedScale: 0
    property size startSize
    property size held
    property bool sideways: false
    property size minimum
    property size maximum

    /*! Very likely let go: the window may be fitted to the content. */
    property bool settled: false

    /*! uiScale to store: once per resize, once more if it goes on after a pause. */
    signal committed(int scale)

    function begin(edges: int): void {
        const start = root.current;
        const low = Math.min(root.lowest, start) / start;
        const high = Math.max(root.highest, start) / start;
        const w = root.target.width;
        const h = root.target.height;
        root.startSize = Qt.size(w, h);
        root.held = root.preferred;
        root.sideways = (edges & (Qt.LeftEdge | Qt.RightEdge)) !== 0;
        root.minimum = Qt.size(Math.min(w, Math.max(root.floor, Math.ceil(w * low))),
                               Math.min(h, Math.max(root.floor, Math.ceil(h * low))));
        root.maximum = Qt.size(Math.floor(w * high), Math.floor(h * high));
        root.settled = false;
        root.storedScale = start;
        root.startScale = start;
    }

    // Our own fit of the window is not the user's resize.
    function fitted(): bool {
        return root.settled && Math.abs(root.target.width - root.preferred.width) < 1
            && Math.abs(root.target.height - root.preferred.height) < 1;
    }

    function store(): void {
        if (root.liveScale > 0 && root.liveScale !== root.storedScale) {
            root.storedScale = root.liveScale;
            root.committed(root.liveScale);
        }
    }

    function follow(): void {
        if (!root.active || root.fitted()) {
            return;
        }
        root.settled = false;
        const now = root.sideways ? root.target.width : root.target.height;
        const then = root.sideways ? root.startSize.width : root.startSize.height;
        // Until the window really changes, the press was only a press.
        if (root.liveScale === 0 && Math.abs(now - then) <= 1) {
            return;
        }
        root.liveScale = ScaleHelper.followScale(root.startScale, then, now,
                                             Math.min(root.lowest, root.startScale),
                                             Math.max(root.highest, root.startScale));
    }

    function end(): void {
        if (!root.active) {
            return;
        }
        root.follow();
        still.stop();
        // Stored first: the drawn scale then goes from the live one to the same stored one.
        root.store();
        root.liveScale = 0;
        root.startScale = 0;
        root.settled = false;
    }

    Timer {
        id: still

        interval: 60
        onTriggered: {
            root.store();
            root.settled = true;
        }
    }

    // Once per frame however many sizes arrive.
    Connections {
        target: root.target
        enabled: root.active

        function onWidthChanged(): void {
            still.stop();
            Qt.callLater(root.follow);
        }
        function onHeightChanged(): void {
            still.stop();
            Qt.callLater(root.follow);
        }
    }

    PopupResize {
        objectName: "popupResize"
        item: root.enabled ? root.target : null
        onPressed: edges => root.begin(edges)
        onReleased: root.end()
        onRested: {
            if (root.active && !root.settled) {
                still.restart();
            }
        }
    }
}
