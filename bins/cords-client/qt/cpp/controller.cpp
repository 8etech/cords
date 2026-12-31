#include "controller.h"
#include <QBuffer>
#include <QClipboard>
#include <QImage>
#include <QMimeData>
#include <QDir>
#include <QGuiApplication>
#include <QHostAddress>
#include <QRegularExpression>
#include <QSaveFile>
#include <QUuid>
#include <limits>
#include <stdexcept>

namespace {
rust::String rs(const QString &text) { const auto bytes = text.toUtf8(); return {bytes.constData(), static_cast<size_t>(bytes.size())}; }
QString qs(const rust::String &text) { return QString::fromUtf8(text.data(), static_cast<qsizetype>(text.size())); }
QStringList strings(const rust::Vec<rust::String> &values) { QStringList result; for (const auto &value : values) result.push_back(qs(value)); return result; }
rust::Vec<rust::String> rustStrings(const QStringList &values) { rust::Vec<rust::String> result; for (const auto &value : values) result.push_back(rs(value)); return result; }
template<class RowsType, class Convert> QList<QVariantMap> rows(const RowsType &values, Convert convert) {
    QList<QVariantMap> result; result.reserve(static_cast<qsizetype>(values.size()));
    for (const auto &value : values) result.push_back(convert(value)); return result;
}
QVariantMap profile(const cords::Profile &p) { return {{"account", qs(p.account)}, {"name", qs(p.name)}, {"image", qs(p.image)}, {"shape", qs(p.shape)}, {"heads", strings(p.heads)}, {"conflicts", strings(p.conflicts)}, {"pending", qs(p.pending)}}; }
QVariantMap preferences(const cords::Preferences &p) { return {{"name", qs(p.name)}, {"theme", qs(p.theme)}, {"compact", p.compact}, {"textScalePercent", p.text_scale_percent}, {"serverIconSize", p.server_icon_size}, {"reducedMotion", p.reduced_motion}, {"disableAnimations", p.disable_animations}, {"showMembers", p.show_members}, {"autoLockMinutes", p.auto_lock_minutes}, {"genericize", p.genericize}, {"hideName", p.hide_name}, {"lockOnSuspend", p.lock_on_suspend}, {"lockOnOsLock", p.lock_on_os_lock}, {"notifications", p.notifications}, {"notificationPreviews", p.notification_previews}, {"linkPreviews", p.link_previews}, {"doNotDisturb", p.do_not_disturb}}; }
}

