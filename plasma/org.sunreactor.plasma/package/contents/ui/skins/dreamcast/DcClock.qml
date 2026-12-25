/* Date and time in the header's own figures (assets/digits-*.png, 11x15 cells). */

pragma ComponentBehavior: Bound

import QtQuick

Row {
    id: root

    required property DcStyle style
    property real epochS: 0

    readonly property string cells: "0123456789/.:-"
    /*! The day in the language's order, always eight figures; the time in 24 hours, as the menu has it. */
    readonly property string text: {
        if (!(epochS > 0)) {
            return "";
        }
        const pattern = Qt.locale().dateFormat(Locale.ShortFormat);
        const order = ["d", "M", "y"].filter(c => pattern.indexOf(c) >= 0)
            .sort((a, b) => pattern.indexOf(a) - pattern.indexOf(b));
        const mark = (pattern.match(/[\/.\-]/) || ["/"])[0];
        const when = new Date(epochS * 1000);
        const two = n => String(n).padStart(2, "0");
        const part = { d: two(when.getDate()), M: two(when.getMonth() + 1), y: String(when.getFullYear()) };
        return (order.length === 3 ? order : ["d", "M", "y"]).map(c => part[c]).join(mark)
            + " " + two(when.getHours()) + ":" + two(when.getMinutes());
    }

    LayoutMirroring.enabled: false
    Accessible.role: Accessible.StaticText
    Accessible.name: text

    Repeater {
        model: root.text.length

        delegate: Item {
            id: cell

            required property int index

            readonly property int at: root.cells.indexOf(root.text.charAt(index))

            width: 11 * root.style.px
            height: 15 * root.style.px
            clip: true

            Image {
                visible: cell.at >= 0
                // The strip is meant to run past the cell that shows one figure of it.
                property bool auditIgnore: true
                x: -cell.at * cell.width
                width: root.cells.length * cell.width
                height: cell.height
                source: Qt.resolvedUrl(root.style.day ? "assets/digits-day.png" : "assets/digits-night.png")
                smooth: false
            }
        }
    }
}
