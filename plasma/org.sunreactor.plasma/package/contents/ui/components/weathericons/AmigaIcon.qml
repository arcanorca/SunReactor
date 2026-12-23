/*
 * The four machines' panel sky (Amiga and Commodore 64): the 16 px sprite of the
 * pixel atlas in the machine's colours, at a whole number of device pixels per
 * art pixel.
 */

pragma ComponentBehavior: Bound

import QtQuick
import org.sunreactor.plasma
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
    /*! Device px per art px: the largest whole multiple of 16 that fits, at least 1. */
    readonly property int artPx: Math.max(1, Math.floor(size * dpr / 16 + 0.001))
    readonly property int frame: Sprites.conditionFrame(condition, night)

    PixelStyle {
        id: style

        theme: root.theme
    }

    PixelSprite {
        x: Math.round((root.width * root.dpr - 16 * root.artPx) / 2) / root.dpr
        y: Math.round((root.height * root.dpr - 16 * root.artPx) / 2) / root.dpr
        source: Sprites.weatherAtlas()
        frame: root.frame
        colors: style.weatherColors(root.frame)
        artScale: root.artPx / root.dpr
    }
}
