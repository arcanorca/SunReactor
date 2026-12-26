.import "Translate.js" as Tr
// Not a .pragma library: percent() translates, which needs the importing
// component's context.

/// Clock time in the user's locale and hour convention; empty when unknown.
/*!
 * A number (or a placeholder such as "--") with its percent sign, in the form
 * of the widget's language: 39%, 39 %, %39.
 */
function percent(value) {
    return Tr.srI18ndc("plasma_applet_org.sunreactor.plasma", "Percentage", "%1%",
                  typeof value === "number" ? Math.round(value) : value);
}

/*! A percentage as a bare number, or `unknown` while there is none (-1). */
function pctText(percent, unknown) {
    return percent >= 0 ? String(Math.round(percent)) : unknown;
}

function timeText(epochSeconds) {
    if (!epochSeconds || epochSeconds <= 0) {
        return "";
    }
    return Qt.formatTime(new Date(epochSeconds * 1000));
}

/// The same clock time in 24 hours ("15:00"), five characters, for narrow columns.
function timeShortText(epochSeconds) {
    if (!epochSeconds || epochSeconds <= 0) {
        return "";
    }
    return Qt.formatTime(new Date(epochSeconds * 1000), "HH:mm");
}

/// A measured number with `decimals` places, as the locale writes it (3,4).
function number(value, decimals) {
    return Number(value).toLocaleString(Qt.locale(), "f", decimals);
}

/// Convert a temperature in Celsius to the daemon's active unit.
function tempValue(celsius, isFahrenheit) {
    return isFahrenheit ? (celsius * 9.0 / 5.0 + 32.0) : celsius;
}

/// Rounded integer temperature in the active unit.
function tempRounded(celsius, isFahrenheit) {
    return Math.round(tempValue(celsius, isFahrenheit));
}

/// A number with its unit, or a range, that stays whole inside right-to-left
/// text (the right-to-left catalogs hold the same isolates).
function isolate(text) {
    return Qt.locale().textDirection === Qt.RightToLeft ? "\u2066" + text + "\u2069" : text;
}

/// Unit suffix for the active temperature unit.
function tempUnit(isFahrenheit) {
    return isFahrenheit ? "°F" : "°C";
}

/// Formatted temperature string (e.g. "15°C" or "59°F").
function tempText(celsius, isFahrenheit, decimals) {
    const v = tempValue(celsius, isFahrenheit);
    const n = decimals > 0 ? number(v, decimals) : String(Math.round(v));
    return isolate(n + tempUnit(isFahrenheit));
}

/*!
 * For a tooltip, whose text format cannot be set: daemon, theme and network text
 * must not be read as markup.
 */
function literal(text) {
    return "<qt>" + String(text).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;")
        .replace(/\n/g, "<br>") + "</qt>";
}
