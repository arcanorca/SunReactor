/*
 * EliverLara's Sweet (GTK): the green-to-turquoise gradient on the slider and
 * under the current tab, ringed knobs, linked toggles and popover-gradient
 * groups. Measures and colours are from Sweet's gtk-4.0 stylesheets
 * (THEMES.md).
 */

pragma ComponentBehavior: Bound

import QtQuick

NativeStyle {
    id: sweet

    /*! A colour by scheme. */
    function either(light: color, dark: color): color {
        return theme.lightMode ? light : dark;
    }
    readonly property color gradientStart: "#00f17d"
    readonly property color gradientEnd: "#00f7d2"
    readonly property color fill: "#00ba93"
    readonly property color focusColor: theme.accent

    radius: Math.round(6 * theme.scaleFactor)
    buttonHeight: Math.round(32 * theme.scaleFactor)
    horizontalPadding: Math.round(8 * theme.scaleFactor)
    verticalPadding: Math.round(4 * theme.scaleFactor)
    grooveHeight: Math.round(6 * theme.scaleFactor)
    handleSize: Math.round(19 * theme.scaleFactor)
    cardPadding: Math.round(8 * theme.scaleFactor)
    modeSpacing: 0

    secondaryText: theme.textMuted
    checkedText: "#12151f"
    outline: either(Qt.rgba(0, 0, 0, 0.13), Qt.rgba(0.93, 0.93, 0.93, 0.1))
    separator: outline
    trackColor: either(Qt.rgba(0, 0, 0, 0.14), Qt.rgba(1, 1, 1, 0.14))
    controlColor: either("#eaeff3", "#181b28")

    component Sweep: Gradient {
        orientation: Gradient.Horizontal

        GradientStop { position: 0; color: sweet.gradientStart }
        GradientStop { position: 1; color: sweet.gradientEnd }
    }

    buttonBackground: Rectangle {
        readonly property var host: parent ? parent.host : null // qmllint disable missing-property
        readonly property bool active: host !== null && (host.down || host.checked)
        readonly property bool hovered: host !== null && host.hovered
        readonly property bool bare: host !== null && host.flat && !active && !hovered

        implicitHeight: sweet.buttonHeight
        radius: sweet.radius
        color: active ? sweet.fill : hovered ? sweet.trackColor : bare ? "transparent" : sweet.controlColor
        border.width: host !== null && host.visualFocus ? 2 : (bare || active ? 0 : 1)
        border.color: host !== null && host.visualFocus ? sweet.focusColor : sweet.outline
    }

    // Linked toggle buttons: one frame, the checked one filled.
    modeBackground: Item {
        id: linked

        readonly property var host: parent ? parent.host : null // qmllint disable missing-property
        readonly property int segment: host !== null ? host.segment : 0
        readonly property bool first: segment === 0
        readonly property bool last: host !== null && segment === host.segments - 1
        // Which end of the drawn row this is: mirrored, the first is on the right.
        readonly property bool atLeft: sweet.theme.rightToLeft ? last : first
        readonly property bool atRight: sweet.theme.rightToLeft ? first : last
        readonly property bool active: host !== null && (host.down || host.checked)

        implicitHeight: sweet.buttonHeight

        Rectangle {
            anchors.fill: parent
            anchors.leftMargin: linked.first ? 0 : -1
            topLeftRadius: linked.atLeft ? sweet.radius : 0
            bottomLeftRadius: topLeftRadius
            topRightRadius: linked.atRight ? sweet.radius : 0
            bottomRightRadius: topRightRadius
            color: linked.active ? sweet.fill
                : linked.host !== null && linked.host.hovered ? sweet.trackColor : sweet.controlColor
            border.width: 1
            border.color: linked.active ? sweet.fill : sweet.outline
        }
        Rectangle {
            anchors.fill: parent
            anchors.margins: 2
            radius: sweet.radius - 2
            color: "transparent"
            visible: linked.host !== null && linked.host.visualFocus
            border.width: 2
            border.color: linked.active ? sweet.checkedText : sweet.focusColor
        }
    }

    tabHighlight: Item {
        Rectangle {
            anchors.fill: parent
            color: sweet.either("#ffffff", "#1b1e2c")
        }
        Rectangle {
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            height: Math.round(2 * sweet.theme.scaleFactor)
            gradient: Sweep {}
        }
    }

    sliderGroove: Item {
        id: groove

        readonly property var host: parent ? parent.host : null // qmllint disable missing-property

        implicitHeight: sweet.grooveHeight
        opacity: host !== null && host.enabled ? 1 : 0.5

        Rectangle {
            anchors.fill: parent
            radius: height / 2
            color: sweet.trackColor
        }
        Rectangle {
            readonly property real position: groove.host !== null ? groove.host.position : 0

            x: groove.host !== null && groove.host.mirrored ? groove.width - width : 0
            width: position <= 0 ? 0
                : Math.round(position * (groove.width - sweet.handleSize) + sweet.handleSize / 2)
            height: groove.height
            radius: height / 2
            gradient: Sweep {}
        }
    }

    sliderHandle: Item {
        id: knob

        readonly property var host: parent ? parent.host : null // qmllint disable missing-property

        implicitWidth: sweet.handleSize
        implicitHeight: sweet.handleSize
        visible: host !== null && host.enabled

        Rectangle {
            anchors.fill: parent
            radius: height / 2
            color: knob.host !== null && knob.host.pressed ? sweet.theme.accent
                : sweet.either("#ffffff", "#292f45")
            border.width: 2
            border.color: sweet.gradientStart
        }
        Rectangle {
            anchors.fill: parent
            anchors.margins: -Math.round(3 * sweet.theme.scaleFactor)
            radius: height / 2
            color: "transparent"
            visible: knob.host !== null && knob.host.visualFocus
            border.width: 2
            border.color: sweet.focusColor
        }
    }

    // Sweet's popover surface: a soft top-to-bottom gradient in a thin frame.
    card: Rectangle {
        radius: Math.round(5 * sweet.theme.scaleFactor)
        gradient: Gradient {
            GradientStop { position: 0; color: sweet.either("#ffffff", "#1f2333") }
            GradientStop { position: 1; color: sweet.either("#ffffff", "#12151f") }
        }
        border.width: 1
        border.color: sweet.outline
    }
}
