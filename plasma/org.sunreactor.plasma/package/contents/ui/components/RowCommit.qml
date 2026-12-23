/*
 * The write of a Qt Quick Controls slider bound to a display row: SliderCommit
 * fed with the row's percentage or one of its limits.
 */

pragma ComponentBehavior: Bound

import QtQuick

import "../modules"

SliderCommit {
    id: root

    required property DisplayRowModel entry
    /*! "percent", "minPct" or "maxPct". */
    property string field: "percent"

    reportedValue: root.entry[root.field]
    unknownValue: root.field === "maxPct" ? 100 : 0
    onCommitted: v => {
        if (root.field === "minPct") {
            root.entry.setMin(v);
        } else if (root.field === "maxPct") {
            root.entry.setMax(v);
        } else {
            root.entry.request(v);
        }
    }
}
