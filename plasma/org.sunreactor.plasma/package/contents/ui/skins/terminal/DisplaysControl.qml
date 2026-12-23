/*
 * The keyboard logic of the terminal family's Displays list (terminal and
 * hackergreen draw it differently, they act the same): the cursor over the
 * controls and the keys. Values and writes are the display rows' own.
 *
 * The skin owns the focus scope and the drawing; it hands the scope in and routes
 * its key events here:
 *
 *   Keys.onUpPressed: ctl.up()           Keys.onDownPressed: ctl.down()
 *   Keys.onLeftPressed: event => ctl.step(event, -1)   (and Right, +1)
 *   Keys.onPressed: event => ctl.handleKey(event)
 *
 * A "control" is one cursor stop: { mon, field } with mon -1 for "All displays"
 * (shown only when showAll), else an index into the monitors, and field "value",
 * or "min" / "max" for an open range editor.
 */

pragma ComponentBehavior: Bound

import QtQuick

import "../../modules/Monitors.js" as Monitors

Item {
    id: root

    /*! The DisplaysModel. */
    required property var displays
    /*! mon -> the DisplayRowModel the skin draws it from. */
    required property var rowFor
    /*! The skin's focus scope: it takes focus on a click and hands it on at the list's ends. */
    required property Item scope
    required property bool showAll
    /*! Home / End jump to the ends of the cursor's range. */
    property bool jumpKeys: false
    /*! False when stale/disconnected so sliders and keys cannot queue writes. */
    property bool interactive: true

    property int cursorIndex: 0

    readonly property var targets: {
        const out = [];
        if (showAll) {
            out.push({ mon: -1, field: "value" });
        }
        displays.monitors.forEach((m, i) => {
            out.push({ mon: i, field: "value" });
            if (Monitors.isExpanded(displays.expandedLimits, m.logicalId) && Monitors.hasValidLimits(m)) {
                out.push({ mon: i, field: "min" });
                out.push({ mon: i, field: "max" });
            }
        });
        return out;
    }
    readonly property var cursor: targets.length > 0 ? targets[Math.max(0, Math.min(cursorIndex, targets.length - 1))] : null

    visible: false

    function isCursor(mon, field) {
        return cursor !== null && cursor.mon === mon && cursor.field === field;
    }
    function select(mon, field) {
        const i = targets.findIndex(t => t.mon === mon && t.field === field);
        if (i >= 0) {
            cursorIndex = i;
        }
        scope.forceActiveFocus(Qt.MouseFocusReason);
    }

    /*! The pointer drags a bar, or lets go of it. */
    function drag(mon, value) {
        if (interactive) {
            rowFor(mon).drag(value);
        }
    }
    function dragLimits(mon, minPct, maxPct) {
        if (interactive && rowFor(mon).hasLimits) {
            rowFor(mon).dragLimits(minPct, maxPct);
        }
    }
    function release(mon) {
        if (interactive) {
            rowFor(mon).release();
        }
    }
    function toggleRange(mon) {
        const row = rowFor(mon);
        if (row.hasLimits) {
            row.toggleLimits();
        }
    }
    function automatic(mon) {
        if (interactive) {
            rowFor(mon).clear();
        }
    }
    /*! Writes the value of the cursor's bar (or the range boundary it is on). */
    function adjust(delta) {
        if (!cursor || !interactive) {
            return;
        }
        const row = rowFor(cursor.mon);
        if (cursor.field === "value") {
            if (row.controllable && row.percent >= 0) {
                row.nudge(row.percent + delta);
            }
        } else if (row.hasLimits) {
            if (cursor.field === "min") {
                row.nudgeLimits(Math.min(row.minPct + delta, row.maxPct), row.maxPct);
            } else {
                row.nudgeLimits(row.minPct, Math.max(row.maxPct + delta, row.minPct));
            }
        }
    }
    /*! Home / End: the bottom or top of the bar's range (0 and 100 for all). */
    function jump(top) {
        if (!cursor || cursor.field !== "value" || !interactive) {
            return;
        }
        const row = rowFor(cursor.mon);
        if (row.controllable && row.percent >= 0) {
            row.nudge(top ? (row.hasLimits ? row.maxPct : 100) : (row.hasLimits ? row.minPct : 0));
        }
    }

    // --- keys ----------------------------------------------------------------------
    /*! Up: the previous control; from the first one, focus moves on to the item before the list. */
    function up() {
        if (cursorIndex > 0) {
            cursorIndex = Math.min(cursorIndex, targets.length - 1) - 1;
        } else {
            const previous = scope.nextItemInFocusChain(false);
            if (previous) {
                previous.forceActiveFocus(Qt.BacktabFocusReason);
            }
        }
    }
    /*! Down: the next control; from the last one, focus moves on to the item after the list. */
    function down() {
        if (cursorIndex < targets.length - 1) {
            ++cursorIndex;
        } else {
            const next = scope.nextItemInFocusChain(true);
            if (next) {
                next.forceActiveFocus(Qt.TabFocusReason);
            }
        }
    }
    /*! Left / Right: one step, ten with Shift. */
    function step(event, direction) {
        adjust(((event.modifiers & Qt.ShiftModifier) ? 10 : 1) * direction);
    }
    /*! The remaining keys; accepts the event only when it acted on it. */
    function handleKey(event) {
        switch (event.key) {
        case Qt.Key_PageUp:
            adjust(10);
            break;
        case Qt.Key_PageDown:
            adjust(-10);
            break;
        case Qt.Key_Home:
            if (!jumpKeys) {
                return;
            }
            jump(false);
            break;
        case Qt.Key_End:
            if (!jumpKeys) {
                return;
            }
            jump(true);
            break;
        case Qt.Key_Return:
        case Qt.Key_Enter:
        case Qt.Key_Space:
            if (cursor && cursor.mon >= 0) {
                toggleRange(cursor.mon);
            }
            break;
        case Qt.Key_A:
        case Qt.Key_Backspace:
        case Qt.Key_Delete:
            if (cursor) {
                automatic(cursor.mon);
            }
            break;
        case Qt.Key_Escape:
            if (cursor && cursor.mon >= 0 && rowFor(cursor.mon).limitsOpen) {
                toggleRange(cursor.mon);
                cursorIndex = targets.findIndex(t => t.mon === cursor.mon && t.field === "value");
            } else {
                return;
            }
            break;
        default:
            return;
        }
        event.accepted = true;
    }
}
