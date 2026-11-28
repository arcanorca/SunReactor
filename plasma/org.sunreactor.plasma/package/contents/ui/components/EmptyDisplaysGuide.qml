/*
 * Onboarding helper card shown when sunreactord is running, but no displays
 * have been configured yet (e.g. fresh GitHub / source / manual install before
 * running the interactive TUI setup wizard). Guides the user to configure
 * monitors, city/location, and sun schedule via `sunreactorctl tui`.
 */

pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import org.kde.plasma.components as PlasmaComponents3
import org.kde.kirigami as Kirigami

import "../engine"

Item {
    id: root

    required property Theme theme
    property string domain: "plasma_applet_org.sunreactor.plasma"

    readonly property string tuiCommand: "sunreactorctl tui"
    readonly property string discoverCommand: "sunreactorctl discover --apply"

    readonly property color cardBg: root.theme.available
        ? root.theme.alpha(root.theme.surface, 0.78)
        : Qt.alpha(Kirigami.Theme.backgroundColor, 0.72)
    readonly property color cardBorder: root.theme.available
        ? root.theme.alpha(root.theme.fg, 0.16)
        : Qt.alpha(Kirigami.Theme.textColor, 0.14)
    readonly property color inkColor: root.theme.available
        ? root.theme.fg
        : Kirigami.Theme.textColor
    readonly property color mutedColor: root.theme.available
        ? root.theme.fgMuted
        : Kirigami.Theme.disabledTextColor
    readonly property color accentColor: root.theme.available
        ? root.theme.accent
        : Kirigami.Theme.highlightColor
    readonly property color fieldBg: root.theme.available
        ? root.theme.alpha(root.theme.bg, 0.65)
        : Kirigami.Theme.alternateBackgroundColor

    function tr(msg: string): string {
        return i18nd(root.domain, msg); // qmllint disable unqualified
    }

    implicitWidth: card.implicitWidth
    implicitHeight: card.implicitHeight

    Rectangle {
        id: card

        anchors.left: parent.left
        anchors.right: parent.right
        implicitHeight: layout.implicitHeight + 2 * Kirigami.Units.largeSpacing
        radius: Math.max(Kirigami.Units.cornerRadius * 2, root.theme.available ? root.theme.radius : 0)
        color: root.cardBg
        border.width: 1
        border.color: root.cardBorder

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

                Rectangle {
                    Layout.preferredWidth: Kirigami.Units.iconSizes.medium + Kirigami.Units.smallSpacing * 2
                    Layout.preferredHeight: Layout.preferredWidth
                    Layout.alignment: Qt.AlignTop
                    radius: Layout.preferredWidth / 2
                    color: Qt.alpha(root.accentColor, 0.16)
                    border.width: 1
                    border.color: Qt.alpha(root.accentColor, 0.34)

                    Kirigami.Icon {
                        anchors.centerIn: parent
                        width: Kirigami.Units.iconSizes.smallMedium
                        height: width
                        source: "video-display-brightness"
                        isMask: true
                        color: root.accentColor
                    }
                }

                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: Kirigami.Units.smallSpacing / 2

                    PlasmaComponents3.Label {
                        Layout.fillWidth: true
                        text: root.tr("No displays configured yet")
                        textFormat: Text.PlainText
                        color: root.inkColor
                        font.weight: Font.DemiBold
                        wrapMode: Text.WordWrap
                    }

                    PlasmaComponents3.Label {
                        Layout.fillWidth: true
                        text: root.tr("Launch the interactive setup in a terminal to add your displays, choose your city for sun & weather times, and tune brightness limits:")
                        textFormat: Text.PlainText
                        font: Kirigami.Theme.smallFont
                        color: root.mutedColor
                        wrapMode: Text.WordWrap
                    }
                }
            }

            ColumnLayout {
                Layout.fillWidth: true
                spacing: Kirigami.Units.smallSpacing / 2

                PlasmaComponents3.Label {
                    Layout.fillWidth: true
                    text: root.tr("Interactive setup (displays, city & schedule):")
                    textFormat: Text.PlainText
                    font: Kirigami.Theme.smallFont
                    color: root.inkColor
                    opacity: 0.88
                    wrapMode: Text.WordWrap
                }

                CopyCommand {
                    Layout.fillWidth: true
                    expand: true
                    domain: root.domain
                    command: root.tuiCommand
                    fgColor: root.inkColor
                    bgColor: root.fieldBg
                    borderColor: Qt.alpha(root.inkColor, 0.22)
                }
            }

            ColumnLayout {
                Layout.fillWidth: true
                spacing: Kirigami.Units.smallSpacing / 2

                PlasmaComponents3.Label {
                    Layout.fillWidth: true
                    text: root.tr("Or auto-detect displays directly:")
                    textFormat: Text.PlainText
                    font: Kirigami.Theme.smallFont
                    color: root.mutedColor
                    wrapMode: Text.WordWrap
                }

                CopyCommand {
                    Layout.fillWidth: true
                    expand: true
                    domain: root.domain
                    command: root.discoverCommand
                    fgColor: root.inkColor
                    bgColor: root.fieldBg
                    borderColor: Qt.alpha(root.inkColor, 0.18)
                }
            }
        }
    }
}
