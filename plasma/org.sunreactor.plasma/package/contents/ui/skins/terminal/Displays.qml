/*
 * Terminal skin of the displays module: the TUI's monitor list and range
 * controls (src/tui/ui/monitors.rs) as one panel. Every control is a full-width
 * block of four rows:
 *
 *     ╭ Displays ─────────────────────────── 1 of 2 ╮
 *     │ ❯ All displays                           44% │   name and value; inverse video
 *     │ ████████████████████████████▌░░░░░░░░░░░░░░░ │   two rows: the bar, a head cell
 *     │ ████████████████████████████▌░░░░░░░░░░░░░░░ │   press or drag anywhere on it
 *     │ ● Auto · range 1–50% · target 39%            │   state and range, muted
 *     │ mi-monitor                               39% │
 *     │ ██████████████▌░░░░░░░░░░░░░░░░░░░░░░░░░░░░░ │
 *     │ ██████████████▌░░░░░░░░░░░░░░░░░░░░░░░░░░░░░ │
 *     │ ● Auto · range 1–50% · target 39%            │
 *     ╰ ↑↓ select  ←→ adjust  ⏎ range  a auto       ╯
 *
 * Keyboard: ↑/↓ move the cursor (and leave the panel at either end), ←/→
 * step 1 % (Shift or PgUp/PgDn 10 %), Home / End go to the range's ends (0 and
 * 100 % for all displays), Enter opens the range, A / Backspace returns to
 * automatic, Esc closes the range. Mouse: press or drag a bar, click a name row
 * to select it, click the range text or "a auto". Unknown stays "—" with an
 * empty, inert bar. Writes are throttled (DDC/CI dislikes packet storms).
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import org.sunreactor.plasma

import "../../components"
import "../../engine"
import "../../modules"
import "../../Format.js" as Format
import "Term.js" as Term

FocusScope {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property string domain: settings.domain
    DisplaysModel {
        id: list
        client: root.client
        settings: root.settings
    }
    readonly property var monitors: list.monitors
    /*! The master control only from three displays: with two it repeats the two rows. */
    readonly property bool showAll: monitors.length > 2
    readonly property bool available: list.available

    TermMetrics {
        id: term
        theme: root.theme
    }

    // --- cursor and keys: shared with the other terminal skin ----
    // Untyped: the delegate is an inline type.
    function entryOf(block) {
        return block.entry;
    }

    DisplaysControl {
        id: ctl

        displays: list
        rowFor: mon => root.entryOf(blocks.itemAt(root.showAll ? mon + 1 : mon))
        scope: root
        showAll: root.showAll
        jumpKeys: true
        interactive: root.client.isConnected
    }

    /*! The controls, top to bottom: mon -1 is "All displays", else an index. */
    readonly property var rows: {
        const out = [];
        if (showAll) {
            out.push({ mon: -1 });
        }
        monitors.forEach((m, i) => out.push({ mon: i }));
        return out;
    }
    // Counted from what is drawn: a blocked display adds its reason and fix.
    readonly property int contentRows: Math.max(1, Math.round(column.height / term.ch))

    activeFocusOnTab: true
    Accessible.role: Accessible.Table
    Accessible.name: Tr.srI18nd(domain, "Displays")
    implicitHeight: frame.implicitHeight

    Keys.onUpPressed: event => ctl.up()
    Keys.onDownPressed: event => ctl.down()
    Keys.onLeftPressed: event => ctl.step(event, -1)
    Keys.onRightPressed: event => ctl.step(event, 1)
    Keys.onPressed: event => ctl.handleKey(event)

    function hint(key, text) {
        return [{ t: key, c: theme.fg, b: true }, { t: " " + text + "  ", c: theme.textMuted }];
    }

    TermFrame {
        id: frame

        tm: term
        theme: root.theme
        width: root.width
        focused: root.activeFocus
        regionName: "displays"
        title: Tr.srI18nd(root.domain, "Displays")
        rightTitle: {
            if (root.monitors.length < 2) {
                return "";
            }
            const mon = ctl.cursor && ctl.cursor.mon >= 0 ? ctl.cursor.mon : 0;
            return Tr.srI18ndc(root.domain, "Position of the selected display in the list", "%1 of %2", mon + 1, root.monitors.length);
        }
        bottomRuns: root.activeFocus
            ? [].concat(root.hint("↑↓", Tr.srI18ndc(root.domain, "Key hint", "select")),
                        root.hint("←→", Tr.srI18ndc(root.domain, "Key hint", "adjust")),
                        root.hint("⏎", Tr.srI18ndc(root.domain, "Key hint", "range")),
                        root.hint("a", Tr.srI18ndc(root.domain, "Key hint: back to automatic brightness", "auto")))
            : []
        contentRows: root.contentRows

        Column {
            id: column

            width: frame.innerCols > 0 ? term.cx(frame.innerCols) : 0

            // --- one block per control: All displays, then each display -------------
            Repeater {
                id: blocks

                model: root.rows

                delegate: Column {
                    id: block

                    required property var modelData
                    required property int index

                    readonly property int mon: modelData.mon
                    readonly property bool isAll: mon < 0
                    readonly property DisplayRowModel entry: DisplayRowModel {
                        displays: list
                        index: block.mon
                    }
                    readonly property var m: entry.monitor
                    readonly property bool canWrite: isAll ? (root.client.isConnected && root.client.globalPercent >= 0)
                                                             : entry.controllable
                    readonly property int shown: entry.percent
                    readonly property bool hasLimits: entry.hasLimits
                    readonly property var limits: hasLimits ? [entry.minPct, entry.maxPct] : [0, 100]
                    readonly property int target: entry.target
                    readonly property bool manual: entry.manual
                    readonly property bool open: hasLimits && entry.limitsOpen
                    readonly property bool unavailable: entry.unavailable
                    readonly property bool focusedHere: root.activeFocus && ctl.isCursor(mon, "value")
                    readonly property color fillColor: !canWrite ? root.theme.textMuted
                        : (manual ? root.theme.warning : root.theme.accent)

                    width: column.width

                    // Line 1: the name, the value at the right end. Focused: inverse.
                    Item {
                        width: block.width
                        height: term.ch

                        Rectangle {
                            visible: block.focusedHere
                            anchors.fill: parent
                            color: root.theme.accent
                            antialiasing: false
                        }
                        // A hairline on the top edge between blocks: no row of its own.
                        Rectangle {
                            visible: block.index > 0
                            x: 0
                            y: 0
                            width: parent.width
                            height: term.lw
                            color: root.theme.borderInactive
                            antialiasing: false
                        }
                        TermText {
                            tm: term
                            visible: ctl.isCursor(block.mon, "value")
                            value: root.activeFocus ? "❯" : "›"
                            strong: root.activeFocus
                            color: block.focusedHere ? root.theme.onColor(root.theme.accent)
                                : (root.activeFocus ? root.theme.accent : root.theme.textMuted)
                        }
                        TermText {
                            id: nameText

                            tm: term
                            x: term.cx(2)
                            readonly property string name: block.isAll ? root.settings.allDisplaysLabel : block.m.logicalId
                            value: Term.fitMiddle(name, cells)
                            cells: Math.max(0, frame.innerCols - 8)
                            strong: true
                            color: block.focusedHere ? root.theme.onColor(root.theme.accent)
                                : (block.isAll || block.m.enabled ? root.theme.fg : root.theme.textMuted)
                        }
                        TermText {
                            tm: term
                            x: term.cx(Math.max(0, frame.innerCols - 6))
                            value: Term.padStart(block.shown >= 0 ? Format.percent(block.shown) : "—", 6)
                            strong: true
                            color: block.focusedHere ? root.theme.onColor(root.theme.accent)
                                : (block.manual ? root.theme.warning : root.theme.fg)
                        }
                        MouseArea {
                            id: nameMouse

                            anchors.fill: parent
                            hoverEnabled: true
                            onClicked: ctl.select(block.mon, "value")
                            Accessible.role: Accessible.ListItem
                            Accessible.name: block.entry.spokenName
                            Accessible.onPressAction: ctl.select(block.mon, "value")
                        }

                        Tip {
                            theme: root.theme
                            show: nameMouse.containsMouse && Term.len(nameText.name) > nameText.cells
                            text: nameText.name
                        }
                    }

                    // Lines 2 and 3: the bar, the whole block is its hit area.
                    TermSlider {
                        accessibleName: block.entry.spokenName
                        tm: term
                        theme: root.theme
                        cells: frame.innerCols
                        value: block.shown
                        marker: block.manual && block.target >= 0 ? block.target : -1
                        interactive: block.canWrite && block.shown >= 0
                        fillColor: block.fillColor
                        onMoved: value => {
                            ctl.select(block.mon, "value");
                            ctl.drag(block.mon, value);
                        }
                        onReleased: value => {
                            ctl.drag(block.mon, value);
                            ctl.release(block.mon);
                        }
                    }

                    // Line 4: the state, the range and the target, muted.
                    Item {
                        width: block.width
                        height: term.ch

                        TermRuns {
                            id: detail

                            tm: term
                            cells: frame.innerCols
                            defaultColor: root.theme.textMuted
                            runs: {
                                const t = root.theme;
                                const out = [];
                                if (block.isAll) {
                                    out.push({ t: "● ", c: block.manual ? t.warning : t.success });
                                    out.push({ t: block.manual ? block.entry.stateText
                                                                : Tr.srI18ndc(root.domain, "Brightness follows the automatic curve", "Auto"),
                                               c: block.manual ? t.warning : t.success, b: true });
                                    out.push({ t: " · ", c: t.borderInactive, shed: 1 });
                                    out.push({ t: Tr.srI18ndc(root.domain, "Applies to every display at once", "every display"), c: t.textMuted, shed: 1 });
                                    if (block.manual) {
                                        out.push({ t: "   " });
                                        out.push({ t: "a", c: autoHit.containsMouse ? t.accent : t.fg, b: true, k: "auto" });
                                        out.push({ t: " " + Tr.srI18ndc(root.domain, "Key hint: back to automatic brightness", "auto"),
                                                   c: autoHit.containsMouse ? t.accent : t.textMuted, k: "auto2" });
                                    }
                                    return Term.shedRuns(out, frame.innerCols);
                                }
                                const m = block.m;
                                const notice = block.entry.notice;
                                if (block.entry.off) {
                                    out.push({ t: "○ " + block.entry.stateText, c: t.textMuted });
                                } else if (m.unreachable) {
                                    out.push({ t: "▲ " + Tr.srI18ndc(root.domain, "Display is not answering; seconds until the next try",
                                                                "Retrying in %1s", m.backoffRemainingS), c: t.warning });
                                } else if (block.entry.waiting) {
                                    out.push({ t: block.entry.stateText, c: t.textMuted });
                                } else if (block.unavailable || block.entry.reason.length > 0) {
                                    out.push({ t: "▲ " + block.entry.stateText, c: t.warning });
                                } else if (notice.length > 0) {
                                    out.push({ t: "▲ " + notice, c: t.warning, b: true });
                                } else if (block.manual) {
                                    out.push({ t: "● ", c: t.warning });
                                    out.push({ t: block.entry.stateText, c: t.warning, b: true });
                                    if (block.entry.overrideUntil > 0) {
                                        out.push({ t: " " + Tr.srI18ndc(root.domain, "Placeholder is a time of day", "until %1",
                                                                   Format.timeText(block.entry.overrideUntil)), c: t.textMuted, shed: 1 });
                                    }
                                } else {
                                    out.push({ t: "● ", c: t.success });
                                    out.push({ t: Tr.srI18ndc(root.domain, "Brightness follows the automatic curve", "Auto"), c: t.success });
                                }
                                if (m.enabled && !block.unavailable) {
                                    if (block.hasLimits) {
                                        out.push({ t: " · ", c: t.borderInactive });
                                        out.push({ t: Tr.srI18ndc(root.domain, "Brightness range limits", "range %1–%2%",
                                                             block.limits[0], block.limits[1]),
                                                   c: block.open || rangeHit.containsMouse ? t.accent : t.textMuted, k: "range" });
                                    }
                                    if (block.target >= 0) {
                                        out.push({ t: " · ", c: t.borderInactive, shed: 2 });
                                        out.push({ t: Tr.srI18ndc(root.domain, "Placeholder is the brightness the curve targets now",
                                                             "target %1%", block.target), c: t.textMuted, shed: 2 });
                                    }
                                }
                                if (block.manual) {
                                    out.push({ t: "   " });
                                    out.push({ t: "a", c: autoHit.containsMouse ? t.accent : t.fg, b: true, k: "auto" });
                                    out.push({ t: " " + Tr.srI18ndc(root.domain, "Key hint: back to automatic brightness", "auto"),
                                               c: autoHit.containsMouse ? t.accent : t.textMuted, k: "auto2" });
                                }
                                return Term.shedRuns(out, frame.innerCols);
                            }
                        }

                        MouseArea {
                            id: rangeHit

                            Accessible.role: Accessible.Button
                            Accessible.name: Tr.srI18ndc(root.domain, "@action:button", "Limits for %1: %2%–%3%", block.entry.name, block.entry.minPct, block.entry.maxPct)
                            Accessible.onPressAction: ctl.toggleRange(block.mon)
                            readonly property var span: detail.span("range")
                            visible: block.hasLimits && span !== null
                            x: detail.x + term.cx(span ? span[0] : 0)
                            width: term.cx(span ? span[1] : 0)
                            height: term.ch
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: {
                                ctl.toggleRange(block.mon);
                                ctl.select(block.mon, block.open ? "min" : "value");
                            }
                        }
                        MouseArea {
                            id: autoHit

                            Accessible.role: Accessible.Button
                            Accessible.name: Tr.srI18ndc(root.domain, "@action:button", "Automatic brightness for %1", block.entry.name)
                            Accessible.onPressAction: ctl.automatic(block.mon)
                            readonly property var span: detail.span("auto")
                            visible: root.client.isConnected && span !== null
                            x: detail.x + term.cx(span ? span[0] : 0)
                            width: term.cx(span ? span[1] + 5 : 0)
                            height: term.ch
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: ctl.automatic(block.mon)
                        }
                    }

                    ProblemNote {
                        x: term.cx(2)
                        width: parent.width - term.cx(2)
                        entry: block.entry
                        ink: root.theme.fg
                        tone: root.theme.warning
                        family: term.family
                        pixelSize: root.theme.fontSizeSmall
                        radius: 0
                        // A whole number of text rows: the frame counts in them.
                        height: Math.ceil(implicitHeight / term.ch) * term.ch
                    }

                    // Range editor (displays only).
                    Item {
                        visible: block.open
                        enabled: root.client.isConnected && block.hasLimits
                        width: parent.width
                        height: term.ch

                        TermRange {
                            accessibleName: block.isAll ? "" : Tr.srI18ndc(root.domain, "@info accessible name", "Brightness limits of %1", block.m.logicalId)
                            tm: term
                            theme: root.theme
                            x: term.cx(2)
                            cells: Math.max(10, frame.innerCols - 2)
                            minPct: block.limits[0]
                            maxPct: block.limits[1]
                            applied: block.isAll ? -1 : block.m.appliedPercent
                            focusedHandle: root.activeFocus && ctl.cursor && ctl.cursor.mon === block.mon
                                && ctl.cursor.field !== "value" ? ctl.cursor.field : ""
                            onMoved: (minPct, maxPct) => {
                                ctl.select(block.mon, minPct !== block.limits[0] ? "min" : "max");
                                ctl.dragLimits(block.mon, minPct, maxPct);
                            }
                            onReleased: (minPct, maxPct) => {
                                ctl.dragLimits(block.mon, minPct, maxPct);
                                ctl.release(block.mon);
                            }
                        }
                    }
                    Repeater {
                        model: block.open ? ["min", "max"] : []

                        delegate: TermField {
                            required property string modelData
                            required property int index

                            x: term.cx(2)
                            tm: term
                            theme: root.theme
                            cells: Math.max(0, frame.innerCols - 2)
                            labelCells: 12
                            label: index === 0 ? Tr.srI18ndc(root.domain, "Night minimum boundary", "Minimum")
                                               : Tr.srI18ndc(root.domain, "Day maximum boundary", "Maximum")
                            value: Format.percent(block.limits[index])
                            current: ctl.isCursor(block.mon, modelData)
                            active: root.activeFocus
                            labelColor: root.theme.fg
                            onClicked: ctl.select(block.mon, modelData)
                            onStepped: direction => {
                                ctl.select(block.mon, modelData);
                                ctl.adjust(direction);
                            }
                        }
                    }
                }
            }
        }
    }
}
