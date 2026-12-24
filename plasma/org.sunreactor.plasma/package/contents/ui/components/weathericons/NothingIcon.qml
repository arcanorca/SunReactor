/*
 * Nothing OS Weather icons: crisp halftone-dot & red-accent geometric weather
 * assets (skins/nothing/assets/weather/), the same picture at every size.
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

    readonly property bool lightSurface: root.theme.luminance(root.surface) > 0.5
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

    Image {
        anchors.fill: parent
        anchors.margins: root.size <= 36 ? Math.round(root.size * 0.08) : 0
        source: Qt.resolvedUrl("../../skins/nothing/assets/weather/" + root.assetName + (root.lightSurface ? "_light.png" : ".png"))
        fillMode: Image.PreserveAspectFit
        smooth: true
        mipmap: true
    }
}
