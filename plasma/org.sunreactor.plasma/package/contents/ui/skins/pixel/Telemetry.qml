/*
 * Pixel Telemetry: the status line as the machine's own top bar - the state on
 * the left (the C64 keeps its blinking block cursor), clock and temperature on
 * the right. Module contract: modules/Modules.js.
 */

pragma ComponentBehavior: Bound

import QtQuick
import org.sunreactor.plasma

import "../../engine"
import "../../modules"
import "../../Format.js" as Format
import "PixelFormat.js" as PixelFormat
import "../../components"

Item {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property bool available: client.isConnected || client.statusStale
    readonly property string stateText: stateWords.label(client.mode)
    readonly property string rightText: [PixelFormat.time(client.nowEpochS),
        client.hasTemperature ? Format.tempText(client.temperatureC, client.isFahrenheit) : ""]
        .filter(s => s.length > 0).join("  ")

    StateText {
        id: stateWords
    }

    PixelStyle {
        id: pstyle
        theme: root.theme
    }

    implicitHeight: surface.implicitHeight

    Accessible.role: Accessible.StaticText
    Accessible.name: [stateText, rightText].join(" · ")

    PixelSurface {
        id: surface

        width: parent.width
        grid: pstyle.grid
        fillsWidth: true
        artHeight: pstyle.textHeight + 8
        regionName: "telemetry"

        Rectangle {
            width: surface.artWidth
            height: surface.artHeight
            antialiasing: false
            color: pstyle.paper
        }
        Rectangle {
            y: surface.artHeight - 1
            width: surface.artWidth
            height: 1
            antialiasing: false
            color: pstyle.ink
        }

        PixelLabel {
            id: stateLabel
            theme: root.theme
            style: pstyle
            x: 8
            y: 4
            text: root.stateText
            maximumArtWidth: Math.max(16, clock.x - 24)
        }

        Rectangle {
            visible: pstyle.c64 && blink.on
            x: stateLabel.x + stateLabel.artWidth + 8
            y: stateLabel.y
            width: 8
            height: 8
            antialiasing: false
            color: pstyle.ink
        }
        Timer {
            id: blink
            property bool on: true
            interval: 530
            repeat: true
            running: pstyle.c64 && surface.visible && root.client.popupOpen
            onTriggered: on = !on
            onRunningChanged: on = true
        }

        PixelLabel {
            id: clock
            theme: root.theme
            style: pstyle
            x: surface.artWidth - artWidth - 8
            y: 4
            text: root.rightText
        }
    }
}
