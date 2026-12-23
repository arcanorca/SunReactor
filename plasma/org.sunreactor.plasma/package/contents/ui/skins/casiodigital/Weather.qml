/*
 * Weather, casiodigital: the reading and what it does to the targets. The
 * temperature is in seven segments, the condition a printed caption, the icon a
 * monoline glyph in the ink. The effect on the displays is an LCD flag (DIM, BOOST,
 * NO EFFECT) and its size in segments; the secondary readings are printed below.
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import org.sunreactor.plasma

import "../../engine"
import "../../components/weathericons"
import "../../modules"
import "../../components"
import "../../Format.js" as Format
import "Casio.js" as Casio

Item {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property CasioStyle style: CasioStyle {
        theme: root.theme
    }
    readonly property string domain: settings.domain
    readonly property bool available: (client.isConnected || client.statusStale) && client.weatherEnabled
    /*! Percent points the weather takes off the targets (negative: adds). */
    readonly property int change: Math.round((1.0 - client.weatherMultiplier) * 100)
    readonly property string stateNote: client.hasWeatherReading ? "" : weatherText.stateNote(client.weatherState)
    readonly property var extras: weatherText.detailsListInUnit(client.weatherDetails, "compact", client.isFahrenheit)

    implicitWidth: bezel.implicitWidth
    implicitHeight: bezel.implicitHeight

    WeatherText {
        id: weatherText
    }

    CasioBezel {
        id: bezel

        anchors.left: parent.left
        anchors.right: parent.right
        style: root.style
        title: i18nd(root.domain, "Weather")
        trailing: root.client.hasWeatherReading && root.client.weatherStale
            ? i18ndc(root.domain, "Tag: the weather reading is out of date", "STALE") : ""

        RowLayout {
            Layout.fillWidth: true
            spacing: root.style.gapWide
            visible: root.client.hasWeatherReading

            ThemedWeatherIcon {
                theme: root.theme
                size: root.style.digitHero
                condition: root.client.weatherCondition
                night: root.client.weatherIsNight
                surface: root.style.glass
                ink: root.style.ink
                Layout.alignment: Qt.AlignVCenter
                WeatherGlyph {
                    anchors.centerIn: parent
                    size: root.style.digitHero
                    condition: root.client.weatherCondition
                    night: root.client.weatherIsNight
                    glyphStyle: "line"
                    inks: root.style.glyphPalette
                }
            }

            ColumnLayout {
                Layout.fillWidth: true
                Layout.minimumWidth: 0
                spacing: 0

                Text {
                    Layout.fillWidth: true
                    visible: root.client.locationCity.length > 0
                    text: (root.client.locationCity.toLocaleUpperCase()).toLocaleUpperCase()
                    textFormat: Text.PlainText
                    font: root.style.cap(root.style.sizeCap)
                    color: root.style.inkMuted
                    elide: Text.ElideRight
                }

                RowLayout {
                    spacing: root.style.gap

                    CasioDigits {
                        style: root.style
                        size: root.style.digitMedium
                        text: root.client.hasTemperature ? Casio.numberText(Format.tempValue(root.client.temperatureC, root.client.isFahrenheit), 3) : "---"
                    }
                    Text {
                        Layout.alignment: Qt.AlignBottom
                        text: (Format.tempUnit(root.client.isFahrenheit)).toLocaleUpperCase()
                        textFormat: Text.PlainText
                        font: root.style.cap(root.style.sizeBody)
                        color: root.style.inkMuted
                    }
                }
                Text {
                    Layout.fillWidth: true
                    text: (weatherText.conditionLabel(root.client.weatherCondition)
                        || i18nd(root.domain, "No weather reading")).toLocaleUpperCase()
                    textFormat: Text.PlainText
                    font: root.style.cap(root.style.sizeCap * 1.2)
                    color: root.style.ink
                    elide: Text.ElideRight

                    ElideTip {
                        theme: root.theme
                    }
                }
            }

            // The effect on the targets: a flag and its size in percent points, on one line.
            RowLayout {
                Layout.alignment: Qt.AlignTop
                spacing: root.style.gap
                CasioFlag {
                    Layout.alignment: Qt.AlignVCenter
                    style: root.style
                    text: root.change >= 2 ? i18ndc(root.domain, "Legend: weather is dimming the displays", "DIM")
                        : (root.change <= -2 ? i18ndc(root.domain, "Legend: weather is brightening the displays", "BOOST")
                                             : i18ndc(root.domain, "Legend: weather has no effect now", "NO EFFECT"))
                    lit: Math.abs(root.change) >= 2
                }
                RowLayout {
                    Layout.alignment: Qt.AlignVCenter
                    spacing: root.style.snap(root.style.gap * 0.5)
                    visible: Math.abs(root.change) >= 2
                    CasioDigits {
                        style: root.style
                        size: root.style.digitSmall
                        text: Casio.numberText(Math.abs(root.change), 3)
                    }
                    Text {
                        Layout.alignment: Qt.AlignBottom
                        text: ("%").toLocaleUpperCase()
                        textFormat: Text.PlainText
                        font: root.style.cap(root.style.sizeBody)
                        color: root.style.inkMuted
                    }
                }
            }
        }

        // Readings that do not earn a figure: printed, not hidden in a tooltip.
        Flow {
            Layout.preferredWidth: 0
            Layout.fillWidth: true
            visible: root.extras.length > 0 && root.client.hasWeatherReading
            spacing: root.style.gapWide

            Repeater {
                model: root.extras

                delegate: Row {
                    id: extra

                    required property var modelData

                    spacing: root.style.gap

                    Text {
                        anchors.baseline: extraValue.baseline
                        text: extra.modelData.k.toLocaleUpperCase()
                        textFormat: Text.PlainText
                        font: root.style.cap(root.style.sizeCap)
                        color: root.style.inkMuted
                    }
                    Text {
                        id: extraValue

                        text: extra.modelData.v
                        textFormat: Text.PlainText
                        font: root.style.data(root.style.sizeBody)
                        color: root.style.ink
                    }
                }
            }
        }

        Text {
            Layout.fillWidth: true
            visible: !root.client.hasWeatherReading
            text: root.stateNote
            textFormat: Text.PlainText
            font: root.style.body(root.style.sizeBody)
            color: root.style.ink
            wrapMode: Text.WordWrap
        }
    }
}
