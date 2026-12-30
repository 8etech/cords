#pragma once
#include <QUrl>
#include <QPointer>
#include "inlinemedia.h"
#include "rows.h"
#include "cords-qt-bridge/src/lib.rs.h"
#include <QTimer>
#include <functional>
#include <QtQml/qqmlregistration.h>

class Controller : public QObject {
    Q_OBJECT
    QML_ELEMENT
    QML_UNCREATABLE("The application owns the account runtime")
    Q_PROPERTY(QVariantMap state READ state NOTIFY stateChanged)
    Q_PROPERTY(QVariantMap liveActivity READ liveActivity NOTIFY liveActivityChanged)
    Q_PROPERTY(bool busy READ busy NOTIFY busyChanged)
    Q_PROPERTY(InputSession *inputs READ inputs CONSTANT)
    Q_PROPERTY(SpeakerSession *speakers READ speakers CONSTANT)
    Q_PROPERTY(Rows *accounts READ accounts CONSTANT)
    Q_PROPERTY(Rows *servers READ servers CONSTANT)
    Q_PROPERTY(Rows *navigation READ navigation CONSTANT)
    Q_PROPERTY(Rows *channels READ channels CONSTANT)
    Q_PROPERTY(Rows *messages READ messages CONSTANT)
    Q_PROPERTY(Rows *members READ members CONSTANT)
    Q_PROPERTY(Rows *devices READ devices CONSTANT)
    Q_PROPERTY(Rows *requests READ requests CONSTANT)
    Q_PROPERTY(Rows *recoveries READ recoveries CONSTANT)
    Q_PROPERTY(Rows *roles READ roles CONSTANT)
    Q_PROPERTY(Rows *audit READ audit CONSTANT)
    Q_PROPERTY(Rows *notifications READ notifications CONSTANT)
public:
    Controller(QString statePath, QString migrations, QString ca, QObject *parent = nullptr);
    QVariantMap state() const { return m_state; }
    QVariantMap liveActivity() const { return m_liveActivity; }
    Q_INVOKABLE void directAction(QString key, QString action, QString text);
    Q_INVOKABLE void shareActivity(QString route, bool enabled);
    Q_INVOKABLE void typingInput(QString route, bool active);
    bool busy() const { return m_busy; }
    InputSession *inputs() { return &m_inputs; }
    SpeakerSession *speakers() { return &m_speakers; }
    Rows *accounts() { return &m_accounts; } Rows *servers() { return &m_servers; }
    Rows *navigation() { return &m_navigation; }
    Rows *channels() { return &m_channels; } Rows *messages() { return &m_messages; }
    Rows *members() { return &m_members; } Rows *devices() { return &m_devices; }
    Rows *requests() { return &m_requests; } Rows *roles() { return &m_roles; }
    Rows *recoveries() { return &m_recoveries; }
    Rows *audit() { return &m_audit; }
    Rows *notifications() { return &m_notifications; }
    Q_INVOKABLE void refresh();
    Q_INVOKABLE void linkAccount(QString name, QString password, QString account, QString certificate);
    Q_INVOKABLE void createAccount(QString name, QString password, bool allowWeak);
    Q_INVOKABLE void unlockAccount(QString account, QString password);
    void unlockStdin(QString account);
    Q_INVOKABLE void migrateAccount(QString name, QString oldPassword, QString password, bool allowWeak);
    Q_INVOKABLE void lockAccount(bool signOut = false);
    Q_INVOKABLE void removeAccount(QString account, QString password);
    Q_INVOKABLE void changePassword(QString account, QString oldPassword, QString password, bool allowWeak);
    Q_INVOKABLE void trustServer(QString origin);
    Q_INVOKABLE void inspectJoin(QString origin);
    Q_INVOKABLE void inspectJoinCertificate(QString origin, QUrl certificate);
    Q_INVOKABLE void confirmJoin(QString origin);
    Q_INVOKABLE void testDeployment(QString host, int port, QString username, int method, QUrl key, QString secret);
    Q_INVOKABLE void confirmDeploymentHost(QString fingerprint);
    Q_INVOKABLE void verifyDeploymentSudo(QString password);
    Q_INVOKABLE void closeDeploymentPreflight();
    Q_INVOKABLE void resumeDeployment(QString id, QString password);
    Q_INVOKABLE void dismissDeployment(QString id);
    Q_INVOKABLE void saveDeploymentProxyAddress(QString id, QString address);
    Q_INVOKABLE void prepareDeployment(QString name, QString origin, QString image, bool native,
                                      int backendPort = 0, bool terminatingProxy = false,
                                      QString names = QString(), QString organization = QString(),
                                      QUrl certificate = QUrl(), QUrl privateKey = QUrl(),
                                      QUrl ca = QUrl(), QString upstreamName = QString(),
                                      QString proxyAddress = QString());
    Q_INVOKABLE void applyDeployment(QString confirmation, QString password);
    Q_INVOKABLE void cancelDeployment();
    Q_INVOKABLE void selectServer(QString server);
    Q_INVOKABLE void authenticate();
    Q_INVOKABLE void claimOwnership(QString code);
    Q_INVOKABLE void recoverOwnership(QString code);
    Q_INVOKABLE void designateSuccessor(QString account);
    Q_INVOKABLE void acceptSuccessor(QString hash);
    Q_INVOKABLE void removeServer(QString server, bool localOnly);
    Q_INVOKABLE void archiveServer(QString server);
    Q_INVOKABLE void burnIdentity();
    Q_INVOKABLE void retryBurns();
    Q_INVOKABLE void selectChannel(QString channel);
    Q_INVOKABLE void newerMessages(QString channel);
    Q_INVOKABLE void olderMessages(QString channel);
    Q_INVOKABLE void latestMessages(QString channel);
    Q_INVOKABLE void createChannel(QString name, bool isPublic);
    Q_INVOKABLE void replaceChannel(QString channel, QString name, bool isPublic);
    Q_INVOKABLE void retireChannel(QString channel);
    Q_INVOKABLE void loadRecoveries(QString after = {});
    Q_INVOKABLE void recoverChannel(QString channel, QString name);
    Q_INVOKABLE void acknowledgePublic(QString channel);
    Q_INVOKABLE void joinChannel(QString channel);
    Q_INVOKABLE void publishKeys();
    Q_INVOKABLE void referenceMessage(QString channel, QString text, QString reply, QString mention);
    Q_INVOKABLE void editMessage(QString channel, QString target, QString text);
    Q_INVOKABLE void deleteMessage(QString channel, QString target);
    Q_INVOKABLE void react(QString channel, QString target, QString emoji, bool active);
    Q_INVOKABLE void pinMessage(QString channel, QString target, bool active);
    Q_INVOKABLE void findPosts(QString token, QString query, QString author, bool all, bool pinned, bool files);
    Q_INVOKABLE void searchPage(QString token, bool more);
    Q_INVOKABLE void organize(qulonglong revision, QString action, QString group, QString value, QString before);
    Q_INVOKABLE void collapseCategory(QString id, bool collapsed);
    Q_INVOKABLE void favoriteChannel(QString channel, bool favorite);
    Q_INVOKABLE void openSaved(QString channel, QString target);
    Q_INVOKABLE void openHit(QString token, int index);
    Q_INVOKABLE void savePlace(QString channel, QString target);
    Q_INVOKABLE void markRead(QString channel, QString target);
    Q_INVOKABLE void jumpMessage(QString channel, QString target);
    Q_INVOKABLE void sendMessage(QString channel, QString body);
    Q_INVOKABLE void sendWithAttachments(QString channel, QString body, QStringList objects);
    Q_INVOKABLE QString editComposerDraft(QString channel, QString body);
    Q_INVOKABLE void sendComposerDraft(QString channel, QString body, QStringList objects, QString revision);
    Q_INVOKABLE bool canDropAttachments(const QVariantList &files, int remaining) const;
    Q_INVOKABLE void stageAttachments(QString channel, QVariantList files);
    Q_INVOKABLE void removeAttachment(QString channel, QString object);
    Q_INVOKABLE void cancelTransfer(quint32 id);
    Q_INVOKABLE bool pasteImage(QString channel);
    Q_INVOKABLE void openAttachment(QString channel, QString message, QString object);
    Q_INVOKABLE bool requestInline(InlineMedia *target, QString route, QString message, QString object, QString url, bool expanded);
    Q_INVOKABLE void releaseInline(InlineMedia *target);
    Q_INVOKABLE void saveAttachment(QString channel, QString message, QString object, QUrl destination);
    Q_INVOKABLE void synchronize();
    Q_INVOKABLE void loadDirectory(QString after = {});
    Q_INVOKABLE void loadServerProfile();
    Q_INVOKABLE void saveServerProfile(QString name, QString description, QString background, quint64 revision, QString requestId);
    Q_INVOKABLE void loadRequests();
    Q_INVOKABLE void loadRequestProfile(QString device);
    Q_INVOKABLE void approveRequest(QString device);
    Q_INVOKABLE void rejectRequest(QString device);
    Q_INVOKABLE void addDevice(QString channel, QString device);
    Q_INVOKABLE void removeDevice(QString channel, QString device);
    Q_INVOKABLE void revokeDevice();
    Q_INVOKABLE void loadRoles();
    Q_INVOKABLE void loadChannelOverrides(QString route);
    Q_INVOKABLE void saveChannelOverride(QString route, QString role, qint64 revision, int visibility, int read, int write);
    Q_INVOKABLE void loadAccountRoles(QString account);
    Q_INVOKABLE void loadRoleMembers(QString role, bool assigned, QString after = {});
    Q_INVOKABLE void putRole(QVariantMap role, quint64 revision, QString requestId);
    Q_INVOKABLE void reorderRoles(QVariantList positions, quint64 revision, QString requestId);
    Q_INVOKABLE void deleteRole(QString role, quint64 revision, QString requestId);
    Q_INVOKABLE void assignRole(QString account, QString role, bool remove, quint64 revision, QString requestId);
    Q_INVOKABLE void loadAudit(quint64 after = 0);
    Q_INVOKABLE void loadProfile(QString account);
    Q_INVOKABLE void prepareAvatar(QUrl file);
    Q_INVOKABLE void prepareServerIcon(QUrl file);
    Q_INVOKABLE void saveServerIcon(QString id, double x, double y, double zoom, QString shape);
    Q_INVOKABLE void cancelServerIcon();
    Q_INVOKABLE void removeServerIcon(quint64 revision, QString requestId);
    Q_INVOKABLE void saveAvatar(QString id, double x, double y, double zoom, QString shape);
    Q_INVOKABLE void cancelAvatar();
    Q_INVOKABLE void removeAvatar(QStringList heads);
    Q_INVOKABLE void saveProfileName(QString name, QStringList heads);
    Q_INVOKABLE void savePreferences(QVariantMap preferences);
    Q_INVOKABLE void copy(QString text);
    Q_INVOKABLE QString nginxExample(QUrl origin, QString backend, int port,
                                     int mode, QString tlsName) const;
    Q_INVOKABLE bool saveDeploymentText(QUrl destination, QString text) const;
    Q_INVOKABLE QString newId() const;
    Q_INVOKABLE void recordActivity();
    void poll();
    void platformLock(bool suspended);
    void platformWarning(QString message);
    void notificationEnvironment(bool visible, bool allowed, QString status);
    void openNotifications();
    Q_INVOKABLE void activateAlert(QString id);
    Q_INVOKABLE void muteServer(bool muted);
    Q_INVOKABLE void muteRoute(QString route, bool muted);
signals:
    void liveActivityChanged();
    void stateChanged();
    void busyChanged();
    void previewReady(QString image, QString text);
    void notificationApproved(QString id, QString title, QString body);
    void notificationsRequested();
    void conversationRequested();
private:
    friend class ControllerTest;
    static QByteArray clipboardPng(const QImage &source);
    void submit(const std::function<void()> &operation);
    void apply(const cords::Snapshot &snapshot);
    void hideWhileLocking();
    rust::Box<cords::Desktop> m_desktop;
    InputSession m_inputs;
    SpeakerSession m_speakers;
    QTimer m_poll;
    QVariantMap m_state;
    QString m_platformWarning;
    QString m_notificationStatus;
    QVariantMap m_liveActivity;
    void pollActivity();
    Rows m_accounts, m_servers, m_navigation, m_channels, m_messages, m_members, m_devices, m_requests, m_recoveries, m_roles, m_audit, m_notifications;
    bool m_busy = false;
    bool m_locking = false;
    QPointer<InlineMedia> m_inlineTarget;
    quint64 m_inlineTicket = 0;
    QString m_inlineUrl;
    struct WebsiteResult { QString title, failure; };
    QHash<QString, WebsiteResult> m_titles;
    void pollInline();
    quint64 m_completed = 0;
};
