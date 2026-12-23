#include "sunreactorclient_private.h"

#include <algorithm>
#include <utility>

using namespace SunReactorClientPrivate;

bool SunReactorClient::isQueued(const QString &name, const QString &id) const
{
    const auto matches = [&name, &id](const QJsonObject &request) {
        return request.value(QStringLiteral("request")).toString() == name
            && (id.isNull() || request.value(QStringLiteral("id")).toString() == id);
    };
    if (m_isBusy && !m_responseHandled && matches(m_inFlightRequest)) {
        return true;
    }
    for (const QueuedRequest &queued : std::as_const(m_requestQueue)) {
        if (matches(queued.object)) {
            return true;
        }
    }
    return false;
}

bool SunReactorClient::isMutatingRequest(const QJsonObject &request)
{
    const QString name = request.value(QStringLiteral("request")).toString();
    return name != QStringLiteral("status") && name != kDayCurve && name != kListThemes
        && name != kGetTheme && name != QStringLiteral("ping");
}
namespace {
/*! Whether `newer` makes `older` pointless: the same control of the same display.
    Clearing every override replaces each display's. */
bool replaces(const QJsonObject &newer, const QJsonObject &older)
{
    const auto control = [](const QJsonObject &request) {
        const QString name = request.value(QStringLiteral("request")).toString();
        if (name == QLatin1String("clear_override")) {
            return QStringLiteral("set_override");
        }
        return name == QLatin1String("resume") ? QStringLiteral("suspend") : name;
    };
    if (control(newer) != control(older)) {
        return false;
    }
    const QString target = requestMonitorKey(newer);
    return target == requestMonitorKey(older)
        || (target == QLatin1String("<global>")
            && newer.value(QStringLiteral("request")).toString() == QLatin1String("clear_override"));
}
} // namespace

void SunReactorClient::holdBusyRequest()
{
    for (const QueuedRequest &queued : std::as_const(m_requestQueue)) {
        if (replaces(queued.object, m_inFlightRequest)) {
            return; // A newer value is already on its way.
        }
    }
    const bool held = std::any_of(m_held.cbegin(), m_held.cend(), [this](const QueuedRequest &waiting) {
        return waiting.object == m_inFlightRequest;
    });
    if (!held) {
        const bool first = m_held.isEmpty();
        m_held.append({m_inFlightRequest, m_inFlightQueuedAtMs, 0});
        if (first) {
            Q_EMIT retryingChanged();
        }
    }
    if (!m_busyRetryTimer->isActive()) {
        m_busyRetryTimer->start();
    }
}

void SunReactorClient::dropHeld(const QJsonObject &requestObj)
{
    const auto removed = m_held.removeIf([&requestObj](const QueuedRequest &waiting) {
        return replaces(requestObj, waiting.object);
    });
    if (removed > 0 && m_held.isEmpty()) {
        m_busyRetryTimer->stop();
        Q_EMIT retryingChanged();
    }
}

void SunReactorClient::clearHeld()
{
    m_busyRetryTimer->stop();
    if (!m_held.isEmpty()) {
        m_held.clear();
        Q_EMIT retryingChanged();
    }
}

void SunReactorClient::onBusyRetryTriggered()
{
    const qint64 now = m_elapsed.elapsed();
    const auto expired = m_held.removeIf([this, now](const QueuedRequest &waiting) {
        return now - waiting.queuedAtMs >= m_busyRetryWindowMs;
    });
    for (const QueuedRequest &waiting : std::as_const(m_held)) {
        const bool queued = std::any_of(m_requestQueue.cbegin(), m_requestQueue.cend(),
            [&waiting](const QueuedRequest &other) { return other.object == waiting.object; });
        if (!queued && !(m_isBusy && !m_responseHandled && m_inFlightRequest == waiting.object)) {
            m_requestQueue.enqueue(waiting);
        }
    }
    if (!m_held.isEmpty()) {
        m_busyRetryTimer->start();
    }
    if (expired > 0) {
        if (m_held.isEmpty()) {
            Q_EMIT retryingChanged();
        }
        fail(QStringLiteral("The daemon stayed busy; the change was not applied"),
             ErrorKind::Protocol, QStringLiteral("gave_up"));
    }
    if (!m_isBusy && !m_processNextScheduled && !m_reconnectTimer->isActive()
        && m_socket->state() == QLocalSocket::UnconnectedState) {
        processNextRequest();
    }
}

void SunReactorClient::pruneStaleMutatingRequests()
{
    if (m_isConnected || m_requestQueue.isEmpty() || m_disconnectedAtMs < 0) {
        return;
    }
    const qint64 now = m_elapsed.elapsed();
    int dropped = 0;
    for (auto it = m_requestQueue.begin(); it != m_requestQueue.end();) {
        const qint64 ageMs = now - it->queuedAtMs;
        const bool offlineTooLong = ageMs > kMaxOfflineMutatingAgeMs;
        const bool missedOfflineWindow = it->queuedAtMs > m_disconnectedAtMs && ageMs > m_lastBackoffWindowMs;
        if (isMutatingRequest(it->object) && (offlineTooLong || missedOfflineWindow)) {
            it = m_requestQueue.erase(it);
            ++dropped;
        } else {
            ++it;
        }
    }
    if (dropped > 0) {
        fail(QStringLiteral("Dropped %1 queued command%2 while offline")
                 .arg(dropped)
                 .arg(dropped == 1 ? QString() : QStringLiteral("s")));
    }
}

