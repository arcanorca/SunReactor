/*
 * A read-only, selectable command line with a Copy button next to it. The copy
 * goes through the field itself (selectAll, copy, deselect): QML has no
 * clipboard API. The button shows a checkmark for a moment afterwards.
 */

import "../Translate.js" as Tr
import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.plasma.components as PlasmaComponents3
import org.kde.kirigami as Kirigami
import "../Format.js" as Format

RowLayout {
    id: root

    property string command: ""
    property string domain: ""
    property bool expand: false
    property color fgColor: Kirigami.Theme.textColor
    property color bgColor: Kirigami.Theme.alternateBackgroundColor
    property color borderColor: Qt.alpha(fgColor, 0.25)
    readonly property alias copied: feedback.running
    readonly property alias field: commandField

    function copy(): void {
        commandField.forceActiveFocus();
        commandField.selectAll();
        commandField.copy();
        commandField.deselect();
        feedback.restart();
    }

    spacing: Kirigami.Units.smallSpacing

    QQC2.TextField {
        id: commandField

        Layout.fillWidth: true
        Layout.maximumWidth: root.expand ? Number.POSITIVE_INFINITY : implicitWidth
        Layout.minimumWidth: 0
        text: root.command
        readOnly: true
        selectByMouse: true
        horizontalAlignment: root.expand ? TextInput.AlignLeft : TextInput.AlignHCenter
        onTextChanged: cursorPosition = 0
        leftPadding: Kirigami.Units.largeSpacing
        rightPadding: Kirigami.Units.largeSpacing
        topPadding: Kirigami.Units.smallSpacing
        bottomPadding: Kirigami.Units.smallSpacing
        // Kirigami.Theme.fixedWidthFont is undefined with Plasma 6.3.
        font.family: "monospace"
        color: root.fgColor
        selectionColor: Kirigami.Theme.highlightColor
        selectedTextColor: Kirigami.Theme.highlightedTextColor
        Accessible.name: root.command

        // Themed by hand: the default frame can paint a light box under light text.
        background: Rectangle {
            radius: Kirigami.Units.cornerRadius
            color: root.bgColor
            border.width: 1
            border.color: commandField.activeFocus ? Kirigami.Theme.highlightColor
                : root.borderColor
        }
    }

    PlasmaComponents3.ToolButton {
        id: button

        icon.name: root.copied ? "checkmark" : "edit-copy"
        icon.color: root.fgColor
        display: QQC2.AbstractButton.IconOnly
        text: Tr.srI18nd(root.domain, "Copy command")
        Accessible.name: text
        PlasmaComponents3.ToolTip.visible: hovered || pressed
        PlasmaComponents3.ToolTip.text: Format.literal(root.copied ? Tr.srI18nd(root.domain, "Copied") : text)
        onClicked: root.copy()
    }

    Timer {
        id: feedback

        interval: 1500
    }
}
