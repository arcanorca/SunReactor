/*
 * GNOME's libadwaita 1.10: borderless tinted buttons, a segmented toggle group,
 * a pill behind the current view, a thin trough under a round white knob and
 * boxed lists. Measures and colours are those of its stylesheet (THEMES.md).
 */

pragma ComponentBehavior: Bound

import QtQuick

NativeStyle {
    id: adwaita

    /*! The text colour at `strength`, over whatever is behind. */
    function tint(strength: real): color {
        return theme.alpha(theme.fg, strength);
    }
    readonly property color shade: Qt.rgba(0, 0, 6 / 255, 1)

    radius: Math.round(9 * theme.scaleFactor)
    buttonHeight: Math.round(34 * theme.scaleFactor)
    horizontalPadding: Math.round(10 * theme.scaleFactor)
    verticalPadding: Math.round(5 * theme.scaleFactor)
    grooveHeight: Math.round(4 * theme.scaleFactor)
    handleSize: Math.round(20 * theme.scaleFactor)
    cardPadding: Math.round(6 * theme.scaleFactor)
    controlWeight: Font.Bold
    // AdwViewSwitcher, wide: the view's icon beside its name.
    tabIcons: true
    modeSpacing: 0
    rowSeparators: true
    symbolicWeather: true

    secondaryText: theme.textMuted
    outline: theme.mix(theme.bg, theme.fg, 0.15)
    separator: theme.lightMode ? theme.alpha(shade, 0.07) : theme.alpha(shade, 0.36)
    trackColor: tint(0.15)
    controlColor: theme.mix(theme.bg, theme.fg, 0.1)

    buttonBackground: Rectangle {
        readonly property var host: parent ? parent.host : null // qmllint disable missing-property
        readonly property bool active: host !== null && (host.down || host.checked)
        readonly property bool hovered: host !== null && host.hovered
        readonly property bool flat: host !== null && host.flat

        implicitHeight: adwaita.buttonHeight
        radius: adwaita.radius
        color: active ? adwaita.tint(flat ? 0.15 : 0.3)
            : adwaita.tint(flat ? (hovered ? 0.07 : 0) : (hovered ? 0.15 : 0.1))
        border.width: host !== null && host.visualFocus ? 2 : 0
        border.color: adwaita.theme.alpha(adwaita.theme.accent, 0.5)
    }

    // AdwToggleGroup: one tinted bar, the chosen segment raised inside it.
    modeBackground: Item {
        id: toggle

        readonly property var host: parent ? parent.host : null // qmllint disable missing-property
        readonly property int segment: host !== null ? host.segment : 0
        readonly property bool first: segment === 0
        readonly property bool last: host !== null && segment === host.segments - 1
        // Which end of the drawn row this is: mirrored, the first is on the right.
        readonly property bool atLeft: adwaita.theme.rightToLeft ? last : first
        readonly property bool atRight: adwaita.theme.rightToLeft ? first : last
        readonly property real pad: Math.round(3 * adwaita.theme.scaleFactor)

        implicitHeight: adwaita.buttonHeight

        // Only the outer corners of the bar are round.
        Rectangle {
            anchors.fill: parent
            topLeftRadius: toggle.atLeft ? adwaita.radius : 0
            bottomLeftRadius: topLeftRadius
            topRightRadius: toggle.atRight ? adwaita.radius : 0
            bottomRightRadius: topRightRadius
            color: adwaita.tint(0.1)
        }
        Rectangle {
            anchors.fill: parent
            anchors.margins: toggle.pad
            radius: adwaita.radius - toggle.pad
            color: toggle.host !== null && toggle.host.checked
                ? (adwaita.theme.lightMode ? "#ffffff" : adwaita.tint(0.2))
                : (toggle.host !== null && toggle.host.hovered ? adwaita.tint(0.07) : "transparent")
            border.width: toggle.host !== null && toggle.host.visualFocus ? 2
                : (toggle.host !== null && toggle.host.checked && adwaita.theme.lightMode ? 1 : 0)
            border.color: toggle.host !== null && toggle.host.visualFocus
                ? adwaita.theme.alpha(adwaita.theme.accent, 0.5) : adwaita.theme.alpha(adwaita.shade, 0.1)
        }
    }

    // AdwViewSwitcher: the current view on a tinted pill.
    tabHighlight: Item {
        Rectangle {
            anchors.fill: parent
            anchors.margins: Math.round(2 * adwaita.theme.scaleFactor)
            radius: adwaita.radius
            color: adwaita.tint(0.1)
        }
    }

    sliderHandle: Item {
        id: knob

        readonly property var host: parent ? parent.host : null // qmllint disable missing-property

        implicitWidth: adwaita.handleSize
        implicitHeight: adwaita.handleSize
        visible: host !== null && host.enabled

        // The drop shadow.
        Rectangle {
            y: Math.round(2 * adwaita.theme.scaleFactor)
            width: parent.width
            height: parent.height
            radius: height / 2
            color: adwaita.theme.alpha(adwaita.shade, 0.2)
        }
        Rectangle {
            anchors.fill: parent
            radius: height / 2
            color: adwaita.theme.lightMode ? "#ffffff" : "#d2d2d2"
            border.width: 1
            border.color: adwaita.theme.alpha(adwaita.shade, 0.1)
        }
        Rectangle {
            anchors.fill: parent
            anchors.margins: -Math.round(3 * adwaita.theme.scaleFactor)
            radius: height / 2
            color: "transparent"
            visible: knob.host !== null && knob.host.visualFocus
            border.width: 2
            border.color: adwaita.theme.alpha(adwaita.theme.accent, 0.5)
        }
    }

    scrollHandle: Rectangle {
        implicitWidth: Math.round(8 * adwaita.theme.scaleFactor)
        radius: width / 2
        color: adwaita.tint(0.2)
    }

    // The boxed list: white on light, the text colour at 8 % on dark.
    card: Item {
        Rectangle {
            y: 1
            width: parent.width
            height: parent.height
            radius: Math.round(12 * adwaita.theme.scaleFactor)
            color: adwaita.theme.alpha(adwaita.shade, 0.07)
        }
        Rectangle {
            anchors.fill: parent
            radius: Math.round(12 * adwaita.theme.scaleFactor)
            color: adwaita.theme.lightMode ? "#ffffff" : adwaita.theme.mix(adwaita.theme.bg, Qt.rgba(1, 1, 1, 1), 0.08)
            border.width: adwaita.theme.lightMode ? 1 : 0
            border.color: adwaita.theme.alpha(adwaita.shade, 0.07)
        }
    }
}
