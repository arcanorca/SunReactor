/*
 * Xbox 360 Telemetry (Gamercard-style status header): Guide Sphere with Ring
 * of Light LEDs reflecting daemon mode + live brightness & weather summary.
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import org.sunreactor.plasma

import "../../engine"
import "../../modules"
import "../../Format.js" as Format
import "../../components"

XboxCard {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property XboxStyle xboxStyle: XboxStyle {
        theme: root.theme
    }
    readonly property string domain: settings.domain
    readonly property bool available: client.isConnected || client.statusStale

    readonly property string rolAsset: {
        switch (client.mode) {
        case SunReactorClient.Offline: return root.xboxStyle.asset("xbox_rol_offline.png");
        case SunReactorClient.Paused: return root.xboxStyle.asset("xbox_rol_paused.png");
        case SunReactorClient.Manual: return root.xboxStyle.asset("xbox_rol_manual.png");
        default: return root.xboxStyle.asset("xbox_rol_live.png");
        }
    }

    readonly property string lineText: status.text

    style: root.xboxStyle
    pad: root.xboxStyle.gap
    implicitHeight: inner.implicitHeight + 2 * pad

    TelemetryLine {
        id: status
        client: root.client
    }

    Accessible.role: Accessible.StaticText
    Accessible.name: lineText

    RowLayout {
        id: inner

        anchors.fill: parent
        spacing: root.xboxStyle.gap

        Item {
            Layout.alignment: Qt.AlignVCenter
            implicitWidth: root.xboxStyle.snap(root.xboxStyle.unit * 1.4)
            implicitHeight: implicitWidth

            Image {
                anchors.fill: parent
                source: Qt.resolvedUrl(root.xboxStyle.asset("xbox_guide_orb.png"))
                smooth: true
                mipmap: true
            }
            Image {
                anchors.fill: parent
                source: Qt.resolvedUrl(root.rolAsset)
                smooth: true
                mipmap: true
            }
        }

        Text {
            Layout.fillWidth: true
            Layout.alignment: Qt.AlignVCenter
            text: root.lineText
            textFormat: Text.PlainText
            font: root.xboxStyle.captionBoldFont
            color: root.xboxStyle.ink
            elide: Text.ElideRight
        }
    }
}
