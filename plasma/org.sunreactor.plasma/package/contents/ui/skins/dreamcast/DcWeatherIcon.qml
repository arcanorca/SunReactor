/*
 * The skin's weather objects (assets/weather, rendered by tools/dreamcast).
 * Below 16 logical px the generic glyph stays readable.
 */

pragma ComponentBehavior: Bound

import QtQuick

import "../../engine"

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
        case "partly_cloudy": return night ? "partly_night" : "partly_day";
        case "cloudy":
        case "drizzle":
        case "rain":
        case "heavy_rain":
        case "thunderstorm":
        case "snow":
        case "mist":
        case "fog":
        case "atmospheric": return condition;
        default: return "unknown";
        }
    }

    Image {
        visible: root.size >= 16
        anchors.fill: parent
        source: Qt.resolvedUrl("assets/weather/" + root.assetName + ".png")
        // Scaled once, to the exact device size: sharp at every ratio.
        sourceSize: Qt.size(Math.round(root.size * root.theme.grid.devicePixelRatio),
                            Math.round(root.size * root.theme.grid.devicePixelRatio))
    }
    WeatherGlyph {
        anchors.centerIn: parent
        visible: root.size < 16
        condition: root.condition
        night: root.night
        glyphStyle: "solid"
        inks: root.theme.glyphColours(root.surface, root.ink)
        size: Math.round(root.size)
    }
}
