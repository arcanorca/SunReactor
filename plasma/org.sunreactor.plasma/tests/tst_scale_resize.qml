/*
 * The popup's resize rule (qmltestrunner, offscreen): what follows the window,
 * its limits, one write at the end, and no resize without a press.
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtTest

import "../package/contents/ui/components"

Item {
    id: stage

    width: 800
    height: 800

    Item {
        id: popup

        width: 300
        height: 400
    }

    ScaleResize {
        id: resize

        target: popup
        current: 100
        lowest: 60
        highest: 150
        floor: 217
        // What the content needs at the drawn scale, as in the widget.
        preferred: Qt.size(3 * (liveScale || current), 4 * (liveScale || current))
    }

    SignalSpy {
        id: committed

        target: resize
        signalName: "committed"
    }

    TestCase {
        name: "ScaleResize"
        when: windowShown

        function init(): void {
            resize.current = 100;
            popup.width = 300;
            popup.height = 400;
            committed.clear();
        }

        function test_restored_size_is_no_resize(): void {
            popup.width = 500;
            popup.height = 600;
            wait(0);
            verify(!resize.active);
            compare(resize.liveScale, 0);
            compare(committed.count, 0);
        }

        function test_width_leads_and_one_write_at_the_end(): void {
            resize.begin(Qt.RightEdge | Qt.BottomEdge);
            popup.width = 330;
            popup.height = 500;
            tryCompare(resize, "liveScale", 110);
            popup.width = 360;
            tryCompare(resize, "liveScale", 120);
            compare(committed.count, 0);
            resize.end();
            compare(committed.count, 1);
            compare(committed.signalArguments[0][0], 120);
            verify(!resize.active);
            compare(resize.liveScale, 0);
        }

        function test_top_or_bottom_follows_height(): void {
            resize.begin(Qt.BottomEdge);
            popup.height = 500;
            tryCompare(resize, "liveScale", 125);
            resize.end();
            compare(committed.signalArguments[0][0], 125);
        }

        // The limits and the held size are fixed at the press: Plasma resizes the
        // window whenever a hint moves.
        function test_limits_hold_still(): void {
            resize.begin(Qt.LeftEdge);
            compare(resize.minimum, Qt.size(217, 240));
            compare(resize.maximum, Qt.size(450, 600));
            compare(resize.held, Qt.size(300, 400));
            popup.width = 450;
            popup.height = 600;
            compare(resize.minimum, Qt.size(217, 240));
            compare(resize.maximum, Qt.size(450, 600));
            compare(resize.held, Qt.size(300, 400));
            popup.width = 2000;
            tryCompare(resize, "liveScale", 150);
            popup.width = 100;
            tryCompare(resize, "liveScale", 60);
            resize.end();
        }

        // Very likely let go: stored after a short quiet, and a resize that goes on
        // is followed as before.
        function test_rest_stores_and_may_go_on(): void {
            const popupResize = findChild(resize, "popupResize");
            resize.begin(Qt.RightEdge);
            popup.width = 330;
            tryCompare(resize, "liveScale", 110);
            popupResize.rested();
            verify(!resize.settled);
            tryVerify(() => resize.settled);
            compare(committed.count, 1);
            compare(committed.signalArguments[0][0], 110);
            popup.width = 360;
            tryCompare(resize, "liveScale", 120);
            verify(!resize.settled);
            wait(100);
            compare(committed.count, 1);
            resize.end();
            compare(committed.count, 2);
            compare(committed.signalArguments[1][0], 120);
        }

        function test_a_click_writes_nothing(): void {
            resize.begin(Qt.RightEdge);
            resize.end();
            compare(committed.count, 0);
        }
    }
}
