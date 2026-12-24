/*
 * The popup's resize corner (qmltestrunner, offscreen): start, step, clamp,
 * one write on release, Escape and double click.
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtTest

import "../package/contents/ui/components"
import "../package/contents/ui/engine/ScaleHelper.js" as ScaleHelper

Item {
    id: stage

    width: 600
    height: 600

    // A popup of 300 x 400 with room around it for the pointer to leave it.
    ScaleGrip {
        id: grip

        x: 200
        y: 150
        width: 300
        height: 400
        current: 100
        minimum: 70
        maximum: 160
    }

    SignalSpy {
        id: committed

        target: grip
        signalName: "committed"
    }

    TestCase {
        name: "ScaleGrip"
        when: windowShown

        // Top-left grip, opposite corner (300, 400): p scaled away from it by k.
        function at(k: real): point {
            return Qt.point(300 - 295 * k, 400 - 395 * k);
        }

        function press(): void {
            mousePress(grip, 5, 5);
        }

        function moveTo(k: real): void {
            const p = at(k);
            mouseMove(grip, p.x, p.y);
        }

        function release(k: real): void {
            const p = at(k);
            mouseRelease(grip, p.x, p.y);
        }

        function init(): void {
            // Past the double-click interval, so presses of two tests do not join.
            wait(Qt.styleHints.mouseDoubleClickInterval + 50);
            grip.current = 100;
            committed.clear();
        }

        function test_arithmetic(): void {
            compare(ScaleHelper.dragScale(100, 200, 200, 50, 250), 100);
            compare(ScaleHelper.dragScale(115, 200, 224, 50, 250), 130);
            compare(ScaleHelper.dragScale(100, 200, 10, 70, 250), 70);
            compare(ScaleHelper.dragScale(100, 200, 900, 50, 160), 160);
            compare(ScaleHelper.fittingScale(100, 400, 600, 1920, 1080), 135);
            compare(ScaleHelper.fittingScale(100, 400, 100, 9000, 9000), 250);
        }

        function test_release_writes_once(): void {
            press();
            moveTo(1.1);
            moveTo(1.23);
            moveTo(1.31);
            verify(grip.dragging);
            compare(grip.value, 130);
            compare(committed.count, 0);
            release(1.31);
            verify(!grip.dragging);
            compare(committed.count, 1);
            compare(committed.signalArguments[0][0], 130);
        }

        function test_clamp(): void {
            press();
            moveTo(0.3);
            compare(grip.value, 70);
            moveTo(2);
            compare(grip.value, 160);
            release(2);
            compare(committed.signalArguments[0][0], 160);
        }

        function test_click_writes_nothing(): void {
            press();
            mouseMove(grip, 6, 6);
            mouseRelease(grip, 6, 6);
            compare(committed.count, 0);
        }

        function test_escape(): void {
            press();
            moveTo(1.3);
            keyClick(Qt.Key_Escape);
            verify(!grip.dragging);
            moveTo(1.4);
            release(1.4);
            compare(committed.count, 0);
        }

        function test_double_click(): void {
            mouseDoubleClickSequence(grip, 5, 5);
            compare(committed.count, 1);
            compare(committed.signalArguments[0][0], 0);
        }
    }
}
