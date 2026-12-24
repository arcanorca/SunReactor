#include <QCoreApplication>
#include <QFont>
#include <QGuiApplication>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QLocalServer>
#include <QLocalSocket>
#include <QQmlComponent>
#include <QQmlContext>
#include <QQmlEngine>
#include <QQuickItem>
#include <QQuickView>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QTest>
#include <limits>
#include <QElapsedTimer>
#include <QTimer>

#include <cmath>

class DesktopMockDaemon : public QObject
{
    Q_OBJECT

public:
    explicit DesktopMockDaemon(const QString &socketPath, QObject *parent = nullptr)
        : QObject(parent)
    {
        QLocalServer::removeServer(socketPath);
        m_listening = m_server.listen(socketPath);
        connect(&m_server, &QLocalServer::newConnection, this, [this]() {
            while (QLocalSocket *sock = m_server.nextPendingConnection()) {
                connect(sock, &QLocalSocket::readyRead, this, [this, sock]() {
                    const QByteArray raw = sock->readAll();
                    const QJsonObject req = QJsonDocument::fromJson(raw).object();
                    const QString name = req.value(QStringLiteral("request")).toString();
                    QJsonObject resp;
                    resp[QStringLiteral("version")] = 1;
                    if (name == QStringLiteral("status")) {
                        resp[QStringLiteral("response")] = QStringLiteral("status");
                        resp[QStringLiteral("status")] = statusPayload();
                    } else if (name == QStringLiteral("day_curve")) {
                        resp[QStringLiteral("response")] = QStringLiteral("day_curve");
                        resp[QStringLiteral("day_curve")] = dayCurvePayload();
                    } else {
                        resp[QStringLiteral("response")] = QStringLiteral("ack");
                    }
                    sock->write(QJsonDocument(resp).toJson(QJsonDocument::Compact) + '\n');
                    sock->flush();
                });
                connect(sock, &QLocalSocket::disconnected, sock, &QObject::deleteLater);
            }
        });
    }

    bool isListening() const { return m_listening; }

