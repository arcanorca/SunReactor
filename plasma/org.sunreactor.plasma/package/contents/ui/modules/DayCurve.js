.pragma library

/*
 * Day-curve and display lookups shared by every module and skin (client.dayCurve
 * shape: { monitors: [{ monitorId, minPct, maxPct, samples: [{ t, pct,
 * pctNoWeather }], milestones: [...] }], sun: {...} }). Pure functions of their
 * arguments, so a binding that calls one tracks what it passes in.
 */

/*! Linear interpolation of a sample field at time t; -1 outside the samples. */
function valueAt(samples, t, field) {
    if (!samples || samples.length === 0 || t < samples[0].t || t > samples[samples.length - 1].t) {
        return -1;
    }
    for (var i = 1; i < samples.length; ++i) {
        var b = samples[i];
        if (b.t >= t) {
            var a = samples[i - 1];
            var f = b.t === a.t ? 0 : (t - a.t) / (b.t - a.t);
            return a[field] + (b[field] - a[field]) * f;
        }
    }
    return samples[samples.length - 1][field];
}

/*! The curve entry for a display id, or null. */
function curveFor(dayCurve, monitorId) {
    if (!dayCurve || !dayCurve.monitors) {
        return null;
    }
    for (var i = 0; i < dayCurve.monitors.length; ++i) {
        if (dayCurve.monitors[i].monitorId === monitorId) {
            return dayCurve.monitors[i];
        }
    }
    return null;
}

/*! Where the automatic curve of a display is at time t; -1 when unknown. */
function targetAt(dayCurve, monitorId, t) {
    var curve = curveFor(dayCurve, monitorId);
    return curve ? valueAt(curve.samples, t, "pct") : -1;
}

/*! The brightness the daemon applied to a display (client.monitors entry's
    appliedPercent), or -1 when it is not listed. */
function appliedFor(monitors, logicalId) {
    for (var i = 0; i < monitors.length; ++i) {
        if (monitors[i].logicalId === logicalId) {
            return monitors[i].appliedPercent;
        }
    }
    return -1;
}

/*! Short caps channel name: "len-p24h-20" -> "LEN". An id is not a word of the
    interface's language: Turkish rules would make "mi" "Mİ". `all` lists every
    display that is named beside it (day-curve or monitor entries): while another
    one would get the same short name, the whole id is the name. */
function shortName(id, all) {
    var head = function (value) {
        var text = String(value);
        return (text.split(/[-_ .]/)[0] || text).slice(0, 4).toUpperCase();
    };
    var mine = head(id);
    for (var i = 0; all && i < all.length; ++i) {
        var other = all[i].monitorId || all[i].logicalId;
        if (other !== String(id) && head(other) === mine) {
            return String(id);
        }
    }
    return mine;
}