Controller::Controller(QString statePath, QString migrations, QString ca, QObject *parent)
    : QObject(parent), m_desktop(cords::start_desktop(rs(statePath), rs(migrations), rs(ca))) {
    connect(&m_poll, &QTimer::timeout, this, &Controller::poll); m_poll.start(80);
}
void Controller::poll() {
    try {
        for (const auto &snapshot : m_desktop->take_updates()) apply(snapshot);
        pollActivity();
        pollInline();
        for (const auto &preview : m_desktop->take_previews()) {
            if (m_locking || !m_state.value("unlocked").toBool() ||
                m_state.value("account").toString() != qs(preview.account) ||
                m_state.value("server").toString() != qs(preview.server) ||
                m_state.value("route").toString() != qs(preview.route)) continue;
            if (!preview.text.empty()) {
                emit previewReady({}, qs(preview.text));
                continue;
            }
            if (!preview.width || !preview.height || preview.width > 1024 || preview.height > 1024 ||
                preview.rgba.size() != preview.width * preview.height * 4) continue;
            const QImage image(preview.rgba.data(), int(preview.width), int(preview.height), QImage::Format_RGBA8888);
            QBuffer buffer;
            if (!buffer.open(QIODevice::WriteOnly) || !image.save(&buffer, "PNG"))
                throw std::runtime_error("Could not display the verified image");
            emit previewReady(QStringLiteral("data:image/png;base64,") + QString::fromLatin1(buffer.data().toBase64()), {});
        }
        for (const auto &alert : m_desktop->take_alerts())
            if (!m_locking && m_state.value("unlocked").toBool()) emit notificationApproved(qs(alert.id), qs(alert.title), qs(alert.body));
    }
    catch (const std::exception &error) { m_state["error"] = QString::fromUtf8(error.what()); emit stateChanged(); }
}
void Controller::submit(const std::function<void()> &operation) {
    if (m_busy) { m_state["error"] = tr("An operation is still running. Wait for its result before retrying."); emit stateChanged(); return; }
    try { operation(); m_busy = true; emit busyChanged(); }
    catch (const std::exception &error) { m_state["error"] = QString::fromUtf8(error.what()); emit stateChanged(); }
}
void Controller::apply(const cords::Snapshot &s) {
    if (m_locking && s.unlocked) return;
    if (!s.unlocked) m_locking = false;
    if (m_state.value("unlocked").toBool() &&
        (!s.unlocked || m_state.value("account").toString() != qs(s.account))) { m_speakers.reset(); m_inputs.reset(); }
    const bool changed = !s.unlocked || m_state["account"].toString() != qs(s.account) ||
        m_state["server"].toString() != qs(s.server) || m_state["route"].toString() != qs(s.route);
    const bool previewsAllowed = cords::previews_allowed(s);
    if (changed || !previewsAllowed || !s.preferences.link_previews) m_titles.clear();
    if (changed || (!previewsAllowed && s.direct_focus.empty()) || (!s.preferences.link_previews && !m_inlineUrl.isEmpty())) releaseInline(m_inlineTarget);
    m_accounts.replace(rows(s.accounts, [](const auto &r) -> QVariantMap { return {{"id", qs(r.id)}, {"name", qs(r.name)}, {"avatar", qs(r.avatar)}, {"shape", qs(r.shape)}, {"xMilli", r.x_milli}, {"yMilli", r.y_milli}, {"zoomMilli", r.zoom_milli}}; }));
    m_servers.replace(rows(s.servers, [](const auto &r) -> QVariantMap { return {{"id", qs(r.id)}, {"name", r.name.empty() ? qs(r.origin) : qs(r.name)}, {"origin", qs(r.origin)}, {"image", qs(r.image)}, {"shape", qs(r.shape)}, {"state", qs(r.state)}, {"selected", r.selected}, {"archived", r.archived}, {"connected", r.connected}, {"error", qs(r.error)}, {"unread", r.unread}, {"unreadCount", QVariant::fromValue(r.unread_count)}, {"mentions", QVariant::fromValue(r.mentions)}}; }));
    const auto channels = rows(s.channels, [](const auto &r) -> QVariantMap {
        return {{"id", qs(r.id)}, {"name", qs(r.name)}, {"mode", qs(r.mode)}, {"epoch", QVariant::fromValue(r.epoch)},
                {"unread", QVariant::fromValue(r.unread)}, {"mentions", QVariant::fromValue(r.mentions)},
                {"firstUnread", qs(r.first_unread)}, {"firstMention", qs(r.first_mention)}, {"lastUnread", qs(r.last_unread)}, {"savedPlace", qs(r.saved_place)}, {"favorite", r.favorite},
                {"joined", r.joined}, {"retired", r.retired}, {"acknowledgement", r.acknowledgement},
                {"canManage", r.can_manage}, {"canRoster", r.can_roster}, {"canRetire", r.can_retire},
                {"canReplace", r.can_replace}, {"permissionsKnown", r.permissions_known},
                {"canViewChannel", r.can_view_channel}, {"canReadMessages", r.can_read_messages},
                {"canSendMessages", r.can_send_messages}};
    });
    m_channels.replace(channels);
    QList<QVariantMap> navigation;
    QHash<QString, QVariantMap> pending;
    for (const auto &row : channels) {
        if (row["favorite"].toBool()) navigation.append(row);
        else pending.insert(row["id"].toString(), row);
    }
    auto appendRow = [&](const QString &id) {
        if (pending.contains(id)) navigation.append(pending.take(id));
    };
    for (const auto &id : s.loose) appendRow(qs(id));
    QVariantList categories;
    for (const auto &group : s.categories) {
        const auto ids = strings(group.routes);
        categories.append(QVariantMap{{"id", qs(group.id)}, {"name", qs(group.name)}, {"routes", ids}});
        qulonglong unread = 0, mentions = 0;
        QList<QVariantMap> children;
        for (const auto &id : ids) {
            if (!pending.contains(id)) continue;
            const auto child = pending.take(id);
            unread += child["unread"].toULongLong();
            mentions += child["mentions"].toULongLong();
            children.append(child);
        }
        if (children.isEmpty()) continue;
        navigation.append(QVariantMap{{"id", "group/" + qs(group.id)}, {"category", qs(group.id)},
            {"name", qs(group.name)}, {"collapsed", group.collapsed}, {"unread", unread}, {"mentions", mentions}});
        if (!group.collapsed) navigation.append(children);
    }
    for (const auto &row : channels) appendRow(row["id"].toString());
    m_navigation.replace(navigation);
    m_messages.replace(rows(s.messages, [](const auto &r) -> QVariantMap {
        QVariantList attachments;
        for (const auto &attachment : r.attachments)
            attachments.append(QVariantMap{{"id", qs(attachment.id)}, {"name", qs(attachment.name)},
                                            {"size", QVariant::fromValue(attachment.size)}, {"media", qs(attachment.media)}});
        QVariantList reactions;
        for (const auto &reaction : r.reactions)
            reactions.append(QVariantMap{{"emoji", qs(reaction.emoji)}, {"count", reaction.count}, {"mine", reaction.mine}});
        return {{"id", qs(r.id)}, {"account", qs(r.account)}, {"author", qs(r.author)},
                {"link", qs(r.link)}, {"edited", r.edited}, {"deleted", r.deleted}, {"pinned", r.pinned}, {"actionable", r.actionable},
                {"reply", qs(r.reply)}, {"mention", qs(r.mention)}, {"mentionName", qs(r.mention_name)},
                {"reactions", reactions},
                {"body", qs(r.body)}, {"timestamp", QVariant::fromValue(r.timestamp)},
                {"transmission", qs(r.transmission)}, {"attachments", attachments}};
    }));
    m_members.replace(rows(s.members, [](const auto &r) -> QVariantMap { return {{"id", qs(r.id)}, {"name", qs(r.name)}, {"roles", strings(r.roles)}, {"group", qs(r.group)}, {"color", qs(r.color)}}; }));
    m_devices.replace(rows(s.devices, [](const auto &r) -> QVariantMap { return {{"id", qs(r.id)}, {"account", qs(r.account)}, {"name", qs(r.name)}, {"generation", QVariant::fromValue(r.generation)}}; }));
    m_requests.replace(rows(s.requests, [](const auto &r) -> QVariantMap { return {{"id", qs(r.id)}, {"account", qs(r.account)}, {"name", qs(r.name)}, {"status", qs(r.state)}, {"hasProfile", r.has_profile}, {"requestedAt", QVariant::fromValue(r.requested_at)}}; }));
    m_roles.replace(rows(s.roles, [](const auto &r) -> QVariantMap { return {{"id", qs(r.id)}, {"name", qs(r.name)}, {"color", qs(r.color)}, {"description", qs(r.description)}, {"priority", r.priority}, {"permissions", strings(r.permissions)}, {"mentionable", r.mentionable}, {"editable", r.editable}, {"deletable", r.deletable}, {"memberCount", QVariant::fromValue(r.member_count)}}; }));
    m_recoveries.replace(rows(s.recoveries, [](const auto &r) -> QVariantMap { return {{"id", qs(r.id)}, {"epoch", QVariant::fromValue(r.epoch)}, {"revision", QVariant::fromValue(r.revision)}, {"committerAvailable", r.committer_available}}; }));
    m_audit.replace(rows(s.audit, [](const auto &r) -> QVariantMap { return {{"id", QVariant::fromValue(r.revision)}, {"actor", qs(r.actor)}, {"operation", qs(r.operation)}, {"target", qs(r.target)}, {"timestamp", QVariant::fromValue(r.timestamp)}}; }));
    m_notifications.replace(rows(s.notifications, [](const auto &r) -> QVariantMap { return {{"id", qs(r.id)}, {"label", qs(r.label)}, {"body", qs(r.body)}}; }));
    QVariantMap people;
    for (const auto &person : s.people)
        people.insert(qs(person.id), QVariantMap{{"name", qs(person.name)}, {"image", qs(person.image)}, {"shape", qs(person.shape)}});
    m_state = {{"people", people}, {"presentationError", qs(s.presentation_error)}, {"directoryLoaded", s.directory_loaded},
        {"channelOverrides", qs(s.channel_overrides)},
        {"unlocked", s.unlocked}, {"legacy", s.legacy}, {"account", qs(s.account)}, {"device", qs(s.device)},
        {"server", qs(s.server)}, {"origin", qs(s.origin)}, {"ownership", qs(s.ownership)}, {"admission", qs(s.admission)}, {"joinPolicy", strings(s.join_policy)},
        {"route", qs(s.route)}, {"error", qs(s.error)}, {"notice", qs(s.notice)}, {"connected", s.connected},
        {"joinOrigin", qs(s.join_origin)}, {"joinName", qs(s.join_name)}, {"joinServerId", qs(s.join_server_id)},
        {"joinOwnership", qs(s.join_ownership)}, {"joinTlsKey", qs(s.join_tls_key)},
        {"joinDescription", qs(s.join_description)}, {"joinOwner", qs(s.join_owner)},
        {"joinCertificateTrust", qs(s.join_certificate_trust)},
        {"deployment", QVariantMap{{"host", qs(s.deployment.host)}, {"port", s.deployment.port},
            {"algorithm", qs(s.deployment.algorithm)}, {"fingerprint", qs(s.deployment.fingerprint)},
            {"previous", qs(s.deployment.previous)}, {"architecture", qs(s.deployment.architecture)},
            {"distribution", qs(s.deployment.distribution)}, {"distributionLike", qs(s.deployment.distribution_like)},
            {"distributionVersion", qs(s.deployment.distribution_version)}, {"root", s.deployment.root},
            {"nativeStatus", qs(s.deployment.native_status)},
            {"nativeAvailable", s.deployment.native_available},
            {"docker", s.deployment.docker}, {"compose", s.deployment.compose},
            {"dockerAccess", s.deployment.docker_access}, {"passwordlessSudo", s.deployment.passwordless_sudo},
            {"sudoVerified", s.deployment.sudo_verified}, {"planId", qs(s.deployment.plan_id)},
            {"planSummary", qs(s.deployment.plan_summary)}, {"planNeedsPassword", s.deployment.plan_needs_password},
            {"backendReady", s.deployment.backend_ready},
            {"backendCertificatePem", qs(s.deployment.backend_certificate_pem)},
            {"stage", qs(s.deployment.stage)}, {"finished", s.deployment.finished}}},
        {"deploymentRecovery", QVariant::fromValue(rows(s.deployment_recovery, [](const auto &r) -> QVariantMap {
            return {{"id", qs(r.id)}, {"method", qs(r.method)}, {"host", qs(r.host)},
                {"port", r.port}, {"user", qs(r.user)}, {"origin", qs(r.origin)}, {"backendPort", r.backend_port},
                {"routingMode", r.routing_mode}, {"upstreamName", qs(r.upstream_name)}, {"proxyAddress", qs(r.proxy_address)},
                {"administratorCertificate", r.administrator_certificate},
                {"certificate", qs(r.certificate)}};
        }))},
        {"canCreate", s.can_create}, {"canApprove", s.can_approve}, {"requestsLoaded", s.requests_loaded}, {"canRoles", s.can_roles}, {"canCreateRoles", s.can_create_roles}, {"canAssign", s.can_assign},
        {"previewsAllowed", previewsAllowed}, {"canAudit", s.can_audit}, {"revoked", s.revoked}, {"burned", s.burned}, {"revision", QVariant::fromValue(s.revision)},
        {"rolesActive", s.roles_active}, {"directoryAfter", qs(s.directory_after)}, {"auditAfter", QVariant::fromValue(s.audit_after)},
        {"serverIconDraft", QVariantMap{{"id", qs(s.server_icon_draft.id)}, {"image", qs(s.server_icon_draft.image)}, {"width", s.server_icon_draft.width}, {"height", s.server_icon_draft.height}}},
        {"avatarDraft", QVariantMap{{"id", qs(s.avatar_draft.id)}, {"image", qs(s.avatar_draft.image)}, {"width", s.avatar_draft.width}, {"height", s.avatar_draft.height}}},
        {"serverProfile", QVariantMap{{"supported", s.server_profile.supported}, {"loaded", s.server_profile.loaded}, {"canEdit", s.server_profile.can_edit}, {"revision", QVariant::fromValue(s.server_profile.revision)}, {"name", qs(s.server_profile.name)}, {"description", qs(s.server_profile.description)}, {"background", qs(s.server_profile.background)}, {"image", qs(s.server_profile.image)}, {"shape", qs(s.server_profile.shape)}, {"hasIcon", s.server_profile.has_icon}}},
        {"roleTarget", QVariantMap{{"account", qs(s.role_target.account)}, {"revision", QVariant::fromValue(s.role_target.revision)}, {"loaded", s.role_target.loaded}, {"assigned", strings(s.role_target.assigned)}, {"assignable", strings(s.role_target.assignable)}, {"removable", strings(s.role_target.removable)}}},
        {"roleMembers", QVariantMap{{"role", qs(s.role_members.role)}, {"assigned", s.role_members.assigned}, {"revision", QVariant::fromValue(s.role_members.revision)}, {"loaded", s.role_members.loaded}, {"nextAfter", qs(s.role_members.next_after)}, {"memberCount", QVariant::fromValue(s.role_members.member_count)}, {"rows", QVariant::fromValue(rows(s.role_members.rows, [](const auto &r) -> QVariantMap { return {{"account", qs(r.account)}, {"canAssign", r.can_assign}, {"canRemove", r.can_remove}}; }))}}},
        {"profile", profile(s.profile)}, {"preferences", preferences(s.preferences)}, {"platformWarning", m_platformWarning},
        {"serverMuted", s.server_muted}, {"routeMuted", s.route_muted}, {"notificationStatus", m_notificationStatus}};
    m_state.insert("historyOlder", s.history_older);
    m_state.insert("recordedSubmission", QVariant::fromValue(s.recorded_submission));
    m_state.insert("recordedInteraction", QVariant::fromValue(s.recorded_interaction));
    m_state.insert("recordedAttachmentSubmission", QVariant::fromValue(s.recorded_attachment_submission));
    m_state.insert("supportsAttachments", s.supports_attachments);
    m_state.insert("categories", categories);
    m_state.insert("looseChannels", strings(s.loose));
    m_state.insert("categoryRevision", QVariant::fromValue(s.category_revision));
    QVariantList threads;
    for (const auto &thread : s.direct_threads) {
        QVariantList posts;
        for (const auto &post : thread.posts) {
            QVariantList files;
            for (const auto &file : post.files)
                files.append(QVariantMap{{"name", qs(file.name)}, {"id", qs(file.id)}, {"server",qs(file.server)},{"media",qs(file.media)},{"size",QVariant::fromValue(file.size)}});
            posts.append(QVariantMap{{"id", qs(post.id)}, {"mentioned",post.mentioned}, {"reply", qs(post.reply)}, {"edited", post.edited},
                {"reactions", qs(post.reactions)}, {"liked", post.liked}, {"mine", post.mine}, {"body", qs(post.body)}, {"timestamp", QVariant::fromValue(post.timestamp)},{"files",files}});
        }
        threads.append(QVariantMap{{"id", qs(thread.id)}, {"peer", qs(thread.peer)}, {"server", qs(thread.server)},
            {"phase", qs(thread.phase)}, {"unread", thread.unread}, {"pendingClose", thread.pending_close}, {"pendingAction",qs(thread.pending_action)}, {"privateActivity",qs(thread.private_activity)}, {"canMove", thread.can_move},
            {"favorite",thread.favorite},{"mentions",thread.mentions},{"canCancel",thread.can_cancel},{"canActivate",thread.can_activate},
            {"votes",thread.votes},{"requiredVotes",thread.required_votes}, {"endpoints", strings(thread.endpoints)}, {"canLink",thread.can_link},{"amendment",qs(thread.amendment)}, {"moves",thread.moves}, {"files",thread.files}, {"actions", thread.actions},
            {"draft", qs(thread.draft)}, {"posts", posts}});
    }
    m_state.insert("supportsDirect", s.supports_direct);
    m_state.insert("directIncomplete", s.direct_incomplete);
    m_state.insert("directFocus", qs(s.direct_focus));
    m_state.insert("devicePilot",s.device_pilot);
    m_state.insert("rootPresent",s.root_present);
    m_state.insert("linkPublic",qs(s.link_public));
    m_state.insert("linkResult",qs(s.link_result));
    m_state.insert("directThreads", threads);
    QVariantList directDrafts;
    for (const auto &file : s.direct_drafts)
        directDrafts.append(QVariantMap{{"id", qs(file.id)}, {"name",qs(file.name)}});
    m_state.insert("directDrafts",directDrafts);
    m_state.insert("supportsActivity", s.supports_activity);
    m_state.insert("shareAvailability", s.presence);
    m_state.insert("shareTyping", s.typing);
    m_state.insert("typingAllowed", s.typing_allowed);
    if (changed && !m_liveActivity.isEmpty()) { m_liveActivity.clear(); emit liveActivityChanged(); }
    m_state.insert("canOrganize", s.can_organize);
    m_state.insert("supportsInteractions", s.supports_interactions);
    m_state.insert("pinnedIds", strings(s.pinned_ids));
    QVariantList matches;
    for (const auto &hit : s.search_hits) {
        matches.append(QVariantMap{{"channel", qs(hit.channel)}, {"id", qs(hit.id)}, {"route", qs(hit.route)},
            {"author", qs(hit.author)}, {"account", qs(hit.account)}, {"excerpt", qs(hit.excerpt)},
            {"timestamp", QVariant::fromValue(hit.timestamp)}, {"pinned", hit.pinned}});
    }
    m_state.insert("searchHits", matches);
    m_state.insert("searchToken", qs(s.search_token));
    m_state.insert("searchRunning", s.search_running);
    m_state.insert("searchMore", s.search_more);
    m_state.insert("historyAnchor", qs(s.history_anchor));
    m_state.insert("transferId", s.transfer_id);
    m_state.insert("transferRoute", qs(s.transfer_route));
    m_state.insert("transferServer", qs(s.transfer_server));
    m_state.insert("transferKind", qs(s.transfer_kind));
    m_state.insert("transferFile", s.transfer_file);
    m_state.insert("transferFiles", s.transfer_files);
    m_state.insert("transferDone", QVariant::fromValue(s.transfer_done));
    m_state.insert("transferTotal", QVariant::fromValue(s.transfer_total));
    QVariantList attachmentDrafts;
    for (const auto &file : s.attachment_drafts)
        attachmentDrafts.append(QVariantMap{{"id", qs(file.id)}, {"name", qs(file.name)}});
    m_state.insert("attachmentDrafts", attachmentDrafts);
    m_state.insert("composerText", qs(s.composer_text));
    m_state.insert("composerRevision", qs(s.composer_revision));
    m_state.insert("historyNewer", s.history_newer);
    m_state.insert("historyBrowsing", s.history_browsing);
    m_state.insert("historyLoaded", s.history_loaded);
    m_state.insert("canRecover", s.can_recover);
    m_state.insert("recoveriesLoaded", s.recoveries_loaded);
    m_state.insert("recoveryAfter", qs(s.recovery_after));
    if (s.completed != m_completed || (m_busy && !s.unlocked && !s.error.empty())) {
        m_completed = s.completed; m_busy = false; emit busyChanged();
    }
    emit stateChanged();
}
void Controller::loadChannelOverrides(QString route) { submit([&] { m_desktop->load_channel_overrides(rs(route)); }); }
void Controller::saveChannelOverride(QString route, QString role, qint64 revision, int visibility, int read, int write) {
    submit([&] { m_desktop->save_channel_override(rs(route), rs(role), revision, visibility, read, write); });
}
// These wrappers only marshal typed input and queue work. Rust owns all decisions.
void Controller::unlockStdin(QString account) { m_desktop->unlock_stdin(rs(account)); m_busy = true; emit busyChanged(); }
#define SIMPLE(camel, snake) void Controller::camel() { submit([&] { m_desktop->snake(); }); }
#define ONE(camel, snake) void Controller::camel(QString value) { submit([&] { m_desktop->snake(rs(value)); }); }
#define TWO(camel, snake) void Controller::camel(QString first, QString second) { submit([&] { m_desktop->snake(rs(first), rs(second)); }); }
SIMPLE(refresh, refresh) SIMPLE(authenticate, authenticate) SIMPLE(burnIdentity, burn_identity)
SIMPLE(retryBurns, retry_burns) SIMPLE(publishKeys, publish_keys) SIMPLE(synchronize, synchronize)
SIMPLE(loadServerProfile, load_server_profile) SIMPLE(loadRequests, load_requests) SIMPLE(revokeDevice, revoke_device) SIMPLE(loadRoles, load_roles)
ONE(trustServer, trust_server) ONE(selectServer, select_server) ONE(claimOwnership, claim_ownership)
ONE(inspectJoin, inspect_join) ONE(confirmJoin, confirm_join)
ONE(confirmDeploymentHost, confirm_deployment_host)
ONE(verifyDeploymentSudo, verify_deployment_sudo)
ONE(recoverOwnership, recover_ownership) ONE(designateSuccessor, designate_successor) ONE(acceptSuccessor, accept_successor)
ONE(archiveServer, archive_server) ONE(selectChannel, select_channel) ONE(retireChannel, retire_channel)
ONE(newerMessages, newer_messages) ONE(olderMessages, older_messages) ONE(latestMessages, latest_messages)
ONE(acknowledgePublic, acknowledge_public) ONE(joinChannel, join_channel) ONE(loadDirectory, load_directory)
ONE(approveRequest, approve_request) ONE(rejectRequest, reject_request) ONE(loadAccountRoles, load_account_roles)
ONE(loadRequestProfile, load_request_profile)
ONE(loadRecoveries, load_recoveries) TWO(recoverChannel, recover_channel)
ONE(loadProfile, load_profile) TWO(unlockAccount, unlock_account) TWO(removeAccount, remove_account)
TWO(sendMessage, send_message) TWO(addDevice, add_device) TWO(removeDevice, remove_device)
#undef SIMPLE
#undef ONE
#undef TWO
void Controller::linkAccount(QString name, QString password, QString account, QString certificate) { submit([&] { m_desktop->link_account(rs(name), rs(password), rs(account),rs(certificate)); }); }
void Controller::createAccount(QString name, QString password, bool weak) { submit([&] { m_desktop->create_account(rs(name), rs(password), weak); }); }
void Controller::migrateAccount(QString name, QString old, QString password, bool weak) { submit([&] { m_desktop->migrate_account(rs(name), rs(old), rs(password), weak); }); }
void Controller::hideWhileLocking() {
    m_locking = true;
    m_speakers.reset();
    m_inputs.reset();
    releaseInline(m_inlineTarget);
    m_titles.clear();
    m_busy = true;
    m_liveActivity.clear(); emit liveActivityChanged();
    m_servers.replace({}); m_channels.replace({}); m_navigation.replace({}); m_messages.replace({});
    m_members.replace({}); m_devices.replace({}); m_requests.replace({});
    m_recoveries.replace({});
    m_roles.replace({}); m_audit.replace({}); m_notifications.replace({});
    m_state = {{"unlocked", false}, {"legacy", m_state.value("legacy")}, {"notice", tr("Locking account…")}, {"platformWarning", m_platformWarning}};
    emit busyChanged(); emit stateChanged();
}
void Controller::lockAccount(bool signOut) {
    if (m_locking) return;
    try { m_desktop->lock_account(signOut); hideWhileLocking(); }
    catch (const std::exception &error) { m_state["error"] = QString::fromUtf8(error.what()); emit stateChanged(); }
}
void Controller::platformLock(bool suspended) {
    try { if (m_desktop->platform_lock(suspended)) hideWhileLocking(); }
    catch (const std::exception &error) { m_state["error"] = QString::fromUtf8(error.what()); emit stateChanged(); }
}
void Controller::platformWarning(QString message) {
    m_platformWarning = std::move(message);
    m_state["platformWarning"] = m_platformWarning;
    emit stateChanged();
}
void Controller::notificationEnvironment(bool visible, bool allowed, QString status) {
    m_desktop->notification_environment(visible, allowed);
    if (status != m_notificationStatus) {
        m_notificationStatus = std::move(status);
        m_state["notificationStatus"] = m_notificationStatus;
        emit stateChanged();
    }
}
void Controller::activateAlert(QString id) {
    submit([&] { m_desktop->activate_alert(rs(id)); });
    emit conversationRequested();
}
void Controller::muteServer(bool muted) { submit([&] { m_desktop->mute_server(muted); }); }
void Controller::muteRoute(QString route, bool muted) { submit([&] { m_desktop->mute_route(rs(route), muted); }); }
void Controller::openNotifications() {
    if (!m_state.value("unlocked").toBool()) return;
    // A tray click carries no alert ID. An old OS notification must never
    // navigate to a different, more recent alert or another account.
    if (m_notifications.rowCount() > 0) emit notificationsRequested();
}
void Controller::changePassword(QString account, QString old, QString password, bool weak) { submit([&] { m_desktop->change_password(rs(account), rs(old), rs(password), weak); }); }
void Controller::removeServer(QString server, bool local) { submit([&] { m_desktop->remove_server(rs(server), local); }); }
void Controller::createChannel(QString name, bool isPublic) { submit([&] { m_desktop->create_channel(rs(name), isPublic); }); }
void Controller::replaceChannel(QString channel, QString name, bool isPublic) { submit([&] { m_desktop->replace_channel(rs(channel), rs(name), isPublic); }); }
void Controller::loadAudit(quint64 after) { submit([&] { m_desktop->load_audit(after); }); }
void Controller::putRole(QVariantMap value, quint64 revision, QString requestId) {
    submit([&] { m_desktop->put_role(cords::RoleRow{false, false, 0, rs(value["id"].toString()), rs(value["name"].toString()), rs(value["color"].toString()), rs(value["description"].toString()),
        value["priority"].toUInt(), rustStrings(value["permissions"].toStringList()), value["mentionable"].toBool()}, revision, rs(requestId)); });
}
void Controller::reorderRoles(QVariantList positions, quint64 revision, QString requestId) {
    submit([&] {
        rust::Vec<cords::RolePositionRow> rows;
        for (const auto &position : positions) {
            const auto row = position.toMap();
            bool valid = false;
            const auto priority = row.value("priority").toULongLong(&valid);
            if (!valid || priority > std::numeric_limits<quint32>::max()) throw std::runtime_error("Invalid role priority");
            rows.push_back({rs(row.value("id").toString()), static_cast<quint32>(priority)});
        }
        m_desktop->reorder_roles(std::move(rows), revision, rs(requestId));
    });
}
void Controller::deleteRole(QString role, quint64 revision, QString requestId) { submit([&] { m_desktop->delete_role(rs(role), revision, rs(requestId)); }); }
void Controller::assignRole(QString account, QString role, bool remove, quint64 revision, QString requestId) { submit([&] { m_desktop->assign_role(rs(account), rs(role), remove, revision, rs(requestId)); }); }
void Controller::loadRoleMembers(QString role, bool assigned, QString after) { submit([&] { m_desktop->load_role_members(rs(role), assigned, rs(after)); }); }
void Controller::saveProfileName(QString name, QStringList heads) { submit([&] { m_desktop->save_profile_name(rs(name), rustStrings(heads)); }); }
void Controller::savePreferences(QVariantMap p) {
    submit([&] { m_desktop->save_preferences(cords::Preferences{rs(p["name"].toString()), rs(p["theme"].toString()), p["compact"].toBool(), p.value("textScalePercent", 100).toUInt(), p.value("serverIconSize", 48).toUInt(), p["reducedMotion"].toBool(),
        p["disableAnimations"].toBool(), p["showMembers"].toBool(), p["autoLockMinutes"].toUInt(), p["genericize"].toBool(), p["hideName"].toBool(), p["lockOnSuspend"].toBool(), p["lockOnOsLock"].toBool(), p["notifications"].toBool(), p["notificationPreviews"].toBool(), p["linkPreviews"].toBool(), p["doNotDisturb"].toBool()}); });
}
void Controller::copy(QString text) { QGuiApplication::clipboard()->setText(text); }

