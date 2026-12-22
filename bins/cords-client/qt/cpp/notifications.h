#pragma once
#include <QMenu>
#include <QObject>
#include <QSystemTrayIcon>
#include <QTimer>
#ifdef CORDS_PLASMA_DBUS
#include <QElapsedTimer>
#include <QFutureWatcher>
#endif

class Controller;
class QQuickWindow;

// Only presents Rust-approved text. Native clicks open pending activity; the
// tray API cannot identify individual historical OS notification clicks.
class NativeNotifications final : public QObject {
public:
    NativeNotifications(Controller &controller, QQuickWindow &window);
private:
    void updateEnvironment();
    bool platformAllows(QString *status = nullptr) const;
    void restore();
    Controller &m_controller;
    QQuickWindow &m_window;
    QMenu m_menu;
    QSystemTrayIcon m_tray;
    QTimer m_timer;
#ifdef CORDS_PLASMA_DBUS
    enum class Privacy { Unknown, Locked, Inhibited, Available };
    static Privacy probePlasma();
    void checkPlasma();
    QFutureWatcher<Privacy> m_probe;
    QElapsedTimer m_probeAge;
    Privacy m_privacy = Privacy::Unknown;
    QStringList m_waiting, m_checking;
    bool m_probing = false;
#endif
};
