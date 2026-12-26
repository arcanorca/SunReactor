import "../ui/Translate.js" as Tr
import org.kde.plasma.configuration

ConfigModel {
    ConfigCategory {
        name: Tr.srI18nd("plasma_applet_org.sunreactor.plasma", "General")
        icon: "preferences-system"
        source: "config/ConfigGeneral.qml"
    }
}
