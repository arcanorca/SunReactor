/*
 * The pixel weather icon (skins/pixel/WeatherSprite): the icon of the pixel
 * themes (Amiga, Commodore 64, classic Macintosh, the Game Boy) and the "Pixel"
 * weather icon style of every theme. A pixel theme draws it in its machine's
 * colours, the others in full colour. The Game Boy's LCD and the Macintosh's
 * one bit keep a tile of their lightest shade, so no panel colour swallows the
 * lines.
 */

pragma ComponentBehavior: Bound

import QtQuick
import "../../skins/pixel"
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
    readonly property bool tile: Sprites.isMonoRamp(theme)
                                 || (theme.themeId === "classicmacintosh" && theme.shades.length > 1)

    PixelStyle {
        id: style

        theme: root.theme
    }

    Rectangle {
        anchors.fill: parent
        visible: root.tile
        color: visible ? root.theme.shades[root.theme.shades.length - 1] : "transparent"
    }

    WeatherSprite {
        box: root.size * root.dpr
        unit: 1 / root.dpr
        frame: Sprites.conditionFrame(root.condition, root.night)
        colors: root.theme.isPixel ? style.weatherColors : Sprites.COLOUR
    }
}