QString Controller::nginxExample(QUrl origin, QString backend, int port, int mode, QString tlsName) const {
    const auto dnsName = [](const QString &name) {
        static const QRegularExpression dns(
            R"(\A[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?(?:\.[A-Za-z0-9](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?)*\z)");
        return name.size() <= 253 && dns.match(name).hasMatch();
    };
    const auto frontend = origin.host();
    const int publicPort = origin.port(443);
    if (!origin.isValid() || origin.scheme() != "https" || !dnsName(frontend)
        || !origin.userInfo().isEmpty() || origin.hasQuery() || origin.hasFragment()
        || (!origin.path().isEmpty() && origin.path() != "/")
        || publicPort <= 0 || port <= 0 || port > 65535) return {};
    backend = backend.trimmed();
    const QHostAddress address(backend);
    if (address.protocol() == QAbstractSocket::IPv6Protocol && address.scopeId().isEmpty()) {
        backend = "[" + address.toString() + "]";
    } else if (!dnsName(backend)) {
        return {};
    }
    const auto upstream = backend + ":" + QString::number(port);
    if (mode == 2) return QString::fromLatin1(R"(# Place in the stream context. Use a dedicated listener or merge
# this upstream into your existing SNI routing for %1.
server {
    listen %2;
    proxy_pass %3;
}
)").arg(frontend, QString::number(publicPort), upstream);

    tlsName = tlsName.trimmed();
    if (mode != 1 || !dnsName(tlsName) || !QHostAddress(tlsName).isNull()) return {};
    return QString::fromLatin1(R"(# Include inside the http context. Set certificate paths inside Nginx.
server {
    listen %2 ssl;
    server_name %1;
    ssl_protocols TLSv1.3;
    ssl_certificate /etc/nginx/tls/frontend-chain.pem;
    ssl_certificate_key /etc/nginx/tls/frontend-key.pem;

    proxy_ssl_verify on;
    proxy_ssl_verify_depth 4;
    proxy_ssl_trusted_certificate /etc/nginx/tls/cords-backend-trust.pem;
    proxy_ssl_protocols TLSv1.3;
    proxy_ssl_server_name on;
    proxy_ssl_name %4;
    proxy_http_version 1.1;
    proxy_set_header Host $http_host;
    proxy_set_header X-Forwarded-Proto https;
    client_max_body_size 8m;
    proxy_request_buffering off;

    location / {
        proxy_pass https://%3;
    }
    location = /api/v1/events {
        proxy_pass https://%3;
        proxy_set_header Host $http_host;
        proxy_set_header X-Forwarded-Proto https;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection upgrade;
        proxy_read_timeout 300s;
    }
}
)").arg(frontend, QString::number(publicPort), upstream, tlsName);
}

