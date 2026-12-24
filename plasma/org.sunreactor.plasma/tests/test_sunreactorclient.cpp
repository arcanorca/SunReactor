/*
 * The tests talk to a QLocalServer standing in for the daemon: no real socket,
 * no hardware, no daemon process. They cover the framing rules of the control
 * protocol and, above all, that values the daemon does not report stay
 * unknown instead of being invented.
 */

#include <QCoreApplication>
#include <QFileInfo>
#include <QList>
#include <QFile>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QLocalServer>
#include <QLocalSocket>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QTest>
#include <QTimer>

#include <memory>

#include <functional>
#include <utility>

#define private public
#include "sunreactorclient.h"
#undef private
#include "sunreactortypes.h"
#include "themenormalize.h"

class TestSunReactorClient : public QObject
{
    Q_OBJECT

private Q_SLOTS:
    void initTestCase();
    void init();
    void cleanup();

    void testConnectAndParseStatus();
    void testUnknownBrightnessStaysUnknown();
    void testDisplayProblemReachesQml();
    void testDaemonVerdictAndOlderDaemonFallback();
    void testEachDisplaysOverrideHasItsOwnEnd();
    void testHostileStatusFieldsAreBounded();
    void testModePrecedence();
    void testStaleWeatherRemainsVisible();
    void testWeatherDayPhaseOverridesSolarElevation();
    void testForecastAndDetailsAreExposed();
    void testFramingAndChunkedStream();
    void test64KiBCeilingGuard();
    void testMalformedJsonRecovery();
    void testMalformedLineKeepsSocketOpenAndRecovers();
    void testValidResponseAdvancesWithoutDisconnect();
    void testOneMiBUnframedInputRecovers();
    void testOfflineQueueBackoffAndCoalescing();
    void testConnectedMutationsSurviveTimeout();
    void testReadRetryIsBoundedAndQueueAdvances();
    void testLongMonitorIdsRemainAddressable();
    void testErrorResponseMarksConnected();
    void testIdenticalStatusOnlyEmitsMonitorsOnce();
    void testCommandSequencing();
    void testOverrideRequestsAreWellFormed();
    void testMonitorLimitsRequestsAreWellFormed();
    void testExternalHoldRequestIsWellFormedAndCoalesces();
    void testCloudDimmingRequestIsWellFormedAndClamped();
    void testCloudDimmingRequestsCoalesce();
    void testCloudDimmingStatusIsParsed();
    void testAcknowledgedStatusDoesNotLoop();
    void testRequestTimeout();
    void testBusyDaemonBurstKeepsConnectionAndState();
    void testRefusedAsBusyIsSentAgain();
    void testStaysBusyGivesUpAndSaysSo();
    void testThemeHotSwapping();

    void testNewThemeIsNormalized();
    void testMalformedThemeFallsBackToDefaults();
    void testLegacyThemeUsesExactTableOnly();
    void testOldDaemonDegradesWithoutSideEffects();
    void testDayCurveParsedAndNotPolled();
    void testDayCurveFollowsLimitChanges();
    void testThemeListAndFetch();
    void testPinnedThemeIsKeptFetched();
    void testThemeWarningIsOptional();
    void testThemesFolderFollowsXdgConfigHome();
    void testHarnessConfigNeedsHarness();
    void testThemeListIsPrefetchedAndWaitsForSlowAnswer();
    void testThemeListIsAskedAgainAfterFailureOrEmptyAnswer();
    void testThemeListFollowsThemeWarningAndReconnect();
    void testPopupOpenAsksForAnEmptyThemeList();
    void testSetSocketPathMidFlightAbortsCleanlyAndReconnectsToNewServer();
    void testPollingDisabledAbortsInFlightWithoutReplay();
    void testDestroyWhileInFlightDoesNotCrash();
    void testClearStatusResetsSolarAndWeatherFieldsOnDisconnect();
    void testExactMaxIpcFrameAcceptedAndOversizedFrameRejected();
    void testExtendedBusyTimeoutReports12000Ms();
    void testOverlongUnixSocketPathRejected();
    void testPreDisconnectMutatingRequestExpiresAfterMaxOfflineAge();
    void testTemperatureUnitFollowsDaemonStatusAndResetsOnDisconnect();
    void testForecastDayPhaseDoesNotMaskSolarNight();
    void testMonitorContestedWriteBudgetAndMissingLimits();
    void testErrorKindClassificationAndVersionMismatchBackoff();
    void testUnknownResponseTypeIgnoredWithoutDisconnect();
    void testDisconnectGracePeriodPreservesAndClearsStaleStatus();
    void testSwitchingPinnedThemePreservesPreviousUntilResolved();
    void testImpossibleNumbersFromTheDaemonAreNotValues();
    void testQueueKeepsOnlyTheNewestWish_data();
    void testQueueKeepsOnlyTheNewestWish();
    void testFullQueueDropsTheOldestAndSaysSo();
    void testRetryNeverPushesOutAWaitingCommand();
    void testDimmingAlreadySentIsNotRewritten();
    void testNewerValueForAllDisplaysEndsARefusedOne();
    void testRefusedCommandGoesBeforeANewerOne();
    void testValueSetWhileAllIsStillUnansweredGoesLast();
    void testRefusedCommandWithANewerOneWaitingIsNotHeld();
    void testHeldCommandIsQueuedOnce();
    void testStatusPollsCoalesce();
    void testOfflineCommandExpiresWithItsBackoffWindow();
    void testVersionMismatchWaitsAMinute();
    void testRefusedForGoodIsNotSentAgain();

private:
    using Handler = std::function<QJsonObject(const QJsonObject &request)>;
    /// Answers every request through `handler` and records what was asked for.
    void serveWith(Handler handler);
    /// Like serveWith, but the answer to `delayedRequest` comes `delayMs` later.
    void serveWithDelay(Handler handler, const QString &delayedRequest, int delayMs);
    [[nodiscard]] int countRequests(const QString &name) const;
    static QJsonObject envelope(const QString &kind, const QJsonObject &fields = {});
    static QJsonObject errorResponse(const QString &code, const QString &message);
    void serveBusy(int *refusals);
    static QJsonObject fullTheme(const QString &id);
    static QJsonObject dayCurveBody();

    /// Answers every request with one status payload.
    void serveStatus(const QJsonObject &statusObj);
    /// Acknowledges every request and records what was asked for.
    void serveAck();
    static QJsonObject statusResponse(const QJsonObject &statusObj);

    QList<QJsonObject> m_received;
    QTemporaryDir m_tempDir;
    QString m_socketPath;
    QLocalServer *m_server = nullptr;
};

void TestSunReactorClient::initTestCase()
{
    QVERIFY(m_tempDir.isValid());
    m_socketPath = m_tempDir.filePath(QStringLiteral("test_sunreactor.sock"));
}

void TestSunReactorClient::init()
{
    m_server = new QLocalServer(this);
    QLocalServer::removeServer(m_socketPath);
    QVERIFY2(m_server->listen(m_socketPath), qPrintable(m_server->errorString()));
}

void TestSunReactorClient::cleanup()
{
    m_received.clear();
    if (m_server) {
        m_server->close();
        delete m_server;
        m_server = nullptr;
    }
    QLocalServer::removeServer(m_socketPath);
}

QJsonObject TestSunReactorClient::statusResponse(const QJsonObject &statusObj)
{
    QJsonObject response;
    response[QStringLiteral("version")] = static_cast<int>(SunReactor::PROTOCOL_VERSION);
    response[QStringLiteral("response")] = QStringLiteral("status");
    response[QStringLiteral("status")] = statusObj;
    return response;
}

void TestSunReactorClient::serveStatus(const QJsonObject &statusObj)
{
    connect(m_server, &QLocalServer::newConnection, this, [this, statusObj]() {
        QLocalSocket *socket = m_server->nextPendingConnection();
        QVERIFY(socket != nullptr);

        connect(socket, &QLocalSocket::readyRead, socket, [socket, statusObj]() {
            if (!socket->readAll().contains('\n')) {
                return;
            }
            socket->write(QJsonDocument(statusResponse(statusObj)).toJson(QJsonDocument::Compact) + '\n');
            socket->flush();
            socket->disconnectFromServer();
        });
    });
}

void TestSunReactorClient::serveAck()
{
    connect(m_server, &QLocalServer::newConnection, this, [this]() {
        QLocalSocket *socket = m_server->nextPendingConnection();
        QVERIFY(socket != nullptr);

        connect(socket, &QLocalSocket::readyRead, socket, [this, socket]() {
            const QByteArray data = socket->readAll();
            if (!data.contains('\n')) {
                return;
            }
            const QJsonObject request = QJsonDocument::fromJson(data).object();
            m_received.append(request);

            QJsonObject response;
            if (request.value(QStringLiteral("request")).toString() == QStringLiteral("status")) {
                response = statusResponse(QJsonObject{});
            } else {
                response[QStringLiteral("version")] = static_cast<int>(SunReactor::PROTOCOL_VERSION);
                response[QStringLiteral("response")] = QStringLiteral("ack");
                response[QStringLiteral("message")] = QStringLiteral("ok");
            }
            socket->write(QJsonDocument(response).toJson(QJsonDocument::Compact) + '\n');
            socket->flush();
            socket->disconnectFromServer();
        });
    });
}

void TestSunReactorClient::testOverrideRequestsAreWellFormed()
{
    serveAck();

    SunReactorClient client(m_socketPath);
    // Each accepted command is followed by a status read, so count only the
    // commands themselves.
    const auto commandsSoFar = [this]() {
        QList<QJsonObject> commands;
        for (const QJsonObject &request : std::as_const(m_received)) {
            const QString name = request.value(QStringLiteral("request")).toString();
            if (name != QStringLiteral("status") && name != QStringLiteral("list_themes")) {
                commands.append(request);
            }
        }
        return commands;
    };

    // One at a time: a newer command would replace one still waiting.
    client.setGlobalOverride(150, 0);
    QTRY_COMPARE_WITH_TIMEOUT(commandsSoFar().size(), 1, 5000);
    client.setMonitorOverride(QStringLiteral("  desk  "), -5, 30);
    QTRY_COMPARE_WITH_TIMEOUT(commandsSoFar().size(), 2, 5000);
    client.clearAllOverrides();
    QTRY_COMPARE_WITH_TIMEOUT(commandsSoFar().size(), 3, 5000);

    const QList<QJsonObject> commands = commandsSoFar();
    QCOMPARE(commands.size(), 3);

    const QJsonObject global = commands.at(0);
    QCOMPARE(global.value(QStringLiteral("request")).toString(), QStringLiteral("set_override"));
    QVERIFY(global.value(QStringLiteral("monitor_id")).isNull());
    // Out-of-range percentages are clamped to the 0..100 scale.
    QCOMPARE(global.value(QStringLiteral("percent")).toInt(), 100);
    // Zero minutes means "no expiry", which the protocol spells as null.
    QVERIFY(global.value(QStringLiteral("minutes")).isNull());

    const QJsonObject perMonitor = commands.at(1);
    QCOMPARE(perMonitor.value(QStringLiteral("monitor_id")).toString(), QStringLiteral("desk"));
    QCOMPARE(perMonitor.value(QStringLiteral("percent")).toInt(), 0);
    QCOMPARE(perMonitor.value(QStringLiteral("minutes")).toInt(), 30);

    const QJsonObject cleared = commands.at(2);
    QCOMPARE(cleared.value(QStringLiteral("request")).toString(), QStringLiteral("clear_override"));
    QVERIFY(cleared.value(QStringLiteral("monitor_id")).isNull());
    // false means every override, global and per display; true would keep the
    // per-display ones the sliders create.
    QCOMPARE(cleared.value(QStringLiteral("global")).toBool(), false);
}

void TestSunReactorClient::testMonitorLimitsRequestsAreWellFormed()
{
    serveAck();

    SunReactorClient client(m_socketPath);
    client.setMonitorLimits(QStringLiteral("  desk  "), -5, 120);

    // Reads (status, the day curve a limit change invalidates, the theme list) are not commands.
    const auto commandsSoFar = [this]() {
        QList<QJsonObject> commands;
        for (const QJsonObject &request : std::as_const(m_received)) {
            const QString name = request.value(QStringLiteral("request")).toString();
            if (name != QStringLiteral("status") && name != QStringLiteral("day_curve")
                && name != QStringLiteral("list_themes")) {
                commands.append(request);
            }
        }
        return commands;
    };

    QTRY_VERIFY_WITH_TIMEOUT(!commandsSoFar().isEmpty(), 5000);

    const QList<QJsonObject> commands = commandsSoFar();
    QCOMPARE(commands.size(), 1);

    const QJsonObject limits = commands.at(0);
    QCOMPARE(limits.value(QStringLiteral("version")).toInt(), static_cast<int>(SunReactor::PROTOCOL_VERSION));
    QCOMPARE(limits.value(QStringLiteral("request")).toString(), QStringLiteral("set_monitor_limits"));
    QCOMPARE(limits.value(QStringLiteral("monitor_id")).toString(), QStringLiteral("desk"));
    QCOMPARE(limits.value(QStringLiteral("min_pct")).toInt(), 0);
    QCOMPARE(limits.value(QStringLiteral("max_pct")).toInt(), 100);

    // Inverted bounds clamp max_pct up to min_pct, and mid-range values pass through intact.
    const int beforeSecond = m_received.size();
    client.setMonitorLimits(QStringLiteral("desk"), 70, 30);
    QTRY_VERIFY_WITH_TIMEOUT(commandsSoFar().size() >= 2, 5000);
    const QJsonObject inverted = commandsSoFar().at(1);
    QCOMPARE(inverted.value(QStringLiteral("version")).toInt(), static_cast<int>(SunReactor::PROTOCOL_VERSION));
    QCOMPARE(inverted.value(QStringLiteral("request")).toString(), QStringLiteral("set_monitor_limits"));
    QCOMPARE(inverted.value(QStringLiteral("monitor_id")).toString(), QStringLiteral("desk"));
    QCOMPARE(inverted.value(QStringLiteral("min_pct")).toInt(), 70);
    QCOMPARE(inverted.value(QStringLiteral("max_pct")).toInt(), 70);
    Q_UNUSED(beforeSecond);

    client.setMonitorLimits(QStringLiteral("desk"), 22, 82);
    QTRY_VERIFY_WITH_TIMEOUT(commandsSoFar().size() >= 3, 5000);
    const QJsonObject mid = commandsSoFar().at(2);
    QCOMPARE(mid.value(QStringLiteral("version")).toInt(), static_cast<int>(SunReactor::PROTOCOL_VERSION));
    QCOMPARE(mid.value(QStringLiteral("request")).toString(), QStringLiteral("set_monitor_limits"));
    QCOMPARE(mid.value(QStringLiteral("monitor_id")).toString(), QStringLiteral("desk"));
    QCOMPARE(mid.value(QStringLiteral("min_pct")).toInt(), 22);
    QCOMPARE(mid.value(QStringLiteral("max_pct")).toInt(), 82);
}

void TestSunReactorClient::testExternalHoldRequestIsWellFormedAndCoalesces()
{
    serveAck();

    SunReactorClient client(m_socketPath);
    client.clearExternalHold(QStringLiteral("  desk  "));
    client.clearExternalHold(QStringLiteral("desk"));
    client.clearExternalHold(QString());

    // The first request is in flight; the two later monitor actions coalesce
    // in the bounded queue while the all-monitors action remains distinct.
    QCOMPARE(client.m_requestQueue.size(), 2);
    int queuedDesk = 0;
    for (const SunReactorClient::QueuedRequest &queued : std::as_const(client.m_requestQueue)) {
        if (queued.object.value(QStringLiteral("monitor")).toString() == QStringLiteral("desk")) {
            ++queuedDesk;
        }
    }
    QCOMPARE(queuedDesk, 1);

    const auto commandsSoFar = [this]() {
        QList<QJsonObject> commands;
        for (const QJsonObject &request : std::as_const(m_received)) {
            if (request.value(QStringLiteral("request")).toString()
                == QStringLiteral("clear_external_hold")) {
                commands.append(request);
            }
        }
        return commands;
    };

    QTRY_VERIFY_WITH_TIMEOUT(commandsSoFar().size() >= 2, 5000);

    const QList<QJsonObject> commands = commandsSoFar();
    bool sawDesk = false;
    bool sawAll = false;
    for (const QJsonObject &command : commands) {
        QCOMPARE(command.value(QStringLiteral("request")).toString(),
                 QStringLiteral("clear_external_hold"));
        const QJsonValue monitor = command.value(QStringLiteral("monitor"));
        sawDesk |= monitor.toString() == QStringLiteral("desk");
        sawAll |= monitor.isNull();
    }
    QVERIFY(sawDesk);
    QVERIFY(sawAll);
}

void TestSunReactorClient::testAcknowledgedStatusDoesNotLoop()
{
    // A peer that answers every request - including a status read - with an
    // acknowledgement must not make the client chase its own tail.
    connect(m_server, &QLocalServer::newConnection, this, [this]() {
        QLocalSocket *socket = m_server->nextPendingConnection();
        connect(socket, &QLocalSocket::readyRead, socket, [this, socket]() {
            const QByteArray data = socket->readAll();
            if (!data.contains('\n')) {
                return;
            }
            m_received.append(QJsonDocument::fromJson(data).object());

            QJsonObject ack;
            ack[QStringLiteral("version")] = static_cast<int>(SunReactor::PROTOCOL_VERSION);
            ack[QStringLiteral("response")] = QStringLiteral("ack");
            ack[QStringLiteral("message")] = QStringLiteral("ok");
            socket->write(QJsonDocument(ack).toJson(QJsonDocument::Compact) + '\n');
            socket->flush();
            socket->disconnectFromServer();
        });
    });

    SunReactorClient client(m_socketPath);
    client.suspend(30);

    QTRY_VERIFY_WITH_TIMEOUT(m_received.size() >= 2, 2000);
    const int settled = m_received.size();

    // Give the event loop a second to run wild if the guard is missing.
    QTest::qWait(1000);
    QCOMPARE(m_received.size(), settled);
}

