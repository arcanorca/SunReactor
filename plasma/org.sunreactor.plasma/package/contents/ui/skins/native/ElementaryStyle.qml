/*
 * elementary OS (Pantheon): softly lit linked buttons that press in when
 * checked, a neutral slider fill in a bordered trough under a raised knob, a
 * raised switcher behind the current tab and shadowed boxed lists. Measures and
 * colours are from elementary's gtk-4.0 stylesheet (THEMES.md).
 */

pragma ComponentBehavior: Bound

import QtQuick

NativeStyle {
    id: elementary

    /*! A colour by scheme. */
    function either(light: color, dark: color): color {
        return theme.lightMode ? light : dark;
    }
    readonly property color face: either("#fafafa", "#414141")
    readonly property color faceHover: either("#ffffff", "#484848")
    readonly property color faceSunk: either("#eeeeee", "#2b2b2b")
    readonly property color frame: either(Qt.rgba(0, 0, 0, 0.2), Qt.rgba(0, 0, 0, 0.55))
    /*! The lit upper edge of a raised face. */
    readonly property color shine: either("#ffffff", Qt.rgba(1, 1, 1, 0.1))

    radius: Math.round(4 * theme.scaleFactor)
    buttonHeight: Math.round(29 * theme.scaleFactor)
    horizontalPadding: Math.round(8 * theme.scaleFactor)
    verticalPadding: Math.round(4 * theme.scaleFactor)
    grooveHeight: Math.round(6 * theme.scaleFactor)
    handleSize: Math.round(20 * theme.scaleFactor)
    cardPadding: Math.round(8 * theme.scaleFactor)
    controlWeight: Font.Medium
    modeSpacing: 0
    rowSeparators: true

    secondaryText: theme.textMuted
    outline: frame
    separator: either("#d4d4d4", "#242424")
    trackColor: either("#f3f3f3", "#373737")
    controlColor: face

    /*! A face of the toolkit, raised or pressed in, with its corners. */
    component Face: Rectangle {
        id: plate

        property bool sunken: false
        property bool hovered: false

        color: sunken ? elementary.faceSunk : hovered ? elementary.faceHover : elementary.face
        border.width: 1
        border.color: elementary.frame

        Rectangle {
            x: Math.max(1, plate.topLeftRadius)
            y: 1
            width: plate.width - x - Math.max(1, plate.topRightRadius)
            height: 1
            color: elementary.shine
            visible: !plate.sunken
        }
    }

    component FocusRing: Rectangle {
        anchors.fill: parent
        anchors.margins: -2
        color: "transparent"
        border.width: 2
        border.color: elementary.theme.accent
    }

    buttonBackground: Item {
        id: button

        readonly property var host: parent ? parent.host : null // qmllint disable missing-property
        readonly property bool sunken: host !== null && (host.down || host.checked)
        readonly property bool hovered: host !== null && host.hovered

        implicitHeight: elementary.buttonHeight

        Face {
            anchors.fill: parent
            radius: elementary.radius
            sunken: button.sunken
            hovered: button.hovered
            visible: button.host === null || !button.host.flat || button.sunken || button.hovered
        }
        FocusRing {
            radius: elementary.radius + 2
            visible: button.host !== null && button.host.visualFocus
        }
    }

    // Linked toggle buttons: one frame, the checked one pressed in.
    modeBackground: Item {
        id: linked

        readonly property var host: parent ? parent.host : null // qmllint disable missing-property
        readonly property int segment: host !== null ? host.segment : 0
        readonly property bool first: segment === 0
        readonly property bool last: host !== null && segment === host.segments - 1
        // Which end of the drawn row this is: mirrored, the first is on the right.
        readonly property bool atLeft: elementary.theme.rightToLeft ? last : first
        readonly property bool atRight: elementary.theme.rightToLeft ? first : last

        implicitHeight: elementary.buttonHeight

        Face {
            anchors.fill: parent
            anchors.leftMargin: linked.first ? 0 : -1
            topLeftRadius: linked.atLeft ? elementary.radius : 0
            bottomLeftRadius: topLeftRadius
            topRightRadius: linked.atRight ? elementary.radius : 0
            bottomRightRadius: topRightRadius
            sunken: linked.host !== null && (linked.host.down || linked.host.checked)
            hovered: linked.host !== null && linked.host.hovered
        }
        FocusRing {
            anchors.margins: 2
            radius: elementary.radius
            visible: linked.host !== null && linked.host.visualFocus
        }
    }

    // The stack switcher's raised button behind the current page.
    tabHighlight: Item {
        Face {
            anchors.fill: parent
            anchors.margins: 1
            radius: elementary.radius
        }
    }

    sliderGroove: Item {
        id: groove

        readonly property var host: parent ? parent.host : null // qmllint disable missing-property

        implicitHeight: elementary.grooveHeight
        opacity: host !== null && host.enabled ? 1 : 0.5

        Rectangle {
            anchors.fill: parent
            radius: height / 2
            color: elementary.trackColor
            border.width: 1
            border.color: elementary.frame
        }
        Rectangle {
            readonly property real position: groove.host !== null ? groove.host.position : 0

            x: groove.host !== null && groove.host.mirrored ? groove.width - width : 0
            width: position <= 0 ? 0
                : Math.round(position * (groove.width - elementary.handleSize) + elementary.handleSize / 2)
            height: groove.height
            radius: height / 2
            color: elementary.either("#686868", "#c3c3c3")
        }
    }

    sliderHandle: Item {
        id: knob

        readonly property var host: parent ? parent.host : null // qmllint disable missing-property

        implicitWidth: elementary.handleSize
        implicitHeight: elementary.handleSize
        visible: host !== null && host.enabled

        Rectangle {
            y: 1
            width: parent.width
            height: parent.height
            radius: height / 2
            color: Qt.rgba(0, 0, 0, 0.15)
        }
        Face {
            anchors.fill: parent
            radius: height / 2
            hovered: knob.host !== null && knob.host.hovered
            sunken: knob.host !== null && knob.host.pressed
        }
        FocusRing {
            radius: height / 2
            visible: knob.host !== null && knob.host.visualFocus
        }
    }

    card: Item {
        Rectangle {
            anchors.fill: parent
            anchors.topMargin: 1
            anchors.bottomMargin: -1
            radius: Math.round(7 * elementary.theme.scaleFactor)
            color: Qt.rgba(0, 0, 0, 0.1)
        }
        Rectangle {
            anchors.fill: parent
            radius: Math.round(7 * elementary.theme.scaleFactor)
            color: elementary.either("#ffffff", "#3a3a3a")
            border.width: 1
            border.color: elementary.frame
        }
    }
}
