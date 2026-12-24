/*
 * What the panel draws (DESIGN.md section 6), independent of where it lives:
 * CompactRepresentation binds it to the plasmoid, the settings page binds it
 * to unsaved values for the live preview.
 *
 * Modes:
 *   sky        the weather the policy reacts to, as the theme's own weather icon
 *              (components/weathericons, by theme id or renderer); the generic
 *              glyph or pixel sprite when the user chose a weather icon style;
 *   readout    the brightness of one display (or the mean) in the theme's
 *              digits: bitmap font on a small "screen" for pixel themes,
 *              tabular mono with a level bar otherwise;
 *   sparkline  today's curve with the present moment marked;
 *   ring       a 270 degree gauge of the brightness in the state colour.
 * Plus the temperature (and, opt-in, the sun's height) beside it, unless the
 * item must fit a square (system tray).
 *
 * Colours: the panel is not themed, so text uses the panel's own colour
 * (Kirigami) and data marks use the theme's accent / state colours only when
 * they keep a 3:1 contrast against it, else they are pulled towards the panel
 * text colour. A theme's own drawing shows only on its own ground: LCD and dot
 * matrix themes put a tile of their background under it; other themes show
 * their weather art on a dark panel about as dark as they are (pale art does
 * not carry on a light one), and a plain glyph in the panel's colours elsewhere.
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.sunreactor.plasma

import "../engine"
import "PanelData.js" as PanelData

Item {
    id: root

    required property Theme theme
    required property SunReactorClient client
    /*! "sky", "readout", "sparkline" or "ring" (unknown names mean sky). */
    property string mode: "sky"
    /*! Display the number, curve and ring describe; "" = mean of all. */
    property string displayId: ""
    property bool showTemperature: true
    property bool showElevation: false
    property bool vertical: false
    /*! Fit a square of `thickness` (system tray); no labels then. */
    property bool square: false
    /*! The panel's fixed dimension in logical px (height of a horizontal
        panel, width of a vertical one, side of a tray cell). */
    property real thickness: Kirigami.Units.iconSizes.medium
    /*! The widget's icon name (Plasmoid.icon): the pause symbol while paused. */
    property string skySource: ""
    property bool hovered: false

    readonly property string domain: "plasma_applet_org.sunreactor.plasma"

    // --- data ------------------------------------------------------------------

    readonly property int percent: (client.isConnected || client.statusStale)
        ? PanelData.displayPercent(client.monitors, displayId, client.globalPercent) : -1
    readonly property var curve: (client.isConnected || client.statusStale) ? PanelData.series(client.dayCurve, displayId) : null
    /*! The mode actually drawn: a sparkline without a curve (older daemon,
        offline) falls back to the number, which shows "—" when unknown. */
    readonly property string effectiveMode: {
        const wanted = PanelData.mode(mode);
        return wanted === "sparkline" && curve === null ? "readout" : wanted;
    }

    // --- colours -------------------------------------------------------------------

    readonly property color panelBackground: Kirigami.Theme.backgroundColor
    readonly property color panelText: Kirigami.Theme.textColor
    /*! Data ink for vector/terminal marks on the panel. */
    readonly property color dataInk: PanelData.ink(theme.available ? theme.accent : Kirigami.Theme.highlightColor,
                                                   panelBackground, panelText, 3)
    readonly property color stateInk: PanelData.ink(theme.available ? theme.stateColor(client.mode)
                                                                    : Kirigami.Theme.highlightColor,
                                                    panelBackground, panelText, 3)
    readonly property color trackInk: Qt.rgba(panelText.r, panelText.g, panelText.b, 0.22)
    /*! Nothing (docs/NOTHING_BRAND.md): the unlit dot cells in the panel text. */
    readonly property color dotGhost: Qt.rgba(panelText.r, panelText.g, panelText.b, 0.12)
    readonly property color textGhost: Qt.rgba(panelText.r, panelText.g, panelText.b, 0.055)
    /*! Nothing: the dot pitch of a panel graphic (twelve dots across the graphic box, a whole device pixel each). */
    readonly property real dotPitch: Math.max(3, Math.floor(graphicSize * dpr / 12)) / dpr
    /*! Nothing's dotted graphics (the dot branches of Readout, Ring and Sparkline). Off, as they
        have always been in effect: `view.dotted` named a property this view did not have, so
        the generic marks were drawn. Set it to `theme.themeId === "nothing"` to switch them on
        (PanelLabels already does that for its own figures). */
    readonly property bool dotted: false
    /*! Pixel tiles: the palette colour that reads best on the theme bg. */
    readonly property color tileInk: PanelData.ink(PanelData.bestOn([theme.fg, theme.accent, theme.secondaryAccent], theme.bg),
                                                   theme.bg, PanelData.bestOn(["#000000", "#ffffff"], theme.bg), 4.5)
    readonly property color tileState: {
        const state = theme.stateColor(client.mode);
        return PanelData.contrast(state, theme.bg) >= 3 ? state : tileInk;
    }
    /*! LCD and dot-matrix looks: their drawing sits on a tile of their own ground. */
    readonly property bool ownGround: theme.available
        && (theme.isPixel || theme.themeId === "casiodigital" || theme.themeId === "nothing")
    /*! Whether the theme's own art reads here (see the header). */
    readonly property bool themedArt: !theme.available || ownGround
        || (!theme.isNative && PanelData.luminance(panelBackground) < 0.1
            && PanelData.contrast(theme.bg, panelBackground) <= 1.35)
    readonly property color tileDim: theme.shades.length >= 3 ? theme.shades[1] : theme.borderInactive

    // --- geometry ------------------------------------------------------------------

    readonly property real dpr: theme.grid.devicePixelRatio
    /*! Side of the square the graphic may use, in logical px. */
    readonly property real graphicSize: Math.max(8, thickness - (thickness >= 32 ? 2 * Math.round(thickness * 0.08) : 2))
    readonly property bool showLabels: !square && labels.visibleCount > 0

    implicitWidth: layout.implicitWidth
    implicitHeight: layout.implicitHeight

    GridLayout {
        id: layout

        anchors.centerIn: parent
        flow: root.vertical ? GridLayout.TopToBottom : GridLayout.LeftToRight
        rows: root.vertical ? 2 : 1
        columns: root.vertical ? 1 : 2
        rowSpacing: Kirigami.Units.smallSpacing / 2
        columnSpacing: Kirigami.Units.smallSpacing

        Loader {
            id: graphic

            Layout.alignment: Qt.AlignCenter
            sourceComponent: {
                switch (root.effectiveMode) {
                case "readout":
                    return readoutComponent;
                case "sparkline":
                    return sparklineComponent;
                case "ring":
                    return ringComponent;
                default:
                    return skyComponent;
                }
            }
        }

        PanelLabels {
            id: labels

            Layout.alignment: Qt.AlignCenter
            visible: root.showLabels
            theme: root.theme
            client: root.client
            showTemperature: root.showTemperature
            showElevation: root.showElevation
            vertical: root.vertical
            dotPitch: root.dotPitch
            available: root.vertical ? root.thickness : Number.POSITIVE_INFINITY
            color: root.panelText
        }
    }

    Component {
        id: skyComponent
        Sky {
            // The circular QML type reference resolves to this PanelView at runtime.
            view: root // qmllint disable incompatible-type
        }
    }

    Component {
        id: readoutComponent
        Readout {
            // The circular QML type reference resolves to this PanelView at runtime.
            view: root // qmllint disable incompatible-type
        }
    }

    Component {
        id: sparklineComponent
        Sparkline {
            // The circular QML type reference resolves to this PanelView at runtime.
            view: root // qmllint disable incompatible-type
        }
    }

    Component {
        id: ringComponent
        Ring {
            // The circular QML type reference resolves to this PanelView at runtime.
            view: root // qmllint disable incompatible-type
        }
    }
}
