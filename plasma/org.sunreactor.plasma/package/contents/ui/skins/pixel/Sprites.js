.pragma library

/*
 * The pixel atlases written by tools/generate_weather_icons.py: the frames (its
 * ATLAS_ORDER) and the colours of their pixel roles (its ROLES: none, outline,
 * cloud, second cloud, sun, ray, moon, water, snow, bolt, fog, unknown cloud).
 * Paths resolve against this file (contents/ui/skins/pixel/).
 */

var WEATHER = ["clear-day", "clear-night", "partly-cloudy-day", "partly-cloudy-night", "cloudy",
               "drizzle", "rain", "heavy-rain", "thunderstorm", "snow", "mist", "fog", "unknown"];

/*! `side`: the frames' art size, 16 or 24. */
function weatherAtlas(side) {
    return Qt.resolvedUrl("../../../icons/pixel/weather" + side + ".png");
}

function symbolAtlas() {
    return Qt.resolvedUrl("../../../icons/pixel/ui8.png");
}

function weatherFrame(name) {
    const i = WEATHER.indexOf(name);
    return i >= 0 ? i : WEATHER.indexOf("unknown");
}

/*! Frame of an 8 px symbol; the atlas holds the pause symbol alone. */
function symbol(name) {
    return 0;
}

/*! Daemon condition token -> weather frame, honouring night. */
function conditionFrame(condition, isNight) {
    switch (condition) {
    case "clear":
        return weatherFrame(isNight ? "clear-night" : "clear-day");
    case "partly_cloudy":
        return weatherFrame(isNight ? "partly-cloudy-night" : "partly-cloudy-day");
    case "cloudy":
        return weatherFrame("cloudy");
    case "drizzle":
        return weatherFrame("drizzle");
    case "rain":
        return weatherFrame("rain");
    case "heavy_rain":
        return weatherFrame("heavy-rain");
    case "thunderstorm":
        return weatherFrame("thunderstorm");
    case "snow":
        return weatherFrame("snow");
    case "mist":
    case "atmospheric":
        return weatherFrame("mist");
    case "fog":
        return weatherFrame("fog");
    default:
        return weatherFrame("unknown");
    }
}

/*! The Game Boy DMG (theme `handheld`): the one theme whose palette is a
    four-shade monochrome LCD ramp. Its weather art is drawn in those shades only. */
function isMonoRamp(theme) {
    return !!theme && theme.available === true && theme.themeId === "handheld"
        && (theme.shades || []).length === 4;
}

/*! The "pixel" weather icons of the themes that are not pixel themes: in colour,
    light bodies with a dark outline, so they stand on dark and light panels. */
var COLOUR = ["transparent", "#565d78", "#f4f6fb", "#aab4c6", "#ffc83d", "#f0a020",
              "#f3ebc4", "#4a9fe8", "#7fb4ee", "#f7b500", "#8b97aa", "#7e8798"];

/*! PixelSprite colours on the DMG's ramp `shades` (darkest first): dark lines,
    light bodies. */
function monoColors(name, shades) {
    const dark = shades[0], dim = shades[1], light = shades[2];
    return ["transparent", dark, light, dim, light, dark, light, dark, dark, dark, dim, dim];
}
