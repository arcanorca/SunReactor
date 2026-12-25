/* The settings dialog's green sign, a triangle of whole console pixels, up or down. */

pragma ComponentBehavior: Bound

import QtQuick

Item {
    id: root

    required property DcStyle style
    property bool up: false
    property int rows: 5
    property color color: style.sign

    implicitWidth: rows * 2 * style.px
    implicitHeight: rows * style.px

    Repeater {
        model: root.rows

        delegate: Rectangle {
            required property int index

            readonly property int inset: root.up ? root.rows - 1 - index : index

            x: inset * root.style.px
            y: index * root.style.px
            width: root.width - 2 * x
            height: root.style.px
            color: root.color
        }
    }
}
