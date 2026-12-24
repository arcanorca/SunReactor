/*
 * Ubuntu's Yaru (GTK): bordered flat buttons, linked toggles, the orange
 * underline under the current tab, a thin trough under a pale knob and a
 * framed, rounded list. Measures and colours are Yaru 26.10's (THEMES.md).
 */

pragma ComponentBehavior: Bound

import QtQuick

NativeStyle {
    id: yaru

    /*! A colour by scheme. */
    function either(light: color, dark: color): color {
        return theme.lightMode ? light : dark;
    }
    readonly property color frame: either("#cccccc", "#131313")
    readonly property color face: either("#ffffff", "#3b3b3b")
    readonly property color faceHover: either("#fafafa", "#414141")
    readonly property color faceDown: either("#dbdbdb", "#1b1b1b")
    readonly property color listColor: either("#ffffff", "#272727")
    readonly property color focusColor: theme.alpha(theme.mix(theme.accent, Qt.rgba(1, 1, 1, 1), 0.2), 0.7)

    radius: Math.round(6 * theme.scaleFactor)
    buttonHeight: Math.round(34 * theme.scaleFactor)
    horizontalPadding: Math.round(10 * theme.scaleFactor)
    verticalPadding: Math.round(5 * theme.scaleFactor)
    grooveHeight: Math.round(4 * theme.scaleFactor)
    handleSize: Math.round(20 * theme.scaleFactor)
    cardPadding: Math.round(6 * theme.scaleFactor)
    modeSpacing: 0
    rowSeparators: true
    symbolicWeather: true

    secondaryText: theme.textMuted
    outline: frame
    separator: either("#e6e6e6", "#1d1d1d")
    trackColor: either("#e3e3e3", "#1f1f1f")
    controlColor: face

    buttonBackground: Rectangle {
        readonly property var host: parent ? parent.host : null // qmllint disable missing-property
        readonly property bool active: host !== null && (host.down || host.checked)
        readonly property bool hovered: host !== null && host.hovered
        readonly property bool bare: host !== null && host.flat && !active && !hovered

        implicitHeight: yaru.buttonHeight
        radius: yaru.radius
        color: active ? yaru.faceDown : hovered ? yaru.faceHover : bare ? "transparent" : yaru.face
        border.width: host !== null && host.visualFocus ? 2 : (bare ? 0 : 1)
        border.color: host !== null && host.visualFocus ? yaru.focusColor : yaru.frame
    }

    // Linked toggle buttons: one frame, a line between neighbours.
    modeBackground: Item {
        id: linked

        readonly property var host: parent ? parent.host : null // qmllint disable missing-property
        readonly property int segment: host !== null ? host.segment : 0
        readonly property bool first: segment === 0
        readonly property bool last: host !== null && segment === host.segments - 1
        // Which end of the drawn row this is: mirrored, the first is on the right.
        readonly property bool atLeft: yaru.theme.rightToLeft ? last : first
        readonly property bool atRight: yaru.theme.rightToLeft ? first : last

        implicitHeight: yaru.buttonHeight

        Rectangle {
            // One pixel over the neighbour's edge, so two segments share a
            // border; only the outer corners are round.
            anchors.fill: parent
            anchors.leftMargin: linked.first ? 0 : -1
            topLeftRadius: linked.atLeft ? yaru.radius : 0
            bottomLeftRadius: topLeftRadius
            topRightRadius: linked.atRight ? yaru.radius : 0
            bottomRightRadius: topRightRadius
            color: linked.host !== null && (linked.host.down || linked.host.checked) ? yaru.faceDown
                : linked.host !== null && linked.host.hovered ? yaru.faceHover : yaru.face
            border.width: 1
            border.color: yaru.frame
        }
        Rectangle {
            anchors.fill: parent
            anchors.margins: 2
            radius: yaru.radius - 2
            color: "transparent"
            visible: linked.host !== null && linked.host.visualFocus
            border.width: 2
            border.color: yaru.focusColor
        }
    }

    sliderHandle: Item {
        id: knob

        readonly property var host: parent ? parent.host : null // qmllint disable missing-property

        implicitWidth: yaru.handleSize
        implicitHeight: yaru.handleSize
        visible: host !== null && host.enabled

        Rectangle {
            y: 1
            width: parent.width
            height: parent.height
            radius: height / 2
            color: Qt.rgba(0, 0, 0, 0.1)
        }
        Rectangle {
            anchors.fill: parent
            radius: height / 2
            color: knob.host !== null && knob.host.hovered ? "#ffffff" : "#fcfcfc"
            border.width: 1
            border.color: yaru.theme.lightMode ? Qt.rgba(0, 0, 0, 0.2) : "#fcfcfc"
        }
        Rectangle {
            anchors.fill: parent
            anchors.margins: -Math.round(3 * yaru.theme.scaleFactor)
            radius: height / 2
            color: "transparent"
            visible: knob.host !== null && knob.host.visualFocus
            border.width: 2
            border.color: yaru.focusColor
        }
    }

    // Yaru's boxed list: framed, with its large window radius.
    card: Rectangle {
        radius: Math.round(15 * yaru.theme.scaleFactor)
        color: yaru.listColor
        border.width: 1
        border.color: yaru.frame
    }
}
