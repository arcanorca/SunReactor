// Behaviour every skin must share, run against the real client and a fake daemon.
#include <QAccessible>
#include <QGuiApplication>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QLocalServer>
#include <QLocalSocket>
#include <QPointer>
#include <QQmlComponent>
#include <QQmlContext>
#include <QQmlEngine>
#include <QQuickItem>
#include <QQuickView>
#include <QRegularExpression>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QTest>

#include <algorithm>
#include <memory>

#include "i18nstub.h"

namespace {

/*! Two displays. Each status moves DP-1's applied value, so every one brings a
    new monitors array; DP-3 is the display the tests drive. Writes are kept. */
class FakeDaemon : public QObject
{
    Q_OBJECT
public:
    QString themeId;
    QString renderer;
    QList<QJsonObject> writes;
    int statuses = 0;

    explicit FakeDaemon(const QString &path)
    {
        m_server.listen(path);
        connect(&m_server, &QLocalServer::newConnection, this, [this]() {
            while (QLocalSocket *sock = m_server.nextPendingConnection()) {
                connect(sock, &QLocalSocket::readyRead, this, [this, sock]() {
                    while (sock->canReadLine()) {
                        answer(sock, QJsonDocument::fromJson(sock->readLine()).object());
                    }
                });
                connect(sock, &QLocalSocket::disconnected, sock, &QObject::deleteLater);
            }
        });
    }

    /*! The writes of one kind, oldest first. */
    QList<QJsonObject> writesOf(const QString &request) const
    {
        QList<QJsonObject> out;
        for (const QJsonObject &w : writes) {
            if (w.value(QStringLiteral("request")).toString() == request) {
                out.append(w);
            }
        }
        return out;
    }

private:
    void answer(QLocalSocket *sock, const QJsonObject &req)
    {
        const QString name = req.value(QStringLiteral("request")).toString();
        QJsonObject resp{{QStringLiteral("version"), 1}};
        if (name == QLatin1String("status")) {
            resp[QStringLiteral("response")] = name;
            resp[QStringLiteral("status")] = status();
        } else if (name == QLatin1String("day_curve")) {
            resp[QStringLiteral("response")] = name;
            resp[QStringLiteral("day_curve")] = dayCurve();
        } else {
            if (name.startsWith(QLatin1String("set_"))) {
                writes.append(req);
            }
            resp[QStringLiteral("response")] = QStringLiteral("ack");
        }
        sock->write(QJsonDocument(resp).toJson(QJsonDocument::Compact) + '\n');
        sock->flush();
    }

    static QJsonObject dayCurve()
    {
        const qint64 t0 = 1700002800;
        QJsonArray samples;
        for (int i = 0; i <= 96; ++i) {
            const int pct = 20 + (i < 48 ? i : 96 - i);
            samples.append(QJsonObject{{QStringLiteral("t"), t0 + i * 900},
                                       {QStringLiteral("pct"), pct},
                                       {QStringLiteral("pct_no_weather"), pct + 10}});
        }
        const auto entry = [&](const QString &id) {
            return QJsonObject{{QStringLiteral("monitor_id"), id},
                               {QStringLiteral("min_pct"), 20},
                               {QStringLiteral("max_pct"), 90},
                               {QStringLiteral("samples"), samples}};
        };
        return {{QStringLiteral("date"), QStringLiteral("2026-11-17")},
                {QStringLiteral("step_minutes"), 15},
                {QStringLiteral("sun"), QJsonObject{{QStringLiteral("sunrise"), t0 + 21600},
                                                    {QStringLiteral("solar_noon"), t0 + 43200},
                                                    {QStringLiteral("sunset"), t0 + 64800}}},
                {QStringLiteral("monitors"),
                 QJsonArray{entry(QStringLiteral("DP-1")), entry(QStringLiteral("DP-3"))}}};
    }

