/*
 * One frame of the weather atlases in a square of `box` target pixels (device
 * pixels, or art pixels inside a PixelSurface): the 24 px drawing where it
 * covers at least as much of the box as the 16 px one, each art pixel a whole
 * number of target pixels.
 */

import QtQuick
import org.sunreactor.plasma

import "Sprites.js" as Sprites

Item {
    id: root

    required property int frame
    required property var colors
    required property real box
    /*! Logical units per target pixel (1 / dpr for device pixels). */
    property real unit: 1

    readonly property int fit24: Math.floor(box / 24 + 0.001)
    readonly property int fit16: Math.floor(box / 16 + 0.001)
    readonly property int side: fit24 >= 1 && 24 * fit24 >= 16 * fit16 ? 24 : 16
    readonly property int artPx: Math.max(1, side === 24 ? fit24 : fit16)

    width: box * unit
    height: box * unit
    implicitWidth: width
    implicitHeight: height

    PixelSprite {
        x: Math.round((root.box - root.side * root.artPx) / 2) * root.unit
        y: x
        source: Sprites.weatherAtlas(root.side)
        frameWidth: root.side
        frameHeight: root.side
        frame: root.frame
        colors: root.colors
        artScale: root.artPx * root.unit
    }
}
