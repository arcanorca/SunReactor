/*
 * Pixel Displays: one block per display - its name, then the machine's slider
 * with the value beside it. A tag, the way back to automatic and the limits
 * button share the name's line; the limits open as two more sliders. "All
 * displays" leads once there is more than one. Unknown stays "--" with an inert
 * slider; sliders write overrides (throttled), never on scroll.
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
    readonly property var monitors: Monitors.hasStatus(client) ? client.monitors : []
    readonly property bool available: Monitors.hasDisplayData(client)
    readonly property var rows: Monitors.rowsWithMaster(
        monitors, client.globalPercent, client.isOverrideActive, settings.allDisplaysLabel)
    property var expandedLimits: ({})

    PixelStyle {
        id: pstyle
        theme: root.theme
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
                    model: root.rows

                    delegate: Column {
                        id: row

                        required property var modelData

                        readonly property bool master: modelData.master === true
                        readonly property bool unavailable: Monitors.unavailable(modelData)
                        readonly property bool controllable: root.client.isConnected && modelData.enabled !== false && !unavailable
                        readonly property int percent: modelData.percent !== undefined ? modelData.percent : -1
                        readonly property int minPct: modelData.minPct !== undefined ? modelData.minPct : -1
                        readonly property int maxPct: modelData.maxPct !== undefined ? modelData.maxPct : -1
                        readonly property bool hasLimits: !master && Monitors.hasValidLimits(modelData)
                        readonly property bool expanded: !master && Monitors.isExpanded(root.expandedLimits, modelData.logicalId)
                        readonly property string notice: master ? "" : Monitors.monitorNotice(
                            modelData, root.settings.contestedNotice, root.settings.deferredNotice)
                        readonly property string hint: {
                            if (modelData.enabled === false) {
                                return i18ndc(root.domain, "This display is excluded from automation", "Off");
                            }
                            if (unavailable) {
                                return i18ndc(root.domain, "This display is not answering, compact", "N/A");
                            }
                            return master ? "" : Monitors.monitorTag(
                                modelData, root.settings.pausedTag, root.settings.queuedTag);
                        }

                        width: column.width
                        spacing: pstyle.c64 ? 0 : 2

                        // Name, then whatever this display has to say or offer -
                        // below the name where both would not fit.
                        Item {
                            id: head

                            readonly property bool wrapped: actions.width > row.width * 0.45
                                && row.modelData.logicalId.length * pstyle.advance + actions.width + 8 > row.width

                            width: row.width
                            height: wrapped ? pstyle.textHeight + 2 + actions.height
                                            : Math.max(pstyle.textHeight, actions.height)

                            PixelLabel {
                                theme: root.theme
                                style: pstyle
                                y: head.wrapped ? 0 : Math.floor((head.height - capHeight) / 2)
                                text: row.modelData.logicalId
                                maximumArtWidth: Math.max(16, row.width - (!head.wrapped && actions.width > 0 ? actions.width + 8 : 0))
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
                                    QQC2.ToolTip.visible: hintHover.hovered && row.notice.length > 0
                                    QQC2.ToolTip.text: row.notice
                                    QQC2.ToolTip.delay: Kirigami.Units.toolTipDelay
                                }
                                PixelButton {
                                    visible: row.modelData.hasOverride === true
                                    enabled: root.client.isConnected
                                    theme: root.theme
                                    style: pstyle
                                    text: i18ndc(root.domain, "Return to automatic solar tracking", "Auto")
                                    accessibleName: i18ndc(root.domain, "@action:button Return to automatic brightness", "Automatic")
                                    onClicked: row.master ? root.client.clearAllOverrides()
                                                          : root.client.clearMonitorOverride(row.modelData.logicalId)
                                }
                                PixelButton {
                                    visible: row.hasLimits
                                    theme: root.theme
                                    style: pstyle
                                    checked: row.expanded
                                    text: i18ndc(root.domain, "Range limits, compact", "%1–%2", row.minPct, row.maxPct)
                                    accessibleName: i18ndc(root.domain, "Range limits", "%1%–%2%", row.minPct, row.maxPct)
                                    onClicked: root.expandedLimits = Monitors.toggleExpanded(root.expandedLimits, row.modelData.logicalId)
                                }
                            }
                        }

                        Item {
                            width: row.width
                            height: slider.height

                            PixelCellSlider {
                                id: slider
                                theme: root.theme
                                style: pstyle
                                width: row.width - root.valueWidth - 8
                                value: row.percent
                                enabled: row.controllable
                                minMark: row.master ? -1 : row.minPct
                                maxMark: row.master ? -1 : row.maxPct
                                accessibleName: row.modelData.logicalId
                                onCommitted: v => row.master
                                    ? root.client.setGlobalOverride(v, root.settings.overrideMinutes)
                                    : root.client.setMonitorOverride(row.modelData.logicalId, v, root.settings.overrideMinutes)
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
                            model: row.expanded && row.hasLimits ? [
                                { label: i18ndc(root.domain, "Night minimum boundary, compact", "Night"), which: 0 },
                                { label: i18ndc(root.domain, "Day maximum boundary, compact", "Day"), which: 1 },
                            ] : []

                            delegate: Item {
                                id: limit
                                required property var modelData

                                width: row.width
                                height: limitSlider.height + (pstyle.c64 ? 8 : 4)

                                PixelLabel {
                                    theme: root.theme
                                    style: pstyle
                                    y: limitSlider.y + Math.floor((limitSlider.height - capHeight) / 2)
                                    maximumArtWidth: 44
                                    text: limit.modelData.label
                                    color: pstyle.dim
                                }
                                PixelCellSlider {
                                    id: limitSlider
                                    theme: root.theme
                                    style: pstyle
                                    x: 48
                                    y: parent.height - height
                                    width: row.width - 48 - root.valueWidth - 8
                                    from: limit.modelData.which === 0 ? 0 : row.minPct
                                    to: limit.modelData.which === 0 ? row.maxPct : 100
                                    value: limit.modelData.which === 0 ? row.minPct : row.maxPct
                                    enabled: root.client.isConnected
                                    accessibleName: limit.modelData.which === 0
                                        ? i18ndc(root.domain, "Night minimum boundary", "Night minimum")
                                        : i18ndc(root.domain, "Day maximum boundary", "Day maximum")
                                    onCommitted: v => limit.modelData.which === 0
                                        ? root.client.setMonitorLimits(row.modelData.logicalId, Math.min(v, row.maxPct), row.maxPct)
                                        : root.client.setMonitorLimits(row.modelData.logicalId, row.minPct, Math.max(v, row.minPct))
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
