#include "notifications.h"
#include "controller.h"
#include <QCoreApplication>
#include <QGuiApplication>
#include <QQuickWindow>
#ifdef CORDS_PLASMA_DBUS
#include <QDBusConnection>
#include <QDBusMessage>
#include <QDBusVariant>
#include <QtConcurrentRun>
#endif
#ifdef Q_OS_WIN
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <shellapi.h>
#endif

NativeNotifications::NativeNotifications(Controller &controller, QQuickWindow &window)
    : m_controller(controller), m_window(window), m_tray(QIcon(":/128x128.png")) {
    m_tray.setToolTip(QStringLiteral("Cords"));
    m_menu.addAction(tr("Open Cords"), this, [this] { restore(); });
    m_menu.addAction(tr("Lock account"), this, [this] { m_controller.lockAccount(false); });
    m_menu.addSeparator();
    m_menu.addAction(tr("Quit"), QCoreApplication::instance(), &QCoreApplication::quit);
    m_tray.setContextMenu(&m_menu);
    connect(&m_tray, &QSystemTrayIcon::messageClicked, this, [this] {
        restore(); m_controller.openNotifications();
    });
    connect(&m_tray, &QSystemTrayIcon::activated, this, [this](QSystemTrayIcon::ActivationReason reason) {
        if (reason == QSystemTrayIcon::Trigger || reason == QSystemTrayIcon::DoubleClick) restore();
    });
#ifdef CORDS_PLASMA_DBUS
    connect(&m_probe, &QFutureWatcher<Privacy>::finished, this, [this] {
        m_probing = false;
        m_privacy = m_probe.result();
        updateEnvironment();
        // Never queue plaintext across an asynchronous privacy check. Resolve
        // only IDs Rust still exposes in this vault after the check.
        if (platformAllows() && m_controller.state().value("unlocked").toBool()) {
            const auto rows = m_controller.notifications();
            for (const auto &id : std::as_const(m_checking)) {
                const int index = rows->indexOf(id);
                if (index < 0) continue;
                const auto body = rows->get(index).value("body").toString();
                m_tray.showMessage(QStringLiteral("Cords"), body.toHtmlEscaped(),
                                   QSystemTrayIcon::Information, 5000);
            }
        }
        m_checking.clear();
        if (!m_waiting.isEmpty()) checkPlasma();
    });
    connect(&m_window, &QWindow::activeChanged, this, [this] {
        m_waiting.clear();
        m_checking.clear();
    });
    connect(&m_controller, &Controller::notificationApproved, this, [this](const QString &id) {
        if (m_waiting.size() < 32 && platformAllows()) {
            m_waiting.append(id);
            checkPlasma();
        }
    });
#else
    connect(&m_controller, &Controller::notificationApproved, this,
            [this](const QString &, const QString &title, const QString &body) {
        if (m_controller.state().value("unlocked").toBool() && platformAllows())
            m_tray.showMessage(title, body, QSystemTrayIcon::Information, 5000);
    });
#endif
    connect(&m_controller, &Controller::stateChanged, this, [this] {
        const auto state = m_controller.state();
        const bool enabled = state.value("preferences").toMap().value("notifications").toBool();
        m_tray.setVisible(state.value("unlocked").toBool() && enabled && QSystemTrayIcon::isSystemTrayAvailable());
    });
    connect(&m_timer, &QTimer::timeout, this, [this] {
        updateEnvironment();
#ifdef CORDS_PLASMA_DBUS
        checkPlasma();
#endif
    });
    connect(&m_window, &QWindow::activeChanged, this, [this] { updateEnvironment(); });
    connect(&m_window, &QWindow::visibilityChanged, this, [this] { updateEnvironment(); });
    m_timer.start(500);
    updateEnvironment();
}
bool NativeNotifications::platformAllows(QString *status) const {
    auto unavailable = [status](const QString &reason) {
        if (status) *status = reason;
        return false;
    };
    if (!QSystemTrayIcon::isSystemTrayAvailable())
        return unavailable(tr("The desktop notification area is unavailable."));
    if (!QSystemTrayIcon::supportsMessages())
        return unavailable(tr("The desktop notification area does not support alerts."));
#ifdef Q_OS_WIN
    QUERY_USER_NOTIFICATION_STATE state{};
    const HRESULT result = SHQueryUserNotificationState(&state);
    if (FAILED(result))
        return unavailable(tr("Windows notification state could not be checked (error %1).")
            .arg(static_cast<quint32>(result), 8, 16, QLatin1Char('0')));
    switch (state) {
    case QUNS_ACCEPTS_NOTIFICATIONS:
        if (status) *status = tr("Native presenter available; Windows may suppress alerts in its notification settings.");
        return true;
    case QUNS_NOT_PRESENT:
        return unavailable(tr("Windows is suppressing alerts while the user is away."));
    case QUNS_BUSY:
        return unavailable(tr("Windows reports that the user is busy; alerts are suppressed."));
    case QUNS_RUNNING_D3D_FULL_SCREEN:
        return unavailable(tr("Windows is suppressing alerts for a full-screen application."));
    case QUNS_PRESENTATION_MODE:
        return unavailable(tr("Windows presentation mode is suppressing alerts."));
    case QUNS_QUIET_TIME:
        return unavailable(tr("Windows quiet time is suppressing alerts."));
    default:
        return unavailable(tr("Windows is suppressing alerts (notification state %1).")
            .arg(static_cast<int>(state)));
    }
#elif defined(CORDS_PLASMA_DBUS)
    if (m_privacy == Privacy::Locked) return unavailable(tr("The Plasma session is locked."));
    if (m_privacy == Privacy::Inhibited) return unavailable(tr("Plasma is suppressing notifications."));
    if (m_privacy != Privacy::Available || !m_probeAge.isValid() || m_probeAge.elapsed() > 1000)
        return unavailable(tr("Cannot confirm an unlocked Plasma session with Do Not Disturb off."));
    if (status) *status = tr("Plasma is available. Desktop notification preferences still apply.");
    return true;
#else
    return unavailable(tr("Native notification privacy and Do Not Disturb integration is unavailable on this platform."));
#endif
}
void NativeNotifications::updateEnvironment() {
    QString status;
    const bool allowed = platformAllows(&status);
    const bool visible = m_window.isVisible() && m_window.visibility() != QWindow::Minimized && m_window.isActive();
    m_controller.notificationEnvironment(visible, allowed, status);
}
void NativeNotifications::restore() {
    if (m_window.visibility() == QWindow::Minimized) m_window.showNormal();
    m_window.show(); m_window.raise(); m_window.requestActivate();
}