void TestSunReactorClient::testConnectAndParseStatus()
{
    QJsonObject weather;
    weather[QStringLiteral("enabled")] = true;
    weather[QStringLiteral("state")] = QStringLiteral("ready");
    weather[QStringLiteral("active")] = true;
    weather[QStringLiteral("stale")] = false;
    weather[QStringLiteral("cloud_cover_percent")] = 40;
    weather[QStringLiteral("multiplier")] = 0.92;
    weather[QStringLiteral("temperature")] = 21.4;
    weather[QStringLiteral("condition")] = QStringLiteral("partly_cloudy");
    weather[QStringLiteral("day_phase")] = QStringLiteral("day");

    QJsonObject external;
    external[QStringLiteral("logical_id")] = QStringLiteral("desk");
    external[QStringLiteral("backend")] = QStringLiteral("ddc");
    external[QStringLiteral("enabled")] = true;
    external[QStringLiteral("last_applied_percent")] = 70;
    external[QStringLiteral("override_percent")] = 75;
    external[QStringLiteral("topology")] = QStringLiteral("present");
    external[QStringLiteral("external_hold")] = QJsonObject{
        {QStringLiteral("remaining_s"), 1'321},
        {QStringLiteral("observed_percent"), 70},
    };

    QJsonObject internal;
    internal[QStringLiteral("logical_id")] = QStringLiteral("laptop");
    internal[QStringLiteral("backend")] = QStringLiteral("backlight");
    internal[QStringLiteral("enabled")] = true;
    internal[QStringLiteral("last_applied_percent")] = 50;

    QJsonObject status;
    status[QStringLiteral("suspended")] = false;
    status[QStringLiteral("manual_override_active")] = true;
    status[QStringLiteral("solar_elevation")] = 28.45;
    status[QStringLiteral("now_epoch_s")] = 1773998400;
    status[QStringLiteral("sunrise_epoch_s")] = 1773977880;
    status[QStringLiteral("sunset_epoch_s")] = 1774026120;
    status[QStringLiteral("global_override_until_epoch_s")] = 1774002000;
    status[QStringLiteral("location_city")] = QStringLiteral("Istanbul");
    status[QStringLiteral("weather")] = weather;
    status[QStringLiteral("monitors")] = QJsonArray{external, internal};

    QJsonObject theme;
    theme[QStringLiteral("name")] = QStringLiteral("Amber");
    theme[QStringLiteral("accent")] = QStringLiteral("#ffb000");
    theme[QStringLiteral("secondary_accent")] = QStringLiteral("#dc8c00");
    theme[QStringLiteral("bg")] = QStringLiteral("#0f0a05");
    theme[QStringLiteral("fg")] = QStringLiteral("#ffd296");
    theme[QStringLiteral("text_muted")] = QStringLiteral("#b47832");
    status[QStringLiteral("theme")] = theme;

    serveStatus(status);

    SunReactorClient client(m_socketPath);
    QSignalSpy statusSpy(&client, &SunReactorClient::statusChanged);
    QVERIFY(statusSpy.wait(2000));
    QVERIFY(client.isConnected());
    QCOMPARE(client.themeName(), QStringLiteral("Amber"));
    QCOMPARE(client.themeAccent(), QStringLiteral("#ffb000"));
    QCOMPARE(client.themeSecondaryAccent(), QStringLiteral("#dc8c00"));
    QCOMPARE(client.themeBg(), QStringLiteral("#0f0a05"));
    QCOMPARE(client.themeFg(), QStringLiteral("#ffd296"));
    QCOMPARE(client.themeTextMuted(), QStringLiteral("#b47832"));
    QCOMPARE(client.mode(), SunReactorClient::Manual);
    QVERIFY(client.isOverrideActive());
    QCOMPARE(client.overrideUntilEpochS(), 1774002000);
    QVERIFY(client.isDaylight());

    // Solar noon is the midpoint of the two reported events.
    QCOMPARE(client.solarNoonEpochS(), 1774002000);

    QVERIFY(client.weatherEnabled());
    QVERIFY(client.hasWeatherReading());
    QVERIFY(!client.weatherIsNight());
    QCOMPARE(client.weatherCondition(), QStringLiteral("partly_cloudy"));
    QCOMPARE(client.cloudCoverPercent(), 40);
    QVERIFY(client.hasTemperature());
    QCOMPARE(qRound(client.temperatureC()), 21);
    QCOMPARE(client.locationCity(), QStringLiteral("Istanbul"));

    QCOMPARE(client.monitors().size(), 2);
    const QVariantMap first = client.monitors().at(0).toMap();
    QCOMPARE(first.value(QStringLiteral("logicalId")).toString(), QStringLiteral("desk"));
    QCOMPARE(first.value(QStringLiteral("backend")).toString(), QStringLiteral("ddc"));
    QVERIFY(first.value(QStringLiteral("hasOverride")).toBool());
    // An override is what the user asked for, so it is what the slider shows.
    QCOMPARE(first.value(QStringLiteral("percent")).toInt(), 75);
    QCOMPARE(first.value(QStringLiteral("appliedPercent")).toInt(), 70);
    QVERIFY(!first.value(QStringLiteral("unreachable")).toBool());
    const QVariantMap hold = first.value(QStringLiteral("externalHold")).toMap();
    QCOMPARE(hold.value(QStringLiteral("remainingS")).toLongLong(), 1'321);
    QCOMPARE(hold.value(QStringLiteral("observedPercent")).toInt(), 70);

    const QVariantMap second = client.monitors().at(1).toMap();
    QVERIFY(!second.value(QStringLiteral("hasOverride")).toBool());
    QCOMPARE(second.value(QStringLiteral("percent")).toInt(), 50);

    // No global override percentage: the mean of what was applied.
    QCOMPARE(client.globalPercent(), 60);
}

void TestSunReactorClient::testUnknownBrightnessStaysUnknown()
{
    QJsonObject monitor;
    monitor[QStringLiteral("logical_id")] = QStringLiteral("desk");
    monitor[QStringLiteral("backend")] = QStringLiteral("ddc");
    monitor[QStringLiteral("enabled")] = true;
    monitor[QStringLiteral("last_applied_percent")] = QJsonValue(QJsonValue::Null);
    monitor[QStringLiteral("override_percent")] = QJsonValue(QJsonValue::Null);
    monitor[QStringLiteral("backoff_until_epoch_s")] = 1774000000;

    QJsonObject status;
    status[QStringLiteral("now_epoch_s")] = 1773998400;
    status[QStringLiteral("monitors")] = QJsonArray{monitor};

    serveStatus(status);

    SunReactorClient client(m_socketPath);
    QSignalSpy monitorsSpy(&client, &SunReactorClient::monitorsChanged);
    QVERIFY(monitorsSpy.wait(2000));

    const QVariantMap first = client.monitors().at(0).toMap();
    QCOMPARE(first.value(QStringLiteral("percent")).toInt(), SunReactor::UNKNOWN_PERCENT);
    QCOMPARE(first.value(QStringLiteral("appliedPercent")).toInt(), SunReactor::UNKNOWN_PERCENT);
    // The backoff deadline is in the future, so the display is not answering.
    QVERIFY(first.value(QStringLiteral("unreachable")).toBool());
    QCOMPARE(first.value(QStringLiteral("backoffRemainingS")).toLongLong(), 1600);

    QCOMPARE(client.globalPercent(), SunReactor::UNKNOWN_PERCENT);
}

void TestSunReactorClient::testDisplayProblemReachesQml()
{
    // The fixture the daemon's end-to-end test (tests/display_reason_e2e.rs) holds its output to.
    QFile fixture(QStringLiteral(SUNREACTOR_STATUS_DENIED_FIXTURE));
    QVERIFY(fixture.open(QIODevice::ReadOnly));
    const QJsonObject problem = QJsonDocument::fromJson(fixture.readAll()).object()
                                    .value(QStringLiteral("problem")).toObject();
    QVERIFY(!problem.isEmpty());

    QJsonObject monitor;
    monitor[QStringLiteral("logical_id")] = QStringLiteral("desk");
    monitor[QStringLiteral("problem")] = problem;
    monitor[QStringLiteral("control_path_note")] = QStringLiteral("KDE is not kept in step: why.");
    QJsonObject status;
    status[QStringLiteral("monitors")] = QJsonArray{monitor};
    status[QStringLiteral("display_problem")] = problem;
    serveStatus(status);

    SunReactorClient client(m_socketPath);
    QSignalSpy monitorsSpy(&client, &SunReactorClient::monitorsChanged);
    QVERIFY(monitorsSpy.wait(2000));

    const QVariantMap first = client.monitors().at(0).toMap();
    QCOMPARE(first.value(QStringLiteral("problemCode")).toString(), QStringLiteral("i2c_permission_denied"));
    QCOMPARE(first.value(QStringLiteral("problemText")).toString(),
             problem.value(QStringLiteral("message")).toString());
    QCOMPARE(first.value(QStringLiteral("problemFix")).toString(),
             problem.value(QStringLiteral("fix")).toString());
    QCOMPARE(first.value(QStringLiteral("pathNote")).toString(),
             QStringLiteral("KDE is not kept in step: why."));
    QCOMPARE(client.displayProblem().value(QStringLiteral("code")).toString(),
             QStringLiteral("i2c_permission_denied"));
}

void TestSunReactorClient::testEachDisplaysOverrideHasItsOwnEnd()
{
    const auto display = [](const QString &id, int percent) {
        QJsonObject monitor;
        monitor[QStringLiteral("logical_id")] = id;
        monitor[QStringLiteral("override_percent")] = percent;
        return monitor;
    };
    QJsonObject timed = display(QStringLiteral("timed"), 40);
    timed[QStringLiteral("override_until_epoch_s")] = 1774002000;
    const QJsonObject endless = display(QStringLiteral("endless"), 60);

    QJsonObject status;
    status[QStringLiteral("per_monitor_override_until_epoch_s")] = QJsonValue::Null;
    status[QStringLiteral("monitors")] = QJsonArray{timed, endless};
    serveStatus(status);

    SunReactorClient client(m_socketPath);
    QSignalSpy monitorsSpy(&client, &SunReactorClient::monitorsChanged);
    QVERIFY(monitorsSpy.wait(2000));
    const QVariantList monitors = client.monitors();
    QCOMPARE(monitors.size(), 2);
    const auto until = [&monitors](int row) {
        return monitors.at(row).toMap().value(QStringLiteral("overrideUntilEpochS")).toLongLong();
    };
    QCOMPARE(until(0), 1774002000);
    // No end of its own, and no shared one to fall back on.
    QCOMPARE(until(1), 0);
}

void TestSunReactorClient::testDaemonVerdictAndOlderDaemonFallback()
{
    const QJsonObject decided{
        {QStringLiteral("logical_id"), QStringLiteral("new")},
        {QStringLiteral("state"), QStringLiteral("waiting")},
        {QStringLiteral("drivable"), true},
        {QStringLiteral("topology"), QStringLiteral("temporarily_unavailable")},
        {QStringLiteral("target_percent"), 37},
    };
    // What a 0.14 daemon sends: no verdict.
    const QJsonObject busy{
        {QStringLiteral("logical_id"), QStringLiteral("old")},
        {QStringLiteral("writes"), QJsonObject{{QStringLiteral("deferred"), true}}},
    };
    const QJsonObject gone{
        {QStringLiteral("logical_id"), QStringLiteral("gone")},
        {QStringLiteral("topology"), QStringLiteral("temporarily_unavailable")},
    };
    const QJsonObject problem{{QStringLiteral("code"), QStringLiteral("i2c_dev_missing")},
                              {QStringLiteral("message"), QStringLiteral("No bus.")}};
    serveStatus({{QStringLiteral("monitors"), QJsonArray{decided, busy, gone}},
                 {QStringLiteral("blocking_problem"), problem}});

    SunReactorClient client(m_socketPath);
    QSignalSpy monitorsSpy(&client, &SunReactorClient::monitorsChanged);
    QVERIFY(monitorsSpy.wait(2000));

    const auto monitor = [&client](int i) { return client.monitors().at(i).toMap(); };
    QCOMPARE(monitor(0).value(QStringLiteral("state")).toString(), QStringLiteral("waiting"));
    QCOMPARE(monitor(0).value(QStringLiteral("drivable")).toBool(), true);
    QCOMPARE(monitor(0).value(QStringLiteral("targetPercent")).toInt(), 37);
    QCOMPARE(monitor(1).value(QStringLiteral("state")).toString(), QStringLiteral("deferred"));
    QCOMPARE(monitor(1).value(QStringLiteral("drivable")).toBool(), true);
    QCOMPARE(monitor(1).value(QStringLiteral("targetPercent")).toInt(), -1);
    QCOMPARE(monitor(2).value(QStringLiteral("state")).toString(), QStringLiteral("unavailable"));
    QCOMPARE(monitor(2).value(QStringLiteral("drivable")).toBool(), false);
    QCOMPARE(client.blockingProblem().value(QStringLiteral("code")).toString(),
             QStringLiteral("i2c_dev_missing"));
    QVERIFY(client.startDaemonCommand().contains(QStringLiteral("sunreactord")));
}

// Wrong types, absurd sizes and unknown codes in every field the widget reads.
void TestSunReactorClient::testHostileStatusFieldsAreBounded()
{
    const QString huge(700, QLatin1Char('x'));
    const QJsonArray values{QJsonValue(), true, -1, 1e300, huge, QJsonArray{huge},
                            QJsonObject{{QStringLiteral("code"), huge}, {QStringLiteral("message"), huge},
                                        {QStringLiteral("fix"), huge}}};
    const QStringList fields{
        QStringLiteral("state"), QStringLiteral("drivable"), QStringLiteral("target_percent"),
        QStringLiteral("problem"), QStringLiteral("topology"), QStringLiteral("writes"),
        QStringLiteral("external_hold"), QStringLiteral("override_percent"), QStringLiteral("unknown")};
    QJsonArray monitors;
    for (int i = 0; i < values.size(); ++i) {
        QJsonObject monitor{{QStringLiteral("logical_id"), QStringLiteral("m%1").arg(i)}};
        for (const QString &field : fields) {
            monitor[field] = values.at(i);
        }
        monitors.append(monitor);
    }
    serveStatus({{QStringLiteral("monitors"), monitors},
                 {QStringLiteral("blocking_problem"), values.last()}});

    SunReactorClient client(m_socketPath);
    QSignalSpy monitorsSpy(&client, &SunReactorClient::monitorsChanged);
    QVERIFY(monitorsSpy.wait(2000));

    QCOMPARE(client.monitors().size(), values.size());
    for (const QVariant &entry : client.monitors()) {
        const QVariantMap monitor = entry.toMap();
        QVERIFY(monitor.value(QStringLiteral("state")).toString().size() <= 100);
        const int target = monitor.value(QStringLiteral("targetPercent")).toInt();
        QVERIFY(target >= -1 && target <= 100);
        QVERIFY(monitor.value(QStringLiteral("problemText")).toString().size() <= 200);
        QVERIFY(monitor.value(QStringLiteral("problemFix")).toString().size() <= 300);
    }
    QVERIFY(client.blockingProblem().value(QStringLiteral("code")).toString().size() <= 100);
}

void TestSunReactorClient::testModePrecedence()
{
    QJsonObject status;
    status[QStringLiteral("suspended")] = true;
    status[QStringLiteral("manual_override_active")] = true;
    status[QStringLiteral("desktop_idle_dimmed")] = true;
    status[QStringLiteral("suspend_until_epoch_s")] = 1774002000;

    serveStatus(status);

    SunReactorClient client(m_socketPath);
    QSignalSpy statusSpy(&client, &SunReactorClient::statusChanged);
    QVERIFY(statusSpy.wait(2000));

    // Paused outranks every other state: nothing is being adjusted at all.
    QCOMPARE(client.mode(), SunReactorClient::Paused);
    QCOMPARE(client.suspendUntilEpochS(), 1774002000);
}

void TestSunReactorClient::testStaleWeatherRemainsVisible()
{
    QJsonObject weather;
    weather[QStringLiteral("enabled")] = true;
    weather[QStringLiteral("state")] = QStringLiteral("stale");
    weather[QStringLiteral("active")] = false;
    weather[QStringLiteral("stale")] = true;
    weather[QStringLiteral("cloud_cover_percent")] = 92;
    weather[QStringLiteral("multiplier")] = QJsonValue(QJsonValue::Null);
    weather[QStringLiteral("temperature")] = 12.8;
    weather[QStringLiteral("condition")] = QStringLiteral("rain");

    QJsonObject status;
    status[QStringLiteral("weather")] = weather;

    serveStatus(status);

    SunReactorClient client(m_socketPath);
    QSignalSpy statusSpy(&client, &SunReactorClient::statusChanged);

    QVERIFY(statusSpy.wait(2000));
    QVERIFY(client.weatherEnabled());
    QVERIFY(client.hasWeatherReading());
    QVERIFY(client.weatherStale());
    QCOMPARE(client.weatherState(), QStringLiteral("stale"));
    QCOMPARE(client.cloudCoverPercent(), 92);
    // A missing multiplier means "no effect", never a guess.
    QCOMPARE(client.weatherMultiplier(), 1.0);
    QCOMPARE(qRound(client.temperatureC()), 13);
    QCOMPARE(client.weatherCondition(), QStringLiteral("rain"));
}

void TestSunReactorClient::testWeatherDayPhaseOverridesSolarElevation()
{
    QJsonObject weather;
    weather[QStringLiteral("enabled")] = true;
    weather[QStringLiteral("condition")] = QStringLiteral("clear");
    weather[QStringLiteral("day_phase")] = QStringLiteral("night");

    QJsonObject status;
    // The sun is barely up, but the provider says the observation is a night one.
    status[QStringLiteral("solar_elevation")] = 0.4;
    status[QStringLiteral("weather")] = weather;

    serveStatus(status);

    SunReactorClient client(m_socketPath);
    QSignalSpy statusSpy(&client, &SunReactorClient::statusChanged);

    QVERIFY(statusSpy.wait(2000));
    QVERIFY(client.isDaylight());
    QVERIFY(client.weatherIsNight());
}

void TestSunReactorClient::testForecastAndDetailsAreExposed()
{
    QJsonObject usable;
    usable[QStringLiteral("dt_epoch_s")] = 1774002000;
    usable[QStringLiteral("temperature")] = 18.6;
    usable[QStringLiteral("condition")] = QStringLiteral("rain");
    usable[QStringLiteral("day_phase")] = QStringLiteral("night");
    usable[QStringLiteral("cloud_cover_percent")] = 88;
    usable[QStringLiteral("precipitation_percent")] = 60;

    // No temperature: nothing to draw, so it must not reach the strip.
    QJsonObject unusable;
    unusable[QStringLiteral("dt_epoch_s")] = 1774012800;
    unusable[QStringLiteral("temperature")] = QJsonValue(QJsonValue::Null);

    QJsonObject airQuality;
    airQuality[QStringLiteral("us_aqi")] = 42;
    airQuality[QStringLiteral("pm2_5")] = 9.7;

    QJsonObject details;
    details[QStringLiteral("feels_like")] = 16.2;
    details[QStringLiteral("humidity_percent")] = 71;
    details[QStringLiteral("wind_speed_mps")] = 3.4;
    details[QStringLiteral("pressure_hpa")] = QJsonValue(QJsonValue::Null);
    details[QStringLiteral("air_quality")] = airQuality;

    QJsonObject weather;
    weather[QStringLiteral("enabled")] = true;
    weather[QStringLiteral("condition")] = QStringLiteral("rain");
    weather[QStringLiteral("forecast")] = QJsonArray{usable, unusable};
    weather[QStringLiteral("details")] = details;

    QJsonObject status;
    status[QStringLiteral("weather")] = weather;

    serveStatus(status);

    SunReactorClient client(m_socketPath);
    QSignalSpy statusSpy(&client, &SunReactorClient::statusChanged);
    QVERIFY(statusSpy.wait(2000));

    QCOMPARE(client.forecast().size(), 1);
    const QVariantMap point = client.forecast().at(0).toMap();
    QCOMPARE(point.value(QStringLiteral("epochS")).toLongLong(), 1774002000);
    QCOMPARE(qRound(point.value(QStringLiteral("temperatureC")).toDouble()), 19);
    QCOMPARE(point.value(QStringLiteral("condition")).toString(), QStringLiteral("rain"));
    QVERIFY(point.value(QStringLiteral("isNight")).toBool());
    QCOMPARE(point.value(QStringLiteral("precipitationPercent")).toInt(), 60);

    const QVariantMap secondary = client.weatherDetails();
    QCOMPARE(qRound(secondary.value(QStringLiteral("feelsLikeC")).toDouble()), 16);
    QCOMPARE(secondary.value(QStringLiteral("humidityPercent")).toInt(), 71);
    QCOMPARE(secondary.value(QStringLiteral("airQualityIndex")).toInt(), 42);
    // A reading the provider did not send stays absent rather than becoming 0.
    QVERIFY(!secondary.contains(QStringLiteral("pressureHpa")));
}

void TestSunReactorClient::testFramingAndChunkedStream()
{
    connect(m_server, &QLocalServer::newConnection, this, [this]() {
        QLocalSocket *socket = m_server->nextPendingConnection();
        connect(socket, &QLocalSocket::readyRead, socket, [socket]() {
            if (!socket->readAll().contains('\n')) {
                return;
            }

            QJsonObject status;
            status[QStringLiteral("solar_elevation")] = 14.2;
            const QByteArray full = QJsonDocument(statusResponse(status)).toJson(QJsonDocument::Compact) + '\n';

            const int split1 = full.size() / 3;
            const int split2 = (full.size() * 2) / 3;

            socket->write(full.left(split1));
            socket->flush();

            QTimer::singleShot(50, socket, [socket, full, split1, split2]() {
                socket->write(full.mid(split1, split2 - split1));
                socket->flush();

                QTimer::singleShot(50, socket, [socket, full, split2]() {
                    socket->write(full.mid(split2));
                    socket->flush();
                    socket->disconnectFromServer();
                });
            });
        });
    });

    SunReactorClient client(m_socketPath);
    QSignalSpy statusSpy(&client, &SunReactorClient::statusChanged);

    QVERIFY(statusSpy.wait(2000));
    QVERIFY(client.isConnected());
    QVERIFY(client.isDaylight());
}

void TestSunReactorClient::test64KiBCeilingGuard()
{
    connect(m_server, &QLocalServer::newConnection, this, [this]() {
        QLocalSocket *socket = m_server->nextPendingConnection();
        connect(socket, &QLocalSocket::readyRead, socket, [socket]() {
            socket->readAll();
            // 65 KiB without a single newline: a stream that will never frame.
            socket->write(QByteArray(65 * 1024 + 1, 'X'));
            socket->flush();
        });
    });

    SunReactorClient client(m_socketPath);
    QSignalSpy errorSpy(&client, &SunReactorClient::errorOccurred);

    QVERIFY(errorSpy.wait(2000));
    QVERIFY(!client.isConnected());
    QVERIFY(client.lastError().contains(QStringLiteral("exceeded 64 KiB ceiling")));
}

void TestSunReactorClient::testMalformedJsonRecovery()
{
    connect(m_server, &QLocalServer::newConnection, this, [this]() {
        QLocalSocket *socket = m_server->nextPendingConnection();
        connect(socket, &QLocalSocket::readyRead, socket, [socket]() {
            socket->readAll();
            socket->write("{\"bad_json: missing_brace\n");
            socket->flush();
            socket->disconnectFromServer();
        });
    });

    SunReactorClient client(m_socketPath);
    QSignalSpy errorSpy(&client, &SunReactorClient::errorOccurred);

    QVERIFY(errorSpy.wait(2000));
    QVERIFY(client.lastError().contains(QStringLiteral("Malformed JSON")));
}

void TestSunReactorClient::testMalformedLineKeepsSocketOpenAndRecovers()
{
    int connections = 0;
    connect(m_server, &QLocalServer::newConnection, this, [this, &connections]() {
        QLocalSocket *socket = m_server->nextPendingConnection();
        connect(socket, &QLocalSocket::readyRead, socket, [this, socket, &connections]() {
            if (!socket->readAll().contains('\n')) {
                return;
            }
            ++connections;
            if (connections == 1) {
                socket->write("not-json\n");
                socket->flush();
                return; // The client must abort this still-open peer itself.
            }
            socket->write(QJsonDocument(statusResponse(QJsonObject{})).toJson(QJsonDocument::Compact) + '\n');
            socket->flush(); // Deliberately do not close the socket.
        });
    });

    SunReactorClient client(m_socketPath);
    QTRY_VERIFY_WITH_TIMEOUT(client.isConnected(), 5000);
    QVERIFY(connections >= 2);
}

void TestSunReactorClient::testValidResponseAdvancesWithoutDisconnect()
{
    int commands = 0;
    connect(m_server, &QLocalServer::newConnection, this, [this, &commands]() {
        QLocalSocket *socket = m_server->nextPendingConnection();
        connect(socket, &QLocalSocket::readyRead, socket, [this, socket, &commands]() {
            const QByteArray data = socket->readAll();
            if (!data.contains('\n')) {
                return;
            }
            const QJsonObject request = QJsonDocument::fromJson(data).object();
            const QString name = request.value(QStringLiteral("request")).toString();
            if (name == QStringLiteral("set_override") || name == QStringLiteral("clear_override")) {
                ++commands;
            }
            const QJsonObject response = name == QStringLiteral("status")
                ? statusResponse(QJsonObject{})
                : envelope(QStringLiteral("ack"), {{QStringLiteral("message"), QStringLiteral("ok")}});
            socket->write(QJsonDocument(response).toJson(QJsonDocument::Compact) + '\n');
            socket->flush(); // The client must advance without disconnected().
        });
    });

    SunReactorClient client(m_socketPath);
    QTRY_VERIFY_WITH_TIMEOUT(client.isConnected(), 2000);
    client.setGlobalOverride(40, 30);
    client.clearGlobalOverride();
    QTRY_COMPARE_WITH_TIMEOUT(commands, 2, 4000);
}

void TestSunReactorClient::testOneMiBUnframedInputRecovers()
{
    int connections = 0;
    connect(m_server, &QLocalServer::newConnection, this, [this, &connections]() {
        QLocalSocket *socket = m_server->nextPendingConnection();
        connect(socket, &QLocalSocket::readyRead, socket, [this, socket, &connections]() {
            if (!socket->readAll().contains('\n')) {
                return;
            }
            ++connections;
            if (connections == 1) {
                socket->write(QByteArray(1024 * 1024, 'X'));
                socket->flush();
                return;
            }
            socket->write(QJsonDocument(statusResponse(QJsonObject{})).toJson(QJsonDocument::Compact) + '\n');
            socket->flush();
        });
    });

    SunReactorClient client(m_socketPath);
    QTRY_VERIFY_WITH_TIMEOUT(client.isConnected(), 6000);
    QVERIFY(connections >= 2);
    QVERIFY(client.lastError().contains(QStringLiteral("64 KiB")));
}

void TestSunReactorClient::testOfflineQueueBackoffAndCoalescing()
{
    connect(m_server, &QLocalServer::newConnection, this, [this]() {
        QLocalSocket *socket = m_server->nextPendingConnection();
        connect(socket, &QLocalSocket::readyRead, socket, [socket]() {
            socket->readAll(); // Accept, then remain silent until the watchdog.
        });
    });

    SunReactorClient client(m_socketPath);
    for (int i = 0; i < 100; ++i) {
        client.setMonitorOverride(QStringLiteral("desk"), i % 100, 30);
        client.setMonitorOverride(QStringLiteral("wall"), (i + 1) % 100, 30);
    }

    QVERIFY(client.m_requestQueue.size() <= 16);
    QCOMPARE(client.m_reconnectBackoffMs, 250);
    // The newest wish is waiting, or is the request just taken off the queue:
    // which one depends on how fast the socket answered.
    QList<QJsonObject> wishes{client.m_inFlightRequest};
    for (const SunReactorClient::QueuedRequest &queued : std::as_const(client.m_requestQueue)) {
        wishes.append(queued.object);
    }
    bool sawDesk = false;
    bool sawWall = false;
    for (const QJsonObject &request : std::as_const(wishes)) {
        if (request.value(QStringLiteral("monitor_id")).toString() == QStringLiteral("desk")) {
            sawDesk = request.value(QStringLiteral("percent")).toInt() == 99;
        }
        if (request.value(QStringLiteral("monitor_id")).toString() == QStringLiteral("wall")) {
            sawWall = request.value(QStringLiteral("percent")).toInt() == 0;
        }
    }
    QVERIFY(sawDesk);
    QVERIFY(sawWall);
    QTRY_VERIFY_WITH_TIMEOUT(client.m_reconnectBackoffMs > 250, 5000);
    QVERIFY(client.m_requestQueue.size() <= 16);
}

void TestSunReactorClient::testConnectedMutationsSurviveTimeout()
{
    int commandAttempts = 0;
    connect(m_server, &QLocalServer::newConnection, this, [this, &commandAttempts]() {
        QLocalSocket *socket = m_server->nextPendingConnection();
        auto buffer = std::make_shared<QByteArray>();
        connect(socket, &QLocalSocket::readyRead, socket, [this, socket, buffer, &commandAttempts]() {
            buffer->append(socket->readAll());
            const int newline = buffer->indexOf('\n');
            if (newline < 0) {
                return;
            }
            const QJsonObject request = QJsonDocument::fromJson(buffer->left(newline)).object();
            m_received.append(request);
            const QString name = request.value(QStringLiteral("request")).toString();
            if (name == QStringLiteral("set_override")) {
                ++commandAttempts;
                if (commandAttempts == 1) {
                    return; // The watchdog must requeue this command.
                }
            }

            const QJsonObject response = name == QStringLiteral("status")
                ? statusResponse(QJsonObject{})
                : envelope(QStringLiteral("ack"), {{QStringLiteral("message"), QStringLiteral("ok")}});
            socket->write(QJsonDocument(response).toJson(QJsonDocument::Compact) + '\n');
            socket->flush();
            socket->disconnectFromServer();
        });
    });

    SunReactorClient client(m_socketPath);
    QTRY_VERIFY_WITH_TIMEOUT(client.isConnected(), 2000);
    client.setMonitorOverride(QStringLiteral("desk"), 42, 30);

    QTRY_VERIFY_WITH_TIMEOUT(commandAttempts >= 2, 20000);
    QVERIFY(client.isConnected());
}

void TestSunReactorClient::testReadRetryIsBoundedAndQueueAdvances()
{
    connect(m_server, &QLocalServer::newConnection, this, [this]() {
        QLocalSocket *socket = m_server->nextPendingConnection();
        auto buffer = std::make_shared<QByteArray>();
        connect(socket, &QLocalSocket::readyRead, socket, [this, socket, buffer]() {
            buffer->append(socket->readAll());
            const int newline = buffer->indexOf('\n');
            if (newline < 0) {
                return;
            }
            const QJsonObject request = QJsonDocument::fromJson(buffer->left(newline)).object();
            m_received.append(request);
            if (request.value(QStringLiteral("request")).toString() == QStringLiteral("day_curve")) {
                socket->write(QByteArray(65 * 1024 + 1, 'X'));
            } else {
                socket->write(QJsonDocument(statusResponse(QJsonObject{})).toJson(QJsonDocument::Compact) + '\n');
            }
            socket->flush();
        });
    });

    SunReactorClient client(m_socketPath);
    QTRY_VERIFY_WITH_TIMEOUT(client.isConnected(), 2000);
    client.refreshDayCurve();

    QTRY_COMPARE_WITH_TIMEOUT(countRequests(QStringLiteral("day_curve")), 2, 7000);
    QTest::qWait(1200);
    QCOMPARE(countRequests(QStringLiteral("day_curve")), 2);

    client.queryStatus();
    QTRY_VERIFY_WITH_TIMEOUT(client.isConnected(), 3000);
    QVERIFY(countRequests(QStringLiteral("status")) >= 2);
}

void TestSunReactorClient::testLongMonitorIdsRemainAddressable()
{
    const QString logicalId = QStringLiteral("monitor-") + QString(80, QLatin1Char('x'));
    QJsonObject monitor{{QStringLiteral("logical_id"), logicalId},
                        {QStringLiteral("enabled"), true},
                        {QStringLiteral("last_applied_percent"), 50}};

    connect(m_server, &QLocalServer::newConnection, this, [this, monitor, logicalId]() {
        QLocalSocket *socket = m_server->nextPendingConnection();
        auto buffer = std::make_shared<QByteArray>();
        connect(socket, &QLocalSocket::readyRead, socket, [this, socket, buffer, monitor, logicalId]() {
            buffer->append(socket->readAll());
            const int newline = buffer->indexOf('\n');
            if (newline < 0) {
                return;
            }
            const QJsonObject request = QJsonDocument::fromJson(buffer->left(newline)).object();
            m_received.append(request);
            const QString name = request.value(QStringLiteral("request")).toString();
            if (name == QStringLiteral("day_curve")) {
                const QJsonObject curve{{QStringLiteral("monitors"),
                                         QJsonArray{QJsonObject{{QStringLiteral("monitor_id"), logicalId}}}}};
                const QJsonObject response = envelope(QStringLiteral("day_curve"),
                                                       {{QStringLiteral("day_curve"), curve}});
                socket->write(QJsonDocument(response).toJson(QJsonDocument::Compact) + '\n');
            } else if (name == QStringLiteral("status")) {
                socket->write(QJsonDocument(statusResponse(
                    {{QStringLiteral("monitors"), QJsonArray{monitor}}})).toJson(QJsonDocument::Compact) + '\n');
            } else {
                const QJsonObject response = envelope(QStringLiteral("ack"),
                                                       {{QStringLiteral("message"), QStringLiteral("ok")}});
                socket->write(QJsonDocument(response).toJson(QJsonDocument::Compact) + '\n');
            }
            socket->flush();
            socket->disconnectFromServer();
        });
    });

    SunReactorClient client(m_socketPath);
    QTRY_VERIFY_WITH_TIMEOUT(client.isConnected(), 2000);
    const QVariantList monitors = client.monitors();
    QCOMPARE(monitors.size(), 1);
    QCOMPARE(monitors.first().toMap().value(QStringLiteral("logicalId")).toString(), logicalId);

    client.setMonitorOverride(monitors.first().toMap().value(QStringLiteral("logicalId")).toString(), 42, 30);
    QTRY_COMPARE_WITH_TIMEOUT(countRequests(QStringLiteral("set_override")), 1, 2000);
    for (const QJsonObject &request : std::as_const(m_received)) {
        if (request.value(QStringLiteral("request")).toString() == QStringLiteral("set_override")) {
            QCOMPARE(request.value(QStringLiteral("monitor_id")).toString(), logicalId);
            break;
        }
    }

    QSignalSpy errorSpy(&client, &SunReactorClient::errorOccurred);
    const QString malformedId(1025, QLatin1Char('m'));
    client.setMonitorOverride(malformedId, 42, 30);
    QTRY_COMPARE_WITH_TIMEOUT(errorSpy.count(), 1, 500);
    QCOMPARE(countRequests(QStringLiteral("set_override")), 1);

    client.refreshDayCurve();
    QTRY_COMPARE_WITH_TIMEOUT(countRequests(QStringLiteral("day_curve")), 1, 2000);
    QCOMPARE(client.dayCurve().value(QStringLiteral("monitors")).toList().first().toMap()
                 .value(QStringLiteral("monitorId"))
                 .toString(),
             logicalId);
}

void TestSunReactorClient::testErrorResponseMarksConnected()
{
    connect(m_server, &QLocalServer::newConnection, this, [this]() {
        QLocalSocket *socket = m_server->nextPendingConnection();
        connect(socket, &QLocalSocket::readyRead, socket, [socket]() {
            if (!socket->readAll().contains('\n')) {
                return;
            }
            const QJsonObject response = TestSunReactorClient::errorResponse(
                QStringLiteral("invalid_request"), QStringLiteral("unsupported request"));
            socket->write(QJsonDocument(response).toJson(QJsonDocument::Compact) + '\n');
            socket->flush();
        });
    });

    SunReactorClient client(m_socketPath);
    QTRY_VERIFY_WITH_TIMEOUT(client.isConnected(), 2000);
    QVERIFY(client.lastError().contains(QStringLiteral("unsupported request")));
}

void TestSunReactorClient::testIdenticalStatusOnlyEmitsMonitorsOnce()
{
    QJsonObject monitor{{QStringLiteral("logical_id"), QStringLiteral("desk")},
                        {QStringLiteral("enabled"), true},
                        {QStringLiteral("last_applied_percent"), 50}};
    connect(m_server, &QLocalServer::newConnection, this, [this, monitor]() {
        QLocalSocket *socket = m_server->nextPendingConnection();
        connect(socket, &QLocalSocket::readyRead, socket, [socket, monitor]() {
            if (!socket->readAll().contains('\n')) {
                return;
            }
            socket->write(QJsonDocument(statusResponse(
                {{QStringLiteral("monitors"), QJsonArray{monitor}}})).toJson(QJsonDocument::Compact) + '\n');
            socket->flush();
        });
    });

    SunReactorClient client(m_socketPath);
    QSignalSpy monitorsSpy(&client, &SunReactorClient::monitorsChanged);
    QTRY_COMPARE_WITH_TIMEOUT(monitorsSpy.count(), 1, 2000);
    client.queryStatus();
    QTest::qWait(250);
    QCOMPARE(monitorsSpy.count(), 1);
}

void TestSunReactorClient::testCommandSequencing()
{
    int requestCounter = 0;

    connect(m_server, &QLocalServer::newConnection, this, [this, &requestCounter]() {
        QLocalSocket *socket = m_server->nextPendingConnection();
        connect(socket, &QLocalSocket::readyRead, socket, [socket, &requestCounter]() {
            const QByteArray data = socket->readAll();
            if (!data.contains('\n')) {
                return;
            }

            ++requestCounter;
            const QString name = QJsonDocument::fromJson(data)
                                     .object()
                                     .value(QStringLiteral("request"))
                                     .toString();

            if (name == QStringLiteral("suspend")) {
                QJsonObject ack;
                ack[QStringLiteral("version")] = static_cast<int>(SunReactor::PROTOCOL_VERSION);
                ack[QStringLiteral("response")] = QStringLiteral("ack");
                ack[QStringLiteral("message")] = QStringLiteral("suspended");
                socket->write(QJsonDocument(ack).toJson(QJsonDocument::Compact) + '\n');
            } else {
                QJsonObject status;
                status[QStringLiteral("suspended")] = true;
                socket->write(QJsonDocument(statusResponse(status)).toJson(QJsonDocument::Compact) + '\n');
            }

            socket->flush();
            socket->disconnectFromServer();
        });
    });

    SunReactorClient client(m_socketPath);
    QTRY_VERIFY_WITH_TIMEOUT(client.isConnected(), 2000);

    // An accepted command must be followed by a fresh read of the real state.
    client.suspend(30);

    QTRY_COMPARE_WITH_TIMEOUT(client.mode(), SunReactorClient::Paused, 3000);
    QVERIFY(requestCounter >= 2);
}

void TestSunReactorClient::testRequestTimeout()
{
    connect(m_server, &QLocalServer::newConnection, this, [this]() {
        QLocalSocket *socket = m_server->nextPendingConnection();
        connect(socket, &QLocalSocket::readyRead, socket, [socket]() {
            socket->readAll();
            // Accepts the request and then says nothing at all.
        });
    });

    SunReactorClient client(m_socketPath);
    QSignalSpy errorSpy(&client, &SunReactorClient::errorOccurred);

    QVERIFY(errorSpy.wait(4000));
    QVERIFY(!client.isConnected());
    QCOMPARE(client.mode(), SunReactorClient::Offline);
    QVERIFY(client.lastError().contains(QStringLiteral("timed out")));
}

// Stands in for the daemon's front desk: commands are refused as busy while
// `refusals` lasts, status is still answered.
void TestSunReactorClient::serveBusy(int *refusals)
{
    connect(m_server, &QLocalServer::newConnection, this, [this, refusals]() {
        QLocalSocket *socket = m_server->nextPendingConnection();
        connect(socket, &QLocalSocket::readyRead, socket, [this, socket, refusals]() {
            const QByteArray line = socket->readLine();
            const QJsonObject request = QJsonDocument::fromJson(line).object();
            m_received.append(request);
            QJsonObject response = envelope(QStringLiteral("ack"), {{QStringLiteral("message"), QStringLiteral("ok")}});
            const QString name = request.value(QStringLiteral("request")).toString();
            if (name == QLatin1String("status")) {
                response = statusResponse(QJsonObject{});
            } else if (!name.startsWith(QLatin1String("set_"))) {
                response = errorResponse(QStringLiteral("invalid_request"), QStringLiteral("not here"));
            } else if (*refusals != 0) {
                --*refusals;
                response = errorResponse(QStringLiteral("busy"), QStringLiteral("waiting for a display"));
            }
            socket->write(QJsonDocument(response).toJson(QJsonDocument::Compact) + '\n');
            socket->disconnectFromServer();
        });
    });
}

void TestSunReactorClient::testRefusedAsBusyIsSentAgain()
{
    int refusals = 2;
    serveBusy(&refusals);
    SunReactorClient client(m_socketPath);
    client.m_busyRetryTimer->setInterval(10);
    QTRY_VERIFY(client.isConnected() && !client.isBusy());

    QSignalSpy errorSpy(&client, &SunReactorClient::errorOccurred);
    QSignalSpy retrySpy(&client, &SunReactorClient::retryingChanged);
    client.setMonitorOverride(QStringLiteral("DP-1"), 40, 30);

    const auto sent = [this]() {
        QList<int> values;
        for (const QJsonObject &request : std::as_const(m_received)) {
            if (request.value(QStringLiteral("request")).toString() == QLatin1String("set_override")) {
                values.append(request.value(QStringLiteral("percent")).toInt());
            }
        }
        return values;
    };
    // Waiting, then delivered: two changes, however fast they come.
    QTRY_COMPARE(retrySpy.count(), 2);
    QVERIFY(!client.retrying());
    QCOMPARE(sent(), (QList<int>{40, 40, 40}));
    QCOMPARE(errorSpy.count(), 0);

    // A newer value replaces the one still waiting.
    m_received.clear();
    refusals = 1;
    client.m_busyRetryTimer->setInterval(60000);
    client.setMonitorOverride(QStringLiteral("DP-1"), 50, 30);
    QTRY_VERIFY(client.retrying());
    client.setMonitorOverride(QStringLiteral("DP-1"), 60, 30);
    QTRY_COMPARE(sent(), (QList<int>{50, 60}));
    QVERIFY(!client.retrying());
    QCOMPARE(errorSpy.count(), 0);
}

void TestSunReactorClient::testStaysBusyGivesUpAndSaysSo()
{
    int refusals = -1;
    serveBusy(&refusals);
    SunReactorClient client(m_socketPath);
    client.m_busyRetryTimer->setInterval(10);
    client.m_busyRetryWindowMs = 100;
    QTRY_VERIFY(client.isConnected() && !client.isBusy());

    QSignalSpy errorSpy(&client, &SunReactorClient::errorOccurred);
    client.setMonitorLimits(QStringLiteral("DP-1"), 20, 80);
    QTRY_COMPARE(errorSpy.count(), 1);
    QCOMPARE(client.lastErrorCode(), QStringLiteral("gave_up"));
    QVERIFY(!client.retrying());
    QVERIFY(client.isConnected());
}

void TestSunReactorClient::testBusyDaemonBurstKeepsConnectionAndState()
{
    // Models the real daemon: it is single threaded and, after acknowledging a
    // forced apply (resume, clear_override), is busy past the base request
    // timeout before it answers anything else.
    QHash<QString, int> counts;
    int peerClosedBeforeAck = 0;
    connect(m_server, &QLocalServer::newConnection, this, [this, &counts, &peerClosedBeforeAck]() {
        QLocalSocket *socket = m_server->nextPendingConnection();
        auto buffer = std::make_shared<QByteArray>();
        auto answered = std::make_shared<bool>(false);
        connect(socket, &QLocalSocket::disconnected, socket, [&peerClosedBeforeAck, answered]() {
            if (!*answered) {
                ++peerClosedBeforeAck;
            }
        });
        connect(socket, &QLocalSocket::readyRead, socket, [this, socket, buffer, answered, &counts]() {
            buffer->append(socket->readAll());
            if (!buffer->contains('\n')) {
                return;
            }
            const QJsonObject request = QJsonDocument::fromJson(buffer->left(buffer->indexOf('\n'))).object();
            buffer->clear();
            m_received.append(request);
            const QString name = request.value(QStringLiteral("request")).toString();
            counts[name] += 1;

            const auto answer = [socket, answered, name]() {
                if (socket->state() != QLocalSocket::ConnectedState) {
                    return;
                }
                QJsonObject statusObj;
                QJsonObject monitor;
                monitor[QStringLiteral("logical_id")] = QStringLiteral("DP-1");
                monitor[QStringLiteral("enabled")] = true;
                statusObj[QStringLiteral("monitors")] = QJsonArray{monitor};
                const QJsonObject response = name == QStringLiteral("status")
                    ? statusResponse(statusObj)
                    : envelope(QStringLiteral("ack"), {{QStringLiteral("message"), QStringLiteral("ok")}});
                *answered = true;
                socket->write(QJsonDocument(response).toJson(QJsonDocument::Compact) + '\n');
                socket->flush();
                socket->disconnectFromServer();
            };
            if (name == QStringLiteral("resume") || name == QStringLiteral("clear_override")) {
                QTimer::singleShot(3600, socket, answer);
            } else {
                answer();
            }
        });
    });

    SunReactorClient client(m_socketPath);
    QTRY_VERIFY_WITH_TIMEOUT(client.isConnected() && client.monitors().size() == 1, 3000);

    QSignalSpy connectionSpy(&client, &SunReactorClient::connectionChanged);
    QSignalSpy monitorsSpy(&client, &SunReactorClient::monitorsChanged);
    QSignalSpy errorSpy(&client, &SunReactorClient::errorOccurred);

    client.resume();
    client.clearGlobalOverride();
    client.setMonitorOverride(QStringLiteral("DP-1"), 40, 30);
    client.setMonitorLimits(QStringLiteral("DP-1"), 20, 80);

    QTRY_VERIFY_WITH_TIMEOUT(counts.value(QStringLiteral("set_monitor_limits")) >= 1 && !client.isBusy(), 20000);
    QTest::qWait(300);

    QCOMPARE(counts.value(QStringLiteral("resume")), 1);
    QCOMPARE(counts.value(QStringLiteral("clear_override")), 1);
    QCOMPARE(counts.value(QStringLiteral("set_override")), 1);
    QCOMPARE(counts.value(QStringLiteral("set_monitor_limits")), 1);
    QCOMPARE(peerClosedBeforeAck, 0);
    QCOMPARE(connectionSpy.count(), 0);
    QCOMPARE(errorSpy.count(), 0);
    QVERIFY(client.isConnected());
    QCOMPARE(client.monitors().size(), 1);
    Q_UNUSED(monitorsSpy);
}

void TestSunReactorClient::testThemeHotSwapping()
{
    QJsonObject currentTheme;
    currentTheme[QStringLiteral("name")] = QStringLiteral("nothing");
    currentTheme[QStringLiteral("accent")] = QStringLiteral("#FFFFFF");
    currentTheme[QStringLiteral("secondary_accent")] = QStringLiteral("#E50914");
    currentTheme[QStringLiteral("bg")] = QStringLiteral("#121216");
    currentTheme[QStringLiteral("fg")] = QStringLiteral("#FFFFFF");
    currentTheme[QStringLiteral("text_muted")] = QStringLiteral("#888888");

    connect(m_server, &QLocalServer::newConnection, this, [this, &currentTheme]() {
        QLocalSocket *socket = m_server->nextPendingConnection();
        if (!socket) return;
        connect(socket, &QLocalSocket::readyRead, socket, [socket, &currentTheme]() {
            if (!socket->readAll().contains('\n')) {
                return;
            }
            QJsonObject status;
            status[QStringLiteral("theme")] = currentTheme;
            socket->write(QJsonDocument(statusResponse(status)).toJson(QJsonDocument::Compact) + '\n');
            socket->flush();
            socket->disconnectFromServer();
        });
    });

    SunReactorClient client(m_socketPath);
    QSignalSpy statusSpy(&client, &SunReactorClient::statusChanged);

    QVERIFY(statusSpy.wait(2000));
    QCOMPARE(client.themeName(), QStringLiteral("nothing"));
    QCOMPARE(client.themeAccent(), QStringLiteral("#FFFFFF"));
    QCOMPARE(client.themeSecondaryAccent(), QStringLiteral("#E50914"));

    // Hot-swap to Handheld
    statusSpy.clear();
    currentTheme[QStringLiteral("name")] = QStringLiteral("handheld");
    currentTheme[QStringLiteral("accent")] = QStringLiteral("#8B1D42");
    client.queryStatus();
    QVERIFY(statusSpy.wait(2000));
    QCOMPARE(client.themeName(), QStringLiteral("handheld"));
    QCOMPARE(client.themeAccent(), QStringLiteral("#8B1D42"));

    // Hot-swap to Amiga
    statusSpy.clear();
    currentTheme[QStringLiteral("name")] = QStringLiteral("amiga");
    currentTheme[QStringLiteral("accent")] = QStringLiteral("#FF8800");
    client.queryStatus();
    QVERIFY(statusSpy.wait(2000));
    QCOMPARE(client.themeName(), QStringLiteral("amiga"));
    QCOMPARE(client.themeAccent(), QStringLiteral("#FF8800"));

    // Hot-swap to Braun
    statusSpy.clear();
    currentTheme[QStringLiteral("name")] = QStringLiteral("braun");
    currentTheme[QStringLiteral("accent")] = QStringLiteral("#FF5500");
    client.queryStatus();
    QVERIFY(statusSpy.wait(2000));
    QCOMPARE(client.themeName(), QStringLiteral("braun"));
    QCOMPARE(client.themeAccent(), QStringLiteral("#FF5500"));

    // Hot-swap to VFD
    statusSpy.clear();
    currentTheme[QStringLiteral("name")] = QStringLiteral("vfd_hifi");
    currentTheme[QStringLiteral("accent")] = QStringLiteral("#00F0A8");
    client.queryStatus();
    QVERIFY(statusSpy.wait(2000));
    QCOMPARE(client.themeName(), QStringLiteral("vfd_hifi"));
    QCOMPARE(client.themeAccent(), QStringLiteral("#00F0A8"));

    // Hot-swap to Nixie
    statusSpy.clear();
    currentTheme[QStringLiteral("name")] = QStringLiteral("nixie");
    currentTheme[QStringLiteral("accent")] = QStringLiteral("#FF7A18");
    client.queryStatus();
    QVERIFY(statusSpy.wait(2000));
    QCOMPARE(client.themeName(), QStringLiteral("nixie"));
    QCOMPARE(client.themeAccent(), QStringLiteral("#FF7A18"));

    // Hot-swap to ThinkPad
    statusSpy.clear();
    currentTheme[QStringLiteral("name")] = QStringLiteral("thinkpad");
    currentTheme[QStringLiteral("accent")] = QStringLiteral("#DA291C");
    client.queryStatus();
    QVERIFY(statusSpy.wait(2000));
    QCOMPARE(client.themeName(), QStringLiteral("thinkpad"));
    QCOMPARE(client.themeAccent(), QStringLiteral("#DA291C"));

    // Hot-swap to Unix Workstation
    statusSpy.clear();
    currentTheme[QStringLiteral("name")] = QStringLiteral("unix_workstation");
    currentTheme[QStringLiteral("accent")] = QStringLiteral("#4580A0");
    client.queryStatus();
    QVERIFY(statusSpy.wait(2000));
    QCOMPARE(client.themeName(), QStringLiteral("unix_workstation"));
    QCOMPARE(client.themeAccent(), QStringLiteral("#4580A0"));

    // Hot-swap to Commodore 64
    statusSpy.clear();
    currentTheme[QStringLiteral("name")] = QStringLiteral("commodore64");
    currentTheme[QStringLiteral("accent")] = QStringLiteral("#8870E6");
    client.queryStatus();
    QVERIFY(statusSpy.wait(2000));
    QCOMPARE(client.themeName(), QStringLiteral("commodore64"));
    QCOMPARE(client.themeAccent(), QStringLiteral("#8870E6"));

    // Hot-swap to Modern
    statusSpy.clear();
    currentTheme[QStringLiteral("name")] = QStringLiteral("modern");
    currentTheme[QStringLiteral("accent")] = QStringLiteral("");
    client.queryStatus();
    QVERIFY(statusSpy.wait(2000));
    QCOMPARE(client.themeName(), QStringLiteral("modern"));
    QCOMPARE(client.themeAccent(), QStringLiteral(""));
}


// --- theme registry, day curve, old daemons --------------------------------

void TestSunReactorClient::serveWith(Handler handler)
{
    connect(m_server, &QLocalServer::newConnection, this, [this, handler]() {
        QLocalSocket *socket = m_server->nextPendingConnection();
        if (!socket) {
            return;
        }
        auto buffer = std::make_shared<QByteArray>();
        connect(socket, &QLocalSocket::readyRead, socket, [this, socket, handler, buffer]() {
            buffer->append(socket->readAll());
            if (!buffer->contains('\n')) {
                return;
            }
            const QJsonObject request = QJsonDocument::fromJson(buffer->left(buffer->indexOf('\n'))).object();
            m_received.append(request);
            socket->write(QJsonDocument(handler(request)).toJson(QJsonDocument::Compact) + '\n');
            socket->flush();
            socket->disconnectFromServer();
        });
    });
}

void TestSunReactorClient::serveWithDelay(Handler handler, const QString &delayedRequest, int delayMs)
{
    connect(m_server, &QLocalServer::newConnection, this, [this, handler, delayedRequest, delayMs]() {
        QLocalSocket *socket = m_server->nextPendingConnection();
        if (!socket) {
            return;
        }
        auto buffer = std::make_shared<QByteArray>();
        connect(socket, &QLocalSocket::readyRead, socket, [this, socket, handler, delayedRequest, delayMs, buffer]() {
            buffer->append(socket->readAll());
            if (!buffer->contains('\n')) {
                return;
            }
            const QJsonObject request = QJsonDocument::fromJson(buffer->left(buffer->indexOf('\n'))).object();
            m_received.append(request);
            const QByteArray reply = QJsonDocument(handler(request)).toJson(QJsonDocument::Compact) + '\n';
            const bool slow = request.value(QStringLiteral("request")).toString() == delayedRequest;
            QTimer::singleShot(slow ? delayMs : 0, socket, [socket, reply]() {
                socket->write(reply);
                socket->flush();
                socket->disconnectFromServer();
            });
        });
    });
}

int TestSunReactorClient::countRequests(const QString &name) const
{
    int n = 0;
    for (const QJsonObject &request : m_received) {
        if (request.value(QStringLiteral("request")).toString() == name) {
            ++n;
        }
    }
    return n;
}

QJsonObject TestSunReactorClient::envelope(const QString &kind, const QJsonObject &fields)
{
    QJsonObject response = fields;
    response[QStringLiteral("version")] = static_cast<int>(SunReactor::PROTOCOL_VERSION);
    response[QStringLiteral("response")] = kind;
    return response;
}

QJsonObject TestSunReactorClient::errorResponse(const QString &code, const QString &message)
{
    return envelope(QStringLiteral("error"),
                    {{QStringLiteral("code"), code}, {QStringLiteral("message"), message}});
}

QJsonObject TestSunReactorClient::fullTheme(const QString &id)
{
    QJsonObject palette{
        {QStringLiteral("bg"), QStringLiteral("#2E3440")},
        {QStringLiteral("fg"), QStringLiteral("#d8dee9")},
        {QStringLiteral("accent"), QStringLiteral("#88c0d0")},
        {QStringLiteral("secondary_accent"), QStringLiteral("#81a1c1")},
        {QStringLiteral("border_active"), QStringLiteral("#88c0d0")},
        {QStringLiteral("border_inactive"), QStringLiteral("#647387")},
        {QStringLiteral("text_muted"), QStringLiteral("#8fbcbb")},
        {QStringLiteral("success"), QStringLiteral("#a3be8c")},
        {QStringLiteral("warning"), QStringLiteral("#ebcb8b")},
        {QStringLiteral("error"), QStringLiteral("#bf616a")},
    };
    QJsonObject widget{
        {QStringLiteral("renderer"), QStringLiteral("terminal")},
        {QStringLiteral("density"), QStringLiteral("comfortable")},
        {QStringLiteral("modules"), QJsonArray{QStringLiteral("displays"), QStringLiteral("curve"),
                                               QStringLiteral("bogus"), QStringLiteral("displays")}},
    };
    return {
        {QStringLiteral("name"), id == QStringLiteral("nord") ? QStringLiteral("Nord") : id},
        {QStringLiteral("accent"), QStringLiteral("#88c0d0")},
        {QStringLiteral("secondary_accent"), QStringLiteral("#81a1c1")},
        {QStringLiteral("bg"), QStringLiteral("#2e3440")},
        {QStringLiteral("fg"), QStringLiteral("#d8dee9")},
        {QStringLiteral("text_muted"), QStringLiteral("#8fbcbb")},
        {QStringLiteral("id"), id},
        {QStringLiteral("family"), QStringLiteral("terminal")},
        {QStringLiteral("glyph_style"), QStringLiteral("rounded")},
        {QStringLiteral("palette"), palette},
        {QStringLiteral("widget"), widget},
    };
}

QJsonObject TestSunReactorClient::dayCurveBody()
{
    QJsonArray samples{
        QJsonObject{{QStringLiteral("t"), 1773961200}, {QStringLiteral("pct"), 3}, {QStringLiteral("pct_no_weather"), 3}},
        QJsonObject{{QStringLiteral("t"), 1773961800}, {QStringLiteral("pct"), 140}}, // clamped, no-weather = pct
        QJsonObject{{QStringLiteral("t"), 1773961800}, {QStringLiteral("pct"), 9}},   // not moving forward: dropped
        QJsonObject{{QStringLiteral("t"), 1773962400}, {QStringLiteral("pct"), QJsonValue::Null}}, // no value: dropped
        QJsonObject{{QStringLiteral("t"), 1773963000}, {QStringLiteral("pct"), 30}, {QStringLiteral("pct_no_weather"), 34}},
    };
    QJsonObject monitor{
        {QStringLiteral("monitor_id"), QStringLiteral("mi-monitor")},
        {QStringLiteral("min_pct"), 1},
        {QStringLiteral("max_pct"), 50},
        {QStringLiteral("samples"), samples},
        {QStringLiteral("milestones"), QJsonArray{QJsonObject{{QStringLiteral("id"), QStringLiteral("rise_50")},
                                                               {QStringLiteral("label"), QStringLiteral("Rise 50%")},
                                                               {QStringLiteral("t"), 1773963000},
                                                               {QStringLiteral("pct"), 34}}}},
    };
    QJsonObject sun{
        {QStringLiteral("dawn"), 1773958000},
        {QStringLiteral("sunrise"), 1773960000},
        {QStringLiteral("solar_noon"), 1773980000},
        {QStringLiteral("sunset"), 1774000000},
        {QStringLiteral("dusk"), QJsonValue::Null}, // polar edge: structured, not invented
    };
    return {
        {QStringLiteral("date"), QStringLiteral("2026-03-20")},
        {QStringLiteral("step_minutes"), 10},
        {QStringLiteral("generated_at_epoch_s"), 1773998400},
        {QStringLiteral("weather_multiplier"), 0.88},
        {QStringLiteral("sun"), sun},
        {QStringLiteral("monitors"), QJsonArray{monitor, QJsonObject{{QStringLiteral("min_pct"), 3}}}},
    };
}

void TestSunReactorClient::testNewThemeIsNormalized()
{
    QJsonObject status;
    status[QStringLiteral("now_epoch_s")] = 1773998400;
    status[QStringLiteral("theme")] = fullTheme(QStringLiteral("nord"));
    serveStatus(status);

    SunReactorClient client(m_socketPath);
    QSignalSpy themeSpy(&client, &SunReactorClient::themeChanged);
    QVERIFY(themeSpy.wait(2000));

    const QVariantMap theme = client.theme();
    QCOMPARE(theme.value(QStringLiteral("id")).toString(), QStringLiteral("nord"));
    QCOMPARE(theme.value(QStringLiteral("family")).toString(), QStringLiteral("terminal"));
    QCOMPARE(theme.value(QStringLiteral("legacy")).toBool(), false);
    const QVariantMap palette = theme.value(QStringLiteral("palette")).toMap();
    // Colours are lower-cased; keys are camelCase for QML.
    QCOMPARE(palette.value(QStringLiteral("bg")).toString(), QStringLiteral("#2e3440"));
    QCOMPARE(palette.value(QStringLiteral("secondaryAccent")).toString(), QStringLiteral("#81a1c1"));
    QCOMPARE(palette.value(QStringLiteral("borderInactive")).toString(), QStringLiteral("#647387"));
    // Text tokens are moved toward fg until they read at 4.5:1 (#bf616a does not).
    QCOMPARE(palette.value(QStringLiteral("error")).toString(), QStringLiteral("#c88d96"));

    const QVariantMap widget = theme.value(QStringLiteral("widget")).toMap();
    QCOMPARE(widget.value(QStringLiteral("renderer")).toString(), QStringLiteral("terminal"));
    QCOMPARE(widget.value(QStringLiteral("density")).toString(), QStringLiteral("comfortable"));
    // Omitted keys come from the terminal family defaults.
    QCOMPARE(widget.value(QStringLiteral("font")).toString(), QStringLiteral("mono"));
    QCOMPARE(widget.value(QStringLiteral("radius")).toInt(), 0);
    QCOMPARE(widget.value(QStringLiteral("dither")).toString(), QStringLiteral("none"));
    QVERIFY(widget.value(QStringLiteral("shades")).toList().isEmpty());
    // Unknown and duplicate module ids are dropped, order is kept.
    QCOMPARE(widget.value(QStringLiteral("modules")).toStringList(),
             (QStringList{QStringLiteral("displays"), QStringLiteral("curve")}));
    QCOMPARE(client.themeRegistry(), SunReactorClient::CapabilitySupported);

    // The same status again must not re-announce the theme.
    themeSpy.clear();
    client.queryStatus();
    QSignalSpy statusSpy(&client, &SunReactorClient::statusChanged);
    QTest::qWait(250);
    QCOMPARE(statusSpy.count(), 0);
    QCOMPARE(themeSpy.count(), 0);
}

void TestSunReactorClient::testMalformedThemeFallsBackToDefaults()
{
    using namespace SunReactor::ThemeData;
    QJsonObject theme = fullTheme(QStringLiteral("odd"));
    theme[QStringLiteral("family")] = QStringLiteral("pixel");
    theme[QStringLiteral("widget")] = QJsonObject{
        {QStringLiteral("renderer"), QStringLiteral("hologram")},
        {QStringLiteral("radius"), 99},
        {QStringLiteral("pixel_scale"), 9},
        {QStringLiteral("glow"), 3.0},
        {QStringLiteral("shades"), QJsonArray{QStringLiteral("#000000"), QStringLiteral("red")}},
        {QStringLiteral("modules"), QJsonArray{QStringLiteral("nope")}},
    };
    const QVariantMap out = normalizeTheme(theme);
    const QVariantMap widget = out.value(QStringLiteral("widget")).toMap();
    QCOMPARE(widget.value(QStringLiteral("renderer")).toString(), QStringLiteral("pixel"));
    QCOMPARE(widget.value(QStringLiteral("font")).toString(), QStringLiteral("bitmap8"));
    QCOMPARE(widget.value(QStringLiteral("radius")).toInt(), 24);
    QCOMPARE(widget.value(QStringLiteral("pixelScale")).toInt(), 0);
    QCOMPARE(widget.value(QStringLiteral("glow")).toDouble(), 1.0);
    // One bad colour voids the whole ramp: QML derives shades from the palette.
    QVERIFY(widget.value(QStringLiteral("shades")).toList().isEmpty());
    QCOMPARE(widget.value(QStringLiteral("modules")).toStringList(), moduleIds());

    // A ramp is passed on whole at the daemon's limits, 2..16 colours.
    for (const int count : {1, 2, 16, 17}) {
        QJsonArray ramp;
        for (int i = 0; i < count; ++i) {
            ramp.append(QStringLiteral("#000000"));
        }
        theme[QStringLiteral("widget")] = QJsonObject{{QStringLiteral("shades"), ramp}};
        const QVariantMap got = normalizeTheme(theme).value(QStringLiteral("widget")).toMap();
        QCOMPARE(got.value(QStringLiteral("shades")).toList().size(), count >= 2 && count <= 16 ? count : 0);
    }

    // Without a background or foreground there is no theme at all.
    QJsonObject broken = fullTheme(QStringLiteral("broken"));
    broken.remove(QStringLiteral("bg"));
    QJsonObject palette = broken.value(QStringLiteral("palette")).toObject();
    palette[QStringLiteral("bg")] = QStringLiteral("not a colour");
    broken[QStringLiteral("palette")] = palette;
    QVERIFY(normalizeTheme(broken).isEmpty());
    QVERIFY(normalizeTheme(QJsonObject{}).isEmpty());
}

void TestSunReactorClient::testLegacyThemeUsesExactTableOnly()
{
    using namespace SunReactor::ThemeData;
    const QJsonObject handheld{
        {QStringLiteral("name"), QStringLiteral("Handheld")},
        {QStringLiteral("accent"), QStringLiteral("#8b1d42")},
        {QStringLiteral("secondary_accent"), QStringLiteral("#8bac0f")},
        {QStringLiteral("bg"), QStringLiteral("#141c12")},
        {QStringLiteral("fg"), QStringLiteral("#9bbc0f")},
        {QStringLiteral("text_muted"), QStringLiteral("#567648")},
    };
    const QVariantMap out = normalizeTheme(handheld);
    QCOMPARE(out.value(QStringLiteral("legacy")).toBool(), true);
    QCOMPARE(out.value(QStringLiteral("id")).toString(), QStringLiteral("handheld"));
    QCOMPARE(out.value(QStringLiteral("family")).toString(), QStringLiteral("pixel"));
    QCOMPARE(out.value(QStringLiteral("widget")).toMap().value(QStringLiteral("renderer")).toString(),
             QStringLiteral("pixel"));
    const QVariantMap palette = out.value(QStringLiteral("palette")).toMap();
    QCOMPARE(palette.value(QStringLiteral("borderActive")).toString(), QStringLiteral("#8b1d42"));
    QCOMPARE(palette.value(QStringLiteral("success")).toString(), QStringLiteral("#8bac0f"));

    // Display names fold to registry ids, accents and punctuation included.
    QCOMPARE(legacyLookup(QStringLiteral("Rosé Pine")).value(QStringLiteral("id")).toString(), QStringLiteral("rosepine"));
    QCOMPARE(legacyLookup(QStringLiteral("VFD Hi-Fi")).value(QStringLiteral("id")).toString(), QStringLiteral("vfd_hifi"));
    QCOMPARE(legacyLookup(QStringLiteral("Synthwave '84")).value(QStringLiteral("family")).toString(), QStringLiteral("pixel"));
    QCOMPARE(legacyLookup(QStringLiteral("UNIX Workstation")).value(QStringLiteral("family")).toString(),
             QStringLiteral("instrument"));
    // No substring guessing: the old heuristics turned these into skins.
    QVERIFY(legacyLookup(QStringLiteral("my gameboy theme")).isEmpty());
    QVERIFY(legacyLookup(QStringLiteral("workbench")).isEmpty());
    QJsonObject unknown = handheld;
    unknown[QStringLiteral("name")] = QStringLiteral("Handheld Deluxe");
    QCOMPARE(normalizeTheme(unknown).value(QStringLiteral("family")).toString(), QStringLiteral("instrument"));
}

void TestSunReactorClient::testOldDaemonDegradesWithoutSideEffects()
{
    QJsonObject monitor;
    monitor[QStringLiteral("logical_id")] = QStringLiteral("desk");
    monitor[QStringLiteral("backend")] = QStringLiteral("ddc");
    monitor[QStringLiteral("enabled")] = true;
    monitor[QStringLiteral("last_applied_percent")] = 40;

    QJsonObject status;
    status[QStringLiteral("now_epoch_s")] = 1773998400;
    status[QStringLiteral("manual_override_active")] = true;
    status[QStringLiteral("monitors")] = QJsonArray{monitor};
    status[QStringLiteral("theme")] = QJsonObject{
        {QStringLiteral("name"), QStringLiteral("Dracula")},
        {QStringLiteral("accent"), QStringLiteral("#ff79c6")},
        {QStringLiteral("secondary_accent"), QStringLiteral("#bd93f9")},
        {QStringLiteral("bg"), QStringLiteral("#282a36")},
        {QStringLiteral("fg"), QStringLiteral("#f8f8f2")},
        {QStringLiteral("text_muted"), QStringLiteral("#bfbfbf")},
    };

    serveWith([status](const QJsonObject &request) {
        const QString name = request.value(QStringLiteral("request")).toString();
        if (name == QStringLiteral("status")) {
            return statusResponse(status);
        }
        // What serde says about a variant it has never heard of.
        return errorResponse(QStringLiteral("invalid_request"),
                             QStringLiteral("failed to decode IPC request: unknown variant `%1`").arg(name));
    });

    SunReactorClient client(m_socketPath);
    QSignalSpy errorSpy(&client, &SunReactorClient::errorOccurred);
    QSignalSpy failedSpy(&client, &SunReactorClient::themeFetchFailed);
    client.setPinnedThemeId(QStringLiteral("nord"));

    QTRY_COMPARE_WITH_TIMEOUT(client.dayCurveSupport(), SunReactorClient::CapabilityUnsupported, 3000);
    QVERIFY(client.isConnected());
    QCOMPARE(client.themeRegistry(), SunReactorClient::CapabilityUnsupported);
    QCOMPARE(client.pinnedThemeError(), QStringLiteral("unsupported"));
    QVERIFY(client.pinnedTheme().isEmpty());
    QVERIFY(client.dayCurve().isEmpty());

    // The followed theme still comes from the legacy fields.
    QCOMPARE(client.theme().value(QStringLiteral("family")).toString(), QStringLiteral("terminal"));
    QCOMPARE(client.theme().value(QStringLiteral("legacy")).toBool(), true);

    // Nothing else moved: still connected, same mode, same monitors, and the
    // rejections are not reported as errors.
    QCOMPARE(client.mode(), SunReactorClient::Manual);
    QCOMPARE(client.monitors().size(), 1);
    QCOMPARE(client.monitors().at(0).toMap().value(QStringLiteral("percent")).toInt(), 40);
    QCOMPARE(errorSpy.count(), 0);

    // Once known, the client stops asking: more polls, popup opening, a
    // theme list request and a fetch do not reach the daemon.
    const int curveRequests = countRequests(QStringLiteral("day_curve"));
    QCOMPARE(curveRequests, 1);
    // The pin was probed at most once (before the first status said "legacy").
    const int themeRequests = countRequests(QStringLiteral("get_theme"));
    QVERIFY(themeRequests <= 1);
    client.refreshThemeList();
    client.fetchTheme(QStringLiteral("braun"));
    QCOMPARE(failedSpy.count() >= 1, true);
    QCOMPARE(failedSpy.last().at(1).toString(), QStringLiteral("unsupported"));
    client.setPopupOpen(true);
    client.queryStatus();
    QTest::qWait(600);
    QCOMPARE(countRequests(QStringLiteral("day_curve")), curveRequests);
    QCOMPARE(countRequests(QStringLiteral("list_themes")), 0);
    QCOMPARE(countRequests(QStringLiteral("get_theme")), themeRequests);
    QVERIFY(client.isConnected());
}

void TestSunReactorClient::testDayCurveParsedAndNotPolled()
{
    QJsonObject status;
    status[QStringLiteral("now_epoch_s")] = 1773998400;
    serveWith([status](const QJsonObject &request) {
        if (request.value(QStringLiteral("request")).toString() == QStringLiteral("day_curve")) {
            return envelope(QStringLiteral("day_curve"), {{QStringLiteral("day_curve"), dayCurveBody()}});
        }
        return statusResponse(status);
    });

    SunReactorClient client(m_socketPath);
    QSignalSpy curveSpy(&client, &SunReactorClient::dayCurveChanged);
    QVERIFY(curveSpy.wait(3000));
    QCOMPARE(client.dayCurveSupport(), SunReactorClient::CapabilitySupported);

    const QVariantMap curve = client.dayCurve();
    QCOMPARE(curve.value(QStringLiteral("date")).toString(), QStringLiteral("2026-03-20"));
    QCOMPARE(curve.value(QStringLiteral("stepMinutes")).toInt(), 10);
    QCOMPARE(curve.value(QStringLiteral("weatherMultiplier")).toDouble(), 0.88);
    const QVariantMap sun = curve.value(QStringLiteral("sun")).toMap();
    QCOMPARE(sun.value(QStringLiteral("solarNoon")).toLongLong(), 1773980000);
    QCOMPARE(sun.value(QStringLiteral("dusk")).toLongLong(), 0); // null stays unknown

    // The monitor without an id is dropped; bad samples are skipped.
    const QVariantList monitors = curve.value(QStringLiteral("monitors")).toList();
    QCOMPARE(monitors.size(), 1);
    const QVariantMap first = monitors.at(0).toMap();
    QCOMPARE(first.value(QStringLiteral("monitorId")).toString(), QStringLiteral("mi-monitor"));
    QCOMPARE(first.value(QStringLiteral("maxPct")).toInt(), 50);
    const QVariantList samples = first.value(QStringLiteral("samples")).toList();
    QCOMPARE(samples.size(), 3);
    QCOMPARE(samples.at(1).toMap().value(QStringLiteral("pct")).toInt(), 100);
    QCOMPARE(samples.at(1).toMap().value(QStringLiteral("pctNoWeather")).toInt(), 100);
    QCOMPARE(samples.at(2).toMap().value(QStringLiteral("pctNoWeather")).toInt(), 34);
    QCOMPARE(first.value(QStringLiteral("milestones")).toList().size(), 1);
    QCOMPARE(first.value(QStringLiteral("milestones")).toList().at(0).toMap().value(QStringLiteral("id")).toString(),
             QStringLiteral("rise_50"));

    // Status polls do not re-request the curve...
    for (int i = 0; i < 4; ++i) {
        client.queryStatus();
        QTest::qWait(60);
    }
    QTest::qWait(200);
    QCOMPARE(countRequests(QStringLiteral("day_curve")), 1);
    QVERIFY(countRequests(QStringLiteral("status")) >= 3);

    // ...but opening the popup does.
    client.setPopupOpen(true);
    QTRY_COMPARE_WITH_TIMEOUT(countRequests(QStringLiteral("day_curve")), 2, 2000);
}

void TestSunReactorClient::testDayCurveFollowsLimitChanges()
{
    QJsonObject status;
    status[QStringLiteral("now_epoch_s")] = 1773998400;
    serveWith([status](const QJsonObject &request) {
        const QString name = request.value(QStringLiteral("request")).toString();
        if (name == QStringLiteral("day_curve")) {
            return envelope(QStringLiteral("day_curve"), {{QStringLiteral("day_curve"), dayCurveBody()}});
        }
        if (name == QStringLiteral("status")) {
            return statusResponse(status);
        }
        return envelope(QStringLiteral("ack"), {{QStringLiteral("message"), QStringLiteral("ok")}});
    });

    SunReactorClient client(m_socketPath);
    QTRY_COMPARE_WITH_TIMEOUT(countRequests(QStringLiteral("day_curve")), 1, 3000);
    client.setMonitorLimits(QStringLiteral("mi-monitor"), 5, 45);
    QTRY_COMPARE_WITH_TIMEOUT(countRequests(QStringLiteral("day_curve")), 2, 3000);
    // A plain pause does not move the curve.
    client.suspend(30);
    QTest::qWait(500);
    QCOMPARE(countRequests(QStringLiteral("day_curve")), 2);
}

void TestSunReactorClient::testCloudDimmingRequestIsWellFormedAndClamped()
{
    serveAck();
    SunReactorClient client(m_socketPath);
    QTRY_VERIFY_WITH_TIMEOUT(client.isConnected(), 2000);
    m_received.clear();

    client.setCloudDimming(99);
    QTRY_COMPARE_WITH_TIMEOUT(countRequests(QStringLiteral("set_cloud_dimming")), 1, 2000);
    QJsonObject request;
    for (const QJsonObject &candidate : std::as_const(m_received)) {
        if (candidate.value(QStringLiteral("request")).toString() == QStringLiteral("set_cloud_dimming")) {
            request = candidate;
            break;
        }
    }
    QCOMPARE(request.value(QStringLiteral("request")).toString(), QStringLiteral("set_cloud_dimming"));
    QCOMPARE(request.value(QStringLiteral("percent")).toInt(), 50);
}

void TestSunReactorClient::testCloudDimmingRequestsCoalesce()
{
    connect(m_server, &QLocalServer::newConnection, this, [this]() {
        QLocalSocket *socket = m_server->nextPendingConnection();
        connect(socket, &QLocalSocket::readyRead, socket, [socket]() { socket->readAll(); });
    });

    SunReactorClient client(m_socketPath);
    for (int value = 0; value < 10; ++value) {
        client.setCloudDimming(value * 5);
    }

    int queued = 0;
    int latest = -1;
    for (const SunReactorClient::QueuedRequest &request : std::as_const(client.m_requestQueue)) {
        if (request.object.value(QStringLiteral("request")).toString() == QStringLiteral("set_cloud_dimming")) {
            ++queued;
            latest = request.object.value(QStringLiteral("percent")).toInt();
        }
    }
    QCOMPARE(queued, 1);
    QCOMPARE(latest, 45);
}

void TestSunReactorClient::testCloudDimmingStatusIsParsed()
{
    QJsonObject weather;
    weather[QStringLiteral("enabled")] = true;
    weather[QStringLiteral("cloud_dimming_percent")] = 37;
    weather[QStringLiteral("cloud_cover_percent")] = 40;
    QJsonObject status;
    status[QStringLiteral("weather")] = weather;
    serveStatus(status);

    SunReactorClient client(m_socketPath);
    QTRY_VERIFY_WITH_TIMEOUT(client.isConnected(), 2000);
    QCOMPARE(client.cloudDimmingPercent(), 37);
}

void TestSunReactorClient::testThemeListAndFetch()
{
    QJsonObject status;
    status[QStringLiteral("now_epoch_s")] = 1773998400;
    status[QStringLiteral("theme")] = fullTheme(QStringLiteral("nord"));
    serveWith([status](const QJsonObject &request) {
        const QString name = request.value(QStringLiteral("request")).toString();
        if (name == QStringLiteral("list_themes")) {
            QJsonArray themes{
                QJsonObject{{QStringLiteral("id"), QStringLiteral("nord")}, {QStringLiteral("name"), QStringLiteral("Nord")},
                            {QStringLiteral("family"), QStringLiteral("terminal")}, {QStringLiteral("bg"), QStringLiteral("#2e3440")},
                            {QStringLiteral("fg"), QStringLiteral("#d8dee9")}, {QStringLiteral("accent"), QStringLiteral("#88c0d0")},
                            {QStringLiteral("secondary_accent"), QStringLiteral("#81a1c1")}},
                QJsonObject{{QStringLiteral("id"), QStringLiteral("broken")}}, // no colours: dropped
            };
            return envelope(QStringLiteral("themes"), {{QStringLiteral("themes"), themes}});
        }
        if (name == QStringLiteral("get_theme")) {
            const QString id = request.value(QStringLiteral("id")).toString();
            if (id != QStringLiteral("nord")) {
                return errorResponse(QStringLiteral("invalid_request"), QStringLiteral("unknown theme `%1`").arg(id));
            }
            return envelope(QStringLiteral("theme"), {{QStringLiteral("theme"), fullTheme(id)}});
        }
        if (name == QStringLiteral("day_curve")) {
            return envelope(QStringLiteral("day_curve"), {{QStringLiteral("day_curve"), dayCurveBody()}});
        }
        return statusResponse(status);
    });

    SunReactorClient client(m_socketPath);
    QSignalSpy themeSpy(&client, &SunReactorClient::themeChanged);
    QVERIFY(themeSpy.wait(2000));

    QSignalSpy listSpy(&client, &SunReactorClient::themeListChanged);
    client.refreshThemeList();
    QVERIFY(listSpy.wait(2000));
    QCOMPARE(client.themeList().size(), 1);
    QCOMPARE(client.themeList().at(0).toMap().value(QStringLiteral("secondaryAccent")).toString(),
             QStringLiteral("#81a1c1"));

    QSignalSpy fetchedSpy(&client, &SunReactorClient::themeFetched);
    QSignalSpy failedSpy(&client, &SunReactorClient::themeFetchFailed);
    client.fetchTheme(QStringLiteral("nord"));
    QVERIFY(fetchedSpy.wait(2000));
    QCOMPARE(fetchedSpy.at(0).at(0).toString(), QStringLiteral("nord"));
    QCOMPARE(fetchedSpy.at(0).at(1).toMap().value(QStringLiteral("family")).toString(), QStringLiteral("terminal"));

    // With a registry present, a rejected id is a missing theme, not an old daemon.
    client.fetchTheme(QStringLiteral("nope"));
    QVERIFY(failedSpy.wait(2000));
    QCOMPARE(failedSpy.at(0).at(1).toString(), QStringLiteral("not_found"));
    QCOMPARE(client.themeRegistry(), SunReactorClient::CapabilitySupported);
    QVERIFY(client.isConnected());
}

void TestSunReactorClient::testPinnedThemeIsKeptFetched()
{
    QJsonObject status;
    status[QStringLiteral("now_epoch_s")] = 1773998400;
    status[QStringLiteral("theme")] = fullTheme(QStringLiteral("dracula"));
    serveWith([status](const QJsonObject &request) {
        const QString name = request.value(QStringLiteral("request")).toString();
        if (name == QStringLiteral("get_theme")) {
            const QString id = request.value(QStringLiteral("id")).toString();
            if (id != QStringLiteral("nord")) {
                return errorResponse(QStringLiteral("invalid_request"), QStringLiteral("unknown theme `%1`").arg(id));
            }
            return envelope(QStringLiteral("theme"), {{QStringLiteral("theme"), fullTheme(id)}});
        }
        if (name == QStringLiteral("day_curve")) {
            return envelope(QStringLiteral("day_curve"), {{QStringLiteral("day_curve"), dayCurveBody()}});
        }
        if (name == QStringLiteral("status")) {
            return statusResponse(status);
        }
        return envelope(QStringLiteral("ack"), {{QStringLiteral("message"), QStringLiteral("ok")}});
    });

    SunReactorClient client(m_socketPath);
    client.setPinnedThemeId(QStringLiteral("nord"));
    QCOMPARE(client.pinnedThemeError(), QStringLiteral("pending"));
    QTRY_COMPARE_WITH_TIMEOUT(client.pinnedTheme().value(QStringLiteral("id")).toString(), QStringLiteral("nord"), 3000);
    QCOMPARE(client.pinnedThemeError(), QString());
    // Pinning never changes what is followed.
    QCOMPARE(client.theme().value(QStringLiteral("id")).toString(), QStringLiteral("dracula"));

    // A config reload re-fetches the pinned theme (its file may have changed).
    const int before = countRequests(QStringLiteral("get_theme"));
    client.reloadConfig();
    QTRY_VERIFY_WITH_TIMEOUT(countRequests(QStringLiteral("get_theme")) > before, 3000);

    client.setPinnedThemeId(QStringLiteral("gone"));
    QTRY_COMPARE_WITH_TIMEOUT(client.pinnedThemeError(), QStringLiteral("not_found"), 3000);
    QVERIFY(client.pinnedTheme().isEmpty());
    // A missing theme is not retried on every poll.
    const int afterMissing = countRequests(QStringLiteral("get_theme"));
    client.queryStatus();
    client.queryStatus();
    QTest::qWait(400);
    QCOMPARE(countRequests(QStringLiteral("get_theme")), afterMissing);

    client.setPinnedThemeId(QString());
    QCOMPARE(client.pinnedThemeError(), QString());
}

void TestSunReactorClient::testThemeWarningIsOptional()
{
    // The daemon only sends theme_warning when tui.theme could not be used
    // as-is (DESIGN.md section 3); older daemons never send it.
    auto warning = std::make_shared<QJsonValue>(QJsonValue::Undefined);
    serveWith([warning](const QJsonObject &request) {
        if (request.value(QStringLiteral("request")).toString() != QStringLiteral("status")) {
            return errorResponse(QStringLiteral("invalid_request"), QStringLiteral("unknown variant"));
        }
        QJsonObject status;
        status[QStringLiteral("now_epoch_s")] = 1773998400;
        status[QStringLiteral("theme")] = fullTheme(QStringLiteral("amber"));
        if (!warning->isUndefined()) {
            status[QStringLiteral("theme_warning")] = *warning;
        }
        return statusResponse(status);
    });

    SunReactorClient client(m_socketPath);
    QSignalSpy statusSpy(&client, &SunReactorClient::statusChanged);
    QVERIFY(statusSpy.wait(2000));
    QCOMPARE(client.themeWarning(), QString());

    *warning = QStringLiteral("  theme file /home/u/.config/sunreactor/themes/mine.toml is invalid: palette.bg "
                              "is missing; using the default `amber` theme instead\n");
    client.queryStatus();
    QTRY_VERIFY_WITH_TIMEOUT(!client.themeWarning().isEmpty(), 2000);
    QVERIFY(client.themeWarning().startsWith(QStringLiteral("theme file ")));
    QVERIFY2(client.themeWarning().endsWith(QStringLiteral("instead")), "surrounding whitespace is trimmed");
    // A warning is cosmetic: the theme it fell back to is still followed.
    QCOMPARE(client.theme().value(QStringLiteral("id")).toString(), QStringLiteral("amber"));

    // Omitted again (the user fixed the file) clears it.
    *warning = QJsonValue(QJsonValue::Undefined);
    client.queryStatus();
    QTRY_COMPARE_WITH_TIMEOUT(client.themeWarning(), QString(), 2000);

    // Anything but a string is treated as nothing to report.
    *warning = QJsonValue(42);
    statusSpy.clear();
    client.queryStatus();
    QTest::qWait(250);
    QCOMPARE(statusSpy.count(), 0);
    QCOMPARE(client.themeWarning(), QString());
    *warning = QJsonValue(QJsonValue::Null);
    statusSpy.clear();
    client.queryStatus();
    QTest::qWait(250);
    QCOMPARE(statusSpy.count(), 0);
    QCOMPARE(client.themeWarning(), QString());

    // Losing the daemon forgets it along with the rest of the status.
    *warning = QStringLiteral("fallback");
    client.queryStatus();
    QTRY_COMPARE_WITH_TIMEOUT(client.themeWarning(), QStringLiteral("fallback"), 2000);
    m_server->close();
    QLocalServer::removeServer(m_socketPath);
    client.queryStatus();
    QTRY_VERIFY_WITH_TIMEOUT(!client.isConnected(), 4000);
    QCOMPARE(client.themeWarning(), QString());
}

void TestSunReactorClient::testThemesFolderFollowsXdgConfigHome()
{
    const QByteArray savedXdg = qgetenv("XDG_CONFIG_HOME");
    const bool hadXdg = qEnvironmentVariableIsSet("XDG_CONFIG_HOME");
    const QString base = m_tempDir.filePath(QStringLiteral("xdg-config"));

    SunReactorClient client(m_socketPath);
    qputenv("XDG_CONFIG_HOME", base.toUtf8());
    const QString expected = base + QStringLiteral("/sunreactor/themes");
    QCOMPARE(client.themesFolder(), expected);
    QVERIFY2(!QFileInfo::exists(expected), "asking for the path creates nothing");
    QCOMPARE(client.ensureThemesFolder(), expected);
    QVERIFY(QFileInfo(expected).isDir());
    QCOMPARE(client.ensureThemesFolder(), expected); // idempotent

    // A relative XDG_CONFIG_HOME is invalid for the daemon too: no folder.
    qputenv("XDG_CONFIG_HOME", "relative/config");
    QCOMPARE(client.themesFolder(), QString());
    QCOMPARE(client.ensureThemesFolder(), QString());

    if (hadXdg) {
        qputenv("XDG_CONFIG_HOME", savedXdg);
    } else {
        qunsetenv("XDG_CONFIG_HOME");
    }
}

void TestSunReactorClient::testHarnessConfigNeedsHarness()
{
    SunReactorClient client(m_socketPath);
    qputenv("SUNREACTOR_HARNESS_CONFIG", "panelMode=ring showTemperature=false pixelScale=3 "
                                         "Appearance/moduleOrder=[\"curve\",\"displays\"] bogus =x");
    qunsetenv("SUNREACTOR_HARNESS");
    QVERIFY2(client.harnessConfig().isEmpty(), "never outside the screenshot harness");

    qputenv("SUNREACTOR_HARNESS", "1");
    const QVariantMap config = client.harnessConfig();
    QCOMPARE(config.value(QStringLiteral("panelMode")).toString(), QStringLiteral("ring"));
    QCOMPARE(config.value(QStringLiteral("showTemperature")).typeId(), QMetaType::Bool);
    QCOMPARE(config.value(QStringLiteral("showTemperature")).toBool(), false);
    QCOMPARE(config.value(QStringLiteral("pixelScale")).toInt(), 3);
    QCOMPARE(config.value(QStringLiteral("moduleOrder")).toStringList(),
             (QStringList{QStringLiteral("curve"), QStringLiteral("displays")}));
    QCOMPARE(config.size(), 4);
    qunsetenv("SUNREACTOR_HARNESS");
    qunsetenv("SUNREACTOR_HARNESS_CONFIG");
}

void TestSunReactorClient::testThemeListIsPrefetchedAndWaitsForSlowAnswer()
{
    QJsonObject status;
    status[QStringLiteral("now_epoch_s")] = 1773998400;
    status[QStringLiteral("theme")] = fullTheme(QStringLiteral("nord"));
    const QJsonArray themes{
        QJsonObject{{QStringLiteral("id"), QStringLiteral("nord")}, {QStringLiteral("name"), QStringLiteral("Nord")},
                    {QStringLiteral("family"), QStringLiteral("terminal")}, {QStringLiteral("bg"), QStringLiteral("#2e3440")},
                    {QStringLiteral("fg"), QStringLiteral("#d8dee9")}, {QStringLiteral("accent"), QStringLiteral("#88c0d0")},
                    {QStringLiteral("secondary_accent"), QStringLiteral("#81a1c1")}},
    };
    serveWithDelay([status, themes](const QJsonObject &request) {
        const QString name = request.value(QStringLiteral("request")).toString();
        if (name == QStringLiteral("list_themes")) {
            return envelope(QStringLiteral("themes"), {{QStringLiteral("themes"), themes}});
        }
        if (name == QStringLiteral("day_curve")) {
            return envelope(QStringLiteral("day_curve"), {{QStringLiteral("day_curve"), dayCurveBody()}});
        }
        return statusResponse(status);
    }, QStringLiteral("list_themes"), 500);

    // Nobody asks for the list: the first status that reports the registry does,
    // and the slow answer is awaited, not asked again.
    SunReactorClient client(m_socketPath);
    QSignalSpy listSpy(&client, &SunReactorClient::themeListChanged);
    QVERIFY(listSpy.wait(3000));
    QCOMPARE(client.themeList().size(), 1);
    QTest::qWait(900);
    QCOMPARE(countRequests(QStringLiteral("list_themes")), 1);
    QCOMPARE(listSpy.count(), 1);
}

void TestSunReactorClient::testThemeListIsAskedAgainAfterFailureOrEmptyAnswer()
{
    QJsonObject status;
    status[QStringLiteral("now_epoch_s")] = 1773998400;
    status[QStringLiteral("theme")] = fullTheme(QStringLiteral("nord"));
    auto answers = std::make_shared<int>(0);
    serveWith([status, answers](const QJsonObject &request) {
        const QString name = request.value(QStringLiteral("request")).toString();
        if (name == QStringLiteral("list_themes")) {
            // Busy once, empty once, then the registry.
            ++*answers;
            if (*answers == 1) {
                return errorResponse(QStringLiteral("internal"), QStringLiteral("registry busy"));
            }
            QJsonArray themes;
            if (*answers >= 3) {
                themes.append(QJsonObject{{QStringLiteral("id"), QStringLiteral("nord")},
                                          {QStringLiteral("name"), QStringLiteral("Nord")},
                                          {QStringLiteral("family"), QStringLiteral("terminal")},
                                          {QStringLiteral("bg"), QStringLiteral("#2e3440")},
                                          {QStringLiteral("fg"), QStringLiteral("#d8dee9")},
                                          {QStringLiteral("accent"), QStringLiteral("#88c0d0")},
                                          {QStringLiteral("secondary_accent"), QStringLiteral("#81a1c1")}});
            }
            return envelope(QStringLiteral("themes"), {{QStringLiteral("themes"), themes}});
        }
        if (name == QStringLiteral("day_curve")) {
            return envelope(QStringLiteral("day_curve"), {{QStringLiteral("day_curve"), dayCurveBody()}});
        }
        return statusResponse(status);
    });

    SunReactorClient client(m_socketPath);
    QSignalSpy listSpy(&client, &SunReactorClient::themeListChanged);
    // Two retries, two seconds apart while connected, then the list arrives.
    QVERIFY(listSpy.wait(8000));
    QCOMPARE(client.themeList().size(), 1);
    QCOMPARE(countRequests(QStringLiteral("list_themes")), 3);
    // Answered: no more requests while the daemon keeps answering well.
    QTest::qWait(2500);
    QCOMPARE(countRequests(QStringLiteral("list_themes")), 3);
}

void TestSunReactorClient::testThemeListFollowsThemeWarningAndReconnect()
{
    auto status = std::make_shared<QJsonObject>();
    (*status)[QStringLiteral("now_epoch_s")] = 1773998400;
    (*status)[QStringLiteral("theme")] = fullTheme(QStringLiteral("nord"));
    serveWith([status](const QJsonObject &request) {
        const QString name = request.value(QStringLiteral("request")).toString();
        if (name == QStringLiteral("list_themes")) {
            return envelope(QStringLiteral("themes"), {{QStringLiteral("themes"), QJsonArray{
                QJsonObject{{QStringLiteral("id"), QStringLiteral("nord")}, {QStringLiteral("name"), QStringLiteral("Nord")},
                            {QStringLiteral("family"), QStringLiteral("terminal")}, {QStringLiteral("bg"), QStringLiteral("#2e3440")},
                            {QStringLiteral("fg"), QStringLiteral("#d8dee9")}, {QStringLiteral("accent"), QStringLiteral("#88c0d0")},
                            {QStringLiteral("secondary_accent"), QStringLiteral("#81a1c1")}}}}});
        }
        if (name == QStringLiteral("day_curve")) {
            return envelope(QStringLiteral("day_curve"), {{QStringLiteral("day_curve"), dayCurveBody()}});
        }
        if (name == QStringLiteral("status")) {
            return statusResponse(*status);
        }
        return envelope(QStringLiteral("ack"), {{QStringLiteral("message"), QStringLiteral("ok")}});
    });

    SunReactorClient client(m_socketPath);
    QSignalSpy listSpy(&client, &SunReactorClient::themeListChanged);
    QVERIFY(listSpy.wait(3000));
    QCOMPARE(countRequests(QStringLiteral("list_themes")), 1);

    // The followed theme changes (a user theme was picked): read the list again.
    (*status)[QStringLiteral("theme")] = fullTheme(QStringLiteral("dracula"));
    client.queryStatus();
    QTRY_COMPARE_WITH_TIMEOUT(countRequests(QStringLiteral("list_themes")), 2, 3000);

    // A theme warning appears (a broken user file): read it again.
    (*status)[QStringLiteral("theme_warning")] = QStringLiteral("theme file is invalid; using the default");
    client.queryStatus();
    QTRY_COMPARE_WITH_TIMEOUT(countRequests(QStringLiteral("list_themes")), 3, 3000);

    // Unchanged status: no flood.
    client.queryStatus();
    QTest::qWait(500);
    QCOMPARE(countRequests(QStringLiteral("list_themes")), 3);

    // The daemon goes away and comes back (a restart, maybe a different build).
    m_server->close();
    client.queryStatus();
    QTRY_VERIFY_WITH_TIMEOUT(!client.isConnected(), 3000);
    QVERIFY(m_server->listen(m_socketPath));
    client.queryStatus();
    QTRY_VERIFY_WITH_TIMEOUT(client.isConnected(), 3000);
    QTRY_COMPARE_WITH_TIMEOUT(countRequests(QStringLiteral("list_themes")), 4, 3000);
}

void TestSunReactorClient::testPopupOpenAsksForAnEmptyThemeList()
{
    QJsonObject status;
    status[QStringLiteral("now_epoch_s")] = 1773998400;
    status[QStringLiteral("theme")] = fullTheme(QStringLiteral("nord"));
    serveWith([status](const QJsonObject &request) {
        const QString name = request.value(QStringLiteral("request")).toString();
        if (name == QStringLiteral("list_themes")) {
            return envelope(QStringLiteral("themes"), {{QStringLiteral("themes"), QJsonArray{}}});
        }
        if (name == QStringLiteral("day_curve")) {
            return envelope(QStringLiteral("day_curve"), {{QStringLiteral("day_curve"), dayCurveBody()}});
        }
        return statusResponse(status);
    });

    SunReactorClient client(m_socketPath);
    QTRY_COMPARE_WITH_TIMEOUT(countRequests(QStringLiteral("list_themes")), 1, 3000);
    QTest::qWait(300);
    QVERIFY(client.themeList().isEmpty());

    // Opening the popup asks again well before the two-second retry would.
    client.setPopupOpen(true);
    QTRY_COMPARE_WITH_TIMEOUT(countRequests(QStringLiteral("list_themes")), 2, 1500);
}

void TestSunReactorClient::testSetSocketPathMidFlightAbortsCleanlyAndReconnectsToNewServer()
{
    connect(m_server, &QLocalServer::newConnection, this, [this]() {
        QLocalSocket *socket = m_server->nextPendingConnection();
        connect(socket, &QLocalSocket::readyRead, socket, [socket]() {
            socket->readAll(); // Hold in-flight without responding.
        });
    });

    SunReactorClient client(m_socketPath);
    QTRY_VERIFY_WITH_TIMEOUT(!client.m_inFlightRequest.isEmpty(), 2000);
    client.setGlobalOverride(40, 15);
    QVERIFY(!client.m_requestQueue.isEmpty());

    const QString secondPath = m_tempDir.filePath(QStringLiteral("second_sunreactor.sock"));
    QLocalServer::removeServer(secondPath);
    QLocalServer server2;
    QVERIFY(server2.listen(secondPath));
    QList<QJsonObject> received2;
    connect(&server2, &QLocalServer::newConnection, &server2, [&server2, &received2]() {
        QLocalSocket *socket = server2.nextPendingConnection();
        connect(socket, &QLocalSocket::readyRead, socket, [socket, &received2]() {
            const QByteArray data = socket->readAll();
            if (!data.contains('\n')) {
                return;
            }
            const QJsonObject req = QJsonDocument::fromJson(data).object();
            received2.append(req);
            QJsonObject resp;
            if (req.value(QStringLiteral("request")).toString() == QStringLiteral("status")) {
                QJsonObject st;
                st[QStringLiteral("global_override_percent")] = 77;
                resp = TestSunReactorClient::statusResponse(st);
            } else {
                resp[QStringLiteral("version")] = static_cast<int>(SunReactor::PROTOCOL_VERSION);
                resp[QStringLiteral("response")] = QStringLiteral("ack");
            }
            socket->write(QJsonDocument(resp).toJson(QJsonDocument::Compact) + '\n');
            socket->flush();
            socket->disconnectFromServer();
        });
    });

    client.setSocketPath(secondPath);
    QTRY_VERIFY_WITH_TIMEOUT(client.isConnected(), 3000);
    QCOMPARE(client.globalPercent(), 77);
    QVERIFY(!received2.isEmpty());
    for (const QJsonObject &req : std::as_const(received2)) {
        QVERIFY(req.value(QStringLiteral("request")).toString() != QStringLiteral("set_override"));
    }

    client.setPollingEnabled(false);
    server2.close();
    QLocalServer::removeServer(secondPath);
}

void TestSunReactorClient::testPollingDisabledAbortsInFlightWithoutReplay()
{
    int connections = 0;
    connect(m_server, &QLocalServer::newConnection, this, [this, &connections]() {
        ++connections;
        QLocalSocket *socket = m_server->nextPendingConnection();
        connect(socket, &QLocalSocket::readyRead, socket, [socket]() {
            socket->readAll();
        });
    });

    SunReactorClient client(m_socketPath);
    QTRY_VERIFY_WITH_TIMEOUT(connections >= 1 && !client.m_inFlightRequest.isEmpty(), 2000);
    client.setGlobalOverride(42, 10);
    QVERIFY(!client.m_requestQueue.isEmpty());

    const int connectionsBeforeDisable = connections;
    client.setPollingEnabled(false);
    QVERIFY(!client.isBusy());
    QVERIFY(client.m_inFlightRequest.isEmpty());
    QVERIFY(client.m_requestQueue.isEmpty());
    QVERIFY(!client.m_reconnectTimer->isActive());
    QVERIFY(!client.m_pollTimer->isActive());

    QTest::qWait(400);
    QCOMPARE(connections, connectionsBeforeDisable);
}

void TestSunReactorClient::testDestroyWhileInFlightDoesNotCrash()
{
    bool sawRequest = false;
    connect(m_server, &QLocalServer::newConnection, this, [this, &sawRequest]() {
        QLocalSocket *socket = m_server->nextPendingConnection();
        connect(socket, &QLocalSocket::readyRead, socket, [socket, &sawRequest]() {
            socket->readAll();
            sawRequest = true;
        });
    });

    auto *client = new SunReactorClient(m_socketPath);
    QTRY_VERIFY_WITH_TIMEOUT(sawRequest && client->isBusy(), 2000);
    delete client;
    QCoreApplication::processEvents();
    QTest::qWait(50);
}

void TestSunReactorClient::testClearStatusResetsSolarAndWeatherFieldsOnDisconnect()
{
    QJsonObject weather;
    weather[QStringLiteral("enabled")] = true;
    weather[QStringLiteral("state")] = QStringLiteral("ok");
    weather[QStringLiteral("condition")] = QStringLiteral("clear");
    weather[QStringLiteral("temperature")] = 19.5;
    weather[QStringLiteral("multiplier")] = 0.85;

    QJsonObject status;
    status[QStringLiteral("global_percent")] = 63;
    status[QStringLiteral("now_epoch_s")] = 1700020000;
    status[QStringLiteral("sunrise_epoch_s")] = 1700000000;
    status[QStringLiteral("sunset_epoch_s")] = 1700040000;
    status[QStringLiteral("solar_elevation")] = 24.5;
    status[QStringLiteral("location_city")] = QStringLiteral("Ankara");
    status[QStringLiteral("weather")] = weather;
    serveStatus(status);

    SunReactorClient client(m_socketPath);
    QTRY_VERIFY_WITH_TIMEOUT(client.isConnected() && client.hasTemperature(), 3000);
    QCOMPARE(client.locationCity(), QStringLiteral("Ankara"));
    QVERIFY(client.hasSolarElevation());
    QVERIFY(client.weatherEnabled());
    QCOMPARE(client.sunriseEpochS(), qint64(1700000000));
    QCOMPARE(client.sunsetEpochS(), qint64(1700040000));
    QCOMPARE(client.nowEpochS(), qint64(1700020000));

    QSignalSpy nowSpy(&client, &SunReactorClient::nowChanged);
    QSignalSpy statusSpy(&client, &SunReactorClient::statusChanged);

    client.setPollingEnabled(false);
    client.setSocketPath(m_tempDir.filePath(QStringLiteral("missing.sock")));

    QVERIFY(!client.isConnected());
    QVERIFY(!client.hasTemperature());
    QVERIFY(!client.hasSolarElevation());
    QCOMPARE(client.solarElevation(), 0.0);
    QVERIFY(!client.weatherEnabled());
    QCOMPARE(client.sunriseEpochS(), qint64(0));
    QCOMPARE(client.sunsetEpochS(), qint64(0));
    QCOMPARE(client.nowEpochS(), qint64(0));
    QCOMPARE(client.locationCity(), QString());
    QCOMPARE(client.weatherMultiplier(), 1.0);
    QVERIFY(nowSpy.count() >= 1);
    QVERIFY(statusSpy.count() >= 1);
}

void TestSunReactorClient::testExactMaxIpcFrameAcceptedAndOversizedFrameRejected()
{
    bool sendOversized = false;
    connect(m_server, &QLocalServer::newConnection, this, [this, &sendOversized]() {
        QLocalSocket *socket = m_server->nextPendingConnection();
        connect(socket, &QLocalSocket::readyRead, socket, [socket, &sendOversized]() {
            const QByteArray raw = socket->readAll();
            if (!raw.contains('\n')) {
                return;
            }
            const QJsonObject req = QJsonDocument::fromJson(raw).object();
            const QString kind = req.value(QStringLiteral("request")).toString();
            QByteArray payload;
            if (kind == QStringLiteral("status")) {
                QJsonObject st;
                st[QStringLiteral("global_override_percent")] = 61;
                payload = QJsonDocument(TestSunReactorClient::statusResponse(st)).toJson(QJsonDocument::Compact);
                if (!sendOversized) {
                    const qsizetype pad = SunReactor::MAX_IPC_MESSAGE_BYTES - payload.size();
                    QVERIFY(pad >= 0);
                    payload.append(QByteArray(pad, ' '));
                    QCOMPARE(payload.size(), SunReactor::MAX_IPC_MESSAGE_BYTES);
                } else {
                    const qsizetype pad = (SunReactor::MAX_IPC_MESSAGE_BYTES + 1) - payload.size();
                    QVERIFY(pad > 0);
                    payload.append(QByteArray(pad, ' '));
                    QCOMPARE(payload.size(), SunReactor::MAX_IPC_MESSAGE_BYTES + 1);
                }
            } else {
                payload = QJsonDocument(TestSunReactorClient::envelope(QStringLiteral("ack"))).toJson(QJsonDocument::Compact);
            }
            payload.append('\n');
            socket->write(payload);
            socket->flush();
            socket->disconnectFromServer();
        });
    });

    SunReactorClient client(m_socketPath);
    QTRY_VERIFY_WITH_TIMEOUT(client.isConnected() && client.globalPercent() == 61, 3000);

    sendOversized = true;
    QSignalSpy errorSpy(&client, &SunReactorClient::errorOccurred);
    client.queryStatus();
    QTRY_VERIFY_WITH_TIMEOUT(errorSpy.count() >= 1, 2000);
    QVERIFY(!client.isConnected());
    QVERIFY(client.lastError().contains(QStringLiteral("exceeded 64 KiB ceiling")));
}

void TestSunReactorClient::testExtendedBusyTimeoutReports12000Ms()
{
    int reqCount = 0;
    connect(m_server, &QLocalServer::newConnection, this, [this, &reqCount]() {
        QLocalSocket *socket = m_server->nextPendingConnection();
        connect(socket, &QLocalSocket::readyRead, socket, [socket, &reqCount]() {
            if (!socket->readAll().contains('\n')) {
                return;
            }
            ++reqCount;
            if (reqCount == 1) {
                QJsonObject st;
                st[QStringLiteral("global_percent")] = 55;
                socket->write(QJsonDocument(TestSunReactorClient::statusResponse(st)).toJson(QJsonDocument::Compact) + '\n');
                socket->flush();
                socket->disconnectFromServer();
            }
            // Subsequent request remains open and silent.
        });
    });

    SunReactorClient client(m_socketPath);
    QTRY_VERIFY_WITH_TIMEOUT(client.isConnected(), 2000);
    client.setPollingEnabled(false);
    client.setPollingEnabled(true);
    client.m_pollTimer->stop();
    client.queryStatus();
    QTRY_VERIFY_WITH_TIMEOUT(!client.m_inFlightRequest.isEmpty() && reqCount >= 2
                                 && client.m_socket->state() == QLocalSocket::ConnectedState,
                             2000);

    client.onRequestTimeout();
    QVERIFY(client.m_watchdogExtended);
    QVERIFY(client.isConnected());

    QSignalSpy errorSpy(&client, &SunReactorClient::errorOccurred);
    client.onRequestTimeout();
    QCOMPARE(errorSpy.count(), 1);
    QVERIFY(!client.isConnected());
    QVERIFY(client.lastError().contains(QStringLiteral("12000 ms")));
}

void TestSunReactorClient::testOverlongUnixSocketPathRejected()
{
    const QString longPath = m_tempDir.path() + QLatin1Char('/')
        + QString(120, QLatin1Char('a')) + QStringLiteral(".sock");
    QVERIFY(longPath.toUtf8().size() > 107);

    SunReactorClient client(longPath);
    QSignalSpy errorSpy(&client, &SunReactorClient::errorOccurred);
    QTRY_VERIFY_WITH_TIMEOUT(errorSpy.count() >= 1, 2000);
    client.setPollingEnabled(false);
    QVERIFY(!client.isConnected());
    QVERIFY(client.lastError().contains(QStringLiteral("107-byte Unix socket limit")));
}

void TestSunReactorClient::testPreDisconnectMutatingRequestExpiresAfterMaxOfflineAge()
{
    // Wait for initial offline failure so m_disconnectedAtMs is stamped, then
    // backdate a pre-disconnect mutation past kMaxOfflineMutatingAgeMs (30000 ms).
    m_server->close();
    QLocalServer::removeServer(m_socketPath);

    SunReactorClient client(m_socketPath);
    QTRY_VERIFY_WITH_TIMEOUT(client.m_disconnectedAtMs >= 0, 2000);
    client.m_pollTimer->stop();
    client.m_reconnectTimer->stop();

    client.setMonitorOverride(QStringLiteral("desk"), 44, 30);
    QCOMPARE(client.m_requestQueue.size(), 1);
    const qint64 now = client.m_elapsed.elapsed();
    client.m_requestQueue[0].queuedAtMs = now - 31000;
    client.m_disconnectedAtMs = 0;

    client.pruneStaleMutatingRequests();
    QVERIFY(client.m_requestQueue.isEmpty());
    QVERIFY(client.lastError().contains(QStringLiteral("Dropped 1 queued command while offline")));
}

void TestSunReactorClient::testTemperatureUnitFollowsDaemonStatusAndResetsOnDisconnect()
{
    QString unit = QStringLiteral("fahrenheit");
    serveWith([&](const QJsonObject &req) {
        if (req.value(QStringLiteral("request")).toString() == QLatin1String("status")) {
            QJsonObject st;
            st.insert(QStringLiteral("temperature_unit"), unit);
            return statusResponse(st);
        }
        return envelope(QStringLiteral("ack"));
    });

    SunReactorClient client(m_socketPath);
    QTRY_COMPARE_WITH_TIMEOUT(client.temperatureUnit(), QStringLiteral("fahrenheit"), 2000);
    QVERIFY(client.isFahrenheit());

    unit = QStringLiteral("celsius");
    client.queryStatus();
    QTRY_COMPARE_WITH_TIMEOUT(client.temperatureUnit(), QStringLiteral("celsius"), 2000);
    QVERIFY(!client.isFahrenheit());

    unit = QStringLiteral("fahrenheit");
    client.queryStatus();
    QTRY_COMPARE_WITH_TIMEOUT(client.isFahrenheit(), true, 2000);

    m_server->close();
    QLocalServer::removeServer(m_socketPath);
    client.queryStatus();
    QTRY_VERIFY_WITH_TIMEOUT(!client.isConnected(), 4000);
    QCOMPARE(client.temperatureUnit(), QStringLiteral("celsius"));
    QVERIFY(!client.isFahrenheit());
}

void TestSunReactorClient::testForecastDayPhaseDoesNotMaskSolarNight()
{
    QJsonObject weather;
    weather[QStringLiteral("enabled")] = true;
    weather[QStringLiteral("condition")] = QStringLiteral("clear");
    weather[QStringLiteral("source_kind")] = QStringLiteral("forecast");
    weather[QStringLiteral("day_phase")] = QStringLiteral("day");

    QJsonObject status;
    status[QStringLiteral("solar_elevation")] = -20.6;
    status[QStringLiteral("weather")] = weather;

    serveStatus(status);

    SunReactorClient client(m_socketPath);
    QSignalSpy statusSpy(&client, &SunReactorClient::statusChanged);

    QVERIFY(statusSpy.wait(2000));
    QVERIFY(!client.isDaylight());
    QVERIFY(client.weatherIsNight());
}

void TestSunReactorClient::testMonitorContestedWriteBudgetAndMissingLimits()
{
    QJsonObject writes;
    writes[QStringLiteral("writes_total")] = 42;
    writes[QStringLiteral("window_used")] = 7;
    writes[QStringLiteral("window_max")] = 10;
    writes[QStringLiteral("deferred")] = true;

    QJsonObject fullMon;
    fullMon[QStringLiteral("logical_id")] = QStringLiteral("DP-1");
    fullMon[QStringLiteral("backend")] = QStringLiteral("ddc");
    fullMon[QStringLiteral("enabled")] = true;
    fullMon[QStringLiteral("last_applied_percent")] = 50;
    fullMon[QStringLiteral("min_pct")] = 10;
    fullMon[QStringLiteral("max_pct")] = 90;
    fullMon[QStringLiteral("contested")] = true;
    fullMon[QStringLiteral("contested_until_epoch_s")] = 1774000500;
    fullMon[QStringLiteral("writes")] = writes;

    QJsonObject minimalMon;
    minimalMon[QStringLiteral("logical_id")] = QStringLiteral("HDMI-1");
    minimalMon[QStringLiteral("backend")] = QStringLiteral("ddc");
    minimalMon[QStringLiteral("enabled")] = true;
    minimalMon[QStringLiteral("last_applied_percent")] = 35;

    QJsonObject status;
    status[QStringLiteral("monitors")] = QJsonArray{fullMon, minimalMon};
    serveStatus(status);

    SunReactorClient client(m_socketPath);
    QTRY_VERIFY_WITH_TIMEOUT(client.isConnected() && client.monitors().size() == 2, 2000);
    QCOMPARE(client.errorKind(), SunReactorClient::None);

    const QVariantMap first = client.monitors().at(0).toMap();
    QCOMPARE(first.value(QStringLiteral("contested")).toBool(), true);
    QCOMPARE(first.value(QStringLiteral("contestedUntilS")).toLongLong(), qint64(1774000500));
    QCOMPARE(first.value(QStringLiteral("writesDeferred")).toBool(), true);
    QCOMPARE(first.value(QStringLiteral("writesWindowUsed")).toInt(), 7);
    QCOMPARE(first.value(QStringLiteral("writesWindowMax")).toInt(), 10);
    QCOMPARE(first.value(QStringLiteral("writesTotal")).toLongLong(), qint64(42));
    QCOMPARE(first.value(QStringLiteral("minPct")).toInt(), 10);
    QCOMPARE(first.value(QStringLiteral("maxPct")).toInt(), 90);

    const QVariantMap second = client.monitors().at(1).toMap();
    QCOMPARE(second.value(QStringLiteral("contested")).toBool(), false);
    QCOMPARE(second.value(QStringLiteral("contestedUntilS")).toLongLong(), qint64(0));
    QCOMPARE(second.value(QStringLiteral("writesDeferred")).toBool(), false);
    QCOMPARE(second.value(QStringLiteral("writesWindowUsed")).toInt(), 0);
    QCOMPARE(second.value(QStringLiteral("writesWindowMax")).toInt(), 0);
    QCOMPARE(second.value(QStringLiteral("writesTotal")).toLongLong(), qint64(0));
    // Missing bounds remain unknown (-1), never fabricated to 15 / 60.
    QCOMPARE(second.value(QStringLiteral("minPct")).toInt(), SunReactor::UNKNOWN_PERCENT);
    QCOMPARE(second.value(QStringLiteral("maxPct")).toInt(), SunReactor::UNKNOWN_PERCENT);
}

void TestSunReactorClient::testErrorKindClassificationAndVersionMismatchBackoff()
{
    // 1. NotRunning when socket path does not exist.
    {
        SunReactorClient offlineClient(m_tempDir.filePath(QStringLiteral("does-not-exist.sock")));
        QTRY_COMPARE_WITH_TIMEOUT(offlineClient.errorKind(), SunReactorClient::NotRunning, 2000);
        offlineClient.setPollingEnabled(false);
    }

    // 2. VersionMismatch on mismatched protocol version (with long backoff) and Protocol on empty type.
    int mode = 0; // 0 = bad version, 1 = unsupported_version error, 2 = empty response type
    connect(m_server, &QLocalServer::newConnection, this, [this, &mode]() {
        QLocalSocket *socket = m_server->nextPendingConnection();
        connect(socket, &QLocalSocket::readyRead, socket, [socket, &mode]() {
            if (!socket->readAll().contains('\n')) {
                return;
            }
            QJsonObject resp;
            if (mode == 0) {
                resp[QStringLiteral("version")] = static_cast<int>(SunReactor::PROTOCOL_VERSION + 99);
                resp[QStringLiteral("response")] = QStringLiteral("status");
            } else if (mode == 1) {
                resp = errorResponse(QStringLiteral("unsupported_version"), QStringLiteral("old client"));
            } else {
                resp[QStringLiteral("version")] = static_cast<int>(SunReactor::PROTOCOL_VERSION);
            }
            socket->write(QJsonDocument(resp).toJson(QJsonDocument::Compact) + '\n');
            socket->flush();
        });
    });

    SunReactorClient client(m_socketPath);
    QTRY_COMPARE_WITH_TIMEOUT(client.errorKind(), SunReactorClient::VersionMismatch, 2000);
    QVERIFY(!client.isConnected());
    QVERIFY(!client.statusStale());
    QVERIFY(client.m_reconnectBackoffMs >= 60000);
    QVERIFY(client.lastError().contains(QStringLiteral("Update")));

    mode = 1;
    client.queryStatus();
    QTRY_COMPARE_WITH_TIMEOUT(client.errorKind(), SunReactorClient::VersionMismatch, 2000);
    client.setPollingEnabled(false);

    // Protocol error on empty response type (tested on a fresh client to avoid the 60s version backoff).
    mode = 2;
    SunReactorClient protoClient(m_socketPath);
    QTRY_COMPARE_WITH_TIMEOUT(protoClient.errorKind(), SunReactorClient::Protocol, 2000);
    protoClient.setPollingEnabled(false);
}

void TestSunReactorClient::testUnknownResponseTypeIgnoredWithoutDisconnect()
{
    int calls = 0;
    connect(m_server, &QLocalServer::newConnection, this, [this, &calls]() {
        QLocalSocket *socket = m_server->nextPendingConnection();
        connect(socket, &QLocalSocket::readyRead, socket, [socket, &calls]() {
            const QByteArray raw = socket->readAll();
            if (!raw.contains('\n')) {
                return;
            }
            ++calls;
            QJsonObject mon;
            mon[QStringLiteral("logical_id")] = QStringLiteral("DP-1");
            mon[QStringLiteral("enabled")] = true;
            mon[QStringLiteral("last_applied_percent")] = 55;
            QJsonObject resp;
            if (calls == 2) {
                resp = envelope(QStringLiteral("future_telemetry_v2"), {{QStringLiteral("extra"), 123}});
            } else {
                resp = statusResponse({{QStringLiteral("monitors"), QJsonArray{mon}}});
            }
            socket->write(QJsonDocument(resp).toJson(QJsonDocument::Compact) + '\n');
            socket->flush();
        });
    });

    SunReactorClient client(m_socketPath);
    QTRY_VERIFY_WITH_TIMEOUT(client.isConnected() && client.monitors().size() == 1, 2000);

    client.queryStatus();
    QTRY_VERIFY_WITH_TIMEOUT(calls >= 2 && !client.isBusy(), 2000);
    QVERIFY(client.isConnected());
    QCOMPARE(client.errorKind(), SunReactorClient::None);
    QCOMPARE(client.monitors().size(), 1);
}

void TestSunReactorClient::testDisconnectGracePeriodPreservesAndClearsStaleStatus()
{
    QJsonObject mon;
    mon[QStringLiteral("logical_id")] = QStringLiteral("eDP-1");
    mon[QStringLiteral("enabled")] = true;
    mon[QStringLiteral("last_applied_percent")] = 68;
    mon[QStringLiteral("min_pct")] = 10;
    mon[QStringLiteral("max_pct")] = 80;

    QJsonObject st;
    st[QStringLiteral("global_percent")] = 68;
    st[QStringLiteral("monitors")] = QJsonArray{mon};
    st[QStringLiteral("sunrise_epoch_s")] = 1700000000;
    st[QStringLiteral("sunset_epoch_s")] = 1700040000;
    serveStatus(st);

    SunReactorClient client(m_socketPath);
    QTRY_VERIFY_WITH_TIMEOUT(client.isConnected() && client.monitors().size() == 1, 2000);
    QVERIFY(!client.statusStale());

    // Simulate daemon going down for a brief restart: data stays visible while statusStale is true.
    m_server->close();
    QLocalServer::removeServer(m_socketPath);
    client.queryStatus();
    QTRY_VERIFY_WITH_TIMEOUT(!client.isConnected() && client.statusStale(), 2000);
    QCOMPARE(client.errorKind(), SunReactorClient::NotRunning);
    QCOMPARE(client.monitors().size(), 1);
    QCOMPARE(client.globalPercent(), 68);
    QCOMPARE(client.sunriseEpochS(), qint64(1700000000));

    // Reconnecting before grace expires restores live status cleanly with no blank flash.
    delete m_server;
    m_server = new QLocalServer(this);
    QVERIFY(m_server->listen(m_socketPath));
    serveStatus(st);
    client.queryStatus();
    QTRY_VERIFY_WITH_TIMEOUT(client.isConnected() && !client.statusStale(), 2000);
    QCOMPARE(client.errorKind(), SunReactorClient::None);
    QCOMPARE(client.monitors().size(), 1);

    // Dropping again and letting grace expire clears stale monitors and mode.
    m_server->close();
    QLocalServer::removeServer(m_socketPath);
    client.queryStatus();
    QTRY_VERIFY_WITH_TIMEOUT(!client.isConnected() && client.statusStale(), 2000);
    client.clearStaleStatus();
    QVERIFY(!client.statusStale());
    QVERIFY(client.monitors().isEmpty());
    QCOMPARE(client.mode(), SunReactorClient::Offline);
    QCOMPARE(client.globalPercent(), SunReactor::UNKNOWN_PERCENT);
}

void TestSunReactorClient::testSwitchingPinnedThemePreservesPreviousUntilResolved()
{
    QJsonObject status;
    status[QStringLiteral("now_epoch_s")] = 1773998400;
    status[QStringLiteral("theme")] = fullTheme(QStringLiteral("nixie"));

    const auto handler = [status](const QJsonObject &request) {
        const QString name = request.value(QStringLiteral("request")).toString();
        if (name == QStringLiteral("get_theme")) {
            const QString id = request.value(QStringLiteral("id")).toString();
            if (id == QStringLiteral("nds") || id == QStringLiteral("wii")) {
                return envelope(QStringLiteral("theme"), {{QStringLiteral("theme"), fullTheme(id)}});
            }
            return errorResponse(QStringLiteral("invalid_request"), QStringLiteral("unknown theme `%1`").arg(id));
        }
        if (name == QStringLiteral("day_curve")) {
            return envelope(QStringLiteral("day_curve"), {{QStringLiteral("day_curve"), dayCurveBody()}});
        }
        if (name == QStringLiteral("status")) {
            return statusResponse(status);
        }
        return envelope(QStringLiteral("ack"), {{QStringLiteral("message"), QStringLiteral("ok")}});
    };

    serveWithDelay(handler, QStringLiteral("get_theme"), 150);

    SunReactorClient client(m_socketPath);
    client.setPinnedThemeId(QStringLiteral("nds"));
    QTRY_COMPARE_WITH_TIMEOUT(client.pinnedTheme().value(QStringLiteral("id")).toString(), QStringLiteral("nds"), 3000);
    QCOMPARE(client.pinnedThemeError(), QString());
    QCOMPARE(client.theme().value(QStringLiteral("id")).toString(), QStringLiteral("nixie"));

    // Switching from nds -> wii must keep nds in pinnedTheme while wii is pending
    // so the UI never flashes the daemon's followed theme (nixie) in between.
    bool clearedDuringSwitch = false;
    QObject::connect(&client, &SunReactorClient::pinnedThemeChanged, &client, [&]() {
        if (client.pinnedThemeId() == QLatin1String("wii") && client.pinnedTheme().isEmpty()) {
            clearedDuringSwitch = true;
        }
    });

    client.setPinnedThemeId(QStringLiteral("wii"));
    QCOMPARE(client.pinnedThemeError(), QStringLiteral("pending"));
    QCOMPARE(client.pinnedTheme().value(QStringLiteral("id")).toString(), QStringLiteral("nds"));
    QTRY_COMPARE_WITH_TIMEOUT(client.pinnedTheme().value(QStringLiteral("id")).toString(), QStringLiteral("wii"), 3000);
    QCOMPARE(client.pinnedThemeError(), QString());
    QVERIFY(!clearedDuringSwitch);

    // If a pending switch lost its queued request, the next status poll still
    // re-fetches the new pinned id even though the previous theme is preserved.
    m_server->close();
    QLocalServer::removeServer(m_socketPath);
    client.setPinnedThemeId(QStringLiteral("nds"));
    QCOMPARE(client.pinnedTheme().value(QStringLiteral("id")).toString(), QStringLiteral("wii"));
    QCOMPARE(client.pinnedThemeError(), QStringLiteral("pending"));
    client.m_requestQueue.clear();
    client.m_inFlightRequest = QJsonObject{};
    client.m_responseHandled = true;
    client.setBusy(false);
    client.m_reconnectTimer->stop();
    delete m_server;
    m_server = new QLocalServer(this);
    QVERIFY(m_server->listen(m_socketPath));
    serveWith(handler);
    client.queryStatus();
    QTRY_COMPARE_WITH_TIMEOUT(client.pinnedTheme().value(QStringLiteral("id")).toString(), QStringLiteral("nds"), 3000);
    QCOMPARE(client.pinnedThemeError(), QString());

    // Failing a switch (not_found) clears the stale previous pin and exposes the error.
    client.setPinnedThemeId(QStringLiteral("gone"));
    QCOMPARE(client.pinnedTheme().value(QStringLiteral("id")).toString(), QStringLiteral("nds"));
    QTRY_COMPARE_WITH_TIMEOUT(client.pinnedThemeError(), QStringLiteral("not_found"), 3000);
    QVERIFY(client.pinnedTheme().isEmpty());

    // Rapid switch nds -> wii -> nds before wii settles: stale wii reply must
    // not clobber nds or clear pinnedTheme.
    disconnect(m_server, &QLocalServer::newConnection, this, nullptr);
    serveWithDelay(handler, QStringLiteral("get_theme"), 150);
    client.setPinnedThemeId(QStringLiteral("nds"));
    QTRY_COMPARE_WITH_TIMEOUT(client.pinnedTheme().value(QStringLiteral("id")).toString(), QStringLiteral("nds"), 3000);
    clearedDuringSwitch = false;
    client.setPinnedThemeId(QStringLiteral("wii"));
    QCOMPARE(client.pinnedTheme().value(QStringLiteral("id")).toString(), QStringLiteral("nds"));
    client.setPinnedThemeId(QStringLiteral("nds"));
    QTRY_COMPARE_WITH_TIMEOUT(client.pinnedThemeError(), QString(), 3000);
    QCOMPARE(client.pinnedTheme().value(QStringLiteral("id")).toString(), QStringLiteral("nds"));
    QVERIFY(!clearedDuringSwitch);

    // A transient non-invalid_request error ("offline") keeps the previous
    // pinned theme instead of falling back to nixie, and recovers on retry.
    bool failNextWii = true;
    bool sawOffline = false;
    clearedDuringSwitch = false;
    QObject::connect(&client, &SunReactorClient::pinnedThemeChanged, &client, [&]() {
        if (client.pinnedThemeError() == QLatin1String("offline")) {
            sawOffline = true;
        }
    });
    disconnect(m_server, &QLocalServer::newConnection, this, nullptr);
    serveWith([&](const QJsonObject &request) {
        const QString name = request.value(QStringLiteral("request")).toString();
        if (name == QStringLiteral("get_theme")) {
            const QString id = request.value(QStringLiteral("id")).toString();
            if (id == QStringLiteral("wii") && failNextWii) {
                failNextWii = false;
                return errorResponse(QStringLiteral("daemon_busy"), QStringLiteral("try again"));
            }
            return handler(request);
        }
        return handler(request);
    });
    client.setPinnedThemeId(QStringLiteral("wii"));
    QTRY_VERIFY_WITH_TIMEOUT(sawOffline, 3000);
    QVERIFY(!clearedDuringSwitch);
    client.queryStatus();
    QTRY_COMPARE_WITH_TIMEOUT(client.pinnedTheme().value(QStringLiteral("id")).toString(), QStringLiteral("wii"), 3000);
    QCOMPARE(client.pinnedThemeError(), QString());
}

using namespace Qt::StringLiterals;

namespace
{
/// "set a 30", "set * 80", "clear a", "clear * global", "resume": one word per field that matters.
QString describe(const QJsonObject &request)
{
    const QString name = request.value(u"request"_s).toString();
    const QJsonValue monitor = request.value(u"monitor_id"_s);
    const QString target = monitor.isString() ? monitor.toString() : u"*"_s;
    if (name == u"set_override"_s) {
        return u"set %1 %2"_s.arg(target).arg(request.value(u"percent"_s).toInt());
    }
    if (name == u"clear_override"_s) {
        return u"clear %1%2"_s.arg(target, request.value(u"global"_s).toBool() ? u" global"_s : QString());
    }
    return name;
}
}

void TestSunReactorClient::testImpossibleNumbersFromTheDaemonAreNotValues()
{
    serveWith([](const QJsonObject &) {
        const QJsonObject monitor{{u"logical_id"_s, u"a"_s}, {u"last_applied_percent"_s, 50.5}, {u"enabled"_s, true}};
        return envelope(u"status"_s,
                        {{u"status"_s, QJsonObject{{u"now_epoch_s"_s, 1e300}, {u"sunrise_epoch_s"_s, -5}, {u"sunset_epoch_s"_s, 9.2e18},
                                                   {u"monitors"_s, QJsonArray{monitor}}}}});
    });
    SunReactorClient client(m_socketPath);
    QTRY_VERIFY(client.isConnected());
    QCOMPARE(client.nowEpochS(), 0);
    QCOMPARE(client.sunriseEpochS(), 0);
    QCOMPARE(client.sunsetEpochS(), 0);
    // A fraction is rounded, never read as 0 (a dark screen).
    QCOMPARE(client.monitors().first().toMap().value(u"appliedPercent"_s).toInt(), 51);
}

void TestSunReactorClient::testQueueKeepsOnlyTheNewestWish_data()
{
    using Commands = std::function<void(SunReactorClient &)>;
    QTest::addColumn<Commands>("commands");
    QTest::addColumn<QStringList>("waiting");
    const auto row = [](const char *tag, Commands commands, const QStringList &waiting) {
        QTest::newRow(tag) << commands << waiting;
    };
    row("a display's newer value replaces its own", [](SunReactorClient &c) {
        c.setMonitorOverride(u"a"_s, 30, 0);
        c.setMonitorOverride(u"b"_s, 40, 0);
        c.setMonitorOverride(u"a"_s, 50, 0);
    }, {u"set b 40"_s, u"set a 50"_s});
    row("clearing a display replaces its value", [](SunReactorClient &c) {
        c.setMonitorOverride(u"a"_s, 30, 0);
        c.clearMonitorOverride(u"a"_s);
    }, {u"clear a"_s});
    row("a value replaces a waiting clear", [](SunReactorClient &c) {
        c.clearMonitorOverride(u"a"_s);
        c.setMonitorOverride(u"a"_s, 30, 0);
    }, {u"set a 30"_s});
    row("a value for all drops each display's", [](SunReactorClient &c) {
        c.setMonitorOverride(u"a"_s, 30, 0);
        c.setMonitorOverride(u"b"_s, 40, 0);
        c.setGlobalOverride(80, 0);
    }, {u"set * 80"_s});
    row("a later display value stays beside the one for all", [](SunReactorClient &c) {
        c.setGlobalOverride(80, 0);
        c.setMonitorOverride(u"a"_s, 30, 0);
    }, {u"set * 80"_s, u"set a 30"_s});
    row("clearing the value for all keeps each display's", [](SunReactorClient &c) {
        c.setMonitorOverride(u"a"_s, 30, 0);
        c.clearGlobalOverride();
    }, {u"set a 30"_s, u"clear * global"_s});
    row("clearing everything drops each display's", [](SunReactorClient &c) {
        c.setMonitorOverride(u"a"_s, 30, 0);
        c.clearAllOverrides();
    }, {u"clear *"_s});
    row("clearing less does not replace clearing everything", [](SunReactorClient &c) {
        c.clearAllOverrides();
        c.clearGlobalOverride();
    }, {u"clear *"_s, u"clear * global"_s});
    row("resume replaces pause", [](SunReactorClient &c) {
        c.suspend(0);
        c.resume();
    }, {u"resume"_s});
    row("pause replaces resume", [](SunReactorClient &c) {
        c.resume();
        c.suspend(0);
    }, {u"suspend"_s});
    row("resume drops the values it would end", [](SunReactorClient &c) {
        c.setMonitorOverride(u"a"_s, 30, 0);
        c.setGlobalOverride(80, 0);
        c.resume();
    }, {u"resume"_s});
    row("unrelated commands stay", [](SunReactorClient &c) {
        c.setMonitorLimits(u"a"_s, 10, 90);
        c.setMonitorOverride(u"a"_s, 30, 0);
    }, {u"set_monitor_limits"_s, u"set a 30"_s});
}

void TestSunReactorClient::testQueueKeepsOnlyTheNewestWish()
{
    using Commands = std::function<void(SunReactorClient &)>;
    QFETCH(Commands, commands);
    QFETCH(QStringList, waiting);

    SunReactorClient client(m_socketPath);
    client.ping(); // goes in flight, so what follows waits
    client.m_requestQueue.clear();
    commands(client);

    QStringList queued;
    for (const SunReactorClient::QueuedRequest &request : std::as_const(client.m_requestQueue)) {
        queued << describe(request.object);
    }
    QCOMPARE(queued, waiting);
}

void TestSunReactorClient::testFullQueueDropsTheOldestAndSaysSo()
{
    SunReactorClient client(m_socketPath);
    client.ping();
    client.m_requestQueue.clear();
    for (int i = 0; i < 17; ++i) {
        client.setMonitorOverride(u"m%1"_s.arg(i), i, 0);
    }
    QCOMPARE(client.m_requestQueue.size(), 16);
    QCOMPARE(describe(client.m_requestQueue.first().object), u"set m1 1"_s);
    QCOMPARE(describe(client.m_requestQueue.last().object), u"set m16 16"_s);
    QCOMPARE(client.lastErrorCode(), u"queue_full"_s);
}

void TestSunReactorClient::testRetryNeverPushesOutAWaitingCommand()
{
    SunReactorClient client(m_socketPath);
    client.ping();
    client.m_requestQueue.clear();
    for (int i = 0; i < 16; ++i) {
        client.setMonitorOverride(u"m%1"_s.arg(i), i, 0);
    }
    QVERIFY(!client.prependRequest({client.request(u"ping"_s), 0, 0}));
    QCOMPARE(client.m_requestQueue.size(), 16);
    QCOMPARE(describe(client.m_requestQueue.first().object), u"set m0 0"_s);
    QCOMPARE(describe(client.m_requestQueue.last().object), u"set m15 15"_s);
}

void TestSunReactorClient::testDimmingAlreadySentIsNotRewritten()
{
    serveWithDelay([](const QJsonObject &request) {
        return request.value(u"request"_s).toString() == u"status"_s ? envelope(u"status"_s, {{u"status"_s, QJsonObject{}}})
                                                                     : envelope(u"ack"_s);
    }, u"set_cloud_dimming"_s, 200);
    SunReactorClient client(m_socketPath);
    client.setCloudDimming(10);
    QTRY_COMPARE(countRequests(u"set_cloud_dimming"_s), 1); // written and received
    client.setCloudDimming(20);
    QTRY_COMPARE(countRequests(u"set_cloud_dimming"_s), 2);
}

void TestSunReactorClient::testNewerValueForAllDisplaysEndsARefusedOne()
{
    int refusals = 1;
    serveBusy(&refusals);
    SunReactorClient client(m_socketPath);
    QTRY_VERIFY(client.isConnected());
    client.setMonitorOverride(u"a"_s, 30, 0);
    QTRY_VERIFY(client.retrying());
    client.setGlobalOverride(80, 0);
    QVERIFY(!client.retrying());
    QTRY_COMPARE(countRequests(u"set_override"_s), 2);
    QTest::qWait(1500); // past the retry interval
    QCOMPARE(countRequests(u"set_override"_s), 2);
}

void TestSunReactorClient::testRefusedCommandGoesBeforeANewerOne()
{
    int refusals = 1;
    serveBusy(&refusals);
    SunReactorClient client(m_socketPath);
    QTRY_VERIFY(client.isConnected());
    client.setGlobalOverride(80, 0);
    QTRY_VERIFY(client.retrying());
    client.setMonitorOverride(u"a"_s, 30, 0);
    QTRY_COMPARE(countRequests(u"set_override"_s), 3);
    QTest::qWait(1500);
    QStringList sent;
    for (const QJsonObject &request : std::as_const(m_received)) {
        if (request.value(u"request"_s).toString() == u"set_override"_s) {
            sent << describe(request);
        }
    }
    // Sent after "a 30", the retried value for all displays would undo it.
    QCOMPARE(sent, (QStringList{u"set * 80"_s, u"set * 80"_s, u"set a 30"_s}));
}

// "All" is on the wire, the user moves one display before the daemon's "busy"
// arrives: the retried "All" must not overtake, and end, the newer value.
void TestSunReactorClient::testValueSetWhileAllIsStillUnansweredGoesLast()
{
    int refusals = 1;
    serveBusy(&refusals);
    SunReactorClient client(m_socketPath);
    client.m_busyRetryTimer->setInterval(50);
    QTRY_VERIFY(client.isConnected() && !client.isBusy());
    client.setGlobalOverride(80, 0);
    client.setMonitorOverride(u"a"_s, 30, 0);
    QTRY_COMPARE(countRequests(u"set_override"_s), 3);
    QStringList sent;
    for (const QJsonObject &request : std::as_const(m_received)) {
        if (request.value(u"request"_s).toString() == u"set_override"_s) {
            sent << describe(request);
        }
    }
    QCOMPARE(sent, (QStringList{u"set * 80"_s, u"set * 80"_s, u"set a 30"_s}));
}

void TestSunReactorClient::testRefusedCommandWithANewerOneWaitingIsNotHeld()
{
    int refusals = 1;
    serveBusy(&refusals);
    SunReactorClient client(m_socketPath);
    client.m_busyRetryTimer->setInterval(20);
    QTRY_VERIFY(client.isConnected() && !client.isBusy());
    client.setMonitorOverride(u"a"_s, 30, 0);
    client.setMonitorOverride(u"a"_s, 50, 0);
    QTRY_COMPARE(countRequests(u"set_override"_s), 2);
    QTest::qWait(200);
    QVERIFY(!client.retrying());
    QCOMPARE(countRequests(u"set_override"_s), 2); // the old value never comes back
}

void TestSunReactorClient::testHeldCommandIsQueuedOnce()
{
    int refusals = 1;
    serveBusy(&refusals);
    SunReactorClient client(m_socketPath);
    client.m_busyRetryTimer->setInterval(60000);
    QTRY_VERIFY(client.isConnected() && !client.isBusy());
    client.setMonitorOverride(u"a"_s, 30, 0);
    QTRY_VERIFY(client.retrying() && !client.isBusy());
    client.ping(); // in flight, so the rest waits
    client.m_requestQueue.clear();
    client.queueHeld();
    client.queueHeld();
    QCOMPARE(client.m_requestQueue.size(), 1);
}

void TestSunReactorClient::testStatusPollsCoalesce()
{
    SunReactorClient client(m_socketPath);
    client.ping();
    client.m_requestQueue.clear();
    client.queryStatus();
    client.queryStatus();
    QCOMPARE(client.m_requestQueue.size(), 1);
}

// Offline, a command made since the daemon went is only good for one reconnect
// wait; one made before it lasts until it is too old.
void TestSunReactorClient::testOfflineCommandExpiresWithItsBackoffWindow()
{
    SunReactorClient client(m_socketPath);
    client.ping();
    client.m_requestQueue.clear();
    QTest::qWait(400);
    client.setConnected(false);
    const qint64 now = client.m_elapsed.elapsed();
    client.m_disconnectedAtMs = now - 310;
    client.m_lastBackoffWindowMs = 250;
    const auto command = [&client](const QString &id) {
        QJsonObject request = client.request(u"set_override"_s);
        request[u"monitor_id"_s] = id;
        return request;
    };
    client.m_requestQueue.clear(); // a status poll may have queued meanwhile
    client.m_requestQueue.enqueue({command(u"before"_s), now - 320, 0});
    client.m_requestQueue.enqueue({command(u"since"_s), now - 300, 0});
    client.pruneStaleMutatingRequests();
    QCOMPARE(client.m_requestQueue.size(), 1);
    QCOMPARE(client.m_requestQueue.first().object.value(u"monitor_id"_s).toString(), u"before"_s);
}

void TestSunReactorClient::testVersionMismatchWaitsAMinute()
{
    SunReactorClient client(m_socketPath);
    client.m_errorKind = SunReactorClient::ErrorKind::VersionMismatch;
    client.scheduleReconnect();
    QCOMPARE(client.m_reconnectTimer->interval(), 60000);
}

void TestSunReactorClient::testRefusedForGoodIsNotSentAgain()
{
    int asked = 0;
    serveWith([&asked](const QJsonObject &request) {
        if (request.value(u"request"_s).toString() != u"set_override"_s) {
            return envelope(u"status"_s, {{u"status"_s, QJsonObject{}}});
        }
        return ++asked == 1 ? errorResponse(u"busy"_s, u"waiting"_s) : errorResponse(u"nope"_s, u"no"_s);
    });
    SunReactorClient client(m_socketPath);
    client.m_busyRetryTimer->setInterval(20);
    QTRY_VERIFY(client.isConnected() && !client.isBusy());
    client.setMonitorOverride(u"a"_s, 30, 0);
    QTRY_COMPARE(asked, 2);
    QTest::qWait(200);
    QCOMPARE(asked, 2);
    QVERIFY(!client.retrying());
}

QTEST_MAIN(TestSunReactorClient)
#include "test_sunreactorclient.moc"