    static QJsonObject monitor(const QString &id, int percent)
    {
        return {{QStringLiteral("logical_id"), id},
                {QStringLiteral("enabled"), true},
                {QStringLiteral("last_applied_percent"), percent},
                {QStringLiteral("min_pct"), 20},
                {QStringLiteral("max_pct"), 90}};
    }

    QJsonObject status()
    {
        ++statuses;
        const QJsonObject widget{{QStringLiteral("renderer"), renderer},
                                 {QStringLiteral("density"), QStringLiteral("comfortable")}};
        return {{QStringLiteral("now_epoch_s"), 1700046000 + statuses},
                {QStringLiteral("theme"),
                 QJsonObject{{QStringLiteral("id"), themeId},
                             {QStringLiteral("name"), themeId},
                             {QStringLiteral("family"), renderer},
                             {QStringLiteral("widget"), widget}}},
                {QStringLiteral("monitors"),
                 QJsonArray{monitor(QStringLiteral("DP-1"), 30 + statuses % 20),
                            monitor(QStringLiteral("DP-3"), 50)}}};
    }

    QLocalServer m_server;
};

/*! One skin module on its own stage, fed by the fake daemon. */
struct Stage {
    QTemporaryDir dir;
    FakeDaemon daemon{dir.filePath(QStringLiteral("control.sock"))};
    I18nStub i18n;
    QQuickView view;
    QObject *client = nullptr;
    QQuickItem *module = nullptr;

    bool load(const QString &skin, const QString &file, const QString &themeId, const QString &renderer)
    {
        daemon.themeId = themeId;
        daemon.renderer = renderer;
        view.engine()->addImportPath(QStringLiteral(QML_IMPORT_DIR));
        view.rootContext()->setContextObject(&i18n);
        view.rootContext()->setContextProperty(QStringLiteral("testSocket"),
                                               dir.filePath(QStringLiteral("control.sock")));
        view.rootContext()->setContextProperty(QStringLiteral("moduleUrl"),
                                               QStringLiteral("skins/%1/%2").arg(skin, file));
        auto *component = new QQmlComponent(view.engine(), &view);
        component->setData(R"(
            import QtQuick
            import org.sunreactor.plasma
            import "engine"
            import "modules"

            Item {
                id: root
                property alias client: client
                property alias module: loader.item
                width: 342
                height: 900

                SunReactorClient { id: client; socketPath: testSocket }
                Theme { id: theme; spec: client.theme }
                ModuleSettings { id: settings }
                Loader {
                    id: loader
                    width: parent.width
                    Component.onCompleted: setSource(Qt.resolvedUrl(moduleUrl),
                                                     { theme: theme, client: client, settings: settings })
                }
            }
        )", QUrl::fromLocalFile(QStringLiteral(PLASMA_UI_DIR "/SkinStage.qml")));
        auto *root = qobject_cast<QQuickItem *>(component->create());
        if (!root) {
            qWarning() << component->errorString();
            return false;
        }
        view.setContent(component->url(), component, root);
        view.resize(342, 900);
        view.show();
        view.requestActivate();
        client = root->property("client").value<QObject *>();
        module = root->property("module").value<QQuickItem *>();
        if (file == QLatin1String("LightCycle.qml")) {
            QMetaObject::invokeMethod(client, "refreshDayCurve");
        }
        return module && QTest::qWaitForWindowExposed(&view)
            && QTest::qWaitFor([this]() { return module->property("available").toBool(); });
    }

    /*! One more status, and its monitors applied. */
    bool refresh()
    {
        QSignalSpy spy(client, SIGNAL(monitorsChanged()));
        QMetaObject::invokeMethod(client, "queryStatus");
        const bool got = spy.wait(5000);
        QTest::qWait(30);
        return got;
    }

