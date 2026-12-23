/*
 * The full text of an elided label, as a tooltip. Place it inside the Text.
 */

import QtQuick

import "../engine"

Item {
    id: root

    required property Theme theme
    readonly property Text label: parent as Text
    property string text: label ? label.text : ""

    anchors.fill: parent

    HoverHandler {
        id: hover
    }

    Tip {
        theme: root.theme
        show: hover.hovered && root.label !== null && root.label.truncated
        text: root.text
    }
}
