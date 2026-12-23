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

    /*! The panel may ask before the theme's style object has loaded. */
    readonly property bool symbolic: theme.nativeStyle !== null && theme.nativeStyle.symbolicWeather

    source: {
        const name = Icons.themeIcon(condition, night);
        return symbolic ? name : name.replace("-symbolic", "");
    }
    // Symbolic icons take the colour of the surface they sit on.
    isMask: symbolic
    color: isMask ? ink : "transparent"
}
