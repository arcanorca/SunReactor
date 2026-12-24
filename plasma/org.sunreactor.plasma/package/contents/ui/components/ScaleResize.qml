/*
 * The popup's size by its edges and corners: a second way to set "Interface
 * scale" (uiScale). The resize itself is Plasma's (the compositor's), found by
 * PopupResize. While it lasts the widget writes no window size: its size limits
 * are fixed at the press, so the compositor stops at them like at any window's,
 * and the content's scale follows the window - its width for a side or a
 * corner, its height for the top or bottom edge. The scale is stored once, when
 * the pointer lets go.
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
    property int scale: 0
    property int startScale: 0
    property size startSize
    property size held
    property bool sideways: false
    property size minimum
    property size maximum

    /*! uiScale to store: once per resize. */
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
        root.startScale = start;
    }

    function follow(): void {
        if (!root.active) {
            return;
        }
        const now = root.sideways ? root.target.width : root.target.height;
        const then = root.sideways ? root.startSize.width : root.startSize.height;
        // Until the window really changes, the press was only a press.
        if (root.scale === 0 && Math.abs(now - then) <= 1) {
            return;
        }
        root.scale = ScaleHelper.followScale(root.startScale, then, now,
                                             Math.min(root.lowest, root.startScale),
                                             Math.max(root.highest, root.startScale));
    }

    function end(): void {
        if (!root.active) {
            return;
        }
        root.follow();
        // Stored first: the drawn scale then goes from the live one to the same stored one.
        if (root.scale > 0 && root.scale !== root.startScale) {
            root.committed(root.scale);
        }
        root.scale = 0;
        root.startScale = 0;
    }

    // Once per frame however many sizes arrive.
    Connections {
        target: root.target
        enabled: root.active

        function onWidthChanged(): void {
            Qt.callLater(root.follow);
        }
        function onHeightChanged(): void {
            Qt.callLater(root.follow);
        }
    }

    PopupResize {
        item: root.enabled ? root.target : null
        onPressed: edges => root.begin(edges)
        onReleased: root.end()
    }
}
