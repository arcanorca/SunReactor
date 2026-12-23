/*
 * The day curve without its drawing: which display is plotted, the span of the
 * day, what the curve says now and at the time under the pointer. Skins map
 * `fraction()` and a percentage onto their own plot. Unknown values are -1.
 */

pragma ComponentBehavior: Bound

import QtQuick
import org.sunreactor.plasma

import "DayCurve.js" as DayCurve

QtObject {
    id: root

    required property SunReactorClient client
    /*! Index into `curves`; outside them (with more than one) means "All". */
    property int selected: 0
    /*! The time under the pointer, or -1. */
    property real scrubTime: -1

    readonly property var curve: client.dayCurve
    readonly property var curves: curve && curve.monitors ? curve.monitors : []
    readonly property bool available: (client.isConnected || client.statusStale) && curves.length > 0
        && curves[0].samples.length > 1
    readonly property bool showAll: curves.length > 1 && (selected < 0 || selected >= curves.length)
    readonly property var current: curves.length > 0
        ? curves[Math.max(0, Math.min(selected, curves.length - 1))] : null
    readonly property var samples: current && current.samples ? current.samples : []

    readonly property real t0: available ? curves[0].samples[0].t : 0
    readonly property real t1: available ? curves[0].samples[curves[0].samples.length - 1].t : 1
    // From the curve itself, not from t0/t1: while those update one after the
    // other (t1 new, t0 still 0) their difference is ~497 000 h, which made the
    // tick scales instantiate that many items.
    readonly property real hours: available
        ? Math.max(1, Math.min(48, Math.round((curves[0].samples[curves[0].samples.length - 1].t
                                               - curves[0].samples[0].t) / 3600)))
        : 1
    readonly property var sun: available && curve.sun ? curve.sun : ({})

    readonly property real now: client.nowEpochS
    readonly property bool nowInDay: available && now >= t0 && now <= t1
    readonly property real targetNow: valueAt(now, "pct")
    readonly property int appliedNow: current ? DayCurve.appliedFor(client.monitors, current.monitorId) : -1

    readonly property bool scrubbing: scrubTime >= 0 && current !== null && !showAll
    /*! What the readouts describe: the time under the pointer, else now. */
    readonly property real readTime: scrubbing ? scrubTime : now
    readonly property real readTarget: valueAt(readTime, "pct")
    readonly property real readClear: valueAt(readTime, "pctNoWeather")
    /*! Percent the weather takes off at that time. */
    readonly property real readCost: readTarget >= 0 && readClear >= 0 ? readClear - readTarget : 0

    /*! The plotted display's curve at time t. */
    function valueAt(t: real, field: string): real {
        return DayCurve.valueAt(samples, t, field);
    }
    /*! The time at fraction f of the day. */
    function timeAt(f: real): real {
        return t0 + Math.max(0, Math.min(1, f)) * (t1 - t0);
    }
}
