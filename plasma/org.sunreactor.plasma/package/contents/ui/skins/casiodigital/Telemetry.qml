/*
 * Telemetry, casiodigital: the top of the popup, like the first line of a watch
 * face. The mode is three printed LCD flags (AUTO, MAN, PAUSE; the lit one is the
 * state), the clock in seven segments, and the temperature beside it.
 *
 *   [AUTO]  MAN  PAUSE                     14:32 PM   21 C
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import QtQuick.Layouts
import org.sunreactor.plasma

import "../../engine"
import "../../modules"
import "../../Clock.js" as Clock
import "../../Format.js" as Format
import "Casio.js" as Casio

Item {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property CasioStyle style: CasioStyle {
        theme: root.theme
    }
    readonly property ModeControl control: ModeControl {
        client: root.client
        settings: root.settings
    }
    readonly property bool available: client.isConnected || client.statusStale
    readonly property var clock: Clock.parts(client.nowEpochS)
    readonly property string temperature: client.hasTemperature
        ? Casio.numberText(Format.tempValue(client.temperatureC, client.isFahrenheit), 3) : "---"

    implicitWidth: bezel.implicitWidth
    implicitHeight: bezel.implicitHeight

    CasioBezel {
        id: bezel

        anchors.left: parent.left
        anchors.right: parent.right
        style: root.style

        Flow {
            Layout.preferredWidth: 0
            Layout.fillWidth: true
            spacing: root.style.gap

            CasioFlag {
                style: root.style
                text: Tr.srI18ndc(root.settings.domain, "Watch indicator, very short", "AUTO")
                lit: root.control.choice === "automatic"
            }
            CasioFlag {
                style: root.style
                text: Tr.srI18ndc(root.settings.domain, "Watch indicator, very short", "MAN")
                lit: root.control.choice === "manual"
            }
            CasioFlag {
                style: root.style
                text: Tr.srI18ndc(root.settings.domain, "Watch indicator, very short", "PAUSE")
                lit: root.control.choice === "paused"
            }
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: root.style.gapWide

            RowLayout {
                spacing: root.style.gapWide
                layoutDirection: root.clock.periodFirst ? Qt.RightToLeft : Qt.LeftToRight

                CasioDigits {
                    style: root.style
                    size: root.style.digitMedium
                    text: root.clock.digits.padStart(5, " ")
                    Accessible.name: Format.timeText(root.client.nowEpochS)
                }
                Text {
                    Layout.alignment: Qt.AlignBottom
                    visible: root.clock.period.length > 0
                    text: root.clock.period.toLocaleUpperCase()
                    textFormat: Text.PlainText
                    font: root.style.cap(root.style.sizeCap)
                    color: root.style.inkMuted
                }
            }

            Item {
                Layout.fillWidth: true
            }

            CasioDigits {
                style: root.style
                size: root.style.digitSmall
                text: root.temperature
            }
            Text {
                Layout.alignment: Qt.AlignBottom
                text: (Format.tempUnit(root.client.isFahrenheit)).toLocaleUpperCase()
                textFormat: Text.PlainText
                font: root.style.cap(root.style.sizeCap)
                color: root.style.inkMuted
            }
        }
    }
}
