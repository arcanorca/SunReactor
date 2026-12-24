/*
 * Weather, Windows XP: a welcome pane in the "Current conditions" group box. The sky
 * icon at its left, the temperature in a large figure beside it, the brightness
 * effect of the weather as a short green progress bar, and the readings in two
 * columns of ruled cells under them. When the forecast and the sun times are
 * listed, the window hosts their tables too, so the whole weather page is one
 * card. Shown only when weather is enabled.
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import org.sunreactor.plasma

import "../../engine"
import "../../modules"
import "../../components"
import "../../components/weathericons"
import "../../Format.js" as Format

WinWindow {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property WinStyle ui: WinStyle {
        theme: root.theme
    }
    style: ui
    width: parent ? parent.width : 0

    readonly property string domain: settings.domain
    readonly property bool available: (client.isConnected || client.statusStale) && client.weatherEnabled
    title: i18ndc(domain, "Window title of the weather reading", "Weather")

    /*! The forecast and the sun status bar live in this card when they are listed. */
    readonly property bool hostsForecast: theme.modules.indexOf("forecast") >= 0
    readonly property bool hostsSun: theme.modules.indexOf("suntimes") >= 0

    WeatherText {
        id: weatherText
    }

    readonly property int change: Math.round((1.0 - client.weatherMultiplier) * 100)
    readonly property string stateNote: client.hasWeatherReading ? "" : weatherText.stateNote(client.weatherState)
    readonly property var extras: weatherText.detailsListInUnit(client.weatherDetails, "full", client.isFahrenheit)

    // The welcome pane: the sky icon at its left, the reading and what it does to the
    // targets, in the "Current conditions" group box as the XP welcome pane does.
    WinGroupBox {
        Layout.fillWidth: true
        style: root.ui
        caption: i18nd(root.domain, "Current conditions")

        Text {
            Layout.fillWidth: true
            visible: root.client.locationCity.length > 0
            text: root.client.locationCity
            textFormat: Text.PlainText
            font: root.ui.smallBoldFont
            color: root.ui.inkMuted
            elide: Text.ElideRight
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: root.ui.gap

            ThemedWeatherIcon {
                theme: root.theme
                size: 48
                condition: root.client.hasWeatherReading ? root.client.weatherCondition : ""
                night: root.client.weatherIsNight
                Layout.alignment: Qt.AlignTop
                WinXpWeatherIcon {
                    anchors.centerIn: parent
                    theme: root.theme
                    condition: root.client.hasWeatherReading ? root.client.weatherCondition : ""
                    night: root.client.weatherIsNight
                    size: 48
                }
            }

            ColumnLayout {
                Layout.fillWidth: true
                spacing: root.ui.gap

                RowLayout {
                    Layout.fillWidth: true
                    spacing: root.ui.gap

                    Text {
                        visible: root.client.hasTemperature
                        Layout.alignment: Qt.AlignVCenter
                        text: String(Format.tempRounded(root.client.temperatureC, root.client.isFahrenheit))
                        textFormat: Text.PlainText
                        font: root.ui.heroFont
                        color: root.ui.ink
                        lineHeight: root.ui.sizeHero
                        lineHeightMode: Text.FixedHeight
                    }
                    Text {
                        visible: root.client.hasTemperature
                        Layout.alignment: Qt.AlignTop
                        Layout.topMargin: root.ui.snap(root.ui.sizeHero * 0.14)
                        text: Format.tempUnit(root.client.isFahrenheit)
                        textFormat: Text.PlainText
                        font: root.ui.boldFont
                        color: root.ui.inkMuted
                    }

                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 0

                        Text {
                            Layout.fillWidth: true
                            text: root.client.hasWeatherReading
                                ? (weatherText.conditionLabel(root.client.weatherCondition) || i18nd(root.domain, "No weather reading"))
                                : root.stateNote
                            textFormat: Text.PlainText
                            font: root.ui.boldFont
                            color: root.client.hasWeatherReading ? root.ui.ink : root.ui.inkMuted
                            elide: Text.ElideRight

                            ElideTip {
                                theme: root.theme
                            }
                        }

                        Row {
                            visible: root.client.hasWeatherReading && !root.client.weatherStale
                            spacing: root.ui.gap

                            Text {
                                anchors.verticalCenter: parent.verticalCenter
                                text: root.change >= 2 ? i18ndc(root.domain, "Weather effect: the displays are dimmed", "Dimming")
                                    : (root.change <= -2 ? i18ndc(root.domain, "Weather effect: the displays are brightened", "Boosting")
                                                         : i18ndc(root.domain, "Weather effect: none", "No effect"))
                                textFormat: Text.PlainText
                                font: root.ui.smallFont
                                color: root.ui.ink
                            }

                            // Ten green blocks: the weather multiplier, shown when it changes the targets.
                            Row {
                                id: effect

                                anchors.verticalCenter: parent.verticalCenter
                                spacing: root.ui.snap(3)
                                visible: Math.abs(root.change) >= 2

                                readonly property int lit: Math.round(Math.max(0, Math.min(1, root.client.weatherMultiplier)) * 10)

                                Repeater {
                                    model: 10

                                    delegate: Rectangle {
                                        required property int index

                                        width: root.ui.snap(7)
                                        height: root.ui.snap(root.ui.sizeBody * 0.6)
                                        color: index < effect.lit ? root.ui.green : root.ui.trough
                                        border.width: root.ui.line
                                        border.color: root.ui.etchDark
                                    }
                                }
                            }

                            Text {
                                anchors.verticalCenter: parent.verticalCenter
                                visible: Math.abs(root.change) >= 2
                                text: root.change >= 2 ? i18ndc(root.domain, "Percent points removed", "−%1%", root.change)
                                                       : i18ndc(root.domain, "Percent points added", "+%1%", -root.change)
                                textFormat: Text.PlainText
                                font: root.ui.figureFont
                                color: root.ui.ink
                            }
                        }

                        Text {
                            visible: root.client.hasWeatherReading && root.client.weatherStale
                            text: i18ndc(root.domain, "Weather reading is out of date", "Out of date")
                            textFormat: Text.PlainText
                            font: root.ui.smallFont
                            color: root.ui.inkMuted
                        }
                    }
                }

                // The readings in two columns of ruled cells, under the welcome row.
                Rectangle {
                    Layout.fillWidth: true
                    visible: root.extras.length > 0 && root.client.hasWeatherReading
                    implicitHeight: details.implicitHeight + 2 * root.ui.line
                    color: root.ui.white
                    border.width: root.ui.line
                    border.color: root.ui.clientEdge

                    Grid {
                        id: details

                        x: root.ui.line
                        y: root.ui.line
                        width: parent.width - 2 * root.ui.line
                        // One reading a row when a label and its value do not fit half.
                        readonly property int across: root.extras.every(e => labelMetrics.advanceWidth(e.k)
                            + figureMetrics.advanceWidth(e.v) + 2 * root.ui.pad + root.ui.gap <= width / 2) ? 2 : 1
                        columns: across

                        FontMetrics {
                            id: labelMetrics
                            font: root.ui.bodyFont
                        }
                        FontMetrics {
                            id: figureMetrics
                            font: root.ui.figureFont
                        }

                        Repeater {
                            model: root.extras

                            delegate: Item {
                                id: entry

                                required property var modelData
                                required property int index

                                width: details.width / details.across
                                height: Math.max(root.ui.rowH, Math.ceil(val.implicitHeight) + root.ui.snap(4))

                                Text {
                                    x: root.ui.pad
                                    anchors.verticalCenter: parent.verticalCenter
                                    width: entry.width - 2 * root.ui.pad - val.implicitWidth - root.ui.gap
                                    text: entry.modelData.k
                                    textFormat: Text.PlainText
                                    font: root.ui.bodyFont
                                    color: root.ui.ink
                                    wrapMode: Text.Wrap
                                }
                                Text {
                                    id: val
                                    anchors.right: parent.right
                                    anchors.rightMargin: root.ui.pad
                                    anchors.verticalCenter: parent.verticalCenter
                                    width: Math.min(implicitWidth, entry.width * 0.5)
                                    horizontalAlignment: Text.AlignRight
                                    text: entry.modelData.v
                                    textFormat: Text.PlainText
                                    font: root.ui.figureFont
                                    color: root.ui.ink
                                    elide: Text.ElideRight
                                }
                                Rectangle {
                                    // The rule between the two columns.
                                    visible: details.across === 2 && entry.index % 2 === 0
                                    x: entry.width - root.ui.hairline
                                    width: root.ui.hairline
                                    height: entry.height
                                    color: root.ui.gridline
                                }
                                Rectangle {
                                    // The rule under the first row.
                                    visible: entry.index < 2
                                    y: entry.height - root.ui.hairline
                                    width: entry.width
                                    height: root.ui.hairline
                                    color: root.ui.gridline
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    ForecastTable {
        Layout.fillWidth: true
        visible: root.hostsForecast && root.available && available
        theme: root.theme
        client: root.client
        settings: root.settings
    }

    SunStatus {
        Layout.fillWidth: true
        visible: root.hostsSun && root.available && available
        theme: root.theme
        client: root.client
        settings: root.settings
    }
}
