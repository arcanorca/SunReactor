/*
 * One row of the Displays page without its drawing: a display, or "All
 * displays" (index -1). Unknown stays -1; the daemon decides what a request
 * means. Skins choose the words.
 */

pragma ComponentBehavior: Bound

import QtQuick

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

    readonly property int percent: master ? displays.client.globalPercent : _number("percent")
    readonly property int applied: _number("appliedPercent")
    /*! Where the automatic curve wants the display now, or -1. */
    readonly property real target: monitor
        ? DayCurve.targetAt(displays.client.dayCurve, logicalId, displays.client.nowEpochS) : -1
    readonly property int minPct: _number("minPct")
    readonly property int maxPct: _number("maxPct")
    readonly property bool hasLimits: monitor !== null && Monitors.hasValidLimits(monitor)
    readonly property bool limitsOpen: monitor !== null && Monitors.isExpanded(displays.expandedLimits, logicalId)

    readonly property bool off: monitor !== null && monitor.enabled !== true
    readonly property bool unavailable: monitor !== null && Monitors.unavailable(monitor)
    readonly property bool controllable: displays.client.isConnected && (master || (monitor !== null && !off && !unavailable))

    /*! Set by hand. */
    readonly property bool manual: master ? displays.client.isOverrideActive
                                          : monitor !== null && monitor.hasOverride === true
    /*! Changed outside SunReactor, which holds its own writes for a while. */
    readonly property bool held: monitor !== null && !manual && Monitors.hasExternalHold(monitor)
    readonly property string holdAge: held ? Monitors.externalHoldAge(Monitors.externalHoldSeconds(monitor)) : ""
    /*! Short tag for a problem, a contested or a deferred display, else "". */
    readonly property string tag: monitor
        ? Monitors.monitorTag(monitor, displays.settings.pausedTag, displays.settings.queuedTag) : ""
    /*! The sentence behind the tag, else "". */
    readonly property string notice: monitor
        ? Monitors.monitorNotice(monitor, displays.settings.contestedNotice, displays.settings.deferredNotice) : ""
    function _number(key) {
        return monitor !== null && monitor[key] !== undefined ? monitor[key] : -1;
    }

    function request(percent) {
        if (master) {
            displays.client.setGlobalOverride(percent, displays.settings.overrideMinutes);
        } else if (monitor !== null) {
            displays.client.setMonitorOverride(logicalId, percent, displays.settings.overrideMinutes);
        }
    }
    /*! Back to automatic: ends the hold on an outside change, or the override. */
    function clear() {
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
            displays.client.setMonitorLimits(logicalId, minPct, maxPct);
        }
    }
    function toggleLimits() {
        if (monitor !== null) {
            displays.toggleLimits(logicalId);
        }
    }
}
