/* The settings screen's purple field, its edge a shade darker, its corners barely cut. */

pragma ComponentBehavior: Bound

import QtQuick

Rectangle {
    required property DcStyle style

    color: style.field
    radius: 3 * style.px
    border.width: style.px
    border.color: style.fieldEdge
    antialiasing: true
}