    void setM1Percent(int pct) { m_m1Percent = pct; }
    void setCompactBrightness(bool compact) { m_compactBrightness = compact; }
    void setTheme(const QString &id, const QString &family, const QString &renderer)
    {
        m_themeId = id;
        m_family = family;
        m_renderer = renderer;
    }

private:
    QJsonObject statusPayload() const
    {
        QJsonObject palette;
        palette[QStringLiteral("bg")] = QStringLiteral("#161616");
        palette[QStringLiteral("fg")] = QStringLiteral("#f2f2f0");
        palette[QStringLiteral("accent")] = QStringLiteral("#ff5500");
        palette[QStringLiteral("secondary_accent")] = QStringLiteral("#f0b01e");
        palette[QStringLiteral("border_active")] = QStringLiteral("#ff5500");
        palette[QStringLiteral("border_inactive")] = QStringLiteral("#404040");
        palette[QStringLiteral("text_muted")] = QStringLiteral("#8a8781");
        palette[QStringLiteral("success")] = QStringLiteral("#248a3d");
        palette[QStringLiteral("warning")] = QStringLiteral("#d97706");
        palette[QStringLiteral("error")] = QStringLiteral("#dc2626");

        QJsonObject widget;
        widget[QStringLiteral("renderer")] = m_renderer;
        widget[QStringLiteral("font")] = QStringLiteral("sans");
        widget[QStringLiteral("density")] = QStringLiteral("comfortable");
        widget[QStringLiteral("border")] = QStringLiteral("line");
        widget[QStringLiteral("radius")] = 4;
        widget[QStringLiteral("glow")] = 0.0;
        widget[QStringLiteral("modules")] = m_compactBrightness
            ? QJsonArray{QStringLiteral("displays"), QStringLiteral("weather"), QStringLiteral("forecast"), QStringLiteral("suntimes")}
            : QJsonArray{QStringLiteral("telemetry"), QStringLiteral("curve"), QStringLiteral("displays"),
                         QStringLiteral("automation"), QStringLiteral("weather"), QStringLiteral("forecast"),
                         QStringLiteral("suntimes")};

        QJsonObject theme;
        theme[QStringLiteral("id")] = m_themeId;
        theme[QStringLiteral("name")] = m_themeId;
        theme[QStringLiteral("family")] = m_family;
        theme[QStringLiteral("palette")] = palette;
        theme[QStringLiteral("widget")] = widget;

        QJsonObject m1;
        m1[QStringLiteral("logical_id")] = QStringLiteral("DP-3");
        m1[QStringLiteral("enabled")] = true;
        m1[QStringLiteral("last_applied_percent")] = m_m1Percent;
        m1[QStringLiteral("min_pct")] = 15;
        m1[QStringLiteral("max_pct")] = 85;

        QJsonObject m2;
        m2[QStringLiteral("logical_id")] = QStringLiteral("DP-1");
        m2[QStringLiteral("enabled")] = true;
        m2[QStringLiteral("last_applied_percent")] = 60;
        m2[QStringLiteral("min_pct")] = 20;
        m2[QStringLiteral("max_pct")] = 90;

        QJsonObject details;
        details[QStringLiteral("feels_like")] = 14.0;
        details[QStringLiteral("humidity_percent")] = 62;
        details[QStringLiteral("wind_speed_mps")] = 3.4;
        QJsonObject airQuality;
        airQuality[QStringLiteral("us_aqi")] = 42;
        details[QStringLiteral("air_quality")] = airQuality;

        QJsonArray forecast;
        for (int i = 0; i < 6; ++i) {
            QJsonObject pt;
            pt[QStringLiteral("dt_epoch_s")] = 1700046000 + (i + 1) * 3600;
            pt[QStringLiteral("temperature")] = 15.0 - i;
            pt[QStringLiteral("condition")] = QStringLiteral("partly_cloudy");
            pt[QStringLiteral("day_phase")] = QStringLiteral("day");
            pt[QStringLiteral("cloud_cover_percent")] = 40 + i * 8;
            forecast.append(pt);
        }

        QJsonObject weather;
        weather[QStringLiteral("enabled")] = true;
        weather[QStringLiteral("state")] = QStringLiteral("ok");
        weather[QStringLiteral("condition")] = QStringLiteral("partly_cloudy");
        weather[QStringLiteral("day_phase")] = QStringLiteral("day");
        weather[QStringLiteral("temperature")] = 15.2;
        weather[QStringLiteral("multiplier")] = 0.88;
        weather[QStringLiteral("cloud_cover_percent")] = 45;
        weather[QStringLiteral("details")] = details;
        weather[QStringLiteral("forecast")] = forecast;

        QJsonObject status;
        status[QStringLiteral("now_epoch_s")] = 1700046000;
        status[QStringLiteral("sunrise_epoch_s")] = 1700024400;
        status[QStringLiteral("sunset_epoch_s")] = 1700060400;
        status[QStringLiteral("theme")] = theme;
        status[QStringLiteral("monitors")] = m_compactBrightness ? QJsonArray{m1} : QJsonArray{m1, m2};
        status[QStringLiteral("weather")] = weather;
        return status;
    }

