/*
 * Microsoft's Fluent design (WinUI 3): raised 4 px controls with a heavier
 * bottom edge, accent-filled toggles, the short pill under the current tab and
 * the two-part slider thumb whose accent dot grows and shrinks. Measures and
 * colours are WinUI's (THEMES.md).
 */

pragma ComponentBehavior: Bound

import QtQuick

NativeStyle {
    id: fluent

    /*! A colour by scheme. */
    function either(light: color, dark: color): color {
        return theme.lightMode ? light : dark;
    }
    readonly property color surface: either("#fbfbfb", "#2d2d2d")
    readonly property color surfaceHover: either("#f6f6f6", "#323232")
    readonly property color stroke: either("#e5e5e5", "#3a3a3a")
    readonly property color edge: either("#cccccc", "#404040")

    radius: Math.round(4 * theme.scaleFactor)
    buttonHeight: Math.round(32 * theme.scaleFactor)
    horizontalPadding: Math.round(11 * theme.scaleFactor)
    verticalPadding: Math.round(5 * theme.scaleFactor)
    grooveHeight: Math.round(4 * theme.scaleFactor)
    handleSize: Math.round(20 * theme.scaleFactor)
    cardPadding: Math.round(8 * theme.scaleFactor)
    rowSeparators: true
    // WinUI SelectorBar (SelectorBar_themeresources.xaml): items as wide as
    // their text, from the start of the bar.
    tabsFill: false
    symbolicWeather: true

    secondaryText: theme.textMuted
    checkedText: either("#ffffff", "#000000")
    outline: stroke
    separator: either("#ececec", "#3c3c3c")
    trackColor: either("#868686", "#9a9a9a")
    controlColor: surface

    buttonBackground: Item {
        id: face

        readonly property var host: parent ? parent.host : null // qmllint disable missing-property
        readonly property bool checked: host !== null && host.checked
        readonly property bool hovered: host !== null && host.hovered
        readonly property bool down: host !== null && host.down
        readonly property bool bare: host !== null && host.flat && !checked && !hovered && !down

        implicitHeight: fluent.buttonHeight

        // Fluent's elevation: the lower edge shows one pixel below the face.
        Rectangle {
            anchors.fill: parent
            radius: fluent.radius
            color: fluent.edge
            visible: !face.bare && !face.down && !face.checked
        }
        Rectangle {
            anchors.fill: parent
            anchors.bottomMargin: face.bare || face.down || face.checked ? 0 : 1
            radius: fluent.radius
            color: face.checked ? fluent.theme.alpha(fluent.theme.accent, face.down ? 0.8 : face.hovered ? 0.9 : 1)
                : face.hovered || face.down ? fluent.surfaceHover
                : face.bare ? "transparent" : fluent.surface
            border.width: face.bare || face.checked ? 0 : 1
            border.color: fluent.stroke
        }
        Rectangle {
            anchors.fill: parent
            anchors.margins: -2
            radius: fluent.radius + 2
            color: "transparent"
            visible: face.host !== null && face.host.visualFocus
            border.width: 2
            border.color: fluent.theme.fg
        }
    }

    tabHighlight: Item {
        Rectangle {
            anchors.horizontalCenter: parent.horizontalCenter
            anchors.bottom: parent.bottom
            width: Math.round(16 * fluent.theme.scaleFactor)
            height: Math.round(3 * fluent.theme.scaleFactor)
            radius: height / 2
            color: fluent.theme.accent
        }
    }

    sliderHandle: Item {
        id: knob

        readonly property var host: parent ? parent.host : null // qmllint disable missing-property

        implicitWidth: fluent.handleSize
        implicitHeight: fluent.handleSize
        visible: host !== null && host.enabled

        Rectangle {
            anchors.fill: parent
            radius: height / 2
            color: fluent.either("#ffffff", "#454545")
            border.width: 1
            border.color: fluent.edge
        }
        Rectangle {
            anchors.centerIn: parent
            width: Math.round((knob.host !== null && knob.host.pressed ? 10
                : knob.host !== null && knob.host.hovered ? 14 : 12) * fluent.theme.scaleFactor)
            height: width
            radius: height / 2
            color: fluent.theme.accent
        }
        Rectangle {
            anchors.fill: parent
            anchors.margins: -Math.round(3 * fluent.theme.scaleFactor)
            radius: height / 2
            color: "transparent"
            visible: knob.host !== null && knob.host.visualFocus
            border.width: 2
            border.color: fluent.theme.fg
        }
    }

    card: Rectangle {
        radius: fluent.radius
        color: fluent.either("#fbfbfb", "#2b2b2b")
        border.width: 1
        border.color: fluent.either("#e5e5e5", "#1d1d1d")
    }
}
