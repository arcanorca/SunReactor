.pragma library

/*
 * What the Displays modules and skins read from a client.monitors entry. The
 * daemon judges the display (`state`, `drivable`); these only choose words and
 * keep the rows' open drawers. Pure functions of their arguments, so a binding
 * that calls one tracks what it passes in.
 */

/*! True when the range/limits drawer for logicalId is expanded in expandedMap. */
function isExpanded(expandedMap, logicalId) {
    return expandedMap !== undefined && expandedMap !== null
        && expandedMap[String(logicalId)] === true;
}

/*! Returns a copy of expandedMap with logicalId's expanded state flipped. */
function toggleExpanded(expandedMap, logicalId) {
    var next = {};
    if (expandedMap) {
        for (var key in expandedMap) {
            if (expandedMap[key] === true) {
                next[key] = true;
            }
        }
    }
    var target = String(logicalId);
    next[target] = !isExpanded(expandedMap, target);
    return next;
}

/*! Remaining seconds of an active external brightness hold, or 0. */
function externalHoldSeconds(monitor) {
    if (!monitor || !monitor.externalHold) {
        return 0;
    }
    var rem = Number(monitor.externalHold.remainingS);
    return rem > 0 ? rem : 0;
}

/*! True while the daemon is holding automatic writes due to an external change. */
function hasExternalHold(monitor) {
    return externalHoldSeconds(monitor) > 0;
}

/*! True while live or stale cached daemon status is available to display. */
function hasStatus(client) {
    return client !== null && client !== undefined
        && (client.isConnected === true || client.statusStale === true);
}

/*! True while live or stale cached monitor rows are available to display. */
function hasDisplayData(client) {
    return hasStatus(client) && client.monitors !== undefined
        && client.monitors !== null && client.monitors.length > 0;
}

/*! True when both minPct and maxPct are reported (non-negative). */
function hasValidLimits(monitor) {
    return monitor !== null && monitor !== undefined
        && monitor.minPct !== undefined && monitor.maxPct !== undefined
        && Number(monitor.minPct) >= 0 && Number(monitor.maxPct) >= 0;
}

/*! Why the display cannot be driven, else the contested or deferred notice, else
    what the daemon says about its brightness path, or "". `words` is the
    ModuleSettings that says it. */
function monitorNotice(monitor, words) {
    if (!monitor) {
        return "";
    }
    if (monitor.problemText) {
        return words.problemText(monitor.problemCode || "", monitor.problemText);
    }
    if (monitor.state === "contested") {
        return words.contestedNotice;
    }
    if (monitor.state === "deferred") {
        return words.deferredNotice;
    }
    return words.pathNoteText(monitor.pathNote || "");
}

/*! Short badge tag for compact or slotless skins (problem, "Paused", "Queued",
    "Not synced"), or "". A path note never hides a manual or external value. */
function monitorTag(monitor, words) {
    if (!monitor) {
        return "";
    }
    if (monitor.problemCode) {
        return words.problemTag(monitor.problemCode);
    }
    if (monitor.state === "contested") {
        return words.pausedTag;
    }
    if (monitor.state === "deferred") {
        return words.queuedTag;
    }
    if (monitor.pathNote && monitor.hasOverride !== true && !hasExternalHold(monitor)) {
        return words.notSyncedTag;
    }
    return "";
}
