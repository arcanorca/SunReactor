/*
 * The displays as the settings screen's bars: name and value on navy, the brightness
 * itself the bar's field. The range with the console's green sign opens the day
 * maximum and night minimum; an Auto pill returns a display to automatic. Knows
 * nothing of the daemon's policy: it reports what the user asked for.
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import QtQuick.Layouts
import org.sunreactor.plasma

import "../../components"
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

    spacing: style.gap

    component Head: RowLayout {
        id: head

        required property DisplayRowModel entry

        Layout.fillWidth: true
        spacing: root.style.gap2

        DcText {
            id: name
            Layout.fillWidth: true
            Layout.minimumWidth: 0
            Layout.preferredWidth: name.natural
            style: root.style
            text: head.entry.name
            maximumWidth: width
        }
        DcText {
            readonly property string words: head.entry.master ? "" : head.entry.manual ? "" : head.entry.stateText
            visible: words.length > 0
            style: root.style
            text: words
            color: head.entry.unavailable ? root.style.problem : root.style.white
        }
        DcPill {
            visible: head.entry.manual || head.entry.held
            enabled: root.client.isConnected
            Layout.preferredHeight: 24 * root.style.px + 2 * grow
            style: root.style
            tone: root.style.green
            label: Tr.srI18ndc(root.domain, "Return to automatic solar tracking", "Auto")
            Accessible.role: Accessible.Button
            Accessible.name: label
            onClicked: head.entry.clear()
        }
        // The automatic range; its green sign turns while the limits are open.
        Item {
            id: range

            visible: head.entry.hasLimits
            implicitWidth: rangeText.implicitWidth + root.style.gap + rangeSign.width
            implicitHeight: rangeText.implicitHeight
            activeFocusOnTab: visible
            Accessible.role: Accessible.Button
            Accessible.name: Tr.srI18ndc(root.domain, "Strip control: automatic range, opens the limit sliders", "Range %1–%2", head.entry.minPct, head.entry.maxPct)
            Accessible.onPressAction: head.entry.toggleLimits()
            Keys.onSpacePressed: head.entry.toggleLimits()
            Keys.onReturnPressed: head.entry.toggleLimits()

            DcText {
                id: rangeText
                style: root.style
                text: Tr.srI18ndc(root.domain, "Automatic range of a display, as min–max percent", "%1–%2",
                             head.entry.minPct, head.entry.maxPct)
            }
            DcArrow {
                id: rangeSign
                style: root.style
                up: head.entry.limitsOpen
                x: root.style.snap(range.width - width)
                y: root.style.snap((range.height - height) / 2)
            }
            Rectangle {
                visible: range.activeFocus
                property bool auditIgnore: true
                y: range.height - height
                width: range.width
                height: 2 * root.style.px
                color: root.style.white
            }
            MouseArea {
                anchors.fill: parent
                anchors.margins: -root.style.gap
                cursorShape: Qt.PointingHandCursor
                onClicked: head.entry.toggleLimits()
            }
        }
        Item {
            Layout.preferredWidth: Math.max(4 * 11 * root.style.px, value.natural)
            implicitHeight: value.implicitHeight

            DcText {
                id: value
                anchors.right: parent.right
                style: root.style
                text: Format.percent(head.entry.percent >= 0 ? Math.round(head.entry.percent) : "--").replace(/\s/g, "")
            }
        }
    }
    component Limit: ColumnLayout {
        id: limit

        required property string label
        required property int percent
        property alias slider: bar
        signal requested(int value)

        Layout.fillWidth: true
        spacing: 0

        RowLayout {
            Layout.fillWidth: true

            DcText {
                Layout.fillWidth: true
                style: root.style
                text: limit.label
                maximumWidth: width
            }
            DcText {
                style: root.style
                text: String(Math.round(bar.shown))
            }
        }
        DcSlider {
            id: bar
            Layout.fillWidth: true
            style: root.style
            from: 0
            to: 100
            value: limit.percent
            Accessible.name: limit.label
            onRequested: value => limit.requested(value)
        }
    }

    DcBar {
        id: master

        visible: root.showAllDisplays
        style: root.style
        Layout.fillWidth: true
        implicitHeight: masterRows.implicitHeight + padTop + padBottom

        ColumnLayout {
            id: masterRows

            anchors.fill: parent
            spacing: 0

            Head {
                entry: all
            }
            DcSlider {
                Layout.fillWidth: true
                style: root.style
                enabled: root.client.isConnected && all.percent >= 0
                known: all.percent >= 0
                value: all.percent >= 0 ? all.percent : 0
                Accessible.name: all.name
                Accessible.description: all.percent >= 0
                    ? Tr.srI18ndc(root.domain, "Brightness percentage", "%1%", Math.round(all.percent))
                    : Tr.srI18ndc(root.domain, "No value is known yet", "—")
                onRequested: value => all.request(value)
            }
        }
    }

    Repeater {
        model: list.count

        delegate: DcBar {
            id: strip

            required property int index
            readonly property DisplayRowModel entry: DisplayRowModel {
                displays: list
                index: strip.index
            }
            readonly property bool controllable: strip.entry.controllable
            readonly property bool hasValue: strip.entry.percent >= 0
            readonly property bool hasLimits: strip.entry.hasLimits

            style: root.style
            padBottom: slider.signRoom > 0 ? 2 * root.style.px : root.style.gap2
            Layout.fillWidth: true
            implicitHeight: rows.implicitHeight + padTop + padBottom

            ColumnLayout {
                id: rows

                anchors.fill: parent
                spacing: 0

                Head {
                    entry: strip.entry
                }
                DcSlider {
                    id: slider

                    Layout.fillWidth: true
                    style: root.style
                    enabled: strip.controllable && strip.hasValue
                    known: strip.hasValue
                    value: strip.hasValue ? strip.entry.percent : 0
                    target: strip.entry.target
                    minPct: strip.hasLimits ? strip.entry.minPct : -1
                    maxPct: strip.hasLimits ? strip.entry.maxPct : -1
                    Accessible.name: strip.entry.logicalId
                    Accessible.description: strip.hasValue
                        ? Tr.srI18ndc(root.domain, "Brightness percentage", "%1%", Math.round(strip.entry.percent))
                        : Tr.srI18ndc(root.domain, "No value is known yet", "—")
                    onRequested: value => strip.entry.request(value)
                }

                // Only what the bar itself does not show: a notice, a value still on its way.
                DcText {
                    Layout.fillWidth: true
                    visible: text.length > 0
                    style: root.style
                    lines: 2
                    maximumWidth: width
                    text: {
                        const parts = [];
                        if (strip.entry.notice.length > 0 && strip.entry.reason.length === 0) {
                            parts.push(strip.entry.notice);
                        }
                        if (strip.entry.applied >= 0 && strip.entry.applied !== Math.round(strip.entry.percent)) {
                            parts.push(Tr.srI18ndc(root.domain, "Strip legend: what the daemon last wrote",
                                              "Applied %1", strip.entry.applied));
                        }
                        if (!strip.hasValue) {
                            parts.push(Tr.srI18ndc(root.domain, "Strip legend: the display has not reported a value",
                                              "No reading"));
                        }
                        return parts.join(" · ");
                    }
                }

                ProblemNote {
                    Layout.fillWidth: true
                    entry: strip.entry
                    ink: root.style.white
                    family: root.style.draws(strip.entry.reason) ? "DC System" : Application.font.family
                    pixelSize: Math.round(24 * root.style.px)
                    radius: root.style.gap
                }

                Limit {
                    id: dayMax
                    visible: strip.hasLimits && strip.entry.limitsOpen
                    label: Tr.srI18ndc(root.domain, "Day maximum boundary", "Day maximum")
                    percent: strip.entry.maxPct
                    slider.enabled: strip.controllable && strip.hasLimits
                    onRequested: value => strip.entry.setMax(Math.max(value, Math.round(nightMin.slider.shown)))
                }
                Limit {
                    id: nightMin
                    visible: dayMax.visible
                    label: Tr.srI18ndc(root.domain, "Night minimum boundary", "Night minimum")
                    percent: strip.entry.minPct
                    slider.enabled: strip.controllable && strip.hasLimits
                    onRequested: value => strip.entry.setMin(Math.min(value, Math.round(dayMax.slider.shown)))
                }
            }
        }
    }
}
