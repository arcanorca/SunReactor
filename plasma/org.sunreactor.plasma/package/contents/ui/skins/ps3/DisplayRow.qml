/*
 * One XMB list item for a display (or the master row): the row.entry.name with its value
 * on one line, a thin slider under them, and when there is something to say the
 * state and the actions beneath. The item the pointer or the keyboard is on
 * grows a little, gets a soft white halo and brightens; every item has a faint
 * separator below. Drags are throttled, and the thumb follows the daemon again
 * once released (the same contract as components/DisplayItem.qml).
 */

pragma ComponentBehavior: Bound

import "../../Translate.js" as Tr
import QtQuick
import QtQuick.Layouts

import "../../components"
import "../../modules"

Item {
    id: row

    required property DisplayRowModel entry
    required property XmbStyle style
    property bool hasOverride: false
    /*! Short state note, e.g. "Manual" or "Off". */
    property string stateText: ""

    readonly property bool hasValue: row.entry.percent >= 0
    readonly property bool emphasised: hover.hovered || slider.visualFocus || minSlider.visualFocus
        || maxSlider.visualFocus || range.activeFocus || auto.activeFocus
    readonly property string valueText: hasValue
        ? Tr.srI18ndc("plasma_applet_org.sunreactor.plasma", "Brightness percentage", "%1%", row.entry.percent)
        : "—"

    /*! The user asked for a brightness (throttled while dragging, once on release). */

    /*! A text action: Tab reaches it, Space or Enter runs it, a click too. */
    component Link: FocusScope {
        id: link

        property string label: ""
        property color tone: row.style.accentSoft
        signal triggered()

        implicitWidth: text.implicitWidth + row.style.gap2
        implicitHeight: text.implicitHeight + row.style.gap
        activeFocusOnTab: true

        Accessible.role: Accessible.Button
        Accessible.name: link.label
        Accessible.onPressAction: link.triggered()
        Keys.onReturnPressed: link.triggered()
        Keys.onSpacePressed: link.triggered()

        Text {
            id: text

            anchors.centerIn: parent
            text: link.label
            textFormat: Text.PlainText
            font: row.style.legendFont
            color: link.activeFocus || mouse.containsMouse ? row.style.ink : link.tone
        }

        // Keyboard focus: a hairline under the action.
        Rectangle {
            visible: link.activeFocus
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            height: row.style.line
            color: row.style.ink
        }

        MouseArea {
            id: mouse

            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: {
                link.forceActiveFocus(Qt.MouseFocusReason);
                link.triggered();
            }
        }
    }

    Layout.fillWidth: true
    // The halo reaches one gap past the row on each side: the row keeps that room
    // inside its slot, so the module's clip never cuts the halo.
    Layout.leftMargin: row.style.gap
    Layout.rightMargin: row.style.gap
    implicitWidth: 200
    implicitHeight: content.implicitHeight + style.gap2

    HoverHandler {
        id: hover
    }

    // XMB horizontal spotlight beam behind the emphasised item.
    Image {
        property bool auditIgnore: true
        anchors.fill: parent
        anchors.margins: -row.style.gap
        source: Qt.resolvedUrl("assets/ps3_spotlight.png")
        fillMode: Image.Stretch
        smooth: true
        opacity: row.emphasised ? 1.0 : 0.0
        visible: opacity > 0.01

        Behavior on opacity {
            enabled: row.style.animateUi
            NumberAnimation { duration: 140; easing.type: Easing.OutCubic }
        }
    }

    // The faint separator.
    Rectangle {
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        height: row.style.hairline
        color: row.style.rule
    }

    ColumnLayout {
        id: content

        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.topMargin: row.style.gap
        spacing: row.style.gap * 0.5

        // Emphasis: scaled from the left edge, centred vertically.
        transform: Scale {
            origin.x: 0
            origin.y: content.height / 2
            xScale: row.emphasised ? 1.03 : 1
            yScale: row.emphasised ? 1.03 : 1

            Behavior on xScale {
                enabled: row.style.animateUi
                NumberAnimation { duration: 140; easing.type: Easing.OutCubic }
            }
            Behavior on yScale {
                enabled: row.style.animateUi
                NumberAnimation { duration: 140; easing.type: Easing.OutCubic }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: row.style.gap2

            Text {
                Layout.fillWidth: true
                text: row.entry.name
                textFormat: Text.PlainText
                font: row.style.labelFont
                color: row.emphasised ? row.style.ink : row.style.inkSoft
                style: Text.Raised
                styleColor: row.style.textShadow
                elide: Text.ElideMiddle

                ElideTip {
                    theme: row.style.theme
                }
            }

            // The automatic range: the limits open below.
            Link {
                id: range

                visible: row.entry.hasLimits
                label: row.entry.minPct + "–" + row.entry.maxPct
                tone: row.style.inkSoft
                onTriggered: row.entry.toggleLimits()
            }

            Text {
                text: row.valueText
                textFormat: Text.PlainText
                horizontalAlignment: Text.AlignRight
                font: row.style.valueFont
                color: row.entry.controllable ? row.style.ink : row.style.inkSoft
                style: Text.Raised
                styleColor: row.style.textShadow
            }
        }

        XmbSlider {
            id: slider

            Layout.fillWidth: true
            accessibleName: row.entry.spokenName
            style: row.style
            enabled: row.entry.controllable && row.hasValue
            known: row.hasValue
            target: row.entry.target
            limitMin: row.entry.hasLimits ? row.entry.minPct : -1
            limitMax: row.entry.hasLimits ? row.entry.maxPct : -1
            value: row.hasValue ? row.entry.percent : 0

        }

        // The state and the way back, in the legend size.
        RowLayout {
            Layout.fillWidth: true
            visible: row.stateText.length > 0 || row.hasOverride
            spacing: row.style.gap2

            Text {
                Layout.fillWidth: true
                text: row.stateText
                textFormat: Text.PlainText
                font: row.style.legendFont
                color: row.style.inkSoft
                elide: Text.ElideRight
            }

            Link {
                id: auto

                visible: row.hasOverride
                label: Tr.srI18ndc("plasma_applet_org.sunreactor.plasma",
                              "Return to automatic solar tracking", "Auto")
                onTriggered: row.entry.clear()
            }
        }

        // The limits, when the range is open: a minimum and a maximum slider.
        ColumnLayout {
            Layout.fillWidth: true
            visible: row.entry.hasLimits && row.entry.limitsOpen
            spacing: row.style.gap

            XmbSlider {
                id: minSlider

                Layout.fillWidth: true
                accessibleName: Tr.srI18ndc("plasma_applet_org.sunreactor.plasma", "Night minimum boundary", "Night minimum")
                style: row.style
                enabled: row.entry.controllable && row.entry.hasLimits
                from: 0
                to: Math.min(100, Math.round(maxSlider.value))
                value: row.entry.minPct >= 0 ? row.entry.minPct : 0
            }

            XmbSlider {
                id: maxSlider

                Layout.fillWidth: true
                accessibleName: Tr.srI18ndc("plasma_applet_org.sunreactor.plasma", "Day maximum boundary", "Day maximum")
                style: row.style
                enabled: row.entry.controllable && row.entry.hasLimits
                from: Math.max(0, Math.round(minSlider.value))
                to: 100
                value: row.entry.maxPct >= 0 ? row.entry.maxPct : 100
            }
        }

        ProblemNote {
            Layout.fillWidth: true
            entry: row.entry
            ink: row.style.ink
            family: row.style.legendFont.family
            pixelSize: row.style.legendFont.pixelSize
        }
    }

    // DDC/CI writes travel over an I2C bus that does not like packet storms,
    // so a drag sends one request every quarter second, not one per pixel.
    RowCommit {
        target: slider
        entry: row.entry
    }

    RowCommit {
        target: minSlider
        entry: row.entry
        field: "minPct"
    }

    RowCommit {
        target: maxSlider
        entry: row.entry
        field: "maxPct"
    }
}
