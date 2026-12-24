// Behaviour every skin must share, run against the real client and a fake daemon.
#include <QAccessible>
#include <QGuiApplication>
#include <QIcon>
#include <QAccessible>
#include <QFileInfo>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QLocalServer>
#include <QLocalSocket>
#include <QLocale>
#include <QScopeGuard>
#include <QPointer>
#include <QQmlComponent>
#include <QQmlContext>
#include <QQmlEngine>
#include <QQuickItem>
#include <QQuickView>
#include <QRegularExpression>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QTimer>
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
    /*! Answer this late, keep what was written, and leave DP-1 still. */
    int slowMs = 0;
    /*! Refuse every write with an error. */
    bool refuse = false;
    /*! The daemon's day or night, for now and for every forecast slot. */
    QString dayPhase = QStringLiteral("day");
    /*! The sky everywhere; false for the polar days without sunrise or sunset. */
    QString condition = QStringLiteral("cloudy");
    bool sunTimes = true;
    int forecastFromHours = 1;
    /*! No display reports a brightness, as when none answers yet. */
    bool unknownBrightness = false;
    /*! No access to any display. */
    bool denied = false;
    /*! Something is set by hand. */
    bool manual = false;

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

    /*! Goes away, as a stopped daemon does. */
    void leave()
    {
        m_server.close();
        const auto sockets = m_server.findChildren<QLocalSocket *>();
        for (QLocalSocket *sock : sockets) {
            sock->abort();
        }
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
            if (name.startsWith(QLatin1String("set_")) || name == QLatin1String("clear_override")) {
                writes.append(req);
            }
            resp[QStringLiteral("response")] = QStringLiteral("ack");
            if (refuse) {
                resp[QStringLiteral("response")] = QStringLiteral("error");
                resp[QStringLiteral("code")] = QStringLiteral("internal_error");
                resp[QStringLiteral("message")] = QStringLiteral("no");
            } else if (slowMs > 0 && name == QLatin1String("set_override")) {
                // Without a monitor it is the global override: reported as
                // such, and applied to every display.
                const QString id = req.value(QStringLiteral("monitor_id")).toString();
                const int percent = req.value(QStringLiteral("percent")).toInt();
                if (id.isEmpty()) {
                    m_global = percent;
                    m_percent[QStringLiteral("DP-1")] = m_percent[QStringLiteral("DP-3")] = percent;
                } else {
                    m_percent[id] = percent;
                }
            } else if (slowMs > 0 && name == QLatin1String("set_monitor_limits")) {
                m_limits[req.value(QStringLiteral("monitor_id")).toString()] = {
                    req.value(QStringLiteral("min_pct")).toInt(), req.value(QStringLiteral("max_pct")).toInt()};
            }
        }
        const QByteArray line = QJsonDocument(resp).toJson(QJsonDocument::Compact) + '\n';
        QTimer::singleShot(slowMs, sock, [sock, line]() {
            sock->write(line);
            sock->flush();
        });
    }

    int m_global = -1;
    QHash<QString, int> m_percent;
    QHash<QString, QPair<int, int>> m_limits;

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

    QJsonObject monitor(const QString &id, int percent) const
    {
        const auto limits = m_limits.value(id, {20, 90});
        QJsonObject out{{QStringLiteral("logical_id"), id},
                        {QStringLiteral("enabled"), true},
                        {QStringLiteral("min_pct"), limits.first},
                        {QStringLiteral("max_pct"), limits.second}};
        if (denied) {
            out[QStringLiteral("state")] = QStringLiteral("unavailable");
            out[QStringLiteral("drivable")] = false;
            out[QStringLiteral("problem")] = QJsonObject{{QStringLiteral("code"), QStringLiteral("i2c_permission_denied")},
                                                         {QStringLiteral("message"), QStringLiteral("Permission denied.")}};
        } else if (!unknownBrightness) {
            out[QStringLiteral("last_applied_percent")] = m_percent.value(id, percent);
        }
        return out;
    }

    QJsonObject status()
    {
        ++statuses;
        const QJsonObject widget{{QStringLiteral("renderer"), renderer},
                                 {QStringLiteral("density"), QStringLiteral("comfortable")}};
        QJsonObject out{{QStringLiteral("now_epoch_s"), 1700046000 + statuses},
                {QStringLiteral("theme"),
                 QJsonObject{{QStringLiteral("id"), themeId},
                             {QStringLiteral("name"), themeId},
                             {QStringLiteral("family"), renderer},
                             {QStringLiteral("widget"), widget}}},
                {QStringLiteral("monitors"),
                 QJsonArray{monitor(QStringLiteral("DP-1"), slowMs > 0 ? 40 : 30 + statuses % 20),
                            monitor(QStringLiteral("DP-3"), 50)}}};
        QJsonArray forecast;
        for (int h = forecastFromHours; h < forecastFromHours + 8; ++h) {
            forecast.append(QJsonObject{{QStringLiteral("dt_epoch_s"), 1700046000 + h * 3600},
                                        {QStringLiteral("temperature"), 15 - h},
                                        {QStringLiteral("condition"), condition},
                                        {QStringLiteral("day_phase"), dayPhase}});
        }
        out[QStringLiteral("weather")] = QJsonObject{{QStringLiteral("enabled"), true},
                                                     {QStringLiteral("state"), QStringLiteral("ready")},
                                                     {QStringLiteral("temperature"), 15},
                                                     {QStringLiteral("condition"), condition},
                                                     {QStringLiteral("day_phase"), dayPhase},
                                                     {QStringLiteral("cloud_cover_percent"), 40},
                                                     {QStringLiteral("forecast"), forecast}};
        if (sunTimes) {
            out[QStringLiteral("sunrise_epoch_s")] = 1700024400;
            out[QStringLiteral("sunset_epoch_s")] = 1700067600;
        }
        if (manual) {
            out[QStringLiteral("manual_override_active")] = true;
        }
        if (m_global >= 0) {
            out[QStringLiteral("global_override_percent")] = m_global;
            out[QStringLiteral("manual_override_active")] = true;
        }
        return out;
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

    /*! Loads a skin's module; without a file, the theme's tab bar. */
    bool load(const QString &skin, const QString &file, const QString &themeId, const QString &renderer)
    {
        daemon.themeId = themeId;
        daemon.renderer = renderer;
        view.engine()->addImportPath(QStringLiteral(QML_IMPORT_DIR));
        view.rootContext()->setContextObject(&i18n);
        view.rootContext()->setContextProperty(QStringLiteral("testSocket"),
                                               dir.filePath(QStringLiteral("control.sock")));
        view.rootContext()->setContextProperty(QStringLiteral("moduleUrl"),
                                               file.isEmpty() ? QString() : QStringLiteral("skins/%1/%2").arg(skin, file));
        view.rootContext()->setContextProperty(QStringLiteral("testThemeId"), themeId);
        view.rootContext()->setContextProperty(QStringLiteral("testRenderer"), renderer);
        auto *component = new QQmlComponent(view.engine(), &view);
        component->setData(R"(
            import QtQuick
            import org.sunreactor.plasma
            import "engine"
            import "modules"
            import "modules/Modules.js" as Modules

            Item {
                id: root
                property alias client: client
                property alias module: loader.item
                /*! The last command error, worded as the popup words it. */
                property string commandError
                Connections {
                    target: client
                    function onErrorOccurred(message) {
                        root.commandError = settings.commandError(client.lastErrorCode, message);
                    }
                }
                width: 342
                height: 900

                SunReactorClient { id: client; socketPath: testSocket }
                Theme { id: theme; spec: client.theme }
                ModuleSettings { id: settings }
                Loader {
                    id: loader
                    width: parent.width
                    Component.onCompleted: moduleUrl.length > 0
                        ? setSource(Qt.resolvedUrl(moduleUrl), { theme: theme, client: client, settings: settings })
                        : setSource(Qt.resolvedUrl(Modules.tabBarSource(testThemeId, testRenderer)), { theme: theme })
                    onLoaded: if (moduleUrl.length === 0) {
                        item.tabs = [{ id: "brightness", text: "Brightness" }, { id: "weather", text: "Weather" }];
                        item.current = "brightness";
                    }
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
            // A module without the property (Automation) has nothing to wait for.
            && QTest::qWaitFor([this]() { const QVariant ready = module->property("available");
                                          // `hosted` ones are drawn by their Displays instead.
                                          return !ready.isValid() || ready.toBool() || module->property("hosted").toBool(); });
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

QImage sliderPicture(Stage &stage, QQuickItem *slider)
{
    // The middle band: the handle and the fill, without the neighbours' edges.
    const QRectF all = slider->mapRectToScene(slider->boundingRect());
    const QRect area = all.adjusted(0, all.height() / 4, 0, -all.height() / 4).toAlignedRect();
    return stage.view.grabWindow().copy(area);
}

/*! Equal but for faint glows; a handle that moved changes far more. */
bool samePicture(const QImage &a, const QImage &b)
{
    // A slider between two device pixels crops one wider or narrower.
    if (qAbs(a.width() - b.width()) > 1 || qAbs(a.height() - b.height()) > 1) {
        return false;
    }
    int changed = 0;
    for (int y = 0; y < qMin(a.height(), b.height()); ++y) {
        for (int x = 0; x < qMin(a.width(), b.width()); ++x) {
            const QRgb p = a.pixel(x, y), q = b.pixel(x, y);
            changed += qAbs(qGray(p) - qGray(q)) > 40;
        }
    }
    return changed <= 4;
}

/*! Lets go of a slider while the daemon takes 800 ms per answer: the handle
    must rest where it was left until the daemon reports that value. */
QString releaseOnSlowDaemon(Stage &stage, QQuickItem *slider, const QString &request)
{
    QPointer<QQuickItem> held(slider);
    stage.daemon.writes.clear();
    const QPoint end = along(slider, 0.7);
    QTest::mousePress(&stage.view, Qt::LeftButton, {}, along(slider, 0.4));
    QTest::mouseMove(&stage.view, end);
    QTest::mouseRelease(&stage.view, Qt::LeftButton, {}, end);
    QSignalSpy reported(stage.client, SIGNAL(monitorsChanged()));
    QList<QImage> samples;
    for (int i = 0; i < 100 && reported.isEmpty(); ++i) {
        QTest::qWait(100);
        if (held && reported.isEmpty()) {
            samples.append(sliderPicture(stage, held));
        }
        // What the poll would do.
        if (!stage.daemon.writesOf(request).isEmpty() && i % 20 == 19) {
            QMetaObject::invokeMethod(stage.client, "queryStatus");
        }
    }
    if (reported.isEmpty() || !held) {
        return QStringLiteral("the daemon's new value never arrived");
    }
    QTest::qWait(400);
    const QImage settled = sliderPicture(stage, held);
    for (int i = 0; i < samples.size(); ++i) {
        if (!samePicture(samples.at(i), settled)) {
            return QStringLiteral("the handle left the user's value %1 ms after release").arg((i + 1) * 100);
        }
    }
    return QString();
}

/*! What a screen reader is told about an item, or null. */
QAccessibleInterface *spoken(QQuickItem *item)
{
    QAccessibleInterface *face = QAccessible::queryAccessibleInterface(item);
    if (!face) {
        return nullptr;
    }
    switch (face->role()) {
    case QAccessible::Button:
    case QAccessible::CheckBox:
    case QAccessible::RadioButton:
    case QAccessible::Slider:
    case QAccessible::PageTab:
    case QAccessible::ListItem:
    case QAccessible::MenuItem:
    case QAccessible::SpinBox:
    case QAccessible::EditableText:
    case QAccessible::Link:
        return face;
    default:
        return nullptr;
    }
}

bool takesPointer(QQuickItem *item)
{
    const QByteArray type = item->metaObject()->className();
    if (type.startsWith("QQuickMouseArea")) {
        return item->property("enabled").toBool() && item->property("acceptedButtons").toInt() != 0
            && !item->property("cursorShape").isNull();
    }
    for (QObject *child : item->children()) {
        if (QByteArray(child->metaObject()->className()) == "QQuickTapHandler") {
            return child->property("enabled").toBool();
        }
    }
    return false;
}

/*! Whether Tab reaches `item`, a part of it or the thing it is part of. */
bool tabReaches(QQuickItem *item, QQuickItem *root)
{
    for (QQuickItem *up = item; up && up != root->parentItem(); up = up->parentItem()) {
        if (up->activeFocusOnTab()) {
            return true;
        }
    }
    const auto children = item->childItems();
    return std::any_of(children.begin(), children.end(), [](QQuickItem *child) { return child->activeFocusOnTab(); });
}

void audit(QQuickItem *item, QQuickItem *root, QStringList &out)
{
    if (!item->isVisible() || !item->isEnabled() || item->opacity() == 0) {
        return;
    }
    if (takesPointer(item) && item->width() > 0 && item->height() > 0) {
        QQuickItem *named = nullptr;
        for (QQuickItem *up = item; up && up != root->parentItem() && !named; up = up->parentItem()) {
            named = spoken(up) ? up : nullptr;
        }
        const QPointF at = item->mapToItem(root, QPointF(0, 0));
        const auto where = QStringLiteral("%1 %2x%3 at %4,%5")
                               .arg(QString::fromLatin1((named ? named : item)->metaObject()->className()).section(u'_', 0, 0))
                               .arg(qRound(item->width())).arg(qRound(item->height()))
                               .arg(qRound(at.x())).arg(qRound(at.y()));
        if (!named) {
            out.append(where + QStringLiteral(": no role"));
        } else {
            QAccessibleInterface *face = spoken(named);
            if (face->text(QAccessible::Name).trimmed().isEmpty()) {
                out.append(where + QStringLiteral(": no name"));
            }
            if (face->role() == QAccessible::Slider
                && (!face->valueInterface() || !face->valueInterface()->currentValue().isValid())
                && face->text(QAccessible::Description).isEmpty()) {
                out.append(where + QStringLiteral(": no value"));
            }
            if (!tabReaches(named, root)) {
                out.append(where + QStringLiteral(": not reachable by keyboard (%1)").arg(face->text(QAccessible::Name)));
            }
        }
    }
    const auto children = item->childItems();
    for (QQuickItem *child : children) {
        audit(child, root, out);
    }
}

/*! Translated text in an all-capitals face that was not capitalised with the
    user's locale: Qt's own capitals turn a Turkish i into I, not İ. */
void capsAudit(QQuickItem *item, QStringList &out)
{
    if (!item->isVisible()) {
        return;
    }
    const QString text = item->property("text").toString();
    // Only what draws: a button also carries the text it hands to its Text.
    if (QByteArray(item->metaObject()->className()).startsWith("QQuickText")
        && item->property("font").value<QFont>().capitalization() == QFont::AllUppercase
        && text.contains(QStringLiteral("§i"))) {
        out.append(text.section(QStringLiteral("§i"), 0, 0));
    }
    const auto children = item->childItems();
    for (QQuickItem *child : children) {
        capsAudit(child, out);
    }
}

/*! Whatever Tab stops at, and every slider, tab bar, tab and table, that a
    screen reader would announce without a name. */
void unnamed(QQuickItem *item, QStringList &out)
{
    if (!item->isVisible() || !item->isEnabled() || item->opacity() == 0) {
        return;
    }
    QAccessibleInterface *face = QAccessible::queryAccessibleInterface(item);
    const QAccessible::Role role = face ? face->role() : QAccessible::NoRole;
    const bool control = item->activeFocusOnTab() || role == QAccessible::Slider || role == QAccessible::PageTabList
        || role == QAccessible::PageTab || role == QAccessible::Table || role == QAccessible::List;
    if (control && item->width() > 0 && (!face || face->text(QAccessible::Name).trimmed().isEmpty())) {
        out.append(QStringLiteral("%1 %2x%3 role %4")
                       .arg(QString::fromLatin1(item->metaObject()->className()).section(u'_', 0, 0))
                       .arg(qRound(item->width())).arg(qRound(item->height())).arg(int(role)));
    }
    const auto children = item->childItems();
    for (QQuickItem *child : children) {
        unnamed(child, out);
    }
}

/*! Every weather drawing under `item`: whatever takes a condition and a night. */
void skies(QQuickItem *item, QList<bool> &nights)
{
    if (item->property("night").isValid() && !item->property("condition").toString().isEmpty()) {
        nights.append(item->property("night").toBool());
    }
    const auto children = item->childItems();
    for (QQuickItem *child : children) {
        skies(child, nights);
    }
}

/*! Every text drawn or said under `item`. */
void texts(QQuickItem *item, QStringList &drawn, QStringList &said)
{
    if (!item->isVisible() || item->opacity() == 0) {
        return;
    }
    drawn.append(item->property("text").toString());
    if (QAccessibleInterface *face = QAccessible::queryAccessibleInterface(item)) {
        said.append(face->text(QAccessible::Name) + u' ' + face->text(QAccessible::Description));
    }
    const auto children = item->childItems();
    for (QQuickItem *child : children) {
        texts(child, drawn, said);
    }
}

/*! The row model behind a display's row, found through the drawn items. */
QObject *rowModel(QQuickItem *item, const QString &logicalId)
{
    QObject *entry = item->property("problemEntry").value<QObject *>();
    if (entry && entry->property("logicalId").toString() == logicalId) {
        return entry;
    }
    const auto children = item->childItems();
    for (QQuickItem *child : children) {
        if (QObject *found = rowModel(child, logicalId)) {
            return found;
        }
    }
    return nullptr;
}

} // namespace

const char *const moduleFiles[] = {"Displays.qml", "LightCycle.qml", "Automation.qml", "Weather.qml",
                                   "Forecast.qml", "SunTimes.qml", "Telemetry.qml"};

/*! One row per skin: the skin, a theme that selects it and its renderer. ctest
    runs each skin as its own test (SUNREACTOR_SKIN), and the rest as "common". */
struct Skin {
    const char *name;
    const char *themeId;
    const char *renderer;
};
const Skin skins[] = {
    {"native", "breeze", "native"},   {"pixel", "handheld", "pixel"},     {"instrument", "braun", "vector"},
    {"terminal", "dracula", "terminal"}, {"casiodigital", "casiodigital", "vector"},
    {"cyberpunk", "cyberpunk", "vector"}, {"hackergreen", "hackergreen", "vector"}, {"macos", "macos", "vector"},
    {"nds", "nds", "vector"},         {"nothing", "nothing", "vector"},   {"ps3", "ps3", "vector"},
    {"synthwave84", "synthwave84", "vector"}, {"wii", "wii", "vector"},   {"winxp", "winxp", "vector"},
    {"xbox360", "xbox360", "vector"},
};

class TestSkins : public QObject
{
    Q_OBJECT

private:
    void skinRows()
    {
        QTest::addColumn<QString>("themeId");
        QTest::addColumn<QString>("renderer");
        for (const Skin &skin : skins) {
            QTest::newRow(skin.name) << QString::fromLatin1(skin.themeId) << QString::fromLatin1(skin.renderer);
        }
    }

private Q_SLOTS:
    // As with a screen reader running: only then do buttons name themselves.
    void initTestCase() { QAccessible::setActive(true); }

    void init()
    {
        const QByteArray wanted = qgetenv("SUNREACTOR_SKIN");
        const char *tag = QTest::currentDataTag();
        const bool skinRow = tag && std::any_of(std::begin(skins), std::end(skins), [tag](const Skin &skin) {
            return qstrcmp(skin.name, tag) == 0;
        });
        if (!wanted.isEmpty() && (wanted == "common" ? skinRow : !skinRow || wanted != tag)) {
            QSKIP("run by another test of the split");
        }
        QTest::failOnWarning(QRegularExpression(QStringLiteral("TypeError|ReferenceError|Binding loop")));
    }

    /*! Every skin has its ctest entry (CMakeLists passes the list it split by). */
    void everySkinIsRun()
    {
        const QByteArray listed = qgetenv("SUNREACTOR_SKIN_LIST");
        if (listed.isEmpty()) {
            QSKIP("not run by ctest");
        }
        QByteArrayList names;
        for (const Skin &skin : skins) {
            names.append(skin.name);
        }
        QCOMPARE(listed.split(','), names);
    }

    /*! With an icon theme that lacks them, icon-only controls still have one. */
    void missingThemeIconsHaveAFallback()
    {
        Stage stage;
        QVERIFY(stage.load(QStringLiteral("native"), QStringLiteral("Automation.qml"), QStringLiteral("breeze"),
                           QStringLiteral("native")));
        const QString before = QIcon::themeName();
        const auto restore = qScopeGuard([&]() { QIcon::setThemeName(before); });
        QIcon::setThemeName(QStringLiteral("hicolor"));
        for (const char *name : {"arrow-down", "arrow-up", "configure", "view-refresh", "edit-undo",
                                 "window-close", "draw-watercolor", "dialog-warning", "object-locked"}) {
            QVERIFY2(!QIcon::fromTheme(QString::fromLatin1(name)).pixmap(16, 16).isNull(), name);
        }
    }

    /*! A full queue is told in the user's language, and says which change went. */
    void fullQueueIsWordedBySettings()
    {
        Stage stage;
        QVERIFY(stage.load(QStringLiteral("native"), QStringLiteral("Automation.qml"),
                           QStringLiteral("breeze"), QStringLiteral("native")));
        // Marks a catalogued text apart from the client's own English.
        stage.i18n.mark = QStringLiteral(" [tr]");
        for (int i = 0; i < 20; ++i) {
            QMetaObject::invokeMethod(stage.client, "setMonitorOverride",
                                      Q_ARG(QString, QStringLiteral("m%1").arg(i)), Q_ARG(int, 40), Q_ARG(int, 0));
        }
        QCOMPARE(stage.view.rootObject()->property("commandError").toString(),
                 QStringLiteral("Too many changes were waiting; the oldest one was dropped [tr]"));
    }

    /*! Day or night of now and of a forecast slot is the daemon's word, also
        for tomorrow's daytime and where the sun neither rises nor sets. */
    void skyFollowsTheDaemon_data() { skinRows(); }
    void skyFollowsTheDaemon()
    {
        QFETCH(QString, themeId);
        QFETCH(QString, renderer);
        const QString skin = QString::fromLatin1(QTest::currentDataTag());
        struct Case {
            const char *name;
            const char *phase;
            bool sunTimes;
            int fromHours;
        };
        for (const Case &c : {Case{"tomorrow's daytime", "day", true, 20}, Case{"polar night", "night", false, 1},
                              Case{"polar day", "day", false, 12}}) {
            for (const char *file : {"Weather.qml", "Forecast.qml"}) {
                if (!QFileInfo::exists(QStringLiteral(PLASMA_UI_DIR "/skins/%1/%2").arg(skin, QString::fromLatin1(file)))) {
                    continue;
                }
                Stage stage;
                stage.daemon.dayPhase = QString::fromLatin1(c.phase);
                stage.daemon.condition = QStringLiteral("clear");
                stage.daemon.sunTimes = c.sunTimes;
                stage.daemon.forecastFromHours = c.fromHours;
                QVERIFY2(stage.load(skin, QString::fromLatin1(file), themeId, renderer), file);
                QTest::qWait(200);
                QList<bool> nights;
                skies(stage.module, nights);
                QVERIFY2(!nights.isEmpty(), qPrintable(QStringLiteral("no sky in %1").arg(QString::fromLatin1(file))));
                const bool wanted = qstrcmp(c.phase, "night") == 0;
                QVERIFY2(!nights.contains(!wanted),
                         qPrintable(QStringLiteral("%1, %2: drawn as %3")
                                        .arg(QString::fromLatin1(file), QString::fromLatin1(c.name),
                                             wanted ? QStringLiteral("day") : QStringLiteral("night"))));
            }
        }
    }

    /*! The popup's weather icons are the registry file the panel loads: no skin
        draws its own, except the two that draw from the same source. */
    void popupDrawsThePanelsIcon_data() { skinRows(); }
    void popupDrawsThePanelsIcon()
    {
        QFETCH(QString, themeId);
        QFETCH(QString, renderer);
        const QString skin = QString::fromLatin1(QTest::currentDataTag());
        if (skin == QLatin1String("pixel") || skin == QLatin1String("hackergreen")) {
            QSKIP("draws the atlas (Sprites.js) or the ASCII art (Hg.js) its icon file draws");
        }
        for (const char *file : {"Weather.qml", "Forecast.qml"}) {
            if (!QFileInfo::exists(QStringLiteral(PLASMA_UI_DIR "/skins/%1/%2").arg(skin, QString::fromLatin1(file)))) {
                continue;
            }
            Stage stage;
            QVERIFY2(stage.load(skin, QString::fromLatin1(file), themeId, renderer), file);
            QTest::qWait(200);
            QList<QQuickItem *> todo{stage.module};
            while (!todo.isEmpty()) {
                QQuickItem *item = todo.takeLast();
                QVERIFY2(!item->property("ownArt").toBool(), file);
                todo.append(item->childItems());
            }
        }
    }

    /*! An unknown brightness is said as such and never printed as a number,
        whether nothing answers, access is denied or the daemon went away. */
    void unknownIsDrawnAsUnknown_data() { skinRows(); }
    void unknownIsDrawnAsUnknown()
    {
        QFETCH(QString, themeId);
        QFETCH(QString, renderer);
        const QString skin = QString::fromLatin1(QTest::currentDataTag());
        const QRegularExpression minusOne(QStringLiteral("(^|[\\s:(])-1(?!\\d)"));
        QStringList wrong;
        for (const char *scenario : {"unknown", "denied", "offline"}) {
            for (const char *file : moduleFiles) {
                if (!QFileInfo::exists(QStringLiteral(PLASMA_UI_DIR "/skins/%1/%2").arg(skin, QString::fromLatin1(file)))) {
                    continue;
                }
                // Noticing that the daemon went takes seconds: only where values show.
                if (qstrcmp(scenario, "offline") == 0 && qstrcmp(file, "Displays.qml") != 0
                    && qstrcmp(file, "Telemetry.qml") != 0) {
                    continue;
                }
                Stage stage;
                stage.daemon.unknownBrightness = true;
                stage.daemon.denied = qstrcmp(scenario, "denied") == 0;
                QVERIFY2(stage.load(skin, QString::fromLatin1(file), themeId, renderer), file);
                if (qstrcmp(scenario, "offline") == 0) {
                    stage.daemon.leave();
                    // The client gives a silent daemon some seconds first.
                    QTRY_VERIFY_WITH_TIMEOUT(!stage.client->property("isConnected").toBool(), 30000);
                }
                QTest::qWait(200);
                QStringList drawn, said;
                texts(stage.module, drawn, said);
                const QString where = QStringLiteral("%1 %2: ").arg(QString::fromLatin1(scenario), QString::fromLatin1(file));
                for (const QString &one : drawn + said) {
                    if (one.contains(minusOne)) {
                        wrong.append(where + one);
                    }
                }
                // The curve and telemetry name displays in passing; the sliders' module must say it.
                if (qstrcmp(file, "Displays.qml") == 0
                    && !std::any_of(said.cbegin(), said.cend(), [](const QString &one) {
                           return one.contains(QLatin1String("DP-3, unknown brightness"));
                       })) {
                    wrong.append(where + QStringLiteral("DP-3 is not said to be unknown"));
                }
            }
        }
        wrong.removeDuplicates();
        QVERIFY2(wrong.isEmpty(), qPrintable(QStringLiteral("\n") + wrong.join(u'\n')));
    }

    /*! A segment clock reads the hour in any locale: ASCII digits from the epoch,
        12 or 24 hours and the day period as the locale writes them. */
    void clockReadsInEveryLocale_data()
    {
        QTest::addColumn<QString>("locale");
        for (const char *name : {"en_US", "de_DE", "ar_EG", "fa_IR", "hi_IN", "bn_BD", "el_GR", "ko_KR"}) {
            QTest::newRow(name) << QString::fromLatin1(name);
        }
    }
    void clockReadsInEveryLocale()
    {
        QFETCH(QString, locale);
        const QLocale before;
        const auto restore = qScopeGuard([&]() { QLocale::setDefault(before); });
        const QLocale wanted(locale);
        QLocale::setDefault(wanted);
        const QString format = wanted.timeFormat(QLocale::ShortFormat);
        const bool twelve = format.contains(u'a', Qt::CaseInsensitive);
        const QDateTime rise = QDateTime::fromSecsSinceEpoch(1700024400);
        const int hour = twelve ? (rise.time().hour() + 11) % 12 + 1 : rise.time().hour();
        const QString digits = QStringLiteral("%1:%2")
                                   .arg(hour, format.contains(QLatin1String("hh"), Qt::CaseInsensitive) ? 2 : 1, 10, QLatin1Char('0'))
                                   .arg(rise.time().minute(), 2, 10, QLatin1Char('0'));
        const QString period = !twelve ? QString()
            : (rise.time().hour() < 12 ? wanted.amText() : wanted.pmText());

        Stage stage;
        QVERIFY(stage.load(QStringLiteral("casiodigital"), QStringLiteral("SunTimes.qml"),
                           QStringLiteral("casiodigital"), QStringLiteral("vector")));
        QTest::qWait(100);
        QStringList drawn, said;
        texts(stage.module, drawn, said);
        const QString all = drawn.join(u'|');
        QVERIFY2(drawn.contains(digits.rightJustified(5, u' ')), qPrintable(digits + u" not in " + all));
        QVERIFY2(!all.contains(QLatin1String("--:--")), qPrintable(all));
        if (twelve) {
            QVERIFY2(all.contains(wanted.toUpper(period)), qPrintable(period + u" not in " + all));
        }
    }

    /*! The row model's limits never cross, whatever is asked of one of them. */
    void limitsNeverCross()
    {
        Stage stage;
        QVERIFY(stage.load(QStringLiteral("native"), QStringLiteral("Displays.qml"), QStringLiteral("breeze"),
                           QStringLiteral("native")));
        QVERIFY(stage.refresh());
        QObject *row = rowModel(stage.module, QStringLiteral("DP-3"));
        QVERIFY(row);
        QMetaObject::invokeMethod(row, "dragLimits", Q_ARG(QVariant, 50), Q_ARG(QVariant, 30));
        QCOMPARE(row->property("maxPct").toInt(), 50);
        QMetaObject::invokeMethod(row, "release");
        stage.daemon.writes.clear();
        QMetaObject::invokeMethod(row, "setMin", Q_ARG(QVariant, 95));
        QTRY_VERIFY(!stage.daemon.writesOf(QStringLiteral("set_monitor_limits")).isEmpty());
        const QJsonObject write = stage.daemon.writesOf(QStringLiteral("set_monitor_limits")).last();
        QCOMPARE(write.value(QLatin1String("max_pct")).toInt(), 50);
        QCOMPARE(write.value(QLatin1String("min_pct")).toInt(), 50);
    }

    /*! Back to automatic drops every value set by hand, also per display. */
    void automaticDropsEveryManualValue()
    {
        Stage stage;
        stage.daemon.manual = true;
        QVERIFY(stage.load(QStringLiteral("native"), QStringLiteral("Automation.qml"), QStringLiteral("breeze"),
                           QStringLiteral("native")));
        QObject *control = nullptr;
        const auto children = stage.module->findChildren<QObject *>();
        for (QObject *child : children) {
            if (child->property("choice").isValid()) {
                control = child;
            }
        }
        QVERIFY(control);
        QTRY_COMPARE(control->property("choice").toString(), QStringLiteral("manual"));
        QMetaObject::invokeMethod(control, "pick", Q_ARG(QVariant, QStringLiteral("automatic")), Q_ARG(QVariant, {}));
        QTRY_VERIFY(!stage.daemon.writesOf(QStringLiteral("clear_override")).isEmpty());
        const QJsonObject write = stage.daemon.writesOf(QStringLiteral("clear_override")).first();
        QVERIFY(write.value(QLatin1String("monitor_id")).isNull());
        QVERIFY(!write.value(QLatin1String("global")).toBool());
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

    void controlsAreAccessible_data() { skinRows(); }
    void controlsAreAccessible()
    {
        QFETCH(QString, themeId);
        QFETCH(QString, renderer);
        QStringList wrong;
        for (const char *file : moduleFiles) {
            const QString skin = QString::fromLatin1(QTest::currentDataTag());
            if (!QFileInfo::exists(QStringLiteral(PLASMA_UI_DIR "/skins/%1/%2").arg(skin, QString::fromLatin1(file)))) {
                continue;
            }
            Stage stage;
            QVERIFY2(stage.load(skin, QString::fromLatin1(file), themeId, renderer), file);
            if (QLatin1String(file) == QLatin1String("Displays.qml")) {
                openLimits(stage.module);
            }
            QTest::qWait(200);
            QStringList found;
            audit(stage.module, stage.module, found);
            for (const QString &one : std::as_const(found)) {
                wrong.append(QString::fromLatin1(file) + QStringLiteral(": ") + one);
            }
        }
        wrong.removeDuplicates();
        QVERIFY2(wrong.isEmpty(), qPrintable(QStringLiteral("\n") + wrong.join(u'\n')));
    }

    void focusableControlsAreNamed_data() { skinRows(); }
    void focusableControlsAreNamed()
    {
        QFETCH(QString, themeId);
        QFETCH(QString, renderer);
        const QString skin = QString::fromLatin1(QTest::currentDataTag());
        QStringList wrong;
        QStringList files{QString()};
        for (const char *file : moduleFiles) {
            if (QFileInfo::exists(QStringLiteral(PLASMA_UI_DIR "/skins/%1/%2").arg(skin, QString::fromLatin1(file)))) {
                files.append(QString::fromLatin1(file));
            }
        }
        for (const QString &file : std::as_const(files)) {
            const QString label = file.isEmpty() ? QStringLiteral("tab bar") : file;
            Stage stage;
            QVERIFY2(stage.load(skin, file, themeId, renderer), qPrintable(label));
            if (file == QLatin1String("Displays.qml")) {
                openLimits(stage.module);
            }
            QTest::qWait(200);
            QStringList found;
            unnamed(stage.module, found);
            for (const QString &one : std::as_const(found)) {
                wrong.append(label + QStringLiteral(": ") + one);
            }
        }
        wrong.removeDuplicates();
        QVERIFY2(wrong.isEmpty(), qPrintable(QStringLiteral("\n") + wrong.join(u'\n')));
    }

    void capitalsFollowTheLocale_data() { skinRows(); }
    void capitalsFollowTheLocale()
    {
        QFETCH(QString, themeId);
        QFETCH(QString, renderer);
        QStringList wrong;
        for (const char *file : moduleFiles) {
            const QString skin = QString::fromLatin1(QTest::currentDataTag());
            if (!QFileInfo::exists(QStringLiteral(PLASMA_UI_DIR "/skins/%1/%2").arg(skin, QString::fromLatin1(file)))) {
                continue;
            }
            Stage stage;
            stage.i18n.mark = QStringLiteral("§i");
            QVERIFY2(stage.load(skin, QString::fromLatin1(file), themeId, renderer), file);
            if (QLatin1String(file) == QLatin1String("Displays.qml")) {
                openLimits(stage.module);
            }
            QTest::qWait(200);
            QStringList found;
            capsAudit(stage.module, found);
            for (const QString &one : std::as_const(found)) {
                wrong.append(QString::fromLatin1(file) + QStringLiteral(": ") + one);
            }
        }
        wrong.removeDuplicates();
        QVERIFY2(wrong.isEmpty(), qPrintable(QStringLiteral("\n") + wrong.join(u'\n')));
    }

    void releaseKeepsTheValue_data() { skinRows(); }
    void releaseKeepsTheValue()
    {
        QFETCH(QString, themeId);
        QFETCH(QString, renderer);
        Stage stage;
        QVERIFY(stage.load(QString::fromLatin1(QTest::currentDataTag()), QStringLiteral("Displays.qml"),
                           themeId, renderer));
        stage.daemon.slowMs = 800;
        openLimits(stage.module);
        QTest::qWait(400);
        QVERIFY(stage.refresh());
        auto sliders = stage.sliders();
        QVERIFY2(!sliders.isEmpty(), "no slider found");
        // The last one is a limit of DP-3, the first a brightness.
        QString broke = releaseOnSlowDaemon(stage, sliders.last(), QStringLiteral("set_monitor_limits"));
        QVERIFY2(broke.isEmpty(), qPrintable(QStringLiteral("limit: ") + broke));
        sliders = stage.sliders();
        broke = releaseOnSlowDaemon(stage, sliders.at(1), QStringLiteral("set_override"));
        QVERIFY2(broke.isEmpty(), qPrintable(QStringLiteral("brightness: ") + broke));
        // "All displays" comes first where there is one.
        sliders = stage.sliders();
        broke = releaseOnSlowDaemon(stage, sliders.first(), QStringLiteral("set_override"));
        QVERIFY2(broke.isEmpty(), qPrintable(QStringLiteral("all displays: ") + broke));
    }

    void refusedReturnsToTheDaemon_data() { skinRows(); }
    void refusedReturnsToTheDaemon()
    {
        QFETCH(QString, themeId);
        QFETCH(QString, renderer);
        Stage stage;
        QVERIFY(stage.load(QString::fromLatin1(QTest::currentDataTag()), QStringLiteral("Displays.qml"),
                           themeId, renderer));
        stage.daemon.slowMs = 100;
        stage.daemon.refuse = true;
        QVERIFY(stage.refresh());
        const auto sliders = stage.sliders();
        QVERIFY2(!sliders.isEmpty(), "no slider found");
        QQuickItem *slider = sliders.first();
        const QPoint end = along(slider, 0.75);
        slider->forceActiveFocus(Qt::MouseFocusReason);
        QTest::mouseMove(&stage.view, end);
        QTest::qWait(400);
        const QImage before = sliderPicture(stage, slider);
        stage.daemon.writes.clear();
        QTest::mousePress(&stage.view, Qt::LeftButton, {}, end);
        QTest::mouseRelease(&stage.view, Qt::LeftButton, {}, end);
        QTRY_VERIFY_WITH_TIMEOUT(!stage.daemon.writesOf(QStringLiteral("set_override")).isEmpty(), 3000);
        QTRY_VERIFY_WITH_TIMEOUT(sliderPicture(stage, slider) == before, 3000);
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
