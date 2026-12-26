/*
 * Weather module, laid out like the current conditions of Plasma's Weather
 * Report: the place, then temperature, a large condition icon and the wind, the
 * sky in words, and what that does to the targets. The daemon's bounded
 * multiplier is stated in words, because "0.88x" is not something to put in
 * front of a user. Shown only when weather is enabled.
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
    style: theme.nativeStyle
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property string domain: settings.domain
    readonly property bool available: (client.isConnected || client.statusStale) && client.weatherEnabled

    readonly property var details: client.weatherDetails
    readonly property string condition: {
        const label = weatherText.conditionLabel(client.weatherCondition);
        return label.length > 0 ? label : Tr.srI18nd(root.domain, "No weather reading");
    }

    readonly property string effect: weatherText.effect(client)

    /*! The other readings, as "name value" pairs. */
    readonly property var extras: weatherText.detailsListInUnit(details, "full", client.isFahrenheit === true)
        .filter(entry => entry.k !== Tr.srI18ndc(domain, "Weather details: apparent temperature", "Feels like")
            && entry.k !== Tr.srI18ndc(domain, "Weather details: wind speed", "Wind"))

    spacing: root.theme.nativeStyle.verticalPadding

    WeatherText {
        id: weatherText
    }

    component Secondary: PlasmaComponents3.Label {
        textFormat: Text.PlainText
        font.pixelSize: root.theme.fontSizeSmall
        color: root.style.secondaryText
        wrapMode: Text.WordWrap
    }

    component Reading: ColumnLayout {
        id: reading

        required property string value
        required property string name

        Layout.fillWidth: true
        Layout.preferredWidth: 1
        spacing: 0

        PlasmaComponents3.Label {
            Layout.fillWidth: true
            horizontalAlignment: Text.AlignHCenter
            visible: reading.value.length > 0
            text: reading.value
            textFormat: Text.PlainText
            font.pixelSize: root.theme.fontSizeHeader
            font.bold: true
            font.features: ({ "tnum": 1 })
            color: root.theme.fg
            elide: Text.ElideRight
        }
        Secondary {
            Layout.fillWidth: true
            horizontalAlignment: Text.AlignHCenter
            visible: reading.value.length > 0
            text: reading.name
        }
    }

    PlasmaComponents3.Label {
        Layout.fillWidth: true
        horizontalAlignment: Text.AlignHCenter
        visible: text.length > 0
        text: root.client.locationCity
        textFormat: Text.PlainText
        font.pixelSize: root.theme.fontSizeHeader
        color: root.theme.fg
        elide: Text.ElideRight
    }

    RowLayout {
        Layout.fillWidth: true
        spacing: root.theme.spacing

        Reading {
            value: root.client.hasTemperature
                ? Format.tempText(root.client.temperatureC, root.client.isFahrenheit) : ""
            name: root.details.feelsLikeC !== undefined
                ? Tr.srI18ndc(root.domain, "Apparent temperature, compact", "Feels like %1°",
                         Format.tempRounded(root.details.feelsLikeC, root.client.isFahrenheit))
                : Tr.srI18nd(root.domain, "Temperature")
        }

        WeatherIcon {
            Layout.alignment: Qt.AlignVCenter
            Layout.preferredWidth: size
            Layout.preferredHeight: size
            size: Math.round(Kirigami.Units.iconSizes.huge * root.theme.scaleFactor)
            theme: root.theme
            condition: root.client.hasWeatherReading ? root.client.weatherCondition : ""
            night: root.client.weatherIsNight
        }

        Reading {
            value: root.details.windSpeedMps !== undefined
                ? Tr.srI18ndc(root.domain, "Wind speed in metres per second", "%1 m/s",
                         Format.number(root.details.windSpeedMps, 1)) : ""
            name: Tr.srI18ndc(root.domain, "Weather details: wind speed", "Wind")
        }
    }

    PlasmaComponents3.Label {
        Layout.fillWidth: true
        horizontalAlignment: Text.AlignHCenter
        text: root.condition
        textFormat: Text.PlainText
        font.pixelSize: root.theme.fontSizeBody
        color: root.theme.fg
        wrapMode: Text.WordWrap
    }

    Secondary {
        Layout.fillWidth: true
        horizontalAlignment: Text.AlignHCenter
        visible: text.length > 0
        text: root.effect
        wrapMode: Text.WordWrap
        elide: Text.ElideNone
    }

    RowLayout {
        Layout.fillWidth: true
        Layout.topMargin: root.theme.spacing
        visible: root.extras.length > 0
        spacing: root.theme.spacing

        Repeater {
            model: root.extras

            delegate: Secondary {
                required property var modelData

                Layout.fillWidth: true
                Layout.preferredWidth: 1
                horizontalAlignment: Text.AlignHCenter
                text: Tr.srI18ndc(root.domain, "Weather reading: its name, then its value", "%1 %2",
                             modelData.k, modelData.v)
            }
        }
    }
}
