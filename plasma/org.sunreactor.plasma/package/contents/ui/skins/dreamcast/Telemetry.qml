/* The status line on a slim bar (hidden by default). */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import org.sunreactor.plasma

import "../../engine"
import "../../modules"
import "../../Format.js" as Format
import "../../modules/DayCurve.js" as DayCurve

Item {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property string domain: settings.domain
    readonly property DcStyle style: DcStyle {
        theme: root.theme
    }
    readonly property bool available: client.isConnected || client.statusStale

    readonly property string stateText: {
        switch (client.mode) {
        case SunReactorClient.Offline:
            return Tr.srI18ndc(domain, "Daemon state in the status line", "Offline");
        case SunReactorClient.Paused:
            return Tr.srI18ndc(domain, "Daemon state in the status line", "Paused");
        case SunReactorClient.Manual:
            return Tr.srI18ndc(domain, "Daemon state in the status line", "Manual");
        case SunReactorClient.IdleDimmed:
            return Tr.srI18ndc(domain, "Daemon state in the status line", "Idle");
        default:
            return Tr.srI18ndc(domain, "Daemon state in the status line", "Automatic");
        }
    }
    readonly property string line: {
        const parts = [stateText];
        for (const m of client.monitors) {
            parts.push(DayCurve.shortName(m.logicalId) + " " + (m.percent >= 0 ? Math.round(m.percent) : "--"));
        }
        if (client.hasTemperature) {
            parts.push(Format.tempText(client.temperatureC, client.isFahrenheit));
        }
        return parts.join(" · ");
    }

    implicitWidth: words.implicitWidth + 2 * style.unit
    implicitHeight: style.fieldHeight

    Rectangle {
        anchors.fill: parent
        radius: height / 2
        color: root.style.bar

        DcText {
            id: words
            x: root.style.snap(root.style.unit * 0.7)
            y: root.style.snap((parent.height - height) / 2)
            style: root.style
            text: root.line
            maximumWidth: root.width - 2 * x
            width: shownWidth
        }
    }
}
