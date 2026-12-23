/*
 * Gives a page's Plasma scroll bar the pixel theme's own look while a pixel
 * theme is on; leaves it untouched otherwise. The System 6 scroll bar (arrow
 * boxes, grey track, white box), the Workbench proportional gadget, plain blocks
 * on the C64 and the Game Boy. The popup owns the bar, so it declares this
 * beside the page's ScrollView:
 *
 *   PixelScrollBarParts { control: panel.PlasmaComponents3.ScrollBar.vertical as T.ScrollBar; theme: root.theme }
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import org.sunreactor.plasma

import "../../engine"
import "PixelChrome.js" as Chrome

QtObject {
    id: parts

    required property T.ScrollBar control
    required property Theme theme

    readonly property bool drawn: theme.isPixel
    readonly property PixelStyle style: PixelStyle {
        theme: parts.theme
    }
    readonly property real unit: style.grid.unit
    /*! Width in art px: as wide as the gutter the popup keeps (one grid unit) allows. */
    readonly property int thickness: Math.max(5, Math.min(style.mac || style.amiga ? 13 : 7,
                                                          Math.floor(theme.gridUnit / unit)))
    /*! System 6 and Workbench have an arrow box at each end. */
    readonly property int arrow: style.mac || style.amiga ? thickness : 0

    readonly property Loader handle: Loader {
        sourceComponent: parts.drawn ? parts.handleComponent : null
    }
    readonly property Loader track: Loader {
        sourceComponent: parts.drawn ? parts.trackComponent : null
    }

    // Qt hides an item it replaces and never shows it again: whatever is now in
    // place is made visible.
    function reveal(): void {
        if (control.contentItem) {
            control.contentItem.visible = true;
        }
        if (control.background) {
            control.background.visible = true;
        }
    }
    onDrawnChanged: Qt.callLater(reveal)
    Component.onCompleted: Qt.callLater(reveal)

    readonly property Component handleComponent: Component {
        Item {
            id: handle

            implicitWidth: parts.thickness * parts.unit
            implicitHeight: (parts.style.mac ? parts.thickness : 8) * parts.unit

            PixelSurface {
                id: thumb

                grid: parts.style.grid
                artWidth: parts.thickness
                artHeight: Math.max(1, Math.floor(handle.height / parts.unit))
                regionName: "scroll-thumb"

                PixelRects {
                    rects: {
                        const s = parts.style;
                        const w = thumb.artWidth;
                        const h = thumb.artHeight;
                        const out = [];
                        if (s.mac) {
                            // System 6 has a square box, not a proportional one: it sits
                            // within the handle where the scroll position puts it.
                            const side = Math.min(w, h);
                            const room = 1 - parts.control.size;
                            const at = room > 0 ? Math.round(Math.max(0, Math.min(1, parts.control.position / room)) * (h - side)) : 0;
                            Chrome.push(out, 0, at, w, side, parts.control.pressed ? s.ink : s.paper);
                            Chrome.ring(out, 0, at, w, side, s.ink);
                        } else if (s.amiga) {
                            Chrome.push(out, 2, 1, w - 4, h - 2, parts.control.pressed ? s.select : s.ink);
                        } else if (s.kind === "plain") {
                            Chrome.push(out, 1, 0, w - 2, h, parts.control.pressed ? s.hot : s.frame);
                        } else {
                            Chrome.push(out, 1, 0, w - 2, h, parts.control.pressed ? s.hot : s.ink);
                        }
                        return out;
                    }
                }
            }
        }
    }

    readonly property Component trackComponent: Component {
        Item {
            id: rail

            implicitWidth: parts.thickness * parts.unit

            PixelSurface {
                id: bar

                grid: parts.style.grid
                artWidth: parts.thickness
                artHeight: Math.max(1, Math.floor(rail.height / parts.unit))
                regionName: "scroll-track"

                Rectangle {
                    width: bar.artWidth
                    height: bar.artHeight
                    antialiasing: false
                    color: parts.style.paper
                }
                // System 6 greys the track it can scroll in; the others dot it.
                PixelDither {
                    visible: !parts.style.amiga
                    x: parts.style.mac ? 1 : Math.floor(bar.artWidth / 2)
                    width: parts.style.mac ? bar.artWidth - 2 : 1
                    height: bar.artHeight
                    colors: [parts.style.paper, parts.style.mac ? parts.style.ink : parts.style.dim]
                    level: parts.style.mac ? 0.25 : 0.5
                    pattern: "bayer2"
                }
                PixelRects {
                    rects: {
                        const s = parts.style;
                        const w = bar.artWidth;
                        const h = bar.artHeight;
                        const a = parts.arrow;
                        const out = [];
                        if (s.mac || s.amiga) {
                            Chrome.ring(out, 0, 0, w, h, s.ink);
                            for (const [top, dir] of [[0, -1], [h - a, 1]]) {
                                Chrome.push(out, 1, top + 1, w - 2, a - 2, s.paper);
                                Chrome.ring(out, 0, top, w, a, s.ink);
                                // A solid triangle pointing out of the bar.
                                const rows = Math.floor((a - 4) / 2);
                                const y0 = top + Math.floor((a - rows) / 2);
                                for (let i = 0; i < rows; ++i) {
                                    const half = dir < 0 ? i : rows - 1 - i;
                                    Chrome.push(out, Math.floor((w - 1) / 2) - half, y0 + i, 2 * half + 1, 1, s.ink);
                                }
                            }
                        }
                        return out;
                    }
                }
            }

            // The arrow boxes step a little; the rest of the track is the bar's own.
            Repeater {
                model: parts.arrow > 0 ? [-1, 1] : []

                delegate: MouseArea {
                    required property int modelData

                    y: modelData < 0 ? 0 : rail.height - height
                    width: rail.width
                    height: parts.arrow * parts.unit
                    onClicked: modelData < 0 ? parts.control.decrease() : parts.control.increase()
                }
            }
        }
    }

    readonly property list<QtObject> bindings: [
        Binding {
            target: parts.control
            property: "contentItem"
            value: parts.handle
            when: parts.drawn
        },
        Binding {
            target: parts.control
            property: "background"
            value: parts.track
            when: parts.drawn
        },
        Binding {
            target: parts.control
            property: "topPadding"
            value: parts.arrow * parts.unit
            when: parts.drawn
        },
        Binding {
            target: parts.control
            property: "bottomPadding"
            value: parts.arrow * parts.unit
            when: parts.drawn
        },
        Binding {
            target: parts.control
            property: "leftPadding"
            value: 0
            when: parts.drawn
        },
        Binding {
            target: parts.control
            property: "rightPadding"
            value: 0
            when: parts.drawn
        },
        Binding {
            target: parts.control
            property: "leftInset"
            value: 0
            when: parts.drawn
        },
        Binding {
            target: parts.control
            property: "rightInset"
            value: 0
            when: parts.drawn
        },
        Binding {
            target: parts.control
            property: "topInset"
            value: 0
            when: parts.drawn
        },
        Binding {
            target: parts.control
            property: "bottomInset"
            value: 0
            when: parts.drawn
        }
    ]
}
