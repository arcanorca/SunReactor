/*
 * A thin dark edge behind a picture whose white clouds would vanish on a pale
 * surface: its silhouette one device pixel to each side. Declare it before the
 * picture, with the same geometry.
 */

pragma ComponentBehavior: Bound

import QtQuick
import org.kde.kirigami as Kirigami

Item {
    id: root

    required property url source
    required property var theme
    /*! What the picture sits on; the theme's own ground never gets an edge. */
    required property color surface

    Repeater {
        model: !Qt.colorEqual(root.surface, root.theme.bg) && root.theme.luminance(root.surface) > 0.1
            ? [[-1, -1], [0, -1], [1, -1], [-1, 0], [1, 0], [-1, 1], [0, 1], [1, 1]] : []

        delegate: Kirigami.Icon {
            required property var modelData

            x: modelData[0] / root.theme.grid.devicePixelRatio
            y: modelData[1] / root.theme.grid.devicePixelRatio
            width: root.width
            height: root.height
            source: root.source
            roundToIconSize: false
            isMask: true
            color: "#1b2632"
        }
    }
}
