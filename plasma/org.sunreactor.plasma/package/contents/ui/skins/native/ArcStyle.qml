/*
 * jnsh's Arc (GTK): flat 3 px controls joined into one bar, folder tabs, a
 * thin trough under a round knob and framed lists. Measures and colours are
 * from Arc's gtk-4.0 stylesheets (THEMES.md).
 */

pragma ComponentBehavior: Bound

import QtQuick

NativeStyle {
    id: arc

    /*! A colour by scheme. */
    function either(light: color, dark: color): color {
        return theme.lightMode ? light : dark;
    }
    readonly property color blue: "#5294e2"
    /*! The checked fill under text: Arc's blue, deep enough for white on it. */
    readonly property color fill: "#3674c4"
    readonly property color base: either("#ffffff", "#404552")
    readonly property color edge: either("#cfd6e6", "#2b2e39")

    radius: Math.round(3 * theme.scaleFactor)
    buttonHeight: Math.round(28 * theme.scaleFactor)
    horizontalPadding: Math.round(8 * theme.scaleFactor)
    verticalPadding: Math.round(2 * theme.scaleFactor)
    grooveHeight: Math.round(5 * theme.scaleFactor)
    handleSize: Math.round(17 * theme.scaleFactor)
    cardPadding: Math.round(8 * theme.scaleFactor)
    modeSpacing: 0
    rowSeparators: true

    secondaryText: theme.textMuted
    checkedText: "#ffffff"
    outline: edge
    separator: either("#dcdfe3", "#2b2e39")
    trackColor: either("#cfd6e6", "#2d303b")
    controlColor: either("#fbfbfc", "#444a58")

    buttonBackground: Rectangle {
        readonly property var host: parent ? parent.host : null // qmllint disable missing-property
        readonly property bool active: host !== null && (host.down || host.checked)
        readonly property bool hovered: host !== null && host.hovered
        readonly property bool bare: host !== null && host.flat && !active && !hovered

        implicitHeight: arc.buttonHeight
        radius: arc.radius
        color: active ? arc.fill : hovered ? arc.either("#ffffff", "#505666")
            : bare ? "transparent" : arc.controlColor
        border.width: host !== null && host.visualFocus ? 2 : (bare || active ? 0 : 1)
        border.color: host !== null && host.visualFocus ? arc.blue : arc.edge
    }

    // Linked toggle buttons: one bar, the checked one blue.
    modeBackground: Item {
        id: linked

        readonly property var host: parent ? parent.host : null // qmllint disable missing-property
        readonly property int segment: host !== null ? host.segment : 0
        readonly property bool first: segment === 0
        readonly property bool last: host !== null && segment === host.segments - 1
        readonly property bool active: host !== null && (host.down || host.checked)

        implicitHeight: arc.buttonHeight

        Rectangle {
            anchors.fill: parent
            anchors.leftMargin: linked.first ? 0 : -1
            topLeftRadius: linked.first ? arc.radius : 0
            bottomLeftRadius: topLeftRadius
            topRightRadius: linked.last ? arc.radius : 0
            bottomRightRadius: topRightRadius
            color: linked.active ? arc.fill
                : linked.host !== null && linked.host.hovered ? arc.either("#ffffff", "#505666")
                : arc.controlColor
            border.width: 1
            border.color: linked.active ? arc.fill : arc.edge
        }
        Rectangle {
            anchors.fill: parent
            anchors.margins: 2
            radius: arc.radius
            color: "transparent"
            visible: linked.host !== null && linked.host.visualFocus
            border.width: 2
            border.color: linked.active ? arc.checkedText : arc.blue
        }
    }

    // A folder tab: framed on three sides, open towards the page.
    tabHighlight: Item {
        Rectangle {
            anchors.fill: parent
            topLeftRadius: arc.radius
            topRightRadius: arc.radius
            color: arc.base
            border.width: 1
            border.color: arc.separator
        }
        Rectangle {
            x: 1
            anchors.bottom: parent.bottom
            width: parent.width - 2
            height: 1
            color: arc.base
        }
    }

    sliderHandle: Item {
        id: knob

        readonly property var host: parent ? parent.host : null // qmllint disable missing-property

        implicitWidth: arc.handleSize
        implicitHeight: arc.handleSize
        visible: host !== null && host.enabled

        Rectangle {
            anchors.fill: parent
            radius: height / 2
            color: knob.host !== null && knob.host.pressed ? arc.blue
                : knob.host !== null && knob.host.hovered ? arc.either("#ffffff", "#505666")
                : arc.controlColor
            border.width: 1
            border.color: arc.either(Qt.rgba(0.48, 0.56, 0.73, 0.5), "#262933")
        }
        Rectangle {
            anchors.fill: parent
            anchors.margins: -Math.round(3 * arc.theme.scaleFactor)
            radius: height / 2
            color: "transparent"
            visible: knob.host !== null && knob.host.visualFocus
            border.width: 2
            border.color: arc.blue
        }
    }

    card: Rectangle {
        radius: arc.radius
        color: arc.base
        border.width: 1
        border.color: arc.separator
    }
}
