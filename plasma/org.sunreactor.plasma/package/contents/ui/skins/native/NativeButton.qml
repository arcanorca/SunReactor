/* PlasmaComponents3.Button, with the native style's frame when it draws one. */

import QtQuick
import org.kde.plasma.components as PlasmaComponents3

PlasmaComponents3.Button {
    id: button

    required property NativeStyle style
    property Component frame: style.buttonBackground

    readonly property ButtonParts parts: ButtonParts {
        control: button
        style: button.style
        frame: button.frame
    }
}
