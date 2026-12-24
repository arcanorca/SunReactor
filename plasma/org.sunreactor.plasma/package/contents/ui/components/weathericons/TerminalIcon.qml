/*
 * Terminal family (dracula, the terminal skin's themes): the Weather Icons glyphs
 * a terminal shows with a Nerd Font (WeatherIconsPaths.js), as curve-rendered
 * vectors in the TUI's own roles: sun and lightning in the warning colour, rain
 * in the secondary accent, fog in the muted ink, the rest in the ink. Small
 * sizes get the same outlines drawn heavier, the big picture draws them
 * lighter (an inset in the surface colour). Hacker Green draws every part in
 * its one phosphor, the theme's ink, where that reads on the surface.
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Shapes

import "../"
import "../../panel/PanelData.js" as PanelData
import "WeatherIconsPaths.js" as Glyphs

Item {
    id: root

    required property string condition
    required property bool night
    required property var theme
    property real size: 22
    property color surface: theme.bg
    property color ink: theme.fg

    width: size
    height: size
    implicitWidth: size
    implicitHeight: size

    readonly property string glyphKey: {
        const key = night && (condition === "clear" || condition === "partly_cloudy")
            ? "night_" + condition : condition;
        return Glyphs.GLYPHS[key] !== undefined ? key : "unknown";
    }
    readonly property var glyph: Glyphs.GLYPHS[glyphKey]

    /*! Logical px per unit of the paths. */
    readonly property real unit: size / Glyphs.GRID
    /*! Added round the outlines where their own line would be under 1.5 px. */
    readonly property real embolden: Math.max(0, 1.5 - Glyphs.STROKE * unit)
    /*! Taken off the outlines above 80 px: a quarter of the line at 150 px, where
        the full weight is heavy beside the TUI's hairlines. */
    readonly property real inset: Glyphs.STROKE * unit * 0.25 * Math.max(0, Math.min(1, (size - 80) / 70))

    readonly property bool phosphor: theme.themeId === "hackergreen"
    readonly property color bodyColor: phosphor ? PanelData.ink(theme.fg, surface, ink, 3) : ink
    readonly property color sunColor: phosphor ? bodyColor : PanelData.ink(theme.warning, surface, ink, 3)
    readonly property color rainColor: phosphor ? bodyColor : PanelData.ink(theme.secondaryAccent, surface, ink, 3)
    readonly property color mutedColor: phosphor ? bodyColor : PanelData.ink(theme.textMuted, surface, ink, 3)

    component Part: ShapePath {
        id: part

        property string d: ""

        fillRule: ShapePath.OddEvenFill
        strokeColor: part.d === "" ? "transparent" : root.embolden > 0 ? part.fillColor
            : root.inset > 0 ? root.surface : "transparent"
        strokeWidth: root.embolden > 0 ? root.embolden : root.inset
        joinStyle: ShapePath.RoundJoin
        scale: Qt.size(root.unit, root.unit)

        PathSvg {
            path: part.d
        }
    }

    CurveShape {
        anchors.fill: parent

        Part {
            fillColor: root.bodyColor
            d: root.glyph.ink || ""
        }
        Part {
            fillColor: root.sunColor
            d: root.glyph.sun || ""
        }
        Part {
            fillColor: root.rainColor
            d: root.glyph.rain || ""
        }
        Part {
            fillColor: root.mutedColor
            d: root.glyph.muted || ""
        }
    }
}
