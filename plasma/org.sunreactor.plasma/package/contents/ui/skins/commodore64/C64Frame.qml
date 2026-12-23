/*
 * The popup's light-blue screen border (Modules.OVERLAY): four bands of art
 * pixels at the edge of the popup, over the blue screen fill and under the
 * content, on the C64 skin's own grid.
 */

pragma ComponentBehavior: Bound

import QtQuick

import "../../engine"
import "../pixel"

PixelSurface {
    id: root

    required property Theme theme

    anchors.fill: parent
    grid: style.grid
    fillsWidth: true
    /*! The popup's footer is not screen: the border closes above it. */
    readonly property var popupRoot: parent && parent.parent ? parent.parent.parent : null
    readonly property real screenBottom: popupRoot && popupRoot.footer && popupRoot.footer.visible
        ? popupRoot.footer.y : height
    artHeight: Math.floor(screenBottom / root.unit)
    regionName: "c64-frame"

    PixelStyle {
        id: style

        theme: root.theme
    }

    readonly property int band: 4

    PixelRects {
        rects: [
            { x: 0, y: 0, w: root.artWidth, h: root.band, c: String(root.theme.borderActive) },
            { x: 0, y: root.artHeight - root.band, w: root.artWidth, h: root.band, c: String(root.theme.borderActive) },
            { x: 0, y: 0, w: root.band, h: root.artHeight, c: String(root.theme.borderActive) },
            { x: root.artWidth - root.band, y: 0, w: root.band, h: root.artHeight, c: String(root.theme.borderActive) },
        ]
    }
}
