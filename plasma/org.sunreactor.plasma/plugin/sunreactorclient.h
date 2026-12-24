#pragma once

#include <QByteArray>
#include <QElapsedTimer>
#include <QJsonArray>
#include <QJsonObject>
#include <QLocalSocket>
#include <QObject>
#include <QQueue>
#include <QString>
#include <QTimer>
#include <QVariantList>
#include <QVariantMap>
#include <QtQml/qqmlregistration.h>

#include "sunreactortypes.h"

/*!
 * Transport for the SunReactor daemon's local control socket.
 *
 * The client deliberately exposes data only: enums, epochs, numbers and
 * tokens. Every user-visible string - mode names, durations, temperatures,
 * condition names - is built in QML, where it can be translated and formatted
 * for the user's locale. Values the daemon does not report stay unknown
 * (\c UNKNOWN_PERCENT, an invalid QVariant, or a zero epoch); the client never
 * substitutes a plausible number.
 */
class SunReactorClient : public QObject
{
    Q_OBJECT
    QML_NAMED_ELEMENT(SunReactorClient)

public:
    /*! What the daemon is doing right now, in order of precedence. */
    enum Mode {
        Offline,    //!< No answer from the control socket.
        Paused,     //!< Automatic brightness suspended by the user.
        Manual,     //!< A manual override is in effect.
        IdleDimmed, //!< The desktop is idle and the daemon dimmed the screens.
        Automatic,  //!< Following the solar (and weather) policy.
    };
    Q_ENUM(Mode)

    /*! Whether the daemon answers a request family. Older daemons reject the
        theme-registry and day-curve requests with `invalid_request`. */
    enum Capability {
        CapabilityUnknown,     //!< Not asked yet (or the daemon may have changed).
        CapabilitySupported,   //!< Answered at least once.
        CapabilityUnsupported, //!< Rejected as an unknown request: older daemon.
    };
    Q_ENUM(Capability)

    /*! Typed transport/protocol failure classification for UI notices. */
    enum ErrorKind {
        None,
        NotRunning,
        PermissionDenied,
        VersionMismatch,
        Timeout,
        Protocol,
    };
    Q_ENUM(ErrorKind)

private:
    Q_PROPERTY(bool isConnected READ isConnected NOTIFY connectionChanged)
    Q_PROPERTY(bool statusStale READ statusStale NOTIFY statusStaleChanged)
    Q_PROPERTY(bool isBusy READ isBusy NOTIFY busyChanged)
    Q_PROPERTY(QString lastError READ lastError NOTIFY errorOccurred)
    /*! What lastError is about, for a UI that words it itself: "gave_up" (the daemon
        stayed busy), "dropped", "rejected" (by the daemon) or "" (transport). */
    Q_PROPERTY(QString lastErrorCode READ lastErrorCode NOTIFY errorOccurred)
    /*! A command the busy daemon did not take is waiting to be sent again. */
    Q_PROPERTY(bool retrying READ retrying NOTIFY retryingChanged)
    Q_PROPERTY(ErrorKind errorKind READ errorKind NOTIFY errorKindChanged)
    Q_PROPERTY(QString socketPath READ socketPath WRITE setSocketPath NOTIFY socketPathChanged)
    Q_PROPERTY(bool popupOpen READ popupOpen WRITE setPopupOpen NOTIFY popupOpenChanged)
    Q_PROPERTY(bool pollingEnabled READ pollingEnabled WRITE setPollingEnabled NOTIFY pollingEnabledChanged)
    Q_PROPERTY(bool harnessMode READ harnessMode CONSTANT)

    Q_PROPERTY(Mode mode READ mode NOTIFY statusChanged)
    Q_PROPERTY(bool isSuspended READ isSuspended NOTIFY statusChanged)
    Q_PROPERTY(bool isOverrideActive READ isOverrideActive NOTIFY statusChanged)
    Q_PROPERTY(qint64 suspendUntilEpochS READ suspendUntilEpochS NOTIFY statusChanged)
    Q_PROPERTY(qint64 overrideUntilEpochS READ overrideUntilEpochS NOTIFY statusChanged)

