/*
 * A hit area that is also a button for the keyboard and for screen readers:
 * Tab reaches it, Space and Return press it, and keyboard focus draws a ring.
 */

pragma ComponentBehavior: Bound

import QtQuick

MouseArea {
    id: root

    /*! What a screen reader calls it. */
    required property string name
    property color ring

    signal activated()

    cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
    activeFocusOnTab: enabled && visible
    onClicked: activated()

    Accessible.role: Accessible.Button
    Accessible.name: name
    Accessible.onPressAction: activated()
    Keys.onSpacePressed: activated()
    Keys.onReturnPressed: activated()
    Keys.onEnterPressed: activated()

    Rectangle {
        visible: root.activeFocus
        anchors.fill: parent
        color: "transparent"
        border.width: 2
        border.color: root.ring
    }
}
