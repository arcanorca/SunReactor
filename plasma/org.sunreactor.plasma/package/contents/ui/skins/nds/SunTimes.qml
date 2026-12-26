/*
 * Nintendo DS touch screen, sun times: a white pill under the forecast with
 * sunrise, solar noon and sunset - each a small orange sun and its time in the
 * console's rounded digits - the next one in DS blue. Module contract:
 * modules/Modules.js.
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import org.sunreactor.plasma

import "../../components"
import "../../engine"
import "../../modules"
import "../../Format.js" as Format

Item {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property NdsStyle style: NdsStyle {
        theme: root.theme
    }
    readonly property string domain: settings.domain
    readonly property bool available: (client.isConnected || client.statusStale) && client.sunriseEpochS > 0 && client.sunsetEpochS > 0
    readonly property var entries: [
        { label: Tr.srI18ndc(domain, "Sunrise, compact", "Rise"), epoch: client.sunriseEpochS,
          spoken: Tr.srI18ndc(domain, "Sun times: sunrise, then the time", "Rise %1", Format.timeText(client.sunriseEpochS)) },
        { label: Tr.srI18ndc(domain, "Solar noon, compact", "Noon"), epoch: client.solarNoonEpochS,
          spoken: Tr.srI18ndc(domain, "Sun times: solar noon, then the time", "Noon %1", Format.timeText(client.solarNoonEpochS)) },
        { label: Tr.srI18ndc(domain, "Sunset, compact", "Set"), epoch: client.sunsetEpochS,
          spoken: Tr.srI18ndc(domain, "Sun times: sunset, then the time", "Set %1", Format.timeText(client.sunsetEpochS)) }
    ]
    readonly property real nextEpoch: {
        for (const entry of entries) {
            if (entry.epoch > client.nowEpochS) {
                return entry.epoch;
            }
        }
        return 0;
    }

    // One time that does not fit puts all of them in 24 hours.
    property var cramped: ({})
    readonly property bool terse: Object.values(cramped).indexOf(true) >= 0

    readonly property real pillH: Math.round(style.gu * 1.9)

    implicitHeight: pill.height

    Accessible.role: Accessible.StaticText
    Accessible.name: entries.map(e => e.spoken).join(", ")

    NdsPanel {
        id: pill

        style: root.style
        kind: "panel"
        width: root.width
        height: root.pillH

        Row {
            anchors.fill: parent

            Repeater {
                model: root.entries

                delegate: Item {
                    id: column

                    required property var modelData
                    required property int index

                    readonly property bool isNext: modelData.epoch === root.nextEpoch

                    width: pill.width / root.entries.length
                    height: pill.height

                    Accessible.role: Accessible.ListItem
                    Accessible.name: modelData.spoken

                    Row {
                        anchors.centerIn: parent
                        spacing: Math.round(root.style.gu * 0.22)

                        Rectangle {
                            anchors.verticalCenter: parent.verticalCenter
                            width: Math.round(root.style.gu * 0.4)
                            height: width
                            radius: 0
                            color: root.style.orange
                        }
                        Text {
                            id: legend
                            anchors.verticalCenter: parent.verticalCenter
                            text: column.modelData.label
                            textFormat: Text.PlainText
                            font.family: root.style.family
                            font.pixelSize: Math.round(root.style.gu * 0.58)
                            color: root.style.muted
                        }
                        ClockText {
                            anchors.verticalCenter: parent.verticalCenter
                            epochS: column.modelData.epoch
                            // The pill is one line high.
                            stackable: false
                            terse: root.terse
                            onFormChanged: root.cramped = Object.assign({}, root.cramped, { [column.index]: form !== "full" })
                            room: column.width - legend.implicitWidth - root.style.gu * 1.1
                            font.family: root.style.family
                            font.weight: Font.Bold
                            font.pixelSize: Math.round(root.style.gu * 0.76)
                            color: column.isNext ? root.style.accentInk : root.style.ink
                        }
                    }
                }
            }
        }
    }
}
