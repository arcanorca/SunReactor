/*
 * Footer part "refresh": re-evaluate now.
 */

import "../../Translate.js" as Tr
import QtQuick

import ".."

FooterButton {
    required property PopupFooter footer

    theme: footer.theme
    iconOnly: true
    icon.name: "view-refresh"
    text: Tr.srI18ndc(footer.domain, "@action:button", "Update Now")
    toolTip: Tr.srI18nd(footer.domain, "Re-read the sun position and weather, then apply the result")
    enabled: footer.client.isConnected
    onClicked: footer.client.runOnce(true)
}
