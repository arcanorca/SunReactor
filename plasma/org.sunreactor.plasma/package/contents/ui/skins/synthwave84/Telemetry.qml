/*
 * Telemetry, synthwave84: the status line above the tabs.
 *
 *   ● LIVE   MI 39   LEN 48                        15 °C   14:30
 *
 * A glowing lamp in the daemon's state colour and the state word, one channel
 * readout per display (short caps name in cyan, tabular value), the outside
 * temperature and the daemon's clock at the right. A neon hairline closes it.
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import org.sunreactor.plasma

import "../../engine"
import "../../modules" as Mod
import "../../Format.js" as Format
import "../../modules/DayCurve.js" as DayCurve
import "../instrument" as Instrument
import "../../components"

ColumnLayout {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property Mod.ModuleSettings settings

    readonly property string domain: settings.domain
    readonly property SynthStyle style: SynthStyle {
        theme: root.theme
    }
    readonly property bool available: client.isConnected || client.statusStale

    readonly property color tone: {
        switch (client.mode) {
        case SunReactorClient.Offline:
            return style.red;
        case SunReactorClient.Paused:
        case SunReactorClient.Manual:
            return style.yellow;
        case SunReactorClient.IdleDimmed:
            return style.cyan;
        default:
            return style.mint;
        }
    }

    readonly property string stateText: stateWords.label(client.mode)

    StateText {
        id: stateWords
    }

    spacing: style.gap

    Accessible.role: Accessible.StaticText
    Accessible.name: {
        const parts = [stateText];
        for (const monitor of client.monitors) {
            parts.push(DayCurve.shortName(monitor.logicalId) + " "
                       + (monitor.appliedPercent >= 0 ? Format.percent(monitor.appliedPercent) : "—"));
        }
        if (client.hasTemperature) {
            parts.push(Format.tempText(client.temperatureC, client.isFahrenheit));
        }
        parts.push(Format.timeText(client.nowEpochS));
        return parts.join(", ");
    }

    // The margin above the status line: the popup's top edge is the frame.
    Item {
        Layout.preferredHeight: root.style.gap2
    }

    // A flow, not a row: with many displays the readouts wrap onto a second line
    // rather than push the clock off the strip.
    Flow {
        // A wrapping container asks for no width of its own: a fractional
        // sum of its children would only fight the pixel-snapped allocation.
        Layout.preferredWidth: 0
        Layout.fillWidth: true
        spacing: root.style.gap2

        // The lamp and the state word.
        Item {
            id: lampSlot

            Layout.alignment: Qt.AlignVCenter
            implicitWidth: lamp.width + root.style.gap
            implicitHeight: lampLabel.implicitHeight

            Rectangle {
                id: lamp

                x: 0
                anchors.verticalCenter: parent.verticalCenter
                width: root.style.snap(root.style.sizeLabel * 0.62)
                height: width
                radius: width / 2
                color: root.tone
            }
            Instrument.Glow {
                anchors.fill: lamp
                source: lamp
                strength: root.style.glow
                tint: root.tone
            }
        }

        Text {
            id: lampLabel

            Layout.alignment: Qt.AlignVCenter
            text: root.stateText.toLocaleUpperCase()
            textFormat: Text.PlainText
            font: root.style.labelFont
            color: root.tone
        }

        // One readout per display.
        Repeater {
            model: (root.client.isConnected || root.client.statusStale) ? root.client.monitors : []

            delegate: RowLayout {
                id: readout

                required property var modelData

                spacing: root.style.gap

                Text {
                    text: (DayCurve.shortName(readout.modelData.logicalId)).toLocaleUpperCase()
                    textFormat: Text.PlainText
                    font: root.style.labelFont
                    color: root.style.cyan
                }
                Text {
                    text: readout.modelData.appliedPercent >= 0 ? Format.percent(readout.modelData.appliedPercent) : "—"
                    textFormat: Text.PlainText
                    font: root.style.dataFont
                    color: root.style.ink
                }
            }
        }

        Text {
            visible: root.client.hasTemperature
            text: Format.tempRounded(root.client.temperatureC, root.client.isFahrenheit) + " " + Format.tempUnit(root.client.isFahrenheit)
            textFormat: Text.PlainText
            font: root.style.dataFont
            color: root.style.ink
        }

        Text {
            text: Format.timeText(root.client.nowEpochS)
            textFormat: Text.PlainText
            font: root.style.dataFont
            color: root.style.pink
        }
    }

    // The neon hairline that closes the status line.
    Rectangle {
        Layout.fillWidth: true
        implicitHeight: root.style.hairline
        color: root.style.alpha(root.style.cyan, 0.4)
    }
}
