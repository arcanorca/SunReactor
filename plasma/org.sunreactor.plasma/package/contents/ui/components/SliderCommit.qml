/*
 * The throttled write of a Qt Quick Controls slider: follows the handle, sends
 * `committed`, and hands the slider back to the daemon's value once the user is
 * done. While the handle is held, status updates do not move it: the daemon
 * reports what it has written, which lags behind the thumb.
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Templates as T

CommitThrottle {
    id: root

    required property T.Slider target
    /*! Where the handle rests while the daemon reports nothing. */
    property int unknownValue: 0

    function follow(): void {
        root.target.value = Qt.binding(() => root.reportedValue >= 0 ? root.reportedValue : root.unknownValue);
    }

    onCommitted: if (!root.target.pressed) {
        root.follow();
    }

    Connections {
        target: root.target

        function onMoved() {
            if (root.target.pressed) {
                root.schedule(Math.round(root.target.value));
            } else {
                root.nudge(Math.round(root.target.value));
            }
        }
        function onPressedChanged() {
            if (root.target.pressed) {
                // Drops the binding to the daemon's value for the drag.
                root.target.value = root.target.value;
            } else {
                root.release(Math.round(root.target.value));
                root.follow();
            }
        }
    }
}
