/* The ground: the header's flat grey band, then, from a hard edge, the menu's water. */

pragma ComponentBehavior: Bound

import QtQuick

import "../../engine"

Item {
    id: root

    required property Theme theme
    property bool auditIgnore: true
    /*! Where the tab row starts, or -1 while there is none (FullRepresentation). */
    property real headerTop: -1

    readonly property DcStyle style: DcStyle {
        theme: root.theme
    }
    readonly property real edge: headerTop >= 0 ? style.snap(headerTop + style.bandHeight) : 0

    Image {
        y: root.edge
        width: root.width
        height: root.height - y
        source: Qt.resolvedUrl(root.style.day ? "assets/water-day.jpg" : "assets/water-night.jpg")
        fillMode: Image.Stretch
        smooth: true
    }
    Rectangle {
        width: root.width
        height: root.edge
        color: root.style.band
    }
}
