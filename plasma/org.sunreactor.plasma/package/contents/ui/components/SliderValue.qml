/*
 * The value of a hand-drawn slider: what to draw (the user's own value while
 * they are at it, else the daemon's) and the throttled write. The slider feeds
 * it the pointer (drag, finish, `pressed`) and the keys (step, set) and sends
 * `committed` to the daemon.
 */

pragma ComponentBehavior: Bound

import QtQuick

CommitThrottle {
    id: root

    /*! What the daemon reports, or -1 when unknown. */
    property int value: -1
    property int from: 0
    property int to: 100
    /*! The pointer holds the handle: status updates must not move it. */
    property bool pressed: false

    /*! The user's own value, or -1 when the daemon's is shown. */
    property int ownValue: -1
    readonly property bool editing: ownValue >= 0
    readonly property int shown: editing ? ownValue : Math.max(from, Math.min(to, value))

    reportedValue: value

    function _take(v: real): int {
        ownValue = Math.max(from, Math.min(to, Math.round(v)));
        return ownValue;
    }
    /*! The pointer is at v. */
    function drag(v: real): void {
        schedule(_take(v));
    }
    /*! A key asks for v. */
    function set(v: real): void {
        if (value >= 0 || editing) {
            nudge(_take(v));
            settle.restart();
        }
    }
    /*! A key moves the value by delta. */
    function step(delta: int): void {
        set(shown + delta);
    }
    /*! The pointer let go. */
    function finish(): void {
        release(editing ? ownValue : undefined);
        settle.restart();
    }

    function _follow(): void {
        if (!pressed && !pending) {
            ownValue = -1;
        }
    }
    onValueChanged: _follow()

    // The daemon may answer late, or keep its value: show the user's for a while.
    Timer {
        id: settle

        interval: 1500
        onTriggered: root._follow()
    }
}