    /*! Mean applied brightness, or \c UNKNOWN_PERCENT while nothing is known. */
    Q_PROPERTY(int globalPercent READ globalPercent NOTIFY statusChanged)
    Q_PROPERTY(QVariantList monitors READ monitors NOTIFY monitorsChanged)
    /*! Every configured display, the unplugged ones included (`connected`
        false); `monitors` leaves those out. */
    Q_PROPERTY(QVariantList savedMonitors READ savedMonitors NOTIFY monitorsChanged)

    Q_PROPERTY(qint64 nowEpochS READ nowEpochS NOTIFY nowChanged)
    Q_PROPERTY(qint64 sunriseEpochS READ sunriseEpochS NOTIFY statusChanged)
    Q_PROPERTY(qint64 sunsetEpochS READ sunsetEpochS NOTIFY statusChanged)
    /*! Midpoint between sunrise and sunset; zero when either is unknown. */
    Q_PROPERTY(qint64 solarNoonEpochS READ solarNoonEpochS NOTIFY statusChanged)
    Q_PROPERTY(bool isDaylight READ isDaylight NOTIFY statusChanged)
    Q_PROPERTY(bool hasSolarElevation READ hasSolarElevation NOTIFY statusChanged)
    /*! Sun height above the horizon in degrees; meaningless without the flag. */
    Q_PROPERTY(double solarElevation READ solarElevation NOTIFY statusChanged)

    Q_PROPERTY(bool weatherEnabled READ weatherEnabled NOTIFY statusChanged)
    /*! Daemon-side weather state token, e.g. "ready", "stale", "no_api_key". */
    Q_PROPERTY(QString weatherState READ weatherState NOTIFY statusChanged)
    Q_PROPERTY(bool weatherStale READ weatherStale NOTIFY statusChanged)
    Q_PROPERTY(bool hasWeatherReading READ hasWeatherReading NOTIFY statusChanged)
    /*! Condition token, e.g. "clear", "partly_cloudy", "heavy_rain". */
    Q_PROPERTY(QString weatherCondition READ weatherCondition NOTIFY statusChanged)
    Q_PROPERTY(bool weatherIsNight READ weatherIsNight NOTIFY statusChanged)
    Q_PROPERTY(int cloudCoverPercent READ cloudCoverPercent NOTIFY statusChanged)
    /*! Maximum daylight reduction under full cloud cover, or -1 when unknown. */
    Q_PROPERTY(int cloudDimmingPercent READ cloudDimmingPercent NOTIFY statusChanged)
    Q_PROPERTY(bool hasTemperature READ hasTemperature NOTIFY statusChanged)
    Q_PROPERTY(double temperatureC READ temperatureC NOTIFY statusChanged)
    Q_PROPERTY(QString temperatureUnit READ temperatureUnit NOTIFY statusChanged)
    Q_PROPERTY(bool isFahrenheit READ isFahrenheit NOTIFY statusChanged)
    /*! Bounded weather modifier; 1.0 means "no effect on the target". */
    Q_PROPERTY(double weatherMultiplier READ weatherMultiplier NOTIFY statusChanged)
    /*! Upcoming forecast intervals, oldest first, as maps for QML. */
    Q_PROPERTY(QVariantList forecast READ forecast NOTIFY forecastChanged)
    /*! Secondary readings; keys are absent when the provider did not send them. */
    Q_PROPERTY(QVariantMap weatherDetails READ weatherDetails NOTIFY detailsChanged)
    /*! Configured `location.city` from daemon status; empty when unset. */
    Q_PROPERTY(QString locationCity READ locationCity NOTIFY statusChanged)
    /*! Why displays cannot be discovered at all: { code, message, fix }, or empty. */
    Q_PROPERTY(QVariantMap displayProblem READ displayProblem NOTIFY statusChanged)
    /*! What blocks every enabled display until the user acts, or empty; the daemon decides. */
    Q_PROPERTY(QVariantMap blockingProblem READ blockingProblem NOTIFY statusChanged)
    /*! The command that starts a daemon that is not answering. */
    Q_PROPERTY(QString startDaemonCommand READ startDaemonCommand CONSTANT)

