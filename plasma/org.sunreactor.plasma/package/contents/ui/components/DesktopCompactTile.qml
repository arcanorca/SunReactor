/*
 * Compact desktop representation shown when the user resizes a desktop widget
 * below the full-UI footprint. Keeps the active skin's framing and PanelView
 * live at any tiny size (down to Plasma's 3-gridUnit minimum), pauses/resumes
 * on middle-click, and opens the full interactive popup on click or Space/Enter.
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import org.kde.plasma.core as PlasmaCore
import org.kde.kirigami as Kirigami
import org.sunreactor.plasma

import "../DesktopLayoutHelper.js" as DesktopLayoutHelper
import "../engine"
import "../panel"

MouseArea {
    id: root

    required property Theme theme
    required property SunReactorClient client
    property var plasmoidItem: null

    property string panelMode: "sky"
    property string displayId: ""
    property bool showTemperature: true
    property bool showElevation: false
    property int defaultSuspendMinutes: 60
    property string skySource: ""

    readonly property bool popupOpen: popupLoader.active && popupLoader.item !== null && popupLoader.item.visible // qmllint disable missing-property
    readonly property var layoutSpec: DesktopLayoutHelper.computeCompactViewLayout(
        root.width, root.height, root.theme.gridUnit)

    function closePopup(): void {
        if (popupLoader.item) {
            popupLoader.item.visible = false; // qmllint disable missing-property
        }
    }

    function togglePopup(): void {
        if (popupLoader.item && popupLoader.item.visible) { // qmllint disable missing-property
            popupLoader.item.visible = false; // qmllint disable missing-property
            return;
        }
        popupLoader.active = true;
        if (popupLoader.item) {
            popupLoader.item.visible = true; // qmllint disable missing-property
        }
    }

    function togglePause(): void {
        if (root.client.isSuspended) {
            root.client.resume();
        } else {
            const minutes = root.defaultSuspendMinutes > 0 ? root.defaultSuspendMinutes : 60;
            root.client.suspend(minutes);
        }
    }

    activeFocusOnTab: true
    hoverEnabled: true
    acceptedButtons: Qt.LeftButton | Qt.MiddleButton
    cursorShape: Qt.PointingHandCursor
    clip: true

    Accessible.role: Accessible.Button
    Accessible.name: root.plasmoidItem ? root.plasmoidItem.toolTipMainText : "SunReactor" // qmllint disable missing-property
    Accessible.description: root.plasmoidItem ? root.plasmoidItem.toolTipSubText : "" // qmllint disable missing-property
    Accessible.onPressAction: root.togglePopup()

    onVisibleChanged: {
        if (!visible) {
            closePopup();
        }
    }

    Keys.onPressed: event => {
        if (event.key === Qt.Key_Space || event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
            root.togglePopup();
            event.accepted = true;
        } else if (event.key === Qt.Key_Escape && root.popupOpen) {
            root.closePopup();
            event.accepted = true;
        }
    }

    onClicked: mouse => {
        if (mouse.button === Qt.MiddleButton) {
            root.togglePause();
        } else {
            root.togglePopup();
        }
    }

    Frame {
        anchors.fill: parent
        visible: root.theme.available
        theme: root.theme
        pixel: false
        fillColor: root.theme.bg
        color: root.containsMouse || root.activeFocus ? root.theme.borderActive : root.theme.line
        style: root.theme.border === "none" ? "none" : "line"
    }

    PlasmaCore.ToolTipArea {
        anchors.fill: parent
        active: !root.popupOpen && root.plasmoidItem !== null
        mainText: root.plasmoidItem ? root.plasmoidItem.toolTipMainText : "" // qmllint disable missing-property
        subText: root.plasmoidItem ? root.plasmoidItem.toolTipSubText : "" // qmllint disable missing-property
        textFormat: Text.PlainText
        location: PlasmaCore.Types.Floating

        // Match PanelView's contrast tokens to the themed tile surface instead
        // of the desktop shell's global palette without a self-referential loop.
        Item {
            id: surfaceScope

            anchors.fill: parent
            Kirigami.Theme.inherit: !root.theme.available

            Binding {
                when: root.theme.available
                target: surfaceScope
                property: "Kirigami.Theme.backgroundColor"
                value: root.theme.bg
            }
            Binding {
                when: root.theme.available
                target: surfaceScope
                property: "Kirigami.Theme.textColor"
                value: root.theme.fg
            }

            PanelView {
                id: panelView

                anchors.centerIn: parent
                theme: root.theme
                client: root.client
                mode: root.panelMode
                displayId: root.displayId
                showTemperature: root.showTemperature
                showElevation: root.showElevation
                vertical: root.layoutSpec.vertical
                square: root.layoutSpec.square
                thickness: root.layoutSpec.thickness
                skySource: root.skySource
                hovered: root.containsMouse
                scale: Math.min(1.0,
                    root.layoutSpec.availW / Math.max(1, implicitWidth),
                    root.layoutSpec.availH / Math.max(1, implicitHeight))
            }
        }
    }

    Loader {
        id: popupLoader

        active: false
        sourceComponent: Component {
            PlasmaCore.AppletPopup {
                id: popup

                readonly property Item contentRoot: popupBody.loadedItem
                readonly property bool menuOpen: contentRoot !== null
                    && contentRoot.activePopupMenus > 0 // qmllint disable missing-property
                readonly property bool contentHovered: contentRoot !== null
                    && contentRoot.popupHovered === true // qmllint disable missing-property

                floating: true
                visualParent: root
                hideOnWindowDeactivate: false
                backgroundHints: PlasmaCore.AppletPopup.StandardBackground

                Timer {
                    id: deactivateGrace

                    interval: 600
                    onTriggered: {
                        if (popup.visible && !popup.active && !popup.contentHovered && !popup.menuOpen) {
                            popup.visible = false;
                        }
                    }
                }

                onActiveChanged: {
                    if (active || menuOpen) {
                        deactivateGrace.stop();
                    } else if (visible) {
                        deactivateGrace.restart();
                    }
                }

                onContentHoveredChanged: {
                    if (contentHovered || menuOpen) {
                        deactivateGrace.stop();
                    } else if (visible && !active) {
                        deactivateGrace.restart();
                    }
                }

                onMenuOpenChanged: {
                    if (menuOpen) {
                        deactivateGrace.stop();
                    } else if (visible && !active && !contentHovered) {
                        deactivateGrace.restart();
                    }
                }

                onVisibleChanged: {
                    if (!visible) {
                        deactivateGrace.stop();
                        if (contentRoot && typeof contentRoot.closePopups === "function") { // qmllint disable missing-property
                            contentRoot.closePopups(); // qmllint disable missing-property
                        }
                    }
                }

                mainItem: Item {
                    id: popupBody

                    readonly property Item loadedItem: contentLoader.item as Item

                    implicitWidth: loadedItem ? loadedItem.Layout.preferredWidth : Kirigami.Units.gridUnit * 19
                    implicitHeight: loadedItem ? loadedItem.Layout.preferredHeight : Kirigami.Units.gridUnit * 20
                    Layout.minimumWidth: loadedItem ? loadedItem.Layout.minimumWidth : Kirigami.Units.gridUnit * 16
                    Layout.preferredWidth: implicitWidth
                    Layout.maximumWidth: loadedItem ? loadedItem.Layout.maximumWidth : Kirigami.Units.gridUnit * 40
                    Layout.minimumHeight: loadedItem ? loadedItem.Layout.minimumHeight : Kirigami.Units.gridUnit * 14
                    Layout.preferredHeight: implicitHeight
                    Layout.maximumHeight: loadedItem ? loadedItem.Layout.maximumHeight : Kirigami.Units.gridUnit * 34

                    Loader {
                        id: contentLoader

                        anchors.fill: parent
                        active: popup.visible

                        onActiveChanged: {
                            if (active) {
                                setSource(Qt.resolvedUrl("../FullRepresentation.qml"), {
                                    client: root.client,
                                    desktopEmbedded: false,
                                });
                            } else {
                                source = "";
                            }
                        }
                    }
                }
            }
        }

        onLoaded: {
            if (item) {
                item.visible = true; // qmllint disable missing-property
            }
        }
    }
}
