/*
 * Setup & offline helper card: pure QML (no C++ plugin import) so it renders
 * cleanly both when installed from KDE Store before the native daemon/plugin
 * is present, and when `sunreactord` is offline.
 */

pragma ComponentBehavior: Bound

import "../Translate.js" as Tr
import QtQuick
import QtQuick.Controls as QQC2
import QtQuick.Layouts
import org.kde.plasma.components as PlasmaComponents3
import org.kde.kirigami as Kirigami

Item {
    id: root

    property string domain: "plasma_applet_org.sunreactor.plasma"
    /*! The small system font at the popup's scale. */
    property real smallPointSize: Kirigami.Theme.smallFont.pointSize
    property bool pluginMissing: false
    property string iconName: "org.sunreactor.plasma"
    property string title: ""
    property string explanation: ""
    property bool showStartCommand: true
    property bool showInstallCommand: true

    readonly property string installCommand: "curl -fsSL https://raw.githubusercontent.com/arcanorca/SunReactor/main/install.sh | bash"
    /*! From the plugin, which knows what starts services here. */
    property string startCommand: ""
    readonly property string reloadCommand: "systemctl --user restart plasma-plasmashell.service"

    function tr(msg: string): string {
        return Tr.srI18nd(root.domain, msg); // qmllint disable unqualified
    }

    implicitWidth: card.implicitWidth
    implicitHeight: card.implicitHeight + Kirigami.Units.largeSpacing

    Rectangle {
        id: card

        anchors {
            left: parent.left
            right: parent.right
            verticalCenter: parent.verticalCenter
        }
        implicitHeight: layout.implicitHeight + 2 * Kirigami.Units.largeSpacing
        radius: Kirigami.Units.cornerRadius * 2
        // Opaque, and its ink is the pair of this colour: the skin behind it may
        // be light where the desktop is dark, or the other way round.
        color: Kirigami.Theme.backgroundColor
        border.width: 1
        border.color: Qt.alpha(Kirigami.Theme.textColor, 0.14)

        ColumnLayout {
            id: layout

            anchors {
                fill: parent
                margins: Kirigami.Units.largeSpacing
            }
            spacing: Kirigami.Units.mediumSpacing

            RowLayout {
                Layout.fillWidth: true
                spacing: Kirigami.Units.mediumSpacing

                Kirigami.Icon {
                    Layout.preferredWidth: Kirigami.Units.iconSizes.medium
                    Layout.preferredHeight: Kirigami.Units.iconSizes.medium
                    Layout.alignment: Qt.AlignTop
                    source: root.iconName
                }

                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: Kirigami.Units.smallSpacing / 2

                    PlasmaComponents3.Label {
                        Layout.fillWidth: true
                        text: root.title.length > 0
                            ? root.title
                            : root.tr("Install SunReactor Service")
                        textFormat: Text.PlainText
                        font.weight: Font.DemiBold
                        wrapMode: Text.WordWrap
                    }

                    PlasmaComponents3.Label {
                        Layout.fillWidth: true
                        text: root.explanation.length > 0
                            ? root.explanation
                            : root.tr("This KDE Store package needs the SunReactor background daemon and C++ Plasma plugin. Run one command to install everything automatically:")
                        textFormat: Text.PlainText
                        font.family: Kirigami.Theme.smallFont.family
                        font.pointSize: root.smallPointSize
                        color: Kirigami.Theme.textColor
                        wrapMode: Text.WordWrap
                    }
                }
            }

            ColumnLayout {
                Layout.fillWidth: true
                visible: !root.pluginMissing && root.showStartCommand && root.startCommand.length > 0
                spacing: Kirigami.Units.smallSpacing / 2

                PlasmaComponents3.Label {
                    Layout.fillWidth: true
                    text: root.tr("Start background service:")
                    textFormat: Text.PlainText
                    font.family: Kirigami.Theme.smallFont.family
                    font.pointSize: root.smallPointSize
                    opacity: 0.85
                }

                CopyCommand {
                    Layout.fillWidth: true
                    expand: true
                    domain: root.domain
                    command: root.startCommand
                }
            }

            ColumnLayout {
                Layout.fillWidth: true
                visible: root.showInstallCommand || root.pluginMissing
                spacing: Kirigami.Units.smallSpacing / 2

                PlasmaComponents3.Label {
                    Layout.fillWidth: true
                    text: root.pluginMissing
                        ? root.tr("1. Install daemon and native plugin:")
                        : root.tr("Not installed yet? Single-shot setup:")
                    textFormat: Text.PlainText
                    font.family: Kirigami.Theme.smallFont.family
                    font.pointSize: root.smallPointSize
                    opacity: 0.85
                }

                CopyCommand {
                    Layout.fillWidth: true
                    expand: true
                    domain: root.domain
                    command: root.installCommand
                }
            }

            ColumnLayout {
                Layout.fillWidth: true
                visible: root.pluginMissing
                spacing: Kirigami.Units.smallSpacing / 2

                PlasmaComponents3.Label {
                    Layout.fillWidth: true
                    text: root.tr("2. Reload Plasma:")
                    textFormat: Text.PlainText
                    font.family: Kirigami.Theme.smallFont.family
                    font.pointSize: root.smallPointSize
                    opacity: 0.85
                }

                CopyCommand {
                    Layout.fillWidth: true
                    expand: true
                    domain: root.domain
                    command: root.reloadCommand
                }
            }

            ColumnLayout {
                Layout.fillWidth: true
                visible: !root.pluginMissing
                spacing: Kirigami.Units.smallSpacing / 2

                PlasmaComponents3.Label {
                    Layout.fillWidth: true
                    text: root.tr("Still stuck? This report helps with a bug report:")
                    textFormat: Text.PlainText
                    font.family: Kirigami.Theme.smallFont.family
                    font.pointSize: root.smallPointSize
                    opacity: 0.85
                    wrapMode: Text.WordWrap
                }

                CopyCommand {
                    Layout.fillWidth: true
                    expand: true
                    domain: root.domain
                    command: "sunreactorctl doctor --report"
                }
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: Kirigami.Units.smallSpacing

                PlasmaComponents3.Label {
                    Layout.fillWidth: true
                    text: root.tr("Uninstall anytime with uninstall.sh (pass --purge to remove config).")
                    textFormat: Text.PlainText
                    font.family: Kirigami.Theme.smallFont.family
                    font.pointSize: root.smallPointSize
                    color: Kirigami.Theme.textColor
                    wrapMode: Text.WordWrap
                }

                PlasmaComponents3.ToolButton {
                    icon.name: "internet-web-browser"
                    text: "GitHub"
                    display: QQC2.AbstractButton.TextBesideIcon
                    font.family: Kirigami.Theme.smallFont.family
                    font.pointSize: root.smallPointSize
                    onClicked: Qt.openUrlExternally("https://github.com/arcanorca/SunReactor")
                }
            }
        }
    }
}
