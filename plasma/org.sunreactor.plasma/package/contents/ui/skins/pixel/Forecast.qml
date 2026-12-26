/*
 * Pixel Forecast: the next intervals the daemon already fetched - hour, sky,
 * temperature - in as many columns as fit (up to 5). Module contract:
 * modules/Modules.js.
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import org.sunreactor.plasma

import "../../engine"
import "../../modules"
import "../../Format.js" as Format
import "PixelFormat.js" as PixelFormat
import "../../modules/ForecastRules.js" as ForecastRules

Item {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property int slots: Math.max(1, Math.min(5, Math.floor(panel.contentWidth / (pstyle.kind === "plain" ? 26 : 32))))
    readonly property var points: ForecastRules.upcoming(client.forecast, client.nowEpochS, slots)
    readonly property bool available: (client.isConnected || client.statusStale) && client.weatherEnabled && client.forecast.length > 0

    PixelStyle {
        id: pstyle
        theme: root.theme
    }

    /*! The sky's side in art px: the 24 px drawings in the machines' windows. */
    readonly property int skySize: pstyle.kind === "plain" ? 16 : 24

    implicitHeight: surface.implicitHeight

    Accessible.role: Accessible.List
    Accessible.name: Tr.srI18ndc(settings.domain, "Title of the forecast panel", "Forecast")

    PixelSurface {
        id: surface

        width: parent.width
        grid: pstyle.grid
        fillsWidth: true
        artHeight: panel.implicitHeight
        regionName: "forecast"

        PixelPanel {
            id: panel

            theme: root.theme
            style: pstyle
            width: surface.artWidth
            title: Tr.srI18ndc(root.settings.domain, "Title of the forecast panel", "Forecast")
            contentHeight: 2 * pstyle.textHeight + root.skySize + 2 * 4

            Repeater {
                model: root.points

                delegate: Item {
                    id: slot
                    required property var modelData
                    required property int index
                    readonly property int slotWidth: Math.floor(panel.contentWidth / root.slots)
                    readonly property string temperature: Tr.srI18ndc(root.settings.domain, "Temperature in degrees, compact", "%1°",
                        Format.tempRounded(modelData.temperatureC, root.client.isFahrenheit))

                    x: index * slotWidth
                    width: slotWidth
                    height: panel.contentHeight

                    Accessible.role: Accessible.ListItem
                    Accessible.name: PixelFormat.time(modelData.epochS) + " " + temperature

                    PixelLabel {
                        theme: root.theme
                        style: pstyle
                        x: Math.floor((slot.width - artWidth) / 2)
                        color: pstyle.dim
                        text: PixelFormat.shortTime(slot.modelData.epochS)
                    }
                    PixelSky {
                        theme: root.theme
                        pixels: pstyle
                        size: root.skySize
                        x: Math.floor((slot.width - size) / 2)
                        y: pstyle.textHeight + 4
                        condition: slot.modelData.condition
                        night: slot.modelData.isNight
                    }
                    PixelLabel {
                        theme: root.theme
                        style: pstyle
                        x: Math.floor((slot.width - artWidth) / 2)
                        y: pstyle.textHeight + root.skySize + 8
                        text: slot.temperature
                    }
                }
            }
        }
    }
}
