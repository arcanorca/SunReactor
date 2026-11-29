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

    mode: cfg ? cfg.themeMode : "follow"
    pinnedId: cfg ? cfg.pinnedTheme : ""
    accentOverride: cfg ? cfg.accentOverride : ""
    densityOverride: cfg ? cfg.densityOverride : ""
    rendererOverride: cfg ? cfg.rendererOverride : ""
    pixelScaleOverride: cfg ? cfg.pixelScaleOverride : 0
    weatherIconStyleOverride: cfg ? cfg.weatherIconStyleOverride : ""
    modulesOverride: cfg ? cfg.moduleOrder : []
    hiddenModules: cfg ? cfg.hiddenModules : []
    uiScaleOverride: cfg ? cfg.uiScale : 0
    xboxDarkModeOverride: cfg ? cfg.xboxDarkMode : false
    nothingLightModeOverride: cfg ? cfg.nothingLightMode : false
    macosLightModeOverride: cfg ? cfg.macosLightMode : false
    braunLightModeOverride: cfg ? cfg.braunLightMode : false
}
