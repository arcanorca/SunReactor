/*
 * The weather icon as the panel shows it: the popup's own drawing
 * (ThemedWeatherIcon), with its inks pulled to the panel's colours through the
 * icon files' surface/ink contract. A theme whose drawing needs its own ground
 * (LCD, dot matrix, the consoles' glass art on a pale panel) keeps it on a
 * small tile of the theme's background. The panel and the settings preview both
 * use this, so neither can show another drawing than the popup.
 */

pragma ComponentBehavior: Bound

import QtQuick

import "../components/weathericons"
import "../engine"
import "PanelData.js" as PanelData

Item {
    id: root

    required property Theme theme
    required property string condition
    required property bool night
    /*! Logical px, square. */
    property real size: 22
    /*! The colours around the icon. */
    required property color panelBackground
    required property color panelText

    readonly property bool tiled: theme.available && theme.weatherIconStyle !== "modern"
        && (theme.isPixel || theme.themeId === "casiodigital" || theme.themeId === "nothing"
            || ((theme.themeId === "ps3" || theme.themeId === "xbox360") && theme.weatherIconStyle === "auto"
                && PanelData.luminance(panelBackground) > 0.1))
    readonly property color tileInk: PanelData.ink(PanelData.bestOn([theme.fg, theme.accent, theme.secondaryAccent], theme.bg),
                                                   theme.bg, PanelData.bestOn(["#000000", "#ffffff"], theme.bg), 4.5)

    width: size
    height: size
    implicitWidth: size
    implicitHeight: size

    Rectangle {
        anchors.fill: parent
        visible: root.tiled
        color: root.theme.bg
        radius: root.theme.isPixel ? 0 : width * 0.18
    }

    ThemedWeatherIcon {
        theme: root.theme
        condition: root.condition
        night: root.night
        size: root.size
        surface: root.tiled ? root.theme.bg : root.panelBackground
        ink: root.tiled ? root.tileInk : root.panelText
    }
}