void SunReactorClient::scheduleReconnect()
{
    const int delay = m_errorKind == ErrorKind::VersionMismatch
        ? std::max(m_reconnectBackoffMs, kVersionMismatchBackoffMs)
        : m_reconnectBackoffMs;
    m_lastBackoffWindowMs = delay;
    m_reconnectTimer->start(delay);
    m_reconnectBackoffMs = m_errorKind == ErrorKind::VersionMismatch
        ? kVersionMismatchBackoffMs
        : std::min(kMaxReconnectBackoffMs, delay * 2);
}

void SunReactorClient::enqueueRequest(const QJsonObject &requestObj)
{
    if (!m_pollingEnabled) {
        return;
    }
    const QString name = requestObj.value(QStringLiteral("request")).toString();
    const qint64 now = m_elapsed.elapsed();

    // Status is idempotent: never queue a second one behind a pending query.
    if (name == QStringLiteral("status") && isQueued(name)) {
        return;
    }

    if (isMutatingRequest(requestObj)) {
        dropHeld(requestObj);
    }

    // Per-monitor mutations are replaceable until they reach the daemon: the
    // latest value or hold action for one monitor is the only useful one.
    if (name == QStringLiteral("set_override") || name == QStringLiteral("set_monitor_limits")
        || name == QStringLiteral("clear_external_hold")) {
        const QString monitor = requestMonitorKey(requestObj);
        for (auto it = m_requestQueue.begin(); it != m_requestQueue.end(); ++it) {
            const QueuedRequest &queued = *it;
            if (queued.object.value(QStringLiteral("request")).toString() == name
                && requestMonitorKey(queued.object) == monitor) {
                // Removing the old edit before appending keeps commands for
                // the same monitor in the order the user issued them.
                m_requestQueue.erase(it);
                break;
            }
        }
    }

    if (name == QStringLiteral("set_cloud_dimming")) {
        for (QueuedRequest &queued : m_requestQueue) {
            if (queued.object.value(QStringLiteral("request")).toString() == name) {
                queued.object = requestObj;
                queued.queuedAtMs = now;
                return;
            }
        }
    }

    if (m_requestQueue.size() >= kMaxRequestQueue) {
        if (!isMutatingRequest(requestObj)) {
            return;
        }
        // Preserve the newest command when many different monitor ids are
        // being edited while the daemon is unavailable.
        auto oldest = std::find_if(m_requestQueue.cbegin(), m_requestQueue.cend(), [](const QueuedRequest &queued) {
            return isMutatingRequest(queued.object);
        });
        if (oldest == m_requestQueue.cend()) {
            return;
        }
        m_requestQueue.erase(oldest);
    }

    m_requestQueue.enqueue({requestObj, now, 0});

    if (!m_isBusy && !m_processNextScheduled && !m_reconnectTimer->isActive()
        && m_socket->state() == QLocalSocket::UnconnectedState) {
        processNextRequest();
    }
}

void SunReactorClient::prependRequest(const QJsonObject &requestObj)
{
    if (!m_pollingEnabled) {
        return;
    }
    if (m_requestQueue.size() >= kMaxRequestQueue) {
        m_requestQueue.removeLast();
    }
    m_requestQueue.prepend({requestObj, m_elapsed.elapsed(), 0});
}

void SunReactorClient::processNextRequest()
{
    m_processNextScheduled = false;
    if (m_reconnectTimer->isActive() || (m_isBusy && !m_responseHandled)) {
        return;
    }
    pruneStaleMutatingRequests();
    if (m_requestQueue.isEmpty()) {
        m_responseHandled = true;
        setBusy(false);
        return;
    }

    setBusy(true);
    m_responseHandled = false;
    const QueuedRequest queued = m_requestQueue.dequeue();
    m_inFlightRequest = queued.object;
    m_inFlightQueuedAtMs = queued.queuedAtMs;
    m_inFlightAttempts = queued.attempts;
    m_readBuffer.clear();
    m_watchdogExtended = false;

    const QString socketPath = resolvedSocketPath();
    if (socketPath.toUtf8().size() > kMaxUnixSocketPathBytes) {
        transportError(QStringLiteral("Control socket path exceeds %1-byte Unix socket limit")
                           .arg(kMaxUnixSocketPathBytes),
                       ErrorKind::Protocol);
        return;
    }

    m_socket->abort();
    m_watchdogTimer->start(SunReactor::DEFAULT_REQUEST_TIMEOUT_MS);
    m_socket->connectToServer(socketPath);
}


