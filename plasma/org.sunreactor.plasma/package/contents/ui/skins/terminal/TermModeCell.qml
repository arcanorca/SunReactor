/*
 * One choice of a TermModeScope: the cursor's caret, the bracketed label (the
 * lit one in inverse video), and the arrow of Paused. Columns are counted from
 * the cell's left edge; the skin places the cell.
 */

pragma ComponentBehavior: Bound

import QtQuick

Item {
    id: cell

    required property TermModeScope scope
    required property TermMetrics tm
    required property var modelData
    required property int index

    /*! The bracketed label as the skin writes it. */
    required property string text
    /*! Columns before the label that belong to the cell. */
    property int lead: 0
    /*! The caret and its column (negative: left of the cell). */
    required property string caret
    property int caretColumn: 0
    /*! Columns between the label and the arrow. */
    property int arrowGap: 1

    readonly property string choiceId: modelData.id
    readonly property bool lit: scope.control.choice === choiceId
    readonly property bool call: choiceId === "automatic" && scope.control.choice !== ""
        && scope.control.choice !== "automatic"
    readonly property bool here: scope.activeFocus && scope.cursor === index
    readonly property color tone: choiceId === "automatic" ? scope.theme.success : scope.theme.warning
    readonly property int labelEnd: lead + tm.len(text)

    width: tm.cx(labelEnd + (choiceId === "paused" ? arrowGap + 1 : 0))
    height: tm.ch

    Accessible.role: Accessible.RadioButton
    Accessible.name: modelData.label
    Accessible.description: modelData.tip
    Accessible.checkable: true
    Accessible.checked: lit
    Accessible.onPressAction: scope.pick(index)

    TermText {
        tm: cell.tm
        x: cell.tm.cx(cell.caretColumn)
        visible: cell.here
        value: cell.caret
        strong: true
        color: cell.scope.theme.accent
    }

    TermText {
        tm: cell.tm
        x: cell.tm.cx(cell.lead)
        value: cell.text
        strong: cell.lit || cell.call || cell.here
        color: cell.lit ? cell.scope.theme.onColor(cell.tone)
            : (cell.call ? cell.scope.theme.accent : (cell.here ? cell.scope.theme.fg : cell.scope.theme.textMuted))
        inverse: cell.lit
        inverseColor: cell.tone
    }

    TermText {
        visible: cell.choiceId === "paused"
        tm: cell.tm
        x: cell.tm.cx(cell.labelEnd + cell.arrowGap)
        value: "▾"
        color: cell.here ? cell.scope.theme.fg : cell.scope.theme.textMuted
    }

    MouseArea {
        anchors.fill: parent
        cursorShape: Qt.PointingHandCursor
        onClicked: {
            cell.scope.forceActiveFocus(Qt.MouseFocusReason);
            cell.scope.pick(cell.index);
        }
    }

    // The arrow has its own hit area: a click there opens the durations.
    MouseArea {
        visible: cell.choiceId === "paused"
        x: cell.tm.cx(cell.labelEnd)
        width: cell.tm.cx(cell.arrowGap + 1)
        height: cell.tm.ch
        cursorShape: Qt.PointingHandCursor
        onClicked: {
            cell.scope.forceActiveFocus(Qt.MouseFocusReason);
            cell.scope.openDurations(cell);
        }
    }
}
