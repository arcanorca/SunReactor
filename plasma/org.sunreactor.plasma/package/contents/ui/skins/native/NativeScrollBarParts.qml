/*
 * Gives a page's Plasma scrollbar the native style's handle while the style
 * draws its own parts; leaves it untouched otherwise.
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T

QtObject {
    id: parts

    required property T.ScrollBar control
    required property NativeStyle style

    readonly property bool drawn: style.drawn && style.scrollHandle !== null

    readonly property Loader handle: Loader {
        sourceComponent: parts.drawn ? parts.style.scrollHandle : null
    }

    // Qt hides an item it replaces and never shows it again: whichever handle
    // is now in place is made visible.
    function reveal(): void {
        if (control.contentItem) {
            control.contentItem.visible = true;
        }
    }
    onDrawnChanged: Qt.callLater(reveal)
    Component.onCompleted: Qt.callLater(reveal)

    readonly property list<QtObject> bindings: [
        Binding {
            target: parts.control
            property: "contentItem"
            value: parts.handle
            when: parts.drawn
        },
        // The handle stands alone: Plasma's track belongs to Plasma's handle.
        Binding {
            target: parts.control.background
            property: "opacity"
            value: 0
            when: parts.drawn && parts.control.background !== null
        }
    ]
}
