#include "controller.h"
#include "rowfilter.h"
#include "platformevents.h"
#include "jxlimage.h"
#include "inlinemedia.h"
#include <algorithm>
#include <QQmlComponent>
#include <QQmlEngine>
#include <QClipboard>
#include <QDir>
#include <QFile>
#include <QPointer>
#include <QThreadPool>
#include <QQuickWindow>
#include <QTcpServer>
#include <QTcpSocket>
#include <QTemporaryDir>
#include <QTest>
#include <QSignalSpy>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#ifdef Q_OS_WIN
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#endif

class ControllerTest : public QObject {
    Q_OBJECT
private slots:
    void initTestCase() {
#ifdef Q_OS_WIN
        QGuiApplication::setFont(QFont(QStringLiteral("Segoe UI")));
#endif
        qmlRegisterUncreatableType<Controller>("Cords", 1, 0, "Controller", "Test owned");
        qmlRegisterUncreatableType<Rows>("Cords", 1, 0, "Rows", "Test owned");
        qmlRegisterType<RowFilter>("Cords", 1, 0, "RowFilter");
        qmlRegisterUncreatableType<InputSession>("Cords", 1, 0, "InputSession", "Controller owned");
        qmlRegisterUncreatableType<SpeakerSession>("Cords", 1, 0, "SpeakerSession", "Controller owned");
        qmlRegisterType<InlineMedia>("Cords", 1, 0, "InlineMedia");
        qmlRegisterType<JxlImage>("Cords", 1, 0, "JxlImage");
        const auto qmlPath = QStringLiteral(CORDS_QML_DIR);
        qmlRegisterSingletonType(QUrl::fromLocalFile(qmlPath + "/Theme.qml"), "Cords", 1, 0, "Theme");
    }
    void addServerOpensCreateAndJoin() {
        QTemporaryDir state;
        Controller controller(state.path(), QStringLiteral(CORDS_TEST_MIGRATIONS), {});
        QTRY_VERIFY_WITH_TIMEOUT(!controller.state().isEmpty(), 5000);
        controller.m_poll.stop();
        QQmlEngine engine;
        QQmlComponent component(&engine, QUrl::fromLocalFile(QStringLiteral(CORDS_QML_DIR) + "/Shell.qml"));
        QQuickWindow window;
        QScopedPointer<QObject> shell(component.createWithInitialProperties({{"desktop", QVariant::fromValue(&controller)}}));
        QVERIFY2(shell, qPrintable(component.errorString()));
        auto *item = qobject_cast<QQuickItem *>(shell.data());
        QVERIFY(item);
        item->setParentItem(window.contentItem());
        window.resize(1180, 760);
        item->setSize(window.size());
        window.show();
        auto *add = shell->findChild<QObject *>("addServerDialog");
        auto *create = shell->findChild<QObject *>("createServerDialog");
        auto *join = shell->findChild<QObject *>("joinServerDialog");
        auto *addButton = shell->findChild<QObject *>("addServerAction");
        QVERIFY(add && create && join && addButton);
        QVERIFY(QMetaObject::invokeMethod(addButton, "click"));
        QTRY_VERIFY(add->property("opened").toBool());
        const auto capture = [&](const QString &name) {
            const auto path = qEnvironmentVariable("CORDS_DEPLOYMENT_SCREENSHOTS");
            if (path.isEmpty()) return true;
            return QDir().mkpath(path) && window.grabWindow().save(QDir(path).filePath(name + ".png"));
        };
        QVERIFY(capture("add-server"));
        auto *createButton = add->findChild<QObject *>("createServerAction");
        auto *joinButton = add->findChild<QObject *>("joinServerAction");
        QVERIFY(createButton && joinButton);
        QVERIFY(QMetaObject::invokeMethod(createButton, "click"));
        QTRY_VERIFY(create->property("opened").toBool());
        QVERIFY(capture("create-server"));
        auto *advanced = create->findChild<QObject *>("deploymentAdvanced");
        QVERIFY(advanced && !advanced->property("checked").toBool());
        auto *install = create->findChild<QObject *>("confirmDeploymentInstallation");
        QVERIFY(install && !install->property("visible").toBool());
        controller.m_state.insert("deployment", QVariantMap{
            {"planId", "fixture-plan"}, {"planSummary", "Fixture only. Create one isolated Compose project."},
            {"planNeedsPassword", false}, {"finished", false}});
        emit controller.stateChanged();
        QVERIFY(create->setProperty("reviewRequested", true));
        QTRY_VERIFY(install->property("visible").toBool());
        QCOMPARE(install->property("text").toString(), QStringLiteral("Confirm and install on host"));
        QVERIFY(capture("review-docker-installation"));
        auto deployment = controller.m_state.value("deployment").toMap();
        deployment.insert("backendReady", true);
        deployment.insert("stage", "Backend ready.");
        controller.m_state.insert("deployment", deployment);
        emit controller.stateChanged();
        QTRY_COMPARE(install->property("text").toString(), QStringLiteral("Retry endpoint verification"));
        QVERIFY(QMetaObject::invokeMethod(create, "close"));
        QTRY_VERIFY(!create->property("opened").toBool());
        QVERIFY(QMetaObject::invokeMethod(create, "open"));
        QTRY_VERIFY(create->property("opened").toBool());
        QTRY_VERIFY(install->property("visible").toBool());
        QVERIFY(capture("retry-endpoint-verification"));
        QVERIFY(QMetaObject::invokeMethod(create, "close"));
        controller.m_state.insert("deployment", QVariantMap{});
        const QVariantMap saved{{"id", "saved-fixture"}, {"method", "Docker"},
            {"origin", "https://cords.example.org"}, {"host", "backend.example.org"}, {"port", 2222},
            {"user", "operator"}, {"backendPort", 4848}, {"routingMode", 1},
            {"upstreamName", "backend.example.org"}, {"proxyAddress", "192.0.2.10"},
            {"administratorCertificate", true}, {"certificate", "fixture public certificate"}};
        controller.m_state.insert("deploymentRecovery", QVariantList{saved});
        emit controller.stateChanged();
        QVERIFY(QMetaObject::invokeMethod(create, "open"));
        QTRY_VERIFY(create->property("opened").toBool());
        QVERIFY(QMetaObject::invokeMethod(create, "selectRecovery", Q_ARG(QVariant, QVariant(saved))));
        auto *resume = create->findChild<QObject *>("resumeSavedDeployment");
        QVERIFY(resume);
        QTRY_VERIFY(resume->property("visible").toBool());
        QVERIFY(!install->property("visible").toBool());
        QVERIFY(capture("saved-deployment"));
        QVERIFY(QMetaObject::invokeMethod(create, "close"));
        QVERIFY(QMetaObject::invokeMethod(add, "open"));
        QTRY_VERIFY(add->property("opened").toBool());
        QVERIFY(QMetaObject::invokeMethod(joinButton, "click"));
        QTRY_VERIFY(join->property("opened").toBool());
        QVERIFY(capture("join-server"));
    }
    void nginxExampleKeepsFrontendAndUpstreamIdentitySeparate() {
        QTemporaryDir state;
        QVERIFY(state.isValid());
        Controller controller(state.path(), QStringLiteral(CORDS_TEST_MIGRATIONS), {});
        const QUrl origin("https://cords.example.org");
        const auto config = controller.nginxExample(origin, "192.0.2.10", 4848, 1, "backend.example.org");
        QVERIFY(config.contains("server_name cords.example.org;"));
        QVERIFY(config.contains("proxy_ssl_name backend.example.org;"));
        QVERIFY(config.contains("proxy_ssl_verify on;"));
        QVERIFY(config.contains("proxy_pass https://192.0.2.10:4848;"));
        QVERIFY(config.contains("proxy_set_header Upgrade $http_upgrade;"));
        QVERIFY(controller.nginxExample(origin, "backend;include other", 4848, 1, "backend.example.org").isEmpty());
        QVERIFY(controller.nginxExample(origin, "192.0.2.10", 4848, 1, "").isEmpty());
        QVERIFY(controller.nginxExample(origin, "2001:db8::10", 4848, 2, "").contains("proxy_pass [2001:db8::10]:4848;"));
        QVERIFY(controller.nginxExample(origin, "192.0.2.10", 4848, 0, "").isEmpty());
        const auto destination = QUrl::fromLocalFile(state.filePath("cords.conf"));
        QVERIFY(controller.saveDeploymentText(destination, config));
        QFile saved(destination.toLocalFile());
        QVERIFY(saved.open(QIODevice::ReadOnly));
        QCOMPARE(saved.readAll(), config.toUtf8());
    }
    void liveServerDeploymentWorkflow() {
        const auto fixturePath = qEnvironmentVariable("CORDS_QT_DEPLOYMENT_FIXTURE");
        if (fixturePath.isEmpty()) QSKIP("Explicit disposable deployment fixture not selected");
        QFile fixture(fixturePath);
        QVERIFY(fixture.open(QIODevice::ReadOnly));
        const auto values = QJsonDocument::fromJson(fixture.readAll()).object();
        QCOMPARE(values["purpose"].toString(), QStringLiteral("confirmed-disposable-server"));
        const auto state = values["state"].toString();
        const auto artifacts = values["artifacts"].toString();
        QVERIFY(!state.isEmpty() && !QFileInfo::exists(state));
        QVERIFY(!artifacts.isEmpty() && QDir().mkpath(artifacts));
        Controller controller(state, QStringLiteral(CORDS_TEST_MIGRATIONS), {});
        QTRY_VERIFY_WITH_TIMEOUT(!controller.state().isEmpty(), 10000);
        controller.createAccount("Docker fixture owner", "Disposable Docker owner vault 84176!", false);
        QTRY_VERIFY_WITH_TIMEOUT(!controller.busy(), 60000);
        QVERIFY2(controller.state().value("unlocked").toBool(), qPrintable(controller.state().value("error").toString()));
        QQmlEngine engine;
        QQmlComponent component(&engine, QUrl::fromLocalFile(QStringLiteral(CORDS_QML_DIR) + "/Shell.qml"));
        QQuickWindow window;
        QScopedPointer<QObject> shell(component.createWithInitialProperties({{"desktop", QVariant::fromValue(&controller)}}));
        QVERIFY2(shell, qPrintable(component.errorString()));
        auto *item = qobject_cast<QQuickItem *>(shell.data());
        QVERIFY(item);
        item->setParentItem(window.contentItem());
        window.resize(1180, 760);
        item->setSize(window.size());
        window.show();
        auto *add = shell->findChild<QObject *>("addServerDialog");
        auto *create = shell->findChild<QObject *>("createServerDialog");
        auto *addAction = shell->findChild<QObject *>("addServerAction");
        QVERIFY(add && create && addAction && QMetaObject::invokeMethod(addAction, "click"));
        QTRY_VERIFY(add->property("opened").toBool());
        auto *createAction = add->findChild<QObject *>("createServerAction");
        QVERIFY(createAction && QMetaObject::invokeMethod(createAction, "click"));
        QTRY_VERIFY(create->property("opened").toBool());
        const auto preflight = [&] { return controller.state().value("deployment").toMap(); };
        const auto testConnection = [&] {
            controller.testDeployment(values["host"].toString(), values["port"].toInt(22),
                values["username"].toString(), 0, QUrl::fromLocalFile(values["key"].toString()), {});
        };
        testConnection();
        QTRY_VERIFY_WITH_TIMEOUT(!controller.busy(), 55000);
        QVERIFY2(!preflight().value("fingerprint").toString().isEmpty(), qPrintable(controller.state().value("error").toString()));
        QCOMPARE(preflight().value("fingerprint").toString(), values["fingerprint"].toString());
        controller.confirmDeploymentHost(values["fingerprint"].toString());
        QTRY_VERIFY_WITH_TIMEOUT(!controller.busy(), 10000);
        testConnection();
        QTRY_VERIFY_WITH_TIMEOUT(!controller.busy(), 55000);
        QCOMPARE(preflight().value("architecture").toString(), values["architecture"].toString());
        QVERIFY(create->setProperty("reviewRequested", true));
        const auto native = values["native"].toBool();
        if (native) {
            QVERIFY2(preflight().value("nativeAvailable").toBool(), qPrintable(preflight().value("nativeStatus").toString()));
            auto *advanced = create->findChild<QObject *>("deploymentAdvanced");
            auto *nativeMethod = create->findChild<QObject *>("nativeInstallationMethod");
            QVERIFY(advanced && nativeMethod && QMetaObject::invokeMethod(advanced, "click"));
            QTRY_VERIFY(nativeMethod->property("visible").toBool());
            QVERIFY(QMetaObject::invokeMethod(nativeMethod, "click"));
            QVERIFY(nativeMethod->property("checked").toBool());
        }
        controller.prepareDeployment(native ? "Cords native fixture" : "Cords Docker fixture",
            values["origin"].toString(), values["digest"].toString(), native,
            values["backendPort"].toInt(), values["terminatingProxy"].toBool(),
            values["certificateNames"].toString(), values["certificateOrganization"].toString(),
            QUrl::fromLocalFile(values["certificate"].toString()),
            QUrl::fromLocalFile(values["privateKey"].toString()),
            QUrl::fromLocalFile(values["certificateCa"].toString()),
            values["certificateUpstream"].toString());
        QTRY_VERIFY_WITH_TIMEOUT(!controller.busy(), 30000);
        QVERIFY2(!preflight().value("planId").toString().isEmpty(), qPrintable(controller.state().value("error").toString()));
        QVERIFY(preflight().value("planSummary").toString().contains(values["digest"].toString()));
        QVERIFY(preflight().value("planSummary").toString().contains(values["origin"].toString()));
        if (values.contains("certificate")) {
            QVERIFY(preflight().value("planSummary").toString().contains("Administrator-provided certificate"));
            QVERIFY(preflight().value("planSummary").toString().contains("admin-tls"));
        }
        auto *install = create->findChild<QObject *>("confirmDeploymentInstallation");
        QVERIFY(install && install->property("visible").toBool());
        QVERIFY(window.grabWindow().save(QDir(artifacts).filePath("deployment-review.png")));
        QVERIFY(QMetaObject::invokeMethod(install, "click"));
        QTRY_VERIFY_WITH_TIMEOUT(!controller.busy(), 600000);
        if (values["expectIdentityFailure"].toBool()) {
            QVERIFY(!preflight().value("finished").toBool());
            const auto error = controller.state().value("error").toString();
            QVERIFY2(error.contains("different Cords signing identity"), qPrintable(error));
            QCOMPARE(controller.servers()->rowCount(), 0);
            QVERIFY(window.grabWindow().save(QDir(artifacts).filePath("deployment-identity-mismatch.png")));
            return;
        }
        const auto proxyReady = values["proxyReady"].toString();
        if (!preflight().value("finished").toBool() && !proxyReady.isEmpty()) {
            QTRY_VERIFY_WITH_TIMEOUT(QFileInfo::exists(proxyReady), 60000);
            QVERIFY(QMetaObject::invokeMethod(install, "click"));
            QTRY_VERIFY_WITH_TIMEOUT(!controller.busy(), 600000);
        }
        QVERIFY2(preflight().value("finished").toBool(), qPrintable(controller.state().value("error").toString()));
        QCOMPARE(controller.state().value("origin").toString(), values["origin"].toString());
        QCOMPARE(controller.state().value("admission").toString(), QStringLiteral("active"));
        QCOMPARE(controller.servers()->rowCount(), 1);
        QVERIFY(window.grabWindow().save(QDir(artifacts).filePath("deployment-complete.png")));
        QVERIFY(QMetaObject::invokeMethod(create, "close"));
        QTRY_VERIFY_WITH_TIMEOUT(!controller.busy(), 10000);
        for (bool isPublic : {true, false}) {
            const auto channel = isPublic ? QStringLiteral("Fixture public") : QStringLiteral("Fixture encrypted");
            controller.createChannel(channel, isPublic);
            QTRY_VERIFY_WITH_TIMEOUT(!controller.busy(), 45000);
            QString route;
            for (int i = 0; i < controller.channels()->rowCount(); ++i) {
                const auto row = controller.channels()->get(i);
                if (row.value("name").toString() == channel) route = row.value("id").toString();
            }
            QVERIFY2(!route.isEmpty(), qPrintable(controller.state().value("error").toString()));
            controller.selectChannel(route);
            QTRY_VERIFY_WITH_TIMEOUT(!controller.busy(), 45000);
            const auto message = channel + " message";
            controller.sendMessage(route, message);
            QTRY_VERIFY_WITH_TIMEOUT(!controller.busy() && controller.messages()->rowCount() > 0, 45000);
            QCOMPARE(controller.messages()->get(controller.messages()->rowCount() - 1).value("body").toString(), message);
            if (!isPublic) {
                const QByteArray contents("Synthetic encrypted Docker attachment");
                QFile source(QDir(artifacts).filePath("fixture.txt"));
                QVERIFY(source.open(QIODevice::WriteOnly));
                QCOMPARE(source.write(contents), qint64(contents.size()));
                source.close();
                controller.stageAttachments(route, {QUrl::fromLocalFile(source.fileName())});
                const auto drafts = [&] { return controller.state().value("attachmentDrafts").toList(); };
                QTRY_VERIFY_WITH_TIMEOUT(!controller.busy() && drafts().size() == 1, 45000);
                const auto attachment = drafts().first().toMap().value("id").toString();
                QVERIFY(!attachment.isEmpty());
                const auto attachmentMessage = QStringLiteral("Fixture encrypted attachment");
                controller.sendWithAttachments(route, attachmentMessage, {attachment});
                const auto lastMessage = [&] {
                    return controller.messages()->get(controller.messages()->rowCount() - 1);
                };
                QTRY_COMPARE_WITH_TIMEOUT(lastMessage().value("body").toString(), attachmentMessage, 45000);
                QTRY_VERIFY_WITH_TIMEOUT(lastMessage().value("attachments").toList().size() == 1, 45000);
                const auto received = lastMessage().value("attachments").toList();
                QCOMPARE(received.first().toMap().value("id").toString(), attachment);
                QFile saved(QDir(artifacts).filePath("saved.txt"));
                controller.saveAttachment(route, lastMessage().value("id").toString(), attachment,
                    QUrl::fromLocalFile(saved.fileName()));
                QTRY_VERIFY_WITH_TIMEOUT(!controller.busy() && saved.exists(), 45000);
                QVERIFY(saved.open(QIODevice::ReadOnly));
                QCOMPARE(saved.readAll(), contents);
            }
        }
        QFile account(QDir(artifacts).filePath("fixture-account"));
        QVERIFY(account.open(QIODevice::WriteOnly));
        QVERIFY(account.write(controller.state().value("account").toString().toUtf8()) > 0);
        QVERIFY(window.grabWindow().save(QDir(artifacts).filePath("deployment-open-server.png")));
        controller.lockAccount();
        QTRY_VERIFY_WITH_TIMEOUT(!controller.busy() && !controller.state().value("unlocked").toBool(), 45000);
    }
    void liveServerDeploymentReconnect() {
        const auto fixturePath = qEnvironmentVariable("CORDS_QT_DEPLOYMENT_FIXTURE");
        if (fixturePath.isEmpty()) QSKIP("Explicit disposable deployment fixture not selected");
        QFile fixture(fixturePath);
        QVERIFY(fixture.open(QIODevice::ReadOnly));
        const auto values = QJsonDocument::fromJson(fixture.readAll()).object();
        QCOMPARE(values["purpose"].toString(), QStringLiteral("confirmed-disposable-server"));
        QFile account(QDir(values["artifacts"].toString()).filePath("fixture-account"));
        QVERIFY(account.open(QIODevice::ReadOnly));
        const auto accountId = QString::fromUtf8(account.readAll());
        QVERIFY(!accountId.isEmpty());
        Controller controller(values["state"].toString(), QStringLiteral(CORDS_TEST_MIGRATIONS), {});
        QTRY_VERIFY_WITH_TIMEOUT(!controller.state().isEmpty(), 10000);
        controller.unlockAccount(accountId, "Disposable Docker owner vault 84176!");
        QTRY_VERIFY_WITH_TIMEOUT(!controller.busy(), 60000);
        QVERIFY2(controller.state().value("unlocked").toBool(), qPrintable(controller.state().value("error").toString()));
        QCOMPARE(controller.state().value("origin").toString(), values["origin"].toString());
        QCOMPARE(controller.state().value("admission").toString(), QStringLiteral("active"));
        QCOMPARE(controller.servers()->rowCount(), 1);
        const auto route = controller.state().value("route").toString();
        QVERIFY(!route.isEmpty());
        const auto message = QStringLiteral("Fixture message after restarting the server");
        controller.sendMessage(route, message);
        const auto lastMessage = [&] {
            return controller.messages()->get(controller.messages()->rowCount() - 1);
        };
        QTRY_COMPARE_WITH_TIMEOUT(lastMessage().value("body").toString(), message, 45000);
        QTRY_COMPARE_WITH_TIMEOUT(lastMessage().value("transmission").toString(), QStringLiteral("Accepted by server"), 45000);
        controller.lockAccount();
        QTRY_VERIFY_WITH_TIMEOUT(!controller.busy() && !controller.state().value("unlocked").toBool(), 45000);
    }
#ifdef Q_OS_LINUX
    void ambiguousFallbackSavePathIsRejected() {
        QTemporaryDir state;
        Controller controller(state.path(), QStringLiteral(CORDS_TEST_MIGRATIONS), {});
        controller.m_poll.stop();
        controller.saveAttachment("channel", "message", "attachment",
            QUrl::fromLocalFile(state.filePath("picker//home/testuser/intended.txt")));
        QCOMPARE(controller.state().value("error").toString(),
                 QStringLiteral("Choose the destination folder, then enter a file name"));
        QVERIFY(!controller.busy());
    }
#endif
    void productionQmlHoverProfilesAndLayouts() {
        const auto qmlPath = QStringLiteral(CORDS_QML_DIR);
        QTemporaryDir state;
        Controller controller(state.path(), QStringLiteral(CORDS_TEST_MIGRATIONS), {});
        QTRY_VERIFY_WITH_TIMEOUT(!controller.state().isEmpty(), 5000);
        controller.m_poll.stop();
        QFile fixture(QStringLiteral(CORDS_TEST_IMAGE));
        QVERIFY(fixture.open(QIODevice::ReadOnly));
        const auto imageData = "data:image/jxl;base64," + fixture.readAll().toBase64();
        // Presentation-only fixture: no account/server or delivery claim.
        const QVariantMap person{{"image", QString::fromLatin1(imageData)}, {"shape", "circle"}};
        controller.m_state = {{"account", "local-test"}, {"route", "test-channel"}, {"admission", "active"},
            {"origin", "https://presentation.invalid"}, {"directoryLoaded", true}, {"canApprove", true}, {"requestsLoaded", true}, {"serverProfile", QVariantMap{{"supported", true}, {"loaded", true}, {"canEdit", true}, {"revision", 3}, {"name", "Cords community"}, {"description", "A signed community profile with durable server-owned presentation."}}},
            {"people", QVariantMap{{"test-person", person}}},
            {"profile", QVariantMap{{"account", "test-person"}, {"name", "Test person"}, {"image", QString::fromLatin1(imageData)}}}};
        controller.m_busy = true; // prevents fixture UI from submitting operations
        auto serverProfile = controller.m_state.value("serverProfile").toMap();
        serverProfile.insert("image", QString::fromLatin1(imageData));
        serverProfile.insert("shape", "circle");
        serverProfile.insert("hasIcon", true);
        controller.m_state.insert("serverProfile", serverProfile);
        controller.servers()->replace({{{"id", "test-server"}, {"name", "Cords community"}, {"origin", "https://presentation.invalid"}, {"selected", true}, {"state", "active"}, {"image", QString::fromLatin1(imageData)}, {"shape", "circle"}}});
        controller.channels()->replace({{{"id", "test-channel"}, {"name", "general"}, {"mode", "encrypted"}, {"joined", true}}});
        controller.messages()->replace({
            {{"id", "test-message"}, {"account", "test-person"}, {"author", "Test person"}, {"body", "Local presentation fixture. Hover anywhere in this message to play its avatar."}, {"timestamp", 1700000000}},
            {{"id", "followup"}, {"account", "test-person"}, {"author", "Test person"}, {"body", "A grouped follow-up from the same verified account."}, {"timestamp", 1700000060}},
            {{"id", "other-account"}, {"account", "other-test-person"}, {"author", "Test person"}, {"body", "The same display name belongs to a different account: begin a new group."}, {"timestamp", 1700000120}}});
        controller.requests()->replace({{{"id", "verified-device"}, {"account", "verified-account"}, {"name", "Applicant"}, {"status", "pending"}, {"requestedAt", 1700000000}}});
        controller.members()->replace({{{"id", "test-person"}, {"name", "Test person"}, {"group", "Members"}, {"roles", QStringList{"fixture-role"}}}});
        controller.roles()->replace({{{"id", "fixture-role"}, {"name", "Community guides"}, {"color", "#8dc4e7"}}});
        QQmlEngine engine;
        QQmlComponent component(&engine, QUrl::fromLocalFile(qmlPath + "/Shell.qml"));
        QQuickWindow window;
        QScopedPointer<QObject> shell(component.createWithInitialProperties({{"desktop", QVariant::fromValue(&controller)}}));
        QVERIFY2(shell, qPrintable(component.errorString()));
        auto *item = qobject_cast<QQuickItem *>(shell.data());
        QVERIFY(item);
        window.setColor(QColor("#313338"));
        window.resize(1180, 760); item->setParentItem(window.contentItem()); item->setSize(window.size());
        window.show();
        emit controller.stateChanged();
        QTest::qWait(100);
        const std::function<QQuickItem *(QQuickItem *, const QString &)> findVisible = [&findVisible](QQuickItem *root, const QString &name) -> QQuickItem * {
            if (root->objectName() == name && root->isVisible()) return root;
            for (auto *child : root->childItems()) if (auto *found = findVisible(child, name)) return found;
            return nullptr;
        };
        QQuickItem *message = nullptr;
        int groupedRows = 0;
        const std::function<void(QQuickItem *)> countGroups = [&countGroups, &groupedRows, &message](QQuickItem *root) {
            if (root->objectName() == "messageRow") {
                if (root->property("grouped").toBool()) ++groupedRows;
                if (root->property("row").toMap().value("id") == "test-message") message = root;
            }
            for (auto *child : root->childItems()) countGroups(child);
        };
        countGroups(item);
        qInfo() << "Rendered message grouping count" << groupedRows;
        QCOMPARE(groupedRows, 1);
        QVERIFY(message && !message->property("grouped").toBool());
        auto *serverIcon = findVisible(item, "serverRailIcon");
        QVERIFY(serverIcon);
        auto *serverImage = serverIcon->findChild<JxlImage *>("avatarPlayback");
        QVERIFY(serverImage);
        QTRY_VERIFY_WITH_TIMEOUT(serverImage->ready(), 90000);
        auto *member = findVisible(item, "memberRow");
        QVERIFY(message && member);
        auto *messageImage = message->findChild<JxlImage *>("avatarPlayback");
        auto *memberImage = member->findChild<JxlImage *>("avatarPlayback");
        QVERIFY(messageImage && memberImage);
        QTRY_VERIFY_WITH_TIMEOUT(messageImage->ready() && memberImage->ready(), 90000);
        QVERIFY(!messageImage->playing() && !memberImage->playing());
        QTest::mouseMove(&window, message->mapToScene(QPointF(message->width() - 20, message->height() / 2)).toPoint());
        QTRY_VERIFY(messageImage->playing());
        QTRY_VERIFY_WITH_TIMEOUT(messageImage->frameNumber() >= 2, 15000);
        QVERIFY(!memberImage->playing());
        QTest::mouseMove(&window, member->mapToScene(QPointF(80, member->height() / 2)).toPoint());
        QTRY_VERIFY(memberImage->playing());
        QTRY_VERIFY(!messageImage->playing());
        QCOMPARE(messageImage->frameNumber(), 1);
        QTRY_VERIFY_WITH_TIMEOUT(memberImage->frameNumber() >= 2, 15000);
        QTest::mouseMove(&window, QPoint(600, 10));
        QTRY_VERIFY(!memberImage->playing());
        QCOMPARE(memberImage->frameNumber(), 1);
        QVERIFY(window.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/ui-fixture-wide.png"));
        auto *card = item->findChild<QObject *>("accountCard");
        QVERIFY(card);
        QVERIFY(QMetaObject::invokeMethod(card, "openFor", Q_ARG(QVariant, "test-person"), Q_ARG(QVariant, QVariant::fromValue(member))));
        QTRY_VERIFY(card->property("opened").toBool());
        QVERIFY(!card->property("modal").toBool());
        QVERIFY(card->property("x").toReal() >= 12 && card->property("x").toReal() + card->property("width").toReal() <= window.width() - 12);
        auto *cardAvatar = card->findChild<QObject *>("accountCardAvatar");
        QVERIFY(cardAvatar);
        QTRY_VERIFY(cardAvatar->property("playing").toBool());
        QTest::qWait(150);
        QVERIFY(window.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/ui-fixture-account-card.png"));
        auto *details = card->findChild<QQuickItem *>("accountCardDetails");
        QVERIFY(details);
        QTest::mouseClick(&window, Qt::LeftButton, Qt::NoModifier, details->mapToScene(QPointF(details->width() / 2, details->height() / 2)).toPoint());
        QTRY_VERIFY(card->property("details").toBool());
        // A real profile refresh can reset the directory while the card is open.
        // Restore to the current account row rather than a deleted delegate.
        controller.members()->replace({{{"id", "test-person"}, {"name", "Test person"}, {"group", "Members"}, {"roles", QStringList{"fixture-role"}}}});
        QTest::qWait(100);
        member = findVisible(item, "memberRow");
        QVERIFY(member);
        QTest::keyClick(&window, Qt::Key_Escape);
        QTRY_VERIFY(!card->property("opened").toBool());
        QTRY_VERIFY(member->hasActiveFocus());
        auto *search = item->findChild<QQuickItem *>("messageSearch");
        auto *emptySearch = item->findChild<QQuickItem *>("conversationEmptyState");
        QVERIFY(search && emptySearch);
        QTest::keyClick(&window, Qt::Key_F, Qt::ControlModifier);
        QTRY_VERIFY(search->hasActiveFocus());
        search->setProperty("text", "no-such-loaded-body-token");
        QTRY_VERIFY(emptySearch->isVisible());
        QCOMPARE(emptySearch->property("title").toString(), QString("No loaded messages match"));
        QTest::keyClick(&window, Qt::Key_Escape);
        QTRY_COMPARE(search->property("text").toString(), QString());
        QTRY_VERIFY(!emptySearch->isVisible());
        message->forceActiveFocus();
        QTest::keyClick(&window, Qt::Key_Menu);
        auto *messageMenu = message->findChild<QObject *>("messageContextMenu");
        QVERIFY(messageMenu);
        QTRY_VERIFY(messageMenu->property("opened").toBool());
        QVERIFY(window.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/ui-fixture-message-menu.png"));
        QTest::keyClick(&window, Qt::Key_Escape);
        QTRY_VERIFY(!messageMenu->property("opened").toBool());
        message->forceActiveFocus();
        QTest::keyClick(&window, Qt::Key_F10, Qt::ShiftModifier);
        QTRY_VERIFY(messageMenu->property("opened").toBool());
        QTest::keyClick(&window, Qt::Key_Escape);
        QTRY_VERIFY(!messageMenu->property("opened").toBool());
        auto *body = findVisible(message, "messageText");
        QVERIFY(body && body->property("selectByMouse").toBool());
        QTest::mouseClick(&window, Qt::RightButton, Qt::NoModifier,
                          body->mapToScene(QPointF(4, body->height() / 2)).toPoint());
        QTRY_VERIFY(messageMenu->property("opened").toBool());
        QTest::keyClick(&window, Qt::Key_Escape);
        QTRY_VERIFY(!messageMenu->property("opened").toBool());
        auto *profile = item->findChild<QObject *>("expandedProfile");
        QVERIFY(profile);
        profile->setProperty("account", "test-person");
        QVERIFY(QMetaObject::invokeMethod(profile, "open"));
        auto *profileAvatar = profile->findChild<QObject *>("publicProfileAvatar");
        QVERIFY(profileAvatar);
        auto *profileImage = profileAvatar->findChild<JxlImage *>("avatarPlayback");
        QVERIFY(profileImage);
        QTRY_VERIFY(profileImage->playing());
        QTRY_VERIFY_WITH_TIMEOUT(profileImage->frameNumber() >= 2, 15000);
        QVERIFY(window.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/ui-fixture-profile.png"));
        QVERIFY(QMetaObject::invokeMethod(profile, "close"));
        QTRY_VERIFY(!profileImage->playing());
        window.resize(680, 520); item->setSize(window.size());
        QTest::qWait(150);
        QVERIFY(window.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/ui-fixture-narrow.png"));
        QVERIFY(QMetaObject::invokeMethod(profile, "open"));
        QTest::qWait(200);
        QVERIFY(window.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/ui-fixture-profile-narrow.png"));
        QVERIFY(QMetaObject::invokeMethod(profile, "close"));
        item->setProperty("showSettings", true);
        auto *settings = item->findChild<QObject *>("accountSettings");
        QVERIFY(settings);
        settings->setProperty("section", "Audio");
        auto *volume = settings->findChild<QQuickItem *>("speakerVolume");
        QTRY_VERIFY(volume && volume->isVisible());
        volume->forceActiveFocus(Qt::TabFocusReason);
        QTest::keyClick(&window, Qt::Key_Left);
        QTRY_COMPARE(controller.speakers()->volume(), 99);
        QVERIFY(!settings->property("dirty").toBool());
        QVERIFY(window.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/audio-narrow.png"));
        settings->setProperty("section", "Privacy");
        QTest::qWait(150);
        QVERIFY(window.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/ui-fixture-settings-narrow.png"));
        window.resize(1180, 760); item->setSize(window.size());
        settings->setProperty("section", "Appearance");
        QTest::qWait(150);
        QVERIFY(window.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/ui-fixture-settings.png"));
        QVERIFY(settings->property("width").toReal() > 1100);
        QSignalSpy closeRequested(settings, SIGNAL(closeRequested()));
        QVERIFY(QMetaObject::invokeMethod(settings, "change", Q_ARG(QVariant, "name"), Q_ARG(QVariant, "Unsaved nickname")));
        QVERIFY(QMetaObject::invokeMethod(settings, "requestClose"));
        QTRY_VERIFY(settings->property("modalOpen").toBool());
        QCOMPARE(closeRequested.count(), 0);
        auto *discard = settings->findChild<QObject *>("discardPreferences");
        QVERIFY(discard);
        QVERIFY(QMetaObject::invokeMethod(discard, "close"));
        QVERIFY(settings->property("dirty").toBool());
        QVERIFY(QMetaObject::invokeMethod(settings, "reload"));
        QVERIFY(QMetaObject::invokeMethod(settings, "requestClose"));
        QCOMPARE(closeRequested.count(), 1);
        item->setProperty("showSettings", false);
        item->setProperty("showAdmin", true);
        auto *admin = item->findChild<QObject *>("serverSettings");
        QVERIFY(admin);
        controller.roles()->replace({{{"id", "fixture-role"}, {"name", "Community guides"}, {"color", "#8dc4e7"}, {"priority", 1}}});
        for (const auto size : {QSize(1920, 1080), QSize(680, 520)}) {
            window.resize(size); item->setSize(size);
            for (int section : {0, 1, 2, 3, 6, 7}) {
                admin->setProperty("page", section);
                QTest::qWait(100);
                QVERIFY(window.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT)
                    + QString("/ui-fixture-admin-%1-%2.png").arg(section).arg(size.width())));
            }
            QVERIFY(admin->property("width").toReal() >= size.width() - 1);
        }
        admin->setProperty("page", 0);
        controller.m_state["serverIconDraft"] = QVariantMap{{"id", "server-icon-fixture"}, {"image", QString::fromLatin1(imageData)}, {"width", 100}, {"height", 100}};
        emit controller.stateChanged();
        auto *iconEditor = admin->findChild<QObject *>("serverIconEditor");
        QVERIFY(iconEditor);
        QTRY_VERIFY(iconEditor->property("visible").toBool());
        QVERIFY(iconEditor->property("height").toReal() <= window.height() - 16);
        QVERIFY(admin->property("modalOpen").toBool());
        controller.m_state.remove("serverIconDraft");
        emit controller.stateChanged();
        QTRY_VERIFY(!iconEditor->property("visible").toBool());
        QTest::keyClick(&window, Qt::Key_Escape);
        QTRY_VERIFY(!item->property("showAdmin").toBool());
        item->setParentItem(nullptr);
        QThreadPool::globalInstance()->waitForDone();
    }
    void websiteCardRequiresConsentAndClearsOnOptOut() {
        QTemporaryDir state;
        Controller controller(state.path(), QStringLiteral(CORDS_TEST_MIGRATIONS), {});
        QTRY_VERIFY_WITH_TIMEOUT(!controller.state().isEmpty(), 5000);
        controller.m_poll.stop();
        controller.m_state = {{"unlocked", true}, {"account", "a"}, {"server", "s"},
                              {"route", "channel"}, {"connected", true}};
        const QString url = "https://example.org";
        // A cache hit exercises the real rendering path without contacting a website.
        controller.m_titles.insert(url, Controller::WebsiteResult{"<b>Unverified title</b>", {}});
        QQmlEngine engine;
        QQmlComponent component(&engine, QUrl::fromLocalFile(QStringLiteral(CORDS_QML_DIR) + "/MessagePreview.qml"));
        QScopedPointer<QObject> card(component.createWithInitialProperties({
            {"desktop", QVariant::fromValue(&controller)}, {"messageId", "ref"},
            {"route", "channel"}, {"inView", true}, {"website", url}}));
        QVERIFY2(card, qPrintable(component.errorString()));
        auto *surface = card->findChild<InlineMedia *>("inlineSurface");
        QVERIFY(surface);
        QVERIFY(!card->property("permitted").toBool());
        QVERIFY(!controller.requestInline(surface, "channel", "ref", {}, url, false));
        controller.m_state["preferences"] = QVariantMap{{"linkPreviews", true}};
        emit controller.stateChanged();
        QTRY_COMPARE(surface->title(), controller.m_titles[url].title);
        auto *label = card->findChild<QObject *>("previewCaption");
        QVERIFY(label);
        QCOMPARE(label->property("text").toString(), controller.m_titles[url].title);
        QCOMPARE(label->property("textFormat").toInt(), int(Qt::PlainText));
        controller.m_state["previewsAllowed"] = false;
        emit controller.stateChanged();
        QVERIFY(!surface->loaded() && !card->property("permitted").toBool());
        controller.m_titles[url] = {{}, "Website redirects are blocked"};
        controller.m_state["previewsAllowed"] = true;
        emit controller.stateChanged();
        QTRY_VERIFY(surface->loaded());
        QVERIFY(surface->failed());
        QCOMPARE(label->property("text").toString(), QStringLiteral("Website redirects are blocked"));
        controller.m_state["preferences"] = QVariantMap{{"linkPreviews", false}};
        emit controller.stateChanged();
        QVERIFY(!surface->loaded() && surface->title().isEmpty() && surface->failureReason().isEmpty());
        QVERIFY(!card->property("permitted").toBool());
    }

    void interactionDialogsClearOnNavigation() {
        QTemporaryDir state;
        Controller controller(state.path(), QStringLiteral(CORDS_TEST_MIGRATIONS), {});
        QTRY_VERIFY_WITH_TIMEOUT(!controller.state().isEmpty(), 5000);
        controller.m_poll.stop();
        // Presentation-only input test; this does not claim a server authorized sending.
        controller.m_state = {{"unlocked", true}, {"account", "account-a"}, {"server", "server-a"}, {"route", "channel-a"}, {"admission", "active"}, {"connected", true}};
        controller.channels()->replace({{{"id", "channel-a"}, {"name", "general"}, {"mode", "public"}, {"joined", true}}, {{"id", "channel-b"}, {"name", "other"}, {"mode", "encrypted"}, {"joined", false}}});
        QQmlEngine engine;
        QQmlComponent component(&engine, QUrl::fromLocalFile(QStringLiteral(CORDS_QML_DIR) + "/Shell.qml"));
        QQuickWindow window;
        QScopedPointer<QObject> shell(component.createWithInitialProperties({{"desktop", QVariant::fromValue(&controller)}}));
        QVERIFY2(shell, qPrintable(component.errorString()));
        auto *item = qobject_cast<QQuickItem *>(shell.data());
        QVERIFY(item);
        window.resize(1024, 768); item->setParentItem(window.contentItem()); item->setSize(window.size()); window.show();
        emit controller.stateChanged();
        auto *dialog = shell->findChild<QObject *>("messageInteraction");
        QVERIFY(dialog);
        const QVariant row = QVariantMap{{"id", "reference"}, {"link", "https://example.org"}};
        controller.members()->replace({{{"id", "account-a"}, {"name", "Alex"}},
                                       {{"id", "account-b"}, {"name", "Alex"}}});
        QVERIFY(QMetaObject::invokeMethod(dialog, "begin", Q_ARG(QVariant, QString("Mention")), Q_ARG(QVariant, row)));
        auto *search = shell->findChild<QObject *>("mentionSearch");
        auto *choice = shell->findChild<QObject *>("mentionChoice");
        QVERIFY(search && choice);
        search->setProperty("text", "@alex");
        QTRY_COMPARE(choice->property("count").toInt(), 3);
        search->setProperty("text", "ACCOUNT-B");
        QTRY_COMPARE(choice->property("count").toInt(), 2);
        QVERIFY(QMetaObject::invokeMethod(search, "accepted"));
        QCOMPARE(choice->property("currentValue").toString(), QStringLiteral("account-b"));
        search->setProperty("text", "no match");
        QTRY_COMPARE(choice->property("count").toInt(), 1);
        QVERIFY(choice->property("currentValue").toString().isEmpty());
        QVERIFY(QMetaObject::invokeMethod(dialog, "begin", Q_ARG(QVariant, QString("Reply")), Q_ARG(QVariant, row)));
        QTRY_VERIFY(dialog->property("visible").toBool());
        controller.m_state["route"] = "channel-b";
        emit controller.stateChanged();
        QTRY_VERIFY(!dialog->property("visible").toBool());
        QVERIFY(dialog->property("targetId").toString().isEmpty());
        QVERIFY(QMetaObject::invokeMethod(dialog, "begin", Q_ARG(QVariant, QString("Reply")), Q_ARG(QVariant, row)));
        QTRY_VERIFY(dialog->property("visible").toBool());
        dialog->setProperty("submitting", true);
        controller.m_state["error"] = "Rejected before recording";
        emit controller.stateChanged();
        QVERIFY(dialog->property("visible").toBool());
        QVERIFY(!dialog->property("submitting").toBool());
        dialog->setProperty("submitting", true);
        controller.m_state["error"] = "Transmission outcome unknown";
        controller.m_state["recordedInteraction"] = 1;
        emit controller.stateChanged();
        QTRY_VERIFY(!dialog->property("visible").toBool());
        controller.m_state["error"] = "";
        emit controller.previewReady({}, "<b>untrusted</b>");
        auto *viewer = shell->findChild<QObject *>("attachmentViewer");
        auto *text = shell->findChild<QObject *>("attachmentPlainText");
        QVERIFY(viewer && text);
        QTRY_VERIFY(viewer->property("visible").toBool());
        QCOMPARE(text->property("text").toString(), QString("<b>untrusted</b>"));
        controller.m_state["unlocked"] = false;
        emit controller.stateChanged();
        QTRY_VERIFY(!viewer->property("visible").toBool());
        QVERIFY(text->property("text").toString().isEmpty());
    }

    void composerSeparatesDraftScopesAndExplainsDisabledSending() {
        QTemporaryDir state;
        Controller controller(state.path(), QStringLiteral(CORDS_TEST_MIGRATIONS), {});
        QTRY_VERIFY_WITH_TIMEOUT(!controller.state().isEmpty(), 5000);
        controller.m_poll.stop();
        // Presentation-only input test; this does not claim a server authorized sending.
        controller.m_state = {{"unlocked", true}, {"account", "account-a"}, {"server", "server-a"}, {"route", "channel-a"}, {"admission", "active"}, {"connected", true}};
        controller.channels()->replace({{{"id", "channel-a"}, {"name", "general"}, {"mode", "public"}, {"joined", true}}, {{"id", "channel-b"}, {"name", "other"}, {"mode", "encrypted"}, {"joined", false}}});
        QQmlEngine engine;
        QQmlComponent component(&engine, QUrl::fromLocalFile(QStringLiteral(CORDS_QML_DIR) + "/Shell.qml"));
        QQuickWindow window;
        QScopedPointer<QObject> shell(component.createWithInitialProperties({{"desktop", QVariant::fromValue(&controller)}}));
        QVERIFY2(shell, qPrintable(component.errorString()));
        auto *item = qobject_cast<QQuickItem *>(shell.data());
        QVERIFY(item);
        window.resize(1024, 768); item->setParentItem(window.contentItem()); item->setSize(window.size()); window.show();
        emit controller.stateChanged();
        auto *composer = shell->findChild<QQuickItem *>("messageComposer");
        auto *send = shell->findChild<QQuickItem *>("sendMessage");
        auto *feedback = shell->findChild<QObject *>("composerFeedback");
        QVERIFY(composer && send && feedback);
        QVERIFY(composer->isEnabled());
        QImage pixels(16, 16, QImage::Format_ARGB32);
        pixels.fill(Qt::red);
        pixels.setText("Comment", "private metadata");
        if (QGuiApplication::platformName() == "offscreen") {
            // Offscreen QPA owns an isolated, in-memory clipboard. The fake
            // account has no upload feature so paste must explain the block.
            QGuiApplication::clipboard()->setImage(pixels);
            composer->forceActiveFocus();
            QTRY_VERIFY(composer->hasActiveFocus());
            QTest::keySequence(&window, QKeySequence::Paste);
            QTRY_VERIFY(controller.state()["error"].toString().contains("paste images"));
            QGuiApplication::clipboard()->clear();
            controller.m_state.remove("error");
        }
        const auto png = Controller::clipboardPng(pixels);
        QVERIFY(!png.contains("private metadata"));
        QCOMPARE(QImage::fromData(png).pixelColor(0, 0), QColor(Qt::red));
        QVERIFY_EXCEPTION_THROWN(Controller::clipboardPng(QImage()), std::runtime_error);
        QVERIFY_EXCEPTION_THROWN(Controller::clipboardPng(QImage(9000, 1, QImage::Format_RGB32)), std::runtime_error);
        auto *viewer = shell->findChild<QObject *>("attachmentViewer");
        auto *fileText = shell->findChild<QObject *>("attachmentPlainText");
        QVERIFY(viewer && fileText);
        const QString literal = "<img src='https://invalid.example/pixel'>";
        emit controller.previewReady({}, literal);
        QTRY_VERIFY(viewer->property("opened").toBool());
        QCOMPARE(fileText->property("text").toString(), literal);
        QVERIFY(fileText->property("readOnly").toBool());
        controller.m_state["route"] = "channel-b"; emit controller.stateChanged();
        QVERIFY(fileText->property("text").toString().isEmpty());
        QTRY_VERIFY(!viewer->property("opened").toBool());
        controller.m_state["route"] = "channel-a"; emit controller.stateChanged();
        composer->setProperty("text", "Draft for A");
        const auto local = QUrl::fromLocalFile(state.filePath("draft.txt"));
        QVERIFY(controller.canDropAttachments({local}, 1));
        QVERIFY(!controller.canDropAttachments({local, local}, 1));
        QVERIFY(!controller.canDropAttachments({}, 8));
        QVERIFY(!controller.canDropAttachments({local, QUrl("https://example.test/file")}, 8));
        QVERIFY(!controller.canDropAttachments({QUrl("file://other/share/file")}, 8));
        QVERIFY(!controller.canDropAttachments({QUrl("file:relative")}, 8));
        controller.m_state["supportsAttachments"] = true;
        auto *drop = shell->findChild<QQuickItem *>("attachmentDrop");
        QVERIFY(drop);
        for (bool allowed : {false, true}) {
            controller.channels()->replace({{{"id", "channel-a"}, {"name", "general"}, {"mode", "public"}, {"joined", true},
                                             {"permissionsKnown", true}, {"canSendMessages", allowed}},
                                            {{"id", "channel-b"}, {"name", "other"}, {"mode", "encrypted"}, {"joined", false}}});
            emit controller.stateChanged();
            QCOMPARE(composer->isEnabled(), allowed);
            QCOMPARE(send->isEnabled(), allowed);
            QCOMPARE(drop->isEnabled(), allowed);
            QCOMPARE(feedback->property("text").toString().contains("permission"), !allowed);
            QCOMPARE(composer->property("text").toString(), QString("Draft for A"));
        }
        controller.m_state["route"] = "channel-b"; emit controller.stateChanged();
        QCOMPARE(composer->property("text").toString(), QString());
        QVERIFY(!composer->isEnabled() && !send->isEnabled());
        QVERIFY(feedback->property("text").toString().contains("Waiting for authorization"));
        controller.m_state["route"] = "channel-a"; emit controller.stateChanged();
        QCOMPARE(composer->property("text").toString(), QString("Draft for A"));
        controller.m_state["server"] = "server-b"; emit controller.stateChanged();
        QCOMPARE(composer->property("text").toString(), QString());
        composer->setProperty("text", "Draft for B");
        controller.m_state["account"] = "account-b"; emit controller.stateChanged();
        QCOMPARE(composer->property("text").toString(), QString());
        controller.m_state["account"] = "account-a"; emit controller.stateChanged();
        QCOMPARE(composer->property("text").toString(), QString("Draft for B"));
        controller.m_state["server"] = "server-a"; emit controller.stateChanged();
        QCOMPARE(composer->property("text").toString(), QString("Draft for A"));
        controller.m_state["admission"] = "pending"; emit controller.stateChanged();
        QVERIFY(!composer->isEnabled() && !send->isEnabled());
        QVERIFY(feedback->property("text").toString().contains("administrator approval"));
        controller.m_state["admission"] = "active"; controller.m_state["connected"] = false; emit controller.stateChanged();
        QVERIFY(composer->isEnabled() && !send->isEnabled());
        QVERIFY(feedback->property("text").toString().contains("Offline"));
        auto *sharing = shell->findChild<QQuickItem *>("liveSharing");
        auto *availability = shell->findChild<QQuickItem *>("shareAvailability");
        auto *admission = shell->findChild<QQuickItem *>("admissionActionButton");
        QVERIFY(sharing && availability && admission);
        controller.m_state["supportsActivity"] = true;
        controller.m_state["shareAvailability"] = true;
        controller.m_liveActivity["ready"] = true; // A late poll must not override disconnect.
        emit controller.liveActivityChanged();
        emit controller.stateChanged();
        QCOMPARE(sharing->property("text").toString(), QString("Availability paused"));
        QCOMPARE(admission->property("text").toString(), QString("Reconnect"));
        QVERIFY(availability->isEnabled());
        controller.m_state["shareAvailability"] = false;
        emit controller.stateChanged();
        QVERIFY(!availability->isEnabled());
        controller.m_state["connected"] = true;
        controller.m_state["shareAvailability"] = true;
        emit controller.stateChanged();
        QCOMPARE(sharing->property("text").toString(), QString("Availability shared"));
        controller.m_liveActivity.clear();
        emit controller.liveActivityChanged();
        QCOMPARE(sharing->property("text").toString(), QString("Availability paused"));
        controller.m_state["connected"] = false;
        emit controller.stateChanged();
        composer->forceActiveFocus();
        QTest::keyClick(&window, Qt::Key_Return, Qt::ShiftModifier);
        QVERIFY(composer->property("text").toString().contains('\n'));
        QVERIFY(window.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/messenger-composer-offline.png"));
        // Revocation must dispose of the old accessible text, even when
        // there is no replacement conversation to populate the list.
        auto *list = shell->findChild<QQuickItem *>("messageList");
        QVERIFY(list);
        controller.messages()->replace({{{"id", "old"}, {"account", "other"}, {"author", "Peer"},
                                         {"body", "Previously readable"}, {"timestamp", 1700000000}}});
        list->setProperty("currentIndex", 0);
        QTRY_VERIFY(list->property("currentItem").value<QQuickItem *>());
        QPointer<QQuickItem> previous(list->property("currentItem").value<QQuickItem *>());
        controller.messages()->replace({});
        controller.channels()->replace({});
        controller.m_state["route"] = "";
        emit controller.stateChanged();
        QTRY_VERIFY(previous.isNull());
        QVERIFY(composer->property("text").toString().isEmpty());
        item->setParentItem(nullptr);
    }
    void conversationWindowWorkload() {
        if (!qEnvironmentVariableIsSet("CORDS_TEST_NAVIGATION_COST") || QGuiApplication::platformName() != "offscreen")
            QSKIP("Optional offscreen release workload");
        QTemporaryDir state;
        Controller controller(state.path(), QStringLiteral(CORDS_TEST_MIGRATIONS), {});
        QTRY_VERIFY_WITH_TIMEOUT(!controller.state().isEmpty(), 5000);
        controller.m_poll.stop();
        // Presentation-only input test; this does not claim a server authorized sending.
        controller.m_state = {{"unlocked", true}, {"account", "account-a"}, {"server", "server-a"}, {"route", "channel-a"}, {"admission", "active"}, {"connected", true}};
        controller.channels()->replace({{{"id", "channel-a"}, {"name", "general"}, {"mode", "public"}, {"joined", true}}, {{"id", "channel-b"}, {"name", "other"}, {"mode", "encrypted"}, {"joined", false}}});
        QQmlEngine engine;
        QQmlComponent component(&engine, QUrl::fromLocalFile(QStringLiteral(CORDS_QML_DIR) + "/Shell.qml"));
        QQuickWindow window;
        QScopedPointer<QObject> shell(component.createWithInitialProperties({{"desktop", QVariant::fromValue(&controller)}}));
        QVERIFY2(shell, qPrintable(component.errorString()));
        auto *item = qobject_cast<QQuickItem *>(shell.data());
        QVERIFY(item);
        window.resize(1024, 768); item->setParentItem(window.contentItem()); item->setSize(window.size()); window.show();
        emit controller.stateChanged();
        auto *list = shell->findChild<QQuickItem *>("messageList");
        QVERIFY(list);
        controller.m_state["transferId"] = 1;
        controller.m_state["transferKind"] = "Downloading attachment";
        controller.m_state["transferTotal"] = 100;
        QList<QVariantMap> history;
        for (int i = 0; i < 10000; ++i) {
            history.append({{"id", QString::number(i)}, {"author", "Reader"}, {"account", "reader"},
                {"timestamp", 1700000000 + i}, {"body", QString("Local post %1 ").arg(i).repeated(i % 8 + 1)}});
        }
        const auto draw = [&] {
            QCoreApplication::processEvents();
            return !window.grabWindow().isNull();
        };
        QList<qint64> pages, switches, progress;
        QElapsedTimer timer;
        controller.m_state["historyBrowsing"] = true;
        for (int i = 0; i < 20; ++i) {
            timer.restart();
            controller.messages()->replace(history.mid(5000 + (i < 10 ? i : 19 - i) * 90, 300));
            emit controller.stateChanged();
            QVERIFY(draw());
            pages.append(timer.nsecsElapsed());
        }
        list->setProperty("followTail", false);
        list->setProperty("currentIndex", 130);
        QVERIFY(draw());
        const auto anchor = list->property("contentY").toReal();
        controller.m_state["historyNewer"] = true;
        emit controller.stateChanged();
        QVERIFY(draw());
        QVERIFY(qAbs(anchor - list->property("contentY").toReal()) < 2);
        for (int i = 0; i < 40; ++i) {
            timer.restart();
            controller.m_state["transferDone"] = i + 1;
            emit controller.stateChanged();
            list->setProperty("contentY", anchor + 50 * i);
            QVERIFY(draw());
            progress.append(timer.nsecsElapsed());
        }
        for (int i = 0; i < 20; ++i) {
            timer.restart();
            controller.m_state["route"] = i % 2 ? "channel-a" : "channel-b";
            controller.messages()->replace(history.mid(i % 2 ? 0 : 9900, 100));
            emit controller.stateChanged();
            QVERIFY(draw());
            switches.append(timer.nsecsElapsed());
        }
        for (auto *samples : {&pages, &progress, &switches}) {
            std::sort(samples->begin(), samples->end());
            qInfo() << "render samples, median and p95 microseconds" << samples->size()
                << samples->at(samples->size()/2)/1000 << samples->at(samples->size()*95/100 - 1)/1000;
        }
    }

    void syntheticInputRequiresSelectionAndStopsOnDisconnect() {
        QTemporaryDir state;
        Controller controller(state.path(), QStringLiteral(CORDS_TEST_MIGRATIONS), {});
        controller.m_poll.stop();
        auto *input = controller.inputs();
        input->replace({{"one","First"}, {"two","Second"}});
        QCOMPARE(input->begin("one"), 0ULL);
        input->select(1);
        QCOMPARE(input->begin("two"), 0ULL);
        const auto first = input->begin("one");
        QList<qint16> samples = {-32000, 32000};
        input->setGain(50);
        QVERIFY(input->process(first, samples));
        QCOMPARE(samples[0], -16000);
        QCOMPARE(samples[1], 16000);
        input->replace({{"two","Second"}});
        QCOMPARE(input->index(), 0);
        QVERIFY(!input->process(first, samples));
        QCOMPARE(samples[1], 0);
        input->select(1);
        const auto second = input->begin("two");
        QVERIFY(second && first != second);
        QVERIFY(!input->process(first, samples));
        input->setGain(0);
        samples[0] = 100;
        QVERIFY(input->process(second, samples));
        QCOMPARE(samples[0], 0);
        controller.hideWhileLocking();
        QVERIFY(!input->process(second, samples));
        QCOMPARE(input->gain(), 100);
        QCOMPARE(input->index(), 0);
        QCOMPARE(input->choices().size(), 1);
    }
    void speakerSessionFollowsVaultAndNeverUnmutes() {
        QTemporaryDir state;
        Controller controller(state.path(), QStringLiteral(CORDS_TEST_MIGRATIONS), {});
        controller.m_poll.stop();
        auto *session = controller.speakers();
        QCOMPARE(session->index(), 0);
        session->setVolume(30);
        QAudioOutput output;
        session->attach(&output);
        QVERIFY(output.isMuted());
        QVERIFY(qAbs(output.volume() - 0.30f) < 0.01);
        session->setVolume(-10);
        QCOMPARE(output.volume(), 0.0f);
        session->setVolume(120);
        QCOMPARE(session->volume(), 100);
        session->select(session->choices().size());
        QCOMPARE(session->index(), 0);
        if (session->choices().size() > 1) {
            session->select(1);
            QVERIFY(session->index() > 0 && session->available());
        }
        // The detached synthetic sink has no media source.
        output.setMuted(false);
        session->silence(true);
        QVERIFY(output.isMuted() && session->silenced());
        session->silence(false);
        QVERIFY(output.isMuted());
        session->silence(true);
        session->setVolume(24);
        QVERIFY(output.isMuted());
        controller.hideWhileLocking();
        QCOMPARE(session->volume(), 100);
        QVERIFY(!session->silenced());
        QCOMPARE(session->choices().size(), 1);
        QCOMPARE(session->index(), 0);
        QVERIFY(!session->available());
        session->setVolume(50);
        QVERIFY(qAbs(output.volume() - 0.24f) < 0.01);
        QVERIFY(output.isMuted());
    }
    void nativeComponentThemesAndSizing() {
        QQmlEngine engine;
        QQmlComponent component(&engine, QUrl::fromLocalFile(QStringLiteral(CORDS_QML_DIR) + "/../tests/controls-gallery.qml"));
        QQuickWindow window;
        QScopedPointer<QObject> gallery(component.create());
        QVERIFY2(gallery, qPrintable(component.errorString()));
        auto *item = qobject_cast<QQuickItem *>(gallery.data());
        QVERIFY(item);
        window.resize(1024, 900);
        item->setParentItem(window.contentItem()); item->setSize(window.size()); window.show();
        window.raise(); window.requestActivate();
        QVERIFY(QTest::qWaitForWindowExposed(&window));
        for (const auto &theme : {QString("dark"), QString("midnight"), QString("light")}) {
            gallery->setProperty("appearance", theme);
            for (const auto scale : {1.0, 1.5, 2.0}) {
                gallery->setProperty("textScale", scale);
                QTest::qWait(100);
                auto *field = gallery->findChild<QQuickItem *>("galleryField");
                QVERIFY(field);
                field->forceActiveFocus();
                QVERIFY(field->hasActiveFocus());
                window.requestUpdate();
                const auto frame = window.grabWindow();
                QVERIFY(!frame.isNull());
                qInfo() << "Rendered theme sizing" << theme << scale << gallery->property("effectiveBodySize") << field->property("font").value<QFont>().pixelSize() << field->height() << field->implicitHeight();
                QTRY_VERIFY_WITH_TIMEOUT(field->height() >= 14 * scale + 16, 5000);
                QVERIFY(frame.save(QStringLiteral(CORDS_TEST_OUTPUT) + "/controls-" + theme + "-" + QString::number(qRound(scale * 100)) + ".png"));
            }
        }
        auto *menu = gallery->findChild<QObject *>("galleryMenu");
        QVERIFY(menu);
        QVERIFY(QMetaObject::invokeMethod(menu, "open"));
        QTRY_VERIFY(menu->property("opened").toBool());
        QVERIFY(window.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/controls-menu.png"));
        QTest::keyClick(&window, Qt::Key_Escape);
        QTRY_VERIFY(!menu->property("opened").toBool());
        item->setParentItem(nullptr);
    }
    void trayClickCannotActivateAnUnrelatedAlert() {
        QTemporaryDir state;
        Controller controller(state.path(), QStringLiteral(CORDS_TEST_MIGRATIONS), {});
        QTRY_VERIFY_WITH_TIMEOUT(!controller.state().isEmpty(), 5000);
        controller.m_poll.stop();
        controller.m_state["unlocked"] = true;
        QSignalSpy pending(&controller, &Controller::notificationsRequested);
        QSignalSpy navigation(&controller, &Controller::conversationRequested);
        controller.notifications()->replace({{{"id", "another-alert"}}});
        controller.openNotifications();
        QCOMPARE(pending.count(), 1);
        QCOMPARE(navigation.count(), 0);
        controller.notifications()->replace({});
        controller.openNotifications();
        QCOMPARE(pending.count(), 1);
        controller.m_state["unlocked"] = false;
        controller.notifications()->replace({{{"id", "unavailable"}}});
        controller.openNotifications();
        QCOMPARE(pending.count(), 1);
        QCOMPARE(navigation.count(), 0);
    }

    // Explicit local companion to packaged_admin_fixture. All requests go
    // through the production controller, actor and authenticated TLS API.
    void liveDesktopInteractions() {
        const auto root = qEnvironmentVariable("CORDS_QT_ADMIN_FIXTURE");
        if (root.isEmpty()) QSKIP("No disposable desktop administration fixture selected");
        const auto read = [&](const QString &name) {
            QFile file(root + "/" + name + ".json");
            if (!file.open(QIODevice::ReadOnly)) return QJsonObject{};
            return QJsonDocument::fromJson(file.readAll()).object();
        };
        const auto ready = read("ready");
        QCOMPARE(ready["fixture"].toString(), QString("desktop-admin-v1"));
        Controller owner(root + "/owner", QStringLiteral(CORDS_TEST_MIGRATIONS), root + "/ca.pem");
        Controller admin(root + "/admin", QStringLiteral(CORDS_TEST_MIGRATIONS), root + "/ca.pem");
        QTRY_VERIFY_WITH_TIMEOUT(!owner.state().isEmpty() && !admin.state().isEmpty(), 10000);
        const auto wait = [](Controller &who) {
            if (!QTest::qWaitFor([&] { return !who.busy(); }, 30000)) return false;
            const auto error = who.state().value("error").toString();
            if (!error.isEmpty()) qWarning().noquote() << error;
            return error.isEmpty() && who.state().value("unlocked").toBool();
        };
        const auto password = QStringLiteral("Local admin desktop fixture 84136!");
        owner.unlockAccount(ready["owner"].toString(), password);
        admin.unlockAccount(ready["admin"].toString(), password);
        QVERIFY(wait(owner));
        QVERIFY(wait(admin));
        const auto member = ready["member"].toString();
        const auto device = ready["device"].toString();
        const auto count = [&](const QString &name, const QString &field) {
            for (const auto &entry : read("current")["member"].toArray())
                if (entry.toObject()["name"].toString() == name)
                    return entry.toObject()[field].toVariant().toInt();
            return -1;
        };
        admin.createChannel("Garden", true);
        QVERIFY(wait(admin));
        const auto garden = admin.state()["route"].toString();
        QVERIFY(!garden.isEmpty());
        QTRY_COMPARE_WITH_TIMEOUT(count("Garden", "count"), 1, 30000);
        const auto exercise = [&](Controller &client, const QString &route, const QString &name) {
            const auto findBody = [&](const QString &body) {
                for (int i = 0; i < client.messages()->rowCount(); ++i) {
                    const auto row = client.messages()->get(i);
                    if (row["body"] == body && row["actionable"].toBool()) return row["id"].toString();
                }
                return QString();
            };
            QVERIFY(client.state()["supportsInteractions"].toBool());
            QTRY_VERIFY_WITH_TIMEOUT(!findBody("Independent member delivery").isEmpty(), 30000);
            const auto original = findBody("Independent member delivery");
            client.referenceMessage(route, "Reply https://example.org", original, member);
            QVERIFY(wait(client));
            QTRY_VERIFY_WITH_TIMEOUT(!findBody("Reply https://example.org").isEmpty(), 30000);
            const auto reply = findBody("Reply https://example.org");
            client.editMessage(route, reply, "Updated");
            QVERIFY(wait(client));
            QTRY_COMPARE_WITH_TIMEOUT(findBody("Updated"), reply, 30000);
            client.pinMessage(route, reply, true);
            QVERIFY(wait(client));
            QTRY_VERIFY_WITH_TIMEOUT(client.state()["pinnedIds"].toStringList().contains(reply), 30000);
            client.jumpMessage(route, reply);
            QVERIFY(wait(client));
            const auto emoji = QString::fromUtf8("\xf0\x9f\x91\x8d");
            client.react(route, reply, emoji, true);
            QVERIFY(wait(client));
            QTRY_COMPARE_WITH_TIMEOUT(count(name, "projected"), 1, 30000);
            client.react(route, reply, emoji, false);
            QVERIFY(wait(client));
            QTRY_COMPARE_WITH_TIMEOUT(count(name, "reactions"), 0, 30000);
            client.deleteMessage(route, reply);
            QVERIFY(wait(client));
            QTRY_COMPARE_WITH_TIMEOUT(count(name, "deleted"), 1, 30000);
            QVERIFY(client.state()["pinnedIds"].toStringList().isEmpty());
        };
        exercise(admin, garden, "Garden");
        if (QTest::currentTestFailed()) return;
        owner.createChannel("Sequoia", false);
        QVERIFY(wait(owner));
        const auto route = owner.state()["route"].toString();
        owner.addDevice(route, device);
        QVERIFY(wait(owner));
        QTRY_COMPARE_WITH_TIMEOUT(count("Sequoia", "count"), 1, 30000);
        exercise(owner, route, "Sequoia");
        owner.lockAccount();
        admin.lockAccount();
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && !admin.busy(), 30000);
    }

    void liveDesktopAdministration() {
        const auto root = qEnvironmentVariable("CORDS_QT_ADMIN_FIXTURE");
        if (root.isEmpty()) QSKIP("No disposable desktop administration fixture selected");
        const auto read = [&](const QString &name) {
            QFile file(root + "/" + name + ".json");
            if (!file.open(QIODevice::ReadOnly)) return QJsonObject{};
            return QJsonDocument::fromJson(file.readAll()).object();
        };
        const auto ready = read("ready");
        QCOMPARE(ready["fixture"].toString(), QString("desktop-admin-v1"));
        Controller owner(root + "/owner", QStringLiteral(CORDS_TEST_MIGRATIONS), root + "/ca.pem");
        Controller admin(root + "/admin", QStringLiteral(CORDS_TEST_MIGRATIONS), root + "/ca.pem");
        QTRY_VERIFY_WITH_TIMEOUT(!owner.state().isEmpty() && !admin.state().isEmpty(), 10000);
        const auto wait = [](Controller &who) {
            if (!QTest::qWaitFor([&] { return !who.busy(); }, 30000)) return false;
            const auto error = who.state().value("error").toString();
            if (!error.isEmpty()) qWarning().noquote() << error;
            return error.isEmpty() && who.state().value("unlocked").toBool();
        };
        const auto password = QStringLiteral("Local admin desktop fixture 84136!");
        owner.unlockAccount(ready["owner"].toString(), password);
        admin.unlockAccount(ready["admin"].toString(), password);
        QVERIFY(wait(owner));
        QVERIFY(wait(admin));
        const auto member = ready["member"].toString();
        const auto device = ready["device"].toString();
        const auto count = [&](const QString &name, const QString &field) {
            for (const auto &entry : read("current")["member"].toArray())
                if (entry.toObject()["name"].toString() == name)
                    return entry.toObject()[field].toVariant().toInt();
            return -1;
        };
        admin.createChannel("Garden", true);
        QVERIFY(wait(admin));
        const auto garden = admin.state()["route"].toString();
        QVERIFY(!garden.isEmpty());
        QTRY_COMPARE_WITH_TIMEOUT(count("Garden", "count"), 1, 30000);
        admin.sendMessage(garden, "Public receipt");
        QVERIFY(wait(admin));
        QTRY_COMPARE_WITH_TIMEOUT(count("Garden", "admin_messages"), 1, 30000);

        admin.loadRoles();
        QVERIFY(wait(admin));
        const auto revision = [&] { return admin.state()["revision"].toULongLong(); };
        const auto id = admin.newId();
        QVariantMap role{{"id", id}, {"name", "Reviewers"}, {"priority", 10}, {"color", "#88bbcc"}};
        admin.putRole(role, revision(), admin.newId());
        QVERIFY(wait(admin));
        QVERIFY(admin.roles()->indexOf(id) >= 0);
        role["name"] = "Review team";
        admin.putRole(role, revision(), admin.newId());
        QVERIFY(wait(admin));
        QVariantList positions;
        for (int i = 0; i < admin.roles()->rowCount(); ++i) {
            auto row = admin.roles()->get(i);
            if (row["id"] == id) row["priority"] = 20;
            positions << row;
        }
        admin.reorderRoles(positions, revision(), admin.newId());
        QVERIFY(wait(admin));
        const auto updated = admin.roles()->get(admin.roles()->indexOf(id));
        QCOMPARE(updated["priority"].toInt(), 20);
        QCOMPARE(updated["name"].toString(), QString("Review team"));
        admin.assignRole(member, id, false, revision(), admin.newId());
        QVERIFY(wait(admin));
        for (const auto choice : {2, 1, 0}) {
            admin.loadChannelOverrides(garden);
            QVERIFY(wait(admin));
            const auto policy = QJsonDocument::fromJson(admin.state()["channelOverrides"].toByteArray()).object();
            QCOMPARE(policy["channel_id"].toString(), garden);
            admin.saveChannelOverride(garden, id, policy["revision"].toInteger(), 0, choice, choice);
            QVERIFY(wait(admin));
            QTRY_COMPARE_WITH_TIMEOUT(count("Garden", "count"), choice == 2 ? -1 : 2, 30000);
        }
        admin.loadRoles();
        QVERIFY(wait(admin));
        admin.assignRole(member, id, true, revision(), admin.newId());
        QVERIFY(wait(admin));
        admin.deleteRole(id, revision(), admin.newId());
        QVERIFY(wait(admin));
        QVERIFY(admin.roles()->indexOf(id) < 0);
        owner.createChannel("Sequoia", false);
        QVERIFY(wait(owner));
        const auto route = owner.state()["route"].toString();
        QVERIFY(!route.isEmpty());
        owner.addDevice(route, device);
        QVERIFY(wait(owner));
        QTRY_COMPARE_WITH_TIMEOUT(count("Sequoia", "count"), 1, 30000);
        owner.sendMessage(route, "First epoch");
        QVERIFY(wait(owner));
        QTRY_COMPARE_WITH_TIMEOUT(count("Sequoia", "owner_messages"), 1, 30000);
        owner.removeDevice(route, device);
        QVERIFY(wait(owner));
        QTRY_COMPARE_WITH_TIMEOUT(count("Sequoia", "count"), -1, 30000);
        owner.sendMessage(route, "Excluded epoch");
        QVERIFY(wait(owner));
        owner.addDevice(route, device);
        QVERIFY(wait(owner));
        owner.sendMessage(route, "Fresh enrollment");
        QVERIFY(wait(owner));
        QTRY_COMPARE_WITH_TIMEOUT(count("Sequoia", "fresh"), 1, 30000);
        QCOMPARE(count("Sequoia", "excluded"), 0);

        owner.replaceChannel(route, "Next season", false);
        QVERIFY(wait(owner));
        QVERIFY(owner.state()["route"].toString() != route);
        const auto retired = [&](const QString &name) {
            for (const auto &entry : read("current")["channels"].toArray()) {
                const auto channel = entry.toArray();
                if (channel.at(0).toString() == name) return channel.at(4).toBool();
            }
            return false;
        };
        QTRY_VERIFY_WITH_TIMEOUT(retired("Sequoia"), 30000);
        // The built-in administrator can create channels but lacks retire.
        // Check both the presented capability and independent server denial.
        QVERIFY(admin.channels()->indexOf(garden) >= 0);
        QVERIFY(!admin.channels()->get(admin.channels()->indexOf(garden))["canRetire"].toBool());
        admin.retireChannel(garden);
        QTRY_VERIFY_WITH_TIMEOUT(!admin.busy(), 30000);
        QVERIFY(admin.state()["error"].toString().contains("CORDS_PERMISSION_DENIED"));
        QVERIFY(!retired("Garden"));
        owner.retireChannel(garden);
        QVERIFY(wait(owner));
        QTRY_VERIFY_WITH_TIMEOUT(retired("Garden"), 30000);
        owner.lockAccount();
        admin.lockAccount();
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && !admin.busy(), 30000);
    }

    void liveDirectPair() {
        const auto root = qEnvironmentVariable("CORDS_QT_ADMIN_FIXTURE");
        if (!qEnvironmentVariableIsSet("CORDS_TEST_DIRECT") || root.isEmpty() || QGuiApplication::platformName() != "offscreen")
            QSKIP("Requires a fresh disposable activity fixture");
        QFile file(root + "/ready.json");
        QVERIFY(file.open(QIODevice::ReadOnly));
        const auto ready = QJsonDocument::fromJson(file.readAll()).object();
        QCOMPARE(ready["fixture"].toString(), QString("desktop-admin-v1"));
        Controller owner(root + "/owner", QStringLiteral(CORDS_TEST_MIGRATIONS), root + "/ca.pem");
        QTRY_VERIFY_WITH_TIMEOUT(!owner.state().isEmpty(), 10000);
        owner.unlockAccount(ready["owner"].toString(), "Local admin desktop fixture 84136!");
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && owner.state()["supportsDirect"].toBool() && owner.state()["connected"].toBool(), 30000);
        Controller peer(root + "/admin", QStringLiteral(CORDS_TEST_MIGRATIONS), root + "/ca.pem");
        QTRY_VERIFY_WITH_TIMEOUT(!peer.state().isEmpty(), 10000);
        peer.unlockAccount(ready["admin"].toString(), "Local admin desktop fixture 84136!");
        QTRY_VERIFY_WITH_TIMEOUT(!peer.busy() && peer.state()["connected"].toBool(), 30000);
        QQmlEngine engine;
        QQmlComponent component(&engine, QUrl::fromLocalFile(QStringLiteral(CORDS_QML_DIR) + "/Shell.qml"));
        QQuickWindow window;
        QScopedPointer<QObject> shell(component.createWithInitialProperties({{"desktop", QVariant::fromValue(&owner)}}));
        QVERIFY2(shell, qPrintable(component.errorString()));
        auto *item = qobject_cast<QQuickItem *>(shell.data());
        QVERIFY(item);
        window.resize(1220, 800);
        item->setParentItem(window.contentItem());
        item->setSize(window.size());
        window.show();
        emit owner.stateChanged();
        auto *dialog = shell->findChild<QObject *>("directInbox");
        auto *request = shell->findChild<QQuickItem *>("directRequest");
        auto *accept = shell->findChild<QQuickItem *>("directAccept");
        auto *refresh = shell->findChild<QQuickItem *>("refreshDirect");
        auto *composer = shell->findChild<QQuickItem *>("directComposer");
        QVERIFY(dialog && request && accept && refresh && composer);
        QVERIFY(QMetaObject::invokeMethod(dialog, "launch", Q_ARG(QVariant, ready["admin"].toVariant())));
        QTRY_VERIFY(request->isVisible() && request->isEnabled());
        QVERIFY(QMetaObject::invokeMethod(request, "click"));
        const auto first = [](const Controller &c) {
            return c.state().value("directThreads").toList().value(0).toMap();
        };
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && first(owner)["phase"] == "Waiting", 30000);
        const QString id = first(owner)["id"].toString();
        QTRY_VERIFY_WITH_TIMEOUT(!peer.busy() && first(peer)["phase"] == "Incoming", 30000);
        peer.directAction(id, "read", "");
        QTRY_VERIFY_WITH_TIMEOUT(!peer.busy() && peer.state()["directFocus"] == id, 15000);
        peer.directAction(id, "accept", "");
        QTRY_VERIFY_WITH_TIMEOUT(!peer.busy() && first(peer)["phase"] == "Joining", 30000);
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && first(owner)["phase"] == "Establish", 30000);
        QVERIFY(accept->isVisible() && accept->isEnabled());
        QVERIFY(QMetaObject::invokeMethod(accept, "click"));
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && first(owner)["phase"] == "Ready", 30000);
        QVERIFY(composer->isVisible());
        composer->forceActiveFocus(Qt::TabFocusReason);
        QTest::keyClick(&window, Qt::Key_T);
        QTest::keyClick(&window, Qt::Key_Return);
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && first(owner)["posts"].toList().size()==1, 30000);
        QTRY_VERIFY_WITH_TIMEOUT(!peer.busy() && first(peer)["unread"].toInt()==1, 30000);
        QCOMPARE(first(peer)["posts"].toList().value(0).toMap()["body"].toString(), QString("t"));
        peer.directAction(id, "send", "Confirmed");
        QTRY_VERIFY_WITH_TIMEOUT(!peer.busy() && first(peer)["posts"].toList().size()==2, 30000);
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && first(owner)["posts"].toList().size()==2, 30000);
        QVERIFY(window.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/direct-reply.png"));
        auto *find = shell->findChild<QQuickItem *>("findDirect");
        auto *history = shell->findChild<QQuickItem *>("directHistory");
        QVERIFY(find && history && find->isVisible());
        QTest::keyClick(&window, Qt::Key_F, Qt::ControlModifier);
        QTRY_VERIFY(find->hasActiveFocus());
        find->setProperty("text", "CONFIRM");
        QTRY_COMPARE(history->property("count").toInt(), 1);
        find->setProperty("text", "unmatched");
        QTRY_COMPARE(history->property("count").toInt(), 0);
        find->setProperty("text", "");
        QTRY_COMPARE(history->property("count").toInt(), 2);
        QVERIFY(first(owner)["actions"].toBool());
        auto *content = history->property("contentItem").value<QQuickItem *>();
        QVERIFY(content);
        const auto findReaction = [&] {
            for (auto *child : content->childItems()) {
                if (auto *like = child->findChild<QQuickItem *>("likePeerDirect"); like && like->isVisible() && like->isEnabled() && child->isVisible()) return like;
            }
            return static_cast<QQuickItem *>(nullptr);
        };
        QTRY_VERIFY(!owner.busy() && findReaction());
        QVERIFY(QMetaObject::invokeMethod(findReaction(), "click"));
        QTRY_VERIFY_WITH_TIMEOUT(first(owner)["posts"].toList().value(1).toMap()["reactions"].toString().contains("1"), 15000);
        QTRY_VERIFY_WITH_TIMEOUT(first(peer)["posts"].toList().value(1).toMap()["reactions"].toString().contains("1"), 30000);
        QCOMPARE(first(peer)["posts"].toList().size(), 2);
        if (owner.state()["devicePilot"].toBool()) {
            Controller linked(root + "/linked", QStringLiteral(CORDS_TEST_MIGRATIONS), root + "/ca.pem");
            QTRY_VERIFY_WITH_TIMEOUT(linked.state()["devicePilot"].toBool(), 15000);
            linked.directAction("", "beginLink", "");
            QTRY_VERIFY_WITH_TIMEOUT(!linked.busy() && !linked.state()["linkPublic"].toString().isEmpty(), 15000);
            peer.directAction(id, "certify", linked.state()["linkPublic"].toString());
            QTRY_VERIFY_WITH_TIMEOUT(!peer.busy() && !peer.state()["linkResult"].toString().isEmpty(), 15000);
            linked.linkAccount("Secondary", "Independent blue marmalade 387!",ready["admin"].toString(), peer.state()["linkResult"].toString());
            QTRY_VERIFY_WITH_TIMEOUT(!linked.busy() && linked.state()["unlocked"].toBool(), 30000);
            QVERIFY(!linked.state()["rootPresent"].toBool());
            linked.trustServer(owner.state()["origin"].toString());
            QTRY_VERIFY_WITH_TIMEOUT(!linked.busy(), 15000);
            linked.authenticate();
            QTRY_VERIFY_WITH_TIMEOUT(!linked.busy(), 15000);
            linked.synchronize();
            QTRY_VERIFY_WITH_TIMEOUT(!linked.busy() && linked.state()["supportsDirect"].toBool(),30000);
            linked.directAction("","offer",id);
            QTRY_VERIFY_WITH_TIMEOUT(!linked.busy() && !linked.state()["linkResult"].toString().isEmpty(),15000);
            peer.directAction(id,"include",linked.state()["linkResult"].toString());
            QTRY_VERIFY_WITH_TIMEOUT(!peer.busy() && first(peer)["endpoints"].toStringList().size()==3,30000);
            QTRY_VERIFY_WITH_TIMEOUT(!linked.busy() && first(linked)["phase"]=="Ready",30000);
            linked.directAction(id,"read","");
            QTRY_VERIFY_WITH_TIMEOUT(!linked.busy() && linked.state()["directFocus"]==id,15000);
            QCOMPARE(first(linked)["posts"].toList().size(),0);
            linked.directAction(id,"send","From linked device");
            QTRY_VERIFY_WITH_TIMEOUT(first(owner)["posts"].toList().size()==3,30000);
            QTemporaryDir files;
            QVERIFY(files.isValid());
            QFile note(files.filePath("note.txt"));
            QVERIFY(note.open(QIODevice::WriteOnly));
            const QByteArray contents("Synthetic direct file");
            QCOMPARE(note.write(contents),contents.size());
            note.close();
            QImage image(32, 18, QImage::Format_RGBA8888);
            image.fill(QColor("#239caa"));
            QGuiApplication::clipboard()->setImage(image);
            const bool pasted=owner.pasteImage(id);
            QGuiApplication::clipboard()->clear();
            QVERIFY(pasted);
            QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && owner.state()["directDrafts"].toList().size()==1,15000);
            owner.stageAttachments(id,{QUrl::fromLocalFile(note.fileName())});
            QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && owner.state()["directDrafts"].toList().size()==2,15000);
            composer->setProperty("text","Direct file test");
            composer->forceActiveFocus();
            QTest::keyClick(&window,Qt::Key_Return);
            QTRY_VERIFY_WITH_TIMEOUT(first(linked)["posts"].toList().size()==2,30000);
            const auto post=first(linked)["posts"].toList().last().toMap();
            const auto attachments=post["files"].toList();
            QCOMPARE(attachments.size(),2);
            for (const auto &item:attachments) {
                const auto data=item.toMap();
                if (data["name"]!="note.txt") continue;
                const auto output=files.filePath("verified.txt");
                linked.saveAttachment(id,post["id"].toString(),data["id"].toString(),QUrl::fromLocalFile(output));
                QTRY_VERIFY_WITH_TIMEOUT(!linked.busy() && QFile::exists(output),30000);
                QFile result(output);
                QVERIFY(result.open(QIODevice::ReadOnly));
                QCOMPARE(result.readAll(),contents);
            }
            QVERIFY(QFile::exists(files.filePath("verified.txt")));
            // Repeater and Loader children belong to the visual tree.
            const std::function<bool(QQuickItem *)> embedded = [&](QQuickItem *parent) {
                if (auto *surface = qobject_cast<InlineMedia *>(parent))
                    return surface->isVisible() && surface->hasFrame() && !surface->failed();
                for (auto *child : parent->childItems())
                    if (embedded(child)) return true;
                return false;
            };
            QVERIFY(QMetaObject::invokeMethod(history,"positionViewAtEnd"));
            QTest::qWait(2500);
            QVERIFY(window.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT)+"/direct-before-check.png"));
            QTRY_VERIFY_WITH_TIMEOUT(embedded(content),12000);
            QVERIFY(window.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT)+"/direct-linked-files.png"));
            if (qEnvironmentVariableIsSet("CORDS_DIRECT_TEST_MOVIE")) {
                owner.stageAttachments(id, {
                    QUrl::fromLocalFile(qEnvironmentVariable("CORDS_DIRECT_TEST_MOVIE")),
                    QUrl::fromLocalFile(qEnvironmentVariable("CORDS_DIRECT_TEST_WAVE"))});
                QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && owner.state()["directDrafts"].toList().size()==2,15000);
                composer->setProperty("text","Private synthetic media");
                composer->forceActiveFocus();
                QTest::keyClick(&window,Qt::Key_Return);
                QTRY_VERIFY_WITH_TIMEOUT(first(linked)["posts"].toList().size()==3,30000);
                QCOMPARE(first(linked)["posts"].toList().last().toMap()["files"].toList().size(),2);
                QVERIFY(QMetaObject::invokeMethod(history,"positionViewAtEnd"));
                QPointer<InlineMedia> movie, wave;
                const std::function<void(QQuickItem*)> collect = [&](QQuickItem *parent) {
                    if (auto *surface=qobject_cast<InlineMedia*>(parent); surface && surface->loaded()) {
                        if (surface->audioOnly()) wave=surface;
                        else if (surface->movie()) movie=surface;
                    }
                    for (auto *child:parent->childItems()) collect(child);
                };
                QTRY_VERIFY_WITH_TIMEOUT((collect(content), movie && wave),20000);
                QVERIFY(!movie->playing() && movie->muted() && !wave->playing() && wave->muted());
                auto *play = movie->findChild<QObject *>("inlinePlay");
                QVERIFY(play && QMetaObject::invokeMethod(play,"click"));
                QTRY_VERIFY_WITH_TIMEOUT(movie && movie->hasFrame() && movie->playing(),10000);
                QVERIFY(window.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT)+"/direct-video.png"));
                auto *pause=movie->parentItem()->findChild<QObject *>("inlinePlayback");
                QVERIFY(pause && QMetaObject::invokeMethod(pause,"click"));
                QTRY_VERIFY(movie && !movie->playing());
                auto *listen=wave->parentItem()->findChild<QObject *>("inlinePlayback");
                QVERIFY(listen && QMetaObject::invokeMethod(listen,"click"));
                QTRY_VERIFY_WITH_TIMEOUT(wave && wave->playing() && wave->duration()>0 && wave->muted(),10000);
                QVERIFY(QMetaObject::invokeMethod(history,"positionViewAtEnd"));
                QTest::qWait(100);
                QVERIFY(window.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT)+"/direct-playback.png"));
                QVERIFY(QMetaObject::invokeMethod(listen,"click"));
                QTRY_VERIFY(wave && !wave->playing());
            }
            peer.directAction(id,"exclude",linked.state()["device"].toString());
            QTRY_VERIFY_WITH_TIMEOUT(!peer.busy() && first(peer)["endpoints"].toStringList().size()==2,30000);
            linked.lockAccount();
            QTRY_VERIFY_WITH_TIMEOUT(!linked.state()["unlocked"].toBool(),15000);
        }
        owner.lockAccount();
        peer.lockAccount();
        QTRY_VERIFY_WITH_TIMEOUT(!owner.state()["unlocked"].toBool() && !peer.state()["unlocked"].toBool(), 15000);
        QVERIFY(owner.state()["directThreads"].toList().isEmpty());
    }

    void liveOrganizationAndSharing() {
        const auto root = qEnvironmentVariable("CORDS_QT_ADMIN_FIXTURE");
        if (!qEnvironmentVariableIsSet("CORDS_TEST_ORGANIZATION") || root.isEmpty() || QGuiApplication::platformName() != "offscreen")
            QSKIP("Requires a fresh disposable activity fixture");
        QFile file(root + "/ready.json");
        QVERIFY(file.open(QIODevice::ReadOnly));
        const auto ready = QJsonDocument::fromJson(file.readAll()).object();
        QCOMPARE(ready["fixture"].toString(), QString("desktop-admin-v1"));
        Controller owner(root + "/owner", QStringLiteral(CORDS_TEST_MIGRATIONS), root + "/ca.pem");
        QTRY_VERIFY_WITH_TIMEOUT(!owner.state().isEmpty(), 10000);
        owner.unlockAccount(ready["owner"].toString(), "Local admin desktop fixture 84136!");
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && owner.state()["unlocked"].toBool(), 30000);
        // Vault opening restores cached history before the network is ready.
        QTRY_VERIFY_WITH_TIMEOUT(owner.state()["connected"].toBool()
            && owner.state()["supportsAttachments"].toBool(), 30000);
        QString lobby;
        for (int i = 0; i < owner.channels()->rowCount(); ++i) {
            const auto row = owner.channels()->get(i);
            if (row["name"] == "Lobby") lobby = row["id"].toString();
        }
        QVERIFY(!lobby.isEmpty());
        owner.selectChannel(lobby);
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && owner.state()["route"] == lobby, 30000);
        QVERIFY(!owner.state()["preferences"].toMap()["linkPreviews"].toBool());
        QQmlEngine engine;
        QQmlComponent component(&engine, QUrl::fromLocalFile(QStringLiteral(CORDS_QML_DIR) + "/Shell.qml"));
        QQuickWindow window;
        QScopedPointer<QObject> shell(component.createWithInitialProperties({{"desktop", QVariant::fromValue(&owner)}}));
        QVERIFY2(shell, qPrintable(component.errorString()));
        auto *item = qobject_cast<QQuickItem *>(shell.data());
        QVERIFY(item);
        window.resize(1320, 1450);
        item->setParentItem(window.contentItem());
        item->setSize(window.size());
        window.show();
        emit owner.stateChanged();
        Controller observer(root + "/admin", QStringLiteral(CORDS_TEST_MIGRATIONS), root + "/ca.pem");
        QTRY_VERIFY_WITH_TIMEOUT(!observer.state().isEmpty(), 10000);
        observer.unlockAccount(ready["admin"].toString(), "Local admin desktop fixture 84136!");
        QTRY_VERIFY_WITH_TIMEOUT(!observer.busy() && observer.state()["connected"].toBool(), 30000);
        observer.selectChannel(lobby);
        QTRY_VERIFY_WITH_TIMEOUT(!observer.busy() && observer.state()["route"] == lobby, 15000);
        QTRY_VERIFY_WITH_TIMEOUT(owner.state()["canOrganize"].toBool() && !owner.busy(),15000);
        auto *admin = shell->findChild<QQuickItem *>("serverSettings");
        auto *name = shell->findChild<QQuickItem *>("categoryName");
        auto *create = shell->findChild<QQuickItem *>("createCategory");
        QVERIFY(admin && name && create);
        shell->setProperty("showAdmin", true);
        admin->setProperty("page", 4);
        QTRY_VERIFY(name->isVisible());
        name->setProperty("text", "Test area");
        QTRY_VERIFY_WITH_TIMEOUT(create->isEnabled(),30000);
        QVERIFY(QMetaObject::invokeMethod(create, "click"));
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && owner.state()["categories"].toList().size() == 1, 30000);
        const auto group = owner.state()["categories"].toList().first().toMap()["id"].toString();
        QVERIFY(!group.isEmpty());
        QTRY_VERIFY(name->property("text").toString().isEmpty());
        auto *source = shell->findChild<QQuickItem *>("organizedChannel");
        auto *destination = shell->findChild<QQuickItem *>("categoryDestination");
        auto *move = shell->findChild<QQuickItem *>("moveToCategory");
        QVERIFY(source && destination && move);
        const int lobbyIndex = owner.state()["looseChannels"].toStringList().indexOf(lobby);
        QVERIFY(lobbyIndex >= 0);
        QVERIFY(QMetaObject::invokeMethod(source, "activated", Q_ARG(int, lobbyIndex)));
        QTRY_VERIFY(destination->isVisible());
        QVERIFY(QMetaObject::invokeMethod(destination, "activated", Q_ARG(int, 1)));
        QTRY_VERIFY(move->isEnabled());
        move->forceActiveFocus(Qt::TabFocusReason);
        QTest::keyClick(&window, Qt::Key_Space);
        const auto header = "group/" + group;
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && owner.navigation()->indexOf(header) >= 0,30000);
        QTRY_VERIFY_WITH_TIMEOUT(observer.navigation()->indexOf(header) >= 0,30000);
        auto *remove = shell->findChild<QQuickItem *>("removeCategory");
        auto *dialog = shell->findChild<QObject *>("removeCategoryDialog");
        QVERIFY(remove && dialog);
        QTRY_VERIFY(remove->isEnabled());
        remove->forceActiveFocus(Qt::TabFocusReason);
        QTest::keyClick(&window, Qt::Key_Space);
        QTRY_VERIFY(dialog->property("opened").toBool());
        QTest::keyClick(&window, Qt::Key_Escape);
        QTRY_VERIFY(!dialog->property("visible").toBool());
        QTRY_VERIFY(remove->hasActiveFocus());
        QVERIFY(shell->property("showAdmin").toBool());
        shell->setProperty("showAdmin", false);
        const auto section = [&] {return owner.navigation()->get(owner.navigation()->indexOf(header));};
        QCOMPARE(section()["mentions"].toInt(),1);
        window.requestActivate();
        QTRY_VERIFY(window.isActive());
        QTest::keyClick(&window, Qt::Key_C, Qt::AltModifier);
        QTRY_VERIFY(window.activeFocusItem() && window.activeFocusItem()->objectName() == "channelEntry");
        auto *entryMenu = window.activeFocusItem()->findChild<QObject *>("channelMenu");
        QTest::keyClick(&window, Qt::Key_F10, Qt::ShiftModifier);
        QTRY_VERIFY(entryMenu && entryMenu->property("opened").toBool());
        QTRY_COMPARE(entryMenu->property("currentIndex").toInt(), 0);
        QVERIFY(window.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/channel-keyboard-menu.png"));
        QTest::keyClick(&window, Qt::Key_Escape);
        QTRY_VERIFY(window.activeFocusItem() && window.activeFocusItem()->objectName() == "channelEntry");
        QTest::keyClick(&window, Qt::Key_Up);
        QTRY_VERIFY(window.activeFocusItem() && window.activeFocusItem()->objectName() == "categoryHeading");
        QTest::keyClick(&window, Qt::Key_Left);
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && section()["collapsed"].toBool(),15000);
        QCOMPARE(section()["unread"].toInt(),3);
        QCOMPARE(owner.navigation()->indexOf(lobby),-1);
        QVERIFY(observer.navigation()->indexOf(lobby)>=0);
        owner.favoriteChannel(lobby,true);
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && owner.navigation()->indexOf(lobby)==0,15000);
        owner.favoriteChannel(lobby,false);
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && owner.navigation()->indexOf(lobby)<0,15000);
        QTest::keyClick(&window, Qt::Key_C, Qt::AltModifier);
        QTRY_VERIFY(window.activeFocusItem() && window.activeFocusItem()->objectName() == "categoryHeading");
        QTest::keyClick(&window, Qt::Key_Right);
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && owner.navigation()->indexOf(lobby)>=0,15000);
        QVERIFY(!owner.state()["shareAvailability"].toBool() && !owner.state()["shareTyping"].toBool());
        auto *sharing = shell->findChild<QQuickItem *>("liveSharing");
        auto *online = shell->findChild<QQuickItem *>("shareAvailability");
        auto *typing = shell->findChild<QQuickItem *>("shareTyping");
        QVERIFY(sharing && online && typing);
        QVERIFY(QMetaObject::invokeMethod(sharing,"click"));
        QTRY_VERIFY(online->isVisible() && typing->isVisible());
        QVERIFY(QMetaObject::invokeMethod(online,"click"));
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && owner.state()["shareAvailability"].toBool(),15000);
        QVERIFY(QMetaObject::invokeMethod(typing,"click"));
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && owner.state()["shareTyping"].toBool(),15000);
        QTest::keyClick(&window,Qt::Key_Escape);
        QTRY_VERIFY(sharing->hasActiveFocus());
        observer.shareActivity({},true);
        QTRY_VERIFY_WITH_TIMEOUT(!observer.busy() && observer.state()["shareAvailability"].toBool(),15000);
        observer.shareActivity(lobby,true);
        QTRY_VERIFY_WITH_TIMEOUT(!observer.busy() && observer.state()["shareTyping"].toBool(),15000);
        const auto author=ready["owner"].toString();
        QTRY_VERIFY_WITH_TIMEOUT(observer.liveActivity()["available"].toStringList().contains(author),30000);
        auto *composer=shell->findChild<QQuickItem *>("messageComposer");
        QVERIFY(composer);
        composer->forceActiveFocus();
        QTRY_VERIFY(composer->hasActiveFocus());
        QTest::keyClick(&window,Qt::Key_T);
        QTRY_VERIFY_WITH_TIMEOUT(observer.liveActivity()["typing"].toStringList().contains(author),15000);
        QTest::keyClick(&window,Qt::Key_Return);
        QTRY_VERIFY_WITH_TIMEOUT(observer.liveActivity()["typing"].toStringList().isEmpty(),10000);
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && composer->property("text").toString().isEmpty(),30000);
        owner.lockAccount();
        QTRY_VERIFY_WITH_TIMEOUT(!owner.state()["unlocked"].toBool(),15000);
        QVERIFY(owner.liveActivity().isEmpty() && owner.navigation()->rowCount()==0);
        QTRY_VERIFY_WITH_TIMEOUT(!observer.liveActivity()["available"].toStringList().contains(author),15000);
        observer.lockAccount();
        QTRY_VERIFY_WITH_TIMEOUT(!observer.state()["unlocked"].toBool(),15000);
    }

    void liveUnreadNavigation() {
        const auto root = qEnvironmentVariable("CORDS_QT_ADMIN_FIXTURE");
        if (!qEnvironmentVariableIsSet("CORDS_TEST_ACTIVITY") || root.isEmpty() || QGuiApplication::platformName() != "offscreen")
            QSKIP("Requires a fresh disposable activity fixture");
        QFile file(root + "/ready.json");
        QVERIFY(file.open(QIODevice::ReadOnly));
        const auto ready = QJsonDocument::fromJson(file.readAll()).object();
        QCOMPARE(ready["fixture"].toString(), QString("desktop-admin-v1"));
        Controller owner(root + "/owner", QStringLiteral(CORDS_TEST_MIGRATIONS), root + "/ca.pem");
        QTRY_VERIFY_WITH_TIMEOUT(!owner.state().isEmpty(), 10000);
        owner.unlockAccount(ready["owner"].toString(), "Local admin desktop fixture 84136!");
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && owner.state()["unlocked"].toBool(), 30000);
        // Vault opening restores cached history before the network is ready.
        QTRY_VERIFY_WITH_TIMEOUT(owner.state()["connected"].toBool()
            && owner.state()["supportsAttachments"].toBool(), 30000);
        QString lobby;
        for (int i = 0; i < owner.channels()->rowCount(); ++i) {
            const auto row = owner.channels()->get(i);
            if (row["name"] == "Lobby") lobby = row["id"].toString();
        }
        QVERIFY(!lobby.isEmpty());
        owner.selectChannel(lobby);
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && owner.state()["route"] == lobby, 30000);
        QVERIFY(!owner.state()["preferences"].toMap()["linkPreviews"].toBool());
        QQmlEngine engine;
        QQmlComponent component(&engine, QUrl::fromLocalFile(QStringLiteral(CORDS_QML_DIR) + "/Shell.qml"));
        QQuickWindow window;
        QScopedPointer<QObject> shell(component.createWithInitialProperties({{"desktop", QVariant::fromValue(&owner)}}));
        QVERIFY2(shell, qPrintable(component.errorString()));
        auto *item = qobject_cast<QQuickItem *>(shell.data());
        QVERIFY(item);
        window.resize(1320, 1450);
        item->setParentItem(window.contentItem());
        item->setSize(window.size());
        window.show();
        emit owner.stateChanged();
        const auto channel = [&] { return owner.channels()->get(owner.channels()->indexOf(lobby)); };
        const auto server = [&] { return owner.servers()->get(owner.servers()->indexOf(owner.state()["server"].toString())); };
        QTRY_COMPARE(channel()["unread"].toInt(), 3);
        QCOMPARE(channel()["mentions"].toInt(), 1);
        QCOMPARE(server()["unreadCount"].toInt(), 4);
        const auto first = channel()["firstUnread"].toString();
        const auto mention = channel()["firstMention"].toString();
        QVERIFY(!first.isEmpty() && !mention.isEmpty() && first != mention);
        const auto click = [&](const char *name) {
            auto *button = shell->findChild<QObject *>(name);
            return button && button->property("visible").toBool() && button->property("enabled").toBool()
                && QMetaObject::invokeMethod(button, "click");
        };
        QVERIFY(click("firstUnread"));
        QTRY_COMPARE_WITH_TIMEOUT(owner.state()["historyAnchor"].toString(), first, 10000);
        QTRY_VERIFY(!owner.busy());
        QVERIFY(click("firstMention"));
        QTRY_COMPARE_WITH_TIMEOUT(owner.state()["historyAnchor"].toString(), mention, 10000);
        QTRY_VERIFY(!owner.busy());
        QCOMPARE(channel()["unread"].toInt(), 3);
        owner.savePlace(lobby, first);
        QTRY_COMPARE_WITH_TIMEOUT(channel()["savedPlace"].toString(), first, 10000);
        QTRY_VERIFY(!owner.busy());
        QVERIFY(click("markChannelRead"));
        QTRY_COMPARE_WITH_TIMEOUT(channel()["unread"].toInt(), 0, 15000);
        QCOMPARE(server()["unreadCount"].toInt(), 1);
        QCOMPARE(server()["mentions"].toInt(), 0);
        QTRY_VERIFY(!owner.busy());
        QVERIFY(click("resumeReading"));
        QTRY_COMPARE_WITH_TIMEOUT(owner.state()["historyAnchor"].toString(), first, 10000);
        QTRY_VERIFY(!owner.busy());
        owner.savePlace(lobby, {});
        QTRY_VERIFY_WITH_TIMEOUT(channel()["savedPlace"].toString().isEmpty() && !owner.busy(), 10000);
        // An independent account posts while the reader is anchored in history.
        Controller sender(root + "/admin", QStringLiteral(CORDS_TEST_MIGRATIONS), root + "/ca.pem");
        QTRY_VERIFY_WITH_TIMEOUT(!sender.state().isEmpty(), 10000);
        sender.unlockAccount(ready["admin"].toString(), "Local admin desktop fixture 84136!");
        QTRY_VERIFY_WITH_TIMEOUT(!sender.busy() && sender.state()["connected"].toBool(), 30000);
        sender.selectChannel(lobby);
        QTRY_VERIFY_WITH_TIMEOUT(!sender.busy() && sender.state()["route"] == lobby, 15000);
        const auto before = owner.messages()->rowCount();
        sender.sendMessage(lobby, "New arrival beyond saved position");
        QTRY_VERIFY_WITH_TIMEOUT(owner.state()["historyNewer"].toBool() && channel()["unread"].toInt() == 1, 30000);
        QCOMPARE(owner.state()["historyAnchor"].toString(), first);
        QCOMPARE(owner.messages()->rowCount(), before);
        QTRY_VERIFY(!owner.busy());
        QVERIFY(click("latestMessages"));
        QTRY_VERIFY_WITH_TIMEOUT(!owner.state()["historyBrowsing"].toBool() && owner.messages()->rowCount() == before + 1, 15000);
        QCOMPARE(channel()["unread"].toInt(), 1);
        QTRY_VERIFY(!owner.busy());
        QVERIFY(click("markChannelRead"));
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && channel()["unread"].toInt() == 0, 15000);
        sender.lockAccount();
        QTRY_VERIFY_WITH_TIMEOUT(!sender.state()["unlocked"].toBool(), 10000);
        auto *finder = shell->findChild<QObject *>("conversationFinder");
        auto *input = shell->findChild<QQuickItem *>("finderInput");
        auto *scope = shell->findChild<QObject *>("finderScope");
        auto *results = shell->findChild<QObject *>("finderResults");
        QVERIFY(finder && input && scope && results);
        owner.favoriteChannel(lobby, true);
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && channel()["favorite"].toBool(), 15000);
        QCOMPARE(owner.channels()->get(0)["id"].toString(), lobby);
        QVERIFY(click("openHistorySearch"));
        QTRY_VERIFY(input->hasActiveFocus());
        QVERIFY(click("withFiles"));
        input->forceActiveFocus();
        input->setProperty("text", "encrypted media lab");
        QTest::keyClick(&window, Qt::Key_Return);
        const auto settled = [&] {
            return !owner.busy() && !owner.state()["searchToken"].toString().isEmpty()
                && !owner.state()["searchRunning"].toBool();
        };
        QTRY_VERIFY_WITH_TIMEOUT(settled(), 15000);
        QCOMPARE(results->property("count").toInt(), 0);
        scope->setProperty("currentIndex", 1);
        QTest::keyClick(&window, Qt::Key_Return);
        QTRY_VERIFY_WITH_TIMEOUT(settled() && results->property("count").toInt() == 1, 15000);
        const auto hit = owner.state()["searchHits"].toList().first().toMap();
        QCOMPARE(hit["channel"].toString(), QString("Media lab"));
        QCOMPARE(hit["excerpt"].toString(), QString("Encrypted media lab"));
        QTest::keyClick(&window, Qt::Key_Return);
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && owner.state()["historyAnchor"] == hit["id"], 15000);
        QCOMPARE(owner.state()["route"], hit["route"]);
        QCOMPARE(server()["unreadCount"].toInt(), 1);
        QTRY_VERIFY(!finder->property("visible").toBool());
        QTest::keyClick(&window, Qt::Key_K, Qt::ControlModifier);
        QTRY_VERIFY(input->hasActiveFocus());
        QVERIFY(finder->property("switching").toBool());
        QTRY_VERIFY(!finder->property("choices").toList().isEmpty());
        QCOMPARE(finder->property("choices").toList().first().toMap()["id"], hit["route"]);
        QTest::keyClick(&window, Qt::Key_Escape);
        QTRY_VERIFY(!finder->property("visible").toBool());
        owner.findPosts(owner.newId(), "direct mention", ready["member"].toString(), true, false, false);
        QTRY_VERIFY_WITH_TIMEOUT(settled(), 15000);
        QCOMPARE(owner.state()["searchHits"].toList().size(), 1);
        QCOMPARE(owner.state()["searchHits"].toList().first().toMap()["id"].toString(), mention);
        owner.lockAccount();
        QVERIFY(owner.state()["searchHits"].toList().isEmpty());
        QTRY_VERIFY_WITH_TIMEOUT(!owner.state()["unlocked"].toBool(), 10000);
        QCOMPARE(owner.channels()->rowCount(), 0);
        QCOMPARE(owner.servers()->rowCount(), 0);
    }

    void liveInlineMedia() {
        const auto root = qEnvironmentVariable("CORDS_QT_ADMIN_FIXTURE");
        if (!qEnvironmentVariableIsSet("CORDS_TEST_INLINE_MP4") || root.isEmpty() || QGuiApplication::platformName() != "offscreen")
            QSKIP("Requires disposable inline media fixture");
        QFile file(root + "/ready.json");
        QVERIFY(file.open(QIODevice::ReadOnly));
        const auto ready = QJsonDocument::fromJson(file.readAll()).object();
        QCOMPARE(ready["fixture"].toString(), QString("desktop-admin-v1"));
        Controller owner(root + "/owner", QStringLiteral(CORDS_TEST_MIGRATIONS), root + "/ca.pem");
        QTRY_VERIFY_WITH_TIMEOUT(!owner.state().isEmpty(), 10000);
        owner.unlockAccount(ready["owner"].toString(), "Local admin desktop fixture 84136!");
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && owner.state()["unlocked"].toBool(), 30000);
        // Vault opening restores cached history before the network is ready.
        QTRY_VERIFY_WITH_TIMEOUT(owner.state()["connected"].toBool()
            && owner.state()["supportsAttachments"].toBool(), 30000);
        QString lobby;
        for (int i = 0; i < owner.channels()->rowCount(); ++i) {
            const auto row = owner.channels()->get(i);
            if (row["name"] == "Lobby") lobby = row["id"].toString();
        }
        QVERIFY(!lobby.isEmpty());
        owner.selectChannel(lobby);
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && owner.state()["route"] == lobby, 30000);
        QVERIFY(!owner.state()["preferences"].toMap()["linkPreviews"].toBool());
        QQmlEngine engine;
        QQmlComponent component(&engine, QUrl::fromLocalFile(QStringLiteral(CORDS_QML_DIR) + "/Shell.qml"));
        QQuickWindow window;
        QScopedPointer<QObject> shell(component.createWithInitialProperties({{"desktop", QVariant::fromValue(&owner)}}));
        QVERIFY2(shell, qPrintable(component.errorString()));
        auto *item = qobject_cast<QQuickItem *>(shell.data());
        QVERIFY(item);
        window.resize(1320, 1450);
        item->setParentItem(window.contentItem());
        item->setSize(window.size());
        window.show();
        emit owner.stateChanged();
        QList<QPointer<InlineMedia>> active;
        const std::function<void(QQuickItem *)> collect = [&](QQuickItem *parent) {
            if (auto *surface = qobject_cast<InlineMedia *>(parent); surface && surface->loaded())
                active.push_back(surface);
            for (auto *child : parent->childItems()) collect(child);
        };
        const auto visibleMedia = [&] {
            active.clear();
            collect(item);
            return active.size();
        };
        QTRY_COMPARE_WITH_TIMEOUT(visibleMedia(), 2, 30000);
        auto image = active[0]->movie() ? active[1] : active[0];
        auto video = active[0]->movie() ? active[0] : active[1];
        QVERIFY(image && image->hasFrame() && !image->failed() && !image->movie());
        QVERIFY(video && video->movie() && !video->playing() && video->muted());
        QVERIFY(owner.m_titles.isEmpty());
        auto *play = video->findChild<QObject *>("inlinePlay");
        auto *pause = video->parentItem()->findChild<QObject *>("inlinePlayback");
        QVERIFY(play && pause);
        QVERIFY(QMetaObject::invokeMethod(play, "click"));
        QTRY_VERIFY_WITH_TIMEOUT(video && video->hasFrame() && video->playing(), 15000);
        QVERIFY(video->muted());
        QVERIFY(QMetaObject::invokeMethod(pause, "click"));
        QTRY_VERIFY(!video->playing());
        QTRY_VERIFY(video->seekable() && video->duration() >= 5000);
        video->seek(3000);
        QTRY_VERIFY(qAbs(video->position() - 3000) < 250);
        QVERIFY(!video->playing() && video->muted());

        // Render the actual message and link together. Simulate opt-in in
        // presentation state only. The real vault stays opted out and the
        // Rust worker must never contact a public site from this test.
        owner.m_poll.stop();
        auto preferences = owner.state()["preferences"].toMap();
        preferences["linkPreviews"] = true;
        owner.m_titles.insert("https://example.org", Controller::WebsiteResult{"Synthetic website title", {}});
        owner.m_state["preferences"] = preferences;
        emit owner.stateChanged();
        QTRY_COMPARE(visibleMedia(), 3);
        QVERIFY(std::any_of(active.cbegin(), active.cend(), [](const auto &surface) {
            return surface && surface->title() == "Synthetic website title";
        }));
        preferences["linkPreviews"] = false;
        owner.m_state["preferences"] = preferences;
        emit owner.stateChanged();
        QTRY_COMPARE(visibleMedia(), 2);
        QVERIFY(video && image && image->hasFrame() && video->movie());
        owner.m_poll.start();
        if (qEnvironmentVariableIsSet("CORDS_TEST_INLINE_WAV")) {
            QString encrypted;
            for (int i = 0; i < owner.channels()->rowCount(); ++i) {
                const auto row = owner.channels()->get(i);
                if (row["name"] == "Media lab") encrypted = row["id"].toString();
            }
            QVERIFY(!encrypted.isEmpty());
            owner.selectChannel(encrypted);
            QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && owner.state()["route"] == encrypted, 30000);
            QTRY_VERIFY(!video || !video->loaded());
            QTRY_VERIFY(!image || !image->loaded());
            QTRY_COMPARE_WITH_TIMEOUT(visibleMedia(), 2, 30000);
            QPointer<InlineMedia> wave = active[0]->audioOnly() ? active[0] : active[1];
            image = active[0]->audioOnly() ? active[1] : active[0];
            QVERIFY(wave && wave->audioOnly() && wave->muted() && !wave->playing());
            owner.speakers()->silence(true);
            QVERIFY(image && image->hasFrame());
            auto *audioButton = wave->parentItem()->findChild<QObject *>("inlinePlayback");
            QVERIFY(audioButton && QMetaObject::invokeMethod(audioButton, "click"));
            QTRY_VERIFY_WITH_TIMEOUT(wave && wave->playing() && wave->duration() > 0, 10000);
            wave->toggleMute();
            QVERIFY(wave->muted());
            owner.speakers()->silence(false);
            QVERIFY(wave->muted());
            QVERIFY(QMetaObject::invokeMethod(audioButton, "click"));
            QTRY_VERIFY(!wave->playing());
            QPointer<QQuickItem> large;
            const std::function<void(QQuickItem *)> findLarge = [&](QQuickItem *parent) {
                if (parent->objectName() == "inlineAttachment" && parent->property("large").toBool())
                    large = parent;
                for (auto *child : parent->childItems()) findLarge(child);
            };
            findLarge(item);
            QVERIFY(large && !large->property("submitted").toBool());
            auto *load = large->findChild<QObject *>("inlineLoad");
            QVERIFY(load && QMetaObject::invokeMethod(load, "click"));
            QTRY_VERIFY(large && large->property("submitted").toBool());
            QVERIFY(QMetaObject::invokeMethod(load, "click"));
            QVERIFY(large->property("stopped").toBool());
            QTRY_VERIFY(!owner.m_desktop->inline_active());
            QCOMPARE(visibleMedia(), 2);
            QVERIFY(QMetaObject::invokeMethod(load, "click"));
            if (qEnvironmentVariableIsSet("CORDS_TEST_SCROLL_TRANSFER")) {
                auto *timeline = shell->findChild<QQuickItem *>("messageList");
                QVERIFY(timeline);
                window.resize(1320, 740);
                item->setSize(window.size());
                QTRY_VERIFY_WITH_TIMEOUT(owner.m_desktop->inline_active(), 10000);
                timeline->setProperty("followTail", false);
                const auto origin = timeline->property("originY").toReal();
                const auto range = timeline->property("contentHeight").toReal() - timeline->height();
                QVERIFY(range > 25);
                QTRY_VERIFY_WITH_TIMEOUT(owner.m_desktop->inline_percent() > 0
                    && owner.m_desktop->inline_percent() < 99, 15000);
                const int startPercent = owner.m_desktop->inline_percent();
                int frames = 0, lastPercent = startPercent;
                QElapsedTimer scrolling;
                scrolling.start();
                while (owner.m_desktop->inline_active() && scrolling.elapsed() < 15000) {
                    const auto previousY = timeline->property("contentY").toReal();
                    const auto nextY = previousY > origin + range - 12 ? range - 24 : range;
                    timeline->setProperty("contentY", origin + nextY);
                    QCoreApplication::processEvents();
                    QVERIFY(!window.grabWindow().isNull());
                    const auto percent = owner.m_desktop->inline_percent();
                    if (!percent || percent >= 99) break;
                    if (qAbs(timeline->property("contentY").toReal() - previousY) > 10) {
                        ++frames;
                        lastPercent = percent;
                    }
                    if (frames >= 20 && lastPercent > startPercent) break;
                    QTest::qWait(8);
                }
                qInfo() << "Scrolled frames during inline transfer" << frames << "in ms" << scrolling.elapsed()
                    << "percent range" << startPercent << lastPercent;
                QVERIFY(frames >= 2 && lastPercent > startPercent);
                window.resize(1320, 1450);
                item->setSize(window.size());
                timeline->setProperty("followTail", true);
            }
            QTRY_COMPARE_WITH_TIMEOUT(visibleMedia(), 3, 60000);
            video = large->findChild<InlineMedia *>("inlineSurface");
            QVERIFY(video && video->movie() && !video->playing() && !video->audioOnly());
            auto *start = video->findChild<QObject *>("inlinePlay");
            QVERIFY(start && QMetaObject::invokeMethod(start, "click"));
            QTRY_VERIFY_WITH_TIMEOUT(video && video->playing() && video->hasFrame(), 10000);
            QVERIFY(video->muted() && !wave->playing() && wave->duration() == 0);
            video->seek(3500);
            QTRY_VERIFY(video->position() >= 3450);
        }
        owner.lockAccount();
        QTRY_VERIFY_WITH_TIMEOUT(!owner.state()["unlocked"].toBool(), 10000);
        QTRY_VERIFY(!video || !video->loaded());
        QTRY_VERIFY(!image || !image->loaded());
    }

    void liveClipboardAndFileDelivery() {
        const auto root = qEnvironmentVariable("CORDS_QT_ADMIN_FIXTURE");
        if (root.isEmpty() || QGuiApplication::platformName() != "offscreen")
            QSKIP("Needs an isolated offscreen clipboard and disposable administration fixture");
        QFile file(root + "/ready.json");
        QVERIFY(file.open(QIODevice::ReadOnly));
        const auto ready = QJsonDocument::fromJson(file.readAll()).object();
        QCOMPARE(ready["fixture"].toString(), QString("desktop-admin-v1"));
        Controller owner(root + "/owner", QStringLiteral(CORDS_TEST_MIGRATIONS), root + "/ca.pem");
        QTRY_VERIFY_WITH_TIMEOUT(!owner.state().isEmpty(), 10000);
        owner.unlockAccount(ready["owner"].toString(), "Local admin desktop fixture 84136!");
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && owner.state()["unlocked"].toBool(), 30000);
        // Vault opening restores cached history before the network is ready.
        QTRY_VERIFY_WITH_TIMEOUT(owner.state()["connected"].toBool()
            && owner.state()["supportsAttachments"].toBool(), 30000);
        QString lobby;
        for (int i = 0; i < owner.channels()->rowCount(); ++i) {
            const auto row = owner.channels()->get(i);
            if (row["name"] == "Lobby") lobby = row["id"].toString();
        }
        QVERIFY(!lobby.isEmpty());
        owner.selectChannel(lobby);
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && owner.state()["route"] == lobby, 30000);
        QTemporaryDir files;
        QVERIFY(files.isValid());
        QFile note(files.filePath("note.txt"));
        QVERIFY(note.open(QIODevice::WriteOnly | QIODevice::NewOnly));
        const QByteArray content("Local fixture text");
        QCOMPARE(note.write(content), content.size());
        note.close();
        QImage image(9, 7, QImage::Format_RGBA8888);
        image.fill(QColor("#239caa"));
        const auto clean = Controller::clipboardPng(image);
        QGuiApplication::clipboard()->setImage(image);
        const auto pasted = owner.pasteImage(lobby);
        QGuiApplication::clipboard()->clear();
        QVERIFY(pasted);
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy(), 30000);
        QVERIFY2(owner.state()["error"].toString().isEmpty(), qPrintable(owner.state()["error"].toString()));
        QCOMPARE(owner.state()["attachmentDrafts"].toList().size(), 1);
        owner.stageAttachments(lobby, {QUrl::fromLocalFile(note.fileName())});
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy(), 30000);
        QStringList objects;
        for (const auto &draft : owner.state()["attachmentDrafts"].toList())
            objects << draft.toMap()["id"].toString();
        QCOMPARE(objects.size(), 2);
        const auto caption = owner.newId();
        owner.sendWithAttachments(lobby, caption, objects);
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && !owner.state()["transferId"].toUInt()
            && owner.state()["attachmentDrafts"].toList().isEmpty(), 45000);
        const auto delivered = [&] {
            for (int i = 0; i < owner.messages()->rowCount(); ++i) {
                const auto row = owner.messages()->get(i);
                if (row["body"] == caption) return row;
            }
            return QVariantMap{};
        };
        // Outbox handoff may appear before the server has accepted the
        // association. Download actions are deliberately unavailable then.
        QTRY_COMPARE_WITH_TIMEOUT(delivered()["transmission"].toString(), QString("Accepted by server"), 60000);
        const auto message = delivered();
        const auto attached = message["attachments"].toList();
        QCOMPARE(attached.size(), 2);
        QSignalSpy previews(&owner, &Controller::previewReady);
        for (const auto &entry : attached) {
            const auto attachment = entry.toMap();
            const bool text = attachment["name"] == "note.txt";
            const auto id = attachment["id"].toString();
            owner.openAttachment(lobby, message["id"].toString(), id);
            QTRY_COMPARE_WITH_TIMEOUT(previews.size(), 1, 30000);
            const auto viewed = previews.takeFirst();
            if (text) QCOMPARE(viewed[1].toByteArray(), content);
            else QVERIFY(viewed[0].toString().startsWith("data:image/png;base64,"));
            const auto path = files.filePath(text ? "received.txt" : "received.png");
            owner.saveAttachment(lobby, message["id"].toString(), id, QUrl::fromLocalFile(path));
            QTRY_VERIFY_WITH_TIMEOUT(QFile::exists(path) && !owner.busy()
                && !owner.state()["transferId"].toUInt(), 30000);
            QFile saved(path);
            QVERIFY(saved.open(QIODevice::ReadOnly));
            QCOMPARE(saved.readAll(), text ? content : clean);
        }
        owner.lockAccount();
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && !owner.state()["unlocked"].toBool(), 30000);
    }

    void liveRoleManagementWorkflow() {
        const auto fixturePath = qEnvironmentVariable("CORDS_NATIVE_ROLE_FIXTURE");
        if (fixturePath.isEmpty()) QSKIP("Explicit disposable native role fixture not selected");
        QFile file(fixturePath + "/ready.json");
        QVERIFY(file.open(QIODevice::ReadOnly));
        const auto ready = QJsonDocument::fromJson(file.readAll()).object();
        QCOMPARE(ready["fixture"].toString(), QString("native-roles-v1"));
        Controller owner(ready["owner_state"].toString(), QStringLiteral(CORDS_TEST_MIGRATIONS), ready["ca"].toString());
        Controller member(ready["member_state"].toString(), QStringLiteral(CORDS_TEST_MIGRATIONS), ready["ca"].toString());
        QTRY_VERIFY_WITH_TIMEOUT(!owner.state().isEmpty() && !member.state().isEmpty(), 10000);
        const auto password = QStringLiteral("Native role fixture only 9841!");
        owner.unlockAccount(ready["owner_account"].toString(), password);
        member.unlockAccount(ready["member_account"].toString(), password);
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && !member.busy(), 30000);
        QVERIFY2(owner.state().value("error").toString().isEmpty(), qPrintable(owner.state().value("error").toString()));
        QVERIFY2(member.state().value("error").toString().isEmpty(), qPrintable(member.state().value("error").toString()));
        owner.loadRoles();
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy(), 30000);
        QVERIFY(owner.state().value("rolesActive").toBool());
        QQmlEngine engine;
        QQuickWindow ownerWindow, memberWindow;
        ownerWindow.setColor(QColor("#25262b")); ownerWindow.resize(700, 700); ownerWindow.show();
        memberWindow.setColor(QColor("#25262b")); memberWindow.resize(500, 700); memberWindow.show();
        QQmlComponent component(&engine, QUrl::fromLocalFile(QStringLiteral(CORDS_QML_DIR) + "/RoleMembersWorkspace.qml"));
        QScopedPointer<QObject> workspace(component.createWithInitialProperties({{"desktop", QVariant::fromValue(&owner)},
            {"parent", QVariant::fromValue(ownerWindow.contentItem())}, {"width", 680}, {"roleId", ready["role"].toString()}, {"saved", true}}));
        QVERIFY2(workspace, qPrintable(component.errorString()));
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && workspace->property("current").toBool(), 30000);
        QVERIFY(QMetaObject::invokeMethod(workspace.data(), "setAdding", Q_ARG(QVariant, true)));
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && workspace->property("current").toBool(), 30000);
        auto *search = workspace->findChild<QObject *>("roleMemberSearch"); QVERIFY(search);
        search->setProperty("text", ready["member_account"].toString());
        auto *list = workspace->findChild<QObject *>("roleMemberList"); QVERIFY(list);
        QTRY_COMPARE(list->property("count").toInt(), 1);
        QVERIFY(QMetaObject::invokeMethod(workspace.data(), "selectAccount", Q_ARG(QVariant, ready["member_account"].toString()), Q_ARG(QVariant, true)));
        search->setProperty("text", ready["other_account"].toString());
        QTRY_COMPARE(list->property("count").toInt(), 1);
        QVERIFY(QMetaObject::invokeMethod(workspace.data(), "selectAccount", Q_ARG(QVariant, ready["other_account"].toString()), Q_ARG(QVariant, true)));
        auto *add = workspace->findChild<QObject *>("assignSelectedRoleMembers"); QVERIFY(add);
        QVERIFY(add->property("enabled").toBool());
        QVERIFY(QMetaObject::invokeMethod(add, "clicked"));
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && workspace->property("confirmed").toInt() == 2 && workspace->property("current").toBool(), 30000);
        QVERIFY2(owner.state().value("error").toString().isEmpty(), qPrintable(owner.state().value("error").toString()));
        QCOMPARE(owner.state().value("roleMembers").toMap().value("memberCount").toInt(), 2);
        QVERIFY(QMetaObject::invokeMethod(workspace.data(), "setAdding", Q_ARG(QVariant, false)));
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && workspace->property("current").toBool(), 30000);
        QTest::qWait(150);
        QVERIFY(ownerWindow.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/role-members-live-assigned.png"));
        QQmlComponent cardComponent(&engine, QUrl::fromLocalFile(QStringLiteral(CORDS_QML_DIR) + "/AccountCard.qml"));
        QScopedPointer<QObject> readOnly(cardComponent.createWithInitialProperties({{"desktop", QVariant::fromValue(&member)},
            {"parent", QVariant::fromValue(memberWindow.contentItem())}, {"account", ready["other_account"].toString()}}));
        QVERIFY2(readOnly, qPrintable(cardComponent.errorString()));
        QVERIFY(QMetaObject::invokeMethod(readOnly.data(), "open"));
        QTRY_VERIFY_WITH_TIMEOUT(!member.busy() && readOnly->property("roleActionsLoaded").toBool(), 30000);
        QVERIFY(member.state().value("roleTarget").toMap().value("assignable").toStringList().isEmpty());
        QVERIFY(member.state().value("roleTarget").toMap().value("removable").toStringList().isEmpty());
        QCOMPARE(readOnly->property("visibleRoles").value<QJSValue>().toVariant().toList().size(), 1);
        auto *readOnlyAdd = readOnly->findChild<QObject *>("profileAddRole"); QVERIFY(readOnlyAdd);
        QVERIFY(!readOnlyAdd->property("visible").toBool());
        QVERIFY(QMetaObject::invokeMethod(readOnly.data(), "close"));
        // Exercise the same removal handler used by Manage Members confirmation.
        QVERIFY(QMetaObject::invokeMethod(workspace.data(), "start", Q_ARG(QVariant, QStringList{ready["other_account"].toString()}), Q_ARG(QVariant, true)));
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && workspace->property("confirmed").toInt() == 1 && workspace->property("current").toBool(), 30000);
        QCOMPARE(owner.state().value("roleMembers").toMap().value("memberCount").toInt(), 1);
        QScopedPointer<QObject> card(cardComponent.createWithInitialProperties({{"desktop", QVariant::fromValue(&owner)},
            {"parent", QVariant::fromValue(ownerWindow.contentItem())}, {"account", ready["member_account"].toString()}}));
        QVERIFY2(card, qPrintable(cardComponent.errorString()));
        QVERIFY(QMetaObject::invokeMethod(card.data(), "open"));
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && card->property("roleActionsLoaded").toBool(), 30000);
        QVERIFY(owner.state().value("roleTarget").toMap().value("removable").toStringList().contains(ready["role"].toString()));
        QVERIFY(QMetaObject::invokeMethod(card.data(), "changeRole", Q_ARG(QVariant, ready["role"].toString()), Q_ARG(QVariant, true)));
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && card->property("roleActionsLoaded").toBool() && card->property("visibleRoles").value<QJSValue>().toVariant().toList().isEmpty(), 30000);
        QVERIFY2(owner.state().value("error").toString().isEmpty(), qPrintable(owner.state().value("error").toString()));
        QVERIFY(card->property("opened").toBool());
        QTRY_VERIFY_WITH_TIMEOUT(workspace->property("current").toBool(), 30000);
        QCOMPARE(owner.state().value("roleMembers").toMap().value("memberCount").toInt(), 0);
        owner.lockAccount(); member.lockAccount();
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && !member.busy(), 30000);
        QVERIFY(!owner.state().value("unlocked").toBool() && !member.state().value("unlocked").toBool());
    }
    void liveAdmissionWorkflow() {
        const auto fixturePath = qEnvironmentVariable("CORDS_QT_ADMISSION_FIXTURE");
        if (fixturePath.isEmpty()) QSKIP("Explicit disposable native admission fixture not selected");
        QFile file(fixturePath + "/ready.json");
        QVERIFY(file.open(QIODevice::ReadOnly));
        const auto ready = QJsonDocument::fromJson(file.readAll()).object();
        QCOMPARE(ready["fixture"].toString(), QString("native-admission-v1"));
        const auto migrations = QStringLiteral(CORDS_TEST_MIGRATIONS);
        Controller owner(ready["owner_state"].toString(), migrations, ready["ca"].toString());
        Controller applicant(ready["applicant_state"].toString(), migrations, ready["ca"].toString());
        QTRY_VERIFY_WITH_TIMEOUT(!owner.state().isEmpty() && !applicant.state().isEmpty(), 10000);
        const auto password = QStringLiteral("Native admission fixture only 7319!");
        owner.unlockAccount(ready["owner_account"].toString(), password);
        applicant.unlockAccount(ready["applicant_account"].toString(), password);
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && !applicant.busy(), 30000);
        QVERIFY2(owner.state().value("error").toString().isEmpty(), qPrintable(owner.state().value("error").toString()));
        // Exercise the actual Add Server command, rather than a pre-seeded
        // pending account or a separate Authenticate action.
        QCOMPARE(applicant.state().value("server").toString(), QString());
        owner.loadRequests();
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && owner.state().value("requestsLoaded").toBool(), 30000);
        QCOMPARE(owner.requests()->rowCount(), 0);
        applicant.trustServer(ready["origin"].toString());
        QTRY_COMPARE_WITH_TIMEOUT(applicant.state().value("admission").toString(), QString("pending"), 30000);
        QTRY_VERIFY_WITH_TIMEOUT(!applicant.busy(), 30000);
        QVERIFY2(applicant.state().value("error").toString().isEmpty(), qPrintable(applicant.state().value("error").toString()));
        // Repeating the add/status action must not duplicate the request.
        applicant.trustServer(ready["origin"].toString());
        QTRY_VERIFY_WITH_TIMEOUT(!applicant.busy(), 30000);
        QCOMPARE(applicant.state().value("admission").toString(), QString("pending"));
        QCOMPARE(applicant.channels()->rowCount(), 0);
        QCOMPARE(applicant.members()->rowCount(), 0);
        QVERIFY(!applicant.state().value("canApprove").toBool());
        QQmlEngine engine;
        QQmlComponent component(&engine, QUrl::fromLocalFile(QStringLiteral(CORDS_QML_DIR) + "/Shell.qml"));
        QQuickWindow ownerWindow, applicantWindow;
        QScopedPointer<QObject> ownerShell(component.createWithInitialProperties({{"desktop", QVariant::fromValue(&owner)}}));
        QScopedPointer<QObject> applicantShell(component.createWithInitialProperties({{"desktop", QVariant::fromValue(&applicant)}}));
        QVERIFY2(ownerShell && applicantShell, qPrintable(component.errorString()));
        auto *ownerItem = qobject_cast<QQuickItem *>(ownerShell.data());
        auto *applicantItem = qobject_cast<QQuickItem *>(applicantShell.data());
        QVERIFY(ownerItem && applicantItem);
        ownerWindow.resize(1024, 768); applicantWindow.resize(1024, 768);
        ownerItem->setParentItem(ownerWindow.contentItem()); ownerItem->setSize(ownerWindow.size());
        applicantItem->setParentItem(applicantWindow.contentItem()); applicantItem->setSize(applicantWindow.size());
        ownerWindow.show(); applicantWindow.show();
        emit owner.stateChanged(); emit applicant.stateChanged();
        QTest::qWait(200);
        auto *empty = applicantShell->findChild<QObject *>("conversationEmptyState");
        QVERIFY(empty);
        QCOMPARE(empty->property("title").toString(), QString("Waiting for administrator approval"));
        QVERIFY(applicantWindow.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/admission-native-pending.png"));
        ownerItem->setProperty("showAdmin", true);
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy(), 30000);
        auto *admin = ownerShell->findChild<QObject *>("serverSettings");
        QVERIFY(admin);
        QVERIFY(QMetaObject::invokeMethod(admin, "selectPage", Q_ARG(QVariant, 2)));
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && owner.requests()->rowCount() == 1, 30000);
        QCOMPARE(owner.requests()->get(0).value("account").toString(), ready["applicant_account"].toString());
        const auto click = [](QQuickWindow &window, QQuickItem *button) {
            qInfo() << "Click native admission action" << button->objectName();
            window.raise();
            window.requestActivate();
            QTest::qWait(100);
            QTest::mouseClick(&window, Qt::LeftButton, Qt::NoModifier,
                button->mapToScene(QPointF(button->width() / 2, button->height() / 2)).toPoint());
            qInfo() << "Native admission action returned" << button->objectName();
        };
        const std::function<QQuickItem *(QQuickItem *, const QString &)> findVisible = [&findVisible](QQuickItem *root, const QString &name) -> QQuickItem * {
            if (root->objectName() == name && root->isVisible()) return root;
            for (auto *child : root->childItems()) if (auto *found = findVisible(child, name)) return found;
            return nullptr;
        };
        QQuickItem *reject = nullptr;
        QTRY_VERIFY((reject = findVisible(ownerItem, "rejectMembershipRequestAction")) != nullptr);
        QQuickItem *requestAvatar = nullptr;
        QTRY_VERIFY((requestAvatar = findVisible(ownerItem, "membershipRequestAvatar")) != nullptr);
        QFile avatarFile(fixturePath + "/applicant-avatar.jxl");
        QVERIFY(avatarFile.open(QIODevice::ReadOnly));
        const auto expectedAvatar = "data:image/jxl;base64," + avatarFile.readAll().toBase64();
        QTRY_COMPARE_WITH_TIMEOUT(requestAvatar->property("source").toUrl().toString(), QString::fromLatin1(expectedAvatar), 30000);
        // Use the native media suite's budget for debug JPEG XL decoding.
        // Authorization and network waits retain their shorter deadlines.
        QTRY_VERIFY_WITH_TIMEOUT(requestAvatar->property("ready").toBool(), 90000);
        QCOMPARE(requestAvatar->property("shape").toString(), QString("square"));
        ownerWindow.raise(); ownerWindow.requestActivate();
        QTest::mouseMove(&ownerWindow, requestAvatar->mapToScene(QPointF(50, 10)).toPoint());
        QTRY_VERIFY(requestAvatar->property("playing").toBool());
        QVERIFY(ownerWindow.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/admission-native-review.png"));
        click(ownerWindow, reject);
        auto *confirmation = ownerShell->findChild<QObject *>("rejectMembershipRequest");
        QVERIFY(confirmation);
        QTRY_VERIFY(confirmation->property("opened").toBool());
        QVERIFY(ownerWindow.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/admission-native-confirmation.png"));
        auto *confirm = confirmation->findChild<QQuickItem *>("confirmOperation");
        QVERIFY(confirm && confirm->isVisible());
        click(ownerWindow, confirm);
        // The authoritative queue intentionally retains rejected requests for review.
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && owner.requests()->rowCount() == 1 && owner.requests()->get(0).value("status").toString() == "rejected", 30000);
        qInfo() << "Rejection persisted; requester status" << applicant.state().value("admission");
        auto *check = empty->findChild<QQuickItem *>("emptyStateAction");
        QVERIFY(check && check->isVisible());
        click(applicantWindow, check);
        QTRY_COMPARE_WITH_TIMEOUT(applicant.state().value("admission").toString(), QString("rejected"), 30000);
        QCOMPARE(empty->property("title").toString(), QString("Your request to join was denied"));
        QVERIFY(applicantWindow.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/admission-native-denied.png"));
        QTRY_VERIFY(!applicant.busy());
        click(applicantWindow, check);
        QTRY_COMPARE_WITH_TIMEOUT(applicant.state().value("admission").toString(), QString("pending"), 30000);
        owner.loadRequests();
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && owner.requests()->rowCount() == 1, 30000);
        QQuickItem *approve = nullptr;
        QTRY_VERIFY((approve = findVisible(ownerItem, "approveMembershipRequest")) != nullptr);
        click(ownerWindow, approve);
        QTRY_VERIFY_WITH_TIMEOUT(!owner.busy() && owner.requests()->rowCount() == 0, 30000);
        click(applicantWindow, check);
        QTRY_COMPARE_WITH_TIMEOUT(applicant.state().value("admission").toString(), QString("active"), 30000);
        QVERIFY(applicant.state().value("error").toString().isEmpty());
        applicant.loadDirectory("");
        QTRY_VERIFY_WITH_TIMEOUT(!applicant.busy() && applicant.members()->rowCount() == 2, 30000);
        // Server membership exposes the readable public channel automatically;
        // the owner's encrypted-only channel must not appear in navigation.
        applicant.synchronize();
        QTRY_VERIFY_WITH_TIMEOUT(!applicant.busy() && applicant.channels()->rowCount() == 1, 30000);
        QCOMPARE(applicant.channels()->get(0).value("name").toString(), QString("Public conversation"));
        const auto publicChannel = applicant.channels()->get(0).value("id").toString();
        applicant.selectChannel(publicChannel);
        QTRY_VERIFY_WITH_TIMEOUT(!applicant.busy(), 30000);
        // Existing public history must arrive before this new member sends
        // anything; first-send initialization must not conceal a loading bug.
        QTRY_COMPARE_WITH_TIMEOUT(applicant.messages()->rowCount(), 1, 30000);
        QVERIFY(applicant.state().value("error").toString().isEmpty());
        QVERIFY(applicantWindow.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/public-history-before-first-send.png"));
        applicant.sendMessage(publicChannel, "Native public reply without a channel join");
        QTRY_VERIFY_WITH_TIMEOUT(!applicant.busy(), 30000);
        QVERIFY2(applicant.state().value("error").toString().isEmpty(), qPrintable(applicant.state().value("error").toString()));
        QTRY_COMPARE_WITH_TIMEOUT(applicant.messages()->rowCount(), 2, 30000);
        QVERIFY(applicantWindow.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/admission-native-approved.png"));
        applicantItem->setParentItem(nullptr); ownerItem->setParentItem(nullptr);
    }
    void conversationEmptyHistoryStates() {
        QTemporaryDir state;
        Controller controller(state.path(), QStringLiteral(CORDS_TEST_MIGRATIONS), {});
        QTRY_VERIFY_WITH_TIMEOUT(!controller.state().isEmpty(), 5000);
        controller.m_poll.stop();
        controller.m_state = {{"account", "test-account"}, {"server", "test-server"},
            {"route", "empty-channel"}, {"admission", "active"}, {"connected", true},
            {"historyLoaded", false}};
        controller.channels()->replace({{{"id", "empty-channel"}, {"name", "empty"}, {"mode", "public"}, {"joined", true}}});
        QQmlEngine engine;
        QQmlComponent component(&engine, QUrl::fromLocalFile(QStringLiteral(CORDS_QML_DIR) + "/Shell.qml"));
        QScopedPointer<QObject> shell(component.createWithInitialProperties({{"desktop", QVariant::fromValue(&controller)}}));
        QVERIFY2(shell, qPrintable(component.errorString()));
        auto empty = shell->findChild<QObject *>("conversationEmptyState");
        QVERIFY(empty);
        QCOMPARE(empty->property("title").toString(), QString("Messages haven't been loaded on this device"));
        QCOMPARE(empty->property("actionText").toString(), QString("Load messages"));
        controller.m_busy = true;
        emit controller.busyChanged();
        QCOMPARE(empty->property("title").toString(), QString("Loading messages…"));
        controller.m_busy = false;
        emit controller.busyChanged();
        controller.m_state["historyLoaded"] = true;
        emit controller.stateChanged();
        QCOMPARE(empty->property("title").toString(), QString("No messages yet"));
        QVERIFY(empty->property("actionText").toString().isEmpty());
        controller.channels()->replace({{{"id", "empty-channel"}, {"name", "empty"}, {"mode", "encrypted"}, {"joined", true}}});
        emit controller.stateChanged();
        QCOMPARE(empty->property("title").toString(), QString("No messages available yet"));
        QVERIFY(empty->property("explanation").toString().contains("before this device was added"));
        controller.m_state["error"] = "Synchronization failed";
        emit controller.stateChanged();
        QVERIFY(!empty->property("historyLoaded").toBool());
        controller.m_state["error"] = "";
        controller.m_state["connected"] = false;
        emit controller.stateChanged();
        QVERIFY(!empty->property("historyLoaded").toBool());
        controller.m_state["connected"] = true;
        controller.m_state["route"] = "unloaded-channel";
        controller.m_state["historyLoaded"] = false;
        emit controller.stateChanged();
        QCOMPARE(empty->property("title").toString(), QString("Messages haven't been loaded on this device"));
    }
    void administrationDraftsAndVirtualization() {
        QTemporaryDir state;
        Controller controller(state.path(), QStringLiteral(CORDS_TEST_MIGRATIONS), {});
        QTRY_VERIFY_WITH_TIMEOUT(!controller.state().isEmpty(), 5000);
        controller.m_poll.stop();
        controller.m_state = {{"canCreateRoles", true}, {"canRoles", true}, {"revision", 7}, {"server", "test-server"}, {"directoryLoaded", true}};
        QQmlEngine engine;
        const auto path = QStringLiteral(CORDS_QML_DIR);
        QQuickWindow editorWindow; editorWindow.resize(800, 780); editorWindow.show();
        QQmlComponent roleComponent(&engine, QUrl::fromLocalFile(path + "/RoleEditor.qml"));
        QScopedPointer<QObject> editor(roleComponent.createWithInitialProperties({{"desktop", QVariant::fromValue(&controller)}, {"parent", QVariant::fromValue(editorWindow.contentItem())}}));
        QVERIFY2(editor, qPrintable(roleComponent.errorString()));
        controller.roles()->replace({{{"id", "custom-role"}, {"editable", true}, {"deletable", true}}});
        const QVariantMap role{{"id", "custom-role"}, {"name", "Guides"}, {"color", "#80b5db"}, {"priority", 1}, {"permissions", QStringList{"server.read"}}, {"mentionable", false}, {"description", ""}};
        QVERIFY(QMetaObject::invokeMethod(editor.data(), "edit", Q_ARG(QVariant, role), Q_ARG(QVariant, true)));
        QTest::qWait(100);
        QVERIFY(editorWindow.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/ui-polish-role-editor.png"));
        editorWindow.resize(680, 520);
        QTest::qWait(100);
        QVERIFY(editor->property("height").toReal() <= 488);
        QVERIFY(editorWindow.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/ui-polish-role-editor-narrow.png"));
        QCOMPARE(editor->property("reviewedRevision").toInt(), 7);
        QVERIFY(!editor->property("dirty").toBool());
        QVERIFY(QMetaObject::invokeMethod(editor.data(), "change", Q_ARG(QVariant, "color"), Q_ARG(QVariant, "invalid")));
        QVERIFY(editor->property("dirty").toBool());
        QVERIFY(!editor->property("valid").toBool());
        QVERIFY(QMetaObject::invokeMethod(editor.data(), "change", Q_ARG(QVariant, "color"), Q_ARG(QVariant, "#ffffff")));
        controller.m_state["revision"] = 8;
        controller.m_state["error"] = "Concurrent policy change";
        emit controller.stateChanged();
        QCOMPARE(editor->property("reviewedRevision").toInt(), 7);
        QCOMPARE(editor->property("draft").value<QJSValue>().toVariant().toMap().value("color").toString(), "#ffffff");
        auto *save = editor->findChild<QObject *>("saveRole");
        QVERIFY(save);
        QVERIFY(!save->property("enabled").toBool());
        QVERIFY(QMetaObject::invokeMethod(editor.data(), "close"));

        QList<QVariantMap> members;
        for (int i = 0; i < 2000; ++i) members.push_back({{"id", QString::number(i)}, {"name", QString("Person %1").arg(i)}, {"roles", QStringList{}}});
        controller.members()->replace(members);
        controller.m_busy = true;
        QQmlComponent memberComponent(&engine, QUrl::fromLocalFile(path + "/MemberWorkspace.qml"));
        QScopedPointer<QObject> workspace(memberComponent.createWithInitialProperties({{"desktop", QVariant::fromValue(&controller)}}));
        QVERIFY2(workspace, qPrintable(memberComponent.errorString()));
        auto *item = qobject_cast<QQuickItem *>(workspace.data());
        QQuickWindow window; window.setColor(QColor("#252e38")); window.resize(1100, 650);
        item->setParentItem(window.contentItem()); item->setSize(window.size()); window.show();
        QTest::qWait(100);
        auto *list = workspace->findChild<QObject *>("administrativeMembers");
        QVERIFY(list);
        QCOMPARE(list->property("count").toInt(), 2000);
        const auto rendered = workspace->findChildren<QObject *>("administrativeMemberRow").size();
        QVERIFY2(rendered < 100, "Member list must not instantiate every account");
        auto *search = workspace->findChild<QObject *>("memberSearch");
        QVERIFY(search);
        search->setProperty("text", "Person 1999");
        QTRY_COMPARE(list->property("count").toInt(), 1);
        QVERIFY(window.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/ui-polish-members.png"));
        QVERIFY(QMetaObject::invokeMethod(workspace.data(), "selectMember", Q_ARG(QVariant, members.last())));
        QCOMPARE(workspace->property("selectedAccount").toString(), QString("1999"));
        controller.m_state["server"] = "another-server";
        emit controller.stateChanged();
        QVERIFY(workspace->property("selectedAccount").toString().isEmpty());
        QCOMPARE(search->property("text").toString(), QString());
        QVERIFY(QMetaObject::invokeMethod(workspace.data(), "selectMember", Q_ARG(QVariant, members.last())));
        controller.m_state["account"] = "another-local-account";
        emit controller.stateChanged();
        QVERIFY(workspace->property("selectedAccount").toString().isEmpty());
        item->setParentItem(nullptr);
        QQmlComponent requestsComponent(&engine, QUrl::fromLocalFile(path + "/RequestsWorkspace.qml"));
        QScopedPointer<QObject> requests(requestsComponent.createWithInitialProperties({{"desktop", QVariant::fromValue(&controller)}}));
        QVERIFY2(requests, qPrintable(requestsComponent.errorString()));
        auto *requestsItem = qobject_cast<QQuickItem *>(requests.data());
        requestsItem->setParentItem(window.contentItem());
        requestsItem->setSize(window.size());
        auto *rejection = requests->findChild<QObject *>("rejectMembershipRequest");
        QVERIFY(rejection);
        QVERIFY(QMetaObject::invokeMethod(rejection, "open"));
        QTRY_VERIFY(requests->property("modalOpen").toBool());
        controller.m_state["account"] = "third-local-account";
        emit controller.stateChanged();
        QTRY_VERIFY(!requests->property("modalOpen").toBool());
        requestsItem->setParentItem(nullptr);
    }
    void inlineRoleEditorPreservesDraftAndSearches() {
        QTemporaryDir state;
        Controller controller(state.path(), QStringLiteral(CORDS_TEST_MIGRATIONS), {});
        QTRY_VERIFY_WITH_TIMEOUT(!controller.state().isEmpty(), 5000);
        controller.m_poll.stop();
        controller.m_state = {{"canCreateRoles", true}, {"canRoles", true}, {"revision", 7}, {"account", "account"}, {"server", "server"}};
        controller.roles()->replace({{{"editable", true}, {"deletable", true}, {"memberCount", 12}, {"id", "first"}, {"name", "Guides"}, {"color", "#80b5db"}, {"priority", 2}}, {{"editable", true}, {"deletable", true}, {"id", "second"}, {"name", "Helpers"}, {"color", "#78c99a"}, {"priority", 1}}});
        QQmlEngine engine;
        QQuickWindow window; window.setColor(QColor("#32343b")); window.resize(1180, 760); window.show();
        QQmlComponent component(&engine, QUrl::fromLocalFile(QStringLiteral(CORDS_QML_DIR) + "/AdminPane.qml"));
        QScopedPointer<QObject> admin(component.createWithInitialProperties({{"desktop", QVariant::fromValue(&controller)}}));
        QVERIFY2(admin, qPrintable(component.errorString()));
        auto *item = qobject_cast<QQuickItem *>(admin.data());
        item->setParentItem(window.contentItem()); item->setSize(window.size());
        admin->setProperty("page", 3);
        auto *editor = admin->findChild<QObject *>("roleEditor");
        QVERIFY(editor);
        const QVariantMap first{{"editable", true}, {"deletable", true}, {"memberCount", 12}, {"id", "first"}, {"name", "Guides"}, {"color", "#80b5db"}, {"permissions", QStringList{}}};
        const QVariantMap second{{"editable", true}, {"deletable", true}, {"id", "second"}, {"name", "Helpers"}, {"color", "#78c99a"}, {"permissions", QStringList{}}};
        QVERIFY(QMetaObject::invokeMethod(editor, "edit", Q_ARG(QVariant, first), Q_ARG(QVariant, true)));
        QVERIFY(QMetaObject::invokeMethod(editor, "change", Q_ARG(QVariant, "name"), Q_ARG(QVariant, "Unsaved guides")));
        QVERIFY(QMetaObject::invokeMethod(editor, "edit", Q_ARG(QVariant, second), Q_ARG(QVariant, true)));
        auto draft = [editor] { return editor->property("draft").value<QJSValue>().toVariant().toMap(); };
        QCOMPARE(draft().value("id").toString(), "first");
        auto *discard = editor->findChild<QObject *>("discardRoleConfirmation");
        QTRY_VERIFY(discard->property("visible").toBool());
        QVERIFY(QMetaObject::invokeMethod(discard, "close"));
        QCOMPARE(draft().value("name").toString(), "Unsaved guides");
        QVERIFY(QMetaObject::invokeMethod(editor, "edit", Q_ARG(QVariant, second), Q_ARG(QVariant, true)));
        QVERIFY(QMetaObject::invokeMethod(discard->findChild<QObject *>("confirmOperation"), "clicked"));
        QCOMPARE(draft().value("id").toString(), "second");
        QVERIFY(!editor->property("dirty").toBool());
        editor->setProperty("tab", 1);
        auto *search = editor->findChild<QObject *>("permissionSearch");
        auto *permissions = editor->findChild<QObject *>("rolePermissions");
        QVERIFY(search); QVERIFY(permissions);
        search->setProperty("text", "MLS");
        QTRY_COMPARE(permissions->property("matching").value<QJSValue>().toVariant().toList().size(), 3);
        search->setProperty("text", "no-such-capability");
        QTRY_VERIFY(permissions->property("matching").value<QJSValue>().toVariant().toList().isEmpty());
        search->setProperty("text", "");
        editor->setProperty("tab", 0);
        QTest::qWait(100);
        QVERIFY(window.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/roles-inline-wide.png"));
        window.resize(760, 620); item->setSize(window.size());
        QTest::qWait(100);
        QVERIFY(window.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/roles-inline-narrow.png"));
        auto *editorItem = qobject_cast<QQuickItem *>(editor);
        QVERIFY(editorItem->x() + editorItem->width() <= item->width());
        QVERIFY(editorItem->width() >= 180);
        QVERIFY(QMetaObject::invokeMethod(editor, "change", Q_ARG(QVariant, "name"), Q_ARG(QVariant, "Keep this draft")));
        QVERIFY(QMetaObject::invokeMethod(admin.data(), "selectPage", Q_ARG(QVariant, 1)));
        QCOMPARE(admin->property("page").toInt(), 3);
        auto *leave = admin->findChild<QObject *>("leaveRolesConfirmation");
        QTRY_VERIFY(leave->property("visible").toBool());
        QVERIFY(QMetaObject::invokeMethod(leave, "close"));
        QCOMPARE(draft().value("name").toString(), "Keep this draft");
        QVERIFY(QMetaObject::invokeMethod(editor, "close"));
        QVERIFY(QMetaObject::invokeMethod(editor, "edit", Q_ARG(QVariant, second), Q_ARG(QVariant, true)));
        QTest::keyClick(&window, Qt::Key_Escape);
        QTRY_VERIFY(!editor->property("visible").toBool());
        QCOMPARE(admin->property("page").toInt(), 3);
    }
    void roleMemberPagesRequireFreshHintsAndPreserveFailedReceipts() {
        QTemporaryDir state;
        Controller controller(state.path(), QStringLiteral(CORDS_TEST_MIGRATIONS), {});
        QTRY_VERIFY_WITH_TIMEOUT(!controller.state().isEmpty(), 5000);
        controller.m_poll.stop();
        controller.m_busy = true;
        controller.m_state = {{"account", "actor"}, {"server", "server"}, {"revision", 7}, {"rolesActive", true}};
        QQmlEngine engine;
        QQuickWindow window; window.setColor(QColor("#25262b")); window.resize(480, 680); window.show();
        QQmlComponent component(&engine, QUrl::fromLocalFile(QStringLiteral(CORDS_QML_DIR) + "/RoleMembersWorkspace.qml"));
        QScopedPointer<QObject> workspace(component.createWithInitialProperties({{"desktop", QVariant::fromValue(&controller)},
            {"parent", QVariant::fromValue(window.contentItem())}, {"width", 460}, {"roleId", "role"}, {"saved", true}}));
        QVERIFY2(workspace, qPrintable(component.errorString()));
        workspace->setProperty("adding", true);
        workspace->setProperty("pendingRead", false);
        const auto page = [](int revision) -> QVariantMap {
            return {{"role", "role"}, {"assigned", false}, {"revision", revision}, {"loaded", true}, {"nextAfter", "cursor"}, {"memberCount", 21},
                {"rows", QVariantList{QVariantMap{{"account", "eligible"}, {"canAssign", true}, {"canRemove", false}},
                    QVariantMap{{"account", "protected"}, {"canAssign", false}, {"canRemove", false}}}}};
        };
        controller.m_state["roleMembers"] = page(7);
        controller.m_state["people"] = QVariantMap{{"eligible", QVariantMap{{"name", "An exceptionally long signed profile name for a narrow member list"}}}};
        emit controller.stateChanged();
        controller.m_busy = false;
        emit controller.busyChanged();
        QVERIFY(workspace->property("current").toBool());
        QVERIFY(workspace->property("actionable").toBool());
        QVERIFY(QMetaObject::invokeMethod(workspace.data(), "selectAccount", Q_ARG(QVariant, "protected"), Q_ARG(QVariant, true)));
        QCOMPARE(workspace->property("selected").value<QJSValue>().toVariant().toList().size(), 0);
        QVERIFY(QMetaObject::invokeMethod(workspace.data(), "selectAccount", Q_ARG(QVariant, "eligible"), Q_ARG(QVariant, true)));
        QCOMPARE(workspace->property("selected").value<QJSValue>().toVariant().toList().size(), 1);
        auto *search = workspace->findChild<QObject *>("roleMemberSearch"); QVERIFY(search);
        search->setProperty("text", "signed profile");
        auto *list = workspace->findChild<QObject *>("roleMemberList"); QVERIFY(list);
        QTRY_COMPARE(list->property("count").toInt(), 1);
        QTest::qWait(120);
        QVERIFY(window.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/role-members-narrow.png"));
        search->setProperty("text", "unknown");
        QTRY_COMPARE(list->property("count").toInt(), 0);
        search->setProperty("text", "");
        controller.m_state["revision"] = 8; emit controller.stateChanged();
        QVERIFY(!workspace->property("current").toBool());
        QVERIFY(!workspace->property("actionable").toBool());
        controller.m_state["revision"] = 7; emit controller.stateChanged();
        workspace->setProperty("blocked", true);
        QVERIFY(!workspace->property("actionable").toBool());
        workspace->setProperty("blocked", false);
        QVERIFY(QMetaObject::invokeMethod(workspace.data(), "start", Q_ARG(QVariant, QStringList{"eligible"}), Q_ARG(QVariant, false)));
        QVERIFY(controller.busy());
        const auto batch = workspace->property("batch").value<QJSValue>().toVariant().toList();
        QCOMPARE(batch.size(), 1);
        const auto receipt = batch.first().toMap().value("requestId").toString();
        QVERIFY(!receipt.isEmpty());
        // Completion injection tests QML failure/retry state only. The real TLS
        // worker acceptance independently exercises server mutation receipts.
        controller.m_state["error"] = "Connection interrupted";
        controller.m_busy = false; emit controller.stateChanged();
        QVERIFY(workspace->property("failed").toBool());
        QCOMPARE(workspace->property("confirmed").toInt(), 0);
        QVERIFY(workspace->property("message").toString().contains("Confirmed 0 of 1"));
        workspace->setProperty("stage", "");
        QVERIFY(QMetaObject::invokeMethod(workspace.data(), "writeNext"));
        QCOMPARE(workspace->property("batch").value<QJSValue>().toVariant().toList().first().toMap().value("requestId").toString(), receipt);
        controller.m_state["server"] = "other"; emit controller.stateChanged();
        QVERIFY(!workspace->property("current").toBool());
        QVERIFY(!workspace->property("failed").toBool());
        QCOMPARE(workspace->property("selected").value<QJSValue>().toVariant().toList().size(), 0);
    }
    void roleEditorRequiresCurrentTargetMetadata() {
        QTemporaryDir state;
        Controller controller(state.path(), QStringLiteral(CORDS_TEST_MIGRATIONS), {});
        QTRY_VERIFY_WITH_TIMEOUT(!controller.state().isEmpty(), 5000);
        controller.m_poll.stop();
        controller.m_state = {{"canRoles", true}, {"account", "actor"}, {"server", "server"}, {"revision", 1}};
        QQmlEngine engine;
        QQuickWindow window; window.resize(800, 780); window.show();
        QQmlComponent component(&engine, QUrl::fromLocalFile(QStringLiteral(CORDS_QML_DIR) + "/RoleEditor.qml"));
        QScopedPointer<QObject> editor(component.createWithInitialProperties({{"desktop", QVariant::fromValue(&controller)}, {"parent", QVariant::fromValue(window.contentItem())}}));
        QVERIFY2(editor, qPrintable(component.errorString()));
        const QVariantMap draft{{"id", "protected"}, {"name", "Role"}, {"color", "#123456"}, {"editable", true}, {"deletable", true}, {"permissions", QStringList{"server.invite.create"}}, {"mentionable", true}};
        QVERIFY(QMetaObject::invokeMethod(editor.data(), "edit", Q_ARG(QVariant, draft), Q_ARG(QVariant, true)));
        QVERIFY(!editor->property("canEdit").toBool());
        controller.roles()->replace({{{"id", "protected"}, {"editable", true}, {"deletable", true}}});
        QTRY_VERIFY(editor->property("canEdit").toBool());
        QVERIFY(editor->property("canDelete").toBool());
        auto *mentionable = editor->findChild<QObject *>("roleMentionable"); QVERIFY(mentionable);
        QVERIFY(!mentionable->property("enabled").toBool());
        QVERIFY(mentionable->property("checked").toBool());
        editor->setProperty("tab", 1);
        const std::function<QQuickItem *(QQuickItem *)> findInvite = [&findInvite](QQuickItem *root) -> QQuickItem * {
            if (root->objectName() == "rolePermission-server.invite.create") return root;
            for (auto *child : root->childItems()) if (auto *found = findInvite(child)) return found;
            return nullptr;
        };
        auto *invites = findInvite(qobject_cast<QQuickItem *>(editor.data()));
        QVERIFY(invites);
        QVERIFY(!invites->property("enabled").toBool());
        QVERIFY(invites->property("checked").toBool());
        controller.roles()->replace({{{"id", "protected"}, {"editable", false}, {"deletable", false}}});
        QTRY_VERIFY(!editor->property("canEdit").toBool());
        QVERIFY(!editor->property("canDelete").toBool());
    }
    void roleReorderKeepsProtectedAnchorsAndSupportsKeyboardAndDrag() {
        QTemporaryDir state;
        Controller controller(state.path(), QStringLiteral(CORDS_TEST_MIGRATIONS), {});
        QTRY_VERIFY_WITH_TIMEOUT(!controller.state().isEmpty(), 5000);
        controller.m_poll.stop();
        controller.m_state = {{"account", "actor"}, {"server", "server"}, {"revision", 3}};
        controller.roles()->replace({
            {{"id", "builtin:admin"}, {"name", "admin"}, {"priority", 200}, {"editable", false}},
            {{"id", "builtin:moderator"}, {"name", "moderator"}, {"priority", 100}, {"editable", false}},
            {{"id", "a"}, {"name", "Alpha"}, {"priority", 10}, {"editable", true}},
            {{"id", "b"}, {"name", "Beta"}, {"priority", 10}, {"editable", true}},
            {{"id", "builtin:default"}, {"name", "default"}, {"priority", 0}, {"editable", true}}});
        QQmlEngine engine;
        QQuickWindow window; window.resize(900, 700); window.show();
        QQmlComponent component(&engine, QUrl::fromLocalFile(QStringLiteral(CORDS_QML_DIR) + "/RolesWorkspace.qml"));
        QScopedPointer<QObject> workspace(component.createWithInitialProperties({{"desktop", QVariant::fromValue(&controller)}}));
        QVERIFY2(workspace, qPrintable(component.errorString()));
        auto *item = qobject_cast<QQuickItem *>(workspace.data());
        item->setParentItem(window.contentItem()); item->setSize(window.size());
        QVariant result;
        QVERIFY(QMetaObject::invokeMethod(workspace.data(), "reorderProposal", Q_RETURN_ARG(QVariant, result), Q_ARG(QVariant, "b"), Q_ARG(QVariant, "a"), Q_ARG(QVariant, true)));
        const auto proposal = result.value<QJSValue>().toVariant().toList();
        QCOMPARE(proposal.size(), 5);
        QCOMPARE(proposal[0].toMap().value("priority").toInt(), 200);
        QCOMPARE(proposal[1].toMap().value("priority").toInt(), 100);
        QCOMPARE(proposal[2].toMap().value("id").toString(), "b");
        QVERIFY(proposal[2].toMap().value("priority").toInt() > proposal[3].toMap().value("priority").toInt());
        QCOMPARE(proposal[4].toMap().value("priority").toInt(), 0);
        const std::function<QQuickItem *(QQuickItem *, const QString &)> findItem = [&findItem](QQuickItem *root, const QString &name) -> QQuickItem * {
            if (root->objectName() == name) return root;
            for (auto *child : root->childItems()) if (auto *found = findItem(child, name)) return found;
            return nullptr;
        };
        QQuickItem *alpha = nullptr, *beta = nullptr;
        QTRY_VERIFY((alpha = findItem(item, "roleRow-a")));
        QTRY_VERIFY((beta = findItem(item, "roleRow-b")));
        auto *confirm = workspace->findChild<QObject *>("reorderRolesConfirmation");
        QVERIFY(confirm);
        alpha->forceActiveFocus();
        QTest::keyClick(&window, Qt::Key_Down, Qt::AltModifier);
        QTRY_VERIFY(confirm->property("visible").toBool());
        const auto requestId = workspace->property("reorderRequestId").toString();
        QVERIFY(!requestId.isEmpty());
        QVERIFY(QMetaObject::invokeMethod(confirm, "close"));
        QVERIFY(QMetaObject::invokeMethod(workspace.data(), "moveAdjacent", Q_ARG(QVariant, "a"), Q_ARG(QVariant, 1)));
        QCOMPARE(workspace->property("reorderRequestId").toString(), requestId);
        QVERIFY(QMetaObject::invokeMethod(confirm, "close"));
        auto *handle = findItem(alpha, "roleDragHandle");
        QVERIFY(handle);
        const QPoint start = handle->mapToScene(QPointF(handle->width()/2, handle->height()/2)).toPoint();
        const QPoint finish = beta->mapToScene(QPointF(beta->width()/2, beta->height()-5)).toPoint();
        QTest::mousePress(&window, Qt::LeftButton, Qt::NoModifier, start);
        QTest::mouseMove(&window, start + QPoint(0, 15), 30);
        QTest::mouseMove(&window, finish, 30);
        QTest::mouseRelease(&window, Qt::LeftButton, Qt::NoModifier, finish, 30);
        QTRY_VERIFY(confirm->property("visible").toBool());
        controller.m_state["server"] = "other"; emit controller.stateChanged();
        QTRY_VERIFY(!confirm->property("visible").toBool());
        QVERIFY(workspace->property("reorderPayload").toString().isEmpty());
        QVERIFY(QMetaObject::invokeMethod(workspace.data(), "moveRole", Q_ARG(QVariant, "a"), Q_ARG(QVariant, "builtin:admin"), Q_ARG(QVariant, true)));
        QVERIFY(!workspace->property("reorderError").toString().isEmpty());
        QVERIFY(!confirm->property("visible").toBool());
    }
    void recoveryPresentationUsesScopedCandidatesAndExplicitConfirmation() {
        QTemporaryDir state;
        Controller controller(state.path(), QStringLiteral(CORDS_TEST_MIGRATIONS), {});
        QTRY_VERIFY_WITH_TIMEOUT(!controller.state().isEmpty(), 5000);
        controller.m_poll.stop();
        controller.m_busy = true; // Presentation fixture only; no service authority claim.
        controller.m_state = {{"account", "owner"}, {"server", "server"}, {"canRecover", true}, {"recoveriesLoaded", true}};
        controller.recoveries()->replace({{{"id", "blocked-route"}, {"epoch", 8}, {"revision", 4}, {"committerAvailable", false}}});
        QQmlEngine engine;
        QQuickWindow window; window.resize(1000, 800); window.show();
        QQmlComponent component(&engine, QUrl::fromLocalFile(QStringLiteral(CORDS_QML_DIR) + "/AdminPane.qml"));
        QScopedPointer<QObject> admin(component.createWithInitialProperties({{"desktop", QVariant::fromValue(&controller)}}));
        QVERIFY2(admin, qPrintable(component.errorString()));
        auto *item = qobject_cast<QQuickItem *>(admin.data());
        item->setParentItem(window.contentItem()); item->setSize(window.size());
        admin->setProperty("page", 4);
        const std::function<QQuickItem *(QQuickItem *, const QString &)> findItem = [&findItem](QQuickItem *root, const QString &name) -> QQuickItem * {
            if (root->objectName() == name) return root;
            for (auto *child : root->childItems()) if (auto *found = findItem(child, name)) return found;
            return nullptr;
        };
        QQuickItem *name = nullptr, *recover = nullptr;
        QTRY_VERIFY((name = findItem(item, "channelRecoveryName")));
        QTRY_VERIFY((recover = findItem(item, "recoverEncryptedChannel")));
        QVERIFY(!recover->property("enabled").toBool());
        controller.m_busy = false; emit controller.busyChanged();
        QVERIFY(!recover->property("enabled").toBool());
        name->setProperty("text", "Fresh encrypted group");
        QTRY_VERIFY(recover->property("enabled").toBool());
        QVERIFY(QMetaObject::invokeMethod(recover, "clicked"));
        auto *confirm = admin->findChild<QObject *>("serverAdministrationConfirmation");
        QVERIFY(confirm);
        QTRY_VERIFY(confirm->property("visible").toBool());
        QVERIFY(confirm->property("explanation").toString().contains("No old keys or history transfer"));
        controller.m_state.insert("server", "another-server"); emit controller.stateChanged();
        QTRY_VERIFY(!confirm->property("visible").toBool());
        controller.recoveries()->replace({{{"id", "committer-route"}, {"epoch", 9}, {"committerAvailable", true}}});
        QTest::qWait(50);
        auto *unavailable = findItem(item, "recoverEncryptedChannel");
        QVERIFY(unavailable);
        QVERIFY(!unavailable->property("visible").toBool());
        controller.m_state.insert("canRecover", false); emit controller.stateChanged();
        QTest::qWait(50);
        QVERIFY(!findItem(item, "recoverEncryptedChannel"));
        controller.m_recoveries.replace({{{"id", "private"}}});
        controller.hideWhileLocking();
        QCOMPARE(controller.recoveries()->rowCount(), 0);
    }
    void profileRolePresentationTracksModelChanges() {
        QTemporaryDir state;
        Controller controller(state.path(), QStringLiteral(CORDS_TEST_MIGRATIONS), {});
        QTRY_VERIFY_WITH_TIMEOUT(!controller.state().isEmpty(), 5000);
        controller.m_poll.stop();
        QQmlEngine engine;
        QQmlComponent component(&engine, QUrl::fromLocalFile(QStringLiteral(CORDS_QML_DIR) + "/AccountCard.qml"));
        QScopedPointer<QObject> card(component.createWithInitialProperties({{"desktop", QVariant::fromValue(&controller)}, {"account", "person"}}));
        QVERIFY2(card, qPrintable(component.errorString()));
        controller.members()->replace({{{"id", "person"}, {"roles", QStringList{"low", "high"}}}});
        controller.roles()->replace({{{"id", "low"}, {"name", "Low"}, {"priority", 1}}, {{"id", "high"}, {"name", "High"}, {"priority", 9}}});
        auto roles = [&card] { return card->property("visibleRoles").value<QJSValue>().toVariant().toList(); };
        QTRY_COMPARE(roles().size(), 2);
        QCOMPARE(roles().first().toMap().value("id").toString(), "high");
        controller.roles()->replace({{{"id", "low"}, {"name", "Renamed"}, {"color", "#ffffff"}, {"priority", 12}}, {{"id", "high"}, {"name", "High"}, {"priority", 9}}});
        QTRY_COMPARE(roles().first().toMap().value("name").toString(), "Renamed");
        QCOMPARE(roles().first().toMap().value("color").toString(), "#ffffff");
        controller.members()->replace({{{"id", "person"}, {"roles", QStringList{"high"}}}});
        QTRY_COMPARE(roles().size(), 1);
        QCOMPARE(roles().first().toMap().value("id").toString(), "high");
        controller.roles()->replace({});
        QTRY_VERIFY(roles().isEmpty());
    }
    void profileRoleControlsRequireFreshExactTargetActions() {
        QTemporaryDir state;
        Controller controller(state.path(), QStringLiteral(CORDS_TEST_MIGRATIONS), {});
        QTRY_VERIFY_WITH_TIMEOUT(!controller.state().isEmpty(), 5000);
        controller.m_poll.stop();
        controller.m_busy = true;
        controller.m_state = {{"account", "actor"}, {"server", "server"}, {"revision", 9}, {"rolesActive", true},
            {"profile", QVariantMap{{"account", "person"}, {"name", "Profile preview"}}},
            {"roleTarget", QVariantMap{{"account", "person"}, {"revision", 9}, {"loaded", true}, {"assigned", QStringList{"low"}}, {"assignable", QStringList{"high"}}, {"removable", QStringList{"low"}}}}};
        controller.roles()->replace({{{"id", "high"}, {"name", "Helpers"}, {"priority", 20}, {"color", "#88ccaa"}},
            {{"id", "low"}, {"name", "An exceptionally long role name that should wrap safely in a narrow profile"}, {"priority", 10}, {"color", "#88aacc"}}});
        QQmlEngine engine;
        QQuickWindow window; window.resize(760, 720); window.show();
        QQmlComponent component(&engine, QUrl::fromLocalFile(QStringLiteral(CORDS_QML_DIR) + "/AccountCard.qml"));
        QScopedPointer<QObject> card(component.createWithInitialProperties({{"desktop", QVariant::fromValue(&controller)}, {"account", "person"}, {"parent", QVariant::fromValue(window.contentItem())}}));
        QVERIFY2(card, qPrintable(component.errorString()));
        QVERIFY(QMetaObject::invokeMethod(card.data(), "open"));
        auto *add = card->findChild<QQuickItem *>("profileAddRole");
        QVERIFY(add);
        QTRY_VERIFY(add->isVisible());
        QVERIFY(!add->isEnabled());
        auto *selector = card->findChild<QObject *>("profileRoleSelector");
        QVERIFY(selector);
        controller.m_busy = false; emit controller.busyChanged();
        QTRY_VERIFY(add->isEnabled());
        QVERIFY(QMetaObject::invokeMethod(add, "clicked"));
        QTRY_VERIFY(selector->property("visible").toBool());
        auto *search = card->findChild<QObject *>("profileRoleSearch");
        QVERIFY(search);
        search->setProperty("text", "Helpers");
        QCOMPARE(card->property("availableRoles").value<QJSValue>().toVariant().toList().size(), 1);
        QVERIFY(QMetaObject::invokeMethod(selector, "close"));
        QTRY_VERIFY(card->property("opened").toBool());
        QTest::qWait(150);
        QVERIFY(window.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/profile-inline-roles.png"));
        auto target = controller.m_state.value("roleTarget").toMap();
        target["assignable"] = QStringList{}; target["removable"] = QStringList{};
        controller.m_state["roleTarget"] = target; emit controller.stateChanged();
        QTRY_VERIFY(!add->isVisible());
        QVERIFY(card->property("roleActionsLoaded").toBool());
        QCOMPARE(card->property("visibleRoles").value<QJSValue>().toVariant().toList().size(), 1);
        target["assignable"] = QStringList{"high"}; target["removable"] = QStringList{"low"};
        controller.m_state["roleTarget"] = target; controller.m_state["revision"] = 10; emit controller.stateChanged();
        QTRY_VERIFY(!card->property("roleActionsLoaded").toBool());
        QVERIFY(!add->isVisible());
        controller.m_state["revision"] = 9; target["account"] = "different-person";
        controller.m_state["roleTarget"] = target; emit controller.stateChanged();
        QVERIFY(!card->property("roleActionsLoaded").toBool());
        QVERIFY(!add->isVisible());
        controller.m_state["server"] = "other"; emit controller.stateChanged();
        QTRY_VERIFY(!card->property("visible").toBool());
        QVERIFY(!selector->property("visible").toBool());
        // A full many-role card must remain bounded and scroll on a small window.
        QList<QVariantMap> many;
        QStringList assigned;
        for (int i = 0; i < 32; ++i) {
            const auto id = QString("role-%1").arg(i);
            assigned.push_back(id);
            many.push_back({{"id", id}, {"name", i % 3 ? QString("Team %1").arg(i) : QString("An exceptionally long community role label %1").arg(i)},
                {"priority", i}, {"color", i % 2 ? "#88bbcc" : "#bb88cc"}});
        }
        controller.m_busy = true; emit controller.busyChanged();
        controller.roles()->replace(many);
        controller.m_state["roleTarget"] = QVariantMap{{"loaded", true}, {"account", "person"}, {"revision", 9}, {"assigned", assigned}, {"assignable", QStringList{}}, {"removable", QStringList{}}};
        emit controller.stateChanged();
        window.resize(380, 520);
        QVERIFY(QMetaObject::invokeMethod(card.data(), "open"));
        QTRY_VERIFY(card->property("opened").toBool());
        QTRY_COMPARE(card->property("visibleRoles").value<QJSValue>().toVariant().toList().size(), 32);
        QCOMPARE(card->property("visibleRoles").value<QJSValue>().toVariant().toList().first().toMap().value("id").toString(), "role-31");
        QTRY_VERIFY(card->property("contentHeight").toReal() > card->property("height").toReal());
        QVERIFY(card->property("height").toReal() <= window.height() - 24);
        QVERIFY(card->property("width").toReal() <= window.width() - 24);
        QTest::qWait(150);
        QVERIFY(window.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/profile-many-roles-narrow.png"));
    }
    void roleEditorFollowsReviewedAccountAndServer() {
        QTemporaryDir state;
        Controller controller(state.path(), QStringLiteral(CORDS_TEST_MIGRATIONS), {});
        QTRY_VERIFY_WITH_TIMEOUT(!controller.state().isEmpty(), 5000);
        controller.m_poll.stop();
        controller.m_state = {{"canCreateRoles", true}, {"canRoles", true}, {"revision", 7}, {"account", "first-account"}, {"server", "first-server"}};
        QQmlEngine engine;
        QQuickWindow window; window.resize(800, 780); window.show();
        QQmlComponent component(&engine, QUrl::fromLocalFile(QStringLiteral(CORDS_QML_DIR) + "/RoleEditor.qml"));
        QScopedPointer<QObject> editor(component.createWithInitialProperties({{"desktop", QVariant::fromValue(&controller)}, {"parent", QVariant::fromValue(window.contentItem())}}));
        QVERIFY2(editor, qPrintable(component.errorString()));
        controller.roles()->replace({{{"id", "custom-role"}, {"editable", true}, {"deletable", true}}});
        const QVariantMap role{{"id", "custom-role"}, {"name", "Guides"}, {"color", "#80b5db"}, {"permissions", QStringList{}}};
        for (const auto &scopeKey : {QString("account"), QString("server")}) {
            for (const auto &confirmationName : {QString("deleteRoleConfirmation"), QString("discardRoleConfirmation")}) {
                QVERIFY(QMetaObject::invokeMethod(editor.data(), "edit", Q_ARG(QVariant, role), Q_ARG(QVariant, true)));
                QTRY_VERIFY(editor->property("visible").toBool());
                QVERIFY(editor->property("canEdit").toBool());
                auto *confirmation = editor->findChild<QObject *>(confirmationName);
                QVERIFY(confirmation);
                QVERIFY(confirmation->property("operation").value<QJSValue>().isCallable());
                QVERIFY(QMetaObject::invokeMethod(confirmation, "open"));
                QTRY_VERIFY(confirmation->property("visible").toBool());
                controller.m_state[scopeKey] = controller.m_state[scopeKey].toString() + "-changed";
                emit controller.stateChanged();
                QTRY_VERIFY(!editor->property("visible").toBool());
                QTRY_VERIFY(!confirmation->property("visible").toBool());
                QVERIFY(!editor->property("canEdit").toBool());
                QVERIFY(editor->property("draft").value<QJSValue>().toVariant().toMap().isEmpty());
                QVERIFY(!confirmation->property("operation").value<QJSValue>().isCallable());
            }
        }
        QVERIFY(QMetaObject::invokeMethod(editor.data(), "edit", Q_ARG(QVariant, role), Q_ARG(QVariant, true)));
        QTRY_VERIFY(editor->property("visible").toBool());
        controller.m_state["revision"] = 8;
        emit controller.stateChanged();
        QVERIFY(QMetaObject::invokeMethod(editor.data(), "save"));
        QVERIFY(!editor->property("submitting").toBool());
        QVERIFY(QMetaObject::invokeMethod(editor.data(), "removeRole"));
        QVERIFY(!editor->property("submitting").toBool());
        auto builtin = role;
        builtin["id"] = "builtin:default";
        QVERIFY(QMetaObject::invokeMethod(editor.data(), "edit", Q_ARG(QVariant, builtin), Q_ARG(QVariant, true)));
        QVERIFY(editor->findChild<QObject *>("roleName")->property("readOnly").toBool());
        QVERIFY(!editor->findChild<QObject *>("rolePriority")->property("enabled").toBool());
        QVERIFY(!editor->findChild<QObject *>("deleteRole")->property("visible").toBool());
        QVERIFY(QMetaObject::invokeMethod(editor.data(), "close"));
    }
    void administrationDraftsFollowReviewedContext() {
        QTemporaryDir state;
        Controller controller(state.path(), QStringLiteral(CORDS_TEST_MIGRATIONS), {});
        QTRY_VERIFY_WITH_TIMEOUT(!controller.state().isEmpty(), 5000);
        controller.m_poll.stop();
        controller.m_state = {{"account", "first-account"}, {"server", "first-server"}};
        QQmlEngine engine;
        QQmlComponent component(&engine, QUrl::fromLocalFile(QStringLiteral(CORDS_QML_DIR) + "/AdminPane.qml"));
        QScopedPointer<QObject> admin(component.createWithInitialProperties({{"desktop", QVariant::fromValue(&controller)}}));
        QVERIFY2(admin, qPrintable(component.errorString()));
        QQuickWindow window; window.resize(1180, 760); window.show();
        auto *item = qobject_cast<QQuickItem *>(admin.data());
        item->setParentItem(window.contentItem()); item->setSize(window.size());
        auto *confirmation = admin->findChild<QObject *>("serverAdministrationConfirmation");
        QVERIFY(confirmation);
        const QStringList fields{"ownerCode", "successorAccount", "designation", "targetDevice", "replacementName"};
        for (const auto &scopeKey : {QString("server"), QString("account")}) {
            for (const auto &field : fields) {
                auto *input = admin->findChild<QObject *>(field);
                QVERIFY(input);
                input->setProperty("text", "private-reviewed-value");
            }
            QVERIFY(QMetaObject::invokeMethod(confirmation, "open"));
            QTRY_VERIFY(admin->property("modalOpen").toBool());
            controller.m_state[scopeKey] = "changed-" + scopeKey;
            emit controller.stateChanged();
            QTRY_VERIFY(!admin->property("modalOpen").toBool());
            for (const auto &field : fields)
                QCOMPARE(admin->findChild<QObject *>(field)->property("text").toString(), QString());
        }
        auto *target = admin->findChild<QObject *>("targetDevice");
        controller.channels()->replace({{{"id", "picker-channel"}, {"canRoster", true}}});
        controller.devices()->replace({{{"id", "first"}, {"account", "member"}},
                                       {{"id", "second"}, {"account", "member"}}});
        admin->setProperty("route", "picker-channel");
        auto *picker = admin->findChild<QObject *>("rosterDevicePicker");
        QVERIFY(picker);
        QTRY_COMPARE(picker->property("count").toInt(), 2);
        QVERIFY(QMetaObject::invokeMethod(picker, "activated", Q_ARG(int, 1)));
        QCOMPARE(target->property("text").toString(), QString("second"));
        target->setProperty("text", "previous-channel-device");
        QVERIFY(QMetaObject::invokeMethod(confirmation, "open"));
        admin->setProperty("route", "different-channel");
        QTRY_VERIFY(!admin->property("modalOpen").toBool());
        QCOMPARE(target->property("text").toString(), QString());
        item->setParentItem(nullptr);
    }
    void serverProfileDraftSurvivesConcurrentRefresh() {
        QTemporaryDir state;
        Controller controller(state.path(), QStringLiteral(CORDS_TEST_MIGRATIONS), {});
        QTRY_VERIFY_WITH_TIMEOUT(!controller.state().isEmpty(), 5000);
        controller.m_poll.stop();
        QVariantMap profile{{"supported", true}, {"loaded", true}, {"canEdit", true}, {"revision", 3}, {"name", "Community"}, {"description", "Original"}};
        controller.m_state = {{"server", "test-server"}, {"admission", "active"}, {"serverProfile", profile}};
        QQmlEngine engine;
        QQmlComponent component(&engine, QUrl::fromLocalFile(QStringLiteral(CORDS_QML_DIR) + "/ServerProfileForm.qml"));
        QScopedPointer<QObject> form(component.createWithInitialProperties({{"desktop", QVariant::fromValue(&controller)}}));
        QVERIFY2(form, qPrintable(component.errorString()));
        auto *name = form->findChild<QObject *>("serverProfileName");
        auto *background = form->findChild<QObject *>("serverProfileBackground");
        auto *save = form->findChild<QQuickItem *>("saveServerProfile");
        QVERIFY(name && save && background);
        background->setProperty("text", "#12345g");
        QVERIFY(form->property("dirty").toBool());
        QVERIFY(!save->isEnabled());
        background->setProperty("text", "#205566");
        QVERIFY(save->isEnabled());
        name->setProperty("text", "Draft name");
        QVERIFY(form->property("dirty").toBool());
        QVERIFY(save->isEnabled());
        profile["revision"] = 4;
        profile["name"] = "Remote name";
        controller.m_state["serverProfile"] = profile;
        emit controller.stateChanged();
        QCOMPARE(name->property("text").toString(), QString("Draft name"));
        QCOMPARE(background->property("text").toString(), QString("#205566"));
        QVERIFY(!save->isEnabled());
        QVERIFY(QMetaObject::invokeMethod(form.data(), "reset"));
        QCOMPARE(name->property("text").toString(), QString("Remote name"));
        QVERIFY(!form->property("dirty").toBool());
        QCOMPARE(background->property("text").toString(), QString("#314452"));
        name->setProperty("text", "Private unsaved draft");
        controller.m_state["account"] = "different-local-account";
        emit controller.stateChanged();
        QCOMPARE(name->property("text").toString(), QString("Remote name"));
        QVERIFY(!form->property("dirty").toBool());
    }
    void nativeAvatarCropPreview() {
        QQmlEngine engine;
        QQmlComponent component(&engine, QUrl::fromLocalFile(QStringLiteral(CORDS_QML_DIR) + "/AvatarEditor.qml"));
        QScopedPointer<QObject> editor(component.create());
        QVERIFY2(editor, qPrintable(component.errorString()));
        QQuickWindow window; window.resize(680, 640); window.show();
        QVERIFY(editor->setProperty("parent", QVariant::fromValue(window.contentItem())));
        QFile fixture(QStringLiteral(CORDS_TEST_IMAGE));
        QVERIFY(fixture.open(QIODevice::ReadOnly));
        const QString image = "data:image/jxl;base64," + QString::fromLatin1(fixture.readAll().toBase64());
        editor->setProperty("draft", QVariantMap{{"id", "local-crop-fixture"}, {"image", image}, {"width", 100}, {"height", 100}});
        QTRY_VERIFY(editor->property("visible").toBool());
        auto *zoom = editor->findChild<QObject *>("avatarCropZoom");
        auto *preview = editor->findChild<QObject *>("avatarCropPreview");
        QVERIFY(zoom && preview);
        zoom->setProperty("value", 2.0);
        QCOMPARE(preview->property("zoom").toDouble(), 2.0);
        editor->setProperty("centerX", 0.0);
        QVERIFY(QMetaObject::invokeMethod(editor.data(), "constrain"));
        QCOMPARE(editor->property("centerX").toDouble(), 0.25);
        auto *decoded = preview->findChild<JxlImage *>("avatarPlayback");
        QVERIFY(decoded);
        QTRY_VERIFY_WITH_TIMEOUT(decoded->ready(), 90000);
        QVERIFY(decoded->error().isEmpty());
        // The crop must retain a pointer drag even when its enclosing dialog
        // scrolls. Exercise actual pointer events, not only property changes.
        auto *previewItem = qobject_cast<QQuickItem *>(preview);
        QVERIFY(previewItem);
        window.resize(680, 520);
        window.raise(); window.requestActivate();
        QTest::qWait(100);
        for (const double scale : {2.0, 4.0}) {
            zoom->setProperty("value", scale);
            editor->setProperty("centerX", 0.5);
            editor->setProperty("centerY", 0.5);
            const auto start = previewItem->mapToScene(QPointF(previewItem->width() / 2, previewItem->height() / 2)).toPoint();
            QTest::mousePress(&window, Qt::LeftButton, Qt::NoModifier, start);
            for (int step = 1; step <= 10; ++step)
                QTest::mouseMove(&window, start + QPoint(step * 8, step * 6), 20);
            QTest::mouseRelease(&window, Qt::LeftButton, Qt::NoModifier, start + QPoint(80, 60));
            const double expectedX = 0.5 - 80.0 / previewItem->width() / scale;
            const double expectedY = 0.5 - 60.0 / previewItem->height() / scale;
            QVERIFY2(qAbs(editor->property("centerX").toDouble() - expectedX) < 0.01, "crop must follow the entire horizontal drag");
            QVERIFY2(qAbs(editor->property("centerY").toDouble() - expectedY) < 0.01, "crop must follow the entire vertical drag");
        }
        QTest::qWait(100);
        QVERIFY(window.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/ui-polish-avatar-crop.png"));
    }
    void accountPickerUsesRealVaultAuthentication() {
        QTemporaryDir state;
        Controller controller(state.path(), QStringLiteral(CORDS_TEST_MIGRATIONS), {});
        QTRY_VERIFY_WITH_TIMEOUT(!controller.state().isEmpty(), 5000);
        QQmlEngine engine;
        QQmlComponent component(&engine, QUrl::fromLocalFile(QStringLiteral(CORDS_QML_DIR) + "/AccountPicker.qml"));
        QScopedPointer<QObject> picker(component.createWithInitialProperties({{"desktop", QVariant::fromValue(&controller)}}));
        QVERIFY2(picker, qPrintable(component.errorString()));
        auto *item = qobject_cast<QQuickItem *>(picker.data());
        QVERIFY(item);
        QQuickWindow window; window.resize(1180, 760);
        item->setParentItem(window.contentItem()); item->setSize(window.size()); window.show();
        auto *password = picker->findChild<QQuickItem *>("accountPassword");
        auto *submit = picker->findChild<QQuickItem *>("accountSubmit");
        auto *add = picker->findChild<QQuickItem *>("addAccountTile");
        auto *nickname = picker->findChild<QObject *>("accountNickname");
        QVERIFY(password && submit && add && nickname);
        QVERIFY(!password->isVisible() && !submit->isVisible());
        QTest::qWait(100);
        QVERIFY(window.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/picker-empty.png"));
        QTest::mouseClick(&window, Qt::LeftButton, Qt::NoModifier, add->mapToScene(QPointF(60, 60)).toPoint());
        QTRY_VERIFY(password->isVisible());
        nickname->setProperty("text", "First local identity");
        password->setProperty("text", "Mango Lantern selector acceptance 83");
        auto *confirmation = picker->findChild<QObject *>("accountConfirmation");
        QVERIFY(confirmation);
        auto *overridePolicy = picker->findChild<QObject *>("ignoreWeakPasswords");
        QVERIFY(overridePolicy);
        QCOMPARE(overridePolicy->property("text").toString(), QString("Ignore weak passwords"));
        for (const QString &weak : {QString(), QString("x"), QString("password")}) {
            password->setProperty("text", weak);
            confirmation->setProperty("text", weak);
            overridePolicy->setProperty("checked", false);
            QVERIFY(!submit->isEnabled());
            overridePolicy->setProperty("checked", true);
            QVERIFY(submit->isEnabled());
            confirmation->setProperty("text", weak + "mismatch");
            QVERIFY(!submit->isEnabled());
        }
        overridePolicy->setProperty("checked", false);
        password->setProperty("text", "Mango Lantern selector acceptance 83");
        confirmation->setProperty("text", "Mango Lantern selector acceptance 83");
        QVERIFY(submit->isEnabled());
        QVERIFY(QMetaObject::invokeMethod(submit, "clicked"));
        QTRY_VERIFY_WITH_TIMEOUT(!controller.busy(), 10000);
        QVERIFY2(controller.state().value("unlocked").toBool(), qPrintable(controller.state().value("error").toString()));
        const auto first = controller.state().value("account").toString();
        QCOMPARE(password->property("text").toString(), QString());
        controller.lockAccount(false);
        QTRY_VERIFY_WITH_TIMEOUT(!controller.busy(), 10000);
        QVERIFY(QMetaObject::invokeMethod(picker.data(), "resetSelection"));
        QVERIFY(!password->isVisible() && !submit->isVisible());
        QCOMPARE(controller.accounts()->rowCount(), 1);
        QVERIFY(QMetaObject::invokeMethod(picker.data(), "selectIdentity", Q_ARG(QVariant, first), Q_ARG(QVariant, QString("First local identity"))));
        QTRY_VERIFY(password->hasActiveFocus());
        QVERIFY(!controller.state().value("unlocked").toBool());
        password->setProperty("text", "wrong password");
        QTest::keyClick(&window, Qt::Key_Return);
        QTRY_VERIFY_WITH_TIMEOUT(!controller.busy(), 10000);
        QVERIFY(!controller.state().value("error").toString().isEmpty());
        QCOMPARE(picker->property("selectedAccount").toString(), first);
        QVERIFY(password->isVisible());
        password->setProperty("text", "Mango Lantern selector acceptance 83");
        QTest::keyClick(&window, Qt::Key_Return);
        QTRY_VERIFY_WITH_TIMEOUT(!controller.busy(), 10000);
        QVERIFY(controller.state().value("unlocked").toBool());
        controller.lockAccount(false); QTRY_VERIFY(!controller.busy());
        controller.createAccount("Second local identity", "Mango Lantern selector second 27", false);
        QTRY_VERIFY_WITH_TIMEOUT(!controller.busy(), 10000);
        QVERIFY(controller.state().value("unlocked").toBool());
        const auto second = controller.state().value("account").toString();
        QVERIFY(first != second);
        controller.lockAccount(false); QTRY_VERIFY(!controller.busy());
        QVERIFY(QMetaObject::invokeMethod(picker.data(), "resetSelection"));
        QCOMPARE(controller.accounts()->rowCount(), 2);
        QTest::qWait(100);
        QVERIFY(window.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/picker-multiple.png"));
        QVERIFY(QMetaObject::invokeMethod(picker.data(), "selectIdentity", Q_ARG(QVariant, second), Q_ARG(QVariant, QString("Second local identity"))));
        QTRY_VERIFY(password->hasActiveFocus());
        window.resize(680, 520); item->setSize(window.size()); QTest::qWait(150);
        QTRY_VERIFY(submit->mapToScene(QPointF(0, submit->height())).y() <= window.height());
        QVERIFY(window.grabWindow().save(QStringLiteral(CORDS_TEST_OUTPUT) + "/picker-selected-narrow.png"));
        QTest::keyClick(&window, Qt::Key_Escape);
        QTRY_VERIFY(!password->isVisible() && !submit->isVisible());
        QCOMPARE(picker->property("selectedAccount").toString(), QString());
        item->setParentItem(nullptr);
    }
    void historyRowsKeepPersistentAnchorsAcrossPrependAndPrune() {
        Rows rows;
        const auto page = [](int first, int count) {
            QList<QVariantMap> result;
            for (int index = first; index < first + count; ++index)
                result.append({{"id", QString::number(index)}, {"body", QStringLiteral("Message %1").arg(index)}});
            return result;
        };
        rows.replace(page(200, 100));
        QPersistentModelIndex anchor(rows.index(25));
        rows.replace(page(100, 200));
        QVERIFY(anchor.isValid());
        QCOMPARE(anchor.row(), 125);
        QCOMPARE(anchor.data(Qt::UserRole).toMap().value("id").toString(), "225");
        rows.replace(page(0, 300));
        QCOMPARE(anchor.row(), 225);
        rows.replace(page(100, 300));
        QCOMPARE(anchor.row(), 125);
        auto changed = page(100, 300);
        changed[125]["body"] = "Updated presentation";
        rows.replace(changed);
        QVERIFY(anchor.isValid());
        QCOMPARE(anchor.data(Qt::UserRole).toMap().value("body").toString(), "Updated presentation");
        QCOMPARE(rows.indexOf("225"), 125);
        rows.replace(page(400, 100));
        QVERIFY(!anchor.isValid());
        rows.replace({});
        QCOMPARE(rows.rowCount(), 0);
    }
    void pendingNetworkLockClearsViewAndReopensVault() {
        QTemporaryDir state;
        QVERIFY(state.isValid());
        Controller controller(state.path(), QStringLiteral(CORDS_TEST_MIGRATIONS), {});
        QTRY_VERIFY_WITH_TIMEOUT(!controller.state().isEmpty(), 5000);
        controller.createAccount("Native controller", "Mango Lantern interrupted TLS 57", false);
        QTRY_VERIFY_WITH_TIMEOUT(!controller.busy(), 10000);
        QVERIFY2(controller.state().value("unlocked").toBool(), qPrintable(controller.state().value("error").toString()));
        const auto account = controller.state().value("account").toString();
        QTcpServer server;
        QVERIFY(server.listen(QHostAddress::LocalHost));
        controller.trustServer(QStringLiteral("https://127.0.0.1:%1").arg(server.serverPort()));
        QTRY_VERIFY_WITH_TIMEOUT(server.hasPendingConnections(), 5000);
        auto *peer = server.nextPendingConnection();
        QVERIFY(peer);
        QQuickWindow window;
        PlatformEvents events(controller, window);
#ifdef Q_OS_WIN
        MSG event{};
        event.hwnd = reinterpret_cast<HWND>(window.winId());
        event.message = WM_WTSSESSION_CHANGE;
        event.wParam = WTS_SESSION_LOCK;
        qintptr result = 0;
        QVERIFY(!events.nativeEventFilter("windows_generic_MSG", &event, &result));
#else
        controller.platformLock(false);
#endif
        // Presentation disappears synchronously, before the Rust completion.
        QVERIFY(!controller.state().value("unlocked").toBool());
        QCOMPARE(controller.messages()->rowCount(), 0);
        QCOMPARE(controller.servers()->rowCount(), 0);
        QCOMPARE(controller.members()->rowCount(), 0);
        QTRY_VERIFY_WITH_TIMEOUT(!controller.busy(), 2000);
        QVERIFY2(controller.state().value("error").toString().isEmpty(), qPrintable(controller.state().value("error").toString()));
        QCOMPARE(controller.accounts()->rowCount(), 1);
        controller.unlockAccount(account, "Mango Lantern interrupted TLS 57");
        QTRY_VERIFY_WITH_TIMEOUT(!controller.busy(), 10000);
        QVERIFY(controller.state().value("unlocked").toBool());
        QCOMPARE(controller.state().value("account").toString(), account);
        peer->close();
    }
};
QTEST_MAIN(ControllerTest)
#include "tst_controller.moc"
