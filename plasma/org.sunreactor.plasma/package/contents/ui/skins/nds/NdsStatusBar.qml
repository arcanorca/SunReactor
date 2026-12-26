/*
 * The Nintendo DS console's status bar: ascending pixel signal bars (proximity
 * to configured max brightness), optional state word (telemetry only), solar-
 * synced pixel battery (charges sunrise->sunset, drains to 0 before sunrise)
 * and clock on the right, sitting cleanly inside the sky screen.
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import QtQuick.Layouts
import org.sunreactor.plasma

import "../../engine"
import "../../Clock.js" as Clock
import "../../Format.js" as Format
import "NdsStatusRules.js" as StatusRules

RowLayout {
    id: root

    required property Theme theme
    required property NdsStyle style
    required property SunReactorClient client
    /*! Ink for the clock and status text. */
    property color ink: onAccentBar ? style.barInk : style.ink
    /*! True when sitting inside the colored IPL top status bar. */
    property bool onAccentBar: false
    /*! Bright IPL top bars (e.g. Yellow, Lime, Orange, Pink) need dark-framed battery contrast. */
    readonly property bool lightAccentBar: onAccentBar && style.lightBar
    /*! Show the daemon's state word between the signal bars and the battery. */
    property bool showState: false

    readonly property string clock: Format.timeText(client.nowEpochS)
    // Digits are sprites; the day period is text, on the side the locale puts it.
    readonly property var time: Clock.parts(client.nowEpochS)
    readonly property string clockDigitsPart: time.hour === "" ? "" : time.digits
    readonly property var clockGlyphList: {
        const list = [];
        for (let i = 0; i < root.clockDigitsPart.length; ++i) {
            list.push(root.clockDigitsPart[i]);
        }
        return list;
    }
    readonly property bool useDarkBarSprites: !root.onAccentBar || root.lightAccentBar
    readonly property int signalLevel: StatusRules.signalBars(
        client.isConnected || client.statusStale, client.monitors, client.globalPercent)
    readonly property int batteryLevel: StatusRules.solarBatteryLevel(
        client.isConnected || client.statusStale, client.nowEpochS, client.sunriseEpochS, client.sunsetEpochS, client.isDaylight)
    readonly property string stateWord: {
        switch (client.mode) {
        case SunReactorClient.Offline:
            return Tr.srI18ndc("plasma_applet_org.sunreactor.plasma", "Daemon state in the status bar", "Offline");
        case SunReactorClient.Paused:
            return Tr.srI18ndc("plasma_applet_org.sunreactor.plasma", "Daemon state in the status bar", "Paused");
        case SunReactorClient.Manual:
            return Tr.srI18ndc("plasma_applet_org.sunreactor.plasma", "Daemon state in the status bar", "Manual");
        case SunReactorClient.IdleDimmed:
            return Tr.srI18ndc("plasma_applet_org.sunreactor.plasma", "Daemon state in the status bar", "Idle");
        default:
            return Tr.srI18ndc("plasma_applet_org.sunreactor.plasma", "Daemon state in the status bar", "Live");
        }
    }

    spacing: Math.round(style.gu * 0.42)
    implicitHeight: Math.round(style.gu * 1.2)

    Accessible.role: Accessible.StaticText
    Accessible.name: (showState || onAccentBar ? stateWord + " " : "") + clock

    Text {
        textFormat: Text.PlainText
        visible: root.showState || root.onAccentBar
        Layout.alignment: Qt.AlignVCenter
        text: root.stateWord
        font.family: root.style.family
        font.weight: Font.Bold
        font.pixelSize: Math.round(root.style.gu * 0.62)
        color: root.onAccentBar ? root.ink : root.theme.stateColor(root.client.mode)
    }

    Item { Layout.fillWidth: true }

    Image {
        Layout.alignment: Qt.AlignVCenter
        Layout.preferredWidth: 16
        Layout.preferredHeight: 12
        source: Qt.resolvedUrl(root.signalLevel < 0
            ? (root.useDarkBarSprites && !root.onAccentBar ? "assets/ds_signal_off.png" : "assets/ds_bar_signal_off.png")
            : ((root.useDarkBarSprites && !root.onAccentBar ? "assets/ds_signal_" : "assets/ds_bar_signal_") + root.signalLevel + ".png"))
        fillMode: Image.PreserveAspectFit
        smooth: false
    }

    Image {
        Layout.alignment: Qt.AlignVCenter
        Layout.preferredWidth: 25
        Layout.preferredHeight: 12
        source: Qt.resolvedUrl(root.batteryLevel < 0
            ? (root.onAccentBar && !root.lightAccentBar ? "assets/ds_bar_battery_off.png" : "assets/ds_battery_off.png")
            : ((root.onAccentBar && !root.lightAccentBar ? "assets/ds_bar_battery_" : "assets/ds_battery_") + root.batteryLevel + ".png"))
        fillMode: Image.PreserveAspectFit
        smooth: false
    }

    Row {
        Layout.alignment: Qt.AlignVCenter
        spacing: root.spacing
        layoutDirection: root.time.periodFirst ? Qt.RightToLeft : Qt.LeftToRight

        Row {
            visible: root.clockGlyphList.length > 0
            anchors.verticalCenter: parent.verticalCenter
            spacing: 2

            Repeater {
                model: root.clockGlyphList

                delegate: Image {
                    required property string modelData
                    readonly property string glyphKey: modelData === ":" ? "colon" : modelData

                    width: 8
                    height: 10
                    anchors.verticalCenter: parent ? parent.verticalCenter : undefined
                    source: Qt.resolvedUrl("assets/ds_cal_" + glyphKey + (root.useDarkBarSprites ? "_dark.png" : ".png"))
                    fillMode: Image.PreserveAspectFit
                    smooth: false
                }
            }
        }

        Text {
            textFormat: Text.PlainText
            visible: root.time.period.length > 0
            anchors.verticalCenter: parent.verticalCenter
            text: root.time.period
            font.family: root.style.family
            font.weight: Font.Bold
            font.pixelSize: Math.round(root.style.gu * 0.64)
            color: root.ink
        }
    }
}
