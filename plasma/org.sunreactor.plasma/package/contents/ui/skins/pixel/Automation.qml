/*
 * Pixel Automation: Automatic | Manual | Paused as the machine's own set of
 * choices (radio buttons, a gadget row, reverse video, the menu cursor), a
 * drop-down beside Paused for other durations, then what the daemon is doing
 * and until when. On the C64 the choices are its function keys: F1, F3 and F5
 * press them from anywhere in the popup. The rules are in
 * modules/ModeControl.qml. Module contract:
 * modules/Modules.js.
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import QtQuick.Templates as T
import org.sunreactor.plasma

import "../../engine"
import "../../modules"
import "../../components"

Item {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property ModeControl control: ModeControl {
        client: root.client
        settings: root.settings
    }
    readonly property bool available: client.isConnected || client.statusStale

    PixelStyle {
        id: pstyle
        theme: root.theme
    }

    implicitHeight: surface.implicitHeight

    Repeater {
        model: pstyle.c64 ? root.control.choices : []

        delegate: Item {
            id: functionKey

            required property var modelData
            required property int index

            Shortcut {
                sequence: "F" + (1 + 2 * functionKey.index)
                enabled: root.visible && root.client.isConnected
                onActivated: root.control.pick(functionKey.modelData.id, cells.itemAt(functionKey.index) ?? root)
            }
        }
    }

    Accessible.role: Accessible.Grouping
    Accessible.name: Tr.srI18ndc(control.domain, "Accessible name of the automation mode switch", "Automation mode")

    function focusCell(index) {
        const count = control.order.length;
        const cell = cells.itemAt((index + count) % count);
        if (cell) {
            cell.button.forceActiveFocus(Qt.TabFocusReason); // qmllint disable missing-property
        }
    }

    PixelSurface {
        id: surface

        width: parent.width
        grid: pstyle.grid
        fillsWidth: true
        artHeight: panel.implicitHeight
        regionName: "automation"

        PixelPanel {
            id: panel

            theme: root.theme
            style: pstyle
            width: surface.artWidth
            title: Tr.srI18ndc(root.control.domain, "Title of the automation panel", "Mode")
            contentHeight: column.height

            Column {
                id: column

                width: panel.contentWidth
                spacing: pstyle.gap

                // Gadgets and radio buttons share lines where they fit; a menu
                // has one choice per line.
                Flow {
                    id: choices

                    readonly property bool menu: !pstyle.amiga && !pstyle.mac

                    width: column.width
                    spacing: pstyle.amiga ? 4 : (pstyle.mac ? 2 : (pstyle.c64 ? 3 : 1))

                    Repeater {
                        id: cells

                        // By count: a new status must not rebuild the button that has focus.
                        model: root.control.choices.length

                        delegate: Row {
                            id: cell

                            required property int index
                            readonly property var modelData: root.control.choices[index]
                            readonly property alias button: choiceButton

                            spacing: pstyle.c64 ? 8 : 6
                            rightPadding: pstyle.mac ? 16 : 0
                            width: choices.menu ? choices.width : implicitWidth

                            PixelButton {
                                id: choiceButton

                                theme: root.theme
                                style: pstyle
                                choice: true
                                checked: root.control.choice === cell.modelData.id
                                callOut: pstyle.amiga && cell.modelData.id === "automatic"
                                    && root.control.choice !== "" && root.control.choice !== "automatic"
                                text: (pstyle.c64 ? "F" + (1 + 2 * cell.index) + " " : "") + cell.modelData.label
                                accessibleName: cell.modelData.label
                                Accessible.description: cell.modelData.tip
                                onClicked: root.control.pick(cell.modelData.id, choiceButton)

                                Keys.onLeftPressed: root.focusCell(cell.index - 1)
                                Keys.onUpPressed: root.focusCell(cell.index - 1)
                                Keys.onRightPressed: root.focusCell(cell.index + 1)
                                Keys.onDownPressed: {
                                    if (cell.modelData.id === "paused") {
                                        durations.openBelow(choiceButton, root);
                                    } else {
                                        root.focusCell(cell.index + 1);
                                    }
                                }
                            }
                            PixelButton {
                                visible: cell.modelData.id === "paused"
                                y: Math.floor((choiceButton.height - height) / 2)
                                theme: root.theme
                                style: pstyle
                                caret: true
                                accessibleName: Tr.srI18ndc(root.control.domain,
                                                       "Accessible name of the drop-down next to Paused", "Pause for")
                                onClicked: durations.openBelow(this, root)
                            }
                        }
                    }
                }

                // What the daemon is doing, and until when.
                Column {
                    width: column.width
                    spacing: pstyle.linePitch - pstyle.textHeight

                    Repeater {
                        model: [root.control.primaryText, root.control.scheduleText, root.control.note]
                            .filter(line => line.length > 0)

                        delegate: PixelLabel {
                            required property string modelData

                            theme: root.theme
                            style: pstyle
                            text: modelData
                            color: root.control.hinting ? pstyle.hot : pstyle.ink
                            maximumArtWidth: column.width
                            maximumLines: 3
                        }
                    }
                }
            }
        }
    }

    // The pause durations as the machine draws a menu: a square box, inverse video.
    ModeDurationMenu {
        id: durations

        control: root.control
        padding: root.theme.grid.unit * 2
        background: Rectangle {
            implicitWidth: root.theme.gridUnit * 12
            color: root.theme.bg
            border.width: root.theme.grid.unit
            border.color: root.theme.fg
        }

        Component.onCompleted: {
            for (let i = 0; i < count; ++i) {
                const item = itemAt(i) as T.MenuItem;
                if (item) {
                    item.contentItem = face.createObject(item, { item: item });
                    item.background = bar.createObject(item, { item: item });
                }
            }
        }
    }

    Component {
        id: face

        Text {
            required property T.MenuItem item

            text: item.text
            textFormat: Text.PlainText
            font.family: root.theme.bodyFont
            font.pixelSize: root.theme.fontSizeBody
            color: item.highlighted ? root.theme.bg : root.theme.fg
            renderType: Text.NativeRendering
            verticalAlignment: Text.AlignVCenter
        }
    }

    Component {
        id: bar

        Rectangle {
            required property T.MenuItem item

            color: item.highlighted ? root.theme.fg : "transparent"
        }
    }
}
