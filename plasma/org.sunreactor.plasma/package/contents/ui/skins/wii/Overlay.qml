/*
 * Nintendo Wii System Menu background overlay: the horizontal pinstripes across
 * the popup.
 */

pragma ComponentBehavior: Bound

import QtQuick

import "../../engine"

Item {
    id: root

    required property Theme theme

    property bool auditIgnore: true
    clip: true

    Image {
        anchors.fill: parent
        source: Qt.resolvedUrl("assets/wii_pinstripes.png")
        fillMode: Image.Tile
        opacity: 0.85
    }
}
