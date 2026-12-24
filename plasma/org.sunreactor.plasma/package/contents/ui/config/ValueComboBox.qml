/*
 * A combo box over { value, label } entries that follows a settings value:
 * it shows the entry matching `configValue` and reports the user's choice
 * through `valueSelected`, so the page keeps one cfg_ property as the truth
 * (and the Defaults button moves the box too).
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami

QQC2.ComboBox {
    id: root

    /*! The current settings value. */
    property var configValue

    /*! The user picked an entry; `value` is its `value`. */
    signal valueSelected(var value)

    function sync() {
        currentIndex = indexOfValue(configValue);
    }

    Layout.minimumWidth: Kirigami.Units.gridUnit * 12

    textRole: "label"
    valueRole: "value"
    // A saved value this list does not offer (a display that is switched off,
    // a theme that was removed) is shown as it is rather than as another entry.
    displayText: currentIndex >= 0 ? currentText : String(configValue === undefined ? "" : configValue)

    // The style's own entries read text as rich text and mnemonics; some of
    // these are display ids the daemon sent.
    delegate: QQC2.ItemDelegate {
        id: entry

        required property int index

        width: ListView.view ? ListView.view.width : implicitWidth
        highlighted: root.highlightedIndex === index
        Accessible.name: root.textAt(index)
        contentItem: QQC2.Label {
            text: root.textAt(entry.index)
            textFormat: Text.PlainText
            elide: Text.ElideRight
            color: entry.highlighted ? Kirigami.Theme.highlightedTextColor : Kirigami.Theme.textColor
        }
    }

    onActivated: root.valueSelected(currentValue)
    onConfigValueChanged: sync()
    onCountChanged: sync()
    // A rebuilt model resets the selection after this signal has fired.
    onModelChanged: Qt.callLater(sync)
    Component.onCompleted: sync()
}
