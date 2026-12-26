/*
 * Terminal skin of the sun times module: the day as one track, from sunrise to
 * sunset, with the time now as ●. Two rows, no box: it sits under the forecast.
 *
 *     ↑ 7:13 AM  ━━━━━━━━━━━━●━━━━━━━━━━━━━━━━━  6:38 PM ↓
 *     Daylight 11h 25m                 Solar noon 12:55 PM
 *
 * The part of the day that has passed is in the accent colour; the dot is
 * clamped to the track's ends at night. With the solar elevation enabled, the
 * second row shows the sun's angle instead of the noon.
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import org.sunreactor.plasma

import "../../engine"
import "../../modules"
import "../../Format.js" as Format
import "Term.js" as Term

Item {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property string domain: settings.domain
    readonly property bool available: (client.isConnected || client.statusStale) && client.sunriseEpochS > 0 && client.sunsetEpochS > 0
    readonly property bool showElevation: settings.showSolarElevation && client.hasSolarElevation

    TermMetrics {
        id: term
        theme: root.theme
    }

    /*! Cells inside the same margins as a framed module's body. */
    readonly property int innerCols: Math.max(0, term.cols(root.width) - 4)
    readonly property real originX: term.inset(root.width) + term.cx(2)
    /*! Cells of an end label ("↑ 7:13 AM"), and of the gap between label and track. */
    readonly property int labelCells: 10
    readonly property int trackStart: labelCells + 1
    readonly property int trackCells: Math.max(2, innerCols - 2 * (labelCells + 1))
    /*! Where the dot is along the day: 0 at sunrise, 1 at sunset (clamped). */
    readonly property real progress: {
        const rise = client.sunriseEpochS;
        const set = client.sunsetEpochS;
        if (!(set > rise)) {
            return 0;
        }
        return Math.max(0, Math.min(1, (client.nowEpochS - rise) / (set - rise)));
    }
    readonly property int dotCell: Math.round(progress * (trackCells - 1))

    implicitHeight: term.cy(2)

    // Row 1: the sunrise, the track and the sunset.
    TermRuns {
        id: sunriseLabel

        tm: term
        visible: root.available
        x: root.originX
        runs: [{ t: "↑ ", c: root.theme.accent, b: true },
               { t: Format.timeText(root.client.sunriseEpochS), c: root.theme.fg, b: true }]
    }
    TermRuns {
        id: sunsetLabel

        tm: term
        visible: root.available
        x: root.originX + term.cx(root.innerCols - sunsetLabel.usedCells)
        runs: [{ t: Format.timeText(root.client.sunsetEpochS), c: root.theme.fg, b: true },
               { t: " ↓", c: root.theme.accent, b: true }]
    }

    // The track: a heavy line on the row's centre, accent up to the dot.
    Rectangle {
        visible: root.available
        x: root.originX + term.cx(root.trackStart)
        y: term.lineY(0) - Math.floor(term.lwDev / 2) / term.dpr
        width: term.cx(root.trackCells)
        height: term.lwHeavy
        color: root.theme.borderInactive
        antialiasing: false
    }
    Rectangle {
        visible: root.available && root.dotCell > 0
        x: root.originX + term.cx(root.trackStart)
        y: term.lineY(0) - Math.floor(term.lwDev / 2) / term.dpr
        width: term.cx(root.dotCell)
        height: term.lwHeavy
        color: root.theme.accent
        antialiasing: false
    }
    TermText {
        tm: term
        visible: root.available
        x: root.originX + term.cx(root.trackStart + root.dotCell)
        value: "●"
        strong: true
        color: root.theme.fg
    }

    // Without sun times yet, the row says so.
    TermText {
        tm: term
        visible: !root.available
        x: root.originX
        cells: root.innerCols
        value: Tr.srI18nd(root.domain, "Sun times are not known yet")
        color: root.theme.textMuted
    }

    /*! Row 2 as [label, value] pairs. The day's length, and the noon or the sun's
        angle, each in the longest wording; the row takes the first combination
        that fits both sides with a cell between them. The length's label goes
        first, then the noon's, never a cut word. */
    readonly property string dayLength: settings.spanText(client.sunsetEpochS - client.sunriseEpochS)
    readonly property var dayLeftForms: [[Tr.srI18nd(domain, "Daylight"), dayLength], ["", dayLength]]
    readonly property var dayRightForms: {
        if (showElevation) {
            return [[Tr.srI18nd(domain, "Sun now"), Format.number(client.solarElevation, 1) + "°"], ["", Format.number(client.solarElevation, 1) + "°"]];
        }
        const noon = client.solarNoonEpochS > 0 ? Format.timeText(client.solarNoonEpochS) : "—";
        return [[Tr.srI18nd(domain, "Solar noon"), noon], [Tr.srI18nd(domain, "Noon"), noon], ["", noon]];
    }
    readonly property var dayRow: {
        const cellsOf = pair => pair[0].length > 0 ? Term.len(pair[0]) + 1 + Term.len(pair[1]) : Term.len(pair[1]);
        for (const left of dayLeftForms) {
            for (const right of dayRightForms) {
                if (cellsOf(left) + 1 + cellsOf(right) <= innerCols) {
                    return { left: left, right: right };
                }
            }
        }
        // Nothing fits beside each other: the noon alone, the shortest wording.
        return { left: null, right: dayRightForms[dayRightForms.length - 1] };
    }

    // Row 2: the day's length, and the noon or the sun's angle.
    TermRuns {
        tm: term
        y: term.cy(1)
        x: root.originX
        visible: root.available && root.dayRow.left !== null
        runs: root.dayRow.left === null ? [] : [
            { t: root.dayRow.left[0].length > 0 ? root.dayRow.left[0] + " " : "", c: root.theme.textMuted },
            { t: root.dayRow.left[1], c: root.theme.fg, b: true }]
    }
    TermRuns {
        tm: term
        y: term.cy(1)
        visible: root.available
        x: root.originX + term.cx(root.innerCols - usedCells)
        runs: [
            { t: root.dayRow.right[0].length > 0 ? root.dayRow.right[0] + " " : "", c: root.theme.textMuted },
            { t: root.dayRow.right[1], c: root.theme.fg, b: true }]
    }
}