    /*! The visible, enabled sliders, top to bottom. */
    QList<QQuickItem *> sliders() const
    {
        QList<QQuickItem *> found;
        collect(module, found);
        std::stable_sort(found.begin(), found.end(), [](QQuickItem *a, QQuickItem *b) {
            const QPointF pa = a->mapToScene({}), pb = b->mapToScene({});
            return pa.y() != pb.y() ? pa.y() < pb.y() : pa.x() < pb.x();
        });
        return found;
    }

private:
    static void collect(QQuickItem *item, QList<QQuickItem *> &found)
    {
        if (!item->isVisible()) {
            return;
        }
        QAccessibleInterface *a = QAccessible::queryAccessibleInterface(item);
        if (a && a->role() == QAccessible::Slider && item->isEnabled() && item->width() > 0) {
            found.append(item);
            return;
        }
        for (QQuickItem *child : item->childItems()) {
            collect(child, found);
        }
    }
};

/*! The scene point at fraction \a f of a slider's travel. */
QPoint along(QQuickItem *slider, double f)
{
    const bool vertical = slider->height() > slider->width() * 1.5;
    const QPointF local = vertical ? QPointF(slider->width() / 2, slider->height() * (1 - f))
                                   : QPointF(slider->width() * f, slider->height() / 2);
    return slider->mapToScene(local).toPoint();
}

/*! Press at 30 %, move to 55 % and on to 80 %, with statuses arriving between.
    "" when the drag and the focus survived, else what broke. */
QString dragThroughStatuses(Stage &stage, QQuickItem *slider, const QString &request)
{
    QPointer<QQuickItem> held(slider);
    if (slider->activeFocusOnTab()) {
        slider->forceActiveFocus(Qt::TabFocusReason);
    } else {
        stage.module->forceActiveFocus(Qt::TabFocusReason);
    }
    QTest::mousePress(&stage.view, Qt::LeftButton, {}, along(slider, 0.3));
    QPointer<QQuickItem> focused(stage.view.activeFocusItem());
    QTest::mouseMove(&stage.view, along(slider, 0.55));
    for (int i = 0; i < 3; ++i) {
        if (!stage.refresh()) {
            return QStringLiteral("no status");
        }
    }
    if (!held) {
        QTest::mouseRelease(&stage.view, Qt::LeftButton);
        return QStringLiteral("the slider was rebuilt under the pointer");
    }
    stage.daemon.writes.clear();
    const QPoint end = along(held, 0.8);
    QTest::mouseMove(&stage.view, end);
    if (!stage.refresh() || !held) {
        return QStringLiteral("the slider was rebuilt under the pointer");
    }
    QTest::mouseRelease(&stage.view, Qt::LeftButton, {}, end);
    if (!QTest::qWaitFor([&]() {
            const auto w = stage.daemon.writesOf(request);
            if (w.isEmpty()) {
                return false;
            }
            const QJsonObject &last = w.last();
            if (last.contains(QLatin1String("percent"))) {
                return last.value(QLatin1String("percent")).toInt() >= 65;
            }
            // The limit that was dragged; the other keeps the daemon's 20 or 90.
            const int min = last.value(QLatin1String("min_pct")).toInt();
            const int max = last.value(QLatin1String("max_pct")).toInt();
            return (min != 20 ? min : max) >= 65;
        }, 3000)) {
        return QStringLiteral("the write did not follow the pointer");
    }
    if (!focused || stage.view.activeFocusItem() != focused) {
        return QStringLiteral("keyboard focus moved");
    }
    return QString();
}

/*! Opens DP-3's limits, wherever this skin keeps that state. */
void openLimits(QQuickItem *module)
{
    const QVariantMap open{{QStringLiteral("DP-3"), true}};
    if (module->property("expandedLimits").isValid()) {
        module->setProperty("expandedLimits", open);
    }
    const auto children = module->findChildren<QObject *>();
    for (QObject *child : children) {
        if (child->property("expandedLimits").isValid()) {
            child->setProperty("expandedLimits", open);
        } else if (child->property("pendingLimits").isValid()) {
            child->setProperty("expanded", open);
        }
    }
}

} // namespace

