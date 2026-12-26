/*
 * Translated names for the daemon's weather condition tokens, and the sentences
 * the weather modules share (why there is no reading, what the weather does to
 * the brightness). Kept in one place so the popup, its skins and the panel
 * tooltip cannot drift apart.
 */

import "../Translate.js" as Tr
import QtQuick

import "../Format.js" as Format

QtObject {
    id: root

    readonly property string domain: "plasma_applet_org.sunreactor.plasma"

    function conditionLabel(condition) {
        switch (condition) {
        case "clear":
            return Tr.srI18ndc(root.domain, "Weather condition", "Clear");
        case "partly_cloudy":
            return Tr.srI18ndc(root.domain, "Weather condition", "Partly cloudy");
        case "cloudy":
            return Tr.srI18ndc(root.domain, "Weather condition", "Cloudy");
        case "drizzle":
            return Tr.srI18ndc(root.domain, "Weather condition", "Drizzle");
        case "rain":
            return Tr.srI18ndc(root.domain, "Weather condition", "Rain");
        case "heavy_rain":
            return Tr.srI18ndc(root.domain, "Weather condition", "Heavy rain");
        case "thunderstorm":
            return Tr.srI18ndc(root.domain, "Weather condition", "Thunderstorm");
        case "snow":
            return Tr.srI18ndc(root.domain, "Weather condition", "Snow");
        case "mist":
            return Tr.srI18ndc(root.domain, "Weather condition", "Mist");
        case "fog":
            return Tr.srI18ndc(root.domain, "Weather condition", "Fog");
        case "atmospheric":
            return Tr.srI18ndc(root.domain, "Weather condition", "Hazy");
        default:
            return "";
        }
    }

    function shortConditionLabel(condition, caps) {
        let label = "";
        switch (condition) {
        case "clear":
            label = caps
                ? Tr.srI18ndc(root.domain, "Short weather condition (max ~7 letters)", "CLEAR")
                : Tr.srI18ndc(root.domain, "Short weather condition (max ~7 letters)", "Clear");
            break;
        case "partly_cloudy":
            label = caps
                ? Tr.srI18ndc(root.domain, "Short weather condition (max ~7 letters)", "P.CLDY")
                : Tr.srI18ndc(root.domain, "Short weather condition (max ~7 letters)", "P.cloudy");
            break;
        case "cloudy":
            label = caps
                ? Tr.srI18ndc(root.domain, "Short weather condition (max ~7 letters)", "CLOUDY")
                : Tr.srI18ndc(root.domain, "Short weather condition (max ~7 letters)", "Cloudy");
            break;
        case "drizzle":
            label = caps
                ? Tr.srI18ndc(root.domain, "Short weather condition (max ~7 letters)", "DRIZZLE")
                : Tr.srI18ndc(root.domain, "Short weather condition (max ~7 letters)", "Drizzle");
            break;
        case "rain":
            label = caps
                ? Tr.srI18ndc(root.domain, "Short weather condition (max ~7 letters)", "RAIN")
                : Tr.srI18ndc(root.domain, "Short weather condition (max ~7 letters)", "Rain");
            break;
        case "heavy_rain":
            label = caps
                ? Tr.srI18ndc(root.domain, "Short weather condition (max ~7 letters)", "H.RAIN")
                : Tr.srI18ndc(root.domain, "Short weather condition (max ~7 letters)", "H.rain");
            break;
        case "thunderstorm":
            label = caps
                ? Tr.srI18ndc(root.domain, "Short weather condition (max ~7 letters)", "STORM")
                : Tr.srI18ndc(root.domain, "Short weather condition (max ~7 letters)", "Storm");
            break;
        case "snow":
            label = caps
                ? Tr.srI18ndc(root.domain, "Short weather condition (max ~7 letters)", "SNOW")
                : Tr.srI18ndc(root.domain, "Short weather condition (max ~7 letters)", "Snow");
            break;
        case "mist":
            label = caps
                ? Tr.srI18ndc(root.domain, "Short weather condition (max ~7 letters)", "MIST")
                : Tr.srI18ndc(root.domain, "Short weather condition (max ~7 letters)", "Mist");
            break;
        case "fog":
            label = caps
                ? Tr.srI18ndc(root.domain, "Short weather condition (max ~7 letters)", "FOG")
                : Tr.srI18ndc(root.domain, "Short weather condition (max ~7 letters)", "Fog");
            break;
        case "atmospheric":
            label = caps
                ? Tr.srI18ndc(root.domain, "Short weather condition (max ~7 letters)", "HAZE")
                : Tr.srI18ndc(root.domain, "Short weather condition (max ~7 letters)", "Haze");
            break;
        default:
            label = "";
            break;
        }
        return label;
    }

    /*! Why there is no weather reading, from the daemon's weather state token. */
    function stateNote(state) {
        switch (state) {
        case "no_api_key":
            return Tr.srI18nd(root.domain, "No API key: add one in sunreactorctl tui");
        case "loading":
            return Tr.srI18nd(root.domain, "Looking up the current conditions…");
        case "unauthorized":
            return Tr.srI18nd(root.domain, "API key rejected: check it in sunreactorctl tui");
        case "rate_limited":
            return Tr.srI18nd(root.domain, "Request quota used up: retrying later");
        case "network_error":
            return Tr.srI18nd(root.domain, "Offline: check your internet connection");
        default:
            return Tr.srI18nd(root.domain, "No reading yet");
        }
    }

    /*! Progressively shorter phrases describing what the weather does right now.
        Pass `includeStale = false` on skins that already show stale in a status badge. */
    function effectForms(client, includeStale) {
        if (!client.hasWeatherReading) {
            switch (client.weatherState) {
            case "no_api_key":
                return [Tr.srI18nd(root.domain, "No API key: add one in sunreactorctl tui"), Tr.srI18nd(root.domain, "No API key")];
            case "loading":
                return [Tr.srI18nd(root.domain, "Looking up the current conditions…"),
                        Tr.srI18nd(root.domain, "Looking up conditions…"),
                        Tr.srI18nd(root.domain, "Looking up…")];
            case "unauthorized":
                return [Tr.srI18nd(root.domain, "API key rejected: check it in sunreactorctl tui"),
                        Tr.srI18nd(root.domain, "API key rejected")];
            case "rate_limited":
                return [Tr.srI18nd(root.domain, "Request quota used up: retrying later"),
                        Tr.srI18nd(root.domain, "Rate limited")];
            case "network_error":
                return [Tr.srI18nd(root.domain, "Offline: check your internet connection"),
                        Tr.srI18nd(root.domain, "Provider unreachable")];
            default:
                return [Tr.srI18nd(root.domain, "No reading yet")];
            }
        }
        if (includeStale !== false && client.weatherStale) {
            return [Tr.srI18nd(root.domain, "Last reading is out of date"),
                    Tr.srI18nd(root.domain, "Reading out of date")];
        }
        const change = Math.round((1.0 - client.weatherMultiplier) * 100);
        if (change >= 2) {
            return [Tr.srI18ndc(root.domain, "Placeholder is a percentage", "Dimming displays by %1%", change),
                    Tr.srI18ndc(root.domain, "Placeholder is a percentage", "Dimming by %1%", change),
                    Tr.srI18ndc(root.domain, "Placeholder is a percentage", "Dim %1%", change)];
        }
        if (change <= -2) {
            return [Tr.srI18ndc(root.domain, "Placeholder is a percentage", "Brightening displays by %1%", -change),
                    Tr.srI18ndc(root.domain, "Placeholder is a percentage", "Brightening by %1%", -change),
                    Tr.srI18ndc(root.domain, "Placeholder is a percentage", "Brighter %1%", -change)];
        }
        return [Tr.srI18nd(root.domain, "Not changing brightness right now"), Tr.srI18nd(root.domain, "No change")];
    }

    /*! What the weather does to the brightness right now, or why it cannot say. */
    function effect(client, includeStale) {
        return effectForms(client, includeStale)[0];
    }

    /*! Secondary weather readings formatted as [{ k, v }] pairs in "full", "compact", or "caps" label mode. */
    function detailsList(details, mode) {
        return detailsListInUnit(details, mode, false);
    }

    /*! Secondary weather readings in Celsius (`isFahrenheit = false`) or Fahrenheit (`true`). */
    function detailsListInUnit(details, mode, isFahrenheit) {
        const d = details || ({});
        const out = [];
        const isCaps = mode === "caps";
        const isCompact = mode === "compact";
        if (d.feelsLikeC !== undefined) {
            const k = isCaps ? Tr.srI18ndc(root.domain, "Short legend: apparent temperature", "FEELS")
                : (isCompact ? Tr.srI18ndc(root.domain, "Short legend: apparent temperature", "Feels")
                             : Tr.srI18ndc(root.domain, "Weather details: apparent temperature", "Feels like"));
            out.push({ k: k, v: Tr.srI18ndc(root.domain, "Temperature in degrees, compact", "%1°", Format.tempRounded(d.feelsLikeC, isFahrenheit)) });
        }
        if (d.humidityPercent !== undefined) {
            const k = isCaps ? Tr.srI18ndc(root.domain, "Short legend: relative humidity", "RH")
                : (isCompact ? Tr.srI18ndc(root.domain, "Short legend: relative humidity", "RH")
                             : Tr.srI18ndc(root.domain, "Weather details: relative humidity", "Humidity"));
            out.push({ k: k, v: Tr.srI18ndc(root.domain, "Percentage", "%1%", Math.round(d.humidityPercent)) });
        }
        if (d.windSpeedMps !== undefined) {
            const k = isCaps ? Tr.srI18ndc(root.domain, "Short legend: wind speed", "WIND")
                : (isCompact ? Tr.srI18ndc(root.domain, "Short legend: wind speed", "Wind")
                             : Tr.srI18ndc(root.domain, "Weather details: wind speed", "Wind"));
            out.push({ k: k, v: Tr.srI18ndc(root.domain, "Wind speed in metres per second", "%1 m/s", Format.number(d.windSpeedMps, 1)) });
        }
        if (d.airQualityIndex !== undefined) {
            const k = isCaps ? Tr.srI18ndc(root.domain, "Short legend: US EPA air quality index", "AQI")
                : (isCompact ? Tr.srI18ndc(root.domain, "Short legend: US EPA air quality index", "AQI")
                             : Tr.srI18ndc(root.domain, "Weather details: US EPA air quality index", "Air quality"));
            out.push({ k: k, v: String(Math.round(d.airQualityIndex)) });
        }
        return out;
    }

    function temperatureLabel(celsius, isFahrenheit) {
        const value = Format.tempRounded(celsius, isFahrenheit);
        return isFahrenheit
            ? Tr.srI18ndc(root.domain, "Temperature in degrees Fahrenheit", "%1 °F", value)
            : Tr.srI18ndc(root.domain, "Temperature in degrees Celsius", "%1 °C", value);
    }

    /*! "21 °C · Partly cloudy", or whichever half of it is known. */
    function summary(client) {
        const condition = conditionLabel(client.weatherCondition);
        if (!client.hasTemperature) {
            return condition;
        }
        const temperature = temperatureLabel(client.temperatureC, client.isFahrenheit === true);
        return condition.length > 0
            ? Tr.srI18ndc(root.domain, "Temperature, then sky condition", "%1 · %2", temperature, condition)
            : temperature;
    }
}