    static QJsonObject dayCurvePayload()
    {
        QJsonArray samples;
        const qint64 t0 = 1700002800;
        for (int i = 0; i < 96; ++i) {
            QJsonObject s;
            s[QStringLiteral("t")] = t0 + i * 900;
            const int pct = (i >= 24 && i <= 64) ? 55 : 15;
            s[QStringLiteral("pct")] = pct;
            s[QStringLiteral("pct_no_weather")] = pct + 10;
            samples.append(s);
        }
        QJsonObject m1;
        m1[QStringLiteral("monitor_id")] = QStringLiteral("DP-3");
        m1[QStringLiteral("min_pct")] = 15;
        m1[QStringLiteral("max_pct")] = 85;
        m1[QStringLiteral("samples")] = samples;
        QJsonObject sun;
        sun[QStringLiteral("sunrise")] = 1700024400;
        sun[QStringLiteral("solar_noon")] = 1700042400;
        sun[QStringLiteral("sunset")] = 1700060400;
        QJsonObject curve;
        curve[QStringLiteral("date")] = QStringLiteral("2026-11-17");
        curve[QStringLiteral("step_minutes")] = 15;
        curve[QStringLiteral("sun")] = sun;
        curve[QStringLiteral("monitors")] = QJsonArray{m1};
        return curve;
    }

    QLocalServer m_server;
    bool m_listening = false;
    int m_m1Percent = 55;
    bool m_compactBrightness = false;
    QString m_themeId = QStringLiteral("braun");
    QString m_family = QStringLiteral("instrument");
    QString m_renderer = QStringLiteral("vector");
};

class DesktopI18nStub : public QObject
{
    Q_OBJECT
public:
    using QObject::QObject;
    Q_INVOKABLE QString i18nd(const QString &, const QString &text,
                              const QVariant &a1 = {}, const QVariant &a2 = {},
                              const QVariant &a3 = {}) const
    {
        return formatArgs(text, a1, a2, a3);
    }
    Q_INVOKABLE QString i18ndc(const QString &, const QString &, const QString &text,
                               const QVariant &a1 = {}, const QVariant &a2 = {},
                               const QVariant &a3 = {}) const
    {
        return formatArgs(text, a1, a2, a3);
    }
    Q_INVOKABLE QString i18ndp(const QString &, const QString &singular, const QString &plural,
                               int n, const QVariant &a1 = {}, const QVariant &a2 = {}) const
    {
        return formatArgs(n == 1 ? singular : plural, n, a1, a2);
    }

private:
    static QString formatArgs(const QString &text, const QVariant &a1,
                              const QVariant &a2, const QVariant &a3)
    {
        QString out = text;
        if (a1.isValid()) {
            out.replace(QStringLiteral("%1"), a1.toString());
        }
        if (a2.isValid()) {
            out.replace(QStringLiteral("%2"), a2.toString());
        }
        if (a3.isValid()) {
            out.replace(QStringLiteral("%3"), a3.toString());
        }
        return out;
    }
};

// Repeater delegates are reachable through the item tree only.
static QQuickItem *findItem(QQuickItem *item, const QString &name)
{
    if (item->objectName() == name) {
        return item;
    }
    for (QQuickItem *child : item->childItems()) {
        if (QQuickItem *found = findItem(child, name)) {
            return found;
        }
    }
    return nullptr;
}

class TestDesktopLayout : public QObject
{
    Q_OBJECT

private Q_SLOTS:
    void tabSwitchAutoFitsContainerAndManualAndTinyModesBehave();
    void pageGutterFollowsWhetherThePageFits_data();
    void pageGutterFollowsWhetherThePageFits();
};

// The layout tests wait for what they are about to check, not for a time: on a
// loaded machine everything arrives late. The limit is only there to fail.
constexpr int kPatienceMs = 30000;

// True once `value` has stayed the same for a quarter of a second.
template<typename Value>
static bool settles(const Value &value)
{
    QElapsedTimer still;
    qreal last = std::numeric_limits<qreal>::quiet_NaN();
    return QTest::qWaitFor([&]() {
        const qreal now = value();
        if (now != last) {
            last = now;
            still.start();
            return false;
        }
        return still.elapsed() >= 250;
    }, kPatienceMs);
}