class TestSkins : public QObject
{
    Q_OBJECT

private:
    void skinRows()
    {
        QTest::addColumn<QString>("themeId");
        QTest::addColumn<QString>("renderer");
        const auto row = [](const char *skin, const char *themeId, const char *renderer) {
            QTest::newRow(skin) << QString::fromLatin1(themeId) << QString::fromLatin1(renderer);
        };
        row("native", "breeze", "native");
        row("pixel", "handheld", "pixel");
        row("instrument", "braun", "vector");
        row("terminal", "dracula", "terminal");
        for (const char *name : {"casiodigital", "cyberpunk", "hackergreen", "macos", "nds", "nothing",
                                 "ps3", "synthwave84", "wii", "winxp", "xbox360"}) {
            row(name, name, "vector");
        }
    }

private Q_SLOTS:
    void init()
    {
        QTest::failOnWarning(QRegularExpression(QStringLiteral("TypeError|ReferenceError|Binding loop")));
    }

    void curveScrubs_data() { skinRows(); }
    void curveScrubs()
    {
        if (qstrcmp(QTest::currentDataTag(), "casiodigital") == 0 || qstrcmp(QTest::currentDataTag(), "winxp") == 0) {
            QSKIP("this chart has no cursor");
        }
        QFETCH(QString, themeId);
        QFETCH(QString, renderer);
        Stage stage;
        QVERIFY(stage.load(QString::fromLatin1(QTest::currentDataTag()), QStringLiteral("LightCycle.qml"),
                           themeId, renderer));
        QTest::qWait(400);
        const QImage still = stage.view.grabWindow();
        // The pointer somewhere over the plot moves a cursor or a readout.
        bool moved = false;
        const qreal h = stage.module->height();
        for (int row = 1; row < 10 && !moved; ++row) {
            QTest::mouseMove(&stage.view, QPoint(240, int(h * row / 10)));
            QTest::mouseMove(&stage.view, QPoint(250, int(h * row / 10)));
            QTest::qWait(60);
            moved = stage.view.grabWindow() != still;
        }
        QVERIFY2(moved, "nothing followed the pointer");
    }

    void dragSurvivesStatuses_data() { skinRows(); }
    void dragSurvivesStatuses()
    {
        QFETCH(QString, themeId);
        QFETCH(QString, renderer);
        Stage stage;
        QVERIFY(stage.load(QString::fromLatin1(QTest::currentDataTag()), QStringLiteral("Displays.qml"),
                           themeId, renderer));
        QVERIFY(stage.refresh());
        const auto sliders = stage.sliders();
        QVERIFY2(!sliders.isEmpty(), "no slider found");
        const QString broke = dragThroughStatuses(stage, sliders.last(), QStringLiteral("set_override"));
        QVERIFY2(broke.isEmpty(), qPrintable(broke));
    }

    void limitsSurviveStatuses_data() { skinRows(); }
    void limitsSurviveStatuses()
    {
        QFETCH(QString, themeId);
        QFETCH(QString, renderer);
        Stage stage;
        QVERIFY(stage.load(QString::fromLatin1(QTest::currentDataTag()), QStringLiteral("Displays.qml"),
                           themeId, renderer));
        const int closed = stage.sliders().size();
        openLimits(stage.module);
        QTest::qWait(400);
        QVERIFY(stage.refresh());
        const auto sliders = stage.sliders();
        QVERIFY2(sliders.size() > closed || renderer == QLatin1String("terminal") || themeId == QLatin1String("hackergreen"),
                 "the limits did not open");
        // The last slider is a limit of DP-3, the last row.
        const QString broke = dragThroughStatuses(stage, sliders.last(), QStringLiteral("set_monitor_limits"));
        QVERIFY2(broke.isEmpty(), qPrintable(broke));
    }
};

QTEST_MAIN(TestSkins)
#include "test_skins.moc"
