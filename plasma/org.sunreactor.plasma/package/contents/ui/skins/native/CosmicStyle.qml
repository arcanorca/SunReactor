/*
 * System76's COSMIC (libcosmic): pill buttons, a pill-shaped mode control, the
 * accent line and text of the current tab, a thin rail under a round accent
 * knob and rounded lists with dividers. Measures and colours follow libcosmic's
 * styles and derivation rules (THEMES.md).
 */

pragma ComponentBehavior: Bound

import QtQuick

NativeStyle {
    id: cosmic

    /*! A colour by scheme. */
    function either(light: color, dark: color): color {
        return theme.lightMode ? light : dark;
    }
    readonly property color surface: either("#f5f5f5", "#2e2e2e")
    readonly property color faceHover: either("#999999", "#4a4a4a")
    readonly property real pill: buttonHeight / 2

    radius: Math.round(8 * theme.scaleFactor)
    buttonHeight: Math.round(32 * theme.scaleFactor)
    horizontalPadding: Math.round(12 * theme.scaleFactor)
    verticalPadding: Math.round(4 * theme.scaleFactor)
    grooveHeight: Math.round(4 * theme.scaleFactor)
    handleSize: Math.round(20 * theme.scaleFactor)
    cardPadding: Math.round(8 * theme.scaleFactor)
    modeSpacing: 0
    rowSeparators: true
    symbolicWeather: true

    secondaryText: theme.textMuted
    checkedText: theme.accent
    currentTabText: theme.accent
    outline: either("#ababab", "#585858")
    separator: either("#cccccc", "#585858")
    trackColor: either("#484848", "#808080")
    controlColor: either("#adadad", "#3c3c3c")

    buttonBackground: Rectangle {
        readonly property var host: parent ? parent.host : null // qmllint disable missing-property
        readonly property bool active: host !== null && (host.down || host.checked)
        readonly property bool hovered: host !== null && host.hovered
        readonly property bool bare: host !== null && host.flat && !active && !hovered

        implicitHeight: cosmic.buttonHeight
        radius: cosmic.pill
        color: active ? cosmic.surface : hovered ? cosmic.faceHover
            : bare ? "transparent" : cosmic.controlColor
        border.width: host !== null && host.visualFocus ? 2 : (active ? 1 : 0)
        border.color: cosmic.theme.accent
    }

    // The segmented control: one pill, the current segment tinted.
    modeBackground: Item {
        id: linked

        readonly property var host: parent ? parent.host : null // qmllint disable missing-property
        readonly property int segment: host !== null ? host.segment : 0
        readonly property bool first: segment === 0
        readonly property bool last: host !== null && segment === host.segments - 1
        // Which end of the drawn row this is: mirrored, the first is on the right.
        readonly property bool atLeft: cosmic.theme.rightToLeft ? last : first
        readonly property bool atRight: cosmic.theme.rightToLeft ? first : last
        readonly property bool active: host !== null && (host.down || host.checked)

        implicitHeight: cosmic.buttonHeight

        Rectangle {
            anchors.fill: parent
            topLeftRadius: linked.atLeft ? cosmic.pill : 0
            bottomLeftRadius: topLeftRadius
            topRightRadius: linked.atRight ? cosmic.pill : 0
            bottomRightRadius: topRightRadius
            color: linked.active ? cosmic.either("#e6e6e6", "#3d3d3d")
                : linked.host !== null && linked.host.hovered ? cosmic.either("#ececec", "#373737")
                : cosmic.surface
        }
        Rectangle {
            anchors.fill: parent
            anchors.margins: 2
            radius: height / 2
            color: "transparent"
            visible: linked.host !== null && linked.host.visualFocus
            border.width: 2
            border.color: cosmic.theme.accent
        }
    }

    tabHighlight: Item {
        Rectangle {
            anchors.fill: parent
            topLeftRadius: cosmic.radius
            topRightRadius: cosmic.radius
            color: cosmic.either("#c0c0c0", "#292929")
        }
        Rectangle {
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            height: Math.round(4 * cosmic.theme.scaleFactor)
            color: cosmic.theme.accent
        }
    }

    sliderHandle: Item {
        id: knob

        readonly property var host: parent ? parent.host : null // qmllint disable missing-property

        implicitWidth: cosmic.handleSize
        implicitHeight: cosmic.handleSize
        visible: host !== null && host.enabled

        // The halo of a hovered or dragged knob.
        Rectangle {
            anchors.fill: parent
            anchors.margins: -Math.round(3 * cosmic.theme.scaleFactor)
            radius: height / 2
            color: cosmic.theme.alpha(cosmic.theme.fg, knob.host !== null && knob.host.pressed ? 0.2 : 0.1)
            visible: knob.host !== null && (knob.host.hovered || knob.host.pressed)
        }
        Rectangle {
            anchors.fill: parent
            radius: height / 2
            color: cosmic.theme.accent
        }
        Rectangle {
            anchors.fill: parent
            anchors.margins: -Math.round(3 * cosmic.theme.scaleFactor)
            radius: height / 2
            color: "transparent"
            visible: knob.host !== null && knob.host.visualFocus
            border.width: 2
            border.color: cosmic.theme.accent
        }
    }

    card: Rectangle {
        radius: cosmic.radius
        color: cosmic.surface
    }
}
