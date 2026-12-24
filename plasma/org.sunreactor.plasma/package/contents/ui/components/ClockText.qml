/*
 * A time of day that always fits `room`. A locale with a long day period
 * ("π.μ.") needs more than "PM": the time is shown whole where it fits, else
 * with the period on its own line, else in 24 hours. Widths are measured apart
 * from the item, so a layout that sizes itself from this cannot loop.
 */

pragma ComponentBehavior: Bound

import QtQuick

import "../Clock.js" as Clock
import "../Format.js" as Format

Text {
    id: root

    required property real epochS
    /*! Width there is for the time, not derived from this item. 0: unbounded. */
    property real room: 0
    /*! Whether there is height for a second line. */
    property bool stackable: true
    property bool caps: false
    /*! 24 hours although this one would fit: a neighbour in the same row does not. */
    property bool terse: false

    readonly property var parts: Clock.parts(epochS)
    readonly property string full: cased(Format.timeText(epochS))
    readonly property string stacked: cased(parts.periodFirst ? parts.period + "\n" + parts.digits
                                                              : parts.digits + "\n" + parts.period)
    readonly property string form: room <= 0 || metrics.advanceWidth(full) <= room ? "full"
        : (stackable && parts.period.length > 0
           && Math.max(...stacked.split("\n").map(line => metrics.advanceWidth(line))) <= room
           ? "stacked" : "compact")

    function cased(s) {
        return caps ? s.toLocaleUpperCase() : s;
    }

    text: terse || form === "compact" ? Format.timeShortText(epochS) : (form === "stacked" ? stacked : full)
    textFormat: Text.PlainText
    Accessible.name: full

    FontMetrics {
        id: metrics

        font: root.font
    }
}
