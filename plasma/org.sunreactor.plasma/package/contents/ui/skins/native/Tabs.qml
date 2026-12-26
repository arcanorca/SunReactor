/*
 * Tab bar of the native renderer, also used without a daemon theme: Plasma's
 * own, with the native style's highlight and colours when it draws them.
 *
 * Contract (every tab bar): `theme`, `tabs` = [{ id, text, hint }] in order
 * (hint "" for none), `current` = the selected id, and the `picked(id)` signal
 * when the user picks a page (click, Space, arrows).
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import org.kde.plasma.components as PlasmaComponents3
import org.kde.kirigami as Kirigami

import "../../engine"
import "../../modules/Modules.js" as Modules

PlasmaComponents3.TabBar {
    id: root

    required property Theme theme
    property var tabs: []
    property string current: ""
    readonly property NativeStyle style: theme.nativeStyle

    signal picked(string id)

    activeFocusOnTab: tabs.length > 1
    Accessible.name: Tr.srI18nd("plasma_applet_org.sunreactor.plasma", "Pages")
    // The layout gives the width. Plasma's own implicit width follows the
    // buttons, whose widths follow the bar: a loop.
    implicitWidth: theme.gridUnit * 10

    Keys.onLeftPressed: root.picked(Modules.step(root.current, -1))
    Keys.onRightPressed: root.picked(Modules.step(root.current, 1))

    Binding {
        target: root
        property: "currentIndex"
        value: root.tabs.findIndex(tab => tab.id === root.current)
    }
    Binding {
        target: root.contentItem
        property: "highlight"
        value: root.style.tabHighlight
        when: root.style.drawn
    }

    Repeater {
        model: root.tabs

        delegate: PlasmaComponents3.TabButton {
            id: tab

            required property var modelData

            text: modelData.hint ? modelData.text + "  " + modelData.hint : modelData.text
            activeFocusOnTab: false
            onClicked: root.picked(tab.modelData.id)

            Accessible.name: modelData.text
            Accessible.description: modelData.hint || ""

            Binding {
                target: tab
                property: "width"
                value: tab.implicitWidth
                when: root.style.drawn && !root.style.tabsFill
            }
            Binding {
                target: tab
                property: "icon.name"
                value: tab.modelData.id === "weather" ? "weather-few-clouds-symbolic" : "brightness-high-symbolic"
                when: root.style.drawn && root.style.tabIcons
            }

            Binding {
                target: tab
                property: "font.weight"
                value: root.style.controlWeight
                when: root.style.drawn
            }

            // Plasma's label takes the system's text colour, which is unreadable
            // on a palette that differs from the system's.
            Binding {
                target: tab.Kirigami.Theme
                property: "inherit"
                value: false
                when: root.style.drawn
            }
            Binding {
                target: tab.Kirigami.Theme
                property: "textColor"
                value: tab.checked ? root.style.currentTabText : root.theme.fg
                when: root.style.drawn
            }
        }
    }
}
