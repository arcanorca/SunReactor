/*
 * The popup's resize corner: a second way to set "Interface scale" (uiScale).
 *
 * The scale is applied on release only. While the button is down the window
 * does not change, so the pointer's window-relative position depends on the
 * pointer alone: there is no path from the result back to the input, and the
 * drag cannot oscillate (a Wayland popup has no global position, and Plasma
 * moves it when its size changes). Until then an outline and the percentage
 * show the new size; an outline larger than the popup stops at its edges.
 *
 * The item fills the popup and takes presses only in its corner. Its host puts
 * it under the content, so a button there keeps its clicks; the drawing goes
 * to `above`, over everything.
 */

pragma ComponentBehavior: Bound

import QtQuick

import "../engine/ScaleHelper.js" as ScaleHelper
import "../Format.js" as Format

Item {
    id: root

    /*! The corner: right or left, bottom or top. */
    property bool atRight: false
    property bool atBottom: false
    /*! The scale on screen and the range a drag may reach, percent. */
    property int current: 100
    property int minimum: 50
    property int maximum: 250
    /*! Where the pointer is, in this item, while pointerInside: the grip shows near its corner. */
    property point pointer: Qt.point(0, 0)
    property bool pointerInside: false
    property Item above: root
    property color ink: "gray"
    property color accent: "gray"
    property color paper: "black"
    property color paperInk: "white"
    property real textSize: 13
    property string accessibleName

    /*! uiScale to store: once per drag, 0 (automatic) for a double click. */
    signal committed(int scale)

    readonly property bool dragging: area.dragging
    readonly property int value: area.dragging ? area.value : current
    readonly property real side: 22
    readonly property bool near: pointerInside
        && Math.abs(pointer.x - (atRight ? width : 0)) < 3 * side
        && Math.abs(pointer.y - (atBottom ? height : 0)) < 3 * side

    function cancel(): void {
        area.dragging = false;
        area.armed = false;
    }

    Shortcut {
        sequences: [StandardKey.Cancel]
        enabled: area.dragging
        onActivated: root.cancel()
    }

    MouseArea {
        id: area

        property bool armed: false
        property bool dragging: false
        property int start: 100
        property int value: 100
        property point from
        property real reach: 1

        /*! The distance from the corner opposite the grip. */
        function distance(p): real {
            return Math.hypot(p.x - (root.atRight ? 0 : root.width), p.y - (root.atBottom ? 0 : root.height));
        }

        objectName: "scaleGrip"
        x: root.atRight ? root.width - width : 0
        y: root.atBottom ? root.height - height : 0
        width: root.side
        height: root.side
        hoverEnabled: true
        preventStealing: true
        cursorShape: root.atRight === root.atBottom ? Qt.SizeFDiagCursor : Qt.SizeBDiagCursor
        Accessible.role: Accessible.Grip
        Accessible.name: root.accessibleName

        onPressed: mouse => {
            from = mapToItem(root, mouse.x, mouse.y);
            reach = Math.max(1, distance(from));
            start = root.current;
            value = start;
            armed = true;
        }
        onPositionChanged: mouse => {
            if (!armed) {
                return;
            }
            const p = mapToItem(root, mouse.x, mouse.y);
            // A click that trembles is not a drag: it must not fix an automatic scale.
            if (!dragging && Math.hypot(p.x - from.x, p.y - from.y) < Application.styleHints.startDragDistance) {
                return;
            }
            dragging = true;
            value = ScaleHelper.dragScale(start, reach, distance(p), root.minimum, root.maximum);
        }
        onReleased: {
            const chosen = dragging && value !== start ? value : -1;
            root.cancel();
            if (chosen > 0) {
                root.committed(chosen);
            }
        }
        onCanceled: root.cancel()
        onDoubleClicked: {
            root.cancel();
            root.committed(0);
        }
    }

    // Two strokes across the corner.
    Item {
        parent: root.above
        x: root.atRight ? root.above.width - width : 0
        y: root.atBottom ? root.above.height - height : 0
        z: 1001
        width: root.side
        height: root.side
        visible: root.visible && (root.near || area.containsMouse || area.dragging)

        Repeater {
            model: [7, 12]

            Rectangle {
                required property int modelData

                x: (root.atRight ? root.side - modelData / 2 : modelData / 2) - width / 2
                y: (root.atBottom ? root.side - modelData / 2 : modelData / 2) - height / 2
                width: modelData * Math.SQRT2
                height: 1.5
                rotation: root.atRight === root.atBottom ? -45 : 45
                antialiasing: true
                color: root.ink
            }
        }
    }

    // The size to come, held at the corner that stays, and its percentage.
    Rectangle {
        objectName: "scaleOutline"
        parent: root.above
        z: 1001
        visible: area.dragging
        width: Math.min(root.above.width, root.above.width * area.value / area.start)
        height: Math.min(root.above.height, root.above.height * area.value / area.start)
        x: root.atRight ? 0 : root.above.width - width
        y: root.atBottom ? 0 : root.above.height - height
        color: "transparent"
        border.width: 2
        border.color: root.accent

        Rectangle {
            anchors.centerIn: parent
            width: label.implicitWidth + root.textSize * 2
            height: label.implicitHeight + root.textSize
            radius: height / 4
            color: root.paper
            border.width: 1
            border.color: root.accent

            Text {
                id: label

                anchors.centerIn: parent
                textFormat: Text.PlainText
                text: Format.percent(root.value)
                color: root.paperInk
                font.pixelSize: root.textSize
                font.bold: true
            }
        }
    }
}
