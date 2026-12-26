/*
 * Pixel Sun times: sunrise, solar noon and sunset, the next one in reverse
 * video, over the machine's level gauge for how far the day has come. The sun's
 * height only when the user asked for it. Module contract: modules/Modules.js.
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import "../../Format.js" as Format
import QtQuick
import org.sunreactor.plasma

import "../../engine"
import "../../modules"
import "PixelFormat.js" as PixelFormat

Item {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property string domain: settings.domain
    readonly property bool available: (client.isConnected || client.statusStale) && client.sunriseEpochS > 0 && client.sunsetEpochS > 0
    readonly property var entries: [
        { label: Tr.srI18ndc(domain, "Sunrise, compact", "Rise"), epoch: client.sunriseEpochS },
        { label: Tr.srI18ndc(domain, "Solar noon, compact", "Noon"), epoch: client.solarNoonEpochS },
        { label: Tr.srI18ndc(domain, "Sunset, compact", "Set"), epoch: client.sunsetEpochS },
    ]
    readonly property real nextEpoch: {
        for (const entry of entries) {
            if (entry.epoch > client.nowEpochS) {
                return entry.epoch;
            }
        }
        return 0;
    }
    readonly property real dayProgress: {
        const rise = client.sunriseEpochS;
        const set = client.sunsetEpochS;
        if (rise <= 0 || set <= rise) {
            return 0;
        }
        return Math.max(0, Math.min(1, (client.nowEpochS - rise) / (set - rise)));
    }
    readonly property bool showElevation: settings.showSolarElevation && client.hasSolarElevation

    PixelStyle {
        id: pstyle
        theme: root.theme
    }

    implicitHeight: surface.implicitHeight

    Accessible.role: Accessible.StaticText
    Accessible.name: entries.map(e => e.label + " " + PixelFormat.time(e.epoch)).join(", ")

    PixelSurface {
        id: surface

        width: parent.width
        grid: pstyle.grid
        fillsWidth: true
        artHeight: panel.implicitHeight
        regionName: "suntimes"

        PixelPanel {
            id: panel

            theme: root.theme
            style: pstyle
            width: surface.artWidth
            title: Tr.srI18ndc(root.domain, "Title of the sun times panel", "Sun")
            contentHeight: column.height

            Column {
                id: column
                width: panel.contentWidth
                spacing: pstyle.gap

                // Three columns, or one line each where the times would touch.
                Item {
                    id: times

                    width: column.width
                    height: (stacked ? 3 : 2) * pstyle.linePitch

                    readonly property bool stacked: root.entries.some(
                        e => PixelFormat.time(e.epoch).length * pstyle.advance + 4 > width / 3)

                    Repeater {
                        model: root.entries

                        delegate: Item {
                            id: entry
                            required property var modelData
                            required property int index

                            x: times.stacked ? 0 : index * width
                            y: times.stacked ? index * pstyle.linePitch : 0
                            width: times.stacked ? column.width : Math.floor(column.width / 3)

                            PixelLabel {
                                theme: root.theme
                                style: pstyle
                                x: times.stacked ? 0 : Math.floor((entry.width - artWidth) / 2)
                                color: pstyle.dim
                                text: entry.modelData.label
                            }
                            Rectangle {
                                visible: value.next
                                x: value.x - 2
                                y: value.y - 1
                                width: value.artWidth + 4
                                height: value.capHeight + 2
                                antialiasing: false
                                color: pstyle.select
                            }
                            PixelLabel {
                                id: value
                                readonly property bool next: entry.modelData.epoch === root.nextEpoch

                                theme: root.theme
                                style: pstyle
                                x: times.stacked ? entry.width - artWidth - 2 : Math.floor((entry.width - artWidth) / 2)
                                y: times.stacked ? 0 : pstyle.linePitch
                                color: next ? pstyle.selectInk : pstyle.ink
                                text: PixelFormat.time(entry.modelData.epoch)
                            }
                        }
                    }
                }

                PixelCellSlider {
                    theme: root.theme
                    style: pstyle
                    width: column.width
                    gauge: true
                    value: Math.round(root.dayProgress * 100)
                    accessibleName: Tr.srI18ndc(root.domain, "How much of the day has passed", "Daylight")
                }

                PixelLabel {
                    visible: root.showElevation
                    theme: root.theme
                    style: pstyle
                    color: pstyle.dim
                    maximumArtWidth: column.width
                    maximumLines: 2
                    text: root.client.solarElevation >= 0
                        ? Tr.srI18ndc(root.domain, "Placeholder is an angle in degrees", "Sun %1° above the horizon",
                                 Format.number(root.client.solarElevation, 1))
                        : Tr.srI18ndc(root.domain, "Placeholder is an angle in degrees", "Sun %1° below the horizon",
                                 Format.number(-root.client.solarElevation, 1))
                }
            }
        }
    }
}