#ifdef CORDS_PLASMA_DBUS
void NativeNotifications::checkPlasma() {
    const auto state = m_controller.state();
    const auto preferences = state.value("preferences").toMap();
    if (!state.value("unlocked").toBool() || !preferences.value("notifications").toBool()
        || preferences.value("doNotDisturb").toBool()) {
        m_privacy = Privacy::Unknown;
        m_waiting.clear();
        m_checking.clear();
        return;
    }
    if (m_probing || !qEnvironmentVariable("XDG_CURRENT_DESKTOP").split(':').contains("KDE"))
        return;
    m_probing = true;
    m_checking.swap(m_waiting);
    m_probeAge.start();
    m_probe.setFuture(QtConcurrent::run(&NativeNotifications::probePlasma));
}

NativeNotifications::Privacy NativeNotifications::probePlasma() {
    const auto bus = QDBusConnection::sessionBus();
    if (!bus.isConnected()) return Privacy::Unknown;
    auto call = [&bus](const QString &service, const QString &path, const QString &interface,
                       const QString &method, const QVariantList &args = {}) {
        auto request = QDBusMessage::createMethodCall(service, path, interface, method);
        request.setAutoStartService(false);
        request.setArguments(args);
        return bus.call(request, QDBus::Block, 200);
    };
    const auto daemon = QStringLiteral("org.freedesktop.Notifications");
    const auto path = QStringLiteral("/org/freedesktop/Notifications");
    const auto info = call(daemon, path, daemon, "GetServerInformation");
    if (info.type() != QDBusMessage::ReplyMessage || info.signature() != "ssss"
        || info.arguments().at(0).toString() != "Plasma"
        || info.arguments().at(1).toString() != "KDE") return Privacy::Unknown;
    const auto inhibited = call(daemon, path, "org.freedesktop.DBus.Properties",
                                "Get", {daemon, "Inhibited"});
    if (inhibited.type() != QDBusMessage::ReplyMessage || inhibited.signature() != "v"
        || inhibited.service() != info.service()) return Privacy::Unknown;
    const auto value = inhibited.arguments().first().value<QDBusVariant>().variant();
    if (value.metaType().id() != QMetaType::Bool) return Privacy::Unknown;
    if (value.toBool()) return Privacy::Inhibited;
    const auto saver = QStringLiteral("org.freedesktop.ScreenSaver");
    const auto active = call(saver, "/ScreenSaver", saver, "GetActive");
    if (active.type() != QDBusMessage::ReplyMessage || active.signature() != "b")
        return Privacy::Unknown;
    return active.arguments().first().toBool() ? Privacy::Locked : Privacy::Available;
}
#endif
