/*
 * hackergreen forecast: the next intervals the daemon fetched for its own policy,
 * one weather icon per slot, the temperature under it.
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import org.sunreactor.plasma

import "../../engine"
import "../../components/weathericons"
import "../../modules"
import "../../Format.js" as Format
import "../terminal"
import "../../modules/ForecastRules.js" as ForecastRules

Item {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property string domain: settings.domain

    TermMetrics {
        id: term

        theme: root.theme
    }

    /*! Slots that fit: each wants nine cells, at most five. */
    readonly property int slots: Math.max(1, Math.min(5, Math.floor(term.cols(root.width) / 9)))
    readonly property var points: ForecastRules.upcoming(client.forecast, client.nowEpochS, slots)
    readonly property bool available: (client.isConnected || client.statusStale) && client.weatherEnabled && points.length > 0

    implicitHeight: section.implicitHeight

    HgSection {
        id: section

        tm: term
        theme: root.theme
        width: root.width
        title: Tr.srI18ndc(root.domain, "Section title of the forecast", "FORECAST")
        metaRuns: root.points.length > 0
            ? [{ t: Tr.srI18ndp(root.domain, "next hour", "next %1 h",
                           Math.max(1, Math.round((root.points[root.points.length - 1].epochS - root.client.nowEpochS) / 3600))),
                 c: root.theme.textMuted }]
            : []
        bodyHeight: term.cy(5)
        glowing: true

        Repeater {
            model: root.points

            delegate: Item {
                id: slot

                required property var modelData
                required property int index

                readonly property int w: Math.floor(term.cols(root.width) / root.slots)
                x: term.cx(index * w)
                width: term.cx(w)
                height: term.cy(5)

                function centred(cells) {
                    return term.cx(Math.max(0, Math.floor((w - cells) / 2)));
                }

                TermText {
                    tm: term
                    x: slot.centred(usedCells)
                    value: Format.timeText(slot.modelData.epochS)
                    cells: slot.w - 1
                    color: root.theme.textMuted
                }

                ThemedWeatherIcon {
                    x: Math.round((slot.width - size) / 2)
                    y: term.cy(1)
                    theme: root.theme
                    condition: slot.modelData.condition
                    night: slot.modelData.isNight
                    size: Math.min(term.cy(4) - term.cy(1), term.cx(7))
                }

                TermText {
                    tm: term
                    y: term.cy(4)
                    x: slot.centred(usedCells)
                    value: Tr.srI18ndc(root.domain, "Temperature in degrees, compact", "%1°",
                                  Format.tempRounded(slot.modelData.temperatureC, root.client.isFahrenheit))
                    strong: true
                    color: root.theme.accent
                }

            }
        }
    }
}
