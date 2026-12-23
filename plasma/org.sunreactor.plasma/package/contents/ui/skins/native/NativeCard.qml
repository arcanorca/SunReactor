/*
 * A group of rows on the native style's card: the module's content in a column,
 * inset when the style draws a card and flush otherwise.
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts

Item {
    id: card

    required property NativeStyle style
    default property alias content: column.data
    property alias spacing: column.spacing

    readonly property bool carded: style.drawn && style.card !== null
    readonly property real padding: carded ? style.cardPadding : 0

    implicitWidth: column.implicitWidth + 2 * padding
    implicitHeight: column.implicitHeight + 2 * padding

    Loader {
        anchors.fill: parent
        sourceComponent: card.carded ? card.style.card : null
    }

    ColumnLayout {
        id: column

        x: card.padding
        y: card.padding
        width: card.width - 2 * card.padding
    }
}
