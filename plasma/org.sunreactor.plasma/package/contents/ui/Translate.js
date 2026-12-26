.import org.sunreactor.plasma 1.0 as Backend

// A Store-only installation needs the setup guide before the native plugin
// exists. Plasma provides i18nd* there; a standalone preview may lack both.
// Reading code in each binding makes a shared preference change reactive.
// In system mode retain Plasma's context, language priorities and formatting.
function srI18nd(domain, text, ...args) {
    const language = Backend.WidgetLanguage
    if ((!language || language.code === "system") && typeof i18nd === "function")
        return i18nd(domain, text, ...args)
    if (!language)
        return text
    return language.translate("", text, "", args)
}

function srI18ndc(domain, context, text, ...args) {
    const language = Backend.WidgetLanguage
    if ((!language || language.code === "system") && typeof i18ndc === "function")
        return i18ndc(domain, context, text, ...args)
    if (!language)
        return text
    return language.translate(context, text, "", args)
}

function srI18ndp(domain, text, plural, ...args) {
    const language = Backend.WidgetLanguage
    if ((!language || language.code === "system") && typeof i18ndp === "function")
        return i18ndp(domain, text, plural, ...args)
    if (!language)
        return args[0] === 1 ? text : plural
    return language.translate("", text, plural, args)
}
