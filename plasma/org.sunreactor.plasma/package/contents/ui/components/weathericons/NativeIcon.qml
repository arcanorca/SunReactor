/*
 * The native renderer's weather icon: the system icon theme's weather-* icons,
 * as Plasma's Weather Report shows them.
 */

pragma ComponentBehavior: Bound

import QtQuick
import org.kde.kirigami as Kirigami

import "../../Icons.js" as Icons

Kirigami.Icon {
    id: root

    required property string condition
    required property bool night
    required property var theme
    property real size: 22
    property color surface: theme.bg
    property color ink: theme.fg

    implicitWidth: size
    implicitHeight: size
    width: size
    height: size

    source: {
        const name = Icons.themeIcon(condition, night);
        return theme.nativeStyle.symbolicWeather ? name : name.replace("-symbolic", "");
    }
    // Symbolic icons take the colour of the surface they sit on.
    isMask: theme.nativeStyle.symbolicWeather
    color: isMask ? ink : "transparent"
}
