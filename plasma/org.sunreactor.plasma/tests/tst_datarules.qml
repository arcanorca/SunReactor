/*
 * The data rules the modules and skins share (qmltestrunner, offscreen): the
 * day-curve lookups (modules/DayCurve.js), what a display's state means for its
 * controls (modules/Monitors.js), and the terminal family's Displays control
 * (skins/terminal/DisplaysControl.qml: cursor, pending values, keys). The client
 * is an offline SunReactorClient; nothing reaches a daemon.
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtTest
import org.sunreactor.plasma

import "../package/contents/ui/modules"
import "../package/contents/ui/modules/DayCurve.js" as DayCurve
import "../package/contents/ui/modules/Monitors.js" as Monitors
import "../package/contents/ui/Format.js" as Format
import "../package/contents/ui/skins/terminal"
import "../package/contents/ui/skins/nds/NdsStatusRules.js" as NdsStatus
import "../package/contents/ui/skins/hackergreen/Hg.js" as Hg
import "../package/contents/ui/components/weathericons"
import "../package/contents/ui/engine"

Item {
    id: stage

    width: 200
    height: 200

    readonly property var samples: [
        { t: 100, pct: 10, pctNoWeather: 20 },
        { t: 200, pct: 50, pctNoWeather: 60 },
        { t: 300, pct: 30, pctNoWeather: 30 },
    ]
    readonly property var dayCurve: ({
        monitors: [
            { monitorId: "mi-monitor", samples: stage.samples },
            { monitorId: "len-p24h-20", samples: [{ t: 0, pct: 5, pctNoWeather: 5 }] },
        ],
    })
    readonly property var monitors: [
        { logicalId: "mi-monitor", enabled: true, unreachable: false, topology: "present", percent: 40, minPct: 1, maxPct: 50 },
        { logicalId: "len-p24h-20", enabled: true, unreachable: false, topology: "present", percent: 60, minPct: 5, maxPct: 60 },
    ]

    SunReactorClient {
        id: client

        socketPath: "/nonexistent/sunreactor-datarules-test.sock"
        pollingEnabled: false
    }

    ModuleSettings {
        id: settings
    }

    Item {
        id: scope

        focus: true
        activeFocusOnTab: true
    }

    // What DisplaysControl needs of the models: the rows' values and requests.
    component Row: QtObject {
        property bool controllable: true
        property bool hasLimits: false
        property bool limitsOpen: false
        property int percent: -1
        property int minPct: -1
        property int maxPct: -1
        property string logicalId
        function nudge(v) { percent = Math.max(0, Math.min(100, v)); }
        function nudgeLimits(lo, hi) { minPct = lo; maxPct = hi; }
        function toggleLimits() {
            limitsOpen = !limitsOpen;
            fakeDisplays.expandedLimits = Monitors.toggleExpanded(fakeDisplays.expandedLimits, logicalId);
        }
        function clear() {}
    }
    Row { id: allRow }
    Row { id: firstRow; hasLimits: true }
    Row { id: secondRow; hasLimits: true }
    QtObject {
        id: fakeDisplays
        property var monitors: stage.monitors
        property var expandedLimits: ({})
    }

    DisplaysControl {
        id: control

        displays: fakeDisplays
        rowFor: mon => mon < 0 ? allRow : [firstRow, secondRow][mon]
        scope: scope
        showAll: true
        jumpKeys: true
    }

    TestCase {
        name: "DayCurve"

        function test_valueAt() {
            compare(DayCurve.valueAt(stage.samples, 100, "pct"), 10, "first sample");
            compare(DayCurve.valueAt(stage.samples, 150, "pct"), 30, "midway between two samples");
            compare(DayCurve.valueAt(stage.samples, 250, "pctNoWeather"), 45, "another field, interpolated");
            compare(DayCurve.valueAt(stage.samples, 300, "pct"), 30, "last sample");
            compare(DayCurve.valueAt(stage.samples, 99, "pct"), -1, "before the day");
            compare(DayCurve.valueAt(stage.samples, 301, "pct"), -1, "after the day");
            compare(DayCurve.valueAt([], 100, "pct"), -1, "no samples");
            compare(DayCurve.valueAt(null, 100, "pct"), -1, "no list");
        }

        function test_curveFor_and_targetAt() {
            compare(DayCurve.curveFor(stage.dayCurve, "mi-monitor").monitorId, "mi-monitor");
            compare(DayCurve.curveFor(stage.dayCurve, "nope"), null);
            compare(DayCurve.curveFor(null, "mi-monitor"), null);
            compare(DayCurve.targetAt(stage.dayCurve, "mi-monitor", 150), 30);
            compare(DayCurve.targetAt(stage.dayCurve, "nope", 150), -1);
            compare(DayCurve.targetAt(stage.dayCurve, "len-p24h-20", 0), 5, "a single sample answers its own time");
        }

        function test_shortName_and_appliedFor() {
            compare(DayCurve.shortName("len-p24h-20"), "LEN");
            compare(DayCurve.shortName("mi-monitor"), "MI");
            compare(DayCurve.shortName("samsung_odyssey"), "SAMS");
            compare(DayCurve.shortName(""), "");
            const list = [{ logicalId: "a", appliedPercent: 33 }, { logicalId: "b", appliedPercent: -1 }];
            compare(DayCurve.appliedFor(list, "a"), 33);
            compare(DayCurve.appliedFor(list, "b"), -1);
            compare(DayCurve.appliedFor(list, "c"), -1, "not listed");
            compare(DayCurve.appliedFor([], "a"), -1);
        }

        function test_temperatureConversion() {
            compare(Format.tempValue(0, false), 0);
            compare(Format.tempValue(0, true), 32);
            compare(Format.tempRounded(15.2, false), 15);
            compare(Format.tempRounded(15.2, true), 59);
            compare(Format.tempUnit(false), "°C");
            compare(Format.tempUnit(true), "°F");
            compare(Format.tempText(15.2, false), "15°C");
            compare(Format.tempText(15.2, true), "59°F");
            compare(Format.tempText(15.2, true, 1), "59.4°F");
        }
    }

    TestCase {
        name: "Monitors"

        function test_unavailable_and_controllable() {
            verify(!Monitors.unavailable({ unreachable: false, topology: "present" }));
            verify(!Monitors.unavailable({ topology: "present" }), "unreachable missing counts as reachable");
            verify(Monitors.unavailable({ unreachable: true, topology: "present" }));
            verify(Monitors.unavailable({ unreachable: false, topology: "temporarily_unavailable" }));
            verify(Monitors.controllable({ enabled: true, unreachable: false, topology: "present" }));
            verify(!Monitors.controllable({ enabled: false, unreachable: false, topology: "present" }));
            verify(!Monitors.controllable({ enabled: true, unreachable: true, topology: "present" }));
            verify(!Monitors.controllable({ enabled: true, topology: "temporarily_unavailable" }));
        }
    }

    TestCase {
        name: "DisplaysControl"
        when: windowShown

        function init() {
            control.cursorIndex = 0;
            fakeDisplays.expandedLimits = ({});
            const rows = [allRow, firstRow, secondRow];
            for (let i = 0; i < rows.length; ++i) {
                const m = i > 0 ? stage.monitors[i - 1] : null;
                rows[i].logicalId = m ? m.logicalId : "";
                rows[i].limitsOpen = false;
                rows[i].percent = m ? m.percent : 45;
                rows[i].minPct = m ? m.minPct : -1;
                rows[i].maxPct = m ? m.maxPct : -1;
            }
        }

        function key(code, modifiers) {
            const event = { key: code, modifiers: modifiers || 0, accepted: false };
            control.handleKey(event);
            return event.accepted;
        }

        function test_targets_follow_the_open_ranges() {
            compare(control.targets.length, 3, "All displays and two displays");
            compare(control.targets[0].mon, -1);
            control.toggleRange(0);
            compare(control.targets.length, 5, "an open range adds its two boundary fields");
            compare(control.targets[2].field, "min");
            compare(control.targets[3].field, "max");
            control.toggleRange(0);
            compare(control.targets.length, 3);
        }

        function test_cursor_and_select() {
            verify(control.isCursor(-1, "value"));
            control.select(1, "value");
            compare(control.cursorIndex, 2);
            verify(control.isCursor(1, "value"));
            control.cursorIndex = 99;
            compare(control.cursor.mon, 1, "the cursor stays on the last control");
        }

        function test_down_and_up_move_the_cursor() {
            control.down();
            compare(control.cursorIndex, 1);
            control.down();
            compare(control.cursorIndex, 2);
            control.up();
            compare(control.cursorIndex, 1);
        }

        function test_arrows_step_and_shift_steps_ten() {
            control.select(0, "value");
            control.step({ modifiers: 0 }, 1);
            compare(firstRow.percent, 41);
            control.step({ modifiers: Qt.ShiftModifier }, -1);
            compare(firstRow.percent, 31);
            verify(key(Qt.Key_PageUp));
            compare(firstRow.percent, 41);
            verify(key(Qt.Key_PageDown));
            compare(firstRow.percent, 31);
        }

        function test_home_and_end_use_the_range_when_enabled() {
            control.select(0, "value");
            verify(key(Qt.Key_End));
            compare(firstRow.percent, 50, "the top of the display's range");
            verify(key(Qt.Key_Home));
            compare(firstRow.percent, 1, "the bottom of the display's range");
            control.jumpKeys = false;
            verify(!key(Qt.Key_Home), "not handled without jumpKeys");
            control.jumpKeys = true;
        }

        function test_range_fields_move_the_limits() {
            control.toggleRange(0);
            control.select(0, "min");
            control.step({ modifiers: 0 }, 1);
            compare(firstRow.minPct, 2);
            control.select(0, "max");
            control.step({ modifiers: 0 }, -1);
            compare(firstRow.maxPct, 49);
        }

        function test_enter_opens_and_escape_closes_the_range() {
            control.select(1, "value");
            verify(key(Qt.Key_Return));
            verify(secondRow.limitsOpen);
            control.select(1, "min");
            verify(key(Qt.Key_Escape));
            verify(!secondRow.limitsOpen);
            verify(control.isCursor(1, "value"), "the cursor returns to the value");
            verify(!key(Qt.Key_Escape), "Escape with nothing open is left to the popup");
        }

        function test_unknown_keys_are_not_accepted() {
            verify(!key(Qt.Key_X));
        }
    }

    Theme { id: iconTestTheme }

    TerminalIcon {
        id: termIconTest
        condition: "clear"
        night: false
        theme: iconTestTheme
        size: 32
    }

    TestCase {
        name: "WeatherIcons"

        readonly property var allTokens: [
            "clear", "night_clear", "partly_cloudy", "night_partly_cloudy",
            "cloudy", "drizzle", "rain", "heavy_rain", "thunderstorm",
            "snow", "mist", "fog", "atmospheric", "unknown"
        ]

        function test_hgArtUniformDimensions() {
            for (const key of allTokens) {
                verify(Hg.ART.hasOwnProperty(key), "Hg.ART has " + key);
                const rows = Hg.ART[key];
                compare(rows.length, 4, key + " has 4 rows");
                for (let i = 0; i < rows.length; ++i) {
                    compare(rows[i].length, 9, key + " row " + i + " is 9 cells wide");
                }
            }
        }

        function test_hgArtCompactUniformDimensions() {
            for (const key of allTokens) {
                verify(Hg.ART_COMPACT.hasOwnProperty(key), "ART_COMPACT has " + key);
                const rows = Hg.ART_COMPACT[key];
                compare(rows.length, 3, key + " compact has 3 rows");
                for (let i = 0; i < rows.length; ++i) {
                    compare(rows[i].length, 7, key + " compact row " + i + " is 7 cells wide");
                }
            }
            compare(Hg.artCompact("partly_cloudy", true), Hg.ART_COMPACT.night_partly_cloudy);
            compare(Hg.artCompact("bogus", false), Hg.ART_COMPACT.unknown);
        }

        function test_hgArtNightRouting() {
            compare(Hg.art("clear", false), Hg.ART.clear);
            compare(Hg.art("clear", true), Hg.ART.night_clear);
            compare(Hg.art("partly_cloudy", false), Hg.ART.partly_cloudy);
            compare(Hg.art("partly_cloudy", true), Hg.ART.night_partly_cloudy);
            compare(Hg.art("", false), Hg.ART.unknown);
            compare(Hg.art("bogus", true), Hg.ART.unknown);
        }

        function test_terminalIconGridAndTokens() {
            compare(termIconTest.gridCells, 16);
            compare(termIconTest.artPx, 2);
            for (const key of allTokens) {
                verify(termIconTest.artTable16.hasOwnProperty(key), "artTable16 has " + key);
                const g16 = termIconTest.artTable16[key];
                compare(g16.length, 16, key + " 16x16 rows");
                for (let y = 0; y < g16.length; ++y) {
                    compare(g16[y].length, 16, key + " 16x16 row " + y);
                }
                verify(termIconTest.artTable11.hasOwnProperty(key), "artTable11 has " + key);
                const g11 = termIconTest.artTable11[key];
                compare(g11.length, 11, key + " 11x11 rows");
                for (let y = 0; y < g11.length; ++y) {
                    compare(g11[y].length, 11, key + " 11x11 row " + y);
                }
                verify(termIconTest.artTable6.hasOwnProperty(key), "artTable6 has " + key);
                const g6 = termIconTest.artTable6[key];
                compare(g6.length, 6, key + " 6x6 rows");
                for (let y = 0; y < g6.length; ++y) {
                    compare(g6[y].length, 6, key + " 6x6 row " + y);
                }
            }
        }

        function test_monitorExpandedMapAndExternalHoldHelpers() {
            var map = ({});
            verify(!Monitors.isExpanded(map, "mi-0"));
            verify(!Monitors.isExpanded(null, "mi-0"));

            map = Monitors.toggleExpanded(map, "mi-0");
            verify(Monitors.isExpanded(map, "mi-0"));
            verify(!Monitors.isExpanded(map, "len-1"));

            // Toggling another id preserves existing expanded entries.
            var map2 = Monitors.toggleExpanded(map, "len-1");
            verify(Monitors.isExpanded(map2, "mi-0"));
            verify(Monitors.isExpanded(map2, "len-1"));

            // Original map remains immutable.
            verify(!Monitors.isExpanded(map, "len-1"));

            var map3 = Monitors.toggleExpanded(map2, "mi-0");
            verify(!Monitors.isExpanded(map3, "mi-0"));
            verify(Monitors.isExpanded(map3, "len-1"));

            verify(!Monitors.hasExternalHold(null));
            verify(!Monitors.hasExternalHold({ externalHold: { remainingS: 0 } }));
            compare(Monitors.externalHoldSeconds({ externalHold: { remainingS: 95 } }), 95);
            verify(Monitors.hasExternalHold({ externalHold: { remainingS: 95 } }));
            compare(Monitors.externalHoldAge(0), "<1m");
            compare(Monitors.externalHoldAge(59), "<1m");
            compare(Monitors.externalHoldAge(60), "1m");
            compare(Monitors.externalHoldAge(61), "2m");
        }

        function test_ndsSignalBarsMeasureProximityToConfiguredMax() {
            compare(NdsStatus.signalBars(false, [], 50), -1);
            compare(NdsStatus.signalBars(true, [{ enabled: true, percent: 1, minPct: 1, maxPct: 50 }], 1), 0);
            compare(NdsStatus.signalBars(true, [{ enabled: true, percent: 11, minPct: 1, maxPct: 50 }], 11), 1);
            compare(NdsStatus.signalBars(true, [{ enabled: true, percent: 26, minPct: 1, maxPct: 50 }], 26), 2);
            compare(NdsStatus.signalBars(true, [{ enabled: true, percent: 39, minPct: 1, maxPct: 50 }], 39), 3);
            compare(NdsStatus.signalBars(true, [{ enabled: true, percent: 50, minPct: 1, maxPct: 50 }], 50), 4);
            // Disabled displays do not dilute active proximity.
            compare(NdsStatus.signalBars(true, [
                { enabled: false, percent: 0, minPct: 0, maxPct: 100 },
                { enabled: true, percent: 60, minPct: 5, maxPct: 60 }
            ], 60), 4);
        }

        function test_ndsSolarBatteryFollowsDayNightCycle() {
            const rise = 7 * 3600;
            const set = 19 * 3600;
            const noon = (rise + set) / 2;
            // Disconnected is off.
            compare(NdsStatus.solarBatteryLevel(false, rise + 3600, rise, set, true), -1);
            // Right before sunrise: empty (0).
            compare(NdsStatus.solarBatteryLevel(true, rise - 60, rise, set, false), 0);
            compare(NdsStatus.solarBatteryLevel(true, rise - 1800, rise, set, false), 0);
            // Sunrise -> solar noon charges upward to full peak (8).
            compare(NdsStatus.solarBatteryLevel(true, rise + 60, rise, set, true), 1);
            compare(NdsStatus.solarBatteryLevel(true, rise + 3 * 3600, rise, set, true), 4);
            compare(NdsStatus.solarBatteryLevel(true, noon - 60, rise, set, true), 8);
            verify(NdsStatus.isSolarCharging(noon - 60, rise, set));
            // Solar noon -> sunset gradually drains downward (8 -> 7 -> 6 -> 5 -> 4).
            verify(!NdsStatus.isSolarCharging(noon + 60, rise, set));
            compare(NdsStatus.solarBatteryLevel(true, noon + 1.5 * 3600, rise, set, true), 7);
            compare(NdsStatus.solarBatteryLevel(true, noon + 3 * 3600, rise, set, true), 6);
            compare(NdsStatus.solarBatteryLevel(true, set - 600, rise, set, true), 4);
            // After sunset drains down to 0 before next sunrise.
            compare(NdsStatus.solarBatteryLevel(true, set + 600, rise, set, false), 4);
            compare(NdsStatus.solarBatteryLevel(true, set + 3 * 3600, rise, set, false), 3);
            compare(NdsStatus.solarBatteryLevel(true, 3 * 3600, rise, set, false), 1);
            compare(NdsStatus.solarBatteryLevel(true, rise - 900, rise, set, false), 0);
        }

        function test_monitorNoticesTagsAndValidLimits() {
            const words = {
                contestedNotice: "P", deferredNotice: "Q", pausedTag: "Paused", queuedTag: "Queued",
                notSyncedTag: "Not synced",
                problemTag: code => ({ display_off: "Display off", display_waking: "Waking", display_not_answering: "Waiting" })[code] || "No access",
                problemText: (code, text) => text
            };
            verify(!Monitors.hasValidLimits(null));
            verify(!Monitors.hasValidLimits({ minPct: -1, maxPct: 60 }));
            verify(!Monitors.hasValidLimits({ minPct: 15, maxPct: -1 }));
            verify(Monitors.hasValidLimits({ minPct: 15, maxPct: 60 }));

            compare(Monitors.monitorNotice(null, words), "");
            compare(Monitors.monitorNotice({ contested: false, writesDeferred: false }, words), "");
            compare(Monitors.monitorNotice({ contested: true, writesDeferred: true }, words), "P");
            compare(Monitors.monitorNotice({ contested: false, writesDeferred: true }, words), "Q");
            compare(Monitors.monitorNotice({ pathNote: "N" }, words), "N");
            compare(Monitors.monitorNotice({ contested: true, pathNote: "N" }, words), "P");
            compare(Monitors.monitorTag({ pathNote: "N" }, words), "Not synced");
            compare(Monitors.monitorTag({ pathNote: "N", hasOverride: true }, words), "");
            compare(Monitors.monitorTag({ contested: true, writesDeferred: false }, words), "Paused");
            const denied = { enabled: true, problemCode: "i2c_permission_denied", problemText: "No.", problemFix: "x" };
            const off = { enabled: false, problemCode: "" };
            compare(Monitors.blockingProblem([denied, off]).fix, "x");
            compare(Monitors.blockingProblem([denied, { enabled: true, problemCode: "" }]), null);
            compare(Monitors.blockingProblem([{ enabled: true, problemCode: "ddc_timeout" }]), null);
            compare(Monitors.blockingProblem([{ enabled: true, problemCode: "ddc_not_responding" }]), null);
            compare(Monitors.blockingProblem([{ enabled: true, unreachable: true }]), null);
            compare(Monitors.blockingProblem([off]), null);
            const broken = { contested: true, problemCode: "i2c_permission_denied", problemText: "Why." };
            compare(Monitors.monitorTag(broken, words), "No access");
            compare(Monitors.monitorNotice(broken, words), "Why.");
            compare(Monitors.monitorTag({ contested: false, writesDeferred: true }, words), "Queued");

            // A sleeping display is waiting: not unavailable, not blocking.
            const asleep = { enabled: true, problemCode: "display_off", problemText: "The display is off.",
                             problemFix: "", topology: "temporarily_unavailable" };
            compare(Monitors.monitorTag(asleep, words), "Display off");
            verify(!Monitors.unavailable(asleep));
            verify(Monitors.controllable(asleep));
            compare(Monitors.blockingProblem([asleep]), null);
            compare(Monitors.monitorTag({ problemCode: "display_waking" }, words), "Waking");
            compare(Monitors.monitorTag({ problemCode: "display_not_answering" }, words), "Waiting");

            verify(!Monitors.hasStatus(null));
            verify(!Monitors.hasStatus({ isConnected: false, statusStale: false }));
            verify(Monitors.hasStatus({ isConnected: false, statusStale: true }));
            verify(!Monitors.hasDisplayData({ isConnected: true, statusStale: false, monitors: [] }));
            verify(Monitors.hasDisplayData({ isConnected: false, statusStale: true, monitors: [{ logicalId: "DP-1" }] }));
        }
    }
}
