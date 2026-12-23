/*
 * Gives a Plasma button the native style's frame and text colour while the
 * style draws its own parts; leaves it untouched otherwise.
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T
import org.kde.kirigami as Kirigami

QtObject {
    id: parts

    required property T.AbstractButton control
    required property NativeStyle style
    property Component frame: style.buttonBackground

    readonly property Loader background: Loader {
        readonly property var host: parts.control

        sourceComponent: parts.style.drawn ? parts.frame : null
    }

    // Qt hides a frame it replaces and never shows it again: whichever is now
    // in place is made visible.
    readonly property bool drawn: style.drawn
    function reveal(): void {
        if (control.background) {
            control.background.visible = true;
        }
    }
    onDrawnChanged: Qt.callLater(reveal)
    Component.onCompleted: Qt.callLater(reveal)

    readonly property list<QtObject> bindings: [
        Binding {
            target: parts.control
            property: "background"
            value: parts.background
            when: parts.style.drawn
        },
        Binding {
            target: parts.control
            property: "font.weight"
            value: parts.style.controlWeight
            when: parts.style.drawn
        },
        Binding {
            target: parts.control
            property: "horizontalPadding"
            value: parts.style.horizontalPadding
            when: parts.style.drawn
        },
        Binding {
            target: parts.control
            property: "verticalPadding"
            value: parts.style.verticalPadding
            when: parts.style.drawn
        },
        Binding {
            target: parts.control.Kirigami.Theme
            property: "inherit"
            value: false
            when: parts.style.drawn
        },
        Binding {
            target: parts.control.Kirigami.Theme
            property: "textColor"
            value: parts.control.checked || parts.control.down
                ? parts.style.checkedText : parts.style.theme.fg
            when: parts.style.drawn
        }
    ]
}
