/*
 * Material 3: the XS slider with its bar handle, gaps and stop dot, connected
 * button groups, a short indicator under the current tab and filled cards.
 * Measures and roles are those of Material Components 1.14 (THEMES.md).
 */

pragma ComponentBehavior: Bound

import QtQuick

NativeStyle {
    id: material

    /*! A baseline colour role by scheme. */
    function either(light: color, dark: color): color {
        return theme.lightMode ? light : dark;
    }
    function dp(value: real): real {
        return Math.round(value * theme.scaleFactor);
    }
    readonly property color secondaryContainer: either("#e8def8", "#4a4458")
    readonly property color surfaceContainer: either("#f3edf7", "#211f26")
    readonly property color surfaceContainerHigh: either("#ece6f0", "#2b2930")

    radius: dp(20)
    // The extra-small button and handle heights: the popup has to hold the page.
    buttonHeight: dp(32)
    horizontalPadding: dp(12)
    verticalPadding: dp(4)
    grooveHeight: dp(16)
    handleSize: dp(4)
    cardPadding: dp(4)
    controlWeight: Font.Medium
    modeSpacing: dp(2)
    symbolicWeather: true

    secondaryText: theme.textMuted
    outline: either("#79747e", "#938f99")
    separator: either("#cac4d0", "#49454f")
    trackColor: secondaryContainer
    controlColor: surfaceContainerHigh

    // Text buttons; a chosen one sits on the secondary container.
    buttonBackground: Rectangle {
        readonly property var host: parent ? parent.host : null // qmllint disable missing-property
        readonly property bool active: host !== null && (host.down || host.checked)
        readonly property bool hovered: host !== null && host.hovered
        readonly property bool flat: host !== null && host.flat

        implicitHeight: material.buttonHeight
        radius: height / 2
        color: active ? material.secondaryContainer
            : hovered ? material.theme.alpha(material.theme.fg, 0.08)
            : flat ? "transparent" : material.surfaceContainerHigh
        border.width: host !== null && host.visualFocus ? 2 : 0
        border.color: material.theme.accent
    }

    // The connected button group: round outside, small corners between, and the
    // chosen segment a full pill.
    modeBackground: Rectangle {
        readonly property var host: parent ? parent.host : null // qmllint disable missing-property
        readonly property bool chosen: host !== null && host.checked
        readonly property bool first: host !== null && host.segment === 0
        readonly property bool last: host !== null && host.segment === host.segments - 1
        // Which end of the drawn row this is: mirrored, the first is on the right.
        readonly property bool atLeft: material.theme.rightToLeft ? last : first
        readonly property bool atRight: material.theme.rightToLeft ? first : last
        readonly property real inner: chosen ? height / 2 : material.dp(8)

        implicitHeight: material.buttonHeight
        topLeftRadius: atLeft ? height / 2 : inner
        bottomLeftRadius: atLeft ? height / 2 : inner
        topRightRadius: atRight ? height / 2 : inner
        bottomRightRadius: atRight ? height / 2 : inner
        color: chosen ? material.secondaryContainer
            : host !== null && host.hovered ? material.surfaceContainerHigh : material.surfaceContainer
        border.width: host !== null && host.visualFocus ? 2 : 0
        border.color: material.theme.accent
    }

    // Primary tabs: a 3 dp bar, round on top, about as wide as the label.
    tabHighlight: Item {
        Rectangle {
            anchors.horizontalCenter: parent.horizontalCenter
            anchors.bottom: parent.bottom
            width: Math.round(parent.width * 0.4)
            height: material.dp(3)
            topLeftRadius: height
            topRightRadius: height
            color: material.theme.accent
        }
    }

    // Active track, gap, handle, gap, inactive track with its stop dot.
    sliderGroove: Item {
        id: track

        readonly property var host: parent ? parent.host : null // qmllint disable missing-property
        readonly property real handleCentre: (host !== null ? host.visualPosition : 0)
            * (width - material.handleSize) + material.handleSize / 2
        readonly property real gap: material.handleSize / 2 + material.dp(6)
        readonly property bool mirrored: host !== null && host.mirrored

        implicitHeight: material.grooveHeight
        opacity: host !== null && host.enabled ? 1 : 0.38

        component Part: Rectangle {
            property bool leading: true

            height: track.height
            topLeftRadius: leading ? height / 2 : material.dp(2)
            bottomLeftRadius: topLeftRadius
            topRightRadius: leading ? material.dp(2) : height / 2
            bottomRightRadius: topRightRadius
        }

        Part {
            width: Math.max(0, track.handleCentre - track.gap)
            color: track.mirrored ? material.trackColor : material.theme.accent
        }
        Part {
            leading: false
            x: track.handleCentre + track.gap
            width: Math.max(0, track.width - x)
            color: track.mirrored ? material.theme.accent : material.trackColor
        }
        Rectangle {
            readonly property real inset: (track.height - width) / 2

            x: track.mirrored ? inset : track.width - width - inset
            y: inset
            width: material.dp(4)
            height: width
            radius: width / 2
            color: material.theme.accent
            visible: (track.mirrored ? track.handleCentre - track.gap : track.width - track.handleCentre - track.gap)
                > track.height
        }
    }

    sliderHandle: Item {
        id: bar

        readonly property var host: parent ? parent.host : null // qmllint disable missing-property

        implicitWidth: material.handleSize
        // Rows stay as tall as in the other styles: the bar overhangs them.
        implicitHeight: material.dp(20)
        visible: host !== null && host.enabled

        Rectangle {
            anchors.centerIn: parent
            // It narrows while held, as the original does.
            width: bar.host !== null && bar.host.pressed ? material.dp(2) : parent.width
            height: material.dp(28)
            radius: width / 2
            color: material.theme.accent
        }
        Rectangle {
            anchors.centerIn: parent
            width: parent.width + material.dp(6)
            height: material.dp(34)
            radius: width / 2
            color: "transparent"
            visible: bar.host !== null && bar.host.visualFocus
            border.width: 2
            border.color: material.theme.fg
        }
    }

    scrollHandle: Rectangle {
        implicitWidth: material.dp(4)
        radius: width / 2
        color: material.outline
    }

    // The filled card.
    card: Rectangle {
        radius: material.dp(16)
        color: material.surfaceContainer
    }
}
