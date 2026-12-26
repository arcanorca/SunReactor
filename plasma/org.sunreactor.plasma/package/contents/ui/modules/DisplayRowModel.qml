/*
 * One row of the Displays page without its drawing: a display, or "All
 * displays" (index -1). Unknown stays -1; the daemon decides what a request
 * means. Skins choose the words.
 */

pragma ComponentBehavior: Bound

import "../Translate.js" as Tr
import QtQuick

import "../components"
import "../Format.js" as Format
import "DayCurve.js" as DayCurve
import "Monitors.js" as Monitors

QtObject {
    id: root

    required property DisplaysModel displays
    /*! Index into the displays' monitors, or -1 for every display at once. */
    required property int index

    readonly property bool master: index < 0
    /*! The daemon's entry; null for "All displays". */
    readonly property var monitor: master ? null : (displays.monitors[index] || null)
    readonly property string logicalId: monitor ? String(monitor.logicalId) : ""
    readonly property string name: master ? displays.settings.allDisplaysLabel : logicalId

    /*! What the user asked for, until the daemon reports something new. */
    readonly property int percent: askedPercent >= 0 ? askedPercent : reportedPercent
    readonly property int applied: _number("appliedPercent")

    // How every skin draws and says a brightness, known or not. A skin never
    // tests for -1 itself to print a value.
    readonly property bool known: percent >= 0
    /*! "39%", or "—". */
    readonly property string valueText: known ? Format.percent(percent) : "—"
    /*! "39", or "--", for drawings that set the figure apart from its sign. */
    readonly property string figure: known ? String(percent) : "--"
    /*! The display's name to a screen reader, saying so while its brightness is unknown. */
    readonly property string spokenName: known ? name : Tr.srI18ndc(displays.settings.domain,
        "Display name, while its brightness is not known", "%1, unknown brightness", name)
    /*! Where the automatic curve wants the display now, or -1. */
    readonly property real target: !monitor ? -1
        : monitor.targetPercent >= 0 ? monitor.targetPercent
        : DayCurve.targetAt(displays.client.dayCurve, logicalId, displays.client.nowEpochS)
    readonly property int minPct: askedMin >= 0 ? askedMin : reportedMin
    readonly property int maxPct: askedMax >= 0 ? askedMax : reportedMax
    readonly property bool hasLimits: monitor !== null && Monitors.hasValidLimits(monitor)
    readonly property bool limitsOpen: monitor !== null && Monitors.isExpanded(displays.expandedLimits, logicalId)

    readonly property bool off: monitor !== null && monitor.state === "off"
    readonly property bool unavailable: monitor !== null && monitor.state === "unavailable"
    /*! Off or not answering yet: said calmly, not as a warning. */
    readonly property bool waiting: monitor !== null && monitor.state === "waiting"
    readonly property bool controllable: displays.client.isConnected && (master || (monitor !== null && monitor.drivable === true))

    /*! Set by hand. */
    readonly property bool manual: master ? displays.client.isOverrideActive
                                          : monitor !== null && monitor.hasOverride === true
    /*! When the value set by hand ends, epoch seconds; 0 for no end. */
    readonly property real overrideUntil: !manual ? 0
        : master ? displays.client.overrideUntilEpochS : Math.max(0, _number("overrideUntilEpochS"))
    /*! Changed outside SunReactor, which holds its own writes for a while. */
    readonly property bool held: monitor !== null && !manual && Monitors.hasExternalHold(monitor)
    readonly property string holdAge: held ? displays.settings.holdAge(Monitors.externalHoldSeconds(monitor)) : ""
    /*! Short tag for a problem, a contested or a deferred display, else "". */
    readonly property string tag: monitor ? Monitors.monitorTag(monitor, displays.settings) : ""
    /*! The sentence behind the tag, else "". */
    readonly property string notice: monitor ? Monitors.monitorNotice(monitor, displays.settings) : ""
    /*! Why the daemon cannot drive the display, else "". */
    readonly property string reason: monitor === null || off ? ""
        : (monitor.problemText ? notice : unavailable ? displays.settings.silentNotice : "")
    /*! The command that fixes `reason`, if there is one. */
    readonly property string fix: reason.length > 0 ? (monitor.problemFix || "") : ""

    // The daemon answers a request with a later status. Until that brings a
    // new value the user's own stays, so a released handle does not jump back.
    readonly property int reportedPercent: master ? displays.client.globalPercent : _number("percent")
    readonly property int reportedMin: _number("minPct")
    readonly property int reportedMax: _number("maxPct")
    property int askedPercent: -1
    property int askedMin: -1
    property int askedMax: -1
    onReportedPercentChanged: if (!percentWrite.pending) {
        askedPercent = -1;
    }
    onReportedMinChanged: if (!limitsWrite.pending) {
        askedMin = -1;
    }
    onReportedMaxChanged: if (!limitsWrite.pending) {
        askedMax = -1;
    }
    onLogicalIdChanged: _forget()

    // It may also keep its value, or refuse: then the daemon's is shown again.
    readonly property Timer patience: Timer {
        interval: 5000
        // While the client still tries to deliver it, the value stays.
        onTriggered: root.displays.client.retrying ? restart() : root._forget()
    }
    readonly property Connections refusal: Connections {
        target: root.displays.client
        function onErrorOccurred() {
            root._forget();
        }
    }
    function _forget() {
        percentWrite.reset();
        limitsWrite.reset();
        askedPercent = askedMin = askedMax = -1;
    }

    // Writes for a skin that draws its own bar: at most one per quarter second
    // while it moves (drag, or nudge for a key), and the last one on release.
    readonly property CommitThrottle percentWrite: CommitThrottle {
        reportedValue: root.reportedPercent
        onCommitted: v => root.request(v)
    }
    /*! Both limits as one number, so they share one throttle. */
    readonly property CommitThrottle limitsWrite: CommitThrottle {
        reportedValue: root.reportedMin >= 0 && root.reportedMax >= 0 ? root.reportedMin * 101 + root.reportedMax : -1
        onCommitted: v => root.setLimits(Math.floor(v / 101), v % 101)
    }
    function _ask(percent) {
        askedPercent = Math.max(0, Math.min(100, Math.round(percent)));
        patience.restart();
        return askedPercent;
    }
    function _askLimits(minPct, maxPct) {
        askedMin = Math.max(0, Math.min(100, Math.round(minPct)));
        askedMax = Math.max(askedMin, Math.min(100, Math.round(maxPct)));
        patience.restart();
        return askedMin * 101 + askedMax;
    }
    function drag(percent) {
        percentWrite.schedule(_ask(percent));
    }
    function nudge(percent) {
        percentWrite.nudge(_ask(percent));
    }
    function dragLimits(minPct, maxPct) {
        limitsWrite.schedule(_askLimits(minPct, maxPct));
    }
    function nudgeLimits(minPct, maxPct) {
        limitsWrite.nudge(_askLimits(minPct, maxPct));
    }
    function release() {
        percentWrite.release();
        limitsWrite.release();
    }
    /*! One limit moved: it stops at the other. */
    function setMin(percent) {
        setLimits(Math.min(percent, maxPct), maxPct);
    }
    function setMax(percent) {
        setLimits(minPct, Math.max(percent, minPct));
    }
    function nudgeMin(percent) {
        nudgeLimits(Math.min(percent, maxPct), maxPct);
    }
    function nudgeMax(percent) {
        nudgeLimits(minPct, Math.max(percent, minPct));
    }

    /*! The state in a word, "" while it simply follows the curve; the short form
        is for narrow drawings. One vocabulary for every skin. */
    readonly property string stateText: {
        const domain = displays.settings.domain;
        if (off) {
            return Tr.srI18ndc(domain, "Display state: excluded from automation", "Off");
        }
        if (unavailable) {
            return Tr.srI18ndc(domain, "Display state: not answering", "Unavailable");
        }
        if (tag.length > 0) {
            return tag;
        }
        if (manual) {
            return Tr.srI18ndc(domain, "Display state: set by hand", "Manual");
        }
        return held ? Tr.srI18ndc(domain, "Display state: changed outside SunReactor", "Held · %1", holdAge) : "";
    }
    readonly property string stateShort: {
        const domain = displays.settings.domain;
        if (off) {
            return Tr.srI18ndc(domain, "Display state, short: excluded from automation", "Off");
        }
        if (unavailable) {
            return Tr.srI18ndc(domain, "Display state, short: not answering", "N/A");
        }
        if (tag.length > 0) {
            return tag;
        }
        if (manual) {
            return Tr.srI18ndc(domain, "Display state, short: set by hand", "Man");
        }
        return held ? Tr.srI18ndc(domain, "Display state, short: changed outside SunReactor", "Held") : "";
    }

    /*! The line under a row in the card skins (wii, xbox360): a notice, where the
        curve is, what was last written when it differs, or that nothing was read. */
    function curveLegend(): string {
        const domain = displays.settings.domain;
        const parts = [];
        if (notice.length > 0 && reason.length === 0) {
            parts.push(notice);
        }
        if (target >= 0) {
            parts.push(Tr.srI18ndc(domain, "Strip legend: where the automatic curve is now", "Target %1", Math.round(target)));
        }
        if (applied >= 0 && applied !== Math.round(percent)) {
            parts.push(Tr.srI18ndc(domain, "Strip legend: what the daemon last wrote", "Applied %1", applied));
        }
        if (!known) {
            parts.push(Tr.srI18ndc(domain, "Strip legend: the display has not reported a value", "No reading"));
        }
        return parts.join(" · ");
    }

    function _number(key) {
        return monitor !== null && monitor[key] !== undefined ? monitor[key] : -1;
    }

    function request(percent) {
        askedPercent = percent;
        patience.restart();
        if (master) {
            displays.client.setGlobalOverride(percent, displays.settings.overrideMinutes);
        } else if (monitor !== null) {
            displays.client.setMonitorOverride(logicalId, percent, displays.settings.overrideMinutes);
        }
    }
    /*! Back to automatic: ends the hold on an outside change, or the override. */
    function clear() {
        _forget();
        if (master) {
            displays.client.clearAllOverrides();
        } else if (held) {
            displays.client.clearExternalHold(logicalId);
        } else if (monitor !== null) {
            displays.client.clearMonitorOverride(logicalId);
        }
    }
    function setLimits(minPct, maxPct) {
        if (monitor !== null) {
            askedMin = minPct;
            askedMax = maxPct;
            patience.restart();
            displays.client.setMonitorLimits(logicalId, minPct, maxPct);
        }
    }
    function toggleLimits() {
        if (monitor !== null) {
            displays.toggleLimits(logicalId);
        }
    }
}