void TestDesktopLayout::tabSwitchAutoFitsContainerAndManualAndTinyModesBehave()
{
    QGuiApplication::setFont(QFont(QStringLiteral("Inter"), 12));
    QTemporaryDir tmpDir;
    QVERIFY(tmpDir.isValid());
    const QString sockPath = tmpDir.filePath(QStringLiteral("control.sock"));
    DesktopMockDaemon daemon(sockPath);
    QVERIFY(daemon.isListening());

    DesktopI18nStub i18nStub;
    QQuickView view;
    view.engine()->addImportPath(QStringLiteral(QML_IMPORT_DIR));
    view.rootContext()->setContextObject(&i18nStub);
    view.rootContext()->setContextProperty(QStringLiteral("testSocketPath"), sockPath);
    view.setResizeMode(QQuickView::SizeViewToRootObject);
    view.resize(1200, 1000);

    const QString uiDir = QStringLiteral(PLASMA_UI_DIR);
    const QByteArray qml = R"(
        import QtQuick
        import QtQuick.Layouts
        import org.kde.plasma.private.containmentlayoutmanager as ContainmentLayoutManager
        import org.sunreactor.plasma

        Item {
            id: stage
            width: 1200
            height: 1000

            property alias client: client
            property alias desktopLayout: desktopLayout
            property alias container: container
            property alias desktopRep: desktopRep

            function resizeContainer(w: real, h: real): void {
                desktopLayout.editMode = true;
                container.editMode = true;
                desktopLayout.releaseSpace(container);
                container.width = w;
                container.height = h;
                desktopLayout.positionItem(container);
            }

            SunReactorClient {
                id: client
                socketPath: testSocketPath
                popupOpen: true
            }

            ContainmentLayoutManager.AppletsLayout {
                id: desktopLayout
                anchors.fill: parent
                cellWidth: 16
                cellHeight: 16
                minimumItemWidth: 48
                minimumItemHeight: 48

                ContainmentLayoutManager.ItemContainer {
                    id: container
                    key: "sunreactor-live-test"
                    x: 96
                    y: 64
                    width: 480
                    height: 352

                    Layout.minimumWidth: desktopRep.Layout.minimumWidth
                    Layout.minimumHeight: desktopRep.Layout.minimumHeight
                    Layout.preferredWidth: desktopRep.Layout.preferredWidth
                    Layout.preferredHeight: desktopRep.Layout.preferredHeight

                    contentItem: DesktopRepresentation {
                        id: desktopRep
                        client: client
                    }

                    Binding {
                        target: desktopRep
                        property: "width"
                        value: container.contentWidth
                    }
                    Binding {
                        target: desktopRep
                        property: "height"
                        value: container.contentHeight
                    }
                }
            }
        }
    )";

    QQmlComponent comp(view.engine());
    comp.setData(qml, QUrl::fromLocalFile(uiDir + QStringLiteral("/_test_desktop_host.qml")));
    QVERIFY2(comp.isReady(), qPrintable(comp.errorString()));
    QObject *rootObj = comp.create();
    QVERIFY(rootObj != nullptr);
    view.setContent(QUrl(), &comp, rootObj);
    view.show();
    QVERIFY(QTest::qWaitForWindowExposed(&view));

    QObject *client = rootObj->property("client").value<QObject *>();
    QQuickItem *layoutItem = rootObj->property("desktopLayout").value<QQuickItem *>();
    QQuickItem *container = rootObj->property("container").value<QQuickItem *>();
    QQuickItem *desktopRep = rootObj->property("desktopRep").value<QQuickItem *>();
    QVERIFY(client && layoutItem && container && desktopRep);

    QTRY_VERIFY_WITH_TIMEOUT(client->property("isConnected").toBool(), kPatienceMs);
    QTRY_VERIFY_WITH_TIMEOUT(desktopRep->property("shownPage").toString() == QStringLiteral("brightness"), kPatienceMs);

    // The host follows the popup's height a moment later.
    const auto follows = [container, desktopRep]() {
        const auto fits = [container, desktopRep]() {
            const qreal popupH = desktopRep->property("popupHeight").toReal();
            return container->height() >= std::floor(popupH) && container->height() - popupH < 16.0;
        };
        return QTest::qWaitFor(fits, kPatienceMs) && settles([container]() { return container->height(); }) && fits();
    };
    QVERIFY(follows());

    // 1. Brightness page fits container height with zero bottom gap and 1:1 scale.
    QQuickItem *fullChild = nullptr;
    for (QQuickItem *ch : desktopRep->childItems()) {
        if (ch && ch->property("desktopEmbedded").toBool()) {
            fullChild = ch;
            break;
        }
    }
    QVERIFY(fullChild != nullptr);
    QCOMPARE(fullChild->scale(), 1.0);
    QVERIFY(!desktopRep->property("isCompact").toBool());

    const qreal brightnessPopupH = desktopRep->property("popupHeight").toReal();
    const qreal brightnessContainerH = container->height();
    const qreal initialWidth = container->width();
    QVERIFY(brightnessContainerH >= std::floor(brightnessPopupH));
    QVERIFY(brightnessContainerH - brightnessPopupH < 16.0);

    // 2. Switch to Weather tab: desktop container auto-fits Weather while keeping width.
    QMetaObject::invokeMethod(desktopRep, "showPage", Q_ARG(QString, QStringLiteral("weather")));
    QTRY_COMPARE_WITH_TIMEOUT(desktopRep->property("shownPage").toString(), QStringLiteral("weather"), kPatienceMs);
    QTRY_VERIFY_WITH_TIMEOUT(container->height() != brightnessContainerH, kPatienceMs);
    QVERIFY(follows());

    const qreal weatherPopupH = desktopRep->property("popupHeight").toReal();
    const qreal weatherContainerH = container->height();
    QVERIFY(weatherContainerH >= std::floor(weatherPopupH));
    QVERIFY(weatherContainerH - weatherPopupH < 16.0);
    QCOMPARE(container->width(), initialWidth);

    // 3. Switch back to Brightness: container grows back to Brightness height with zero gap.
    QMetaObject::invokeMethod(desktopRep, "showPage", Q_ARG(QString, QStringLiteral("brightness")));
    QTRY_COMPARE_WITH_TIMEOUT(desktopRep->property("shownPage").toString(), QStringLiteral("brightness"), kPatienceMs);
    QTRY_VERIFY_WITH_TIMEOUT(std::abs(container->height() - brightnessContainerH) <= 16.0, kPatienceMs);

    // 3b. Compact Brightness (1 monitor) -> Weather: container auto-grows upwards in height!
    daemon.setCompactBrightness(true);
    QMetaObject::invokeMethod(client, "runOnce", Q_ARG(bool, false));
    QTRY_VERIFY_WITH_TIMEOUT(container->height() < weatherContainerH, kPatienceMs);
    QVERIFY(follows());
    const qreal compactBrightnessH = container->height();
    QMetaObject::invokeMethod(desktopRep, "showPage", Q_ARG(QString, QStringLiteral("weather")));
    QTRY_COMPARE_WITH_TIMEOUT(desktopRep->property("shownPage").toString(), QStringLiteral("weather"), kPatienceMs);
    QTRY_VERIFY_WITH_TIMEOUT(container->height() > compactBrightnessH, kPatienceMs);
    QVERIFY(follows());

    // 4. Manual resize: wider + shorter scrollable box keeps 1:1 scale and resists background updates.
    QMetaObject::invokeMethod(rootObj, "resizeContainer", Q_ARG(double, 560.0), Q_ARG(double, 256.0));
    QTRY_COMPARE_WITH_TIMEOUT(fullChild->width(), 560.0, kPatienceMs);
    QTRY_COMPARE_WITH_TIMEOUT(fullChild->height(), 256.0, kPatienceMs);
    QVERIFY(!desktopRep->property("isCompact").toBool());
    QCOMPARE(fullChild->scale(), 1.0);
    QVERIFY(desktopRep->property("userCustomHeight").toBool());

    daemon.setM1Percent(72);
    QSignalSpy updates(client, SIGNAL(monitorsChanged()));
    QMetaObject::invokeMethod(client, "runOnce", Q_ARG(bool, false));
    QTRY_VERIFY_WITH_TIMEOUT(!updates.isEmpty(), kPatienceMs);
    QVERIFY(settles([container]() { return container->height(); }));
    QCOMPARE(container->height(), 256.0);

    // 5. Tiny resize: collapses cleanly to DesktopCompactTile and deactivates FullRepresentation.
    QMetaObject::invokeMethod(rootObj, "resizeContainer", Q_ARG(double, 80.0), Q_ARG(double, 80.0));
    QTRY_VERIFY_WITH_TIMEOUT(desktopRep->property("isCompact").toBool(), kPatienceMs);
    QTRY_VERIFY_WITH_TIMEOUT(!fullChild->isVisible(), kPatienceMs);
    QVERIFY(fullChild->property("desktopCompact").toBool());
    QCOMPARE(container->width(), 80.0);
    QCOMPARE(container->height(), 80.0);
}

