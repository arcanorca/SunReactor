/*
 * The Dreamcast skin's design system, measured on the console's own menu: the grey
 * band, still water, flat two-band pills, the settings screen's navy bars and
 * purple fields, the memory unit's glass. Colours are the menu's; where white
 * lettering would miss 4.5:1 on them they are a step deeper. Every length of the
 * console is a whole number of its pixels, `px`, and `px` is a whole number of
 * device pixels.
 */

pragma ComponentBehavior: Bound

import QtQuick

import "../../engine"

QtObject {
    id: root

    required property Theme theme

    readonly property bool day: theme.lightMode
    readonly property real dpr: theme.grid.devicePixelRatio
    function snap(v: real): real {
        return Math.round(v * dpr) / dpr;
    }
    function alpha(c: color, a: real): color {
        return theme.alpha(c, a);
    }

    /*! Device pixels to one pixel of the console, and that pixel in logical units. */
    readonly property int k: Math.max(1, Math.floor(dpr + 0.25))
    readonly property real px: k / dpr

    // --- colour -----------------------------------------------------------------

    readonly property color white: "#ffffff"
    readonly property color hardShadow: "#22242a"
    readonly property color band: day ? "#b3b0b3" : "#33343f"
    /*! Lettering straight on the light water at the top (day), or on the night's. */
    readonly property color waterInk: day ? "#1d2550" : "#ffffff"

    // The settings screen: bar, field, and the field's chosen colour.
    readonly property color bar: alpha(day ? "#434b80" : "#3a4280", day ? 0.76 : 0.66)
    readonly property color field: alpha(day ? "#85588f" : "#74497f", 0.86)
    readonly property color fieldEdge: alpha("#3b2450", 0.45)
    readonly property color chosen: "#a45f2c"
    readonly property color sign: "#5aff91"
    readonly property color problem: day ? "#fff0a0" : "#ffd23c"

    // The menu's four pills: [fill, ring] at rest, see-through; [fill, ring] chosen, solid.
    readonly property var orange: [alpha("#96501f", 0.8), alpha("#c69257", 0.7), "#b4500a", "#ffb96d"]
    readonly property var green: [alpha("#146e42", 0.8), alpha("#48c772", 0.7), "#0e7d3a", "#5aff91"]
    readonly property var blue: [alpha("#186896", 0.8), alpha("#56b6cb", 0.7), "#0a75a3", "#61e0ff"]
    readonly property var pink: [alpha("#a53068", 0.8), alpha("#d782cd", 0.7), "#c4286e", "#ff91ff"]

    // The memory unit's glass: grey-green by day, amber on near-black by night.
    readonly property color glass: day ? "#93b0a0" : "#1f130b"
    readonly property color glassInk: day ? "#14262c" : "#ff9d42"
    readonly property color glassRim: day ? "#3c4470" : "#0b0d20"

    // --- type ---------------------------------------------------------------------

    readonly property FontLoader menuFace: FontLoader {
        source: Qt.resolvedUrl("assets/fonts/DCSystem-Bold.ttf")
    }
    readonly property FontLoader lcdFace: FontLoader {
        source: Qt.resolvedUrl("assets/fonts/DCLCD.ttf")
    }
    readonly property FontLoader digitFace: FontLoader {
        source: Qt.resolvedUrl("assets/fonts/DCDigits.ttf")
    }

    // --- metrics ------------------------------------------------------------------

    readonly property real unit: theme.gridUnit
    readonly property real gap: snap(unit * 0.25)
    readonly property real gap2: snap(unit * 0.45)
    /*! The header band below the top of the tab row. */
    readonly property real bandHeight: snap(unit * 1.55)
    readonly property real pillHeight: Math.max(32 * px, snap(unit * 1.5))
    readonly property real fieldHeight: Math.max(24 * px, snap(unit * 1.15))

    /*! True when the console's face has every letter of `text` (tools/dreamcast/make_fonts.py;
        check_skin.py holds the two together). Any other text is set whole in the system's font. */
    function draws(text: string): bool {
        return /^[\u0020-\u007e\u00a1-\u0124\u0126-\u0131\u0134\u0136\u0137\u0139-\u013e\u0141-\u0148\u014c-\u0151\u0154-\u017e\u0218-\u021b\u2013\u2014\u2018\u2019\u201c-\u201e\u2022\u2026\u2190\u2192\u2212]*$/.test(text);
    }
}
