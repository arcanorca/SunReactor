/* The settings screen's bar: flat, see-through navy, a full round at the left end. */

pragma ComponentBehavior: Bound

import QtQuick

Rectangle {
    id: root

    required property DcStyle style
    default property alias content: inner.data
    property real padTop: style.snap(style.unit * 0.15)
    property real padBottom: style.snap(style.unit * 0.35)
    readonly property real padLeft: style.snap(style.unit * 0.95)
    readonly property real padRight: style.gap2

    color: style.bar
    topLeftRadius: Math.min(height / 2, style.snap(style.unit * 1.5))
    bottomLeftRadius: topLeftRadius
    topRightRadius: 5 * style.px
    bottomRightRadius: topRightRadius
    antialiasing: true

    Item {
        id: inner

        anchors.fill: parent
        anchors.leftMargin: root.padLeft
        anchors.rightMargin: root.padRight
        anchors.topMargin: root.padTop
        anchors.bottomMargin: root.padBottom
    }
}
