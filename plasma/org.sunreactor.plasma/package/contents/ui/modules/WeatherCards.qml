/*
 * The Weather module of the two card skins (wii, xbox360) without its drawing:
 * whether it shows, what the weather does to the displays and why there is no
 * reading, the condition line and the secondary readings. The skins only draw it.
 */

pragma ComponentBehavior: Bound

import "../Translate.js" as Tr
import QtQuick
import org.sunreactor.plasma

import "../components"
import "../Format.js" as Format

QtObject {
    id: root

    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property string domain: settings.domain
    readonly property bool available: (client.isConnected || client.statusStale) && client.weatherEnabled

    readonly property int change: Math.round((1.0 - client.weatherMultiplier) * 100)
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
    /*! The condition and its effect, or why there is no reading. */
    readonly property string conditionLine: {
        if (!client.hasWeatherReading) {
            return words.stateNote(client.weatherState);
        }
        const condition = words.conditionLabel(client.weatherCondition) || Tr.srI18nd(domain, "No weather reading");
        return effectText.length > 0 ? condition + " · " + effectText : condition;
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
                       v: Tr.srI18ndc(domain, "Wind speed in metres per second", "%1 m/s", Format.number(d.windSpeedMps, 1)) });
        }
        if (d.airQualityIndex !== undefined) {
            out.push({ k: Tr.srI18ndc(domain, "Short legend: US EPA air quality index", "Air"),
                       v: String(Math.round(d.airQualityIndex)) });
        }
        return out;
    }

    readonly property WeatherText words: WeatherText {}
}
