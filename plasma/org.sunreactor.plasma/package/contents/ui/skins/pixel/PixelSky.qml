/*
 * The sky of one reading in the popup, in the machine's colours (ThemedWeatherIcon:
 * the chosen Weather icons setting replaces it). Pixel themes outside the four
 * machines keep their own weather icon style, the vector glyph by default.
 * `size` and the art are in art pixels.
 */

pragma ComponentBehavior: Bound

import QtQuick

import "../../engine"
import "../../components/weathericons"
import "Sprites.js" as Sprites

ThemedWeatherIcon {
    id: root

    required property PixelStyle pixels

    // The "pixel" style is this sprite here: PixelIcon counts device pixels, not art pixels.
    style: chosenPixel ? "auto" : theme.weatherIconStyle

    readonly property bool chosenPixel: theme.weatherIconStyle === "pixel"
    readonly property bool sprite: pixels.kind !== "plain" || theme.glyphStyle === "pixel" || chosenPixel
    readonly property int frame: condition.length > 0 ? Sprites.conditionFrame(condition, night)
                                                      : Sprites.weatherFrame("unknown")

    size: 16

    WeatherSprite {
        visible: root.sprite
        box: root.size
        frame: root.frame
        colors: root.pixels.weatherColors
    }
    WeatherGlyph {
        anchors.centerIn: parent
        visible: !root.sprite
        size: root.size
        condition: root.condition
        night: root.night
        glyphStyle: root.theme.glyphStyle
        inks: root.theme.glyphColours(root.pixels.paper, root.pixels.ink)
    }
}
