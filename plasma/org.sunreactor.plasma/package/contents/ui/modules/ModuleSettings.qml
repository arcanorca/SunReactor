/*
 * The plasmoid settings modules may read, passed in by FullRepresentation so
 * that no module reaches for Plasmoid.configuration itself.
 */

import "../Translate.js" as Tr
import QtQuick

QtObject {
    readonly property string domain: "plasma_applet_org.sunreactor.plasma"
    /*! How long a brightness set by hand lasts; 0 = until undone. */
    property int overrideMinutes: 60
    /*! Duration of the plain "Pause" action; 0 = until resumed. */
    property int defaultSuspendMinutes: 60
    /*! Spell out the sun's height (opt-in). */
    property bool showSolarElevation: false

    /*! Shared display labels/notices so every skin shares one translation call. */
    readonly property string allDisplaysLabel: Tr.srI18nd(domain, "All displays")
    readonly property string contestedNotice: Tr.srI18ndc(domain, "Display notice when another app owns DDC",
                                                     "Paused: another app is changing this display")
    readonly property string deferredNotice: Tr.srI18ndc(domain, "Display notice when a write is queued",
                                                    "Queued, applying shortly")
    readonly property string pausedTag: Tr.srI18ndc(domain, "Compact tag when another app is changing this display", "Paused")
    readonly property string queuedTag: Tr.srI18ndc(domain, "Compact tag when a write is queued", "Queued")
    readonly property string notSyncedTag: Tr.srI18ndc(domain, "Compact tag: the KDE slider does not follow", "Not synced")
    readonly property string silentNotice: Tr.srI18ndc(domain, "Display notice without a reason from the daemon",
                                                  "Not answering. SunReactor retries by itself.")

    /*! "<1m" or "5m": how long ago another app changed a display. */
    function holdAge(seconds: real): string {
        const s = Math.max(0, seconds || 0);
        return s < 60 ? Tr.srI18ndc(domain, "Compact duration: under a minute", "<1m")
                      : Tr.srI18ndc(domain, "Compact duration in minutes", "%1m", Math.ceil(s / 60));
    }

    /*! "11h 25m" for a span in seconds, "—" when unknown. */
    function spanText(seconds: real): string {
        if (!(seconds > 0)) {
            return "—";
        }
        const minutes = Math.round(seconds / 60);
        return Tr.srI18ndc(domain, "Compact duration: hours and two-digit minutes", "%1h %2m",
                      Math.floor(minutes / 60), String(minutes % 60).padStart(2, "0"));
    }

    /*! The daemon's name for a step of the day curve, translated by its id. */
    function milestoneText(milestone: var): string {
        switch (milestone.id) {
        case "rise_start": return Tr.srI18ndc(domain, "Name of a step of the day's brightness curve", "Rise Start");
        case "rise_25": return Tr.srI18ndc(domain, "Name of a step of the day's brightness curve", "Rise %1%", 25);
        case "rise_50": return Tr.srI18ndc(domain, "Name of a step of the day's brightness curve", "Rise %1%", 50);
        case "rise_75": return Tr.srI18ndc(domain, "Name of a step of the day's brightness curve", "Rise %1%", 75);
        case "peak": return Tr.srI18ndc(domain, "Name of a step of the day's brightness curve", "Peak");
        case "fall_75": return Tr.srI18ndc(domain, "Name of a step of the day's brightness curve", "Fall %1%", 75);
        case "fall_50": return Tr.srI18ndc(domain, "Name of a step of the day's brightness curve", "Fall %1%", 50);
        case "fall_25": return Tr.srI18ndc(domain, "Name of a step of the day's brightness curve", "Fall %1%", 25);
        case "night_floor": return Tr.srI18ndc(domain, "Name of a step of the day's brightness curve", "Night Floor");
        default: return milestone.label;
        }
    }

    /*! Why the KDE slider does not follow; the reason itself is the daemon's. */
    function pathNoteText(note: string): string {
        const lead = "KDE slider not synced: ";
        return note.startsWith(lead)
            ? Tr.srI18ndc(domain, "Display notice; %1 is the daemon's reason", "KDE slider not synced: %1", note.slice(lead.length))
            : note;
    }

    /*! A failed command in the user's language, by the client's error code. */
    function commandError(code: string, clientText: string): string {
        switch (code) {
        case "gave_up":
            return Tr.srI18ndc(domain, "Command error", "The daemon stayed busy; the change was not applied");
        case "dropped":
            return Tr.srI18ndc(domain, "Command error", "The change was not sent: the background service is offline");
        case "rejected":
            return Tr.srI18ndc(domain, "Command error; %1 is the daemon's reason",
                          "SunReactor refused the change: %1", clientText);
        case "no_terminal":
            return Tr.srI18ndc(domain, "Command error",
                          "No terminal found. Run this yourself: %1", "sunreactorctl tui");
        case "queue_full":
            return Tr.srI18ndc(domain, "Command error", "Too many changes were waiting; the oldest one was dropped");
        default:
            return clientText;
        }
    }

    /*! Short label for a daemon problem code. */
    function problemTag(code: string): string {
        switch (code) {
        case "ddcutil_missing": return Tr.srI18ndc(domain, "Short label for a display problem", "No ddcutil");
        case "i2c_dev_missing": return Tr.srI18ndc(domain, "Short label for a display problem", "No i2c-dev");
        case "i2c_permission_denied": return Tr.srI18ndc(domain, "Short label for a display problem", "No access");
        case "display_not_found": return Tr.srI18ndc(domain, "Short label for a display problem", "Not found");
        case "ddc_not_responding": return Tr.srI18ndc(domain, "Short label for a display problem", "No DDC/CI");
        case "ddc_timeout": return Tr.srI18ndc(domain, "Short label for a display problem", "Timeout");
        case "backlight_not_writable": return Tr.srI18ndc(domain, "Short label for a display problem", "Read-only");
        case "write_failed": return Tr.srI18ndc(domain, "Short label for a display problem", "Failed");
        case "config_invalid":
            return Tr.srI18ndc(domain, "Short label for a display problem", "Config error");
        case "display_off": return Tr.srI18ndc(domain, "Short label for a display problem", "Display off");
        case "display_not_answering": return Tr.srI18ndc(domain, "Short label for a display problem", "Waiting");
        case "display_waking": return Tr.srI18ndc(domain, "Short label for a display problem", "Waking");
        case "display_ambiguous": return Tr.srI18ndc(domain, "Short label for a display problem", "Which one?");
        case "bus_selector_only": return Tr.srI18ndc(domain, "Short label for a display problem", "Bus only");
        case "duplicate_display": return Tr.srI18ndc(domain, "Short label for a display problem", "Duplicate");
        case "contested": return pausedTag;
        case "readback_stale": return Tr.srI18ndc(domain, "Short label for a display problem", "Unchecked");
        default: return Tr.srI18ndc(domain, "Short label for a display problem", "Error");
        }
    }

    /*! The daemon's sentence for a monitor's problem, translated by its code; a
        code this widget does not know keeps the daemon's own words. */
    function problemText(code: string, daemonText: string): string {
        let sentence = "";
        switch (code) {
        case "ddcutil_missing": sentence = Tr.srI18nd(domain, "ddcutil is not installed."); break;
        case "i2c_dev_missing": sentence = Tr.srI18nd(domain, "i2c-dev module not loaded."); break;
        case "i2c_permission_denied": sentence = Tr.srI18nd(domain, "Permission denied: /dev/i2c bus."); break;
        case "display_not_found": sentence = Tr.srI18nd(domain, "Display not found."); break;
        case "ddc_not_responding":
            sentence = Tr.srI18nd(domain, "No DDC/CI answer. Enable DDC/CI in the monitor's menu.");
            break;
        case "ddc_timeout": sentence = Tr.srI18nd(domain, "Monitor timed out."); break;
        case "backlight_not_writable": sentence = Tr.srI18nd(domain, "Permission denied: backlight."); break;
        case "write_failed": sentence = Tr.srI18nd(domain, "Brightness write failed."); break;
        case "display_off": sentence = Tr.srI18nd(domain, "The display is off."); break;
        case "display_not_answering": sentence = Tr.srI18nd(domain, "Waiting for the display."); break;
        case "display_waking": sentence = Tr.srI18nd(domain, "The display is waking."); break;
        case "display_ambiguous":
            sentence = Tr.srI18nd(domain, "Two displays match this entry. Name its connector in config.toml, then reload.");
            break;
        case "bus_selector_only":
            sentence = Tr.srI18nd(domain, "This entry names only an I2C bus, which another monitor can take over. Name its model or serial in config.toml, then reload.");
            break;
        case "duplicate_display":
            sentence = Tr.srI18nd(domain, "Same panel as another entry, which drives it. Disable this entry in config.toml.");
            break;
        case "contested": return contestedNotice;
        case "readback_stale":
            sentence = Tr.srI18nd(domain, "This display reports an old brightness, so it is written unchecked. Switch it off and on again.");
            break;
        default: return daemonText;
        }
        const last = /Last known brightness: (\d+)%/.exec(daemonText);
        return last ? sentence + " " + Tr.srI18nd(domain, "Last known brightness: %1%.", last[1]) : sentence;
    }
}