bool Controller::saveDeploymentText(QUrl destination, QString text) const {
    if (!destination.isLocalFile() || text.isEmpty()) return false;
    QSaveFile output(destination.toLocalFile());
    const auto bytes = text.toUtf8();
    return output.open(QIODevice::WriteOnly) && output.write(bytes) == bytes.size() && output.commit();
}
QString Controller::newId() const { return QUuid::createUuid().toString(QUuid::WithoutBraces); }
void Controller::recordActivity() { m_desktop->activity(); }

void Controller::prepareAvatar(QUrl file) {
    submit([&] {
        if (!file.isLocalFile()) throw std::runtime_error("Choose a local picture file");
        m_desktop->prepare_avatar(rs(file.toLocalFile()));
    });
}
void Controller::inspectJoinCertificate(QString origin, QUrl certificate) {
    submit([&] {
        if (!certificate.isLocalFile()) throw std::runtime_error("Choose a local certificate file");
        m_desktop->inspect_join_certificate(rs(origin), rs(certificate.toLocalFile()));
    });
}
void Controller::closeDeploymentPreflight() {
    submit([&] { m_desktop->close_deployment_preflight(); });
}
void Controller::resumeDeployment(QString id, QString password) {
    submit([&] { m_desktop->resume_deployment(rs(id), rs(password)); });
}
void Controller::dismissDeployment(QString id) {
    submit([&] { m_desktop->dismiss_deployment(rs(id)); });
}
void Controller::saveDeploymentProxyAddress(QString id, QString address) {
    submit([&] { m_desktop->save_deployment_proxy_address(rs(id), rs(address)); });
}
void Controller::prepareDeployment(QString name, QString origin, QString image, bool native,
                                   int backendPort, bool terminatingProxy, QString names, QString organization,
                                   QUrl certificate, QUrl privateKey, QUrl ca, QString upstreamName,
                                   QString proxyAddress) {
    submit([&] {
        if (backendPort < 0 || backendPort > 65535)
            throw std::runtime_error("Enter an HTTPS upstream port between 1 and 65535");
        for (const auto &file : {certificate, privateKey, ca}) {
            if (!file.isEmpty() && !file.isLocalFile())
                throw std::runtime_error("Select a local certificate or key file");
        }
        cords::DeploymentTransport transport{
            static_cast<uint16_t>(backendPort), terminatingProxy, rs(names), rs(organization),
            rs(certificate.toLocalFile()), rs(privateKey.toLocalFile()), rs(ca.toLocalFile()), rs(upstreamName),
            rs(proxyAddress)
        };
        m_desktop->prepare_deployment(rs(name), rs(origin), rs(image), native,
            std::move(transport));
    });
}
void Controller::applyDeployment(QString confirmation, QString password) {
    submit([&] { m_desktop->apply_deployment(rs(confirmation), rs(password)); });
}
void Controller::cancelDeployment() {
    m_desktop->cancel_deployment();
}
void Controller::testDeployment(QString host, int port, QString username, int method, QUrl key, QString secret) {
    submit([&] {
        if (port < 1 || port > 65535) throw std::runtime_error("Enter an SSH port between 1 and 65535");
        if (method < 0 || method > 2) throw std::runtime_error("Choose an SSH authentication method");
        if (method == 0 && !key.isLocalFile()) throw std::runtime_error("Choose a local SSH private key");
        m_desktop->test_deployment(rs(host), static_cast<uint16_t>(port), rs(username), static_cast<uint8_t>(method),
                                  rs(key.toLocalFile()), rs(secret));
    });
}
QByteArray Controller::clipboardPng(const QImage &source) {
    if (source.isNull() || qint64(source.width()) * source.height() > 16777216 ||
        source.width() > 8192 || source.height() > 8192)
        throw std::runtime_error("Paste an image up to 16 megapixels and 8192 pixels per side");
    // Rebuild from pixels to avoid carrying clipboard comments, paths or source metadata.
    const auto pixels = source.convertToFormat(QImage::Format_RGBA8888);
    if (pixels.isNull()) throw std::runtime_error("Could not read clipboard image");
    const QImage clean(pixels.constBits(), pixels.width(), pixels.height(), pixels.bytesPerLine(), pixels.format());
    QBuffer buffer;
    if (!buffer.open(QIODevice::WriteOnly) || !clean.save(&buffer, "PNG"))
        throw std::runtime_error("Could not encode clipboard image");
    if (buffer.size() > 8 * 1024 * 1024)
        throw std::runtime_error("Clipboard PNG exceeds 8 MiB. Choose Attach files instead.");
    return buffer.data();
}

