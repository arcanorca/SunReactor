/*
 * Panel "sky" mode: the weather the policy reacts to, drawn in the style the user
 * chose (components/weathericons/ThemedWeatherIcon): the theme's own icon by
 * default, or the modern, outline, filled or pixel icon in every theme. The panel's
 * own colours are the surface. A paused daemon shows the pause symbol instead; on
 * the Game Boy DMG (handheld) the pause symbol is drawn from its pixel atlas in the
 * four shades of its ramp, on a tile of the lightest shade, like its LCD.
 */

pragma ComponentBehavior: Bound

import QtQuick
import org.kde.kirigami as Kirigami
import org.sunreactor.plasma

import "../components/weathericons"
import "../engine"
import "../skins/pixel/Sprites.js" as Sprites
import "../Icons.js" as Icons

Item {
    id: root

    required property var view

    readonly property SunReactorClient client: view.client
    /*! Paused: the sky is not driving anything, so the pause symbol stands in. */
    readonly property bool paused: (client.isConnected || client.statusStale) && client.isSuspended
    /*! No reading yet means the sun or moon of the moment; not connected, unknown. */
    readonly property string condition: !(client.isConnected || client.statusStale) ? ""
                                        : (client.hasWeatherReading ? client.weatherCondition : "clear")
    readonly property bool night: client.weatherIsNight

    /*! The Game Boy DMG: the pause symbol in its four shades. */
    readonly property bool mono: Sprites.isMonoRamp(view.theme)
    readonly property var shades: view.theme.shades

    implicitWidth: paused ? (mono ? monoPause.implicitWidth : icon.implicitWidth) : themedIcon.implicitWidth
    implicitHeight: paused ? (mono ? monoPause.implicitHeight : icon.implicitHeight) : themedIcon.implicitHeight

    // The ground of an LCD or dot-matrix theme, under its drawing.
    Rectangle {
        anchors.fill: themedIcon
        visible: !root.paused && root.view.ownGround
        color: root.view.theme.bg
        radius: root.view.theme.isPixel ? 0 : width * 0.18
    }

    ThemedWeatherIcon {
        id: themedIcon

        visible: !root.paused && root.view.themedArt
        theme: root.view.theme
        condition: root.condition
        night: root.night
        size: root.view.graphicSize
        surface: root.view.ownGround ? root.view.theme.bg : root.view.panelBackground
        ink: root.view.ownGround ? root.view.tileInk : root.view.panelText
    }

    // The native family: the system's symbolic icon in the panel's text colour,
    // as Plasma's own panel icons are.
    Kirigami.Icon {
        id: symbolic

        anchors.fill: themedIcon
        visible: !root.paused && !root.view.themedArt && root.view.theme.isNative && valid
        source: Icons.themeIcon(root.condition, root.night)
        isMask: true
        color: root.view.panelText
    }

    WeatherGlyph {
        anchors.centerIn: themedIcon
        visible: !root.paused && !root.view.themedArt && !symbolic.visible
        condition: root.condition
        night: root.night
        size: root.view.graphicSize
        inks: ({ fg: String(root.view.panelText), text_muted: String(root.view.panelText),
                 accent: String(root.view.dataInk), secondary_accent: String(root.view.dataInk),
                 warning: String(root.view.dataInk), bg: String(root.view.panelBackground) })
    }

    /*! The DMG while paused: the pause symbol on its LCD tile, in the four shades. */
    Item {
        id: monoPause

        readonly property real dpr: root.view.dpr
        /*! Device px per art px of the 16 px grid, as the weather sprite; the 8 px symbol takes two of them. */
        readonly property int artPx: Math.max(1, Math.floor(width * dpr / 16 + 0.001))

        visible: root.paused && root.mono
        width: root.view.graphicSize
        height: width
        implicitWidth: width
        implicitHeight: height

        Rectangle {
            anchors.fill: parent
            color: root.shades[root.shades.length - 1]
        }
        PixelSprite {
            x: Math.round((monoPause.width * monoPause.dpr - 16 * monoPause.artPx) / 2) / monoPause.dpr
            y: Math.round((monoPause.height * monoPause.dpr - 16 * monoPause.artPx) / 2) / monoPause.dpr
            source: Sprites.symbolAtlas()
            frame: Sprites.symbol("pause")
            frameWidth: 8
            frameHeight: 8
            colors: { const c = Sprites.monoColors("pause", root.shades); c[8] = "transparent"; return c; }
            artScale: 2 * monoPause.artPx / monoPause.dpr
        }
    }

    Kirigami.Icon {
        id: icon

        visible: root.paused && !root.mono
        implicitWidth: Kirigami.Units.iconSizes.roundedIconSize(root.view.graphicSize)
        implicitHeight: implicitWidth
        source: root.view.skySource
        active: root.view.hovered
    }
}
