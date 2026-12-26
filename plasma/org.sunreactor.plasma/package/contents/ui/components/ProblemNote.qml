/*
 * Why a display cannot be driven, the command that fixes it and a button that
 * copies it. Every skin places one under the display's row and gives it its own
 * ink and type; the words come from the row model.
 */

pragma ComponentBehavior: Bound

import "../Translate.js" as Tr
import QtQuick
import org.kde.kirigami as Kirigami

import "../modules"

Column {
    id: root

    required property DisplayRowModel entry
    /*! The skin's text colour, and the colour of the reason sentence. */
    property color ink: Kirigami.Theme.textColor
    property color tone: ink
    property string family: Kirigami.Theme.smallFont.family
    property real pixelSize: Math.round(Kirigami.Units.gridUnit * 0.65)
    /*! For skins that set everything in capitals; never applied to the command. */
    property bool capitals: false
    property real radius: 3

    readonly property string domain: entry.displays.settings.domain
    /*! The guide above the rows already offers the fix when every display shares it. */
    readonly property bool offersFix: entry.fix.length > 0 && !entry.displays.guideShowsFix

    visible: entry.reason.length > 0
    spacing: Kirigami.Units.smallSpacing

    function copy(): void {
        command.selectAll();
        command.copy();
        command.deselect();
        copied.restart();
    }

    Text {
        width: root.width
        text: root.capitals ? root.entry.reason.toLocaleUpperCase() : root.entry.reason
        textFormat: Text.PlainText
        wrapMode: Text.Wrap
        font.family: root.family
        font.pixelSize: root.pixelSize
        color: root.tone
    }

    Rectangle {
        visible: root.offersFix
        width: root.width
        height: command.implicitHeight + 2 * Kirigami.Units.smallSpacing
        radius: root.radius
        color: Qt.alpha(root.ink, 0.06)
        border.width: 1
        border.color: Qt.alpha(root.ink, command.activeFocus ? 1 : 0.3)

        TextEdit {
            id: command

            x: Kirigami.Units.smallSpacing
            y: Kirigami.Units.smallSpacing
            width: parent.width - 2 * x
            text: root.entry.fix
            textFormat: TextEdit.PlainText
            readOnly: true
            selectByMouse: true
            wrapMode: TextEdit.WrapAnywhere
            // Kirigami.Theme.fixedWidthFont is undefined with Plasma 6.3.
            font.family: "monospace"
            font.pixelSize: root.pixelSize
            color: root.ink
            selectionColor: root.ink
            selectedTextColor: Kirigami.Theme.backgroundColor
            Accessible.name: text
        }
    }

    Rectangle {
        id: button

        readonly property string label: copied.running ? Tr.srI18nd(root.domain, "Copied")
                                                       : Tr.srI18nd(root.domain, "Copy command")

        visible: root.offersFix
        width: Math.min(root.width, caption.implicitWidth + 4 * Kirigami.Units.smallSpacing)
        height: caption.implicitHeight + 2 * Kirigami.Units.smallSpacing
        radius: root.radius
        color: hover.hovered ? Qt.alpha(root.ink, 0.14) : "transparent"
        border.width: activeFocus ? 2 : 1
        border.color: Qt.alpha(root.ink, activeFocus ? 1 : 0.55)
        activeFocusOnTab: true

        Accessible.role: Accessible.Button
        Accessible.name: label
        Accessible.onPressAction: root.copy()
        Keys.onSpacePressed: root.copy()
        Keys.onReturnPressed: root.copy()
        Keys.onEnterPressed: root.copy()

        Text {
            id: caption

            anchors.centerIn: parent
            width: Math.min(implicitWidth, button.width - 2 * Kirigami.Units.smallSpacing)
            elide: Text.ElideRight
            text: root.capitals ? button.label.toLocaleUpperCase() : button.label
            textFormat: Text.PlainText
            font.family: root.family
            font.pixelSize: root.pixelSize
            color: root.ink
        }
        HoverHandler {
            id: hover
            cursorShape: Qt.PointingHandCursor
        }
        TapHandler {
            onTapped: root.copy()
        }
        Timer {
            id: copied
            interval: 1500
        }
    }
}