    /*! Theme information and colors from the active daemon config. */
    Q_PROPERTY(QString themeName READ themeName NOTIFY statusChanged)
    Q_PROPERTY(QString themeAccent READ themeAccent NOTIFY statusChanged)
    Q_PROPERTY(QString themeSecondaryAccent READ themeSecondaryAccent NOTIFY statusChanged)
    Q_PROPERTY(QString themeBg READ themeBg NOTIFY statusChanged)
    Q_PROPERTY(QString themeFg READ themeFg NOTIFY statusChanged)
    Q_PROPERTY(QString themeTextMuted READ themeTextMuted NOTIFY statusChanged)
    /*! `status.theme_warning`: why the daemon fell back to another theme than
        the configured one (e.g. a broken user theme file). Empty when there is
        nothing to report or the daemon predates the field. Cosmetic only: it
        never means brightness automation is affected. */
    Q_PROPERTY(QString themeWarning READ themeWarning NOTIFY statusChanged)

    /*! The followed theme, normalised (see themenormalize.h): id, name, family,
        glyphStyle, legacy, palette{...}, widget{...}. Empty until a status with
        a usable theme arrives; kept across a disconnect (it is cosmetic). */
    Q_PROPERTY(QVariantMap theme READ theme NOTIFY themeChanged)
    /*! `list_themes`: [{ id, name, family, group, bg, fg, accent, secondaryAccent }]. */
    Q_PROPERTY(QVariantList themeList READ themeList NOTIFY themeListChanged)
    /*! Themes the daemon had no room to list. */
    Q_PROPERTY(int themeListOmitted READ themeListOmitted NOTIFY themeListChanged)
    /*! Theme id to keep fetched with `get_theme`; empty = nothing pinned. */
    Q_PROPERTY(QString pinnedThemeId READ pinnedThemeId WRITE setPinnedThemeId NOTIFY pinnedThemeIdChanged)
    /*! Normalised pinned theme, empty until fetched or when the fetch failed. */
    Q_PROPERTY(QVariantMap pinnedTheme READ pinnedTheme NOTIFY pinnedThemeChanged)
    /*! "" (fine or nothing pinned), "pending", "unsupported" or "not_found". */
    Q_PROPERTY(QString pinnedThemeError READ pinnedThemeError NOTIFY pinnedThemeChanged)
    /*! `day_curve`: { date, stepMinutes, generatedAtEpochS, weatherMultiplier,
        sun{dawn,sunrise,solarNoon,sunset,dusk}, monitors[{ monitorId, minPct,
        maxPct, samples[{t,pct,pctNoWeather}], milestones[{id,label,t,pct}] }] }.
        Sun epochs the daemon reports as null are 0. Empty when unknown. */
    Q_PROPERTY(QVariantMap dayCurve READ dayCurve NOTIFY dayCurveChanged)
    Q_PROPERTY(Capability themeRegistry READ themeRegistry NOTIFY capabilitiesChanged)
    Q_PROPERTY(Capability dayCurveSupport READ dayCurveSupport NOTIFY capabilitiesChanged)

public:
    explicit SunReactorClient(QObject *parent = nullptr);
    explicit SunReactorClient(const QString &customSocketPath, QObject *parent = nullptr);
    ~SunReactorClient() override;

