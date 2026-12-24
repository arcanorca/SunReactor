/*
 * The status line every Telemetry skin shows or reads aloud: the daemon's mode,
 * one readout per display, the temperature and the daemon's clock. Skins choose
 * the drawing; what it says is decided here.
 */

pragma ComponentBehavior: Bound

import QtQuick
import org.sunreactor.plasma

import "../components"
import "DayCurve.js" as DayCurve
import "../Format.js" as Format

QtObject {
    id: root

    required property SunReactorClient client

    readonly property string domain: "plasma_applet_org.sunreactor.plasma"

    readonly property StateText words: StateText {}
    /*! LIVE, IDLE, MANUAL, PAUSED or OFFLINE. */
    readonly property string stateText: words.label(client.mode)

    /*! The display's short name; its whole id while two displays would share one. */
    function name(logicalId: string): string {
        const short = DayCurve.shortName(logicalId);
        const shared = client.monitors.filter(m => DayCurve.shortName(m.logicalId) === short);
        return shared.length > 1 ? logicalId : short;
    }

    /*! "DELL 39%", or "DELL —" while the brightness is unknown. */
    function readout(monitor: var): string {
        return monitor.appliedPercent >= 0
            ? i18ndc(domain, "Short display name, then its applied brightness", "%1 %2",
                     name(monitor.logicalId), Format.percent(monitor.appliedPercent))
            : i18ndc(domain, "Short display name whose brightness is unknown", "%1 —", name(monitor.logicalId));
    }

    readonly property var readouts: client.monitors.map(m => readout(m))

    /*! The whole line, for drawing or for a screen reader. */
    readonly property string text: {
        const parts = [stateText].concat(readouts);
        if (client.hasTemperature) {
            parts.push(Format.tempText(client.temperatureC, client.isFahrenheit));
        }
        if (client.nowEpochS > 0) {
            parts.push(Format.timeText(client.nowEpochS));
        }
        return parts.join(" · ");
    }
}
