/*
 * The sun's day as a settings bar: its field is the day, the daylight in the field's
 * chosen colour, the ball where the day is now; sunrise, noon and sunset over it.
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import QtQuick.Layouts
import org.sunreactor.plasma

import "../../engine"
import "../../modules"
import "../../Format.js" as Format

ColumnLayout {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property string domain: settings.domain
    readonly property DcStyle style: DcStyle {
        theme: root.theme
    }
    readonly property bool available: (client.isConnected || client.statusStale) && client.sunriseEpochS > 0 && client.sunsetEpochS > 0

    readonly property var curve: client.dayCurve && client.dayCurve.monitors && client.dayCurve.monitors.length > 0
        ? client.dayCurve.monitors[0] : null
    readonly property var samples: curve && curve.samples ? curve.samples : []
    readonly property real dayStart: samples.length > 0 ? samples[0].t : client.sunriseEpochS - 3600 * 3
    readonly property real dayEnd: samples.length > 0 ? samples[samples.length - 1].t : client.sunsetEpochS + 3600 * 3

    Accessible.role: Accessible.StaticText
    Accessible.name: Tr.srI18nd(domain, "Sun times")

    component Time: Item {
        id: time

        required property string words
        /*! -1 at the left end, 0 in the middle, 1 at the right. */
        required property int side

        // "Rise 07:13" is one phrase; its word and its time stand on two lines.
        readonly property var parts: {
            const at = words.search(/[\d\u0660-\u0669\u06f0-\u06f9\u0966-\u096f]/);
            return at > 0 ? [words.slice(0, at).trim(), words.slice(at).trim()] : [words, ""];
        }

        Layout.fillWidth: true
        Layout.preferredWidth: 1
        implicitHeight: 48 * root.style.px

        Repeater {
            model: time.parts

            delegate: DcText {
                required property string modelData
                required property int index

                x: root.style.snap((time.width - width) * (time.side + 1) / 2)
                y: index * 24 * root.style.px
                style: root.style
                text: modelData
                maximumWidth: time.width
                width: shownWidth
            }
        }
    }

    spacing: 0

    DcBar {
        id: bar

        style: root.style
        Layout.fillWidth: true
        implicitHeight: inner.implicitHeight + padTop + padBottom

        ColumnLayout {
            id: inner

            anchors.fill: parent
            spacing: 0

            RowLayout {
                Layout.fillWidth: true
                spacing: root.style.gap

                Time {
                    side: -1
                    words: Tr.srI18ndc(root.domain, "Sun times: sunrise, then the time", "Rise %1",
                                  Format.timeText(root.client.sunriseEpochS))
                }
                Time {
                    side: 0
                    visible: root.client.solarNoonEpochS > 0
                    words: Tr.srI18ndc(root.domain, "Sun times: solar noon, then the time", "Noon %1",
                                  Format.timeText(root.client.solarNoonEpochS))
                }
                Time {
                    side: 1
                    words: Tr.srI18ndc(root.domain, "Sun times: sunset, then the time", "Set %1",
                                  Format.timeText(root.client.sunsetEpochS))
                }
            }

            Item {
                id: track

                readonly property real ballD: root.style.snap(root.style.unit * 0.95)

                Layout.fillWidth: true
                implicitHeight: ballD

                function xAt(t) {
                    return root.style.snap(Math.max(0, Math.min(1, (t - root.dayStart) / Math.max(1, root.dayEnd - root.dayStart))) * width);
                }

                DcField {
                    id: whole
                    style: root.style
                    width: track.width
                    height: root.style.snap(root.style.unit * 0.6)
                    y: root.style.snap((track.height - height) / 2)
                }
                Rectangle {
                    x: track.xAt(root.client.sunriseEpochS)
                    width: track.xAt(root.client.sunsetEpochS) - x
                    y: whole.y + root.style.px
                    height: whole.height - 2 * root.style.px
                    color: root.style.chosen
                }
                Image {
                    visible: root.client.nowEpochS >= root.dayStart && root.client.nowEpochS <= root.dayEnd
                    width: track.ballD
                    height: width
                    x: root.style.snap(track.xAt(root.client.nowEpochS) - width / 2)
                    sourceSize: Qt.size(Math.round(width * root.style.dpr), Math.round(width * root.style.dpr))
                    source: Qt.resolvedUrl("assets/ball.png")
                }
            }
            DcText {
                Layout.alignment: Qt.AlignHCenter
                visible: root.settings.showSolarElevation && root.client.hasSolarElevation
                style: root.style
                text: Tr.srI18ndc(root.domain, "Angle in degrees", "%1°", root.client.solarElevation.toFixed(1))
            }
        }
    }
}
