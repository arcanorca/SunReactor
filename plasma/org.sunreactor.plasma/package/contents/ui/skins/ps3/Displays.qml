/*
 * Displays, PlayStation 3: the XMB item list of the brightness page. One item
 * per display, and an "All displays" item once there is more than one. Each
 * item shows its name and value, a thin slider and its state; the item the
 * pointer or focus is on is emphasised (see DisplayRow.qml). Sliders write
 * overrides, never on scroll.
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import org.sunreactor.plasma

import "../../engine"
import "../../modules"
import "../../modules/DayCurve.js" as DayCurve
import "../../modules/Monitors.js" as Monitors

ColumnLayout {
    id: root

    // The PS3 side margin: the module's content keeps clear of the popup's edges.
    anchors.left: parent.left
    anchors.right: parent.right
    anchors.leftMargin: root.style.sideMargin
    anchors.rightMargin: root.style.sideMargin

    required property Theme theme
    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property string domain: settings.domain
    readonly property XmbStyle style: XmbStyle {
        theme: root.theme
    }
    readonly property var monitors: Monitors.hasStatus(client) ? client.monitors : []
    readonly property bool showAllDisplays: monitors.length > 1
    readonly property bool available: Monitors.hasDisplayData(client)
    property var expandedLimits: ({})

    spacing: 0

    // The emphasised item's halo reaches a gap past the first and last row:
    // the module keeps that room so its clip never cuts the halo.
    Item {
        Layout.fillWidth: true
        implicitHeight: root.style.gap
    }

    DisplayRow {
        visible: root.showAllDisplays
        style: root.style
        name: root.settings.allDisplaysLabel
        percent: root.client.globalPercent
        controllable: root.client.isConnected
        stateText: root.client.isOverrideActive
            ? i18ndc(root.domain, "This brightness was set by hand", "Manual") : ""
        onRequested: percent => root.client.setGlobalOverride(percent, root.settings.overrideMinutes)
    }

    Repeater {
        model: root.monitors.length // by count, so a new status does not rebuild the rows

        delegate: DisplayRow {
            id: display

            required property int index
            readonly property var modelData: root.monitors[index] || ({ logicalId: "" })

            readonly property bool unavailable: Monitors.unavailable(modelData)
            readonly property bool hasHold: modelData.hasOverride !== true && Monitors.hasExternalHold(modelData)
            readonly property string notice: Monitors.monitorNotice(
                modelData, root.settings.contestedNotice, root.settings.deferredNotice)

            style: root.style
            name: modelData.logicalId
            percent: modelData.percent
            target: DayCurve.targetAt(root.client.dayCurve, modelData.logicalId, root.client.nowEpochS)
            minPct: modelData.minPct !== undefined ? modelData.minPct : -1
            maxPct: modelData.maxPct !== undefined ? modelData.maxPct : -1
            hasLimits: Monitors.hasValidLimits(modelData)
            limitsExpanded: Monitors.isExpanded(root.expandedLimits, modelData.logicalId)
            hasOverride: modelData.hasOverride === true || hasHold
            controllable: root.client.isConnected && modelData.enabled && !unavailable
            stateText: {
                if (!modelData.enabled) {
                    return i18ndc(root.domain, "This display is excluded from automation", "Off");
                }
                if (unavailable) {
                    return i18ndc(root.domain, "This display is not answering", "Unavailable");
                }
                if (notice.length > 0) {
                    return notice;
                }
                if (modelData.hasOverride) {
                    return i18ndc(root.domain, "This brightness was set by hand", "Manual");
                }
                if (hasHold) {
                    return i18ndc(root.domain, "External brightness hold badge", "Ext · %1",
                                  Monitors.externalHoldAge(Monitors.externalHoldSeconds(modelData)));
                }
                return "";
            }

            onRequested: percent => root.client.setMonitorOverride(modelData.logicalId, percent,
                                                                   root.settings.overrideMinutes)
            onLimitsToggled: root.expandedLimits = Monitors.toggleExpanded(root.expandedLimits, modelData.logicalId)
            onLimitsRequested: (minVal, maxVal) => root.client.setMonitorLimits(modelData.logicalId, minVal, maxVal)
            onClearOverrideRequested: () => hasHold
                ? root.client.clearExternalHold(modelData.logicalId)
                : root.client.clearMonitorOverride(modelData.logicalId)
        }
    }

    Item {
        Layout.fillWidth: true
        implicitHeight: root.style.gap
    }
}
