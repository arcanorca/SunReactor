// PopupResize: a resize is a margin press that the compositor takes over, and it
// ends with the pointer's return or the popup's hiding. A configure with no new
// size only says that it rests.

#include <QMouseEvent>
#include <QQuickItem>
#include <QQuickWindow>
#include <QSignalSpy>
#include <QTest>

#include "popupresize.h"

class TestPopupResize : public QObject
{
    Q_OBJECT

private:
    // A 300x400 window whose content leaves an 8 px margin, as a popup's frame.
    struct Popup {
        QQuickWindow window;
        QQuickItem content;
        PopupResize resize;
        QSignalSpy pressed{&resize, &PopupResize::pressed};
        QSignalSpy released{&resize, &PopupResize::released};
        QSignalSpy rested{&resize, &PopupResize::rested};

        Popup()
        {
            window.resize(300, 400);
            content.setParentItem(window.contentItem());
            content.setPosition({8, 8});
            content.setSize({284, 384});
            resize.setItem(&content);
            window.show();
            QTest::qWait(50);
        }
        ~Popup()
        {
            content.setParentItem(nullptr);
        }
        void send(QEvent::Type type, QPointF at, Qt::MouseButton button = Qt::LeftButton)
        {
            QMouseEvent event(type, at, at, button, button, Qt::NoModifier);
            QCoreApplication::sendEvent(&window, &event);
        }
        void send(QEvent::Type type)
        {
            QEvent event(type);
            QCoreApplication::sendEvent(&window, &event);
        }
        void enter(QObject *to = nullptr)
        {
            QEnterEvent event({4, 4}, {4, 4}, {4, 4});
            QCoreApplication::sendEvent(to ? to : &window, &event);
        }
        void expose()
        {
            QExposeEvent event(QRegion(0, 0, window.width(), window.height()));
            QCoreApplication::sendEvent(&window, &event);
        }
        // One configure of the compositor: a new size, then one expose.
        void configure(int w, int h)
        {
            window.resize(w, h);
            QResizeEvent event(QSize(w, h), window.size());
            QCoreApplication::sendEvent(&window, &event);
            expose();
        }
        void take()
        {
            send(QEvent::MouseButtonPress, {297, 397});
            send(QEvent::MouseButtonRelease, {297, 397}, Qt::NoButton); // Qt's own
            send(QEvent::Leave);
        }
    };

private Q_SLOTS:
    void marginPressNamesItsEdges()
    {
        Popup popup;
        popup.send(QEvent::MouseButtonPress, {100, 100});
        QCOMPARE(popup.pressed.count(), 0);
        popup.send(QEvent::MouseButtonPress, {297, 397});
        QCOMPARE(popup.pressed.count(), 1);
        QCOMPARE(popup.pressed.at(0).at(0).toInt(), int(Qt::RightEdge | Qt::BottomEdge));
    }

    void aClickIsNotAResize()
    {
        Popup popup;
        popup.send(QEvent::MouseButtonPress, {2, 200});
        popup.send(QEvent::MouseButtonRelease, {2, 200});
        QCOMPARE(popup.released.count(), 1);
    }

    void aSizePlasmaSetsIsNotAResize()
    {
        Popup popup;
        popup.configure(500, 600);
        popup.enter();
        QTest::qWait(20);
        QCOMPARE(popup.pressed.count(), 0);
        QCOMPARE(popup.released.count(), 0);
    }

    // Held still, or a configure whose size rounds to the last one's: still on.
    void noConfigureEndsIt()
    {
        Popup popup;
        popup.take();
        popup.configure(340, 440);
        popup.configure(341, 440);
        QCOMPARE(popup.rested.count(), 0);
        popup.expose();
        QCOMPARE(popup.rested.count(), 1);
        popup.configure(350, 440);
        QCOMPARE(popup.rested.count(), 1);
        QTest::qWait(50); // the platform's own exposes follow
        QCOMPARE(popup.released.count(), 0);
    }

    // After the first resize the window is watched as before it.
    void theNextPressIsSeenOnce()
    {
        Popup popup;
        popup.take();
        popup.enter();
        popup.take();
        QCOMPARE(popup.pressed.count(), 2);
        QCOMPARE(popup.released.count(), 1);
        popup.enter();
        QCOMPARE(popup.released.count(), 2);
    }

    void endsWhenThePointerIsBack()
    {
        Popup popup;
        popup.take();
        popup.configure(340, 440);
        popup.enter();
        QCOMPARE(popup.released.count(), 1);
    }

    void endsWhenThePointerIsBackOnAnotherWindow()
    {
        Popup popup;
        popup.take();
        QWindow desktop;
        popup.enter(&desktop);
        QCOMPARE(popup.released.count(), 1);
    }

    void endsWhenThePopupHides()
    {
        Popup popup;
        popup.take();
        popup.send(QEvent::Hide);
        QCOMPARE(popup.released.count(), 1);
    }
};

QTEST_MAIN(TestPopupResize)
#include "test_popup_resize.moc"
