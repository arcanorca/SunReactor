/*
 * PlasmaComponents3.Slider, with the native style's groove and handle when it
 * draws them. Keys, wheel and accessibility stay Plasma's.
 */

pragma ComponentBehavior: Bound

import QtQuick
import org.kde.plasma.components as PlasmaComponents3

PlasmaComponents3.Slider {
    id: control

    required property NativeStyle style

    readonly property Loader drawnGroove: Loader {
        readonly property var host: control

        x: control.leftPadding
        y: control.topPadding + Math.round((control.availableHeight - height) / 2)
        width: control.availableWidth
        sourceComponent: control.style.drawn ? control.style.sliderGroove : null
    }
    readonly property Loader drawnHandle: Loader {
        readonly property var host: control

        x: control.leftPadding + Math.round(control.visualPosition * (control.availableWidth - width))
        y: control.topPadding + Math.round((control.availableHeight - height) / 2)
        sourceComponent: control.style.drawn ? control.style.sliderHandle : null
    }

    // Qt hides the items it replaced; show them again when the style steps back.
    readonly property bool drawn: style.drawn
    onDrawnChanged: {
        if (!drawn) {
            control.background.visible = true;
            control.handle.visible = true;
        }
    }

    Binding {
        target: control
        property: "background"
        value: control.drawnGroove
        when: control.style.drawn
    }
    Binding {
        target: control
        property: "handle"
        value: control.drawnHandle
        when: control.style.drawn
    }
}
