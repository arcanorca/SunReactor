.pragma library
.import "../../Clock.js" as Clock

/*
 * Compact, locale-aware readouts for the pixel skins, where every glyph costs
 * six art pixels: "14:30" or "2:30PM" (no space before the meridiem), and the
 * pieces separately for seven-segment clocks that show the meridiem as an
 * indicator next to the digits.
 */

function twelveHour() {
    return Clock.twelveHour();
}

/*! {hm: "2:30", meridiem: "PM"} or {hm: "14:30", meridiem: ""}; empty if unknown. */
function timeParts(epochSeconds) {
    const p = Clock.parts(epochSeconds);
    if (p.hour === "") {
        return { hm: "", meridiem: "" };
    }
    // Every column costs pixels: 12-hour times are not padded, 24-hour ones always.
    return twelveHour() ? { hm: Number(p.hour) + ":" + p.minute, meridiem: p.period }
                        : { hm: p.hour.padStart(2, "0") + ":" + p.minute, meridiem: "" };
}

/*! "14:30" / "2:30PM". */
function time(epochSeconds) {
    const p = timeParts(epochSeconds);
    return p.hm + p.meridiem;
}

/*! Hour label for an axis: "06" / "6A"; h is 0..24. */
function hour(h) {
    if (twelveHour()) {
        const hh = h % 24;
        if (hh === 0) {
            return "12A";
        }
        if (hh === 12) {
            return "12P";
        }
        return (hh % 12) + (hh < 12 ? "A" : "P");
    }
    return String(h).padStart(2, "0");
}

/*! A forecast column's head: the hour alone on the hour, else the time. */
function shortTime(epochSeconds) {
    const date = new Date(epochSeconds * 1000);
    if (date.getMinutes() !== 0) {
        return time(epochSeconds);
    }
    return twelveHour() ? timeParts(epochSeconds).hm.split(":")[0] + (date.getHours() < 12 ? "AM" : "PM")
                        : hour(date.getHours());
}
