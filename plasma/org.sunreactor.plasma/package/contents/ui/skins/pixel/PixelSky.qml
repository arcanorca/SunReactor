/*
 * The 16 px sky of one reading, in the machine's colours (ThemedWeatherIcon: the
 * chosen Weather icons setting replaces it). Pixel themes outside the four
 * machines keep their own weather icon style, the vector glyph by default.
 * `size` and the art are in art pixels.
 */

pragma ComponentBehavior: Bound

import QtQuick
import org.sunreactor.plasma

import "../../engine"
import "../../components/weathericons"
import "Sprites.js" as Sprites

ThemedWeatherIcon {
    id: root

    required property PixelStyle style

    readonly property bool sprite: style.kind !== "plain" || theme.glyphStyle === "pixel"
    readonly property int frame: condition.length > 0 ? Sprites.conditionFrame(condition, night)
                                                      : Sprites.weatherFrame("unknown")

    size: 16

    PixelSprite {
        visible: root.sprite
        source: Sprites.weatherAtlas()
        frame: root.frame
        colors: root.style.weatherColors(root.frame)
        artScale: root.size / 16
    }
    WeatherGlyph {
        anchors.centerIn: parent
        visible: !root.sprite
        size: root.size
        condition: root.condition
        night: root.night
        glyphStyle: root.theme.glyphStyle
        palette: root.theme.glyphColours(root.style.paper, root.style.ink)
    }
}
