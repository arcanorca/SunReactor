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

    // Qt hides the frame it replaced; show it again when the style steps back.
    readonly property bool drawn: style.drawn
    onDrawnChanged: {
        if (!drawn && control.background) {
            control.background.visible = true;
        }
    }

    readonly property list<QtObject> bindings: [
        Binding {
            target: parts.control
            property: "background"
            value: parts.background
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
            value: parts.style.theme.fg
            when: parts.style.drawn
        }
    ]
}