bool Controller::pasteImage(QString channel) {
    if (m_locking || !m_state.value("unlocked").toBool() || channel.isEmpty() ||
        (channel != m_state.value("route").toString() && channel != m_state.value("directFocus").toString())) return false;
    auto *clipboard = QGuiApplication::clipboard();
    const auto *mime = clipboard->mimeData();
    if (!mime || !mime->hasImage() || mime->hasUrls()) return false;
    submit([&] {
        if (!m_state.value("supportsAttachments").toBool() || !m_state.value("connected").toBool())
            throw std::runtime_error("Connect to a server that supports attachments to paste images");
        if (m_state.value(channel == m_state.value("directFocus").toString() ? "directDrafts" : "attachmentDrafts").toList().size() >= 8)
            throw std::runtime_error("Choose at most eight attachments");
        const auto png = clipboardPng(clipboard->image());
        m_desktop->paste_png(rs(channel), {reinterpret_cast<const std::uint8_t *>(png.constData()), size_t(png.size())});
    });
    return true;
}
void Controller::referenceMessage(QString route, QString text, QString reply, QString mention) {
    submit([&] { m_desktop->reference_message(rs(route), rs(text), rs(reply), rs(mention)); });
}
void Controller::editMessage(QString route, QString target, QString text) {
    submit([&] { m_desktop->edit_message(rs(route), rs(target), rs(text)); });
}
void Controller::deleteMessage(QString route, QString target) {
    submit([&] { m_desktop->delete_message(rs(route), rs(target)); });
}
void Controller::react(QString route, QString target, QString emoji, bool active) {
    submit([&] { m_desktop->react(rs(route), rs(target), rs(emoji), active); });
}
void Controller::pinMessage(QString route, QString target, bool active) {
    submit([&] { m_desktop->pin_message(rs(route), rs(target), active); });
}
void Controller::findPosts(QString token, QString query, QString author, bool all, bool pinned, bool files) {
    submit([&] { m_desktop->find_posts(rs(token), rs(query), rs(author), all, pinned, files); });
}
void Controller::searchPage(QString token, bool more) {
    submit([&] { m_desktop->search_page(rs(token), more); });
}
void Controller::pollActivity() {
    QVariantMap next;
    if (!m_locking && m_state.value("unlocked").toBool() && m_state.value("connected").toBool()
        && (m_state.value("shareAvailability").toBool() || m_state.value("shareTyping").toBool())) {
        const auto live = m_desktop->activity_view(rs(m_state.value("account").toString()),
            rs(m_state.value("server").toString()), rs(m_state.value("route").toString()));
        next.insert("ready", live.ready);
        if (m_state.value("shareAvailability").toBool()) next.insert("available", strings(live.available));
        if (m_state.value("shareTyping").toBool()) next.insert("typing", strings(live.typing));
    }
    if (m_liveActivity != next) { m_liveActivity = next; emit liveActivityChanged(); }
}
void Controller::directAction(QString key, QString action, QString text) {
    submit([&] { m_desktop->direct_action(rs(key), rs(action), rs(text)); });
}
void Controller::shareActivity(QString route, bool enabled) {
    submit([&] { m_desktop->share_activity(rs(route), enabled); });
}
void Controller::typingInput(QString route, bool active) {
    if (!m_locking && route == m_state.value("route").toString() && m_state.value("shareTyping").toBool())
        m_desktop->typing_input(rs(route), active);
}
void Controller::organize(qulonglong revision, QString action, QString group, QString value, QString before) {
    submit([&] { m_desktop->organize(revision, rs(action), rs(group), rs(value), rs(before)); });
}
void Controller::collapseCategory(QString id, bool collapsed) {
    submit([&] { m_desktop->collapse_category(rs(id), collapsed); });
}
void Controller::favoriteChannel(QString channel, bool favorite) {
    submit([&] { m_desktop->favorite_channel(rs(channel), favorite); });
}
void Controller::openSaved(QString channel, QString target) {
    submit([&] { m_desktop->open_saved(rs(channel), rs(target)); });
}
void Controller::openHit(QString token, int index) {
    if (index < 0) return;
    submit([&] { m_desktop->open_hit(rs(token), static_cast<uint32_t>(index)); });
}
void Controller::savePlace(QString channel, QString target) {
    submit([&] { m_desktop->save_place(rs(channel), rs(target)); });
}
void Controller::markRead(QString channel, QString target) {
    submit([&] { m_desktop->mark_read(rs(channel), rs(target)); });
}
void Controller::jumpMessage(QString route, QString target) {
    submit([&] { m_desktop->jump_message(rs(route), rs(target)); });
}
void Controller::openAttachment(QString channel, QString message, QString object) {
    submit([&] { m_desktop->open_attachment(rs(channel), rs(message), rs(object)); });
}
bool Controller::requestInline(InlineMedia *target, QString route, QString message, QString object, QString url, bool expanded) {
    const bool direct = !route.isEmpty() && route == m_state.value("directFocus").toString() && !object.isEmpty() && url.isEmpty();
    if (!target || m_locking || !m_state["unlocked"].toBool() || !m_state["connected"].toBool() ||
        (!direct && (!m_state.value("previewsAllowed", true).toBool() || route != m_state["route"].toString())) ||
        m_busy || m_state["transferId"].toULongLong()) return false;
    if (!url.isEmpty()) {
        if (!m_state["preferences"].toMap()["linkPreviews"].toBool()) return false;
        if (m_titles.contains(url) || m_titles.size() >= 32) {
            const auto cached = m_titles.value(url, WebsiteResult{{}, QStringLiteral("Website preview limit reached")});
            target->present({}, {}, cached.title, false, cached.failure);
            return true;
        }
    }
    if (m_inlineTarget || m_desktop->inline_active()) return false;
    if (!m_desktop->request_inline(++m_inlineTicket, rs(route), rs(message), rs(object), rs(url), expanded)) return false;
    m_inlineTarget = target;
    m_inlineUrl = url;
    return true;
}
void Controller::releaseInline(InlineMedia *target) {
    if (target != m_inlineTarget) return;
    m_desktop->cancel_inline();
    m_inlineTarget.clear();
    m_inlineUrl.clear();
}
void Controller::pollInline() {
    if (!m_inlineTarget) {
        if (m_desktop->inline_active()) releaseInline(nullptr);
        return;
    }
    m_inlineTarget->setProgress(m_desktop->inline_percent());
    for (auto &item : m_desktop->take_inline()) {
        if (m_locking || item.ticket != m_inlineTicket) continue;
        QImage image;
        rust::Vec<uint8_t> movie;
        QString title;
        if (!m_inlineUrl.isEmpty()) {
            title = qs(item.text);
            m_titles.insert(m_inlineUrl, WebsiteResult{title, qs(item.website_failure)});
        } else if (!item.video.empty() && item.video.size() <= 100 * 1024 * 1024) {
            movie = std::move(item.video);
        } else if (item.width && item.height && item.width <= 1024 && item.height <= 1024 &&
                   item.rgba.size() == item.width * item.height * 4) {
            image = QImage(item.rgba.data(), int(item.width), int(item.height), QImage::Format_RGBA8888).copy();
        }
        auto target = m_inlineTarget;
        m_inlineTarget.clear();
        m_inlineUrl.clear();
        if (target) target->setSpeakers(&m_speakers);
        if (target) target->present(std::move(image), std::move(movie), std::move(title), item.audio_only, qs(item.website_failure));
    }
    if (m_inlineTarget && !m_desktop->inline_active()) {
        auto target = m_inlineTarget;
        m_inlineTarget.clear();
        m_inlineUrl.clear();
        target->present({}, {}, {});
    }
}
void Controller::saveAttachment(QString channel, QString message, QString object, QUrl destination) {
    submit([&] {
        if (!destination.isLocalFile()) throw std::runtime_error("Choose a local destination file");
        const auto path = destination.toLocalFile();
#ifdef Q_OS_LINUX
        // Qt's fallback may prefix the current folder to a typed absolute
        // filename. Refuse that ambiguous result before filesystem access.
        if (path.contains(QStringLiteral("//")))
            throw std::runtime_error("Choose the destination folder, then enter a file name");
#endif
        m_desktop->save_attachment(rs(channel), rs(message), rs(object), rs(path));
    });
}
void Controller::sendWithAttachments(QString channel, QString body, QStringList objects) {
    submit([&] { m_desktop->send_with_attachments(rs(channel), rs(body), rustStrings(objects)); });
}
QString Controller::editComposerDraft(QString channel, QString body) {
    try { return qs(m_desktop->edit_composer_draft(rs(m_state.value("account").toString()),
        rs(m_state.value("server").toString()), rs(channel), rs(body))); }
    catch (const std::exception &error) {
        m_state["error"] = QString::fromUtf8(error.what());
        emit stateChanged();
        return {};
    }
}
void Controller::sendComposerDraft(QString channel, QString body, QStringList objects, QString revision) {
    submit([&] { m_desktop->send_composer_draft(rs(m_state.value("account").toString()),
        rs(m_state.value("server").toString()), rs(channel), rs(body), rustStrings(objects), rs(revision)); });
}
bool Controller::canDropAttachments(const QVariantList &files, int remaining) const {
    if (files.isEmpty() || files.size() > remaining || files.size() > 8) return false;
    // Only inspect syntax here. Hovering must not open files or contact a network share.
    for (const auto &entry : files) {
        const auto url = entry.toUrl();
        const auto path = QDir::fromNativeSeparators(url.toLocalFile());
        if (!url.isValid() || !url.isLocalFile() || !url.authority().isEmpty()
            || url.hasQuery() || url.hasFragment() || path.contains(QChar::Null)
            || path.startsWith("//") || !QDir::isAbsolutePath(path)) return false;
    }
    return true;
}
void Controller::stageAttachments(QString channel, QVariantList files) {
    submit([&] {
        QStringList paths;
        for (const auto &entry : files) {
            const auto file = entry.toUrl();
            if (!file.isLocalFile()) throw std::runtime_error("Choose local attachment files");
            paths.append(file.toLocalFile());
        }
        m_desktop->stage_attachments(rs(channel), rustStrings(paths));
    });
}
void Controller::removeAttachment(QString channel, QString object) {
    submit([&] { m_desktop->remove_attachment(rs(channel), rs(object)); });
}
void Controller::cancelTransfer(quint32 id) { m_desktop->cancel_transfer(id); }
void Controller::saveAvatar(QString id, double x, double y, double zoom, QString shape) {
    submit([&] { m_desktop->save_avatar(rs(id), x, y, zoom, rs(shape)); });
}
void Controller::cancelAvatar() { submit([&] { m_desktop->cancel_avatar(); }); }
void Controller::removeAvatar(QStringList heads) { submit([&] { m_desktop->remove_avatar(rustStrings(heads)); }); }

void Controller::saveServerProfile(QString name, QString description, QString background, quint64 revision, QString requestId) { submit([&] { m_desktop->save_server_profile(rs(name), rs(description), rs(background), revision, rs(requestId)); }); }

void Controller::prepareServerIcon(QUrl file) {
    submit([&] {
        if (!file.isLocalFile()) throw std::runtime_error("Choose a local picture file");
        m_desktop->prepare_server_icon(rs(file.toLocalFile()));
    });
}
void Controller::saveServerIcon(QString id, double x, double y, double zoom, QString shape) { submit([&] { m_desktop->save_server_icon(rs(id), x, y, zoom, rs(shape)); }); }
void Controller::cancelServerIcon() { submit([&] { m_desktop->cancel_server_icon(); }); }
void Controller::removeServerIcon(quint64 revision, QString requestId) { submit([&] { m_desktop->remove_server_icon(revision, rs(requestId)); }); }
