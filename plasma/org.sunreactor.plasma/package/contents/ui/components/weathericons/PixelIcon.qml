/*
 * Pixel themes (classic Macintosh, the generic pixel family): the 16 px sky sprite,
 * drawn at a whole number of device pixels per art pixel (PixelSkySprite decodes the
 * sprite at its art size, so it stays crisp at fractional scales).
 *
 * The Game Boy DMG (handheld) draws the same sprite from the atlas in its four shades
 * only, on a tile of the lightest shade like its LCD, so nothing else shows. The
 * classic Macintosh draws it in one bit, black on a white tile, so no panel
 * colour swallows the lines.
 */

pragma ComponentBehavior: Bound

import QtQuick
import org.sunreactor.plasma
import "../../Icons.js" as Icons
import "../../skins/pixel/Sprites.js" as Sprites

Item {
    id: root

    required property string condition
    required property bool night
    required property var theme
    property real size: 22
    property color surface: theme.bg
    property color ink: theme.fg

    width: size
    height: size
    implicitWidth: size
    implicitHeight: size

    readonly property real dpr: theme.grid.devicePixelRatio
    /*! Device px per art px: the largest whole multiple of 16 that fits, at least 1. */
    readonly property int artPx: Math.max(1, Math.floor(size * dpr / 16 + 0.001))
    /*! Draw the pixel family's atlas frame instead of the shared sky sprite (the
        explicit "pixel" style on a pixel theme). The DMG always uses the atlas. */
    property bool atlas: false
    /*! The DMG: its four shades, the LCD tile of the lightest one, the atlas frame. */
    readonly property bool mono: Sprites.isMonoRamp(theme)
    /*! System 6 has two colours: the ramp's ends. */
    readonly property bool oneBit: theme.themeId === "classicmacintosh" && theme.shades.length > 1
    readonly property bool useAtlas: mono || oneBit || atlas
    readonly property var shades: theme.shades
    /*! Atlas tones (tools/generate_weather_icons.py): shade, edge, water, outline and ray are ink. */
    function twoColours(paper, ink) {
        return ["transparent", paper, paper, paper, ink, paper, ink, ink, ink, ink];
    }
    readonly property int atlasFrame: Sprites.conditionFrame(condition, night)

    Rectangle {
        anchors.fill: parent
        visible: root.mono || root.oneBit
        color: visible ? root.shades[root.shades.length - 1] : "transparent"
    }

    PixelSkySprite {
        visible: !root.useAtlas
        x: Math.round((root.width * root.dpr - 16 * root.artPx) / 2) / root.dpr
        y: Math.round((root.height * root.dpr - 16 * root.artPx) / 2) / root.dpr
        source: root.useAtlas ? "" : Icons.conditionArt(root.condition, root.night)
        artSize: 16
        artScale: root.artPx / root.dpr
    }

    PixelSprite {
        visible: root.useAtlas
        x: Math.round((root.width * root.dpr - 16 * root.artPx) / 2) / root.dpr
        y: Math.round((root.height * root.dpr - 16 * root.artPx) / 2) / root.dpr
        source: root.useAtlas ? Sprites.weatherAtlas() : ""
        frame: root.atlasFrame
        colors: root.oneBit ? root.twoColours(root.shades[root.shades.length - 1], root.shades[0])
                            : Sprites.monoWeatherColors(root.atlasFrame, root.shades)
        artScale: root.artPx / root.dpr
    }
}
