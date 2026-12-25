#pragma once

#include <QObject>
#include <QPointer>
#include <QQuickItem>
#include <QQuickWindow>
#include <qqmlregistration.h>

// Tells when the user resizes the popup window by its margin.
//
// Plasma's AppletPopup starts the compositor's resize on a press in the margin
// around its content, and Qt reports neither that nor its end. Both are read
// from the events of the window here (order on Wayland, KWin):
//   press in the margin     startSystemResize; this filter runs before Plasma's
//   Leave                   the compositor has the pointer: a resize
//   the button's release    Enter: the pointer is back, on the popup or on any
//                           other window of this process (desktop, panel)
// A release with no Leave before it was a click. A size Plasma or the widget
// sets is never a resize: nothing starts without a press.
//
// Let go over another program's window (the popup stopped at a limit, the pointer
// went on), no pointer event tells the end. The compositor then sends a configure
// that only drops xdg_toplevel's "resizing" state: an Expose with no new size.
// While still resizing, a size that rounds to the last one's looks the same, so
// that is told apart as rested(): probably let go, but the resize may go on. It
// ends for sure when the pointer is back, at the next press, or at the hiding.
class PopupResize : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    /*! The popup's content: a press in its window but outside it is in the margin. */
    Q_PROPERTY(QQuickItem *item READ item WRITE setItem NOTIFY itemChanged)

public:
    using QObject::QObject;
    ~PopupResize() override;

    QQuickItem *item() const
    {
        return m_item;
    }
    void setItem(QQuickItem *item);

    bool eventFilter(QObject *watched, QEvent *event) override;

Q_SIGNALS:
    void itemChanged();
    // Emitted before Plasma sees the press, so that size limits set here are the
    // ones the compositor resizes within. edges: Qt::Edges.
    void pressed(int edges);
    // The pointer let go; also after a press that resized nothing.
    void released();
    // The compositor confirmed the size it had: very likely the pointer let go.
    void rested();

private:
    void watch(QQuickWindow *window);
    void finish();

    QPointer<QQuickItem> m_item;
    QPointer<QQuickWindow> m_window;
    bool m_armed = false; // a margin press, not yet let go
    bool m_taken = false; // the compositor has the pointer
    QSize m_shown; // the size at the last Expose
};
