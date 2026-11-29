/*
 * Live, freely resizable KDE Plasma Desktop representation of SunReactor.
 *
 * - At normal/large desktop sizes (>= 16 gu x 10 gu), hosts FullRepresentation
 *   at 1:1 native scale without uniform zoom shrinking or bottom padding gaps,
 *   reflowing horizontally, scrolling cleanly when shortened, and auto-fitting
 *   container height when switching between Brightness and Weather tabs.
 * - When shrunk below that threshold (down to Plasma's 3 gu minimum), collapses
 *   cleanly into DesktopCompactTile, keeping live readout/weather visible and
 *   opening the full interactive popup on click.
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import org.kde.plasma.plasmoid
import org.kde.kirigami as Kirigami
import org.sunreactor.plasma

import "components"
import "DesktopLayoutHelper.js" as DesktopLayoutHelper

Item {
    id: root

    required property SunReactorClient client
    property var plasmoidItem: null

    readonly property alias theme: inner.theme
    readonly property alias harness: inner.harness
    readonly property alias harnessWindow: inner.harnessWindow
    readonly property alias popupHovered: inner.popupHovered
    readonly property alias activePopupMenus: inner.activePopupMenus
    readonly property alias shownPage: inner.shownPage
    readonly property alias popupHeight: inner.popupHeight
    property alias currentPage: inner.currentPage

    readonly property var plasmoidCfg: Plasmoid.configuration // qmllint disable missing-property
    readonly property var fullThresholds: DesktopLayoutHelper.fullThresholds(inner.theme.gridUnit)
    readonly property bool isCompact: DesktopLayoutHelper.isCompactSize(
        root.width, root.height, inner.theme.gridUnit)

    property var containerItem: null
    property bool _fitting: false
    property bool userCustomHeight: false
    property bool pendingTabFit: false
    property real lastFittedHeight: -1
    property real preGrowY: -1
    property real preGrowH: -1

    function refreshContainer(): void {
        root.containerItem = DesktopLayoutHelper.findDesktopContainer(root);
    }

    function fitContainer(forceTabSwitch: bool): void {
        if (root.isCompact || root.width <= 0 || root.height <= 0 || root._fitting) {
            return;
        }
        const c = root.containerItem ? root.containerItem : DesktopLayoutHelper.findDesktopContainer(root);
        if (!c || !c.layout || c.dragActive) {
            return;
        }
        if (!forceTabSwitch && root.userCustomHeight) {
            return;
        }

        const rawPadV = (Number(c.topPadding) || 0) + (Number(c.bottomPadding) || 0);
        const padV = rawPadV > 0 ? rawPadV : Math.max(0, c.height - root.height);
        const cellH = c.layout.cellHeight > 0 ? c.layout.cellHeight : 1;
        const minH = Math.max(cellH, Math.ceil(root.Layout.minimumHeight + padV));
        const layoutH = c.layout.height > 0 ? c.layout.height : 0;

        c.layout.releaseSpace(c);
        const geo = DesktopLayoutHelper.computeAutoFitGeometry({
            currentX: c.x,
            currentY: c.y,
            currentW: c.width,
            currentH: c.height,
            wantedContentH: inner.popupHeight,
            padV: padV,
            minContainerH: minH,
            layoutH: layoutH,
            cellH: cellH,
            preGrowY: root.preGrowY,
            preGrowH: root.preGrowH,
            isRectAvailable: (x, y, w, h) => c.layout.isRectAvailable(x, y, w, h),
        });

        root._fitting = true;
        try {
            if (geo.changed) {
                c.y = geo.y;
                c.height = geo.height;
                if (forceTabSwitch) {
                    root.userCustomHeight = false;
                }
            }
            c.layout.positionItem(c);
            if (typeof c.layout.save === "function") {
                c.layout.save();
            }
            root.preGrowY = geo.preGrowY;
            root.preGrowH = geo.preGrowH;
            root.lastFittedHeight = c.height;
        } finally {
            root._fitting = false;
        }
    }

    function showPage(page: string): void {
        inner.showPage(page);
    }

    function closePopups(): void {
        inner.closePopups();
        compactTile.closePopup();
    }

    Layout.minimumWidth: Math.round(Kirigami.Units.gridUnit * 3)
    Layout.minimumHeight: Math.round(Kirigami.Units.gridUnit * 3)
    Layout.preferredWidth: inner.popupWidth
    Layout.preferredHeight: inner.popupHeight
    Layout.maximumWidth: Number.POSITIVE_INFINITY
    Layout.maximumHeight: Number.POSITIVE_INFINITY
    clip: true

    onParentChanged: refreshContainer()
    Window.onWindowChanged: refreshContainer()
    Component.onCompleted: {
        refreshContainer();
        if (!root.isCompact) {
            Qt.callLater(() => root.fitContainer(false));
        }
    }

    onIsCompactChanged: {
        if (root.isCompact) {
            root.pendingTabFit = false;
            tabFitSettle.stop();
            inner.closePopups();
        } else {
            compactTile.closePopup();
        }
    }

    Timer {
        id: tabFitSettle

        interval: 320
        onTriggered: {
            if (root.pendingTabFit) {
                root.fitContainer(true);
                root.pendingTabFit = false;
            }
        }
    }

    Connections {
        target: root.containerItem
        ignoreUnknownSignals: true

        function onDragActiveChanged(): void {
            const c = root.containerItem;
            if (c && c.dragActive) {
                root.userCustomHeight = true;
                root.pendingTabFit = false;
                tabFitSettle.stop();
                root.preGrowY = -1;
                root.preGrowH = -1;
            }
        }

        function onHeightChanged(): void {
            const c = root.containerItem;
            if (!c || root._fitting || root.lastFittedHeight <= 0) {
                return;
            }
            const cellH = c.layout && c.layout.cellHeight > 0 ? c.layout.cellHeight : 16;
            if (Math.abs(c.height - root.lastFittedHeight) > cellH) {
                root.userCustomHeight = true;
                root.pendingTabFit = false;
                tabFitSettle.stop();
                root.preGrowY = -1;
                root.preGrowH = -1;
            }
        }
    }

    FullRepresentation {
        id: inner

        client: root.client
        desktopEmbedded: true
        desktopCompact: root.isCompact
        visible: !root.isCompact
        x: 0
        y: 0
        width: root.isCompact
            ? Math.max(root.fullThresholds.minWidth, root.width)
            : Math.max(1, root.width)
        height: root.isCompact
            ? Math.max(root.fullThresholds.minHeight, root.height)
            : Math.max(1, root.height)

        onShownPageChanged: {
            if (!root.isCompact) {
                root.pendingTabFit = true;
                tabFitSettle.restart();
                Qt.callLater(() => root.fitContainer(true));
            }
        }
        onPopupHeightChanged: {
            if (!root.isCompact) {
                if (root.pendingTabFit) {
                    Qt.callLater(() => root.fitContainer(true));
                } else if (!root.userCustomHeight) {
                    Qt.callLater(() => root.fitContainer(false));
                }
            }
        }
    }

    DesktopCompactTile {
        id: compactTile

        anchors.fill: parent
        visible: root.isCompact
        theme: inner.theme
        client: root.client
        plasmoidItem: root.plasmoidItem
        panelMode: root.plasmoidCfg ? root.plasmoidCfg.panelMode : "sky"
        displayId: root.plasmoidCfg ? root.plasmoidCfg.panelDisplay : ""
        showTemperature: root.plasmoidCfg ? root.plasmoidCfg.showTemperature : true
        showElevation: root.plasmoidCfg ? root.plasmoidCfg.showSolarElevation : false
        defaultSuspendMinutes: root.plasmoidCfg ? root.plasmoidCfg.defaultSuspendMinutes : 60
        skySource: root.plasmoidItem ? Plasmoid.icon : ""
    }
}
