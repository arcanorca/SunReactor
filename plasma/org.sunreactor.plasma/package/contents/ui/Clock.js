.pragma library

/*
 * A time of day in parts, taken from the epoch and the locale, never from a
 * formatted string: a locale writes its own digits and puts the day period
 * before or after the numbers. Digits here are ASCII, which segment and sprite
 * clocks draw.
 */

// Locale.ShortFormat == 1; the enum is not reachable from a library script.
// Quoted words in a format are text, not fields.
function fields() {
    return Qt.locale().timeFormat(1).split("'").filter((part, i) => i % 2 === 0).join("");
}

function twelveHour() {
    return fields().toLowerCase().indexOf("a") >= 0;
}

/*! Whether the locale writes the day period first ("오전 7:13"). */
function periodFirst() {
    const f = fields().toLowerCase();
    return twelveHour() && f.indexOf("a") < f.indexOf("h");
}

/*!
 * { hour: "7", minute: "05", digits: "7:05", period: "PM" or "", periodFirst }.
 * The hour is padded where the locale pads it. An unknown time has empty parts
 * and the digits "--:--".
 */
function parts(epochSeconds) {
    if (!epochSeconds || epochSeconds <= 0) {
        return { hour: "", minute: "", digits: "--:--", period: "", periodFirst: false };
    }
    const date = new Date(epochSeconds * 1000);
    const twelve = twelveHour();
    const h = date.getHours();
    let hour = String(twelve ? (h + 11) % 12 + 1 : h);
    if (fields().toLowerCase().indexOf("hh") >= 0) {
        hour = hour.padStart(2, "0");
    }
    const minute = String(date.getMinutes()).padStart(2, "0");
    return {
        hour: hour,
        minute: minute,
        digits: hour + ":" + minute,
        period: !twelve ? "" : (h < 12 ? Qt.locale().amText : Qt.locale().pmText),
        periodFirst: periodFirst()
    };
}
