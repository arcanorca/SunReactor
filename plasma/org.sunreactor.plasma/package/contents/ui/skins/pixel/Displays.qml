/*
 * Pixel Displays: one block per display - its name, then the machine's slider
 * with the value beside it. A tag, the way back to automatic and the limits
 * button share the name's line, or take their own when the name needs it; the
 * limits open as two more sliders. A display with a problem says why, and how
 * to fix it, under its name. "All displays" leads once there is more than one.
 * Unknown stays "--" with an inert slider; sliders write overrides (throttled),
 * never on scroll.
 * Module contract: modules/Modules.js.
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Controls as QQC2
import org.kde.kirigami as Kirigami
import org.sunreactor.plasma

import "../../engine"
import "../../modules"
import "../../modules/Monitors.js" as Monitors

Item {
    id: root

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property string domain: settings.domain
    DisplaysModel {
        id: list
        client: root.client
        settings: root.settings
    }
    readonly property bool available: list.available
    DisplayRowModel {
        id: all
        displays: list
        index: -1
    }

    PixelStyle {
        id: pstyle
        theme: root.theme
    }

    /*! The guide above the pages already shows the fix when every display is blocked. */
    readonly property bool guideShowsFix: Monitors.blockingProblem(list.monitors) !== null

    /*! The clipboard, for the fix command. */
    TextEdit {
        id: clipboard
        visible: false
    }
    function copy(text) {
        clipboard.text = text;
        clipboard.selectAll();
        clipboard.copy();
    }

    /*! Room for "100%" in the machine's type. */
    readonly property int valueWidth: pstyle.mac ? 32 : (pstyle.kind === "plain" ? 26 : 32)

    implicitHeight: surface.implicitHeight

    PixelSurface {
        id: surface

        width: parent.width
        grid: pstyle.grid
        fillsWidth: true
        artHeight: panel.implicitHeight
        regionName: "displays"

        PixelPanel {
            id: panel

            theme: root.theme
            style: pstyle
            width: surface.artWidth
            title: i18ndc(root.domain, "Title of the displays panel", "Displays")
            contentHeight: column.height

            Column {
                id: column
                width: panel.contentWidth
                spacing: pstyle.gap

                Repeater {
                    // By count, not by the array: every status brings a new one, and a row
                    // rebuilt under the pointer loses the drag and the keyboard focus.
                    model: list.count + (list.showAll ? 1 : 0)

                    delegate: Column {
                        id: row

                        required property int index
                        readonly property DisplayRowModel entry: DisplayRowModel {
                            displays: list
                            index: row.index - (list.showAll ? 1 : 0)
                        }
                        readonly property bool hidden: entry.unavailable && reason.length > 0
                        readonly property bool expanded: entry.hasLimits && entry.limitsOpen
                        /*! Why the daemon cannot drive it, in the daemon's words, and the command that fixes it. */
                        readonly property string reason: !entry.monitor || entry.off ? "" : (entry.monitor.problemText || "")
                        readonly property string fix: reason.length > 0 ? (entry.monitor.problemFix || "") : ""
                        readonly property string hint: {
                            if (entry.off) {
                                return i18ndc(root.domain, "This display is excluded from automation", "Off");
                            }
                            if (reason.length > 0) {
                                return "";
                            }
                            if (entry.unavailable) {
                                return i18ndc(root.domain, "This display is not answering, compact", "N/A");
                            }
                            return entry.tag;
                        }

                        width: column.width
                        spacing: pstyle.c64 ? 3 : 2

                        // Name, then whatever this display has to say or offer -
                        // below the name when both do not fit on one line.
                        Item {
                            id: head

                            readonly property bool wrapped: actions.width > 0
                                && name.naturalWidth + 8 + actions.width > row.width

                            width: row.width
                            height: wrapped ? name.height + 2 + actions.height
                                            : Math.max(name.height, actions.height)

                            PixelLabel {
                                id: name
                                theme: root.theme
                                style: pstyle
                                y: head.wrapped ? 0 : Math.floor((head.height - height) / 2)
                                text: row.entry.name
                                maximumArtWidth: head.wrapped || actions.width === 0 ? row.width : row.width - actions.width - 8
                                maximumLines: 2
                            }

                            Row {
                                id: actions

                                x: row.width - width
                                y: head.height - height
                                spacing: pstyle.c64 ? 8 : 6

                                PixelLabel {
                                    theme: root.theme
                                    style: pstyle
                                    visible: row.hint.length > 0
                                    y: Math.floor((actions.height - capHeight) / 2)
                                    text: row.hint
                                    color: pstyle.hot

                                    HoverHandler {
                                        id: hintHover
                                    }
                                    QQC2.ToolTip.visible: hintHover.hovered && row.entry.notice.length > 0
                                    QQC2.ToolTip.text: row.entry.notice
                                    QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
                                }
                                PixelButton {
                                    visible: row.entry.manual
                                    enabled: root.client.isConnected
                                    theme: root.theme
                                    style: pstyle
                                    text: i18ndc(root.domain, "Return to automatic solar tracking", "Auto")
                                    accessibleName: i18ndc(root.domain, "@action:button", "Automatic brightness for %1", name.text)
                                    onClicked: row.entry.clear()
                                }
                                PixelButton {
                                    visible: row.entry.hasLimits && !row.hidden
                                    theme: root.theme
                                    style: pstyle
                                    checked: row.expanded
                                    text: i18ndc(root.domain, "Range limits, compact", "%1–%2", row.entry.minPct, row.entry.maxPct)
                                    accessibleName: i18ndc(root.domain, "@action:button", "Limits for %1: %2%–%3%", name.text,
                                                           row.entry.minPct, row.entry.maxPct)
                                    onClicked: row.entry.toggleLimits()
                                }
                            }
                        }

                        PixelLabel {
                            visible: row.reason.length > 0
                            theme: root.theme
                            style: pstyle
                            text: row.reason
                            maximumArtWidth: row.width
                            maximumLines: 4
                        }
                        Column {
                            visible: row.fix.length > 0 && !root.guideShowsFix
                            width: row.width
                            spacing: 2

                            PixelLabel {
                                theme: root.theme
                                style: pstyle
                                text: row.fix
                                // A command is case sensitive, on the C64 too.
                                capitals: false
                                maximumArtWidth: row.width
                                maximumLines: 8
                            }
                            PixelButton {
                                id: copyFix
                                property bool copied: false

                                theme: root.theme
                                style: pstyle
                                text: copied ? i18nd(root.domain, "Copied") : i18nd(root.domain, "Copy command")
                                onClicked: {
                                    root.copy(row.fix);
                                    copied = true;
                                    copiedExpiry.restart();
                                }
                                Timer {
                                    id: copiedExpiry
                                    interval: 1500
                                    onTriggered: copyFix.copied = false
                                }
                            }
                        }

                        // A display that cannot be driven has no slider to offer: the reason stands alone.
                        Item {
                            visible: !row.hidden
                            width: row.width
                            height: slider.height

                            PixelCellSlider {
                                id: slider
                                theme: root.theme
                                style: pstyle
                                width: row.width - root.valueWidth - 8
                                value: row.entry.percent
                                enabled: row.entry.controllable
                                minMark: row.entry.minPct
                                maxMark: row.entry.maxPct
                                accessibleName: row.entry.name
                                onCommitted: v => row.entry.request(v)
                            }
                            PixelLabel {
                                theme: root.theme
                                style: pstyle
                                x: row.width - artWidth
                                y: Math.floor((slider.height - capHeight) / 2)
                                text: slider.known ? slider.shown + "%" : "--"
                                color: pstyle.hot
                            }
                        }

                        // Night minimum and day maximum, folded away until asked for.
                        Repeater {
                            model: row.expanded ? 2 : 0

                            delegate: Item {
                                id: limit
                                /*! 0 the night minimum, 1 the day maximum. */
                                required property int index

                                width: row.width
                                height: limitSlider.height + (pstyle.c64 ? 8 : 4)

                                PixelLabel {
                                    theme: root.theme
                                    style: pstyle
                                    y: limitSlider.y + Math.floor((limitSlider.height - capHeight) / 2)
                                    maximumArtWidth: 44
                                    text: limit.index === 0 ? i18ndc(root.domain, "Night minimum boundary, compact", "Night")
                                                            : i18ndc(root.domain, "Day maximum boundary, compact", "Day")
                                    color: pstyle.dim
                                }
                                PixelCellSlider {
                                    id: limitSlider
                                    theme: root.theme
                                    style: pstyle
                                    x: 48
                                    y: parent.height - height
                                    width: row.width - 48 - root.valueWidth - 8
                                    from: limit.index === 0 ? 0 : row.entry.minPct
                                    to: limit.index === 0 ? row.entry.maxPct : 100
                                    value: limit.index === 0 ? row.entry.minPct : row.entry.maxPct
                                    enabled: root.client.isConnected
                                    accessibleName: limit.index === 0
                                        ? i18ndc(root.domain, "Night minimum boundary", "Night minimum")
                                        : i18ndc(root.domain, "Day maximum boundary", "Day maximum")
                                    onCommitted: v => limit.index === 0 ? row.entry.setMin(v) : row.entry.setMax(v)
                                }
                                PixelLabel {
                                    theme: root.theme
                                    style: pstyle
                                    x: row.width - artWidth
                                    y: limitSlider.y + Math.floor((limitSlider.height - capHeight) / 2)
                                    text: limitSlider.shown + "%"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
