#include "popupresize.h"

#include <QCoreApplication>
#include <QMouseEvent>

PopupResize::~PopupResize() = default;

void PopupResize::setItem(QQuickItem *item)
{
    if (item == m_item) {
        return;
    }
    if (m_item) {
        disconnect(m_item, &QQuickItem::windowChanged, this, &PopupResize::watch);
    }
    m_item = item;
    if (item) {
        connect(item, &QQuickItem::windowChanged, this, &PopupResize::watch);
    }
    watch(item ? item->window() : nullptr);
    Q_EMIT itemChanged();
}

void PopupResize::watch(QQuickWindow *window)
{
    finish();
    if (m_window) {
        m_window->removeEventFilter(this);
    }
    m_window = window;
    // Installed after Plasma's own filter (the window's constructor), so called first.
    if (window) {
        window->installEventFilter(this);
    }
}

void PopupResize::finish()
{
    if (!m_armed) {
        return;
    }
    m_armed = false;
    m_taken = false;
    if (QCoreApplication::instance()) {
        QCoreApplication::instance()->removeEventFilter(this);
    }
    if (m_window) {
        m_window->installEventFilter(this);
    }
    Q_EMIT released();
}

bool PopupResize::eventFilter(QObject *watched, QEvent *event)
{
    if (watched != m_window) {
        // The pointer let go over another window of ours (the desktop, the panel).
        if (m_taken && event->type() == QEvent::Enter) {
            finish();
        }
        return false;
    }

    switch (event->type()) {
    case QEvent::MouseButtonPress: {
        const auto *mouse = static_cast<QMouseEvent *>(event);
        if (mouse->button() != Qt::LeftButton || !m_item) {
            break;
        }
        finish();
        const QRectF content = m_item->mapRectToScene(m_item->boundingRect());
        const QPointF at = mouse->position();
        Qt::Edges edges;
        edges.setFlag(Qt::LeftEdge, at.x() < content.left());
        edges.setFlag(Qt::RightEdge, at.x() >= content.right());
        edges.setFlag(Qt::TopEdge, at.y() < content.top());
        edges.setFlag(Qt::BottomEdge, at.y() >= content.bottom());
        if (edges) {
            m_armed = true;
            m_taken = false;
            m_shown = m_window->size();
            // The application's filter sees this window too: not both, or every
            // event would come twice.
            m_window->removeEventFilter(this);
            QCoreApplication::instance()->installEventFilter(this);
            Q_EMIT pressed(int(edges));
        }
        break;
    }
    case QEvent::MouseButtonRelease:
        // Qt's own release when the compositor takes over carries no button.
        if (!m_taken && static_cast<QMouseEvent *>(event)->button() == Qt::LeftButton) {
            finish();
        }
        break;
    case QEvent::Leave:
        m_taken = m_armed;
        break;
    case QEvent::Enter:
        if (m_taken) {
            finish();
        }
        break;
    case QEvent::Expose:
        if (m_taken && m_window->size() == m_shown) {
            Q_EMIT rested();
        }
        m_shown = m_window->size();
        break;
    case QEvent::Hide:
        finish();
        break;
    default:
        break;
    }
    return false;
}
