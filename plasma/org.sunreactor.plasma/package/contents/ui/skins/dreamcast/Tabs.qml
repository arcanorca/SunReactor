/*
 * The header: the spiral and the clock on the grey band, as on the console; under its
 * hard edge the pages as the menu's pills, on the water.
 */

pragma ComponentBehavior: Bound

import QtQuick
import org.sunreactor.plasma

import "../../engine"
import "../../modules/Modules.js" as Modules

FocusScope {
    id: root

    required property Theme theme
    property SunReactorClient client: null
    property var tabs: []
    property string current: ""

    signal picked(string id)

    readonly property DcStyle style: DcStyle {
        theme: root.theme
    }
    /*! The lamp and the theme button stand on the band (FullRepresentation). */
    readonly property real chromeHeight: style.bandHeight

    implicitWidth: tabRow.implicitWidth
    implicitHeight: tabRow.y + tabRow.implicitHeight
    activeFocusOnTab: tabs.length > 1

    Accessible.role: Accessible.PageTabList

    Keys.onLeftPressed: root.picked(Modules.step(root.current, -1))
    Keys.onRightPressed: root.picked(Modules.step(root.current, 1))

    Image {
        x: root.style.gap
        y: root.style.snap((root.style.bandHeight - height) / 2)
        width: root.style.snap(root.style.unit * 1.35)
        height: width
        sourceSize: Qt.size(Math.round(width * root.style.dpr), Math.round(width * root.style.dpr))
        source: Qt.resolvedUrl("assets/swirl.svg")
    }
    DcClock {
        x: root.style.snap(root.width - width - root.style.gap2)
        y: root.style.snap((root.style.bandHeight - height) / 2 + root.style.px)
        style: root.style
        epochS: root.client ? root.client.nowEpochS : 0
    }

    Row {
        id: tabRow

        // The hint is for a wide header only: the weather page says it large.
        readonly property bool hints: {
            let w = 0;
            for (const t of root.tabs) {
                w += (t.text.length * (root.style.draws(t.text) ? 11 : 14) + (t.hint ? t.hint.length : 0) * 11) * root.style.px + root.style.unit * 1.8;
            }
            return w < root.width;
        }

        y: root.style.bandHeight + root.style.gap2
        spacing: root.style.gap2

        Repeater {
            model: root.tabs

            delegate: DcPill {
                id: tab

                required property var modelData
                required property int index

                style: root.style
                label: modelData.text
                hint: tabRow.hints ? modelData.hint || "" : ""
                tone: index === 0 ? root.style.orange : root.style.blue
                current: modelData.id === root.current
                focused: current && root.activeFocus
                activeFocusOnTab: false

                Accessible.role: Accessible.PageTab
                Accessible.name: modelData.text
                Accessible.description: modelData.hint || ""
                Accessible.checkable: true
                Accessible.checked: tab.current
                Accessible.onPressAction: root.picked(tab.modelData.id)

                onClicked: root.picked(tab.modelData.id)
            }
        }
    }
}
