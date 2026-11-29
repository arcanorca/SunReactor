/*
 * CI-safe desktop layout unit tests (qmltestrunner, offscreen): exercises
 * DesktopLayoutHelper thresholds, cell snapping, bottom-edge shift/restore,
 * collision clamping, DesktopCompactTile popup lifecycle, and
 * DesktopRepresentation mode switching with a lightweight mock container
 * (no plasma-workspace ContainmentLayoutManager import required).
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtTest
import org.kde.kirigami as Kirigami
import org.sunreactor.plasma

import "../package/contents/ui"
import "../package/contents/ui/components"
import "../package/contents/ui/engine"
import "../package/contents/ui/DesktopLayoutHelper.js" as Helper

Item {
    id: stage

    width: 1200
    height: 900

    readonly property var braunSpec: ({
        id: "braun", name: "Braun", family: "instrument", glyphStyle: "rounded", legacy: false,
        palette: { bg: "#161616", fg: "#f2f2f0", accent: "#ff5500", secondaryAccent: "#f0b01e",
                   borderActive: "#ff5500", borderInactive: "#404040", textMuted: "#8a8781",
                   success: "#248a3d", warning: "#d97706", error: "#dc2626" },
        widget: { renderer: "vector", font: "sans", pixelScale: 0, density: "comfortable", border: "line",
                  radius: 4, dither: "none", glow: 0, shades: [],
                  modules: ["telemetry", "curve", "displays", "automation", "weather", "forecast", "suntimes"] },
    })

    Theme {
        id: stubTheme
        spec: stage.braunSpec
    }

    SunReactorClient {
        id: offlineClient
        socketPath: "/nonexistent/sunreactor-desktop-helper-test.sock"
    }

    DesktopCompactTile {
        id: standaloneTile
        x: 20
        y: 20
        width: 72
        height: 72
        theme: stubTheme
        client: offlineClient
    }

    Item {
        id: mockLayout
        anchors.fill: parent

        readonly property real cellHeight: 16
        property int positionCalls: 0
        property int saveCalls: 0

        function releaseSpace(item: Item): void {}
        function isRectAvailable(x: real, y: real, w: real, h: real): bool { return true; }
        function positionItem(item: Item): void {
            positionCalls += 1;
            item.height = Helper.snapUpToCell(item.height, cellHeight);
        }
        function save(): void { saveCalls += 1; }

        Item {
            id: mockContainer

            readonly property alias layout: mockLayout
            property bool dragActive: false
            property real topPadding: 0
            property real bottomPadding: 0

            x: 160
            y: 80
            width: 352
            height: 352

            DesktopRepresentation {
                id: desktopRep
                anchors.fill: parent
                client: offlineClient
            }
        }
    }

    TestCase {
        name: "DesktopHelper"
        when: windowShown

        function test_thresholds_and_compact_detection() {
            const t = Helper.fullThresholds(18);
            compare(t.minWidth, 288);
            compare(t.minHeight, 180);

            verify(!Helper.isCompactSize(0, 0, 18));
            verify(!Helper.isCompactSize(0, 400, 18));

            verify(Helper.isCompactSize(54, 54, 18));
            verify(Helper.isCompactSize(96, 96, 18));
            verify(Helper.isCompactSize(200, 400, 18));
            verify(Helper.isCompactSize(400, 120, 18));

            verify(!Helper.isCompactSize(288, 180, 18));
            verify(!Helper.isCompactSize(342, 380, 18));
            verify(!Helper.isCompactSize(640, 260, 18));
        }

        function test_compact_view_layout() {
            const sq = Helper.computeCompactViewLayout(64, 64, 18);
            verify(sq.square);
            verify(!sq.vertical);
            verify(sq.thickness > 0 && sq.thickness <= sq.availW && sq.thickness <= sq.availH);

            const wide = Helper.computeCompactViewLayout(200, 80, 18);
            verify(!wide.square);
            verify(!wide.vertical);
            verify(wide.thickness <= wide.availH);

            const tall = Helper.computeCompactViewLayout(80, 200, 18);
            verify(!tall.square);
            verify(tall.vertical);
            verify(tall.thickness <= tall.availW);
        }

        function test_autofit_geometry_snaps_shifts_and_avoids_collisions() {
            const grow = Helper.computeAutoFitGeometry({
                currentX: 160, currentY: 80, currentW: 352, currentH: 352,
                wantedContentH: 535, padV: 0, minContainerH: 48,
                layoutH: 1000, cellH: 16, preGrowY: -1, preGrowH: -1,
            });
            verify(grow.changed);
            compare(grow.height, 544);
            compare(grow.y, 80);

            const shrink = Helper.computeAutoFitGeometry({
                currentX: 160, currentY: 80, currentW: 352, currentH: 544,
                wantedContentH: 342, padV: 0, minContainerH: 48,
                layoutH: 1000, cellH: 16, preGrowY: -1, preGrowH: -1,
            });
            verify(shrink.changed);
            compare(shrink.height, 352);
            compare(shrink.y, 80);

            const bottomGrow = Helper.computeAutoFitGeometry({
                currentX: 160, currentY: 608, currentW: 352, currentH: 352,
                wantedContentH: 535, padV: 0, minContainerH: 48,
                layoutH: 1000, cellH: 16, preGrowY: -1, preGrowH: -1,
            });
            verify(bottomGrow.changed);
            compare(bottomGrow.height, 544);
            verify(bottomGrow.y + bottomGrow.height <= 1000);
            compare(bottomGrow.preGrowY, 608);
            compare(bottomGrow.preGrowH, 352);

            const bottomRestore = Helper.computeAutoFitGeometry({
                currentX: 160, currentY: bottomGrow.y, currentW: 352, currentH: bottomGrow.height,
                wantedContentH: 342, padV: 0, minContainerH: 48,
                layoutH: 1000, cellH: 16,
                preGrowY: bottomGrow.preGrowY, preGrowH: bottomGrow.preGrowH,
            });
            verify(bottomRestore.changed);
            compare(bottomRestore.y, 608);
            compare(bottomRestore.height, 352);
            compare(bottomRestore.preGrowY, -1);

            const blocked = Helper.computeAutoFitGeometry({
                currentX: 160, currentY: 80, currentW: 352, currentH: 352,
                wantedContentH: 535, padV: 0, minContainerH: 48,
                layoutH: 1000, cellH: 16, preGrowY: -1, preGrowH: -1,
                isRectAvailable: (x, y, w, h) => y === 80 && h <= 432,
            });
            verify(blocked.changed);
            compare(blocked.y, 80);
            compare(blocked.height, 432);
        }

        function test_compact_tile_interaction() {
            standaloneTile.width = 72;
            standaloneTile.height = 72;
            verify(standaloneTile.layoutSpec.square);
            verify(!standaloneTile.popupOpen);

            mouseClick(standaloneTile, 36, 36, Qt.LeftButton);
            tryVerify(() => standaloneTile.popupOpen, 2000, "click opens floating popup");

            standaloneTile.closePopup();
            tryVerify(() => !standaloneTile.popupOpen, 2000, "closePopup hides floating popup");
        }

        function test_desktop_representation_modes() {
            verify(desktopRep.Layout.minimumWidth <= Math.round(Kirigami.Units.gridUnit * 3) + 1);
            verify(desktopRep.Layout.minimumHeight <= Math.round(Kirigami.Units.gridUnit * 3) + 1);
            compare(Helper.findDesktopContainer(desktopRep), mockContainer);

            const fullW = Math.max(400, desktopRep.fullThresholds.minWidth + 32);
            const fullH = Math.max(360, desktopRep.fullThresholds.minHeight + 120);
            mockContainer.width = fullW;
            mockContainer.height = fullH;
            wait(50);
            verify(!desktopRep.isCompact);

            let fullChild = null;
            for (let i = 0; i < desktopRep.children.length; ++i) {
                const ch = desktopRep.children[i];
                if (ch && ch.desktopEmbedded === true) {
                    fullChild = ch;
                    break;
                }
            }
            verify(fullChild !== null);
            compare(fullChild.scale, 1.0);
            compare(fullChild.width, desktopRep.width);
            compare(fullChild.height, desktopRep.height);
            verify(!fullChild.desktopCompact);

            mockContainer.dragActive = true;
            mockContainer.width = 80;
            mockContainer.height = 80;
            mockContainer.dragActive = false;
            wait(50);
            verify(desktopRep.isCompact);
            verify(fullChild.desktopCompact);
            verify(!fullChild.visible);
            compare(mockContainer.width, 80);
            compare(mockContainer.height, 80);

            mockContainer.width = fullW;
            mockContainer.height = fullH;
            wait(50);
            verify(!desktopRep.isCompact);
            verify(!fullChild.desktopCompact);
            verify(fullChild.visible);
            compare(fullChild.scale, 1.0);
        }
    }
}
