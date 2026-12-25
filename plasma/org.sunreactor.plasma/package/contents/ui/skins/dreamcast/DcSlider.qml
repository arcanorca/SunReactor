/*
 * The settings screen's field as a slider: the part up to the value wears the field's
 * chosen colour, a ball marks its end. The limits of the automatic range are notches
 * in the field's edges, the curve's target the console's green sign under it.
 * Behaviour as the other skins' sliders: throttled while dragged, keys move one step,
 * ten with PageUp and PageDown.
 */

pragma ComponentBehavior: Bound

import QtQuick

import "../../components"

Item {
    id: root

    required property DcStyle style
    /*! The automatic range, drawn as notches; -1 for none. */
    property int minPct: -1
    property int maxPct: -1
    property real from: 0
    property real to: 100
    /*! The value the owner shows (the override, else the applied value). */
    property real value: 0
    /*! False until the daemon has reported a value: no thumb, dimmed track. */
    property bool known: true
    /*! Where the automatic curve is now; -1 for none. */
    property real target: -1

    /*! The value the user asked for: throttled while dragging, and on release or key. */
    signal requested(int value)

    readonly property bool dragging: pointer.pressed
    readonly property int shown: held.shown

    readonly property real thumbD: style.snap(style.fieldHeight + 2 * style.px)
    readonly property real trackH: style.fieldHeight
    /*! Room under the field for the target's sign. */
    readonly property real signRoom: target >= 0 ? 7 * style.px : 0
    readonly property real trackX: thumbD / 2
    readonly property real trackW: Math.max(1, width - thumbD)
    readonly property real ratio: Math.max(0, Math.min(1, (shown - from) / Math.max(1, to - from)))

    function xOf(v) {
        return trackX + Math.max(0, Math.min(1, (v - from) / Math.max(1, to - from))) * trackW;
    }
    function valueAt(x) {
        const r = Math.max(0, Math.min(1, (x - trackX) / trackW));
        return Math.round(from + r * (to - from));
    }
    function nudge(step) {
        if (root.known) {
            held.step(step);
        }
    }

    implicitWidth: 120
    implicitHeight: thumbD + signRoom
    opacity: known ? 1 : 0.5
    activeFocusOnTab: true

    Accessible.role: Accessible.Slider
    Accessible.onIncreaseAction: root.nudge(1)
    Accessible.onDecreaseAction: root.nudge(-1)

    Keys.onLeftPressed: root.nudge(-1)
    Keys.onDownPressed: root.nudge(-1)
    Keys.onRightPressed: root.nudge(1)
    Keys.onUpPressed: root.nudge(1)
    Keys.onPressed: event => {
        if (event.key === Qt.Key_PageDown) {
            root.nudge(-10);
            event.accepted = true;
        } else if (event.key === Qt.Key_PageUp) {
            root.nudge(10);
            event.accepted = true;
        } else if (event.key === Qt.Key_Home) {
            held.set(root.from);
            event.accepted = true;
        } else if (event.key === Qt.Key_End) {
            held.set(root.to);
            event.accepted = true;
        }
    }

    SliderValue {
        id: held

        value: Math.round(root.value)
        from: root.from
        to: root.to
        pressed: pointer.pressed
        onCommitted: val => root.requested(val)
    }

    DcField {
        id: track

        style: root.style
        y: root.style.px
        width: root.width
        height: root.trackH
    }
    Rectangle {
        visible: root.known
        x: track.border.width
        y: track.y + track.border.width
        width: root.xOf(root.shown) - x
        height: track.height - 2 * track.border.width
        topLeftRadius: 2 * root.style.px
        bottomLeftRadius: topLeftRadius
        antialiasing: true
        color: root.style.chosen
    }

    // The limits of the automatic range: a notch in the upper and the lower edge.
    Repeater {
        model: [root.minPct, root.maxPct]

        delegate: Item {
            id: notch

            required property int modelData

            visible: modelData >= 0
            x: root.style.snap(root.xOf(modelData) - root.style.px)
            y: track.y
            height: track.height

            Repeater {
                model: 2

                delegate: Rectangle {
                    required property int index

                    y: index * (notch.height - height)
                    width: 2 * root.style.px
                    height: 6 * root.style.px
                    color: root.style.white
                }
            }
        }
    }

    // Where the automatic curve wants the display.
    DcArrow {
        visible: root.known && root.target >= 0
        style: root.style
        up: true
        x: root.style.snap(root.xOf(root.target) - width / 2)
        y: track.y + track.height + 2 * root.style.px
    }

    Image {
        id: thumb

        visible: root.known
        width: root.thumbD
        height: root.thumbD
        x: root.style.snap(root.xOf(root.shown) - width / 2)
        sourceSize: Qt.size(Math.round(width * root.style.dpr), Math.round(width * root.style.dpr))
        source: Qt.resolvedUrl("assets/ball.png")
    }

    // Keyboard focus: a white line round the field.
    Rectangle {
        visible: root.known && root.activeFocus
        property bool auditIgnore: true
        anchors.fill: track
        radius: track.radius
        color: "transparent"
        border.width: 2 * root.style.px
        border.color: root.style.white
    }

    MouseArea {
        id: pointer

        anchors.fill: parent
        enabled: root.known
        cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
        onPressed: mouse => {
            root.forceActiveFocus(Qt.MouseFocusReason);
            held.drag(root.valueAt(mouse.x));
        }
        onPositionChanged: mouse => {
            if (pointer.pressed) {
                held.drag(root.valueAt(mouse.x));
            }
        }
        onReleased: held.finish()
        onCanceled: held.finish()
    }
}
