/*
 * Terminal skin of the automation module: the mode as bracketed cells, in the
 * same box as the TUI's automation panel.
 *
 *     ╭ Automation ─────────────────────── ● Live ╮
 *     │ ❯[ Automatic ]  [ Manual ]  [ Paused ] ▾  │   the lit cell is inverse
 *     │ Following the sun and the weather · Ne…  │   one row, the rest elides
 *     │ ← → choose · ⏎ select · ↓ durations       │   while focused
 *     ╰───────────────────────────────────────────╯
 *
 * One focus stop: Left and Right move the cursor (❯), Enter or Space picks the
 * cell under it, Down opens the pause durations on Paused. Automatic is in the
 * accent colour while the daemon is not automatic: the way back. The rules are
 * in modules/ModeControl.qml. On a narrow popup the row tightens (`forms`):
 * the spacing goes, then the spaces inside the brackets.
 */

pragma ComponentBehavior: Bound

import QtQuick
import org.sunreactor.plasma

import "../../engine"
import "../../modules"
import "../../components"
import "Term.js" as Term

TermModeScope {
    id: root

    cells: choiceCells

    /*! The row's forms, richest first: cells inside the brackets, cells between
        the choices, cells before the arrow. The first one that fits the frame is
        used, so a narrow popup or a longer translation tightens the row instead
        of running past the frame; choices too long for even the tightest go onto
        further rows. */
    readonly property var forms: [
        { pad: 1, gap: 2, arrow: 1 },
        { pad: 1, gap: 1, arrow: 0 },
        { pad: 0, gap: 2, arrow: 1 },
        { pad: 0, gap: 1, arrow: 0 },
    ]

    function labelIn(form, index): string {
        const text = control.choices[index].label;
        return form.pad > 0 ? "[ " + text + " ]" : "[" + text + "]";
    }

    /*! Each cell's marker column and the row's width in cells, for one form. */
    function arrange(form): var {
        const starts = [];
        const rows = [];
        let row = 0;
        let at = 2;
        let end = 2;
        for (let i = 0; i < control.choices.length; ++i) {
            const arrow = control.choices[i].id === "paused" ? form.arrow + 1 : 0;
            const width = 1 + term.len(labelIn(form, i)) + arrow;
            if (form.wrap && at > 2 && at + width > frame.innerCols) {
                ++row;
                at = 2;
            }
            starts.push(at);
            rows.push(row);
            end = Math.max(end, at + width);
            at += width + form.gap;
        }
        return { form: form, starts: starts, rows: rows, lines: row + 1, width: end };
    }

    /*! The first form that fits the frame's cells; wrapped when none does. */
    readonly property var arrangement: {
        for (const form of forms) {
            const found = arrange(form);
            if (found.width <= frame.innerCols) {
                return found;
            }
        }
        return arrange(Object.assign({ wrap: true }, forms[0]));
    }
    readonly property var labels: control.choices.map((choice, i) => labelIn(arrangement.form, i))
    /*! Column of each cell's marker; the label follows one cell later. */
    readonly property var starts: arrangement.starts

    implicitHeight: frame.implicitHeight

    TermMetrics {
        id: term

        theme: root.theme
    }

    readonly property var modeRuns: {
        const t = root.theme;
        switch (root.client.mode) {
        case SunReactorClient.Automatic:
        case SunReactorClient.IdleDimmed:
            return [{ t: "● ", c: t.success }, { t: i18ndc(root.domain, "Daemon state in the status line", "Live"), c: t.textMuted }];
        case SunReactorClient.Offline:
            return [{ t: "○ ", c: t.error }, { t: i18ndc(root.domain, "Daemon state in the status line", "Offline"), c: t.textMuted }];
        default:
            return [{ t: "▲ ", c: t.warning }, { t: i18ndc(root.domain, "Daemon state in the status line", "Attention"), c: t.textMuted }];
        }
    }

    TermFrame {
        id: frame

        tm: term
        theme: root.theme
        width: root.width
        focused: root.activeFocus
        regionName: "automation"
        title: i18nd(root.domain, "Automation")
        rightRuns: root.modeRuns
        contentRows: Math.max(1, lines.rows)

        Column {
            id: lines

            readonly property int rows: Math.round(height * term.dpr / term.chDev)

            width: term.cx(frame.innerCols)

            // The choices.
            Item {
                width: parent.width
                height: term.ch * root.arrangement.lines

                Repeater {
                    id: choiceCells

                    model: root.control.choices

                    delegate: TermModeCell {
                        scope: root
                        tm: term
                        text: root.labels[index]
                        caret: "❯"
                        lead: 1
                        arrowGap: root.arrangement.form.arrow
                        x: term.cx(root.starts[index])
                        y: term.ch * root.arrangement.rows[index]
                    }
                }
            }

            // What the daemon is doing, and until when: one row, the rest elides.
            Item {
                width: lines.width
                height: term.ch

                TermText {
                    tm: term
                    x: term.cx(2)
                    cells: Math.max(0, frame.innerCols - 2)
                    value: Term.shedSegments(root.control.statusLine, Math.max(0, frame.innerCols - 2))
                    color: root.control.hinting ? root.theme.warning : root.theme.fg
                }
            }

            Item {
                visible: root.activeFocus
                width: lines.width
                height: term.ch

                TermText {
                    tm: term
                    x: term.cx(2)
                    value: root.keyHint
                    color: root.theme.textMuted
                }
            }
        }
    }
}