    [[nodiscard]] bool isConnected() const { return m_isConnected; }
    [[nodiscard]] bool statusStale() const { return m_statusStale; }
    [[nodiscard]] bool isBusy() const { return m_isBusy; }
    [[nodiscard]] QString lastError() const { return m_lastError; }
    [[nodiscard]] QString lastErrorCode() const { return m_lastErrorCode; }
    [[nodiscard]] bool retrying() const { return !m_held.isEmpty(); }
    [[nodiscard]] ErrorKind errorKind() const { return m_errorKind; }
    [[nodiscard]] QString socketPath() const { return m_customSocketPath; }
    [[nodiscard]] bool popupOpen() const { return m_popupOpen; }
    [[nodiscard]] bool pollingEnabled() const { return m_pollingEnabled; }

    [[nodiscard]] Mode mode() const;
    [[nodiscard]] bool isSuspended() const { return m_isSuspended; }
    [[nodiscard]] bool isOverrideActive() const { return m_isOverrideActive; }
    [[nodiscard]] qint64 suspendUntilEpochS() const { return m_suspendUntilEpochS; }
    [[nodiscard]] qint64 overrideUntilEpochS() const;

    [[nodiscard]] int globalPercent() const { return m_globalPercent; }
    [[nodiscard]] QVariantList monitors() const { return m_monitors; }
    [[nodiscard]] QVariantList savedMonitors() const { return m_savedMonitors; }

    [[nodiscard]] qint64 nowEpochS() const { return m_nowEpochS; }
    [[nodiscard]] qint64 sunriseEpochS() const { return m_sunriseEpochS; }
    [[nodiscard]] qint64 sunsetEpochS() const { return m_sunsetEpochS; }
    [[nodiscard]] qint64 solarNoonEpochS() const;
    [[nodiscard]] bool isDaylight() const;
    [[nodiscard]] bool hasSolarElevation() const { return m_hasSolarElevation; }
    [[nodiscard]] double solarElevation() const { return m_solarElevation; }

    [[nodiscard]] bool weatherEnabled() const { return m_weatherEnabled; }
    [[nodiscard]] QString weatherState() const { return m_weatherState; }
    [[nodiscard]] bool weatherStale() const { return m_weatherStale; }
    [[nodiscard]] bool hasWeatherReading() const { return m_hasWeatherReading; }
    [[nodiscard]] QString weatherCondition() const { return m_weatherCondition; }
    [[nodiscard]] bool weatherIsNight() const;
    [[nodiscard]] int cloudCoverPercent() const { return m_cloudCoverPercent; }
    [[nodiscard]] int cloudDimmingPercent() const { return m_cloudDimmingPercent; }
    [[nodiscard]] bool hasTemperature() const { return m_hasTemperature; }
    [[nodiscard]] double temperatureC() const { return m_temperatureC; }
    [[nodiscard]] QString temperatureUnit() const { return m_temperatureUnit; }
    [[nodiscard]] bool isFahrenheit() const { return m_temperatureUnit == QLatin1String("fahrenheit"); }
    [[nodiscard]] double weatherMultiplier() const { return m_weatherMultiplier; }
    [[nodiscard]] QVariantList forecast() const { return m_forecast; }
    [[nodiscard]] QVariantMap weatherDetails() const { return m_weatherDetails; }
    [[nodiscard]] QString locationCity() const { return m_locationCity; }
    [[nodiscard]] QVariantMap displayProblem() const { return m_displayProblem; }
    [[nodiscard]] QVariantMap blockingProblem() const { return m_blockingProblem; }
    [[nodiscard]] static QString startDaemonCommand();

    [[nodiscard]] QString themeName() const { return m_themeName; }
    [[nodiscard]] QString themeAccent() const { return m_themeAccent; }
    [[nodiscard]] QString themeSecondaryAccent() const { return m_themeSecondaryAccent; }
    [[nodiscard]] QString themeBg() const { return m_themeBg; }
    [[nodiscard]] QString themeFg() const { return m_themeFg; }
    [[nodiscard]] QString themeTextMuted() const { return m_themeTextMuted; }
    [[nodiscard]] QString themeWarning() const { return m_themeWarning; }

