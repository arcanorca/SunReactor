/*
 * Linux Mint's Mint-Y (GTK), built like Arc: joined 3 px buttons that darken
 * when checked, folder tabs and a thin trough under a round knob. Measures and
 * colours are from Mint-Y's gtk-4.0 stylesheets (THEMES.md).
 */

pragma ComponentBehavior: Bound

import QtQuick

ArcStyle {
    id: mint

    mark: theme.accent
    fill: either("#d9d9d9", "#2b2b31")
    fillEdge: either("#adadb5", "#080808")
    base: either("#ffffff", "#333339")
    edge: either("#c8c8ce", "#202023")
    hover: either("#f4f4f5", "#404047")
    knobEdge: either(Qt.rgba(0.52, 0.52, 0.57, 0.5), "#1b1b1e")

    buttonHeight: Math.round(34 * theme.scaleFactor)
    verticalPadding: Math.round(5 * theme.scaleFactor)
    rowSeparators: false

    checkedText: theme.fg
    separator: edge
    trackColor: either("#c8c8ce", "#222226")
    controlColor: either("#fefefe", "#38383e")
}
