/*
 * The look of the native renderer: metrics, a few colour roles and the drawn
 * parts that make a toolkit recognisable (docs/THEMES.md, "Native themes").
 *
 * The controls are always Plasma's (NativeButton, NativeToolButton,
 * NativeSlider, Tabs). While `drawn` is true they swap their frame, groove,
 * handle and tab highlight for the Components below and take the palette's
 * colours; otherwise they are left as the user's Plasma style draws them.
 *
 * The defaults are Breeze's shapes in the theme's palette. A theme with its own
 * toolkit look sets the properties in a file named in Modules.NATIVE_STYLES.
 * A drawn part reads its control as `parent.host`.
 */

pragma ComponentBehavior: Bound

import QtQuick

Item {
    id: style

    required property var theme

    /*! Whether the parts below replace Plasma's own drawing. */
    readonly property bool drawn: theme.available && theme.isNative
        && (!theme.usesSystemColours || theme.hasAccentOverride)

    // --- metrics (logical px) ------------------------------------------------
    // Palettes drawn for a terminal or a panel have square corners: Breeze's then.
    property real radius: Math.round((theme.radius > 0 ? theme.radius : 5) * theme.scaleFactor)
    property real buttonHeight: Math.round(26 * theme.scaleFactor)
    property real horizontalPadding: Math.round(8 * theme.scaleFactor)
    property real verticalPadding: Math.round(4 * theme.scaleFactor)
    property real grooveHeight: Math.round(6 * theme.scaleFactor)
    property real handleSize: Math.round(20 * theme.scaleFactor)
    /*! Content inset inside `card`. */
    property real cardPadding: Math.round(8 * theme.scaleFactor)
    /*! Text weight of buttons and tabs. */
    property int controlWeight: Font.Normal
    /*! Gap between the automation mode segments; 0 joins them into one control. */
    property real modeSpacing: theme.spacing
    /*! Tabs share the bar's width; false packs them at its start. */
    property bool tabsFill: true
    /*! An icon beside each tab's name. */
    property bool tabIcons: false
    /*! A line between the rows of a card (a boxed list). */
    property bool rowSeparators: false

    // --- colour roles ----------------------------------------------------------
    /*! Secondary text, as Plasma draws it: the text colour at 75 %. */
    property color secondaryText: theme.mix(theme.bg, theme.fg, 0.75)
    /*! Text of a pressed or checked button, on the fill the style gives it. */
    property color checkedText: theme.fg
    /*! Text of the current tab. */
    property color currentTabText: theme.fg
    property color outline: theme.mix(theme.bg, theme.fg, 0.22)
    property color separator: theme.mix(theme.bg, theme.fg, 0.14)
    /*! The unfilled part of a slider. */
    property color trackColor: separator
    /*! A raised control's fill. */
    property color controlColor: theme.luminance(theme.bg) > 0.4
        ? theme.mix(theme.bg, Qt.rgba(1, 1, 1, 1), 0.8) : theme.mix(theme.bg, theme.fg, 0.05)

    /*! Condition icons from the icon theme: false takes the colour set. */
    property bool symbolicWeather: false

    // --- drawn parts -----------------------------------------------------------
    property Component buttonBackground: Rectangle {
        readonly property var host: parent ? parent.host : null // qmllint disable missing-property
        readonly property bool active: host !== null && (host.down || host.checked)
        readonly property bool lit: host !== null && (host.hovered || host.visualFocus)

        implicitHeight: style.buttonHeight
        radius: style.radius
        color: active ? style.theme.mix(style.controlColor, style.theme.accent, 0.3)
            : (host !== null && host.flat ? "transparent" : style.controlColor)
        border.width: host !== null && host.visualFocus ? 2 : 1
        border.color: active || lit ? style.theme.accent
            : (host !== null && host.flat ? "transparent" : style.outline)
    }
    /*! A segment of the automation mode control; `host.segment` of `host.segments`. */
    property Component modeBackground: buttonBackground

    property Component tabHighlight: Item {
        Rectangle {
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            height: Math.round(3 * style.theme.scaleFactor)
            color: style.theme.accent
        }
    }

    property Component sliderGroove: Item {
        id: groove

        readonly property var host: parent ? parent.host : null // qmllint disable missing-property

        implicitHeight: style.grooveHeight
        opacity: host !== null && host.enabled ? 1 : 0.5

        Rectangle {
            anchors.fill: parent
            radius: height / 2
            color: style.trackColor
        }
        Rectangle {
            readonly property real position: groove.host !== null ? groove.host.position : 0

            x: groove.host !== null && groove.host.mirrored ? groove.width - width : 0
            width: position <= 0 ? 0
                : Math.round(position * (groove.width - style.handleSize) + style.handleSize / 2)
            height: groove.height
            radius: height / 2
            color: style.theme.accent
        }
    }

    property Component sliderHandle: Rectangle {
        readonly property var host: parent ? parent.host : null // qmllint disable missing-property
        readonly property bool lit: host !== null && (host.hovered || host.pressed || host.visualFocus)

        implicitWidth: style.handleSize
        implicitHeight: style.handleSize
        radius: width / 2
        visible: host !== null && host.enabled
        color: style.controlColor
        border.width: host !== null && host.visualFocus ? 2 : 1
        border.color: lit ? style.theme.accent : style.theme.mix(style.theme.bg, style.theme.fg, 0.45)
    }

    property Component scrollHandle: Rectangle {
        implicitWidth: Math.round(6 * style.theme.scaleFactor)
        radius: width / 2
        color: style.theme.mix(style.theme.bg, style.theme.fg, 0.35)
    }

    /*! The popup's own fill, where a toolkit shades its windows. */
    property Gradient backdrop: null

    /*! Behind a group of rows (displays, weather, forecast, sun times): null
        draws them flat. */
    property Component card: null
}