    [[nodiscard]] QVariantMap theme() const { return m_theme; }
    [[nodiscard]] QVariantList themeList() const { return m_themeList; }
    [[nodiscard]] int themeListOmitted() const { return m_themeListOmitted; }
    [[nodiscard]] QString pinnedThemeId() const { return m_pinnedThemeId; }
    [[nodiscard]] QVariantMap pinnedTheme() const { return m_pinnedTheme; }
    [[nodiscard]] QString pinnedThemeError() const { return m_pinnedThemeError; }
    [[nodiscard]] QVariantMap dayCurve() const { return m_dayCurve; }
    [[nodiscard]] Capability themeRegistry() const { return m_themeRegistry; }
    [[nodiscard]] Capability dayCurveSupport() const { return m_dayCurveSupport; }

    void setSocketPath(const QString &path);
    void setPopupOpen(bool open);
    void setPollingEnabled(bool enabled);
    void setPinnedThemeId(const QString &id);
    Q_INVOKABLE void setCloudDimming(int percent);

public Q_SLOTS:
    void queryStatus();
    void setGlobalOverride(int percent, int durationMinutes);
    void clearGlobalOverride();
    void setMonitorOverride(const QString &monitorId, int percent, int durationMinutes);
    void setMonitorLimits(const QString &monitorId, int minPct, int maxPct);
    void clearMonitorOverride(const QString &monitorId);
    void clearExternalHold(const QString &monitorId);
    /*! Drops a saved display that is not connected from the service's config. */
    Q_INVOKABLE void forgetMonitor(const QString &monitorId);
    void clearAllOverrides();
    void suspend(int minutes);
    void resume();
    void runOnce(bool force);
    void refreshWeather();
    void reloadConfig();
    void ping();
    /*! Puts `sunreactorctl doctor --report` on the clipboard, or that command
        itself when it cannot be run; doctorReportCopied says which. */
    Q_INVOKABLE void copyDoctorReport();
    /*! Opens `sunreactorctl tui` in the session's terminal emulator. */
    void openTerminal();

    /*! The user theme directory (`$XDG_CONFIG_HOME/sunreactor/themes`, i.e.
        the daemon's `paths::config_dir()` + `themes`), created if missing.
        Returns the absolute path, or "" when it cannot be created. */
    QString ensureThemesFolder() const;
    /*! ensureThemesFolder(), then shows it in the desktop's file manager. */
    bool openThemesFolder() const;
    /*! Path of the user theme directory, without creating it. */
    QString themesFolder() const;
    /*! Screenshot harness only: plasmoid config overrides from
        SUNREACTOR_HARNESS_CONFIG ("key=value key=value", values JSON when they
        parse, else strings). Always empty unless SUNREACTOR_HARNESS is set. */
    QVariantMap harnessConfig() const;
    /*! True when running inside the headless screenshot/audit harness. */
    [[nodiscard]] bool harnessMode() const;

