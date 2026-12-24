/*
 * Wii Forecast Channel glossy 3D weather icons, backed by pre-rendered HiDPI
 * assets in skins/wii/assets/weather/, the same picture at every size.
 */

pragma ComponentBehavior: Bound

import QtQuick

Item {
    id: root

    required property string condition
    required property bool night
    required property var theme
    property real size: 22
    property color surface: theme.bg
    property color ink: theme.fg

    width: size
    height: size
    implicitWidth: size
    implicitHeight: size

    readonly property string assetName: {
        switch (condition) {
        case "clear": return night ? "clear_night" : "clear_day";
        case "partly_cloudy": return night ? "partly_cloudy_night" : "partly_cloudy_day";
        case "cloudy": return "cloudy";
        case "drizzle": return "drizzle";
        case "rain": return "rain";
        case "heavy_rain": return "heavy_rain";
        case "thunderstorm": return "thunderstorm";
        case "snow": return "snow";
        case "mist": return "mist";
        case "atmospheric": return "atmospheric";
        case "fog": return "fog";
        default: return "unknown";
        }
    }

    readonly property url source: Qt.resolvedUrl("../../skins/wii/assets/weather/" + assetName + ".png")

    ArtRim {
        anchors.fill: parent
        source: root.source
        theme: root.theme
        surface: root.surface
    }

    Image {
        anchors.fill: parent
        source: root.source
        fillMode: Image.PreserveAspectFit
        smooth: true
        mipmap: true
    }
}
