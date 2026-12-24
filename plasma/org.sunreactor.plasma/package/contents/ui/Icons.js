.pragma library

/*
 * Breeze symbolic names for the weather. The widget's own icon (Plasmoid.icon,
 * shown in the widget explorer and the tray fallback) uses these, so it stays a
 * generic, recolourable icon.
 */

/// Breeze symbolic icon for a daemon condition token, honouring day and night.
/// "" (no reading, not connected) is the unknown icon.
function themeIcon(condition, isNight) {
    switch (condition) {
    case "clear":
        return isNight ? "weather-clear-night-symbolic" : "weather-clear-symbolic";
    case "partly_cloudy":
        return isNight ? "weather-few-clouds-night-symbolic" : "weather-few-clouds-symbolic";
    case "cloudy":
        return "weather-clouds-symbolic";
    case "drizzle":
        return "weather-showers-scattered-symbolic";
    case "rain":
    case "heavy_rain":
        return "weather-showers-symbolic";
    case "thunderstorm":
        return "weather-storm-symbolic";
    case "snow":
        return "weather-snow-symbolic";
    case "mist":
    case "atmospheric":
    case "fog":
        return "weather-fog-symbolic";
    default:
        return "weather-none-available-symbolic";
    }
}
