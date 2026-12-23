/*
 * A panel in the machine's own window (inside a PixelSurface, art px). Children
 * go into the content area, `contentWidth` wide; set `contentHeight` to what they
 * need and the panel reports its own height.
 */

pragma ComponentBehavior: Bound

import QtQuick

import "../../engine"
import "PixelChrome.js" as Chrome

Item {
    id: root

    required property Theme theme
    required property PixelStyle style
    property string title: ""
    property int contentHeight: 0
    default property alias content: inner.data

    readonly property var pads: Chrome.metrics(style.kind)
    readonly property int contentWidth: Math.max(0, width - pads.l - pads.r)

    implicitHeight: pads.t + contentHeight + pads.b
    height: implicitHeight

    PixelRects {
        rects: root.width > 48 && root.height > 8
            ? Chrome.rects(root.style.kind, root.width, root.height, heading.text.length > 0 ? heading.artWidth : 0,
                           { paper: root.style.paper, ink: root.style.ink, frame: root.style.frame,
                             mid: root.style.mid, shadow: root.theme.borderInactive })
            : []
    }

    PixelLabel {
        id: heading

        theme: root.theme
        style: root.style
        x: {
            switch (root.style.kind) {
            case "mac":
                return Math.floor((root.width - 1 - artWidth) / 2);
            case "amiga":
                return 22;
            case "c64":
                return 8;
            case "dmg":
                return 8;
            default:
                return 6;
            }
        }
        // Lower where a mark would leave the caption's tab.
        y: Math.max(root.pads.ty, rise)
        text: root.title
        capitals: root.style.c64 || root.style.dmg || root.style.kind === "plain"
        maximumArtWidth: Math.max(8, root.width - (root.style.amiga ? 64 : 48))
        color: root.style.amiga || root.style.c64 ? root.style.paper : root.style.ink
    }

    Item {
        id: inner

        x: root.pads.l
        y: root.pads.t
        width: root.contentWidth
        height: root.contentHeight
    }
}
