/*
 * Tab bar, pixel family, as the machine's own top line: the System 6 menu bar,
 * the Workbench screen title bar, C64 reverse-video keys, a Game Boy menu with
 * its cursor, tabs with a rule elsewhere. The weather tab's temperature sits
 * after its label. Tab / Space / Enter as on any button; Left / Right move the
 * selection. Module contract: components/tabs/.
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick

import "../../engine"
import "../../modules/Modules.js" as Modules
import "../../skins/pixel"

FocusScope {
    id: root

    required property Theme theme
    property var tabs: []
    property string current: ""

    signal picked(string id)

    PixelStyle {
        id: pstyle
        theme: root.theme
    }

    implicitHeight: surface.implicitHeight
    activeFocusOnTab: tabs.length > 1

    Accessible.role: Accessible.PageTabList
    Accessible.name: Tr.srI18nd("plasma_applet_org.sunreactor.plasma", "Pages")

    Keys.onLeftPressed: root.picked(Modules.step(root.current, -1))
    Keys.onRightPressed: root.picked(Modules.step(root.current, 1))

    PixelSurface {
        id: surface

        width: parent.width
        grid: pstyle.grid
        fillsWidth: true
        artHeight: pstyle.mac ? list.height + 1 : (pstyle.c64 ? list.height + 14 : list.height + (pstyle.kind === "plain" ? 1 : 0))
        regionName: "tabs"

        /*! The temperature does not fit a narrow bar: the tab keeps its name. */
        /*! Left of the first tab, around each caption, between tabs. */
        readonly property int lead: pstyle.c64 ? 8 : (pstyle.dmg ? 0 : (bar ? 4 : 2))
        readonly property int pad: pstyle.c64 ? 0 : (pstyle.dmg ? 8 : 12)
        readonly property int between: pstyle.c64 ? 8 : (pstyle.kind === "plain" ? 6 : 4)
        /*! Captions with their hints (the weather tab's temperature) only where one
            line holds them all; else the tabs keep their names. */
        readonly property bool hints: lead + root.tabs.reduce(
            (w, tab) => w + (tab.text.length + (tab.hint ? tab.hint.length + 1 : 0)) * pstyle.advance + pad + between,
            -between) <= artWidth
        readonly property bool bar: pstyle.mac || pstyle.amiga || pstyle.dmg
        /*! Read from the start: a first read of childrenRect inside the gadgets'
            own binding, on a theme switch, reports a binding loop. */
        readonly property real tabsWidth: list.childrenRect.width

        Rectangle {
            width: surface.artWidth
            height: surface.artHeight
            color: pstyle.amiga ? pstyle.ink : (pstyle.c64 ? "transparent" : pstyle.paper)
            antialiasing: false
        }
        Rectangle {
            visible: !pstyle.c64 && !pstyle.amiga
            y: surface.artHeight - 1
            width: surface.artWidth
            height: 1
            color: pstyle.kind === "plain" ? pstyle.frame : pstyle.ink
            antialiasing: false
        }

        // Wraps only if a translation makes the names too long for one line.
        Flow {
            id: list

            x: surface.lead
            y: pstyle.c64 ? 7 : 0
            width: Math.max(1, surface.artWidth - x)
            spacing: surface.between

            Repeater {
                model: root.tabs.length

                delegate: Item {
                    id: tab

                    required property int index
                    readonly property var modelData: root.tabs[index]
                    readonly property bool chosen: modelData.id === root.current
                    readonly property string caption: modelData.text
                        + (surface.hints && modelData.hint ? " " + modelData.hint : "")

                    width: label.artWidth + surface.pad
                    height: pstyle.mac ? 19 : (pstyle.c64 ? 9 : (pstyle.dmg || pstyle.amiga ? 16 : 14))
                    activeFocusOnTab: true

                    Accessible.role: Accessible.PageTab
                    Accessible.name: modelData.text
                    Accessible.description: modelData.hint || ""
                    Accessible.checkable: true
                    Accessible.checked: chosen
                    Accessible.onPressAction: root.picked(modelData.id)

                    Keys.onSpacePressed: root.picked(modelData.id)
                    Keys.onReturnPressed: root.picked(modelData.id)
                    Keys.onEnterPressed: root.picked(modelData.id)

                    // The chosen page is a reverse block; on the Game Boy it has the cursor.
                    Rectangle {
                        visible: !pstyle.dmg && (tab.chosen || pstyle.c64)
                        anchors.fill: parent
                        anchors.topMargin: pstyle.mac ? 1 : 0
                        antialiasing: false
                        color: {
                            if (pstyle.amiga) {
                                return pstyle.paper;
                            }
                            if (pstyle.c64) {
                                return tab.chosen ? pstyle.select : pstyle.ink;
                            }
                            return pstyle.select;
                        }
                    }

                    PixelLabel {
                        theme: root.theme
                        style: pstyle
                        visible: pstyle.dmg && tab.chosen
                        x: 0
                        y: label.y
                        text: "▶"
                    }

                    PixelLabel {
                        id: label

                        theme: root.theme
                        style: pstyle
                        x: pstyle.c64 ? 0 : (pstyle.dmg ? 8 : 6)
                        y: Math.floor((tab.height - capHeight) / 2)
                        capitals: pstyle.c64 || pstyle.dmg || pstyle.kind === "plain"
                        text: tab.caption
                        color: {
                            if (pstyle.amiga) {
                                return tab.chosen ? pstyle.ink : pstyle.paper;
                            }
                            if (pstyle.c64) {
                                return pstyle.paper;
                            }
                            return tab.chosen && !pstyle.dmg ? pstyle.selectInk : pstyle.ink;
                        }
                    }

                    Rectangle {
                        // The bar itself takes focus for the arrow keys.
                        visible: tab.activeFocus || (root.activeFocus && tab.chosen)
                        x: label.x
                        y: label.y + label.capHeight + 1
                        width: label.artWidth
                        height: 1
                        antialiasing: false
                        color: label.color
                    }

                    MouseArea {
                        anchors.fill: parent
                        cursorShape: Qt.PointingHandCursor
                        onClicked: {
                            tab.forceActiveFocus(Qt.MouseFocusReason);
                            root.picked(tab.modelData.id);
                        }
                    }
                }
            }
        }

        // The Workbench screen bar ends in its two depth gadgets.
        PixelRects {
            rects: pstyle.amiga && list.height <= 16 && surface.tabsWidth + 32 <= surface.artWidth ? [
                { x: surface.artWidth - 21, y: 0, w: 2, h: 16, c: String(pstyle.paper) },
                { x: surface.artWidth - 16, y: 3, w: 9, h: 6, c: String(pstyle.paper) },
                { x: surface.artWidth - 12, y: 7, w: 9, h: 6, c: String(root.theme.borderInactive) },
            ] : []
        }
    }
}
