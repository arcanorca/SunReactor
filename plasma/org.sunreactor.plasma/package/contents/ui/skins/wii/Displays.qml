/*
 * Displays, Wii style: one channel tile per display. Its name and the percent
 * it shows, a round-ended slider (the thumb is the brightness, the small dot
 * under the track is where the automatic curve wants it), and a line of what it
 * is doing. The range pill opens the day maximum and night minimum sliders; an
 * Auto bubble returns a display to automatic. Knows nothing of the daemon's
 * policy: it reports what the user asked for.
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import org.sunreactor.plasma

import "../../engine"
import "../../modules"

ColumnLayout {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property string domain: settings.domain
    readonly property WiiStyle style: WiiStyle {
        theme: root.theme
    }
    DisplaysModel {
        id: list
        client: root.client
        settings: root.settings
    }
    DisplayRowModel {
        id: all
        displays: list
        index: -1
    }
    readonly property bool showAllDisplays: list.showAll
    readonly property bool available: list.available

    // Each strip carries its shadow room below it (WiiTile), so the spacing
    // between strips is the rest of the row gap: the gap itself does not change.
    spacing: Math.max(0, style.rowGap - style.shadowRoom)

    WiiTile {
        id: masterTile

        visible: root.showAllDisplays
        style: root.style
        Layout.fillWidth: true
        implicitHeight: masterBody.implicitHeight + 2 * masterTile.pad
        lit: masterFader.activeFocus || masterFader.dragging

        ColumnLayout {
            id: masterBody

            anchors.fill: parent
            spacing: root.style.gap

            RowLayout {
                Layout.fillWidth: true
                spacing: root.style.gap

                Rectangle {
                    Layout.alignment: Qt.AlignVCenter
                    implicitWidth: root.style.snap(root.style.unit * 1.55)
                    implicitHeight: root.style.snap(root.style.unit * 1.25)
                    radius: height / 2
                    antialiasing: true
                    color: root.style.paper
                    border.width: root.style.line
                    border.color: root.style.outline

                    Text {
                        anchors.centerIn: parent
                        text: i18ndc(root.domain, "Channel badge for master brightness row", "ALL")
                        textFormat: Text.PlainText
                        font: root.style.captionBoldFont
                        color: root.style.inkSoft
                    }
                }
                Text {
                    Layout.fillWidth: true
                    Layout.alignment: Qt.AlignVCenter
                    text: all.name
                    textFormat: Text.PlainText
                    font: root.style.bodyBoldFont
                    color: root.style.ink
                    elide: Text.ElideRight
                }
                WiiPill {
                    Layout.alignment: Qt.AlignVCenter
                    visible: all.manual
                    enabled: root.client.isConnected
                    style: root.style
                    label: i18ndc(root.domain, "Return to automatic solar tracking", "Auto")
                    variant: "outline"
                    Accessible.role: Accessible.Button
                    Accessible.name: i18ndc(root.domain, "Return to automatic solar tracking", "Auto")
                    onClicked: all.clear()
                }
                Text {
                    Layout.alignment: Qt.AlignBaseline
                    text: all.percent >= 0 ? String(Math.round(all.percent)) : "--"
                    textFormat: Text.PlainText
                    font: root.style.valueFont
                    color: masterFader.dragging ? root.style.accentInk : root.style.ink
                }
                Text {
                    Layout.alignment: Qt.AlignBaseline
                    text: "%"
                    textFormat: Text.PlainText
                    font: root.style.captionBoldFont
                    color: root.style.inkSoft
                }
            }

            WiiSlider {
                id: masterFader

                Layout.fillWidth: true
                Layout.topMargin: root.style.gap
                style: root.style
                enabled: root.client.isConnected && all.percent >= 0
                known: all.percent >= 0
                from: 0
                to: 100
                value: all.percent >= 0 ? all.percent : 0
                Accessible.name: all.name
                Accessible.description: all.percent >= 0
                    ? i18ndc(root.domain, "Brightness percentage", "%1%", Math.round(all.percent))
                    : i18ndc(root.domain, "No value is known yet", "—")
                onRequested: value => all.request(value)
            }
        }
    }

    Repeater {
        model: list.count

        delegate: WiiTile {
            id: strip

            required property int index
            readonly property DisplayRowModel entry: DisplayRowModel {
                displays: list
                index: strip.index
            }

            readonly property string logicalId: String(strip.entry.logicalId)
            readonly property bool controllable: strip.entry.controllable
            readonly property bool hasValue: strip.entry.percent !== undefined && strip.entry.percent >= 0
            readonly property int minPct: strip.entry.minPct
            readonly property int maxPct: strip.entry.maxPct
            readonly property bool hasLimits: strip.entry.hasLimits
            readonly property real target: strip.entry.target
            readonly property int applied: strip.entry.applied !== undefined ? strip.entry.applied : -1
            readonly property string stateText: {
                if (strip.entry.off) {
                    return i18ndc(root.domain, "Tag: this display is excluded from automation", "Off");
                }
                if (strip.entry.unavailable) {
                    return i18ndc(root.domain, "Tag: this display is not answering", "No link");
                }
                if (strip.entry.manual) {
                    return i18ndc(root.domain, "Tag: this brightness was set by hand", "By hand");
                }
                if (strip.entry.held) {
                    return i18ndc(root.domain, "External brightness hold badge", "Ext · %1",
                                  strip.entry.holdAge);
                }
                return "";
            }
            readonly property color stateTone: strip.entry.off ? root.style.inkSoft
                : (strip.entry.unavailable ? root.style.dangerInk : root.style.accentInk)
            readonly property bool limitsOpen: strip.entry.limitsOpen

            style: root.style
            Layout.fillWidth: true
            implicitHeight: body.implicitHeight + 2 * strip.pad
            lit: fader.activeFocus || fader.dragging

            ColumnLayout {
                id: body

                anchors.fill: parent
                spacing: root.style.gap

                // Channel badge, name, state, the value.
                RowLayout {
                    Layout.fillWidth: true
                    spacing: root.style.gap

                    Rectangle {
                        Layout.alignment: Qt.AlignVCenter
                        implicitWidth: root.style.snap(root.style.unit * 1.25)
                        implicitHeight: implicitWidth
                        radius: width / 2
                        antialiasing: true
                        color: root.style.paper
                        border.width: root.style.line
                        border.color: root.style.outline

                        Text {
                            anchors.centerIn: parent
                            text: String(strip.index + 1).padStart(2, "0")
                            textFormat: Text.PlainText
                            font: root.style.captionBoldFont
                            color: root.style.inkSoft
                        }
                    }
                    Text {
                        Layout.fillWidth: true
                        Layout.alignment: Qt.AlignVCenter
                        text: strip.logicalId
                        textFormat: Text.PlainText
                        font: root.style.bodyBoldFont
                        color: strip.controllable ? root.style.ink : root.style.inkSoft
                        elide: Text.ElideMiddle
                    }
                    Text {
                        Layout.alignment: Qt.AlignVCenter
                        visible: text.length > 0
                        text: strip.stateText
                        textFormat: Text.PlainText
                        font: root.style.captionBoldFont
                        color: strip.stateTone
                    }
                    WiiPill {
                        Layout.alignment: Qt.AlignVCenter
                        visible: strip.entry.manual || strip.entry.held
                        enabled: root.client.isConnected
                        style: root.style
                        label: i18ndc(root.domain, "Return to automatic solar tracking", "Auto")
                        variant: "outline"
                        Accessible.role: Accessible.Button
                        Accessible.name: i18ndc(root.domain, "Return to automatic solar tracking", "Auto")
                        onClicked: strip.entry.clear()
                    }
                    WiiPill {
                        Layout.alignment: Qt.AlignVCenter
                        visible: strip.hasLimits
                        style: root.style
                        hint: i18ndc(root.domain, "Automatic range of a display, as min–max percent", "%1–%2",
                                     strip.minPct, strip.maxPct)
                        variant: "outline"
                        arrow: true
                        current: strip.limitsOpen
                        Accessible.role: Accessible.Button
                        Accessible.name: i18ndc(root.domain, "Strip control: automatic range, opens the limit sliders", "Range %1–%2", strip.minPct, strip.maxPct)
                        onClicked: strip.entry.toggleLimits()
                        onArrowClicked: strip.entry.toggleLimits()
                    }
                    Text {
                        Layout.alignment: Qt.AlignBaseline
                        text: strip.hasValue ? String(Math.round(strip.entry.percent)) : "--"
                        textFormat: Text.PlainText
                        font: root.style.valueFont
                        color: fader.dragging ? root.style.accentInk : root.style.ink
                    }
                    Text {
                        Layout.alignment: Qt.AlignBaseline
                        text: "%"
                        textFormat: Text.PlainText
                        font: root.style.captionBoldFont
                        color: root.style.inkSoft
                    }
                }

                WiiSlider {
                    id: fader

                    Layout.fillWidth: true
                    Layout.topMargin: root.style.gap
                    style: root.style
                    enabled: strip.controllable && strip.hasValue
                    known: strip.hasValue
                    from: 0
                    to: 100
                    value: strip.hasValue ? strip.entry.percent : 0
                    target: strip.target
                    Accessible.name: strip.logicalId
                    Accessible.description: strip.hasValue
                        ? i18ndc(root.domain, "Brightness percentage", "%1%", Math.round(strip.entry.percent))
                        : i18ndc(root.domain, "No value is known yet", "—")

                    onRequested: value => strip.entry.request(value)
                }

                // What the display is doing: notice, target and applied.
                Text {
                    Layout.fillWidth: true
                    text: {
                        const parts = [];
                        if (strip.entry.notice.length > 0) {
                            parts.push(strip.entry.notice);
                        }
                        if (strip.target >= 0) {
                            parts.push(i18ndc(root.domain, "Strip legend: where the automatic curve is now",
                                              "Target %1", Math.round(strip.target)));
                        }
                        if (strip.applied >= 0 && strip.applied !== Math.round(strip.entry.percent)) {
                            parts.push(i18ndc(root.domain, "Strip legend: what the daemon last wrote",
                                              "Applied %1", strip.applied));
                        }
                        if (!strip.hasValue) {
                            parts.push(i18ndc(root.domain, "Strip legend: the display has not reported a value",
                                              "No reading"));
                        }
                        return parts.join(" · ");
                    }
                    textFormat: Text.PlainText
                    font: root.style.captionFont
                    color: strip.entry.notice.length > 0 ? root.style.accentInk : root.style.inkSoft
                    elide: Text.ElideRight
                }

                // The limits: the day maximum and the night minimum.
                ColumnLayout {
                    Layout.fillWidth: true
                    visible: strip.hasLimits && strip.limitsOpen
                    spacing: root.style.gap

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: root.style.gap

                        Text {
                            Layout.preferredWidth: root.style.snap(root.style.unit * 4.2)
                            text: i18ndc(root.domain, "Day maximum boundary", "Day max")
                            textFormat: Text.PlainText
                            font: root.style.captionBoldFont
                            color: root.style.inkSoft
                        }
                        WiiSlider {
                            id: maxSlider

                            Layout.fillWidth: true
                            style: root.style
                            enabled: strip.controllable && strip.hasLimits
                            from: Math.min(100, Math.round(minSlider.shown))
                            to: 100
                            value: strip.maxPct
                            Accessible.name: i18ndc(root.domain, "Day maximum boundary", "Day maximum")
                            onRequested: value => root.client.setMonitorLimits(strip.logicalId, strip.minPct,
                                                                               Math.max(strip.minPct, value))
                        }
                        Text {
                            Layout.preferredWidth: root.style.snap(root.style.unit * 1.6)
                            horizontalAlignment: Text.AlignRight
                            text: String(Math.round(maxSlider.shown))
                            textFormat: Text.PlainText
                            font: root.style.captionBoldFont
                            color: root.style.ink
                        }
                    }
                    RowLayout {
                        Layout.fillWidth: true
                        spacing: root.style.gap

                        Text {
                            Layout.preferredWidth: root.style.snap(root.style.unit * 4.2)
                            text: i18ndc(root.domain, "Night minimum boundary", "Night min")
                            textFormat: Text.PlainText
                            font: root.style.captionBoldFont
                            color: root.style.inkSoft
                        }
                        WiiSlider {
                            id: minSlider

                            Layout.fillWidth: true
                            style: root.style
                            enabled: strip.controllable && strip.hasLimits
                            from: 0
                            to: Math.max(0, Math.round(maxSlider.shown))
                            value: strip.minPct
                            Accessible.name: i18ndc(root.domain, "Night minimum boundary", "Night minimum")
                            onRequested: value => root.client.setMonitorLimits(strip.logicalId,
                                                                               Math.min(value, strip.maxPct),
                                                                               strip.maxPct)
                        }
                        Text {
                            Layout.preferredWidth: root.style.snap(root.style.unit * 1.6)
                            horizontalAlignment: Text.AlignRight
                            text: String(Math.round(minSlider.shown))
                            textFormat: Text.PlainText
                            font: root.style.captionBoldFont
                            color: root.style.ink
                        }
                    }
                }
            }
        }
    }
}
