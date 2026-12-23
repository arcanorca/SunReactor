/*
 * Displays, Windows XP: one row per display in a group box captioned Brightness.
 * A row is the name, an XP trackbar whose groove is the green segmented progress
 * bar up to the value, then the value and the automatic range (or the tag that
 * says why the display is not automatic). Clicking the name opens two more
 * trackbars for the range. "All displays" leads once there is more than one.
 * Dragging writes an override; the Manual tag clears it.
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.kirigami as Kirigami
import org.sunreactor.plasma

import "../../engine"
import "../../modules"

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
    title: i18ndc(domain, "Window title of the display brightness", "Displays")

    /*! One display: name, trackbar, value and range; the range trackbars open below. */
    component DisplayRow: ColumnLayout {
        id: row

        required property WinStyle style
        property string name: ""
        property int percent: -1
        property int minPct: -1
        property int maxPct: -1
        property bool hasLimits: false
        property bool hasOverride: false
        property bool controllable: true
        property string hint: ""
        property string notice: ""
        property bool limitsOpen: false

        /*! The name column, shared by the row and its range trackbars so the
            trackbars line up. Wide enough for a typical monitor model name. */
        readonly property real nameWidth: row.style.snap(row.style.unit * 7)

        signal requested(int percent)
        signal limitsRequested(int minVal, int maxVal)
        signal limitsToggled()
        signal clearOverrideRequested()

        spacing: row.style.gap

        RowLayout {
            Layout.fillWidth: true
            spacing: row.style.gap

            Text {
                Layout.preferredWidth: row.nameWidth
                Layout.maximumWidth: row.nameWidth
                text: row.name
                textFormat: Text.PlainText
                font: row.style.boldFont
                color: row.limitsOpen ? row.style.frame : row.style.ink
                elide: Text.ElideRight

                MouseArea {
                    anchors.fill: parent
                    enabled: row.hasLimits
                    cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
                    onClicked: row.limitsToggled()
                }
            }
            WinTrackbar {
                Layout.fillWidth: true
                style: row.style
                value: Math.max(0, row.percent)
                controllable: row.controllable && row.percent >= 0
                onRequested: v => row.requested(v)
            }
            Text {
                Layout.preferredWidth: row.style.snap(row.style.unit * 2.1)
                horizontalAlignment: Text.AlignRight
                text: row.percent >= 0 ? row.percent + "%" : "—"
                textFormat: Text.PlainText
                font: row.style.figureFont
                color: row.style.ink
            }
            WinButton {
                visible: row.hasOverride || row.hasLimits || row.hint.length > 0
                enabled: row.hasOverride ? root.client.isConnected : row.hasLimits
                Layout.preferredWidth: Math.max(row.style.snap(row.style.unit * 2.9), implicitWidth)
                Layout.preferredHeight: row.style.snap(row.style.sizeBody * 1.45)
                style: row.style
                current: !row.hasOverride && row.limitsOpen
                text: row.hint.length > 0 ? row.hint
                    : (row.hasLimits ? row.minPct + "–" + row.maxPct : "")
                onClicked: row.hasOverride ? row.clearOverrideRequested() : row.limitsToggled()

                HoverHandler {
                    id: hintHover
                }
                QQC2.ToolTip.visible: hintHover.hovered && row.notice.length > 0
                QQC2.ToolTip.text: row.notice
                QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            visible: row.limitsOpen && row.hasLimits
            spacing: row.style.gap

            RowLayout {
                Layout.fillWidth: true
                spacing: row.style.gap

                Text {
                    Layout.preferredWidth: row.nameWidth
                    text: i18ndc(root.domain, "Range trackbar: the automatic minimum", "Min")
                    textFormat: Text.PlainText
                    font: row.style.smallFont
                    color: row.style.inkMuted
                }
                WinTrackbar {
                    id: minTrack
                    Layout.fillWidth: true
                    style: row.style
                    from: 0
                    to: Math.max(0, row.maxPct)
                    value: row.minPct
                    controllable: row.controllable && row.hasLimits
                    onRequested: v => row.limitsRequested(Math.min(v, row.maxPct), row.maxPct)
                }
                Text {
                    Layout.preferredWidth: row.style.snap(row.style.unit * 2.1)
                    horizontalAlignment: Text.AlignRight
                    text: minTrack.shown + "%"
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
                    text: i18ndc(root.domain, "Range trackbar: the automatic maximum", "Max")
                    textFormat: Text.PlainText
                    font: row.style.smallFont
                    color: row.style.inkMuted
                }
                WinTrackbar {
                    id: maxTrack
                    Layout.fillWidth: true
                    style: row.style
                    from: Math.min(100, row.minPct)
                    to: 100
                    value: row.maxPct
                    controllable: row.controllable && row.hasLimits
                    onRequested: v => row.limitsRequested(row.minPct, Math.max(v, row.minPct))
                }
                Text {
                    Layout.preferredWidth: row.style.snap(row.style.unit * 2.1)
                    horizontalAlignment: Text.AlignRight
                    text: maxTrack.shown + "%"
                    textFormat: Text.PlainText
                    font: row.style.figureFont
                    color: row.style.ink
                }
            }
        }
    }

    WinGroupBox {
        Layout.fillWidth: true
        style: root.ui
        caption: i18ndc(root.domain, "Group box caption over the display rows", "Brightness")

        DisplayRow {
            Layout.fillWidth: true
            visible: root.showAllDisplays
            style: root.ui
            name: all.name
            percent: all.percent
            controllable: root.client.isConnected
            hasOverride: all.manual
            hint: all.manual
                ? i18ndc(root.domain, "This brightness was set by hand", "Manual") : ""
            onRequested: v => all.request(v)
            onClearOverrideRequested: all.clear()
        }

        Repeater {
            model: list.count

            delegate: DisplayRow {
                id: display

                required property int index
                readonly property DisplayRowModel entry: DisplayRowModel {
                    displays: list
                    index: display.index
                }


                Layout.fillWidth: true
                style: root.ui
                name: entry.logicalId
                percent: entry.percent
                minPct: entry.minPct
                maxPct: entry.maxPct
                hasLimits: entry.hasLimits
                limitsOpen: entry.limitsOpen
                hasOverride: entry.manual || entry.held
                controllable: entry.controllable
                notice: entry.notice
                hint: {
                    if (entry.off) {
                        return i18ndc(root.domain, "Display tag: excluded from automation", "Off");
                    }
                    if (entry.unavailable) {
                        return i18ndc(root.domain, "Display tag: not answering", "No link");
                    }
                    if (entry.tag.length > 0) {
                        return entry.tag;
                    }
                    if (entry.manual) {
                        return i18ndc(root.domain, "This brightness was set by hand", "Manual");
                    }
                    if (entry.held) {
                        return i18ndc(root.domain, "External brightness hold badge", "Ext · %1",
                                      entry.holdAge);
                    }
                    return "";
                }

                onRequested: v => entry.request(v)
                onLimitsToggled: entry.toggleLimits()
                onLimitsRequested: (lo, hi) => entry.setLimits(lo, hi)
                onClearOverrideRequested: entry.clear()
            }
        }
    }
}
