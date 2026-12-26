.import org.sunreactor.plasma 1.0 as Backend

// Reading code in each binding makes a shared preference change reactive.
// In system mode retain Plasma's context, language priorities and formatting.
function srI18nd(domain, text, ...args) {
    return Backend.WidgetLanguage.code === "system" && typeof i18nd === "function"
        ? i18nd(domain, text, ...args)
        : Backend.WidgetLanguage.translate("", text, "", args)
}

function srI18ndc(domain, context, text, ...args) {
    return Backend.WidgetLanguage.code === "system" && typeof i18nd === "function"
        ? i18ndc(domain, context, text, ...args)
        : Backend.WidgetLanguage.translate(context, text, "", args)
}

function srI18ndp(domain, text, plural, ...args) {
    return Backend.WidgetLanguage.code === "system" && typeof i18nd === "function"
        ? i18ndp(domain, text, plural, ...args)
        : Backend.WidgetLanguage.translate("", text, plural, args)
}
