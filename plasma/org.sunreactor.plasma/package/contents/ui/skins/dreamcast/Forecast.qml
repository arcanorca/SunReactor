/* The next intervals: objects standing on one bar of the settings screen, hour and temperature on it. */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import QtQuick.Layouts
import org.sunreactor.plasma

import "../../engine"
import "../../modules"
import "../../components/weathericons"
import "../../Format.js" as Format
import "../../modules/ForecastRules.js" as ForecastRules

ColumnLayout {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property string domain: settings.domain
    readonly property DcStyle style: DcStyle {
        theme: root.theme
    }

    /*! The first five intervals after now. */
    readonly property var points: ForecastRules.upcoming(client.forecast, client.nowEpochS, 5)
    readonly property bool available: (client.isConnected || client.statusStale) && client.weatherEnabled && points.length > 0

    /*! Whether an instant falls outside the daylight hours of the sun times. */
    function isNight(epochS) {
        const rise = client.sunriseEpochS;
        const set = client.sunsetEpochS;
        if (!(rise > 0) || !(set > 0)) {
            return false;
        }
        return epochS < rise || epochS > set;
    }

    readonly property real objectSide: style.snap(style.unit * 2.9)
    spacing: 0

    Item {
        Layout.fillWidth: true
        implicitHeight: plate.y + plate.height



        Rectangle {
            id: plate

            y: root.style.snap(root.objectSide * 0.86)
            width: parent.width
            height: 48 * root.style.px + root.style.gap2
            radius: 5 * root.style.px
            color: root.style.bar
        }
        Row {
            id: row

            Repeater {
                model: root.points

                delegate: Item {
                    id: slot

                    required property var modelData

                    width: plate.width / Math.max(1, root.points.length)
                    height: plate.y + plate.height

                    ThemedWeatherIcon {
                        theme: root.theme
                        x: root.style.snap((slot.width - width) / 2)
                        // See-through, as the menu's objects are until they are chosen.
                        opacity: 0.88
                        size: root.objectSide
                        condition: slot.modelData.condition
                        night: root.isNight(slot.modelData.epochS)
                        DcWeatherIcon {
                            anchors.centerIn: parent
                            theme: root.theme
                            size: root.objectSide
                            condition: slot.modelData.condition
                            night: root.isNight(slot.modelData.epochS)
                        }
                    }
                    DcText {
                        id: hour
                        x: root.style.snap((slot.width - width) / 2)
                        y: root.style.snap(plate.y + root.style.gap2 / 2 + 24 * root.style.px)
                        style: root.style
                        text: Format.timeShortText(slot.modelData.epochS)
                    }
                    DcText {
                        x: root.style.snap((slot.width - width) / 2)
                        y: root.style.snap(plate.y + root.style.gap2 / 2)
                        style: root.style
                        text: Tr.srI18ndc(root.domain, "Temperature in degrees, compact", "%1°",
                                     Format.tempRounded(slot.modelData.temperatureC, root.client.isFahrenheit))
                    }
                }
            }
        }
    }
}
