/* PlasmaComponents3.ToolButton, with the native style's frame when it draws one. */

import QtQuick
import org.kde.plasma.components as PlasmaComponents3

PlasmaComponents3.ToolButton {
    id: button

    required property NativeStyle style

    readonly property ButtonParts parts: ButtonParts {
        control: button
        style: button.style
    }
}
