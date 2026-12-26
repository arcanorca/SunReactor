/*
 * Displays, synthwave84: one neon card per display, tighter than a page of cards.
 * Its first line is the channel (cyan caps), the name, the tag of its state, the
 * range chip and the value in the readout face; under it a neon tube slider with
 * the curve's target as a tick and the automatic range as a cyan band, and an
 * "Auto" chip when a setting was made by hand. The range chip opens two more tubes
 * for the limits. An "All" card drives every display at once once there is more
 * than one. When the theme lists the automation module, its card closes the column
 * (ModeRows), so the page needs no heading of its own for it.
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.sunreactor.plasma

import "../../components"
import "../../engine"
import "../../modules" as Mod
import "../../modules/Monitors.js" as Monitors
import "../../Format.js" as Format

ColumnLayout {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property Mod.ModuleSettings settings

    readonly property string domain: settings.domain
    readonly property SynthStyle style: SynthStyle {
        theme: root.theme
    }
    Mod.DisplaysModel {
        id: list
        client: root.client
        settings: root.settings
    }
    Mod.DisplayRowModel {
        id: all
        displays: list
        index: -1
    }
    readonly property bool showAllDisplays: list.showAll
    /*! The automation card closes this column when the theme lists the automation module. */
    readonly property bool hostsModes: root.theme.modules.indexOf("automation") >= 0
    readonly property bool available: Monitors.hasStatus(client) && (list.count > 0 || hostsModes)

    spacing: style.rowGap

    Accessible.role: Accessible.Grouping
    Accessible.name: Tr.srI18ndc(domain, "Accessible name of the display faders", "Displays")

    /*! The first line of a channel: its label and name, a state tag, the range chip, the value. */
    component ChannelHead: RowLayout {
        id: head

        required property string channel
        required property string name
        required property int percent
        property string stateText: ""
        /*! For a header too narrow for the word beside the name, range and value. */
        property string stateShort: stateText
        property color stateTone: root.style.pink
        property string notice: ""
        property string rangeText: ""
        property bool rangeOpen: false

        signal rangeClicked()

        Layout.fillWidth: true
        spacing: root.style.gap2

        TextMetrics {
            id: stateWidth

            font: root.style.labelFont
            text: head.stateText.toLocaleUpperCase()
        }

        Text {
            Layout.alignment: Qt.AlignVCenter
            text: head.channel.toUpperCase()
            textFormat: Text.PlainText
            font: root.style.labelFont
            color: root.style.cyan
        }
        Text {
            Layout.fillWidth: true
            Layout.minimumWidth: 0
            Layout.alignment: Qt.AlignVCenter
            text: head.name
            textFormat: Text.PlainText
            font: root.style.bodyStrongFont
            color: root.style.ink
            elide: Text.ElideMiddle

            ElideTip {
                theme: root.theme
            }
        }
        Pill {
            visible: head.stateText.length > 0
            Layout.alignment: Qt.AlignVCenter
            style: root.style
            // Channel, range and value take about twelve grid units, padding included.
            text: stateWidth.width < head.width - root.style.unit * 14 ? head.stateText : head.stateShort
            tone: head.stateTone

            HoverHandler {
                id: stateHover
            }

            QQC2.ToolTip.visible: stateHover.hovered && head.notice.length > 0
            QQC2.ToolTip.text: Format.literal(head.notice)
            QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
        }
        Pill {
            visible: head.rangeText.length > 0
            Layout.alignment: Qt.AlignVCenter
            style: root.style
            text: head.rangeText
            tone: root.style.cyan
            arrow: true
            filled: head.rangeOpen
            ringed: head.rangeOpen
            onClicked: head.rangeClicked()
        }
        Text {
            Layout.alignment: Qt.AlignVCenter
            text: head.percent >= 0 ? Format.percent(head.percent) : "—"
            textFormat: Text.PlainText
            font: root.style.readoutFont
            color: root.style.ink
        }
    }

    // --- all displays ---------------------------------------------------------------
    NeonCard {
        visible: root.showAllDisplays
        Layout.fillWidth: true
        style: root.style
        neon: root.style.cyan

        RowCommit {
            target: masterSlider
            entry: all
        }

        ChannelHead {
            channel: Tr.srI18ndc(root.domain, "Channel label of the master fader for every display", "All")
            name: all.name
            percent: all.percent
        }
        NeonSlider {
            id: masterSlider

            Layout.fillWidth: true
            style: root.style
            neon: root.style.cyan
            known: all.percent >= 0
            enabled: known && root.client.isConnected
            value: all.percent >= 0 ? all.percent : 0
            Accessible.name: all.spokenName
        }
    }

    // --- one card per display -------------------------------------------------------
    Repeater {
        model: list.count
        delegate: NeonCard {
            id: card

            required property int index
            readonly property Mod.DisplayRowModel entry: Mod.DisplayRowModel {
                displays: list
                index: card.index
            }

            readonly property bool controllable: card.entry.controllable
            readonly property bool hasValue: card.entry.percent !== undefined && card.entry.percent >= 0
            readonly property real target: card.entry.target
            readonly property int minPct: card.entry.minPct
            readonly property int maxPct: card.entry.maxPct
            readonly property bool hasLimits: card.entry.hasLimits
            readonly property string stateText: card.entry.stateText
            readonly property string stateShort: card.entry.stateShort
            readonly property color stateTone: card.entry.off || card.entry.waiting ? root.style.muted
                : (card.entry.unavailable ? root.style.red : root.style.yellow)
            readonly property bool limitsOpen: card.entry.limitsOpen

            RowCommit {
                target: slider
                entry: card.entry
            }
            RowCommit {
                target: minSlider
                entry: card.entry
                field: "minPct"
            }
            RowCommit {
                target: maxSlider
                entry: card.entry
                field: "maxPct"
            }

            Layout.fillWidth: true
            style: root.style
            neon: card.entry.unavailable ? root.style.red : root.style.pink

            ChannelHead {
                channel: String(card.index + 1).padStart(2, "0")
                name: card.entry.logicalId
                percent: card.hasValue ? card.entry.percent : -1
                stateText: card.stateText
                stateShort: card.stateShort
                stateTone: card.stateTone
                notice: card.entry.notice
                rangeText: card.hasLimits ? Tr.srI18ndc(root.domain, "Range limits", "%1–%2%", card.minPct, card.maxPct) : ""
                rangeOpen: card.limitsOpen
                onRangeClicked: card.entry.toggleLimits()
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: root.style.gap2

                NeonSlider {
                    id: slider

                    Layout.fillWidth: true
                    style: root.style
                    neon: card.neon
                    target: card.target
                    limitMin: card.hasLimits ? card.minPct : -1
                    limitMax: card.hasLimits ? card.maxPct : -1
                    known: card.hasValue
                    enabled: card.controllable && card.hasValue
                    value: card.hasValue ? card.entry.percent : 0
                    Accessible.name: card.entry.spokenName
                    Accessible.description: card.hasValue
                        ? Tr.srI18ndc(root.domain, "Brightness percentage", "%1%", card.entry.percent)
                        : Tr.srI18ndc(root.domain, "No value is known yet", "—")
                }
                Pill {
                    visible: card.entry.manual || card.entry.held
                    Layout.alignment: Qt.AlignVCenter
                    style: root.style
                    text: Tr.srI18ndc(root.domain, "Button: drop the brightness set by hand", "Auto")
                    tone: root.style.pink
                    onClicked: card.entry.clear()
                }
            }

            ProblemNote {
                Layout.fillWidth: true
                entry: card.entry
                ink: root.style.ink
                tone: root.style.yellow
                family: root.style.dataSmallFont.family
                pixelSize: root.style.dataSmallFont.pixelSize
                radius: root.style.gap
            }

            // The limits: a night minimum and a day maximum, two more tubes.
            ColumnLayout {
                Layout.fillWidth: true
                visible: card.hasLimits && card.limitsOpen
                spacing: root.style.gap

                RowLayout {
                    Layout.fillWidth: true
                    spacing: root.style.gap2

                    Text {
                        Layout.preferredWidth: root.style.unit * 3
                        text: Tr.srI18ndc(root.domain, "Night minimum boundary", "Night min").toLocaleUpperCase()
                        textFormat: Text.PlainText
                        font: root.style.labelFont
                        color: root.style.cyan
                    }
                    NeonSlider {
                        id: minSlider

                        Layout.fillWidth: true
                        style: root.style
                        neon: root.style.cyan
                        enabled: card.controllable && card.hasLimits
                        from: 0
                        to: Math.min(100, Math.round(maxSlider.value))
                        value: card.minPct >= 0 ? card.minPct : 0
                        Accessible.name: Tr.srI18ndc(root.domain, "Night minimum boundary", "Night minimum")
                    }
                    Text {
                        Layout.preferredWidth: root.style.unit * 1.6
                        horizontalAlignment: Text.AlignRight
                        text: Format.percent(Math.round(minSlider.value))
                        textFormat: Text.PlainText
                        font: root.style.dataSmallFont
                        color: root.style.ink
                    }
                }
                RowLayout {
                    Layout.fillWidth: true
                    spacing: root.style.gap2

                    Text {
                        Layout.preferredWidth: root.style.unit * 3
                        text: Tr.srI18ndc(root.domain, "Day maximum boundary", "Day max").toLocaleUpperCase()
                        textFormat: Text.PlainText
                        font: root.style.labelFont
                        color: root.style.cyan
                    }
                    NeonSlider {
                        id: maxSlider

                        Layout.fillWidth: true
                        style: root.style
                        neon: root.style.cyan
                        enabled: card.controllable && card.hasLimits
                        from: Math.round(minSlider.value)
                        to: 100
                        value: card.maxPct >= 0 ? card.maxPct : 100
                        Accessible.name: Tr.srI18ndc(root.domain, "Day maximum boundary", "Day maximum")
                    }
                    Text {
                        Layout.preferredWidth: root.style.unit * 1.6
                        horizontalAlignment: Text.AlignRight
                        text: Format.percent(Math.round(maxSlider.value))
                        textFormat: Text.PlainText
                        font: root.style.dataSmallFont
                        color: root.style.ink
                    }
                }
            }
        }
    }

    // --- the automation controls, in a card of their own -----------------------------
    NeonCard {
        visible: root.hostsModes
        Layout.fillWidth: true
        style: root.style
        neon: root.style.pink

        ModeRows {
            Layout.fillWidth: true
            theme: root.theme
            client: root.client
            settings: root.settings
        }
    }
}
