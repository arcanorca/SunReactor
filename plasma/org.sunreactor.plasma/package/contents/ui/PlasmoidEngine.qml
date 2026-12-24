/*
 * A ThemeEngine bound to this plasmoid instance's Appearance settings
 * (main.xml): follow / pin and the local overrides. The panel item and the
 * popup each hold one; they share the client, so a pin is fetched once.
 */

import QtQuick
import org.kde.plasma.plasmoid

import "engine"

ThemeEngine {
    // Plasma adds the main.xml configuration keys dynamically; guard against
    // null when instantiated standalone in offscreen QML tests.
    readonly property var cfg: Plasmoid.configuration // qmllint disable missing-property
    /*! The scale of a popup resize in progress (ScaleResize); 0 = the configured one. */
    property int liveScale: 0

    mode: cfg ? cfg.themeMode : "follow"
    pinnedId: cfg ? cfg.pinnedTheme : ""
    accentOverride: cfg ? cfg.accentOverride : ""
    densityOverride: cfg ? cfg.densityOverride : ""
    rendererOverride: cfg ? cfg.rendererOverride : ""
    pixelScaleOverride: cfg ? cfg.pixelScale : 0
    weatherIconStyleOverride: cfg ? cfg.weatherIconStyle : "auto"
    modulesOverride: cfg ? cfg.moduleOrder : []
    hiddenModules: cfg ? cfg.hiddenModules : []
    uiScaleOverride: liveScale > 0 ? liveScale : (cfg ? cfg.uiScale : 0)
    colorModeOverride: cfg ? cfg.colorMode : "auto"

    Component.onCompleted: migrateColorMode(cfg)
}
