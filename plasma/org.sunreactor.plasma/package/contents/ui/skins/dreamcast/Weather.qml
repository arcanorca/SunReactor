/*
 * Weather, composed as the menu composes an item: one large object on the water, its
 * name on a pill over the object's lower right. The temperature in the CD player's
 * figures beside it; the other readings as the settings screen's bar and fields.
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import QtQuick.Layouts
import org.sunreactor.plasma

import "../../engine"
import "../../modules"
import "../../components"
import "../../components/weathericons"
import "../../Format.js" as Format

ColumnLayout {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property string domain: settings.domain
    readonly property DcStyle style: DcStyle {
        theme: root.theme
    }
    readonly property bool available: (client.isConnected || client.statusStale) && client.weatherEnabled

    readonly property int change: Math.round((1.0 - client.weatherMultiplier) * 100)
    readonly property string stateNote: client.hasWeatherReading ? "" : weatherText.stateNote(client.weatherState)
    /*! What the weather does to the displays, in a few words; "" for no effect. */
    readonly property string effectText: {
        if (client.weatherStale) {
            return Tr.srI18ndc(domain, "Tag: the weather reading is out of date", "Out of date");
        }
        if (change >= 2) {
            return Tr.srI18ndc(domain, "Short: the weather dims the displays by a percentage", "Dims %1%", change);
        }
        if (change <= -2) {
            return Tr.srI18ndc(domain, "Short: the weather brightens the displays by a percentage", "Brightens %1%", -change);
        }
        return "";
    }
    readonly property var extras: {
        const d = client.weatherDetails;
        const out = [];
        if (d.feelsLikeC !== undefined) {
            out.push({ k: Tr.srI18ndc(domain, "Short legend: apparent temperature", "Feels"),
                       v: Tr.srI18ndc(domain, "Temperature in degrees, compact", "%1°", Format.tempRounded(d.feelsLikeC, client.isFahrenheit)) });
        }
        if (d.humidityPercent !== undefined) {
            out.push({ k: Tr.srI18ndc(domain, "Short legend: relative humidity", "Humidity"),
                       v: Tr.srI18ndc(domain, "Percentage", "%1%", Math.round(d.humidityPercent)) });
        }
        if (d.windSpeedMps !== undefined) {
            out.push({ k: Tr.srI18ndc(domain, "Short legend: wind speed", "Wind"),
                       v: Tr.srI18ndc(domain, "Wind speed in metres per second", "%1 m/s", d.windSpeedMps.toFixed(1)) });
        }
        if (d.airQualityIndex !== undefined) {
            out.push({ k: Tr.srI18ndc(domain, "Short legend: US EPA air quality index", "Air"),
                       v: String(Math.round(d.airQualityIndex)) });
        }
        return out;
    }

    spacing: style.gap2

    WeatherText {
        id: weatherText
    }

    Item {
        id: hero

        readonly property real side: root.style.snap(root.style.unit * 6.4)

        Layout.fillWidth: true
        /*! Under the temperature: the city, what the weather does to the displays. */
        readonly property var notes: [root.client.locationCity, root.client.hasWeatherReading ? root.effectText : ""]
            .filter(t => t.length > 0)
        readonly property real notesTop: degrees.visible ? degrees.y + degrees.height : degrees.y
        // Tall enough for the object, and for the pill to pass under the notes.
        implicitHeight: root.style.snap(Math.max(side + root.style.gap2,
                                                 notesTop + notes.length * 24 * root.style.px + root.style.gap + name.height))

        ThemedWeatherIcon {
            id: object

            x: root.style.gap
            theme: root.theme
            size: hero.side
            condition: root.client.weatherCondition
            night: root.client.weatherIsNight
            DcWeatherIcon {
                anchors.centerIn: parent
                theme: root.theme
                size: hero.side
                condition: root.client.weatherCondition
                night: root.client.weatherIsNight
            }
        }

        Item {
            id: degrees

            visible: root.client.hasTemperature
            readonly property int value: Format.tempRounded(root.client.temperatureC, root.client.isFahrenheit)

            x: root.style.snap(hero.width - width - root.style.gap2)
            y: root.style.snap(root.style.unit * 0.3)
            width: unit.x + unit.implicitWidth
            height: figures.height

            Rectangle {
                id: minus
                visible: degrees.value < 0
                y: figures.height * 0.5
                width: root.style.snap(root.style.unit * 0.8)
                height: root.style.snap(root.style.unit * 0.35)
                color: root.style.waterInk
            }
            Text {
                id: figures
                x: minus.visible ? minus.width + root.style.gap : 0
                text: String(Math.abs(degrees.value))
                textFormat: Text.PlainText
                font.family: "DC Digits"
                font.pixelSize: Math.round(root.style.unit * 3)
                color: root.style.waterInk
                Accessible.name: Format.tempText(root.client.temperatureC, root.client.isFahrenheit)
            }
            DcText {
                id: unit
                x: root.style.snap(figures.x + figures.width + root.style.gap / 2)
                y: root.style.snap(root.style.unit * 0.05)
                style: root.style
                shadow: false
                color: root.style.waterInk
                text: Format.tempUnit(root.client.isFahrenheit)
            }
        }
        // Where it is, and what the weather does to the displays.
        Repeater {
            model: hero.notes

            delegate: DcText {
                required property string modelData
                required property int index

                width: shownWidth
                x: root.style.snap(hero.width - width - root.style.gap2)
                y: root.style.snap(hero.notesTop + index * 24 * root.style.px)
                style: root.style
                shadow: false
                color: root.style.waterInk
                maximumWidth: hero.width - object.x - hero.side - root.style.gap2
                text: modelData
            }
        }

        // The item's name, as the menu hangs it on the object.
        DcPill {
            id: name

            enabled: false
            opacity: 1
            style: root.style
            tone: root.style.blue
            label: root.client.hasWeatherReading
                ? weatherText.conditionLabel(root.client.weatherCondition) || Tr.srI18nd(root.domain, "No weather reading")
                : root.stateNote
            width: Math.min(implicitWidth, hero.width - x)
            x: root.style.snap(Math.max(0, Math.min(hero.side * 0.52, hero.width - implicitWidth)))
            y: root.style.snap(hero.height - height)
            Accessible.role: Accessible.StaticText
            Accessible.name: label
        }
    }

    // The readings, as the lines of the settings screen.
    DcBar {
        id: readings

        visible: root.client.hasWeatherReading && rows.model.length > 0
        style: root.style
        padTop: root.style.gap2
        Layout.fillWidth: true
        implicitHeight: grid.implicitHeight + padTop + padBottom

        GridLayout {
            id: grid

            // Every label whole, with a gap before its field; fields of a column share one width.
            readonly property real gap: root.style.snap(root.style.unit * 0.6)
            readonly property var halves: {
                const out = [{ key: 0, field: 0 }, { key: 0, field: 0 }];
                for (let i = 0; i < rows.count; ++i) {
                    const row = rows.itemAt(i);
                    if (row) {
                        const half = out[i % 2];
                        half.key = Math.max(half.key, row.keyWidth); // qmllint disable missing-property
                        half.field = Math.max(half.field, row.fieldWidth); // qmllint disable missing-property
                    }
                }
                return out;
            }
            function need(half: int): real {
                return halves[half].key + gap + halves[half].field;
            }
            readonly property bool paired: need(0) + need(1) + columnSpacing <= width

            anchors.fill: parent
            columns: paired ? 2 : 1
            columnSpacing: root.style.snap(root.style.unit * 0.8)
            rowSpacing: root.style.gap

            Repeater {
                id: rows

                model: root.extras

                delegate: RowLayout {
                    id: detail

                    required property var modelData
                    required property int index
                    // The layout hands out whole logical px: one to spare on each side.
                    readonly property real keyWidth: Math.ceil(key.natural) + 2
                    readonly property real fieldWidth: figure.natural + root.style.gap2
                    readonly property int half: index % 2
                    // Half the bar each, or as much more as one half's words ask for.
                    readonly property real share: {
                        const free = grid.width - grid.columnSpacing;
                        return grid.paired ? Math.max(grid.need(half), Math.min(free / 2, free - grid.need(1 - half)))
                                           : grid.width;
                    }
                    readonly property real widest: grid.paired ? grid.halves[half].field
                                                               : Math.max(grid.halves[0].field, grid.halves[1].field)

                    Layout.preferredWidth: root.style.snap(share)
                    spacing: grid.gap

                    DcText {
                        id: key
                        Layout.fillWidth: true
                        Layout.minimumWidth: 0
                        style: root.style
                        text: detail.modelData.k
                        maximumWidth: width
                    }
                    DcField {
                        style: root.style
                        implicitWidth: Math.max(detail.widest, root.style.snap(Math.min(grid.width * 0.23,
                            grid.paired ? detail.share - grid.halves[detail.half].key - grid.gap : detail.widest)))
                        implicitHeight: root.style.fieldHeight

                        DcText {
                            id: figure
                            x: root.style.snap((parent.width - width) / 2)
                            y: root.style.snap((parent.height - height) / 2)
                            style: root.style
                            text: detail.modelData.v
                        }
                    }
                }
            }
        }
    }
}
