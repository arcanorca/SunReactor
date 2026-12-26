/*
 * Forecast module: the next few intervals the daemon already fetched for its
 * own policy. Same sprites as the panel, so the strip reads at a glance.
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
import "../../modules/ForecastRules.js" as ForecastRules

NativeCard {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings
    style: theme.nativeStyle

    /*! How many intervals to show; five fits the popup at its narrowest. */
    property int slots: 5

    readonly property var points: ForecastRules.upcoming(client.forecast, client.nowEpochS, slots)

    readonly property bool available: (client.isConnected || client.statusStale) && client.weatherEnabled && points.length > 0

    Layout.fillWidth: true

    Accessible.ignored: true

    RowLayout {
        Layout.fillWidth: true
        spacing: root.theme.spacing

        Repeater {
            model: root.points

            delegate: ColumnLayout {
                id: slot

                required property var modelData

                Layout.fillWidth: true
                Layout.preferredWidth: 1
                spacing: 0

                PlasmaComponents3.Label {
                    Layout.fillWidth: true
                    horizontalAlignment: Text.AlignHCenter
                    text: Format.timeText(slot.modelData.epochS)
                    textFormat: Text.PlainText
                    font.features: ({ "tnum": 1 })
                    font.family: root.theme.digitsFont
                    font.pixelSize: root.theme.fontSizeSmall
                    color: root.theme.nativeStyle.secondaryText
                    elide: Text.ElideRight
                }

                WeatherIcon {
                    Layout.alignment: Qt.AlignHCenter
                    Layout.preferredWidth: Math.round(Kirigami.Units.iconSizes.medium * root.theme.scaleFactor)
                    Layout.preferredHeight: Layout.preferredWidth
                    theme: root.theme
                    condition: slot.modelData.condition
                    night: slot.modelData.isNight
                }

                PlasmaComponents3.Label {
                    Layout.fillWidth: true
                    horizontalAlignment: Text.AlignHCenter
                    text: Tr.srI18ndc(root.settings.domain,
                                 "Temperature in degrees, compact", "%1°",
                                 Format.tempRounded(slot.modelData.temperatureC, root.client.isFahrenheit))
                    textFormat: Text.PlainText
                    font.features: ({ "tnum": 1 })
                    font.family: root.theme.digitsFont
                    font.pixelSize: root.theme.fontSizeBody
                    color: root.theme.fg
                }
            }
        }
    }
}
