/*
 * Desktop representation unit and containment-integration tests
 * (qmltestrunner, offscreen): DesktopLayoutHelper thresholds, cell snapping,
 * bottom-edge shift/restore, collision clamping, DesktopCompactTile popup
 * lifecycle, and DesktopRepresentation inside Plasma's AppletsLayout +
 * ItemContainer.
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import QtTest
import org.kde.kirigami as Kirigami
import org.kde.plasma.private.containmentlayoutmanager as ContainmentLayoutManager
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
        socketPath: "/nonexistent/sunreactor-desktop-layout-test.sock"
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

    ContainmentLayoutManager.AppletsLayout {
        id: desktopLayout

        anchors.fill: parent
        cellWidth: 16
        cellHeight: 16
        minimumItemWidth: 48
        minimumItemHeight: 48

        ContainmentLayoutManager.ItemContainer {
            id: container

            key: "sunreactor-test"
            x: 160
            y: 80
            width: 352
            height: 352

            Layout.minimumWidth: desktopRep.Layout.minimumWidth
            Layout.minimumHeight: desktopRep.Layout.minimumHeight
            Layout.preferredWidth: desktopRep.Layout.preferredWidth
            Layout.preferredHeight: desktopRep.Layout.preferredHeight

            contentItem: DesktopRepresentation {
                id: desktopRep
                client: offlineClient
            }

            Binding {
                target: desktopRep
                property: "width"
                value: container.contentWidth
            }
            Binding {
                target: desktopRep
                property: "height"
                value: container.contentHeight
            }
        }
    }

    TestCase {
        name: "DesktopLayout"
        when: windowShown

        function test_thresholds_and_compact_detection() {
            const t = Helper.fullThresholds(18);
            compare(t.minWidth, 288);
            compare(t.minHeight, 180);

            // Unlaid-out sizes never falsely trigger compact mode.
            verify(!Helper.isCompactSize(0, 0, 18));
            verify(!Helper.isCompactSize(0, 400, 18));

            // Tiny squares, narrow columns, and short bars collapse to compact mode.
            verify(Helper.isCompactSize(54, 54, 18));
            verify(Helper.isCompactSize(96, 96, 18));
            verify(Helper.isCompactSize(200, 400, 18));
            verify(Helper.isCompactSize(400, 120, 18));

            // Threshold boundary and full-mode sizes stay in full representation.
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
            // 1. Growing for Weather snaps UP to cellHeight (16px) so nothing clips.
            const grow = Helper.computeAutoFitGeometry({
                currentX: 160, currentY: 80, currentW: 352, currentH: 352,
                wantedContentH: 535, padV: 0, minContainerH: 48,
                layoutH: 1000, cellH: 16, preGrowY: -1, preGrowH: -1,
            });
            verify(grow.changed);
            compare(grow.height, 544);
            compare(grow.y, 80);

            // 2. Shrinking back for Brightness snaps UP to 352 with zero bottom gap.
            const shrink = Helper.computeAutoFitGeometry({
                currentX: 160, currentY: 80, currentW: 352, currentH: 544,
                wantedContentH: 342, padV: 0, minContainerH: 48,
                layoutH: 1000, cellH: 16, preGrowY: -1, preGrowH: -1,
            });
            verify(shrink.changed);
            compare(shrink.height, 352);
            compare(shrink.y, 80);

            // 3. Near bottom edge: shifts Y upward and saves preGrowY/H, then restores on shrink.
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

            // 4. Obstacle below: clamps growth to available space instead of relocating.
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

            standaloneTile.width = 180;
            standaloneTile.height = 72;
            verify(!standaloneTile.layoutSpec.square);
            verify(!standaloneTile.layoutSpec.vertical);

            standaloneTile.width = 72;
            standaloneTile.height = 180;
            verify(!standaloneTile.layoutSpec.square);
            verify(standaloneTile.layoutSpec.vertical);
        }

        function test_desktop_representation_container_modes() {
            // Minimum size allows shrinking all the way down to Plasma's 3 gu cell floor.
            verify(desktopRep.Layout.minimumWidth <= Math.round(Kirigami.Units.gridUnit * 3) + 1);
            verify(desktopRep.Layout.minimumHeight <= Math.round(Kirigami.Units.gridUnit * 3) + 1);
            compare(Helper.findDesktopContainer(desktopRep), container);

            // Normal desktop size stays in full 1:1 mode (no uniform zoom shrink).
            const fullW = Math.max(400, desktopRep.fullThresholds.minWidth + 32);
            const fullH = Math.max(360, desktopRep.fullThresholds.minHeight + 120);
            desktopLayout.releaseSpace(container);
            container.width = fullW;
            container.height = fullH;
            desktopLayout.positionItem(container);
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
            verify(fullChild !== null, "DesktopRepresentation hosts FullRepresentation");
            compare(fullChild.scale, 1.0);
            compare(fullChild.width, desktopRep.width);
            compare(fullChild.height, desktopRep.height);
            verify(!fullChild.desktopCompact);

            // Shrinking to tiny size (as user resize handles do in editMode) switches cleanly into compact tile.
            desktopLayout.editMode = true;
            container.editMode = true;
            desktopLayout.releaseSpace(container);
            container.width = 80;
            container.height = 80;
            desktopLayout.positionItem(container);
            wait(50);
            compare(container.width, 80);
            compare(desktopRep.width, 80);
            compare(desktopRep.height, 80);
            verify(desktopRep.isCompact);
            verify(fullChild.desktopCompact);
            verify(!fullChild.visible);
            compare(container.width, 80);
            compare(container.height, 80);

            // Expanding back restores full 1:1 mode.
            desktopLayout.releaseSpace(container);
            container.width = fullW;
            container.height = fullH;
            desktopLayout.positionItem(container);
            container.editMode = false;
            desktopLayout.editMode = false;
            wait(50);
            verify(!desktopRep.isCompact);
            verify(!fullChild.desktopCompact);
            verify(fullChild.visible);
            compare(fullChild.scale, 1.0);
        }
    }
}
