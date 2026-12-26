/*
 * hackergreen weather: the current conditions, the weather icon beside the
 * readings, the terminal skin's list in phosphor.
 *
 *   == WEATHER ============================================  [ OK ]
 *    (sky)    Partly cloudy  15.2°C
 *    (icon)   Effect   Dimming displays by 12%
 *             Feels    13.9°C     Humidity  62%
 *             Wind     3.4 m/s    Air AQI   42
 *
 * Only readings the daemon sent are listed; nothing is invented.
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import org.sunreactor.plasma

import "../../engine"
import "../../components/weathericons"
import "../../modules"
import "../../components"
import "../../Format.js" as Format
import "../terminal"
import "../terminal/Term.js" as Term
import "Hg.js" as Hg

Item {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property string domain: settings.domain
    readonly property bool available: (client.isConnected || client.statusStale) && client.weatherEnabled

    WeatherText {
        id: weatherText
    }

    TermMetrics {
        id: term

        theme: root.theme
    }

    readonly property string effect: Term.firstFit(weatherText.effectForms(client, false), textCells)

    /*! [label, value] pairs the daemon actually reported. */
    readonly property var readings: {
        const d = client.weatherDetails;
        const out = [];
        if (d.feelsLikeC !== undefined) {
            out.push([Tr.srI18ndc(domain, "Apparent temperature", "Feels"), Format.tempText(d.feelsLikeC, client.isFahrenheit, 1)]);
        }
        if (d.humidityPercent !== undefined) {
            out.push([Tr.srI18ndc(domain, "Relative humidity", "Humidity"), Format.percent(Math.round(d.humidityPercent))]);
        }
        if (client.cloudCoverPercent >= 0) {
            out.push([Tr.srI18ndc(domain, "Share of the sky covered by cloud", "Cloud"), Format.percent(client.cloudCoverPercent)]);
        }
        if (d.windSpeedMps !== undefined) {
            out.push([Tr.srI18ndc(domain, "Wind speed", "Wind"), Tr.srI18ndc(domain, "Wind speed in metres per second", "%1 m/s", Format.number(d.windSpeedMps, 1))]);
        }
        if (d.airQualityIndex !== undefined) {
            out.push([Tr.srI18ndc(domain, "US EPA air quality index", "AQI"), String(Math.round(d.airQualityIndex))]);
        }
        return out;
    }

    readonly property int artCells: 9
    readonly property int textX: 1 + artCells + 1
    readonly property int textCells: Math.max(0, term.cols(root.width) - textX - 1)
    /*! A reading's label, its gap and its value (seven cells at most). */
    readonly property int labelCells: Math.max(9, ...readings.map(r => Term.len(r[0]) + 1))
    /*! Two readings side by side when each fits: the left one, then the right one. */
    readonly property bool twoColumns: textCells >= 2 * (labelCells + 7)
    readonly property int half: Math.floor(textCells / 2)
    readonly property int readingRows: twoColumns ? Math.ceil(readings.length / 2) : readings.length
    readonly property int cityRows: client.locationCity.length > 0 ? 1 : 0
    readonly property int textRows: 2 + cityRows + readingRows

    implicitHeight: section.implicitHeight

    HgSection {
        id: section

        tm: term
        theme: root.theme
        width: root.width
        title: Tr.srI18ndc(root.domain, "Section title of the weather", "WEATHER")
        metaRuns: {
            const t = root.theme;
            if (!root.client.hasWeatherReading) {
                return [Hg.flag(t, "dim", Tr.srI18ndc(root.domain, "Weather reading state", "NO READING"))];
            }
            if (root.client.weatherStale) {
                return [Hg.flag(t, "warn", Tr.srI18ndc(root.domain, "Weather reading state", "STALE"))];
            }
            return [Hg.flag(t, "ok", Tr.srI18ndc(root.domain, "Weather reading state", "OK"))];
        }
        bodyHeight: term.cy(Math.max(4, root.textRows))
        glowing: true

        // The sky, in nine cells by four rows.
        ThemedWeatherIcon {
            x: term.cx(1) + Math.round((term.cx(root.artCells) - size) / 2)
            y: term.cy(0)
            theme: root.theme
            condition: root.client.weatherCondition
            night: root.client.weatherIsNight
            size: Math.min(term.cy(4) - term.cy(0), term.cx(root.artCells))
        }

        TermRuns {
            tm: term
            x: term.cx(root.textX)
            cells: root.textCells
            runs: {
                const condition = weatherText.conditionLabel(root.client.weatherCondition);
                const out = [];
                if (condition.length > 0) {
                    out.push({ t: condition, c: root.theme.fg, b: true });
                }
                if (root.client.hasTemperature) {
                    if (out.length > 0) {
                        out.push({ t: "  ", c: root.theme.textMuted });
                    }
                    out.push({ t: Format.tempText(root.client.temperatureC, root.client.isFahrenheit, 1), c: root.theme.accent, b: true });
                }
                if (out.length === 0) {
                    out.push({ t: Tr.srI18nd(root.domain, "No weather reading"), c: root.theme.textMuted });
                }
                return out;
            }
        }

        // City name, when configured; collapses cleanly when empty.
        TermText {
            visible: root.cityRows > 0
            tm: term
            x: term.cx(root.textX)
            y: term.cy(1)
            value: root.client.locationCity
            cells: root.textCells
            color: root.theme.textMuted
        }

        // The effect on the targets: the sentence says what it is, so it has no label.
        TermText {
            tm: term
            x: term.cx(root.textX)
            y: term.cy(1 + root.cityRows)
            value: root.effect
            cells: Math.max(0, root.textCells)
            color: root.client.hasWeatherReading ? root.theme.fg : root.theme.textMuted
        }

        Repeater {
            model: root.readings

            delegate: TermRuns {
                required property var modelData
                required property int index

                tm: term
                x: term.cx(root.textX + (root.twoColumns && index % 2 === 1 ? root.half : 0))
                y: term.cy(2 + root.cityRows + (root.twoColumns ? Math.floor(index / 2) : index))
                cells: root.twoColumns ? (index % 2 === 1 ? root.textCells - root.half : root.half - 1) : root.textCells
                runs: [{ t: Term.padEnd(modelData[0], root.labelCells), c: root.theme.textMuted },
                       { t: modelData[1], c: root.theme.fg }]
            }
        }
    }
}