    /*! Asks for `list_themes`; result in themeList. No-op on an older daemon, and
        never a second request while one is queued or in flight. The client asks by
        itself: once the registry is known, after every (re)connect, when the followed
        theme or its warning changes, after a config reload, when the popup opens with
        no list, and again two seconds later while connected but the list failed or is
        empty. Callers need not ask. */
    void refreshThemeList();
    /*! One-shot `get_theme` (e.g. for a preview); answers with themeFetched or
        themeFetchFailed(id, "unsupported" | "not_found" | "offline"). */
    void fetchTheme(const QString &id);
    /*! Asks for `day_curve`. The client also refreshes it by itself: when the
        popup opens, when the local date changes, after a config reload, limit
        change or weather refresh, when the followed theme changes, and every
        ten minutes - never on every status poll. */
    void refreshDayCurve();

Q_SIGNALS:
    void statusChanged();
    void monitorsChanged();
    void forecastChanged();
    void detailsChanged();
    void nowChanged();
    void connectionChanged(bool connected);
    void statusStaleChanged();
    void errorOccurred(const QString &errorMessage);
    void errorKindChanged();
    void doctorReportCopied(bool fullReport);
    void socketPathChanged();
    void busyChanged();
    void retryingChanged();
    void popupOpenChanged();
    void pollingEnabledChanged();
    void themeChanged();
    void themeListChanged();
    void pinnedThemeIdChanged();
    void pinnedThemeChanged();
    void dayCurveChanged();
    void capabilitiesChanged();
    void themeFetched(const QString &id, const QVariantMap &theme);
    void themeFetchFailed(const QString &id, const QString &reason);

private Q_SLOTS:
    void onSocketConnected();
    void onSocketReadyRead();
    void onSocketDisconnected();
    void onSocketError(QLocalSocket::LocalSocketError socketError);
    void onRequestTimeout();
    void onReconnectTimerTriggered();
    void onPollTimerTriggered();
    void onSlowTimerTriggered();
    void onThemeListRetryTriggered();
    void onGraceTimerTriggered();
    void onBusyRetryTriggered();

private:
    [[nodiscard]] QJsonObject request(const QString &name) const;
    void enqueueRequest(const QJsonObject &requestObj);
    void processNextRequest();
    void sendInFlightRequest();
    [[nodiscard]] bool handleResponse(const QJsonObject &responseObj);
    [[nodiscard]] bool dispatchResponse(const QJsonObject &responseObj);
    void completeResponse();
    void transportError(const QString &message = QString(), ErrorKind kind = ErrorKind::None);
    /*! After an answer to list_themes: the list is no longer stale, and a failed or
        empty answer schedules the retry while connected. */
    void themeListAnswered(bool gotList);
    [[nodiscard]] bool themeListWanted() const;
    void parseStatus(const QJsonObject &statusObj);
    void parseWeather(const QJsonObject &statusObj);
    void parseMonitors(const QJsonObject &statusObj);
    void parseForecast(const QJsonArray &entries);
    void parseDetails(const QJsonObject &details);
    void parseTheme(const QJsonObject &statusObj);
    void parseThemeList(const QJsonArray &entries, int omitted);
    void parseDayCurve(const QJsonObject &curve);
    void handleError(const QJsonObject &responseObj);
    void requestPinnedTheme();
    void setThemeRegistry(Capability capability);
    void setDayCurveSupport(Capability capability);
    void setPinned(const QVariantMap &theme, const QString &error);
    [[nodiscard]] bool isQueued(const QString &name, const QString &id = QString()) const;
    void clearStatus();
    void clearStaleStatus();
    void setConnected(bool connected);
    void setConnected(bool connected, bool allowGrace);
    void setBusy(bool busy);
    void setErrorKind(ErrorKind kind);
    void fail(const QString &message, ErrorKind kind = ErrorKind::Protocol, const QString &code = QString());
    /*! Keeps a command the busy daemon did not take, to send it again. */
    void holdBusyRequest();
    /*! Forgets held commands that `requestObj` replaces. */
    void dropHeld(const QJsonObject &requestObj);
    void clearHeld();
    [[nodiscard]] static ErrorKind socketErrorKind(QLocalSocket::LocalSocketError socketError);
    void scheduleReconnect();
    void pruneStaleMutatingRequests();
    [[nodiscard]] static bool isMutatingRequest(const QJsonObject &request);

    [[nodiscard]] QString defaultSocketPath() const;
    [[nodiscard]] QString resolvedSocketPath() const;

