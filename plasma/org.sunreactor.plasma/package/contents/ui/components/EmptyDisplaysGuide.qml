/*
 * Onboarding helper card shown when sunreactord is running, but no displays
 * have been configured yet (e.g. fresh GitHub / source / manual install before
 * running the interactive TUI setup wizard). Guides the user to configure
 * monitors, city/location, and sun schedule via `sunreactorctl tui`.
 */

pragma ComponentBehavior: Bound

import "../Translate.js" as Tr
import QtQuick
import QtQuick.Layouts
import org.kde.plasma.components as PlasmaComponents3
import org.kde.kirigami as Kirigami

import "../engine"
import "../modules"

Item {
    id: root

    /*! The small system font at the popup's scale. */
    readonly property real smallPointSize: theme.smallPointSize
    required property Theme theme
    property string domain: "plasma_applet_org.sunreactor.plasma"
    /*! The SunReactorClient; var so the guide also renders without the plugin. */
    property var client: null
    readonly property bool configured: root.client !== null && root.client.monitors.length > 0
    /*! Displays are saved, but none of them is plugged in: nothing to set up. */
    readonly property bool allAway: !root.configured && root.client !== null
        && root.client.savedMonitors !== undefined && root.client.savedMonitors.length > 0
    /*! Shown with nothing configured, or when no configured display can be driven. */
    readonly property bool wanted: !root.configured || root.client.blockingProblem.code !== undefined
    /*! { code, message, fix }; empty when nothing is wrong. */
    ModuleSettings {
        id: words
    }

    readonly property var problem: root.configured ? root.client.blockingProblem
        : (root.client ? root.client.displayProblem : null)
    readonly property bool blocked: root.problem !== null && root.problem !== undefined && root.problem.code !== undefined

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
        ? root.theme.textMuted
        : Kirigami.Theme.disabledTextColor
    readonly property color accentColor: root.theme.available
        ? root.theme.accent
        : Kirigami.Theme.highlightColor
    readonly property color fieldBg: root.theme.available
        ? root.theme.alpha(root.theme.bg, 0.65)
        : Kirigami.Theme.alternateBackgroundColor

    function tr(msg: string): string {
        return Tr.srI18nd(root.domain, msg); // qmllint disable unqualified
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
                        text: root.allAway ? root.tr("No display is connected. Settings are kept.")
                            : root.configured ? root.tr("Displays cannot be controlled")
                            : root.blocked ? root.tr("Your displays can't be reached yet")
                            : root.tr("No displays configured yet")
                        textFormat: Text.PlainText
                        color: root.inkColor
                        font.weight: Font.DemiBold
                        wrapMode: Text.WordWrap
                    }

                    PlasmaComponents3.Label {
                        Layout.fillWidth: true
                        visible: !root.allAway
                        text: root.blocked ? words.problemText(root.problem.code, root.problem.message || "")
                            : root.tr("SunReactor adds displays it can control by itself. To check what it sees, choose your city and tune brightness limits, open the setup:")
                        textFormat: Text.PlainText
                        font.family: Kirigami.Theme.smallFont.family
                        font.pointSize: root.smallPointSize
                        color: root.mutedColor
                        wrapMode: Text.WordWrap
                    }
                }
            }

            ColumnLayout {
                Layout.fillWidth: true
                visible: !root.allAway && root.blocked && (root.problem.fix || "").length > 0
                spacing: Kirigami.Units.smallSpacing / 2

                PlasmaComponents3.Label {
                    Layout.fillWidth: true
                    text: root.tr("Run this; SunReactor retries by itself:")
                    textFormat: Text.PlainText
                    font.family: Kirigami.Theme.smallFont.family
                    font.pointSize: root.smallPointSize
                    color: root.inkColor
                    wrapMode: Text.WordWrap
                }

                CopyCommand {
                    Layout.fillWidth: true
                    expand: true
                    domain: root.domain
                    command: root.blocked ? (root.problem.fix || "") : ""
                    fgColor: root.inkColor
                    bgColor: root.fieldBg
                    borderColor: Qt.alpha(root.accentColor, 0.5)
                }
            }

            ColumnLayout {
                Layout.fillWidth: true
                visible: !root.configured && !root.allAway
                spacing: Kirigami.Units.smallSpacing / 2

                PlasmaComponents3.Label {
                    Layout.fillWidth: true
                    text: root.tr("Interactive setup (displays, city & schedule):")
                    textFormat: Text.PlainText
                    font.family: Kirigami.Theme.smallFont.family
                    font.pointSize: root.smallPointSize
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
                visible: !root.blocked && !root.allAway
                spacing: Kirigami.Units.smallSpacing / 2

                PlasmaComponents3.Label {
                    Layout.fillWidth: true
                    text: root.tr("Or auto-detect displays directly:")
                    textFormat: Text.PlainText
                    font.family: Kirigami.Theme.smallFont.family
                    font.pointSize: root.smallPointSize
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

            RowLayout {
                Layout.fillWidth: true
                visible: root.client !== null && !root.allAway
                spacing: Kirigami.Units.smallSpacing

                PlasmaComponents3.Label {
                    id: reportState

                    Layout.fillWidth: true
                    text: root.tr("Reporting a problem? Copy a diagnosis to paste into it.")
                    textFormat: Text.PlainText
                    font.family: Kirigami.Theme.smallFont.family
                    font.pointSize: root.smallPointSize
                    color: root.mutedColor
                    wrapMode: Text.WordWrap
                }

                PlasmaComponents3.Button {
                    id: reportButton

                    icon.name: "edit-copy"
                    text: root.tr("Copy report")
                    onClicked: {
                        enabled = false;
                        reportState.text = root.tr("Collecting the report…");
                        root.client.copyDoctorReport();
                    }
                }
            }

            Connections {
                target: root.client
                ignoreUnknownSignals: true

                function onDoctorReportCopied(fullReport: bool): void {
                    reportButton.enabled = true;
                    reportState.text = fullReport ? root.tr("Report copied.")
                        : root.tr("Could not run it here; the command was copied.");
                }
            }
        }
    }
}
