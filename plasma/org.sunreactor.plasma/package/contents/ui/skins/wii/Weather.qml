/*
 * Weather, Wii style (the Forecast Channel's reading): a large friendly glyph,
 * the temperature in big rounded numerals, the condition in words and what the
 * weather does to the displays. The secondary readings sit in a 2 x 2 grid of
 * small tiles. Shown only when weather is enabled.
 *
 *   ┌────────────────────────────────────────────┐
 *   │  (sun)   15°C                              │
 *   │          Partly cloudy · Dims 4 %          │
 *   └────────────────────────────────────────────┘
 *   ┌──────────────────┐ ┌──────────────────┐
 *   │ Feels      14°   │ │ Humidity     62 % │
 *   └──────────────────┘ └──────────────────┘
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import org.sunreactor.plasma

import "../../engine"
import "../../modules"
import "../../components/weathericons"
import "../../Format.js" as Format

ColumnLayout {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property WiiStyle style: WiiStyle {
        theme: root.theme
    }
    readonly property WeatherCards weather: WeatherCards {
        client: root.client
        settings: root.settings
    }
    readonly property bool available: weather.available

    spacing: style.rowGap

    WiiTile {
        id: tile

        style: root.style
        pad: root.style.tilePad
        Layout.fillWidth: true
        implicitHeight: inner.implicitHeight + 2 * tile.pad

        RowLayout {
            id: inner

            anchors.fill: parent
            spacing: root.style.gap2

            ThemedWeatherIcon {
                theme: root.theme
                size: root.style.snap(root.style.unit * 2.3)
                condition: root.client.weatherCondition
                night: root.client.weatherIsNight
                Layout.alignment: Qt.AlignVCenter
            }

            RowLayout {
                Layout.alignment: Qt.AlignVCenter
                spacing: 0

                Text {
                    Layout.alignment: Qt.AlignBaseline
                    visible: root.client.hasTemperature
                    text: String(Format.tempRounded(root.client.temperatureC, root.client.isFahrenheit))
                    textFormat: Text.PlainText
                    font: root.style.heroFont
                    color: root.style.accentInk
                }
                Text {
                    Layout.alignment: Qt.AlignBaseline
                    Layout.leftMargin: root.style.gap
                    visible: root.client.hasTemperature
                    text: Format.tempUnit(root.client.isFahrenheit)
                    textFormat: Text.PlainText
                    font: root.style.titleFont
                    color: root.style.accentInk
                }
            }

            // The city (when set), condition, and what the weather does to the displays.
            ColumnLayout {
                Layout.fillWidth: true
                Layout.alignment: Qt.AlignVCenter
                spacing: 1

                Text {
                    Layout.fillWidth: true
                    visible: root.client.locationCity.length > 0
                    text: root.client.locationCity
                    textFormat: Text.PlainText
                    font: root.style.captionFont
                    color: root.style.accentInk
                    elide: Text.ElideRight
                }

                Text {
                    Layout.fillWidth: true
                    text: root.weather.conditionLine
                    textFormat: Text.PlainText
                    wrapMode: Text.WordWrap
                    maximumLineCount: 2
                    font: root.style.bodyBoldFont
                    color: root.client.hasWeatherReading ? root.style.ink : root.style.inkSoft
                    elide: Text.ElideRight
                }
            }
        }
    }

    // The secondary readings, two by two.
    GridLayout {
        Layout.fillWidth: true
        visible: root.weather.extras.length > 0 && root.client.hasWeatherReading
        columns: 2
        columnSpacing: root.style.gap
        rowSpacing: root.style.gap

        Repeater {
            model: root.weather.extras

            delegate: WiiTile {
                id: detail

                required property var modelData

                style: root.style
                pad: root.style.tilePad
                Layout.fillWidth: true
                implicitHeight: Math.max(root.style.snap(root.style.unit * 1.65), line.implicitHeight + 2 * detail.pad)

                RowLayout {
                    id: line

                    anchors.fill: parent
                    spacing: root.style.gap

                    Text {
                        text: detail.modelData.k
                        textFormat: Text.PlainText
                        font: root.style.captionFont
                        color: root.style.inkSoft
                    }
                    Item {
                        Layout.fillWidth: true
                    }
                    Text {
                        text: detail.modelData.v
                        textFormat: Text.PlainText
                        font: root.style.bodyBoldFont
                        color: root.style.ink
                    }
                }
            }
        }
    }
}
