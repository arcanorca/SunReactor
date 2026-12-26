/*
 * Sun times module: today's three turning points, with the day drawn as a
 * track underneath so the current moment has a place. The next event is
 * emphasised; the sky sprite rides the track at its native 16 px. The sun's
 * height is only spelled out when the user asked for it.
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import QtQuick.Layouts
import org.kde.plasma.components as PlasmaComponents3
import org.kde.kirigami as Kirigami
import org.sunreactor.plasma

import "../../engine"
import "../../modules"
import "../../components"
import "../../Format.js" as Format

NativeCard {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings
    style: theme.nativeStyle

    readonly property string domain: settings.domain
    readonly property bool available: (client.isConnected || client.statusStale) && client.sunriseEpochS > 0 && client.sunsetEpochS > 0
    readonly property var longLabels: [Tr.srI18nd(domain, "Sunrise"), Tr.srI18nd(domain, "Solar noon"), Tr.srI18nd(domain, "Sunset")]
    // Three columns: the short words when a long one does not fit its third.
    readonly property bool shortLabels: longLabels.some(
        label => labelMetrics.advanceWidth(label) > (width - 2 * theme.gridUnit) / 3)
    readonly property var entries: [
        { label: shortLabels ? Tr.srI18ndc(domain, "Short legend: sunrise", "Rise") : longLabels[0],
          epoch: client.sunriseEpochS },
        { label: shortLabels ? Tr.srI18ndc(domain, "Short legend: solar noon", "Noon") : longLabels[1],
          epoch: client.solarNoonEpochS },
        { label: shortLabels ? Tr.srI18ndc(domain, "Short legend: sunset", "Set") : longLabels[2],
          epoch: client.sunsetEpochS },
    ]

    FontMetrics {
        id: labelMetrics
        font.family: root.theme.bodyFont
        font.pixelSize: root.theme.fontSizeSmall
    }
    /*! Epoch of the next event still ahead today, or 0 once the day is done. */
    readonly property real nextEpoch: {
        for (const entry of entries) {
            if (entry.epoch > client.nowEpochS) {
                return entry.epoch;
            }
        }
        return 0;
    }
    /*! How far the day has run, 0 at sunrise and 1 at sunset. */
    readonly property real dayProgress: {
        const rise = client.sunriseEpochS;
        const set = client.sunsetEpochS;
        if (rise <= 0 || set <= rise) {
            return 0;
        }
        return Math.max(0, Math.min(1, (client.nowEpochS - rise) / (set - rise)));
    }
    readonly property bool daylight: client.nowEpochS >= client.sunriseEpochS
        && client.nowEpochS < client.sunsetEpochS
    readonly property bool showElevation: settings.showSolarElevation && client.hasSolarElevation

    Layout.fillWidth: true

    Accessible.ignored: true

    ColumnLayout {
        Layout.fillWidth: true
        spacing: root.theme.spacing

        RowLayout {
            Layout.fillWidth: true
            spacing: root.theme.gridUnit

            Repeater {
                model: root.entries

                delegate: ColumnLayout {
                    id: entry

                    required property var modelData
                    readonly property bool isNext: modelData.epoch === root.nextEpoch

                    Layout.fillWidth: true
                    Layout.preferredWidth: 1
                    spacing: 0

                    PlasmaComponents3.Label {
                        Layout.fillWidth: true
                        text: entry.modelData.label
                        textFormat: Text.PlainText
                        wrapMode: Text.Wrap
                        font.family: root.theme.bodyFont
                        font.pixelSize: root.theme.fontSizeSmall
                        color: root.theme.nativeStyle.secondaryText
                        horizontalAlignment: Text.AlignHCenter
                    }

                    PlasmaComponents3.Label {
                        Layout.fillWidth: true
                        text: Format.timeText(entry.modelData.epoch)
                        textFormat: Text.PlainText
                        horizontalAlignment: Text.AlignHCenter
                        font.features: ({ "tnum": 1 })
                        font.family: root.theme.digitsFont
                        font.pixelSize: root.theme.fontSizeBody
                        font.weight: entry.isNext ? Font.Bold : Font.Normal
                        color: root.theme.fg
                    }
                }
            }
        }

        // The day track: sunrise at the left end, sunset at the right.
        Item {
            id: track

            Layout.fillWidth: true
            implicitHeight: Math.round(16 * root.theme.scaleFactor)

            Rectangle {
                anchors.verticalCenter: parent.verticalCenter
                width: parent.width
                height: root.theme.lineWidth * 2
                radius: root.theme.isVector ? height / 2 : 0
                color: root.theme.nativeStyle.separator
            }

            Rectangle {
                anchors.verticalCenter: parent.verticalCenter
                x: root.theme.rightToLeft ? parent.width - width : 0
                width: parent.width * root.dayProgress
                height: root.theme.lineWidth * 2
                radius: root.theme.isVector ? height / 2 : 0
                color: root.daylight ? root.theme.accent : root.theme.nativeStyle.outline
            }

            WeatherIcon {
                // The sprite's native 16 px, on a whole logical pixel.
                size: Math.round(16 * root.theme.scaleFactor)
                x: Math.round((root.theme.rightToLeft ? 1 - root.dayProgress : root.dayProgress) * (track.width - width))
                anchors.verticalCenter: parent.verticalCenter
                theme: root.theme
                condition: "clear"
                night: !root.daylight

                Behavior on x {
                    NumberAnimation { duration: Kirigami.Units.longDuration }
                }
            }
        }

        PlasmaComponents3.Label {
            Layout.fillWidth: true
            visible: root.showElevation
            horizontalAlignment: Text.AlignHCenter
            textFormat: Text.PlainText
            font.family: root.theme.bodyFont
            font.pixelSize: root.theme.fontSizeSmall
            color: root.theme.nativeStyle.secondaryText
            text: root.client.solarElevation >= 0
                ? Tr.srI18ndc(root.domain, "Placeholder is an angle in degrees",
                         "Sun %1° above the horizon", Format.number(root.client.solarElevation, 1))
                : Tr.srI18ndc(root.domain, "Placeholder is an angle in degrees",
                         "Sun %1° below the horizon", Format.number(-root.client.solarElevation, 1))
        }
    }
}
