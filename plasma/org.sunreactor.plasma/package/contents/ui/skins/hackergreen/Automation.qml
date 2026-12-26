/*
 * hackergreen automation: the mode as bracket buttons. The lit one is inverse
 * video, in phosphor for automatic and amber (warning) for manual and paused.
 *
 *   [ MODE ]                                            [ OK ]
 *   › [ AUTO ]  [ MAN ]  [ PAUSE ▾ ]
 *   Following the sun and the weather · Next 4:20 PM · Set 50% → 23%
 *   ← → choose · ⏎ select · ↓ durations                   (while focused)
 *
 * One focus stop: Left and Right move the cursor, Enter or Space picks the
 * button under it, Down opens the pause durations on PAUSE. AUTO is the way back
 * and stays bright while the daemon is not automatic. The rules are in
 * modules/ModeControl.qml; this file only draws them.
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import org.sunreactor.plasma

import "../terminal"
import "Hg.js" as Hg

TermModeScope {
    id: root

    cells: buttons

    readonly property int gap: 2
    /*! Short labels for the buttons; the choice ids come from ModeControl. */
    readonly property var shortLabels: ({
        automatic: Tr.srI18ndc(domain, "Short mode button: follow the sun again", "AUTO"),
        manual: Tr.srI18ndc(domain, "Short mode button: set brightness by hand", "MAN"),
        paused: Tr.srI18ndc(domain, "Short mode button: stop adjusting for a while", "PAUSE")
    })
    readonly property var labels: control.choices.map(choice => "[ " + shortLabels[choice.id] + " ]")
    /*! Column of each button's bracket; the arrow of PAUSE follows its label. */
    readonly property var starts: {
        const out = [];
        let at = 0;
        for (let i = 0; i < labels.length; ++i) {
            out.push(at);
            at += term.len(labels[i]) + gap + (control.choices[i].id === "paused" ? 2 : 0);
        }
        return out;
    }

    implicitHeight: section.implicitHeight

    TermMetrics {
        id: term

        theme: root.theme
    }

    /*! Splits the sentence at its " · " separators into lines of at most `width` cells. */
    function wrapParts(text, width) {
        const out = [];
        let line = "";
        for (const part of text.split(" · ")) {
            const joined = line.length > 0 ? line + " · " + part : part;
            if (line.length > 0 && term.len(joined) > width) {
                out.push(line);
                line = part;
            } else {
                line = joined;
            }
        }
        if (line.length > 0) {
            out.push(line);
        }
        return out;
    }

    readonly property var modeFlag: {
        const t = root.theme;
        switch (root.client.mode) {
        case SunReactorClient.Automatic:
        case SunReactorClient.IdleDimmed:
            return Hg.flag(t, "ok", Tr.srI18ndc(root.domain, "Daemon state in the status line", "OK"));
        case SunReactorClient.Offline:
            return Hg.flag(t, "err", Tr.srI18ndc(root.domain, "Daemon state in the status line", "OFFLINE"));
        case SunReactorClient.Paused:
            return Hg.flag(t, "warn", Tr.srI18ndc(root.domain, "Daemon state in the status line", "PAUSED"));
        default:
            return Hg.flag(t, "warn", Tr.srI18ndc(root.domain, "Daemon state in the status line", "MANUAL"));
        }
    }

    readonly property int innerCols: term.cols(root.width)

    HgSection {
        id: section

        tm: term
        theme: root.theme
        width: root.width
        title: Tr.srI18ndc(root.domain, "Section title of the automation mode", "MODE")
        bracket: true
        metaRuns: [root.modeFlag]
        bodyHeight: lines.height

        Column {
            id: lines

            width: root.width

            // The buttons: a caret on the focused one, the lit one inverse.
            Item {
                width: parent.width
                height: term.ch

                Repeater {
                    id: buttons

                    model: root.control.choices

                    delegate: TermModeCell {
                        scope: root
                        tm: term
                        text: root.labels[index]
                        caret: "›"
                        caretColumn: -2
                        x: term.cx(2 + root.starts[index])
                    }
                }
            }

            // What the daemon is doing, and until when; wrapped at " · ".
            Repeater {
                model: root.wrapParts(root.control.displayText, root.innerCols - 2)

                delegate: Item {
                    id: line

                    required property string modelData

                    width: lines.width
                    height: term.ch

                    TermText {
                        tm: term
                        x: term.cx(2)
                        value: line.modelData
                        color: root.control.hinting ? root.theme.warning : root.theme.fg
                    }
                }
            }

            Item {
                visible: root.control.note.length > 0
                width: lines.width
                height: term.ch

                TermText {
                    tm: term
                    x: term.cx(2)
                    value: root.control.note
                    color: root.theme.textMuted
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
