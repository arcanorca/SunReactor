/*
 * Displays, Windows XP: one row per display in a group box captioned Brightness.
 * A row is the name, an XP trackbar whose groove is the green segmented progress
 * bar up to the value, then the value and the automatic range (or the tag that
 * says why the display is not automatic). Clicking the name opens two more
 * trackbars for the range. "All displays" leads once there is more than one.
 * Dragging writes an override; the Manual tag clears it.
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
import "../../modules"
import "../../Format.js" as Format

WinWindow {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property WinStyle ui: WinStyle {
        theme: root.theme
    }
    style: ui
    width: parent ? parent.width : 0

    readonly property string domain: settings.domain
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
    title: Tr.srI18ndc(domain, "Window title of the display brightness", "Displays")

    /*! One display: name, trackbar, value and range; the range trackbars open below. */
    component DisplayRow: ColumnLayout {
        id: row

        required property DisplayRowModel entry
        required property WinStyle style
        property bool hasOverride: false
        property string hint: ""

        /*! The name column, shared by the row and its range trackbars so the
            trackbars line up. Wide enough for a typical monitor model row.entry.name. */
        readonly property real nameWidth: row.style.snap(row.style.unit * 7)


        spacing: row.style.gap

        RowLayout {
            Layout.fillWidth: true
            spacing: row.style.gap

            Text {
                Layout.preferredWidth: row.nameWidth
                Layout.maximumWidth: row.nameWidth
                text: row.entry.name
                textFormat: Text.PlainText
                font: row.style.boldFont
                color: row.entry.limitsOpen ? row.style.frame : row.style.ink
                elide: Text.ElideMiddle

                ElideTip {
                    theme: root.theme
                }

                KeyTarget {
                    anchors.fill: parent
                    visible: row.entry.hasLimits
                    name: Tr.srI18ndc(root.domain, "@action:button", "Limits for %1: %2%–%3%", row.entry.name,
                                 row.entry.minPct, row.entry.maxPct)
                    ring: row.style.focus
                    onActivated: row.entry.toggleLimits()
                }
            }
            WinTrackbar {
                Layout.fillWidth: true
                style: row.style
                value: Math.max(0, row.entry.percent)
                accessibleName: row.entry.spokenName
                controllable: row.entry.controllable && row.entry.percent >= 0
                onRequested: v => row.entry.request(v)
            }
            Text {
                Layout.preferredWidth: row.style.snap(row.style.unit * 2.1)
                horizontalAlignment: Text.AlignRight
                text: row.entry.percent >= 0 ? Format.percent(row.entry.percent) : "—"
                textFormat: Text.PlainText
                font: row.style.figureFont
                color: row.style.ink
            }
            // Measures the word a release can bring, so the column is as wide
            // before it as after.
            WinButton {
                id: byHand
                visible: false
                style: row.style
                text: Tr.srI18ndc(root.domain, "Display state: set by hand", "Manual")
            }
            WinButton {
                // Its place is kept while it is empty, so that a brightness set
                // by hand does not shorten the track under the pointer.
                readonly property bool shown: row.hasOverride || row.entry.hasLimits || row.hint.length > 0
                opacity: shown ? 1 : 0
                enabled: shown && (row.hasOverride ? root.client.isConnected : row.entry.hasLimits)
                Layout.preferredWidth: Math.max(row.style.snap(row.style.unit * 2.9), implicitWidth,
                                                byHand.implicitWidth)
                Layout.preferredHeight: row.style.snap(row.style.sizeBody * 1.45)
                style: row.style
                current: !row.hasOverride && row.entry.limitsOpen
                text: row.hint.length > 0 ? row.hint
                    : (row.entry.hasLimits ? row.entry.minPct + "–" + row.entry.maxPct : "")
                onClicked: row.hasOverride ? row.entry.clear() : row.entry.toggleLimits()

                HoverHandler {
                    id: hintHover
                }
                QQC2.ToolTip.visible: hintHover.hovered && row.entry.notice.length > 0
                QQC2.ToolTip.text: Format.literal(row.entry.notice)
                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            visible: row.entry.limitsOpen && row.entry.hasLimits
            spacing: row.style.gap

            RowLayout {
                Layout.fillWidth: true
                spacing: row.style.gap

                Text {
                    Layout.preferredWidth: row.nameWidth
                    text: Tr.srI18ndc(root.domain, "Range trackbar: the automatic minimum", "Min")
                    textFormat: Text.PlainText
                    font: row.style.smallFont
                    color: row.style.inkMuted
                }
                WinTrackbar {
                    id: minTrack
                    Layout.fillWidth: true
                    style: row.style
                    from: 0
                    to: Math.max(0, row.entry.maxPct)
                    accessibleName: Tr.srI18ndc(root.domain, "Night minimum boundary", "Night minimum")
                    value: row.entry.minPct
                    controllable: row.entry.controllable && row.entry.hasLimits
                    onRequested: v => row.entry.setMin(v)
                }
                Text {
                    Layout.preferredWidth: row.style.snap(row.style.unit * 2.1)
                    horizontalAlignment: Text.AlignRight
                    text: Format.percent(minTrack.shown)
                    textFormat: Text.PlainText
                    font: row.style.figureFont
                    color: row.style.ink
                }
            }
            RowLayout {
                Layout.fillWidth: true
                spacing: row.style.gap

                Text {
                    Layout.preferredWidth: row.nameWidth
                    text: Tr.srI18ndc(root.domain, "Range trackbar: the automatic maximum", "Max")
                    textFormat: Text.PlainText
                    font: row.style.smallFont
                    color: row.style.inkMuted
                }
                WinTrackbar {
                    id: maxTrack
                    Layout.fillWidth: true
                    style: row.style
                    from: Math.min(100, row.entry.minPct)
                    to: 100
                    accessibleName: Tr.srI18ndc(root.domain, "Day maximum boundary", "Day maximum")
                    value: row.entry.maxPct
                    controllable: row.entry.controllable && row.entry.hasLimits
                    onRequested: v => row.entry.setMax(v)
                }
                Text {
                    Layout.preferredWidth: row.style.snap(row.style.unit * 2.1)
                    horizontalAlignment: Text.AlignRight
                    text: Format.percent(maxTrack.shown)
                    textFormat: Text.PlainText
                    font: row.style.figureFont
                    color: row.style.ink
                }
            }
        }

        ProblemNote {
            Layout.fillWidth: true
            entry: row.entry
            ink: row.style.ink
            family: row.style.smallFont.family
            pixelSize: row.style.smallFont.pixelSize
        }
    }

    WinGroupBox {
        Layout.fillWidth: true
        style: root.ui
        caption: Tr.srI18ndc(root.domain, "Group box caption over the display rows", "Brightness")

        DisplayRow {
            entry: all
            Layout.fillWidth: true
            visible: root.showAllDisplays
            style: root.ui
            hasOverride: all.manual
            hint: all.stateText
        }

        Repeater {
            model: list.count

            delegate: DisplayRow {
                id: display

                required property int index
                entry: DisplayRowModel {
                    displays: list
                    index: display.index
                }

                Layout.fillWidth: true
                style: root.ui
                hasOverride: entry.manual || entry.held
                hint: entry.stateText
            }
        }
    }
}
