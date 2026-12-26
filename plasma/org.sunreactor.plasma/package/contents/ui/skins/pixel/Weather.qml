/*
 * Pixel Weather: the sky, the temperature in display type, the condition and the
 * city beside them, and what the daemon's bounded multiplier does to the
 * targets, in words. Module contract: modules/Modules.js.
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import org.sunreactor.plasma

import "../../engine"
import "../../modules"
import "../../components"
import "../../Format.js" as Format

Item {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property string domain: settings.domain
    readonly property bool available: (client.isConnected || client.statusStale) && client.weatherEnabled

    readonly property string condition: {
        const text = weatherText.conditionLabel(client.weatherCondition);
        return client.hasWeatherReading && text.length > 0 ? text : Tr.srI18nd(domain, "No weather reading");
    }
    readonly property string effect: weatherText.effect(client)

    WeatherText {
        id: weatherText
    }

    PixelStyle {
        id: pstyle
        theme: root.theme
    }

    implicitHeight: surface.implicitHeight

    Accessible.role: Accessible.StaticText
    Accessible.name: weatherText.summary(client)
    Accessible.description: effect

    PixelSurface {
        id: surface

        width: parent.width
        grid: pstyle.grid
        fillsWidth: true
        artHeight: panel.implicitHeight
        regionName: "weather"

        PixelPanel {
            id: panel

            theme: root.theme
            style: pstyle
            width: surface.artWidth
            title: Tr.srI18ndc(root.domain, "Title of the weather panel", "Weather")
            contentHeight: column.height

            Column {
                id: column
                width: panel.contentWidth
                spacing: pstyle.gap

                Item {
                    width: column.width
                    height: Math.max(sky.height, temp.height, facts.y + facts.height)

                    PixelSky {
                        id: sky
                        theme: root.theme
                        pixels: pstyle
                        // Clearly above the forecast's 24: the 24 px drawing twice where the
                        // words still fit beside the figure, else the 16 px one twice.
                        size: pstyle.kind === "plain" ? 16 : (column.width - temp.width - 48 - 16 >= 96 ? 48 : 32)
                        condition: root.client.hasWeatherReading ? root.client.weatherCondition : ""
                        night: root.client.weatherIsNight
                    }
                    PixelLabel {
                        id: temp
                        theme: root.theme
                        style: pstyle
                        x: sky.width + 8
                        pitch: 2
                        color: pstyle.hot
                        text: root.client.hasTemperature ? Format.tempRounded(root.client.temperatureC, root.client.isFahrenheit) + "°" : "--"
                    }
                    Column {
                        id: facts

                        // Beside the figure where there is room for words, else below it,
                        // so that no word of the condition is broken in two.
                        readonly property int room: column.width - temp.x - temp.width - 8
                        readonly property bool beside: room >= 96
                            && root.condition.split(" ").every(word => conditionText.measure(word) <= room)

                        x: beside ? temp.x + temp.width + 8 : 0
                        y: beside ? 0 : Math.max(sky.height, temp.height) + pstyle.gap
                        width: column.width - x
                        spacing: pstyle.linePitch - pstyle.textHeight

                        PixelLabel {
                            id: conditionText

                            theme: root.theme
                            style: pstyle
                            text: root.condition
                            maximumArtWidth: facts.width
                            maximumLines: 2
                        }
                        PixelLabel {
                            visible: root.client.locationCity.length > 0
                            theme: root.theme
                            style: pstyle
                            color: pstyle.dim
                            text: root.client.locationCity
                            maximumArtWidth: facts.width
                        }
                    }
                }

                PixelLabel {
                    visible: root.effect.length > 0
                    theme: root.theme
                    style: pstyle
                    text: root.effect
                    maximumArtWidth: column.width
                    maximumLines: 3
                }
            }
        }
    }
}
