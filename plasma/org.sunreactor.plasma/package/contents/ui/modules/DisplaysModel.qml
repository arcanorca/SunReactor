/*
 * The Displays page without its drawing: which displays there are and which of
 * them have their limits open. A skin makes one of these, then one
 * DisplayRowModel per row it draws, repeating over `count` (not over
 * `monitors`: every status brings a new array, and rows rebuilt under the
 * pointer lose the drag and the keyboard focus).
 */

pragma ComponentBehavior: Bound

import QtQuick
import org.sunreactor.plasma

import "Monitors.js" as Monitors

QtObject {
    id: root

    required property SunReactorClient client
    required property ModuleSettings settings

    readonly property var monitors: Monitors.hasStatus(client) ? client.monitors : []
    readonly property int count: monitors.length
    /*! An "All displays" row only earns its place once there is more than one. */
    readonly property bool showAll: count > 1
    readonly property bool available: Monitors.hasDisplayData(client)
    /*! Every display is blocked the same way: the guide above the rows shows the fix. */
    readonly property bool guideShowsFix: count > 0 && client.blockingProblem.code !== undefined
    /*! logicalId -> true while that display's limits are open. */
    property var expandedLimits: ({})

    function toggleLimits(logicalId) {
        expandedLimits = Monitors.toggleExpanded(expandedLimits, logicalId);
    }
}
