/*
 * The pixel family's kit: which machine a theme is, its type, its metrics and
 * which palette / shade colour plays which role. Every colour is a theme token,
 * never a literal, so user copies get a coherent result and the conformance
 * check stays meaningful. All lengths are art pixels.
 *
 *   dmg    Game Boy: four shades, 8 x 8 tile type, framed menu boxes
 *   mac    System 6: black on white, Chicago-style type, control panel widgets
 *   amiga  Workbench 1.3: four pens, bold 8 x 8 ROM type, gadgets and windows
 *   c64    Commodore 64: one 8 x 8 character grid, reverse video, block gauges
 *   plain  every other pixel theme: hairline boxes on the theme's background
 */

pragma ComponentBehavior: Bound

import QtQuick
import org.sunreactor.plasma

import "../../engine"
import "Sprites.js" as Sprites

Item {
    id: root

    required property Theme theme

    visible: false
    width: 0
    height: 0

    readonly property string kind: {
        switch (theme.themeId) {
        case "handheld":
            return "dmg";
        case "classicmacintosh":
            return "mac";
        case "amiga":
            return "amiga";
        case "commodore64":
            return "c64";
        default:
            return "plain";
        }
    }
    readonly property bool mac: kind === "mac"
    readonly property bool amiga: kind === "amiga"
    readonly property bool c64: kind === "c64"
    readonly property bool dmg: kind === "dmg"

    /*! The machines draw on the fine grid (at most 1.5 logical px per art px, so
        a whole row fits); other pixel themes keep the theme's chunky one. */
    readonly property PixelGrid grid: kind === "plain" ? theme.grid : fineGrid

    PixelGrid {
        id: fineGrid

        fine: true
        preferredScale: root.theme.pixelScale
    }

    // --- colours ---------------------------------------------------------------
    readonly property var ramp: theme.shades
    readonly property color darkest: ramp[0]
    readonly property color lightest: ramp[ramp.length - 1]
    readonly property color mid: ramp[Math.max(0, ramp.length - 2)]
    readonly property bool lightPaper: dmg || mac

    /*! Behind the windows (the popup paints it). */
    readonly property color desk: theme.bg
    readonly property color paper: lightPaper ? lightest : theme.bg
    readonly property color ink: lightPaper ? darkest : theme.fg
    /*! Secondary text. Information text keeps at least 4.5:1 on the paper: the
        one-bit, four-pen and C64 screens use the ink, the Game Boy its second
        darkest shade (the mid one, 2.4:1, is for decoration only). */
    readonly property color dim: dmg ? ramp[1] : (kind === "plain" ? theme.textMuted : ink)
    /*! Values and the now marker (text: the Workbench orange is only 3:1 on blue). */
    readonly property color hot: lightPaper ? darkest : (amiga ? theme.fg : theme.accent)
    /*! The selected control's block, and the text on it. */
    readonly property color select: lightPaper ? darkest : (amiga ? theme.borderActive : (c64 ? theme.accent : theme.fg))
    readonly property color selectInk: amiga ? theme.borderInactive : paper
    readonly property color frame: mac || dmg ? darkest : (kind === "plain" ? theme.borderInactive : theme.fg)

    // --- type and metrics --------------------------------------------------------
    readonly property string face: mac ? "chicago" : (amiga || c64 ? "rom8" : (dmg ? "tile" : "small"))
    readonly property bool capitals: c64
    readonly property int capHeight: mac ? 9 : 7
    /*! Line box of the face. */
    readonly property int textHeight: mac ? 12 : (kind === "plain" ? 9 : 8)
    /*! Line to line in running text. */
    readonly property int linePitch: mac ? 16 : 10
    /*! Widest a character of the face gets, for fitting decisions. */
    readonly property int advance: mac ? 8 : (kind === "plain" ? 6 : 8)
    /*! C64 reverse video keeps a row of bar above and below its 7 px capitals. */
    readonly property int buttonHeight: mac ? 18 : (amiga ? 12 : (c64 ? 9 : 11))
    readonly property int sliderHeight: mac ? 16 : (amiga ? 10 : (kind === "plain" ? 6 : 8))
    /*! Between groups of controls. */
    readonly property int gap: c64 ? 8 : (mac ? 6 : 4)

    // --- sprites ------------------------------------------------------------------
    /*! PixelSprite colours of the weather atlases (roles: see Sprites.js). */
    readonly property var weatherColors: {
        const none = "transparent";
        switch (kind) {
        case "dmg":
            return Sprites.isMonoRamp(theme) ? Sprites.monoColors("", ramp)
                                             : [none, ink, paper, mid, paper, ink, paper, ink, ink, ink, ink, mid];
        case "mac":
            return [none, ink, paper, paper, paper, ink, paper, ink, ink, ink, ink, paper];
        case "amiga":
            // Workbench's four: black lines, white, orange and the blue behind.
            return [none, theme.borderInactive, theme.fg, theme.textMuted, theme.borderActive, theme.borderActive,
                    theme.fg, theme.fg, theme.fg, theme.borderActive, theme.fg, theme.bg];
        case "c64":
            return [none, theme.fg, theme.accent, theme.textMuted, theme.accent, theme.accent,
                    theme.textMuted, theme.secondaryAccent, theme.accent, theme.accent, theme.fg,
                    theme.borderInactive];
        default:
            return [none, theme.textMuted, theme.fg, theme.textMuted, theme.warning, theme.warning,
                    theme.fg, theme.accent, theme.fg, theme.warning, theme.textMuted, theme.borderInactive];
        }
    }
}
