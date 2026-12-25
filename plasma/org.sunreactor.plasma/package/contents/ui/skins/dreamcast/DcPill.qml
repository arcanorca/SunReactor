/*
 * The menu's pill: flat, two bands, the water shows through both. The console tells
 * the chosen item by motion and full opacity against see-through ones; standing
 * still, the chosen pill is solid, a step larger, inside a wide bright ring.
 */

pragma ComponentBehavior: Bound

import QtQuick

Item {
    id: root

    required property DcStyle style
    property string label: ""
    property string hint: ""
    property bool current: false
    property bool arrow: false
    property bool focused: false
    /*! One of the style's four: [fill, ring, chosen fill, chosen ring]. */
    property var tone: style.blue

    signal clicked()
    signal arrowClicked()

    /*! Room on every side for the chosen pill's growth. */
    readonly property real grow: 2 * style.px
    readonly property real side: style.snap(style.unit * 0.55)
    readonly property real labelRoom: width - 2 * side
        - (hintText.visible ? hintText.implicitWidth + style.gap2 : 0) - (arrow ? sign.width + style.gap : 0)

    implicitWidth: 2 * side + caption.natural
                   + (hint.length > 0 ? hintText.natural + style.gap2 : 0)
                   + (arrow ? sign.width + style.gap : 0)
    implicitHeight: style.pillHeight + 2 * grow
    opacity: enabled ? 1 : 0.5
    activeFocusOnTab: enabled
    Keys.onSpacePressed: clicked()
    Keys.onReturnPressed: clicked()
    Keys.onEnterPressed: clicked()
    Keys.onDownPressed: event => {
        event.accepted = arrow;
        if (arrow) {
            arrowClicked();
        }
    }

    Rectangle {
        anchors.fill: parent
        anchors.topMargin: root.current ? 0 : root.grow
        anchors.bottomMargin: anchors.topMargin
        radius: height / 2
        antialiasing: true
        color: root.current ? root.tone[2] : root.tone[0]
        border.width: (root.current ? 5 : 4) * root.style.px
        border.color: root.current ? root.tone[3] : root.tone[1]
    }
    // Keyboard focus, or the pointer: a white line inside the ring.
    Rectangle {
        visible: root.focused || root.activeFocus || mouse.containsMouse
        property bool auditIgnore: true
        anchors.fill: parent
        anchors.topMargin: root.current ? 0 : root.grow
        anchors.bottomMargin: anchors.topMargin
        radius: height / 2
        antialiasing: true
        color: "transparent"
        border.width: (root.focused || root.activeFocus ? 2 : 1) * root.style.px
        border.color: root.style.white
    }

    Row {
        id: row

        x: root.style.snap((root.width - width) / 2)
        y: root.style.snap((root.height - caption.implicitHeight) / 2)

        DcText {
            id: caption
            style: root.style
            text: root.label
            maximumWidth: Math.max(1, root.labelRoom + root.style.px)
            width: shownWidth
        }
        Item {
            visible: hintText.visible
            width: root.style.gap2
            height: 1
        }
        DcText {
            id: hintText
            style: root.style
            visible: root.hint.length > 0
            text: root.hint
        }
        Item {
            visible: root.arrow
            width: root.style.gap
            height: 1
        }
        DcArrow {
            id: sign
            style: root.style
            visible: root.arrow
            color: root.style.white
            rows: 4
            y: root.style.snap((caption.implicitHeight - height) / 2)
        }
    }

    MouseArea {
        id: mouse

        anchors.fill: parent
        hoverEnabled: true
        cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
        onClicked: root.clicked()
    }
    MouseArea {
        visible: root.arrow
        x: row.x + sign.x - root.style.gap
        width: root.width - x
        height: root.height
        cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
        onClicked: root.arrowClicked()
    }
}