void TestDesktopLayout::pageGutterFollowsWhetherThePageFits_data()
{
    QTest::addColumn<QString>("themeId");
    QTest::addColumn<QString>("family");
    QTest::addColumn<QString>("renderer");
    QTest::addColumn<QString>("page");
    QTest::newRow("instrument, brightness") << "braun" << "instrument" << "vector" << "brightness";
    QTest::newRow("instrument, weather") << "braun" << "instrument" << "vector" << "weather";
    QTest::newRow("native, brightness") << "adwaita" << "desktop" << "native" << "brightness";
    QTest::newRow("pixel, brightness") << "handheld" << "pixel" << "pixel" << "brightness";
}

// A page that fits has no gutter and equal side margins, a page that scrolls has
// the gutter, a popup that was short only while growing keeps none, and no
// height makes the two alternate. Status updates leave a gutter alone, and one
// pixel of overflow is enough for it: the scrollbar already shows then.
void TestDesktopLayout::pageGutterFollowsWhetherThePageFits()
{
    QFETCH(QString, themeId);
    QFETCH(QString, family);
    QFETCH(QString, renderer);
    QFETCH(QString, page);

    QGuiApplication::setFont(QFont(QStringLiteral("Inter"), 10));
    QTemporaryDir tmpDir;
    QVERIFY(tmpDir.isValid());
    const QString sockPath = tmpDir.filePath(QStringLiteral("control.sock"));
    DesktopMockDaemon daemon(sockPath);
    QVERIFY(daemon.isListening());
    daemon.setTheme(themeId, family, renderer);

    DesktopI18nStub i18nStub;
    QQuickView view;
    view.engine()->addImportPath(QStringLiteral(QML_IMPORT_DIR));
    view.rootContext()->setContextObject(&i18nStub);
    view.rootContext()->setContextProperty(QStringLiteral("testSocketPath"), sockPath);
    view.resize(500, 1400);

    const QByteArray qml = R"(
        import QtQuick
        import org.sunreactor.plasma

        Item {
            width: 500
            height: 1400
            property alias client: client
            property alias popup: popup

            SunReactorClient {
                id: client
                socketPath: testSocketPath
                popupOpen: true
            }

            FullRepresentation {
                id: popup
                client: client
                desktopEmbedded: true
                width: popupWidth
                height: 1300
            }
        }
    )";

    QQmlComponent comp(view.engine());
    comp.setData(qml, QUrl::fromLocalFile(QStringLiteral(PLASMA_UI_DIR) + QStringLiteral("/_test_gutter_host.qml")));
    QVERIFY2(comp.isReady(), qPrintable(comp.errorString()));
    QObject *rootObj = comp.create();
    QVERIFY(rootObj != nullptr);
    view.setContent(QUrl(), &comp, rootObj);
    view.show();
    QVERIFY(QTest::qWaitForWindowExposed(&view));

    QObject *client = rootObj->property("client").value<QObject *>();
    QQuickItem *popup = rootObj->property("popup").value<QQuickItem *>();
    QVERIFY(client && popup);
    QTRY_VERIFY_WITH_TIMEOUT(client->property("isConnected").toBool(), kPatienceMs);
    popup->setProperty("currentPage", page);

    QQuickItem *column = findItem(popup, QStringLiteral("pageColumn-") + page);
    QVERIFY(column != nullptr);
    const auto gutter = [popup]() { return popup->property("gutter").toReal(); };
    const auto left = [popup, column]() { return column->mapToItem(popup, QPointF(0, 0)).x(); };
    const auto right = [popup, column, left]() { return popup->width() - left() - column->width(); };
    const auto needed = [popup]() {
        return popup->property("headerHeight").toReal() + popup->property("pageHeight").toReal()
            + popup->property("chromeHeight").toReal();
    };

    QVERIFY(settles(needed));
    const qreal fits = std::ceil(needed()) + 40;

    // 1. The page fits.
    popup->setHeight(fits);
    QVERIFY(settles(needed));
    QTRY_COMPARE_WITH_TIMEOUT(gutter(), 0.0, kPatienceMs);
    QTRY_COMPARE_WITH_TIMEOUT(right(), left(), kPatienceMs);

    // 2. The page scrolls.
    popup->setHeight(fits - 190);
    QTRY_VERIFY_WITH_TIMEOUT(gutter() > 0.0, kPatienceMs);
    QTRY_COMPARE_WITH_TIMEOUT(right(), left() + gutter(), kPatienceMs);

    // 3. The popup was short long enough to ask for the gutter, then grew.
    for (qreal h = fits - 150; h < fits; h += 40) {
        popup->setHeight(h);
        QTest::qWait(30);
    }
    popup->setHeight(fits);
    QTRY_COMPARE_WITH_TIMEOUT(gutter(), 0.0, kPatienceMs);
    QTRY_COMPARE_WITH_TIMEOUT(right(), left(), kPatienceMs);

    // 4. Around the height that just fits, the answer settles and stays.
    const QMetaProperty property = popup->metaObject()->property(popup->metaObject()->indexOfProperty("gutter"));
    for (const qreal offset : {-56.0, -41.0, -40.0, -39.0, -30.0}) {
        popup->setHeight(fits + offset);
        QVERIFY(settles(gutter));
        // Nothing to wait for here: the check is that nothing happens.
        QSignalSpy changes(popup, property.notifySignal());
        QTest::qWait(700);
        QVERIFY2(changes.isEmpty(), qPrintable(QStringLiteral("the gutter alternates at offset %1").arg(offset)));
    }

    // 5. A status update while the page scrolls.
    popup->setHeight(fits - 190);
    QTRY_VERIFY_WITH_TIMEOUT(gutter() > 0.0, kPatienceMs);
    QVERIFY(settles(gutter));
    {
        QSignalSpy changes(popup, property.notifySignal());
        QSignalSpy statuses(client, SIGNAL(monitorsChanged()));
        for (const int percent : {41, 42, 43}) {
            const qsizetype seen = statuses.size();
            daemon.setM1Percent(percent);
            QMetaObject::invokeMethod(client, "queryStatus");
            QTRY_VERIFY_WITH_TIMEOUT(statuses.size() > seen, kPatienceMs);
        }
        QVERIFY(settles(needed));
        QVERIFY2(changes.isEmpty(), "a status update reset the gutter");
    }

    // 6. One pixel short.
    popup->setHeight(fits);
    QTRY_COMPARE_WITH_TIMEOUT(gutter(), 0.0, kPatienceMs);
    QVERIFY(settles(needed));
    popup->setHeight(needed() - 1);
    QTRY_VERIFY_WITH_TIMEOUT(gutter() > 0.0, kPatienceMs);
}

QTEST_MAIN(TestDesktopLayout)
#include "test_desktop_layout.moc"