    QLocalSocket *m_socket = nullptr;
    QTimer *m_pollTimer = nullptr;
    QTimer *m_watchdogTimer = nullptr;
    QTimer *m_slowTimer = nullptr;
    QTimer *m_themeListRetryTimer = nullptr;
    QTimer *m_reconnectTimer = nullptr;
    QTimer *m_graceTimer = nullptr;
    QTimer *m_busyRetryTimer = nullptr;
    int m_busyRetryWindowMs = 30000;

    struct QueuedRequest {
        QJsonObject object;
        qint64 queuedAtMs = 0;
        int attempts = 0;
    };
    /*! Puts an older request ahead of the queue; false when there is no room. */
    bool prependRequest(const QueuedRequest &waiting);
    /*! Queues the held commands that are not already on their way. */
    void queueHeld();
    QQueue<QueuedRequest> m_requestQueue;
    QList<QueuedRequest> m_held;
    QJsonObject m_inFlightRequest;
    QByteArray m_readBuffer;
    bool m_responseHandled = true;
    bool m_processNextScheduled = false;
    bool m_watchdogExtended = false;
    qint64 m_inFlightQueuedAtMs = 0;
    int m_inFlightAttempts = 0;
    QElapsedTimer m_elapsed;
    int m_reconnectBackoffMs = 250;
    int m_lastBackoffWindowMs = 250;
    qint64 m_disconnectedAtMs = -1;

    QString m_customSocketPath;
    QString m_lastError;
    QString m_lastErrorCode;
    ErrorKind m_errorKind = ErrorKind::None;

    bool m_isConnected = false;
    bool m_statusStale = false;
    bool m_isBusy = false;
    bool m_popupOpen = false;
    bool m_pollingEnabled = true;

    bool m_isSuspended = false;
    bool m_isOverrideActive = false;
    bool m_isDesktopIdleDimmed = false;

    int m_globalPercent = SunReactor::UNKNOWN_PERCENT;
    QVariantList m_monitors;
    QVariantList m_savedMonitors;

    bool m_hasSolarElevation = false;
    double m_solarElevation = 0.0;
    qint64 m_nowEpochS = 0;
    qint64 m_sunriseEpochS = 0;
    qint64 m_sunsetEpochS = 0;
    qint64 m_suspendUntilEpochS = 0;
    qint64 m_globalOverrideUntilEpochS = 0;
    qint64 m_perMonitorOverrideUntilEpochS = 0;

    bool m_weatherEnabled = false;
    bool m_weatherStale = false;
    bool m_hasWeatherReading = false;
    QString m_weatherState;
    QString m_weatherCondition;
    QString m_weatherDescription;
    QString m_weatherDayPhase;
    QString m_weatherSourceKind;
    int m_cloudCoverPercent = SunReactor::UNKNOWN_PERCENT;
    int m_cloudDimmingPercent = SunReactor::UNKNOWN_PERCENT;
    bool m_hasTemperature = false;
    double m_temperatureC = 0.0;
    QString m_temperatureUnit = QStringLiteral("celsius");
    double m_weatherMultiplier = 1.0;
    QVariantList m_forecast;
    QVariantMap m_weatherDetails;
    QString m_locationCity;
    QVariantMap m_displayProblem;
    QVariantMap m_blockingProblem;

    QString m_themeName;
    QString m_themeAccent;
    QString m_themeSecondaryAccent;
    QString m_themeBg;
    QString m_themeFg;
    QString m_themeTextMuted;
    QString m_themeWarning;

    QVariantMap m_theme;
    QVariantList m_themeList;
    int m_themeListOmitted = 0;
    /*! The list must be read again: connected anew, followed theme or warning changed. */
    bool m_themeListStale = false;
    QString m_pinnedThemeId;
    QVariantMap m_pinnedTheme;
    QString m_pinnedThemeError;
    QVariantMap m_dayCurve;
    /*! Local date the current day curve belongs to (or was last asked for). */
    QString m_dayCurveDate;
    Capability m_themeRegistry = CapabilityUnknown;
    Capability m_dayCurveSupport = CapabilityUnknown;
};
