/*
 * Art-pixel rectangles {x, y, w, h, c} drawn into the parent: every frame, bevel
 * and control of the pixel skins, one Rectangle each, antialiasing off.
 */

pragma ComponentBehavior: Bound

import QtQuick

Repeater {
    id: root

    property var rects: []

    model: rects

    delegate: Rectangle {
        required property var modelData

        x: modelData.x
        y: modelData.y
        width: modelData.w
        height: modelData.h
        color: modelData.c
        antialiasing: false
    }
}
