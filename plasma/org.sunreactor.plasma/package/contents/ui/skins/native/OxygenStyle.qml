/*
 * KDE's Oxygen: a window that darkens downwards, bevelled gradient buttons that
 * sink when checked, a plain sunken slider groove under a domed knob, softly
 * framed group boxes and raised tabs. Measures and colours are from the Oxygen
 * widget style (THEMES.md).
 */

pragma ComponentBehavior: Bound

import QtQuick

NativeStyle {
    id: oxygen

    /*! A colour by scheme. */
    function either(light: color, dark: color): color {
        return theme.lightMode ? light : dark;
    }
    readonly property color faceTop: either("#e9e7e5", "#4a4541")
    readonly property color faceBottom: either("#d0ccc7", "#36322f")
    readonly property color sunkTop: either("#d6d2cf", "#2f2c2a")
    readonly property color sunkBottom: either("#cfcbc6", "#383431")
    readonly property color light: either("#f7f6f5", "#55504c")
    readonly property color shade: either("#85817e", "#131211")
    /*! Oxygen's coloured glow around a hovered control. */
    readonly property color glow: either("#6ed6ff", "#ffe5d0")

    radius: Math.round(4 * theme.scaleFactor)
    buttonHeight: Math.round(28 * theme.scaleFactor)
    horizontalPadding: Math.round(8 * theme.scaleFactor)
    verticalPadding: Math.round(3 * theme.scaleFactor)
    grooveHeight: Math.round(6 * theme.scaleFactor)
    handleSize: Math.round(18 * theme.scaleFactor)
    cardPadding: Math.round(8 * theme.scaleFactor)

    secondaryText: theme.textMuted
    outline: either("#aca7a4", "#141312")
    separator: either("#b9b5b2", "#1b1a19")
    trackColor: either("#a9a19d", "#1c1b1a")
    controlColor: either("#dfdcd9", "#3d3936")

    backdrop: Gradient {
        GradientStop { position: 0; color: oxygen.either("#e2dfdd", "#34312f") }
        GradientStop { position: 0.45; color: oxygen.theme.bg }
        GradientStop { position: 1; color: oxygen.either("#cbc6c3", "#222120") }
    }

    /*! A raised or sunken face with its bevel. */
    component Bevel: Item {
        id: bevel

        property bool sunken: false
        property bool hovered: false
        property real corner: oxygen.radius

        // The drop shadow of a raised face.
        Rectangle {
            anchors.fill: parent
            anchors.topMargin: 1
            radius: bevel.corner
            color: oxygen.shade
            opacity: bevel.sunken ? 0.25 : 0.6
        }
        Rectangle {
            anchors.fill: parent
            anchors.bottomMargin: 1
            radius: bevel.corner
            border.width: 1
            border.color: bevel.hovered ? oxygen.glow : bevel.sunken ? oxygen.shade : oxygen.light
            gradient: Gradient {
                GradientStop { position: 0; color: bevel.sunken ? oxygen.sunkTop : oxygen.faceTop }
                GradientStop { position: 1; color: bevel.sunken ? oxygen.sunkBottom : oxygen.faceBottom }
            }
        }
    }

    component FocusRing: Rectangle {
        anchors.fill: parent
        anchors.margins: -2
        color: "transparent"
        border.width: 2
        border.color: oxygen.theme.accent
    }

    buttonBackground: Item {
        id: face

        readonly property var host: parent ? parent.host : null // qmllint disable missing-property
        readonly property bool sunken: host !== null && (host.down || host.checked)
        readonly property bool hovered: host !== null && host.hovered

        implicitHeight: oxygen.buttonHeight

        Bevel {
            anchors.fill: parent
            sunken: face.sunken
            hovered: face.hovered
            visible: face.host === null || !face.host.flat || face.sunken || face.hovered
        }
        FocusRing {
            radius: oxygen.radius + 2
            visible: face.host !== null && face.host.visualFocus
        }
    }

    tabHighlight: Item {
        Rectangle {
            anchors.fill: parent
            topLeftRadius: oxygen.radius
            topRightRadius: oxygen.radius
            border.width: 1
            border.color: oxygen.light
            gradient: Gradient {
                GradientStop { position: 0; color: oxygen.either("#eeeceb", "#423f3d") }
                GradientStop { position: 1; color: oxygen.either("#dbd8d6", "#2f2c2b") }
            }
        }
    }

    // Oxygen itself shows the value by the knob alone, which reads poorly in a
    // list of displays: the part up to the knob is filled.
    sliderGroove: Item {
        id: groove

        readonly property var host: parent ? parent.host : null // qmllint disable missing-property

        implicitHeight: oxygen.grooveHeight
        opacity: host !== null && host.enabled ? 1 : 0.5

        Rectangle {
            anchors.fill: parent
            anchors.topMargin: 1
            anchors.bottomMargin: -1
            radius: height / 2
            color: oxygen.light
        }
        Rectangle {
            anchors.fill: parent
            radius: height / 2
            gradient: Gradient {
                GradientStop { position: 0; color: oxygen.shade }
                GradientStop { position: 0.5; color: oxygen.trackColor }
                GradientStop { position: 1; color: oxygen.trackColor }
            }
        }
        Rectangle {
            readonly property var slider: groove.host
            x: slider !== null && slider.mirrored ? parent.width - width : 0
            width: slider === null ? 0 : Math.round((slider.mirrored ? 1 - slider.visualPosition
                                                                     : slider.visualPosition) * parent.width)
            height: parent.height
            radius: height / 2
            color: oxygen.theme.accent
        }
    }

    sliderHandle: Item {
        id: knob

        readonly property var host: parent ? parent.host : null // qmllint disable missing-property

        implicitWidth: oxygen.handleSize
        implicitHeight: oxygen.handleSize
        visible: host !== null && host.enabled

        Bevel {
            anchors.fill: parent
            corner: height / 2
            sunken: knob.host !== null && knob.host.pressed
            hovered: knob.host !== null && knob.host.hovered
        }
        FocusRing {
            radius: height / 2
            visible: knob.host !== null && knob.host.visualFocus
        }
    }

    // A group box: a soft face that fades into the window.
    card: Rectangle {
        radius: oxygen.radius
        border.width: 1
        border.color: oxygen.light
        gradient: Gradient {
            GradientStop { position: 0; color: oxygen.either("#e5e3e2", "#373432") }
            GradientStop { position: 1; color: oxygen.either("#d3cfcd", "#2a2827") }
        }
    }
}
