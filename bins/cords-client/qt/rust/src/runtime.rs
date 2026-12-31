//! Single-owner orchestration over the existing Client, independent of Qt headers.
use crate::download_publication::{DownloadPublication, private_file};
use crate::ffi;
mod discovery;
use crate::live::Live;
use anyhow::{Context as _, Result, ensure};
use cords_client_core::notifications::{self, Approved, Classifier};
use cords_client_core::{
    accounts::{AccountRegistry, AccountSummary, assess_password},
    client::{Client, JoinIdentity, sync_failure},
    deployment::{
        ConnectionTest, DeploymentSession, HostInventory, HostKeyReview, Method, Options, Plan,
        SshAuthentication, SshEndpoint,
    },
};
use cords_protocol::{
    messaging::ConfidentialityMode,
    roles::{Permission, RoleCatalog, RoleChangeRequest},
};
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::{Notify, mpsc, watch};
use zeroize::Zeroizing;

// Intentionally no Debug: commands may own transient passwords/bootstrap codes.
pub(super) enum Command {
    ChannelOverrides(String),
    SaveChannelOverride(RoleChangeRequest),
    Refresh,
    Create(String, Zeroizing<String>, bool),
    BeginLink,
    Link(String, Zeroizing<String>, String, String),
    LinkData(String, String),
    Unlock(String, Zeroizing<String>),
    Migrate(String, Zeroizing<String>, Zeroizing<String>, bool),
    RemoveAccount(String, Zeroizing<String>),
    Password(String, Zeroizing<String>, Zeroizing<String>, bool),
    Trust(String),
    InspectJoin(String, Option<PathBuf>),
    ConfirmJoin(String),
    TestDeployment(SshEndpoint, SshAuthentication),
    ConfirmDeploymentHost(String),
    VerifyDeploymentSudo(Zeroizing<String>),
    CloseDeploymentPreflight,
    PrepareDeployment(Method, String, String, String, Options, [String; 4]),
    ApplyDeployment(String, Zeroizing<String>, Arc<AtomicBool>),
    ResumeDeployment(String, Zeroizing<String>, Arc<AtomicBool>),
    DismissDeployment(String),
    SaveDeploymentProxyAddress(String, String),
    SelectServer(String),
    Authenticate,
    Claim(Zeroizing<String>),
    Recover(Zeroizing<String>),
    Designate(String),
    Accept(String),
    RemoveServer(String, bool),
    ArchiveServer(String),
    Burn,
    RetryBurns,
    SelectChannel(String),
    NewerMessages(String),
    OlderMessages(String),
    LatestMessages(String),
    MarkRead(String, String),
    SavePlace(String, String),
    FindPosts(String, Zeroizing<String>, String, bool, bool, bool),
    SearchPage(String, bool),
    OpenHit(String, u32),
    OpenSaved(String, String),
    DirectRefresh,
    DirectRequest(String),
    DirectHide,
    Direct(String, cords_client_core::client::direct::Operation),
    ShareActivity(String, bool),
    Organize(cords_protocol::organization::Edit),
    Collapse(String, bool),
    Favorite(String, bool),
    Jump(String, String),
    Interact(String, cords_client_core::client::interactions::Action),
    CreateChannel(String, bool),
    ReplaceChannel(String, String, bool),
    RetireChannel(String),
    Recoveries(String),
    RecoverChannel(String, String),
    Acknowledge(String),
    Join(String),
    Publish,
    Send(String, String, Vec<String>, Option<String>),
    StageAttachments(String, Vec<String>),
    PastePng(String, Zeroizing<Vec<u8>>),
    RemoveAttachment(String, String),
    SaveAttachment(String, String, String, Option<String>),
    Sync,
    Directory(String),
    Requests,
    RequestProfile(String),
    ServerProfile,
    SaveServerProfile(cords_protocol::server_profile::ServerProfileChange),
    Approve(String),
    Reject(String),
    Add(String, String),
    Remove(String, String),
    Revoke,
    Roles,
    AccountRoles(String),
    RoleMembers(String, bool, String),
    RoleChange(RoleChangeRequest),
    Audit(u64),
    Profile(String),
    ProfileName(String, Vec<String>),
    PrepareAvatar(String),
    PrepareServerIcon(String),
    SaveServerIcon(String, f64, f64, f64, String),
    CancelServerIcon,
    RemoveServerIcon(u64, String),
    SaveAvatar(String, f64, f64, f64, String),
    CancelAvatar,
    RemoveAvatar(Vec<String>),
    Preferences(ffi::Preferences),
    ActivateAlert(String),
    MuteServer(bool),
    MuteRoute(String, bool),
}

#[derive(Default)]
pub(super) struct Environment {
    pub signals: Mutex<cords_client_core::client::signals::Link>,
    pub visible: AtomicBool,
    pub allowed: AtomicBool,
}

#[derive(Clone, Default)]
pub(super) struct Scope {
    pub account: String,
    pub server: String,
    pub route: String,
    pub direct_focus: String,
}
pub(super) type DraftEdits = Mutex<BTreeMap<(String, String, String), (String, Zeroizing<String>)>>;
pub(super) struct Envelope {
    pub command: Command,
    pub expected: Scope,
}

pub(super) struct LockSignal {
    request: AtomicU8,
    wakeup: Notify,
    policy: AtomicU8,
}
impl Default for LockSignal {
    fn default() -> Self {
        Self {
            request: AtomicU8::new(0),
            wakeup: Notify::new(),
            policy: AtomicU8::new(3),
        }
    }
}
impl LockSignal {
    pub(super) fn request(&self, sign_out: bool) {
        self.request
            .fetch_or(if sign_out { 3 } else { 1 }, Ordering::AcqRel);
        self.wakeup.notify_one();
    }
    async fn wait(&self) {
        while self.request.load(Ordering::Acquire) == 0 {
            self.wakeup.notified().await;
        }
    }
    pub(super) fn pending(&self) -> bool {
        self.request.load(Ordering::Acquire) != 0
    }
    pub(super) fn platform_request(&self, suspended: bool) -> bool {
        let bit = if suspended { 2 } else { 1 };
        if self.policy.load(Ordering::Acquire) & bit != 0 {
            self.request(false);
            true
        } else {
            false
        }
    }
    fn sign_out(&self) -> bool {
        self.request.load(Ordering::Acquire) & 2 != 0
    }
}

#[derive(Default)]
pub(super) struct TransferSignal {
    pub(super) inline: crate::inline::Exchange,
    pub(super) preview: Mutex<Option<ffi::FilePreview>>,
    // Store the active ID and its cancellation bit in one atomic so a
    // delayed click cannot cancel a new transfer or erase its cancellation.
    state: AtomicU64,
    wakeup: Notify,
}
impl TransferSignal {
    fn activate(&self, id: u32) {
        self.state.store(u64::from(id) << 1, Ordering::Release);
    }

    pub(super) fn cancel(&self, id: u32) {
        let active = u64::from(id) << 1;
        if id != 0
            && self
                .state
                .compare_exchange(active, active | 1, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
        {
            self.wakeup.notify_one();
        }
    }

    async fn wait(&self, id: u32) {
        while !self.cancelled(id) {
            self.wakeup.notified().await;
        }
    }

    fn cancelled(&self, id: u32) -> bool {
        self.state.load(Ordering::Acquire) == ((u64::from(id) << 1) | 1)
    }
}

enum AttachmentCompletion {
    Preview(ffi::FilePreview),
    Upload(AttachmentUpload),
    Download {
        account: String,
        destination: PathBuf,
        staging: DownloadPublication,
    },
}

struct AttachmentUpload {
    scope: Scope,
    route: String,
    body: String,
    revision: Option<String>,
    attachments: Vec<cords_protocol::attachments::AttachmentDescriptorV1>,
}

#[derive(Clone, Copy, Default)]
struct TransferProgress {
    id: u32,
    file: u32,
    done: u64,
    total: u64,
}

pub(super) fn default_preferences() -> ffi::Preferences {
    ffi::Preferences {
        name: "You".into(),
        theme: "dark".into(),
        compact: false,
        text_scale_percent: 100,
        server_icon_size: 48,
        reduced_motion: false,
        disable_animations: false,
        show_members: true,
        auto_lock_minutes: 15,
        genericize: false,
        hide_name: false,
        lock_on_suspend: true,
        lock_on_os_lock: true,
        notifications: true,
        notification_previews: false,
        link_previews: false,
        do_not_disturb: false,
    }
}
pub(super) fn empty_profile() -> ffi::Profile {
    ffi::Profile {
        account: String::new(),
        name: String::new(),
        image: String::new(),
        shape: "circle".into(),
        heads: Vec::new(),
        conflicts: Vec::new(),
        pending: String::new(),
    }
}
fn empty_role_members() -> ffi::RoleMembers {
    ffi::RoleMembers {
        role: String::new(),
        assigned: true,
        revision: 0,
        loaded: false,
        next_after: String::new(),
        member_count: 0,
        rows: Vec::new(),
    }
}
fn empty_role_target() -> ffi::RoleTarget {
    ffi::RoleTarget {
        account: String::new(),
        revision: 0,
        loaded: false,
        assigned: Vec::new(),
        assignable: Vec::new(),
        removable: Vec::new(),
    }
}
pub(super) fn empty_snapshot() -> ffi::Snapshot {
    ffi::Snapshot {
        completed: 0,
        device_pilot: std::env::var("CORDS_DIRECT_DEVELOPMENT").as_deref() == Ok("1"),
        root_present: false,
        link_public: String::new(),
        link_result: String::new(),
        recorded_submission: 0,
        recorded_interaction: 0,
        recorded_attachment_submission: 0,
        unlocked: false,
        legacy: false,
        account: String::new(),
        device: String::new(),
        server: String::new(),
        origin: String::new(),
        ownership: String::new(),
        admission: String::new(),
        join_policy: Vec::new(),
        route: String::new(),
        error: String::new(),
        notice: String::new(),
        join_origin: String::new(),
        join_name: String::new(),
        join_server_id: String::new(),
        join_ownership: String::new(),
        join_description: String::new(),
        join_owner: String::new(),
        join_tls_key: String::new(),
        join_certificate_trust: String::new(),
        deployment: ffi::DeploymentPreflight::default(),
        deployment_recovery: Vec::new(),
        connected: false,
        can_create: false,
        can_approve: false,
        can_roles: false,
        can_create_roles: false,
        can_assign: false,
        can_audit: false,
        revoked: false,
        burned: false,
        revision: 0,
        roles_active: false,
        server_muted: false,
        route_muted: false,
        history_older: false,
        history_newer: false,
        history_browsing: false,
        history_loaded: false,
        directory_after: String::new(),
        presentation_error: String::new(),
        directory_loaded: false,
        audit_after: 0,
        accounts: Vec::new(),
        servers: Vec::new(),
        channels: Vec::new(),
        messages: Vec::new(),
        attachment_drafts: Vec::new(),
        composer_text: String::new(),
        composer_revision: String::new(),
        supports_attachments: false,
        supports_interactions: false,
        categories: Vec::new(),
        loose: Vec::new(),
        category_revision: 0,
        can_organize: false,
        supports_direct: false,
        direct_incomplete: false,
        direct_focus: String::new(),
        direct_drafts: Vec::new(),
        direct_threads: Vec::new(),
        supports_activity: false,
        presence: false,
        typing: false,
        typing_allowed: false,
        pinned_ids: Vec::new(),
        history_anchor: String::new(),
        search_token: String::new(),
        search_running: false,
        search_more: false,
        search_hits: Vec::new(),
        transfer_id: 0,
        transfer_route: String::new(),
        transfer_server: String::new(),
        transfer_kind: String::new(),
        transfer_file: 0,
        transfer_files: 0,
        transfer_done: 0,
        transfer_total: 0,
        members: Vec::new(),
        people: Vec::new(),
        devices: Vec::new(),
        requests: Vec::new(),
        requests_loaded: false,
        recoveries: Vec::new(),
        recoveries_loaded: false,
        recovery_after: String::new(),
        can_recover: false,
        server_profile: ffi::ServerPresentation::default(),
        roles: Vec::new(),
        role_target: empty_role_target(),
        role_members: empty_role_members(),
        channel_overrides: String::new(),
        audit: Vec::new(),
        profile: empty_profile(),
        avatar_draft: ffi::AvatarDraft::default(),
        server_icon_draft: ffi::AvatarDraft::default(),
        preferences: default_preferences(),
        notifications: Vec::new(),
    }
}

struct DirectoryRefresh {
    after: String,
    members: Vec<ffi::MemberRow>,
    devices: Vec<ffi::DeviceRow>,
    target: usize,
}

pub(super) struct Worker {
    registry: AccountRegistry,
    client: Option<Client>,
    enrollment: Option<cords_client_core::client::direct::devices::Enrollment>,
    join_preview: Option<(String, JoinIdentity)>,
    deployment_host_review: Option<(String, HostKeyReview)>,
    deployment_session: Option<DeploymentSession>,
    deployment_inventory: Option<HostInventory>,
    deployment_plan: Option<Plan>,
    view: ffi::Snapshot,
    output: Arc<Mutex<Option<ffi::Snapshot>>>,
    last_activity: Instant,
    policy: Option<AccountSummary>,
    channel_by_server: BTreeMap<String, String>,
    server_order: Vec<String>,
    scope: Arc<Mutex<Scope>>,
    draft_edits: Arc<DraftEdits>,
    sync_cursor: usize,
    server_health: BTreeMap<String, (bool, String)>,
    loaded_routes: BTreeMap<String, Vec<String>>,
    admission_checks: BTreeMap<String, Instant>,
    lock: Arc<LockSignal>,
    transfers: Arc<TransferSignal>,
    transfer_serial: u32,
    transfer_progress: watch::Sender<TransferProgress>,
    transfer_jobs: tokio::task::JoinSet<Result<AttachmentCompletion>>,
    live: Live,
    live_pending: BTreeSet<String>,
    environment: Arc<Environment>,
    alerts: Arc<Mutex<VecDeque<ffi::Alert>>>,
    classifier: Classifier,
    alert_targets: VecDeque<Approved>,
    directory_refresh: Option<DirectoryRefresh>,
    directory_due: Instant,
    role_due: Instant,
    metadata_retry: Instant,
    server_profile_due: Instant,
    profile_attempts: BTreeMap<String, Instant>,
    recoveries: BTreeMap<String, cords_protocol::roles::ChannelRecoveryCandidate>,
    people: BTreeMap<String, ffi::PersonRow>,
    history_scope: (String, String, String),
    search: Option<cords_client_core::client::search::Search>,
    jump_focus: Option<String>,
    history_end: Option<String>,
    history_limit: u32,
    avatar_draft: Option<Arc<crate::avatar::Draft>>,
    server_icon_draft: Option<(Arc<crate::avatar::Draft>, u64)>,
}
impl Worker {
    #[allow(clippy::too_many_arguments)] // Explicit lifecycle inputs; no hidden global runtime.
    pub(super) async fn run(
        state: PathBuf,
        migrations: PathBuf,
        ca: Option<PathBuf>,
        mut input: mpsc::Receiver<Envelope>,
        output: Arc<Mutex<Option<ffi::Snapshot>>>,
        activity: Arc<AtomicBool>,
        stopping: Arc<AtomicBool>,
        scope: Arc<Mutex<Scope>>,
        lock: Arc<LockSignal>,
        transfers: Arc<TransferSignal>,
        environment: Arc<Environment>,
        alerts: Arc<Mutex<VecDeque<ffi::Alert>>>,
        draft_edits: Arc<DraftEdits>,
        phase: &Cell<&'static str>,
    ) {
        let registry = match AccountRegistry::open(&state, &migrations, ca.as_deref()).await {
            Ok(registry) => registry,
            Err(error) => {
                let mut view = empty_snapshot();
                view.error = format!("Cannot open account registry: {error:#}");
                if let Ok(mut slot) = output.lock() {
                    *slot = Some(view);
                }
                return;
            }
        };
        let (transfer_progress, mut progress) = watch::channel(TransferProgress::default());
        let (live_events, mut events) = mpsc::channel(128);
        let mut worker = Self {
            registry,
            client: None,
            enrollment: None,
            join_preview: None,
            deployment_host_review: None,
            deployment_session: None,
            deployment_inventory: None,
            deployment_plan: None,
            view: empty_snapshot(),
            output,
            last_activity: Instant::now(),
            policy: None,
            channel_by_server: BTreeMap::new(),
            server_order: Vec::new(),
            scope,
            draft_edits,
            sync_cursor: 0,
            server_health: BTreeMap::new(),
            loaded_routes: BTreeMap::new(),
            admission_checks: BTreeMap::new(),
            lock: lock.clone(),
            transfers,
            transfer_serial: 0,
            transfer_progress,
            transfer_jobs: tokio::task::JoinSet::new(),
            live: Live::new(live_events),
            live_pending: BTreeSet::new(),
            environment,
            alerts,
            classifier: Classifier::default(),
            alert_targets: VecDeque::new(),
            directory_refresh: None,
            directory_due: Instant::now(),
            role_due: Instant::now(),
            metadata_retry: Instant::now(),
            server_profile_due: Instant::now(),
            profile_attempts: BTreeMap::new(),
            recoveries: BTreeMap::new(),
            people: BTreeMap::new(),
            history_scope: (String::new(), String::new(), String::new()),
            search: None,
            jump_focus: None,
            history_end: None,
            history_limit: 100,
            avatar_draft: None,
            server_icon_draft: None,
        };
        if let Err(error) = worker.refresh().await {
            worker.view.error = format!("{error:#}");
        }
        worker.publish();
        let mut tick = tokio::time::interval(Duration::from_secs(3));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut draft_tick = tokio::time::interval(Duration::from_millis(350));
        draft_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut previous = Instant::now();
        let signal = worker.transfers.clone();
        let mut inline_job = tokio::task::JoinSet::new();
        loop {
            phase.set("live subscription maintenance");
            if let Ok(mut link) = worker.environment.signals.lock() {
                if let Some(client) = worker.client.as_ref().filter(|_| {
                    worker.view.unlocked
                        && worker.view.connected
                        && !lock.pending()
                        && !stopping.load(Ordering::Acquire)
                }) {
                    client.maintain_activity(&mut link, &worker.view.route);
                } else {
                    link.clear();
                }
            }
            if stopping.load(Ordering::Acquire) {
                break;
            }
            if let Some(client) = &worker.client
                && let Err(error) = worker.live.update(client)
            {
                worker.view.error = format!("Cannot prepare live connection: {error:#}");
            }
            tokio::select! {
                biased;
                () = lock.wait() => {
                    phase.set("vault lock");
                    worker.priority_close(&lock, &mut input).await;
                }
                result = worker.transfer_jobs.join_next(), if !worker.transfer_jobs.is_empty() => {
                    if let Some(result) = result {
                        phase.set("attachment handoff");
                        tokio::select! {
                            biased;
                            () = lock.wait() => worker.priority_close(&lock, &mut input).await,
                            () = worker.finish_attachment_transfer(result) => {}
                        }
                    }
                }
                Ok(()) = progress.changed() => {
                    let progress = *progress.borrow_and_update();
                    if worker.view.transfer_id == progress.id {
                        worker.view.transfer_file = progress.file;
                        worker.view.transfer_done = progress.done;
                        worker.view.transfer_total = progress.total;
                        worker.publish();
                    }
                }
                command = input.recv() => {
                    let Some(envelope) = command else { break };
                    if stopping.load(Ordering::Acquire) { break; }
                    phase.set(match &envelope.command {
                        Command::Add(..) | Command::Remove(..) => "MLS roster change",
                        Command::Publish => "MLS KeyPackage publication",
                        Command::CreateChannel(..) => "channel creation",
                        Command::ReplaceChannel(..) | Command::RecoverChannel(..) => "channel succession",
                        Command::Join(..) | Command::SelectChannel(..) => "channel initialization",
                        Command::Unlock(..) => "vault unlock",
                        Command::Interact(..) => "message interaction",
                        Command::Send(..) => "outgoing submission",
                        Command::StageAttachments(..) | Command::PastePng(..) => "attachment staging",
                        Command::SaveAttachment(..) => "attachment retrieval",
                        Command::SaveChannelOverride(..) => "channel permissions",
                        Command::Sync => "manual synchronization",
                        _ => "account command",
                    });
                    worker.execute(envelope, &lock, &mut input, phase).await;
                    previous = Instant::now();
                }
                _ = draft_tick.tick(), if worker.client.is_some() => {
                    phase.set("composer draft storage");
                    if let Err(error) = worker.save_draft_edits().await {
                        worker.view.error = format!("Could not save composer draft: {error:#}");
                        worker.publish();
                    }
                }
                Some(event) = events.recv(), if worker.live_pending.is_empty() => {
                    phase.set("live event handling");
                    worker.live_pending.extend(worker.live.receive(event));
                    for _ in 0..127 {
                        let Ok(event) = events.try_recv() else { break };
                        worker.live_pending.extend(worker.live.receive(event));
                    }
                }
                () = signal.inline.changed.notified() => {
                    inline_job.abort_all();
                    if let Some(request) = signal.inline.pending() {
                        phase.set("inline preview");
                        let prepared = tokio::select! {
                            biased;
                            () = lock.wait() => {
                                worker.priority_close(&lock, &mut input).await;
                                continue;
                            }
                            item = request.prepare(&worker.view, worker.client.as_mut()) => item,
                        };
                        if signal.inline.current(request.ticket) {
                            inline_job.spawn(async move { request.complete(prepared).await });
                        }
                    }
                }
                Some(result) = inline_job.join_next(), if !inline_job.is_empty() => {
                    match result {
                        Ok((request, item)) => signal.inline.finish(&worker.view, &request, item),
                        Err(error) if error.is_panic() => signal.inline.clear(),
                        Err(_) => {}
                    }
                }
                _ = tick.tick() => {
                    phase.set("periodic synchronization");
                    let now = Instant::now();
                    if activity.swap(false, Ordering::AcqRel) { worker.last_activity = now; }
                    let suspended = now.duration_since(previous) > Duration::from_secs(20);
                    if worker.policy.as_ref().is_some_and(|policy|
                        (policy.lock_on_suspend && suspended) || policy.auto_lock_minutes.is_some_and(|minutes|
                            now.duration_since(worker.last_activity) >= Duration::from_secs(u64::from(minutes) * 60))) {
                        worker.close(false).await;
                        worker.view.notice = "Account locked".into();
                    } else {
                        if !worker.run_background_sync(None, &lock, &mut input).await {
                            continue;
                        }
                    }
                    // Network work is not evidence of operating-system suspend.
                    previous = Instant::now();
                    if let Err(error) = worker.refresh().await { worker.view.error = format!("Refresh failed: {error:#}"); }
                    worker.publish();
                }
                () = std::future::ready(()), if !worker.live_pending.is_empty() => {
                    phase.set("live synchronization");
                    if let Some(server) = worker.live_pending.pop_first() {
                        worker.run_background_sync(Some(&server), &lock, &mut input).await;
                        previous = Instant::now();
                    }
                }
                () = std::future::ready(()), if worker.view.search_running => {
                    phase.set("private history search");
                    worker.scan_history().await;
                }
            }
        }
        phase.set("shutdown");
        worker.close(false).await;
    }

    async fn execute(
        &mut self,
        envelope: Envelope,
        lock: &LockSignal,
        input: &mut mpsc::Receiver<Envelope>,
        phase: &Cell<&'static str>,
    ) {
        let roster = matches!(&envelope.command, Command::Add(..) | Command::Remove(..));
        self.view.error.clear();
        self.view.notice.clear();
        // Starting, paging and cancelling a read-only scan must not write
        // preferences or rebuild the entire conversation model.
        if matches!(
            &envelope.command,
            Command::FindPosts(..) | Command::SearchPage(..)
        ) {
            phase.set("private search request");
            if envelope.expected.account == self.view.account
                && envelope.expected.server == self.view.server
                && envelope.expected.route == self.view.route
                && !lock.pending()
                && let Err(error) = self.discovery(envelope.command).await
            {
                self.clear_search();
                self.view.error = error.to_string();
            }
            self.view.completed = self.view.completed.wrapping_add(1);
            self.publish();
            return;
        }
        if matches!(&envelope.command, Command::Authenticate) {
            self.view.notice = match self.view.admission.as_str() {
                "pending" => "Checking approval status…",
                "active" => "Authenticating…",
                _ => "Submitting membership request…",
            }
            .into();
            self.publish();
        }
        // Registry/filesystem transitions can span more than one
        // transaction. Complete them before dropping the account;
        // the native view is already hidden by the lock request.
        let local_transition = matches!(
            &envelope.command,
            Command::Create(..)
                | Command::BeginLink
                | Command::Link(..)
                | Command::Unlock(..)
                | Command::Migrate(..)
                | Command::RemoveAccount(..)
                | Command::Password(..)
                | Command::Preferences(..)
        );
        let result = if local_transition {
            Some(Box::pin(self.scoped_apply(envelope)).await)
        } else {
            tokio::select! {
                biased;
                () = lock.wait() => None,
                result = Box::pin(self.scoped_apply(envelope)) => Some(result),
            }
        };
        let Some(result) = result else {
            self.priority_close(lock, input).await;
            return;
        };
        if self.transfer_jobs.is_empty() {
            self.view.transfer_id = 0;
        }
        phase.set(if roster {
            "navigation storage after MLS roster change"
        } else {
            "navigation storage"
        });
        let result = match result {
            Ok(()) => self.save_navigation().await,
            Err(error) => Err(error),
        };
        if let Err(error) = result {
            self.view.error = format!("{error:#}");
            phase.set(if roster {
                "storage recovery after MLS roster error"
            } else {
                "account storage recovery"
            });
            // Restore the last durable state after a failed mutating
            // operation, exactly as the original desktop adapter did.
            if let Some(client) = self.client.as_mut()
                && let Err(reload) = client.reload().await
            {
                self.close(false).await;
                self.view.error = format!("Storage recovery failed; account locked: {reload:#}");
            }
        }
        if lock.pending() {
            self.priority_close(lock, input).await;
            return;
        }
        phase.set(if roster {
            "refresh after MLS roster change"
        } else {
            "account refresh"
        });
        if let Err(error) = self.refresh().await {
            self.view.error = format!("Refresh failed: {error:#}");
        }
        self.view.completed = self.view.completed.wrapping_add(1);
        self.publish();
    }

    async fn finish_attachment_transfer(
        &mut self,
        result: Result<Result<AttachmentCompletion>, tokio::task::JoinError>,
    ) {
        let id = self.view.transfer_id;
        let outcome = async {
            let completion = result??;
            ensure!(
                !self.transfers.cancelled(id),
                "Attachment transfer cancelled"
            );
            match completion {
                AttachmentCompletion::Upload(upload) => {
                    ensure!(
                        self.view.account == upload.scope.account,
                        "Attachment upload belongs to another account"
                    );
                    let client = self.client.as_mut().context("Account locked")?;
                    if client.conversations().iter().any(|t| t.id == upload.route) {
                        ensure!(
                            self.view.server == upload.scope.server,
                            "Select the original courier and retry the attachment draft"
                        );
                        client
                            .direct(
                                &upload.route,
                                cords_client_core::client::direct::Operation::Files(
                                    upload.body,
                                    upload.attachments,
                                ),
                            )
                            .await?;
                    } else {
                        client
                            .stage_uploaded_composer_message(
                                &upload.scope.server,
                                &upload.route,
                                &upload.body,
                                upload.attachments,
                                upload.revision.as_deref(),
                            )
                            .await?;
                    }
                    self.view.recorded_attachment_submission =
                        self.view.recorded_attachment_submission.wrapping_add(1);
                    self.live_pending.insert(upload.scope.server);
                    self.view.notice = "Attachment message queued".into();
                }
                AttachmentCompletion::Preview(item) => {
                    ensure!(
                        self.view.unlocked
                            && !self.view.revoked
                            && !self.view.burned
                            && self.view.account == item.account
                            && self.view.server == item.server
                            && self.view.route == item.route
                            && self.client.as_ref().is_some_and(|client| client
                                .cached_channel_name(&item.server, &item.route)
                                .is_some()),
                        "Conversation changed before opening the attachment"
                    );
                    *self
                        .transfers
                        .preview
                        .lock()
                        .map_err(|_| anyhow::anyhow!("Preview exchange failed"))? = Some(item);
                }
                AttachmentCompletion::Download {
                    account,
                    destination,
                    staging,
                } => {
                    ensure!(
                        self.view.account == account
                            && self.client.is_some()
                            && !self.view.revoked
                            && !self.view.burned,
                        "Account cannot publish this download"
                    );
                    staging.publish(&destination).map_err(|error| {
                        if error.kind() == std::io::ErrorKind::AlreadyExists {
                            anyhow::anyhow!("A file already exists at the selected destination")
                        } else {
                            anyhow::anyhow!(
                                "Could not save the verified attachment: {}",
                                error.kind()
                            )
                        }
                    })?;
                    self.view.notice = "Attachment saved".into();
                }
            }
            Ok::<(), anyhow::Error>(())
        }
        .await;
        self.transfers.activate(0);
        self.view.transfer_id = 0;
        if let Err(error) = outcome {
            self.view.error = format!("{error:#}");
            if let Some(client) = self.client.as_mut()
                && let Err(reload) = client.reload().await
            {
                self.close(false).await;
                self.view.error = format!("Storage recovery failed; account locked: {reload:#}");
            }
        }
        if let Err(error) = self.refresh().await {
            self.view.error = format!("Refresh failed: {error:#}");
        }
        self.publish();
    }

    async fn priority_close(&mut self, lock: &LockSignal, input: &mut mpsc::Receiver<Envelope>) {
        // Dropping the interrupted future rolls back an unfinished SQLite
        // transaction. shutdown() waits for outstanding database work before
        // releasing the vault. Remote acceptance may already have happened;
        // never silently replay the interrupted operation.
        let mut sign_out = lock.sign_out();
        while input.try_recv().is_ok() {}
        let mut recovery_error =
            (!self.view.error.is_empty()).then(|| std::mem::take(&mut self.view.error));
        if sign_out
            && let Some(client) = self.client.as_mut()
            && let Err(error) = client.reload().await
        {
            sign_out = false;
            recovery_error = Some(format!(
                "Account locked, but sign-out could not recover durable state: {error:#}"
            ));
        }
        self.close(sign_out).await;
        if let Some(error) = recovery_error {
            self.view.error = error;
        }
        self.view.notice =
            "Account locked; any interrupted remote operation must be reviewed after unlocking"
                .into();
        if let Err(error) = self.refresh_accounts().await {
            self.view.error = format!("Cannot refresh locked account picker: {error:#}");
        }
        self.view.completed = self.view.completed.wrapping_add(1);
        lock.request.store(0, Ordering::Release);
        self.publish();
    }

    fn publish(&self) {
        self.transfers.inline.revalidate(&self.view);
        let policy = self.policy.as_ref().map_or(3, |policy| {
            u8::from(policy.lock_on_os_lock) | (u8::from(policy.lock_on_suspend) << 1)
        });
        self.lock.policy.store(policy, Ordering::Release);
        match self.scope.lock() {
            Ok(mut scope) => {
                *scope = Scope {
                    account: self.view.account.clone(),
                    server: self.view.server.clone(),
                    route: self.view.route.clone(),
                    direct_focus: self.view.direct_focus.clone(),
                }
            }
            Err(error) => eprintln!("Cords scope exchange failed: {error}"),
        }
        match self.output.lock() {
            Ok(mut slot) => {
                let mut view = self.view.clone();
                if self.search.is_some() && !self.search_current() {
                    discovery::reset(&mut view);
                }
                *slot = Some(view);
            }
            Err(error) => eprintln!("Cords presentation exchange failed: {error}"),
        }
    }

    async fn run_background_sync(
        &mut self,
        server: Option<&str>,
        lock: &LockSignal,
        input: &mut mpsc::Receiver<Envelope>,
    ) -> bool {
        let result = tokio::select! {
            biased;
            () = lock.wait() => None,
            result = self.synchronize_next(server) => Some(result),
        };
        match result {
            None => {
                self.priority_close(lock, input).await;
                return false;
            }
            Some(Err(error)) => {
                self.close(false).await;
                self.view.error = format!("Storage recovery failed; account locked: {error:#}");
            }
            Some(Ok(())) => {}
        }
        if server.is_some() {
            if let Err(error) = self.refresh().await {
                self.view.error = format!("Refresh failed: {error:#}");
            }
            self.publish();
        }
        self.client.is_some() || server.is_none()
    }

    async fn synchronize_next(&mut self, live_server: Option<&str>) -> Result<()> {
        let started = Instant::now();
        let Some(client) = self.client.as_mut() else {
            return Ok(());
        };
        if client.is_burned() {
            return Ok(());
        }
        let servers: Vec<_> = client
            .servers()
            .into_iter()
            .filter(|server| {
                !server.archived
                    && live_server.map_or_else(
                        || self.live.sync_due(&server.server_id),
                        |id| id == server.server_id && server.admission_state == "active",
                    )
            })
            .collect();
        if servers.is_empty() {
            // A healthy socket postpones relay polling, never the independent
            // role, directory and profile deadlines of the foreground account.
            return self.refresh_metadata(started, live_server).await;
        }
        self.sync_cursor %= servers.len();
        let pending = servers[self.sync_cursor].admission_state == "pending";
        let id = &servers[self.sync_cursor].server_id;
        if live_server.is_none() {
            self.sync_cursor = (self.sync_cursor + 1) % servers.len();
        }
        // Admission checks use possession challenges; bound their background rate.
        if pending
            && self
                .admission_checks
                .get(id)
                .is_some_and(|next| Instant::now() < *next)
        {
            return Ok(());
        }
        self.admission_checks
            .insert(id.clone(), Instant::now() + Duration::from_secs(30));
        let health = self.server_health.entry(id.clone()).or_default();
        match client.synchronize_server(id).await {
            Ok(result) => {
                health.0 = true;
                if id == &self.view.server
                    && self.view.error == format!("Synchronization failed: {}", health.1)
                {
                    self.view.error.clear();
                }
                health.1.clear();
                self.classify(id, &result)?;
            }
            Err(error) => {
                health.0 = false;
                health.1 = sync_failure(&error);
                client.reload().await?;
            }
        }
        self.live.synced(id);
        self.refresh_metadata(started, live_server).await
    }

    async fn refresh_metadata(
        &mut self,
        started: Instant,
        live_server: Option<&str>,
    ) -> Result<()> {
        // The signed server actions are refreshed by relay synchronization.
        // Bring the workspace forward on a new revision, without fetching
        // the directory on every application message.
        if self
            .client
            .as_ref()
            .and_then(|client| client.cached_effective_actions(None))
            .is_some_and(|actions| actions.policy_revision > self.view.revision)
        {
            self.role_due = Instant::now();
        }
        if live_server.is_some() {
            return Ok(());
        }
        // Metadata is lower priority than relay synchronization. One page or
        // profile per tick shares the existing 30-second scheduling budget.
        let budget = Duration::from_secs(30).saturating_sub(started.elapsed());
        if budget >= Duration::from_secs(1)
            && self
                .client
                .as_ref()
                .is_some_and(|c| c.status().admission_state == "active")
            && Instant::now() >= self.metadata_retry
            && self
                .server_health
                .get(&self.view.server)
                .is_some_and(|health| health.0)
        {
            let result =
                tokio::time::timeout(budget.min(Duration::from_secs(15)), self.presentation())
                    .await;
            let error = match result {
                Ok(Ok(())) => None,
                Ok(Err(error)) => Some(format!("Member/profile refresh failed: {error:#}")),
                Err(_) => Some(
                    "Member/profile refresh exceeded its deadline; cached presentation retained"
                        .into(),
                ),
            };
            if let Some(error) = error {
                self.client
                    .as_mut()
                    .context("Account locked")?
                    .reload()
                    .await?;
                self.view.presentation_error = error;
                self.directory_refresh = None;
                self.metadata_retry = Instant::now() + Duration::from_secs(30);
            }
        }
        Ok(())
    }

    fn classify(
        &mut self,
        server: &str,
        result: &cords_client_core::client::SyncResult,
    ) -> Result<()> {
        self.loaded_routes
            .insert(server.into(), result.loaded_routes.clone());
        let client = self.client.as_ref().context("Account locked")?;
        let preferences = notification_preferences(&client.ui_preferences())?;
        let context = notifications::Context {
            account: &self.view.account,
            unlocked: !self.lock.pending(),
            visible_route: self.environment.visible.load(Ordering::Acquire).then(|| {
                notifications::Route {
                    server: self.view.server.clone(),
                    channel: self.view.route.clone(),
                }
            }),
            platform_allowed: self.environment.allowed.load(Ordering::Acquire),
        };
        let approved = self
            .classifier
            .classify(server, result, &context, &preferences)?;
        let mut alerts = self
            .alerts
            .lock()
            .map_err(|_| anyhow::anyhow!("Notification exchange failed"))?;
        for alert in approved {
            if alerts.len() == 32 {
                alerts.pop_front();
            }
            alerts.push_back(ffi::Alert {
                id: alert.id.clone(),
                title: alert.title.clone(),
                body: alert.body.clone(),
                label: String::new(),
            });
            if self.alert_targets.len() == 32 {
                self.alert_targets.pop_front();
            }
            self.alert_targets.retain(|old| old.route != alert.route);
            self.alert_targets.push_back(alert);
        }
        Ok(())
    }

    async fn save_mute(&mut self, route: Option<String>, muted: bool) -> Result<()> {
        let client = self.client.as_mut().context("Account locked")?;
        let server = client.status().server_id;
        ensure!(!server.is_empty(), "Select a server first");
        let mut value = client.ui_preferences();
        let mut preferences = notification_preferences(&value)?;
        let (key, updated) = if let Some(channel) = route {
            ensure!(
                client
                    .cached_channels()
                    .iter()
                    .any(|entry| entry.channel_id == channel),
                "Channel is unavailable on the selected server"
            );
            let target = notifications::Route { server, channel };
            if muted {
                preferences.muted_routes.insert(target);
            } else {
                preferences.muted_routes.remove(&target);
            }
            (
                "muted_routes",
                serde_json::to_value(&preferences.muted_routes)?,
            )
        } else {
            if muted {
                preferences.muted_servers.insert(server);
            } else {
                preferences.muted_servers.remove(&server);
            }
            (
                "muted_servers",
                serde_json::to_value(&preferences.muted_servers)?,
            )
        };
        let object = value
            .as_object_mut()
            .context("Invalid preference document")?
            .entry("notifications")
            .or_insert_with(|| serde_json::json!({}));
        ensure!(
            object.is_object(),
            "Invalid notification preference document"
        );
        object[key] = updated;
        client.save_ui_preferences(value).await?;
        self.alerts
            .lock()
            .map_err(|_| anyhow::anyhow!("Notification exchange failed while saving mute"))?
            .clear();
        self.alert_targets.retain(|alert| {
            !preferences.muted_servers.contains(&alert.route.server)
                && !preferences.muted_routes.contains(&alert.route)
        });
        self.view.notice = if muted {
            "Notifications muted"
        } else {
            "Notifications unmuted"
        }
        .into();
        Ok(())
    }

    async fn activate(&mut self, client: Client) -> Result<()> {
        self.enrollment = None;
        self.view.link_public.clear();
        let account = client.status().account_id;
        let policy = self
            .registry
            .list()
            .await?
            .into_iter()
            .find(|entry| entry.account_id == account)
            .context("Account is absent from registry")?;
        let (order, channels) = navigation(&client.ui_preferences())?;
        self.server_order = order;
        self.channel_by_server = channels;
        self.client = Some(client);
        self.policy = Some(policy);
        self.reset_server_views();
        self.last_activity = Instant::now();
        self.view.notice = "Account unlocked".into();
        Ok(())
    }
    async fn save_navigation(&mut self) -> Result<()> {
        let Some(client) = self.client.as_mut() else {
            return Ok(());
        };
        let mut value = client.ui_preferences();
        let (mut order, mut channels) = navigation(&value)?;
        let known: Vec<_> = client
            .servers()
            .into_iter()
            .map(|server| server.server_id)
            .collect();
        order.retain(|id| known.contains(id));
        for id in &known {
            if !order.contains(id) {
                order.push(id.clone());
            }
        }
        channels.retain(|server, _| known.contains(server));
        let active = client.status().server_id;
        if !self.view.route.is_empty()
            && client
                .cached_channels()
                .iter()
                .any(|channel| channel.channel_id == self.view.route)
        {
            channels.insert(active, self.view.route.clone());
        }
        let saved = serde_json::json!({"serverOrder": order, "channels": channels});
        if value.get("qtNavigation") != Some(&saved) {
            value
                .as_object_mut()
                .context("Invalid preference document")?
                .insert("qtNavigation".into(), saved);
            client
                .save_ui_preferences(value)
                .await
                .context("Cannot persist account navigation")?;
        }
        self.server_order = order;
        self.channel_by_server = channels;
        Ok(())
    }
    async fn save_draft_edits(&self) -> Result<()> {
        let edits = {
            let mut edits = self
                .draft_edits
                .lock()
                .map_err(|_| anyhow::anyhow!("Composer draft exchange failed"))?;
            std::mem::take(&mut *edits)
        };
        let Some(client) = &self.client else {
            return Ok(());
        };
        let mut failure = None;
        for ((account, server, route), (revision, text)) in edits {
            if account == self.view.account
                && let Err(error) = client
                    .save_composer_draft(&server, &route, &revision, &text)
                    .await
            {
                failure = Some(error);
                if let Ok(mut pending) = self.draft_edits.lock() {
                    pending
                        .entry((account, server, route))
                        .or_insert((revision, text));
                }
            }
        }
        failure.map_or(Ok(()), Err)
    }

    async fn close(&mut self, sign_out: bool) {
        if let Ok(mut link) = self.environment.signals.lock() {
            link.clear();
        }
        self.clear_search();
        self.live.clear();
        self.live_pending.clear();
        self.transfers.inline.clear();
        self.transfer_jobs.shutdown().await;
        if let Ok(mut preview) = self.transfers.preview.lock() {
            *preview = None;
        }
        self.transfers.activate(0);
        let draft_failure = self.save_draft_edits().await.err();
        if let Ok(mut pending) = self.draft_edits.lock() {
            pending.clear();
        }
        let mut failure = None;
        if let Some(mut client) = self.client.take() {
            if sign_out {
                failure = client.sign_out().await.err();
            }
            client.shutdown().await;
        }
        let accounts = std::mem::take(&mut self.view.accounts);
        let legacy = self.view.legacy;
        let completed = self.view.completed;
        self.view = empty_snapshot();
        self.enrollment = None;
        self.deployment_session = None;
        self.deployment_inventory = None;
        self.deployment_plan = None;
        self.recoveries.clear();
        self.view.completed = completed;
        self.view.accounts = accounts;
        self.view.legacy = legacy;
        self.policy = None;
        self.avatar_draft = None;
        self.server_icon_draft = None;
        self.history_scope = (String::new(), String::new(), String::new());
        self.jump_focus = None;
        self.history_end = None;
        self.history_limit = 100;
        self.channel_by_server.clear();
        self.server_order.clear();
        self.server_health.clear();
        self.loaded_routes.clear();
        self.admission_checks.clear();
        self.sync_cursor = 0;
        self.classifier = Classifier::default();
        self.alert_targets.clear();
        self.people.clear();
        self.profile_attempts.clear();
        self.directory_refresh = None;
        match self.alerts.lock() {
            Ok(mut alerts) => alerts.clear(),
            Err(error) => failure = Some(anyhow::anyhow!("Notification cleanup failed: {error}")),
        }
        if let Some(error) = failure {
            self.view.error = format!("Sign-out could not remove session: {error:#}");
        } else if let Some(error) = draft_failure {
            self.view.error = format!("Account locked. Could not save composer draft: {error:#}");
        }
    }

    async fn scoped_apply(&mut self, envelope: Envelope) -> Result<()> {
        self.save_draft_edits()
            .await
            .context("Could not save composer draft")?;
        let account_scoped = !matches!(
            envelope.command,
            Command::Refresh
                | Command::Create(..)
                | Command::BeginLink
                | Command::Link(..)
                | Command::Unlock(..)
                | Command::Migrate(..)
                | Command::RemoveAccount(..)
        );
        let server_scoped = account_scoped
            && !matches!(
                envelope.command,
                Command::Trust(..)
                    | Command::InspectJoin(..)
                    | Command::ConfirmJoin(..)
                    | Command::TestDeployment(..)
                    | Command::ConfirmDeploymentHost(..)
                    | Command::VerifyDeploymentSudo(..)
                    | Command::CloseDeploymentPreflight
                    | Command::PrepareDeployment(..)
                    | Command::ApplyDeployment(..)
                    | Command::ResumeDeployment(..)
                    | Command::DismissDeployment(..)
                    | Command::SaveDeploymentProxyAddress(..)
                    | Command::SelectServer(..)
                    | Command::Preferences(..)
                    | Command::Password(..)
                    | Command::Burn
                    | Command::RetryBurns
                    | Command::ActivateAlert(..)
            );
        if account_scoped {
            ensure!(
                envelope.expected.account == self.view.account,
                "Account changed before operation; reopen the current view"
            );
        }
        if server_scoped {
            ensure!(
                envelope.expected.server == self.view.server,
                "Server changed before operation; review the current target"
            );
        }
        if matches!(envelope.command, Command::OpenHit(..)) {
            ensure!(
                envelope.expected.route == self.view.route,
                "Search context changed"
            );
            return self.discovery(envelope.command).await;
        }
        Box::pin(self.apply(envelope.command)).await
    }
    #[allow(clippy::too_many_lines)] // One exhaustive typed operation-to-core mapping.
    async fn apply(&mut self, command: Command) -> Result<()> {
        match command {
            Command::Refresh => return Ok(()),
            Command::BeginLink => {
                ensure!(
                    self.client.is_none() && self.view.device_pilot,
                    "Device linking unavailable"
                );
                let key = cords_client_core::client::direct::devices::Enrollment::generate();
                self.view.link_public = key.public_key();
                self.enrollment = Some(key);
                return Ok(());
            }
            Command::Link(name, password, account, certificate) => {
                ensure!(
                    self.client.is_none() && self.view.device_pilot,
                    "Device linking unavailable"
                );
                let record = serde_json::from_str(&certificate).context("Invalid authorization")?;
                let key = self
                    .enrollment
                    .as_ref()
                    .context("Start a fresh device link")?;
                let time = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)?
                    .as_secs();
                let device = key
                    .finish(&account, record, time)
                    .context("Check the account and device key before linking")?;
                let client = self.registry.link_device(&name, &password, device).await?;
                return self.activate(client).await;
            }
            Command::Create(name, password, weak) => {
                ensure!(self.client.is_none(), "Lock the current account first");
                let client = self.registry.create(&name, &password, weak).await?;
                return self.activate(client).await;
            }
            Command::Unlock(account, password) => {
                ensure!(self.client.is_none(), "Lock the current account first");
                let client = self.registry.unlock(&account, &password).await?;
                return self.activate(client).await;
            }
            Command::Migrate(name, old, password, weak) => {
                ensure!(self.client.is_none(), "Lock the current account first");
                let client = self
                    .registry
                    .migrate_legacy(
                        (!old.is_empty()).then_some(old.as_str()),
                        &password,
                        &name,
                        weak,
                    )
                    .await?;
                return self.activate(client).await;
            }
            Command::RemoveAccount(account, password) => {
                if self
                    .client
                    .as_ref()
                    .is_some_and(|c| c.status().account_id == account)
                {
                    self.close(false).await;
                }
                self.registry.remove(&account, &password).await?;
                return Ok(());
            }
            _ => {}
        }
        let client = self
            .client
            .as_mut()
            .context("Unlock a local account first")?;
        match command {
            Command::Password(account, old, password, weak) => {
                ensure!(
                    client.status().account_id == account,
                    "Active account changed; reopen settings"
                );
                let name = client
                    .ui_preferences()
                    .get("displayName")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                ensure!(
                    !assess_password(&password, &name).weak || weak,
                    "Review the weak-password warning before continuing"
                );
                client
                    .change_password_with_policy(old.as_bytes(), password.as_bytes(), weak)
                    .await?;
                self.view.notice = "Local password changed".into();
            }
            Command::TestDeployment(endpoint, authentication) => {
                self.deployment_host_review = None;
                self.deployment_session = None;
                self.deployment_inventory = None;
                self.deployment_plan = None;
                self.view.deployment = ffi::DeploymentPreflight::default();
                match client
                    .test_deployment_connection(&endpoint, authentication)
                    .await?
                {
                    ConnectionTest::ReviewHost(review) => {
                        self.view.deployment.host = review.host.clone();
                        self.view.deployment.port = review.port;
                        self.view.deployment.algorithm = review.algorithm.clone();
                        self.view.deployment.fingerprint = review.fingerprint.clone();
                        self.view.deployment.previous = review.previous.clone().unwrap_or_default();
                        self.deployment_host_review = Some((self.view.account.clone(), review));
                    }
                    ConnectionTest::Authenticated(inventory, session) => {
                        self.view.deployment.architecture = inventory.architecture.clone();
                        self.view.deployment.distribution = inventory.distribution.clone();
                        self.view.deployment.distribution_like =
                            inventory.distribution_like.clone();
                        self.view.deployment.distribution_version =
                            inventory.distribution_version.clone();
                        use cords_client_core::deployment::native::Backend;
                        self.view.deployment.native_status = match Backend::select(&inventory) {
                            Ok(backend) => match tokio::time::timeout(
                                Duration::from_secs(5),
                                backend.probe(&session),
                            )
                            .await
                            {
                                Ok(Ok(())) => {
                                    let available = backend.verified_for(&inventory)
                                        || (cfg!(debug_assertions)
                                            && std::env::var_os("CORDS_DEV_NATIVE_INSTALL")
                                                .is_some_and(|value| value == "1"));
                                    self.view.deployment.native_available = available;
                                    if available {
                                        format!(
                                            "{} is available for native installation.",
                                            backend.postgres_package()
                                        )
                                    } else {
                                        format!(
                                            "{} is available. Native installation is pending for this build.",
                                            backend.postgres_package()
                                        )
                                    }
                                }
                                Ok(Err(error)) => error.to_string(),
                                Err(_) => "The native compatibility check timed out.".into(),
                            },
                            Err(error) => error.to_string(),
                        };
                        self.view.deployment.root = inventory.root;
                        self.view.deployment.docker = inventory.docker;
                        self.view.deployment.compose = inventory.compose;
                        self.view.deployment.docker_access = inventory.docker_access;
                        self.view.deployment.passwordless_sudo = inventory.passwordless_sudo;
                        self.deployment_session = Some(session);
                        self.deployment_inventory = Some(inventory);
                    }
                }
            }
            Command::ConfirmDeploymentHost(fingerprint) => {
                let (account, review) = self
                    .deployment_host_review
                    .take()
                    .context("Test the SSH connection before confirming the host")?;
                ensure!(
                    account == self.view.account && review.fingerprint == fingerprint,
                    "SSH host verification changed; test the connection again"
                );
                client.confirm_deployment_host(&review).await?;
                self.view.deployment = ffi::DeploymentPreflight::default();
                self.view.notice =
                    "SSH host key saved. Test the connection to authenticate.".into();
            }
            Command::VerifyDeploymentSudo(password) => {
                let session = self
                    .deployment_session
                    .as_ref()
                    .context("Test the SSH connection first")?;
                self.view.deployment.sudo_verified = false;
                session.verify_sudo(password).await?;
                self.view.deployment.sudo_verified = true;
            }
            Command::CloseDeploymentPreflight => {
                self.deployment_session = None;
                self.deployment_host_review = None;
                self.deployment_inventory = None;
                self.deployment_plan = None;
                self.view.deployment = ffi::DeploymentPreflight::default();
            }
            Command::PrepareDeployment(
                method,
                name,
                origin,
                image,
                mut options,
                [certificate, key, ca, upstream_name],
            ) => {
                self.deployment_plan = None;
                self.view.deployment.plan_id.clear();
                self.view.deployment.plan_summary.clear();
                self.view.deployment.stage.clear();
                self.view.deployment.backend_ready = false;
                self.view.deployment.backend_certificate_pem.clear();
                self.view.deployment.finished = false;
                let session = self
                    .deployment_session
                    .as_ref()
                    .context("Test the SSH connection first")?;
                let inventory = self
                    .deployment_inventory
                    .as_ref()
                    .context("Host prerequisites are unavailable")?;
                ensure!(
                    method != Method::Native || self.view.deployment.native_available,
                    "Native installation is unavailable for this host"
                );
                if !certificate.is_empty() || !key.is_empty() {
                    ensure!(
                        !certificate.is_empty() && !key.is_empty(),
                        "Select a certificate chain and matching private key"
                    );
                    let files = tokio::task::spawn_blocking(move || {
                        let ca = (!ca.is_empty()).then(|| PathBuf::from(ca));
                        cords_client_core::deployment::certificate::CertificateFiles::load(
                            std::path::Path::new(&certificate),
                            std::path::Path::new(&key),
                            ca.as_deref(),
                        )
                    })
                    .await??;
                    options = options.with_certificate(files, &origin, &upstream_name)?;
                }
                let plan =
                    Plan::new(method, session, inventory, &name, &origin, &image, options).await?;
                self.view.deployment.plan_id = plan.id().into();
                self.view.deployment.plan_summary = plan.summary();
                self.view.deployment.plan_needs_password = plan.needs_password();
                self.deployment_plan = Some(plan);
            }
            Command::ApplyDeployment(confirmation, password, cancellation) => {
                let session = self
                    .deployment_session
                    .as_ref()
                    .context("Test the SSH connection first")?;
                let plan = self
                    .deployment_plan
                    .as_mut()
                    .context("Review the installation plan first")?;
                let output = self.output.clone();
                let view = &mut self.view;
                let result = Box::pin(plan.apply(session, client, &confirmation, &password, |stage| {
                    ensure!(!cancellation.load(Ordering::Acquire), "Deployment stopped before the next operation. Retry uses the same project and keeps its data.");
                    view.deployment.stage = stage.label().into();
                    if let Ok(mut slot) = output.lock() { *slot = Some(view.clone()); }
                    Ok(())
                })).await;
                view.deployment.backend_ready = plan.backend_ready();
                view.deployment.backend_certificate_pem = plan
                    .backend_certificate_pem()
                    .unwrap_or_default()
                    .to_owned();
                view.deployment.plan_needs_password = plan.needs_password();
                if let Ok(identity) = &result {
                    self.view.deployment.plan_summary.clone_from(identity);
                    self.view.deployment.finished = true;
                    self.view.deployment.stage =
                        "Owner enrolled. Server added to the sidebar and opened.".into();
                    self.view.deployment.plan_id.clear();
                    self.deployment_plan = None;
                    self.deployment_session = None;
                    self.reset_server_views();
                }
                result?;
            }
            Command::ResumeDeployment(id, password, cancellation) => {
                let record = client
                    .deployment_recovery()
                    .find(|record| record.id == id)
                    .context("The saved deployment could not be found")?
                    .clone();
                let ssh = self
                    .deployment_session
                    .as_ref()
                    .zip(self.deployment_inventory.as_ref());
                let output = self.output.clone();
                let view = &mut self.view;
                let result = record
                    .resume(client, ssh, &password, |stage| {
                        ensure!(
                            !cancellation.load(Ordering::Acquire),
                            "Deployment recovery stopped before the next operation"
                        );
                        view.deployment.stage = stage.label().into();
                        if let Ok(mut slot) = output.lock() {
                            *slot = Some(view.clone());
                        }
                        Ok(())
                    })
                    .await?;
                self.view.deployment.plan_summary = result;
                self.view.deployment.stage =
                    "Server ownership verified. Server opened in the sidebar.".into();
                self.view.deployment.finished = true;
                self.deployment_plan = None;
                self.deployment_session = None;
                self.reset_server_views();
            }
            Command::DismissDeployment(id) => {
                client.dismiss_deployment_recovery(&id).await?;
                if self
                    .deployment_plan
                    .as_ref()
                    .is_some_and(|plan| plan.id() == id)
                {
                    self.deployment_plan = None;
                    self.view.deployment = ffi::DeploymentPreflight::default();
                }
            }
            Command::SaveDeploymentProxyAddress(id, address) => {
                client.save_deployment_proxy_address(&id, address).await?;
            }
            Command::InspectJoin(origin, file) => {
                self.join_preview = None;
                self.view.join_origin.clear();
                let pem = if let Some(path) = file {
                    Some(
                        tokio::task::spawn_blocking(move || -> Result<Vec<u8>> {
                            use std::io::Read as _;
                            const LIMIT: u64 = 256 * 1024;
                            ensure!(
                                std::fs::metadata(&path)?.is_file(),
                                "Choose a certificate file"
                            );
                            let mut pem = Vec::new();
                            std::fs::File::open(path)?
                                .take(LIMIT + 1)
                                .read_to_end(&mut pem)?;
                            ensure!(
                                pem.len() as u64 <= LIMIT,
                                "The certificate file exceeds 256 KiB"
                            );
                            Ok(pem)
                        })
                        .await??,
                    )
                } else {
                    None
                };
                let preview = client.inspect_join_with_pem(&origin, pem).await?;
                self.view.join_origin.clone_from(&preview.origin);
                self.view.join_name.clone_from(&preview.server_name);
                self.view.join_server_id.clone_from(&preview.server_id);
                self.view.join_ownership.clone_from(&preview.ownership);
                self.view.join_description = preview.description.clone().unwrap_or_default();
                self.view.join_owner = preview.owner_account_id.clone().unwrap_or_default();
                self.view.join_tls_key.clone_from(&preview.tls_public_key);
                self.view.join_certificate_trust = preview.certificate_trust.into();
                self.join_preview = Some((self.view.account.clone(), preview));
            }
            command @ (Command::Trust(_) | Command::ConfirmJoin(_)) => {
                let status = match command {
                    Command::Trust(origin) => client.trust(&origin).await?,
                    Command::ConfirmJoin(origin) => {
                        let (account, preview) = self
                            .join_preview
                            .take()
                            .context("Verify the server first")?;
                        self.view.join_origin.clear();
                        ensure!(
                            account == self.view.account && preview.origin == origin,
                            "Verify this server first"
                        );
                        client.trust_inspected(&preview).await?
                    }
                    _ => unreachable!(),
                };
                // Adding a claimed server includes admission, not just local
                // trust. Sync must not be the first operation on a non-member.
                if status.ownership_state == "CLAIMED" {
                    let status = client.request_admission().await?;
                    self.view.notice = admission_notice(&status.admission_state).into();
                }
                self.server_health.remove(&client.status().server_id);
                self.reset_server_views();
            }
            Command::SelectServer(server) => {
                self.channel_by_server
                    .insert(client.status().server_id, self.view.route.clone());
                if server.is_empty() {
                    client.deselect_server().await?;
                } else {
                    client.select_server(&server).await?;
                }
                self.reset_server_views();
                self.view.route = self
                    .channel_by_server
                    .get(&server)
                    .cloned()
                    .unwrap_or_default();
            }
            Command::Authenticate => {
                let status = client.request_admission().await?;
                self.view.notice = admission_notice(&status.admission_state).into();
            }
            Command::Claim(code) => {
                client.claim_ownership(&code).await?;
                self.view.notice = "Ownership claimed".into();
            }
            Command::Recover(code) => {
                client.recover_owner(&code).await?;
                self.view.notice = "Ownership recovered".into();
            }
            Command::Designate(account) => {
                self.view.notice = client.designate_successor(&account).await?;
            }
            Command::Accept(hash) => {
                client.accept_successor(&hash).await?;
                self.view.notice = "Successor accepted".into();
            }
            Command::RemoveServer(server, local) => {
                let result = client.remove_server(&server, local).await?;
                self.view.notice = result.warning.unwrap_or_else(|| {
                    if result.remote_confirmed {
                        "Departure verified".into()
                    } else {
                        "Removed locally".into()
                    }
                });
                self.reset_server_views();
            }
            Command::ArchiveServer(server) => {
                client.archive_server(&server).await?;
                self.reset_server_views();
            }
            Command::Burn => {
                let result = client.burn_identity().await?;
                self.view.notice = format!(
                    "Identity burned; {} deliveries pending",
                    result.pending.len()
                );
            }
            Command::RetryBurns => {
                let result = client.retry_pending_burns().await?;
                self.view.notice = format!("{} deliveries pending", result.pending.len());
            }
            Command::FindPosts(..) | Command::OpenHit(..) | Command::SearchPage(..) => {
                anyhow::bail!("Search requires a verified source channel")
            }
            Command::SelectChannel(route) => {
                ensure!(
                    client
                        .cached_channels()
                        .iter()
                        .any(|channel| channel.channel_id == route),
                    "Channel is unavailable on the selected server"
                );
                self.view.route = route;
            }
            Command::NewerMessages(route) => {
                ensure!(
                    route == self.view.route && self.view.history_newer,
                    "Conversation changed"
                );
                let anchor = self
                    .view
                    .messages
                    .last()
                    .context("No cached history")?
                    .id
                    .clone();
                self.history_end = Some(client.page_after(&route, &anchor, 90).await?);
                self.jump_focus = Some(anchor);
                self.history_limit = 100;
            }
            Command::OlderMessages(route) => {
                ensure!(
                    route == self.view.route,
                    "Conversation changed; reopen its history"
                );
                ensure!(
                    self.view.history_older,
                    "No older cached messages are available"
                );
                let end_index = if self.view.messages.len() >= 300 {
                    self.view.messages.len() - 101
                } else {
                    self.view
                        .messages
                        .len()
                        .checked_sub(1)
                        .context("No cached history")?
                };
                self.jump_focus = None;
                self.history_end = Some(self.view.messages[end_index].id.clone());
                self.history_limit = (self.history_limit + 100).min(300);
            }
            Command::SavePlace(route, target) => {
                ensure!(route == self.view.route, "Conversation changed");
                client
                    .save_place(&self.view.account, &self.view.server, &route, &target)
                    .await?;
            }
            Command::MarkRead(route, target) => {
                ensure!(route == self.view.route, "Conversation changed");
                client
                    .mark_read(&self.view.account, &self.view.server, &route, &target)
                    .await?;
            }
            Command::LinkData(action, text) => {
                self.view.link_result.clear();
                ensure!(
                    self.view.device_pilot && client.supports_direct(),
                    "Select a development courier"
                );
                self.view.link_result = match action.as_str() {
                    "certify" => serde_json::to_string(&client.certify_device(&text).await?)?,
                    "offer" => serde_json::to_string(&client.offer_direct_device(&text).await?)?,
                    "exportProof" => client.direct_evidence(&self.view.direct_focus)?,
                    "importProof" => {
                        serde_json::to_string(&client.offer_with_evidence(&text).await?)?
                    }
                    _ => String::new(),
                };
            }
            Command::DirectRefresh => client.refresh_direct().await?,
            Command::DirectHide => self.view.direct_focus.clear(),
            Command::DirectRequest(account) => {
                self.view.direct_focus = client.request_direct(&account).await?;
            }
            Command::Direct(key, op) => {
                use cords_client_core::client::direct::Operation;
                if matches!(op, Operation::Read) {
                    self.view.direct_focus.clone_from(&key);
                } else {
                    ensure!(self.view.direct_focus == key, "Open the conversation first");
                }
                if let Operation::Send(ref text) = op {
                    client.direct(&key, Operation::Draft(text.clone())).await?;
                }
                client.direct(&key, op).await?;
            }
            Command::ShareActivity(route, enabled) => {
                ensure!(
                    route.is_empty() || route == self.view.route,
                    "Channel changed"
                );
                if !enabled && let Ok(mut link) = self.environment.signals.lock() {
                    link.clear();
                }
                client
                    .share_activity((!route.is_empty()).then_some(route.as_str()), enabled)
                    .await?;
            }
            Command::Organize(edit) => client.organize(edit).await?,
            Command::Collapse(id, collapsed) => client.collapse(id, collapsed).await?,
            Command::Favorite(route, favorite) => {
                client
                    .favorite_channel(&self.view.account, &self.view.server, &route, favorite)
                    .await?;
            }
            Command::OpenSaved(route, target) => {
                ensure!(
                    !target.is_empty()
                        && client.channel_activity(&self.view.server, &route).saved == target,
                    "Saved place changed"
                );
                let end = client.page_after(&route, &target, 75).await?;
                client.history_window(&route, Some(&target), 1).await?;
                self.history_scope = (
                    self.view.account.clone(),
                    self.view.server.clone(),
                    route.clone(),
                );
                self.view.route = route;
                self.jump_focus = Some(target);
                self.history_end = Some(end);
                self.history_limit = 100;
            }
            Command::Jump(route, target) => {
                ensure!(route == self.view.route, "Conversation changed");
                client
                    .history_window(&route, Some(&target), 1)
                    .await
                    .context("Original message unavailable in local history")?;
                self.history_end = Some(
                    if self
                        .view
                        .channels
                        .iter()
                        .any(|c| c.id == route && c.retired)
                    {
                        target.clone()
                    } else {
                        client.page_after(&route, &target, 75).await?
                    },
                );
                self.jump_focus = Some(target);
                self.history_limit = 100;
            }
            Command::Interact(route, action) => {
                ensure!(route == self.view.route, "Conversation changed");
                let posting = matches!(
                    action,
                    cords_client_core::client::interactions::Action::Post { .. }
                );
                client.stage_action(&route, action).await?;
                // Ownership passed to the durable outbox. A lost acknowledgement
                // must not invite the composer to issue a second operation.
                self.view.recorded_interaction = self.view.recorded_interaction.wrapping_add(1);
                if posting {
                    self.jump_focus = None;
                    self.history_end = None;
                    self.history_limit = 100;
                }
                self.refresh_messages().await?;
                self.publish();
                self.client
                    .as_mut()
                    .context("Account locked")?
                    .flush()
                    .await?;
                self.view.notice = "Action accepted by server".into();
            }
            Command::LatestMessages(route) => {
                ensure!(
                    route == self.view.route,
                    "Conversation changed; reopen its history"
                );
                self.jump_focus = None;
                self.history_end = None;
                self.history_limit = 100;
            }
            Command::CreateChannel(name, public) => {
                self.view.route = client.create_channel_with_mode(&name, mode(public)).await?;
            }
            Command::Recoveries(after) => {
                let candidates = client.recovery_candidates(&after).await?;
                if after.is_empty() {
                    self.recoveries.clear();
                    self.view.recoveries.clear();
                }
                self.view.recovery_after = if candidates.len() == 16 {
                    candidates
                        .last()
                        .map(|candidate| candidate.predecessor.value.channel_id.clone())
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                for candidate in candidates {
                    let id = candidate.predecessor.value.channel_id.clone();
                    self.view.recoveries.retain(|row| row.id != id);
                    self.view.recoveries.push(ffi::RecoveryRow {
                        id: id.clone(),
                        epoch: candidate.channel_epoch,
                        revision: candidate.policy_revision,
                        committer_available: candidate.committer_available,
                    });
                    self.recoveries.insert(id, candidate);
                }
                self.view.recoveries_loaded = true;
            }
            Command::RecoverChannel(route, name) => {
                let candidate = self
                    .recoveries
                    .get(&route)
                    .context("Refresh recovery candidates before continuing")?;
                let status = client.status();
                ensure!(
                    candidate.server_id == status.server_id
                        && candidate.account_id == status.account_id
                        && candidate.device_id == status.device_id,
                    "Recovery belongs to another account or server; refresh candidates"
                );
                ensure!(
                    !candidate.committer_available,
                    "A current eligible committer can finish this removal"
                );
                let successor = client.recover_channel(candidate, &name).await?;
                self.recoveries.remove(&route);
                self.view.recoveries.retain(|row| row.id != route);
                self.view.route = successor;
                self.view.notice = "Fresh encrypted successor created. Original local history remains a separate partial archive.".into();
            }
            Command::ReplaceChannel(route, name, public) => {
                self.view.route = client.replace_channel(&route, &name, mode(public)).await?;
            }
            Command::RetireChannel(route) => {
                client.retire_channel(&route).await?;
                self.view.notice = "Channel retired; local history preserved".into();
            }
            Command::Acknowledge(route) => {
                client.acknowledge_public_successor(&route).await?;
            }
            Command::Join(route) => {
                client.join_channel(&route).await?;
                self.view.route = route;
            }
            Command::Publish => {
                client.publish_key_package().await?;
                self.view.notice = "KeyPackage published".into();
            }
            Command::PastePng(route, bytes) => {
                ensure!(
                    route == self.view.route
                        || (route == self.view.direct_focus
                            && self
                                .view
                                .direct_threads
                                .iter()
                                .any(|t| t.id == route && t.files && t.phase == "Ready")),
                    "Channel changed before pasting"
                );
                let route = route.parse()?;
                ensure!(
                    client.attachment_drafts(route).await?.len() < 8,
                    "Choose at most eight attachments"
                );
                client
                    .stage_attachment(
                        route,
                        u64::try_from(bytes.len())?,
                        format!("pasted-{}.png", uuid::Uuid::now_v7().simple()),
                        "image/png".into(),
                        bytes.as_slice(),
                    )
                    .await?;
            }
            Command::StageAttachments(route, paths) => {
                ensure!(
                    route == self.view.route
                        || (route == self.view.direct_focus
                            && self
                                .view
                                .direct_threads
                                .iter()
                                .any(|t| t.id == route && t.files && t.phase == "Ready")),
                    "Channel changed before adding attachments"
                );
                let route = route.parse()?;
                ensure!(
                    client.attachment_drafts(route).await?.len() + paths.len() <= 8,
                    "Choose at most eight attachments"
                );
                for path in paths {
                    let path = std::path::Path::new(&path);
                    ensure!(path.is_absolute(), "Choose a local attachment file");
                    let name = path
                        .file_name()
                        .and_then(std::ffi::OsStr::to_str)
                        .context("Invalid attachment filename")?
                        .to_owned();
                    ensure!(std::fs::metadata(path)?.is_file(), "Choose a regular file");
                    let file = std::fs::File::open(path)?;
                    let metadata = file.metadata()?;
                    ensure!(metadata.is_file(), "Choose a regular file");
                    client
                        .stage_attachment(
                            route,
                            metadata.len(),
                            name,
                            "application/octet-stream".into(),
                            file,
                        )
                        .await?;
                }
            }
            Command::RemoveAttachment(route, object) => {
                ensure!(
                    self.transfer_jobs.is_empty()
                        || self.view.transfer_route != route
                        || self.view.transfer_server != self.view.server,
                    "Cancel the upload before removing an attachment from this draft"
                );
                ensure!(
                    route == self.view.route
                        || (route == self.view.direct_focus
                            && self
                                .view
                                .direct_threads
                                .iter()
                                .any(|t| t.id == route && t.files && t.phase == "Ready")),
                    "Channel changed before removing the attachment"
                );
                let object = object.parse()?;
                ensure!(
                    client
                        .attachment_drafts(route.parse()?)
                        .await?
                        .iter()
                        .any(|draft| draft.0 == object),
                    "Attachment is no longer in this draft"
                );
                // Removing a local draft must also work offline. The server expires
                // any unassociated reservation it cannot cancel immediately.
                if client.cancel_attachment(object).await.is_err() {
                    client.discard_attachment_staging(object).await?;
                }
            }
            Command::Send(route, body, objects, revision) => {
                ensure!(
                    route == self.view.route
                        || (route == self.view.direct_focus
                            && self
                                .view
                                .direct_threads
                                .iter()
                                .any(|t| t.id == route && t.files && t.phase == "Ready")),
                    "Channel changed before send; review the current conversation"
                );
                if route == self.view.direct_focus {
                    ensure!(
                        !objects.is_empty() && !route.is_empty(),
                        "Missing direct attachments"
                    );
                    client
                        .direct(
                            &route,
                            cords_client_core::client::direct::Operation::Draft(body.clone()),
                        )
                        .await?;
                }
                if !objects.is_empty() {
                    ensure!(
                        self.transfer_jobs.is_empty(),
                        "Another attachment transfer is active"
                    );
                    let objects = objects
                        .iter()
                        .map(|object| object.parse())
                        .collect::<Result<Vec<_>, _>>()?;
                    let upload = client
                        .prepare_attachment_upload(route.parse()?, &objects)
                        .await?;
                    self.transfer_serial = self.transfer_serial.wrapping_add(1).max(1);
                    let id = self.transfer_serial;
                    self.transfers.activate(id);
                    let scope = Scope {
                        account: self.view.account.clone(),
                        server: self.view.server.clone(),
                        route: route.clone(),
                        direct_focus: self.view.direct_focus.clone(),
                    };
                    self.view.transfer_id = id;
                    self.view.transfer_kind = "Uploading attachments".into();
                    self.view.transfer_route.clone_from(&route);
                    self.view.transfer_server.clone_from(&scope.server);
                    self.view.transfer_file = 1;
                    self.view.transfer_files = u32::try_from(objects.len())?;
                    self.view.transfer_done = 0;
                    self.view.transfer_total = 0;
                    let progress = self.transfer_progress.clone();
                    let cancel = self.transfers.clone();
                    self.transfer_jobs.spawn(async move {
                        let upload = upload.upload(|file, done, total| {
                            progress.send_replace(TransferProgress { id, file: file as u32, done, total });
                        });
                        let attachments = tokio::select! {
                            biased;
                            () = cancel.wait(id) => anyhow::bail!("Upload cancelled. Send again to retry your attachment draft."),
                            result = upload => result?,
                        };
                        Ok(AttachmentCompletion::Upload(AttachmentUpload { scope, route, body, revision, attachments }))
                    });
                    return Ok(());
                }
                client
                    .stage_composer_message(&route, &body, Vec::new(), revision.as_deref())
                    .await?;
                if revision.as_deref() == Some(self.view.composer_revision.as_str()) {
                    self.view.composer_revision.clear();
                    self.view.composer_text.clear();
                }
                self.view.recorded_submission = self.view.recorded_submission.wrapping_add(1);
                self.jump_focus = None;
                self.history_end = None;
                self.history_limit = 100;
                // Publish the handoff independently of the relay response.
                self.publish();
                self.refresh_messages().await?;
                self.publish();
                self.client
                    .as_mut()
                    .context("Account locked")?
                    .flush()
                    .await?;
                self.view.notice = "Accepted by server".into();
            }
            Command::SaveAttachment(route, message, object, destination) => {
                ensure!(
                    self.transfer_jobs.is_empty(),
                    "Another attachment transfer is active"
                );
                ensure!(
                    route == self.view.route
                        || (route == self.view.direct_focus
                            && self.view.direct_threads.iter().any(|t| t.id == route
                                && destination.is_some()
                                && t.phase != "Blocked")),
                    "Channel changed before saving the attachment"
                );
                let destination = destination.map(PathBuf::from);
                ensure!(
                    destination
                        .as_ref()
                        .is_none_or(|path| path.is_absolute() && path.file_name().is_some()),
                    "Choose a local destination file"
                );
                let download = client
                    .prepare_attachment_download(&route, &message, object.parse()?)
                    .await?;
                self.transfer_serial = self.transfer_serial.wrapping_add(1).max(1);
                let id = self.transfer_serial;
                self.transfers.activate(id);
                let account = self.view.account.clone();
                self.view.transfer_id = id;
                let server = self.view.server.clone();
                self.view.transfer_kind = if destination.is_some() {
                    "Downloading attachment"
                } else {
                    "Opening attachment"
                }
                .into();
                self.view.transfer_route.clone_from(&route);
                self.view.transfer_server.clone_from(&self.view.server);
                self.view.transfer_file = 1;
                self.view.transfer_files = 1;
                self.view.transfer_done = 0;
                self.view.transfer_total = 0;
                let progress = self.transfer_progress.clone();
                let cancel = self.transfers.clone();
                self.transfer_jobs.spawn(async move {
                    let Some(destination) = destination else {
                        let mut item = tokio::select! {
                            biased;
                            () = cancel.wait(id) => anyhow::bail!("Open cancelled. Choose Open to retry."),
                            result = crate::preview::verified(download, |done, total| {
                                progress.send_replace(TransferProgress { id, file: 1, done, total });
                            }) => result?,
                        };
                        item.account = account;
                        item.server = server;
                        item.route = route;
                        return Ok(AttachmentCompletion::Preview(item));
                    };
                    let directory = destination.parent().context("Choose a destination directory")?;
                    ensure!(!destination.try_exists()?, "A file already exists at the selected destination");
                    let (mut private, linkable) = private_file(directory)
                        .context("Cannot open private staging in the selected folder")?;
                    let verification = download.verify(&mut private, |done, total| {
                        progress.send_replace(TransferProgress { id, file: 1, done, total });
                    });
                    tokio::select! {
                        biased;
                        () = cancel.wait(id) => anyhow::bail!("Download cancelled. Choose Save to retry."),
                        result = verification => result?,
                    }
                    let staging = DownloadPublication::prepare(private, linkable, directory)?;
                    Ok(AttachmentCompletion::Download { account, destination, staging })
                });
            }
            Command::Sync => {
                let server = client.status().server_id;
                // Refresh reads the same per-server health as background sync.
                // A successful manual retry must supersede its stale error.
                let result = client.synchronize().await.map_err(|error| {
                    let reason = sync_failure(&error);
                    self.server_health
                        .insert(server.clone(), (false, reason.clone()));
                    anyhow::anyhow!("Synchronization failed: {reason}")
                })?;
                self.server_health
                    .insert(server.clone(), (true, String::new()));
                self.classify(&server, &result)?;
                self.view.connected = self
                    .client
                    .as_ref()
                    .is_some_and(|c| c.status().admission_state == "active");
                self.view.notice = admission_notice(
                    &self
                        .client
                        .as_ref()
                        .context("Account locked")?
                        .status()
                        .admission_state,
                )
                .into();
            }
            Command::Directory(after) => {
                self.directory(&after).await?;
            }
            Command::ServerProfile => {
                client.server_profile().await?;
                self.server_profile_due = Instant::now() + Duration::from_secs(30);
            }
            Command::SaveServerProfile(request) => {
                client.save_server_profile(request).await?;
                self.view.notice = "Server profile saved".into();
            }
            Command::Requests => {
                self.requests().await?;
            }
            Command::RequestProfile(device) => {
                let request = self
                    .view
                    .requests
                    .iter()
                    .find(|row| row.id == device && row.has_profile)
                    .context(
                        "Request profile is no longer available; refresh membership requests",
                    )?;
                let account = request.account.clone();
                let profile = client.membership_request_profile(&device, &account).await?;
                if let Some(agreed) = &profile.state.agreed
                    && let Some(row) = self.view.requests.iter_mut().find(|row| row.id == device)
                {
                    row.name.clone_from(&agreed.display_name);
                }
                self.cache_person(&account, &profile.state, profile.image.as_deref());
            }
            Command::Approve(device) => {
                client.approve_membership(&device).await?;
                self.requests().await?;
                self.view.notice =
                    "Membership approved. The member can check status to connect.".into();
            }
            Command::Reject(device) => {
                client.reject_membership(&device).await?;
                self.requests().await?;
                self.view.notice = "Membership request rejected.".into();
            }
            Command::Add(route, device) => {
                client.add_member(&route, &device).await?;
            }
            Command::Remove(route, device) => {
                client.remove_member(&route, &device).await?;
            }
            Command::Revoke => {
                client.revoke_device().await?;
                self.view.notice = "Device revoked".into();
            }
            Command::ChannelOverrides(route) => {
                self.view.channel_overrides.clear();
                self.view.channel_overrides =
                    serde_json::to_string(&client.channel_overrides(&route).await?)?;
            }
            Command::SaveChannelOverride(request) => {
                let cords_protocol::roles::RoleChange::SetChannelOverride { channel_id, .. } =
                    &request.change
                else {
                    anyhow::bail!("Invalid channel override request");
                };
                client.change_role_policy(&request).await?;
                self.view.channel_overrides.clear();
                self.view.channel_overrides =
                    serde_json::to_string(&client.channel_overrides(channel_id).await?)?;
                self.view.notice = "Channel permissions saved".into();
            }
            Command::Roles => {
                if client.supports_role_policy() {
                    client.effective_actions(None).await?;
                }
                let workspace = client.role_workspace().await?;
                self.role_workspace(workspace)?;
            }
            Command::AccountRoles(account) => {
                self.load_role_target(&account).await?;
            }
            Command::RoleMembers(role, assigned, after) => {
                self.view.role_members = empty_role_members();
                let page = client.role_members(&role, assigned, &after).await?;
                if page.catalog.revision != self.view.revision || self.view.roles.is_empty() {
                    let workspace = client.role_workspace().await?;
                    anyhow::ensure!(
                        workspace.catalog.revision == page.catalog.revision,
                        "Role policy changed while loading members. Refresh the page."
                    );
                    self.role_workspace(workspace)?;
                }
                self.view.role_members = ffi::RoleMembers {
                    role: page.role_id,
                    assigned: page.assigned,
                    revision: page.catalog.revision,
                    loaded: true,
                    next_after: page.next_after.unwrap_or_default(),
                    member_count: page.member_count,
                    rows: page
                        .members
                        .into_iter()
                        .map(|row| ffi::RoleMemberRow {
                            account: row.account_id,
                            can_assign: row.can_assign,
                            can_remove: row.can_remove,
                        })
                        .collect(),
                };
            }
            Command::RoleChange(request) => {
                let target = match &request.change {
                    cords_protocol::roles::RoleChange::AssignRole { account_id, .. }
                    | cords_protocol::roles::RoleChange::RevokeRole { account_id, .. } => {
                        account_id.clone()
                    }
                    _ => self.view.role_target.account.clone(),
                };
                self.view.role_target = empty_role_target();
                self.view.role_members = empty_role_members();
                client.change_role_policy(&request).await?;
                if client.supports_role_policy() {
                    client.effective_actions(None).await?;
                }
                let workspace = client.role_workspace().await?;
                self.role_workspace(workspace)?;
                if !target.is_empty() {
                    self.load_role_target(&target).await?;
                }
                self.view.notice = "Role policy saved".into();
            }
            Command::Audit(after) => {
                let page = client.role_audit(after).await?;
                if after == 0 {
                    self.view.audit.clear();
                }
                self.view.audit_after = page.entries.last().map_or(after, |entry| entry.revision);
                self.view
                    .audit
                    .extend(page.entries.into_iter().map(|entry| ffi::AuditRow {
                        revision: entry.revision,
                        actor: entry.actor_device_id,
                        operation: entry.operation,
                        target: entry.target,
                        timestamp: entry.committed_at,
                    }));
            }
            Command::Profile(account) => {
                let role_metadata = client.role_policy_enforced() || self.view.can_roles;
                self.view.role_target = empty_role_target();
                self.profile(&account).await?;
                if role_metadata {
                    self.load_role_target(&account).await?;
                }
            }
            Command::ProfileName(name, heads) => {
                let account = client.status().account_id;
                let current = client.account_profile(&account).await?;
                let mut profile =
                    current
                        .state
                        .agreed
                        .unwrap_or(cords_protocol::profiles::AccountProfile {
                            display_name: String::new(),
                            avatar: None,
                        });
                profile.display_name = name;
                client.save_account_profile(profile, None, heads).await?;
                self.profile(&account).await?;
                self.view.notice = "Signed profile saved".into();
            }
            Command::PrepareServerIcon(path) => {
                self.server_icon_draft = None;
                self.view.server_icon_draft = ffi::AvatarDraft::default();
                let profile = client.server_profile().await?;
                ensure!(
                    self.view.server_profile.can_edit,
                    "Only authorized server staff can change the icon"
                );
                let (draft, preview) = tokio::task::spawn_blocking(move || {
                    crate::avatar::prepare(std::path::Path::new(&path))
                })
                .await??;
                use base64::{Engine as _, engine::general_purpose::STANDARD};
                self.view.server_icon_draft = ffi::AvatarDraft {
                    id: draft.id.clone(),
                    image: format!("data:image/jxl;base64,{}", STANDARD.encode(preview)),
                    width: draft.width,
                    height: draft.height,
                };
                self.server_icon_draft = Some((Arc::new(draft), profile.revision));
            }
            Command::CancelServerIcon => {
                self.server_icon_draft = None;
                self.view.server_icon_draft = ffi::AvatarDraft::default();
            }
            Command::RemoveServerIcon(revision, request_id) => {
                client
                    .save_server_icon(cords_protocol::server_profile::ServerIconChange {
                        request_id,
                        expected_revision: revision,
                        icon: None,
                        image: None,
                    })
                    .await?;
                self.view.notice = "Server icon removed".into();
            }
            Command::SaveServerIcon(id, x, y, zoom, shape) => {
                let (draft, revision) = self
                    .server_icon_draft
                    .clone()
                    .context("Choose a server icon first")?;
                ensure!(
                    draft.id == id,
                    "Server icon changed; review the current crop"
                );
                ensure!(
                    client
                        .cached_server_profile()
                        .is_some_and(|profile| profile.revision == revision),
                    "Server profile changed. Cancel and reopen the icon editor"
                );
                let side = crate::avatar::crop(draft.width, draft.height, x, y, zoom)?
                    .2
                    .min(1024);
                let encoding = draft.clone();
                let image = tokio::task::spawn_blocking(move || {
                    crate::avatar::encode(&encoding, x, y, zoom)
                })
                .await??;
                use base64::{Engine as _, engine::general_purpose::STANDARD};
                use cords_protocol::messaging::hash;
                let request_id = hash(serde_json::to_vec(&(&id, x, y, zoom, &shape))?);
                let icon = cords_protocol::profiles::ProfileAvatar {
                    sha256: hash(&image),
                    bytes: u32::try_from(image.len())?,
                    width: u16::try_from(side)?,
                    height: u16::try_from(side)?,
                    shape,
                };
                client
                    .save_server_icon(cords_protocol::server_profile::ServerIconChange {
                        request_id,
                        expected_revision: revision,
                        icon: Some(icon),
                        image: Some(STANDARD.encode(image)),
                    })
                    .await?;
                self.server_icon_draft = None;
                self.view.server_icon_draft = ffi::AvatarDraft::default();
                self.view.notice = "Server icon saved".into();
            }
            Command::PrepareAvatar(path) => {
                self.avatar_draft = None;
                self.view.avatar_draft = ffi::AvatarDraft::default();
                let account = client.status().account_id;
                let current = client.account_profile(&account).await?;
                ensure!(
                    current.state.conflicts.is_empty(),
                    "Resolve profile conflicts before changing your picture"
                );
                let (mut draft, preview) = tokio::task::spawn_blocking(move || {
                    crate::avatar::prepare(std::path::Path::new(&path))
                })
                .await??;
                draft.heads = current.state.heads;
                use base64::{Engine as _, engine::general_purpose::STANDARD};
                self.view.avatar_draft = ffi::AvatarDraft {
                    id: draft.id.clone(),
                    image: format!("data:image/jxl;base64,{}", STANDARD.encode(preview)),
                    width: draft.width,
                    height: draft.height,
                };
                self.avatar_draft = Some(Arc::new(draft));
            }
            Command::RemoveAvatar(heads) => {
                let account = client.status().account_id;
                let current = client.account_profile(&account).await?;
                ensure!(
                    current.state.conflicts.is_empty(),
                    "Resolve profile conflicts before removing your picture"
                );
                let mut profile = current.state.agreed.context("No signed profile to edit")?;
                profile.avatar = None;
                client.save_account_profile(profile, None, heads).await?;
                self.profile(&account).await?;
                self.view.notice = "Profile picture removed".into();
            }
            Command::CancelAvatar => {
                self.avatar_draft = None;
                self.view.avatar_draft = ffi::AvatarDraft::default();
            }
            Command::SaveAvatar(id, x, y, zoom, shape) => {
                ensure!(
                    matches!(shape.as_str(), "circle" | "square"),
                    "Invalid picture shape"
                );
                let draft = self
                    .avatar_draft
                    .clone()
                    .context("Choose a picture first")?;
                ensure!(draft.id == id, "Picture changed; review the current crop");
                let encoding = draft.clone();
                let image = tokio::task::spawn_blocking(move || {
                    crate::avatar::encode(&encoding, x, y, zoom)
                })
                .await??;
                let account = client.status().account_id;
                let current = client.account_profile(&account).await?;
                ensure!(
                    current.state.heads == draft.heads && current.state.conflicts.is_empty(),
                    "Profile changed while editing. Cancel and reopen the picture editor to review it."
                );
                let mut profile =
                    current
                        .state
                        .agreed
                        .unwrap_or(cords_protocol::profiles::AccountProfile {
                            display_name: self.view.preferences.name.clone(),
                            avatar: None,
                        });
                use base64::{Engine as _, engine::general_purpose::STANDARD};
                use sha2::{Digest as _, Sha256};
                let side = crate::avatar::crop(draft.width, draft.height, x, y, zoom)?
                    .2
                    .min(1024);
                profile.avatar = Some(cords_protocol::profiles::ProfileAvatar {
                    sha256: base64::engine::general_purpose::URL_SAFE_NO_PAD
                        .encode(Sha256::digest(&image)),
                    bytes: u32::try_from(image.len())?,
                    width: u16::try_from(side)?,
                    height: u16::try_from(side)?,
                    shape,
                });
                client
                    .save_account_profile(
                        profile,
                        Some(STANDARD.encode(image)),
                        draft.heads.clone(),
                    )
                    .await?;
                self.avatar_draft = None;
                self.view.avatar_draft = ffi::AvatarDraft::default();
                self.profile(&account).await?;
                self.view.notice = "Profile picture saved".into();
            }
            Command::Preferences(preferences) => {
                ensure!(
                    (100..=200).contains(&preferences.text_scale_percent),
                    "Text size must be between 100% and 200%"
                );
                ensure!(
                    [40, 48, 56].contains(&preferences.server_icon_size),
                    "Choose a supported server icon size"
                );
                // Preserve unrecognized and existing frontend preferences rather
                // than replacing the encrypted preferences document.
                let mut value = client.ui_preferences();
                if !value.is_object() {
                    value = serde_json::json!({"version": 1});
                }
                for (key, field) in [
                    ("displayName", serde_json::json!(preferences.name)),
                    ("theme", serde_json::json!(preferences.theme)),
                    ("compact", serde_json::json!(preferences.compact)),
                    (
                        "qtTextScalePercent",
                        serde_json::json!(preferences.text_scale_percent),
                    ),
                    (
                        "qtServerIconSize",
                        serde_json::json!(preferences.server_icon_size),
                    ),
                    (
                        "reducedMotion",
                        serde_json::json!(preferences.reduced_motion),
                    ),
                    (
                        "disableAvatarAnimations",
                        serde_json::json!(preferences.disable_animations),
                    ),
                    ("showMembers", serde_json::json!(preferences.show_members)),
                    ("genericize", serde_json::json!(preferences.genericize)),
                    (
                        "hideNicknameOnLock",
                        serde_json::json!(preferences.hide_name),
                    ),
                    (
                        "lockOnSuspend",
                        serde_json::json!(preferences.lock_on_suspend),
                    ),
                    (
                        "lockOnOsLock",
                        serde_json::json!(preferences.lock_on_os_lock),
                    ),
                    (
                        "autoLockMinutes",
                        if preferences.auto_lock_minutes == 0 {
                            serde_json::Value::Null
                        } else {
                            serde_json::json!(preferences.auto_lock_minutes)
                        },
                    ),
                ] {
                    value[key] = field;
                }
                value["linkPreviews"] = serde_json::json!(preferences.link_previews);
                let notifications = value
                    .as_object_mut()
                    .context("Invalid preference document")?
                    .entry("notifications")
                    .or_insert_with(|| serde_json::json!({}));
                ensure!(
                    notifications.is_object(),
                    "Invalid notification preference document"
                );
                notifications["enabled"] = serde_json::json!(preferences.notifications);
                notifications["previews"] = serde_json::json!(preferences.notification_previews);
                notifications["do_not_disturb"] = serde_json::json!(preferences.do_not_disturb);
                client.save_ui_preferences(value).await?;
                self.mirror_preferences().await?;
                let mut alerts = self.alerts.lock().map_err(|_| {
                    anyhow::anyhow!("Notification exchange failed while saving preferences")
                })?;
                if !preferences.notifications || preferences.do_not_disturb {
                    alerts.clear();
                    self.alert_targets.clear();
                } else if !preferences.notification_previews {
                    for alert in &mut *alerts {
                        alert.body = "New message".into();
                    }
                    for alert in &mut self.alert_targets {
                        alert.body = "New message".into();
                    }
                }
                self.view.notice = "Preferences saved".into();
            }
            Command::MuteServer(muted) => {
                self.save_mute(None, muted).await?;
            }
            Command::MuteRoute(route, muted) => {
                self.save_mute(Some(route), muted).await?;
            }
            Command::ActivateAlert(id) => {
                let target = self
                    .alert_targets
                    .iter()
                    .find(|target| target.id == id)
                    .cloned()
                    .context("Notification expired; select the conversation manually")?;
                ensure!(
                    target.account == client.status().account_id,
                    "Notification belongs to another locked account"
                );
                ensure!(
                    client
                        .cached_channel_name(&target.route.server, &target.route.channel)
                        .is_some(),
                    "Notification channel is unavailable"
                );
                self.channel_by_server
                    .insert(client.status().server_id, self.view.route.clone());
                client.select_server(&target.route.server).await?;
                ensure!(
                    client
                        .cached_channels()
                        .iter()
                        .any(|channel| channel.channel_id == target.route.channel),
                    "Notification channel is unavailable"
                );
                self.reset_server_views();
                self.alert_targets
                    .retain(|alert| alert.route != target.route);
                self.view.route = target.route.channel;
            }
            _ => anyhow::bail!("Unexpected account lifecycle command"),
        }
        Ok(())
    }

    fn reset_server_views(&mut self) {
        self.view.direct_focus.clear();
        self.view.direct_threads.clear();
        self.view.direct_drafts.clear();
        self.clear_search();
        self.history_scope = (String::new(), String::new(), String::new());
        self.jump_focus = None;
        self.history_end = None;
        self.history_limit = 100;
        self.view.route.clear();
        self.view.messages.clear();
        self.view.composer_text.clear();
        self.view.composer_revision.clear();
        self.view.attachment_drafts.clear();
        self.view.members.clear();
        self.view.devices.clear();
        self.view.requests.clear();
        self.view.requests_loaded = false;
        self.recoveries.clear();
        self.view.recoveries.clear();
        self.view.recoveries_loaded = false;
        self.view.recovery_after.clear();
        self.view.server_profile = ffi::ServerPresentation::default();
        self.server_profile_due = Instant::now();
        self.view.roles.clear();
        self.view.role_target = empty_role_target();
        self.view.can_create_roles = false;
        self.view.role_members = empty_role_members();
        self.view.audit.clear();
        self.view.profile = empty_profile();
        self.server_icon_draft = None;
        self.view.server_icon_draft = ffi::AvatarDraft::default();
        self.avatar_draft = None;
        self.view.avatar_draft = ffi::AvatarDraft::default();
        self.view.directory_after.clear();
        self.view.presentation_error.clear();
        self.view.directory_loaded = false;
        self.view.people.clear();
        self.people.clear();
        self.profile_attempts.clear();
        self.directory_refresh = None;
        self.directory_due = Instant::now();
        self.role_due = Instant::now();
        self.metadata_retry = Instant::now();
        self.view.revision = 0;
        self.view.roles_active = false;
        self.view.connected = false;
    }
    async fn mirror_preferences(&mut self) -> Result<()> {
        let client = self.client.as_ref().context("Account locked")?;
        let value = client.ui_preferences();
        let mut policy = self.policy.clone().context("Account policy missing")?;
        if let Some(name) = value["displayName"].as_str() {
            policy.nickname = name.to_owned();
        }
        policy.genericize = value["genericize"].as_bool().unwrap_or(false);
        policy.hide_nickname_on_lock = value["hideNicknameOnLock"].as_bool().unwrap_or(false);
        policy.auto_lock_minutes = if value["autoLockMinutes"].is_null() {
            None
        } else {
            value["autoLockMinutes"]
                .as_u64()
                .map(u32::try_from)
                .transpose()?
        };
        policy.lock_on_suspend = value["lockOnSuspend"].as_bool().unwrap_or(true);
        policy.lock_on_os_lock = value["lockOnOsLock"].as_bool().unwrap_or(true);
        self.registry.update_metadata(&policy).await?;
        self.policy = Some(policy);
        Ok(())
    }
    async fn directory(&mut self, after: &str) -> Result<()> {
        let page = self
            .client
            .as_mut()
            .context("Account locked")?
            .account_directory(after)
            .await?;
        if after.is_empty() {
            self.view.members.clear();
            self.view.devices.clear();
        }
        self.view.directory_after = page.next_after.clone().unwrap_or_default();
        append_directory(&mut self.view.members, &mut self.view.devices, page);
        self.view.directory_loaded = true;
        self.view.presentation_error.clear();
        self.directory_refresh = None;
        self.directory_due = Instant::now() + Duration::from_mins(1);
        Ok(())
    }

    async fn presentation(&mut self) -> Result<()> {
        let client = self.client.as_mut().context("Account locked")?;
        if client.supports_role_policy() && Instant::now() >= self.role_due {
            self.role_due = Instant::now() + Duration::from_secs(30);
            let actions = client.effective_actions(None).await?;
            if actions.active || actions.owner {
                let workspace = client.role_workspace().await?;
                let target = self.view.role_target.account.clone();
                self.view.role_target = empty_role_target();
                self.role_workspace(workspace)?;
                if !target.is_empty() {
                    self.load_role_target(&target).await?;
                }
            }
            return Ok(());
        }
        if client.supports_server_profile() && Instant::now() >= self.server_profile_due {
            client.server_profile().await?;
            self.server_profile_due = Instant::now() + Duration::from_secs(30);
            return Ok(());
        }
        if self.directory_refresh.is_none() && Instant::now() >= self.directory_due {
            self.directory_refresh = Some(DirectoryRefresh {
                after: String::new(),
                members: Vec::new(),
                devices: Vec::new(),
                target: self.view.members.len().max(16),
            });
        }
        if let Some(refresh) = self.directory_refresh.as_mut() {
            let page = self
                .client
                .as_mut()
                .context("Account locked")?
                .account_directory(&refresh.after)
                .await?;
            refresh.after = page.next_after.clone().unwrap_or_default();
            append_directory(&mut refresh.members, &mut refresh.devices, page);
            if refresh.after.is_empty() || refresh.members.len() >= refresh.target {
                let refresh = self
                    .directory_refresh
                    .take()
                    .context("Directory refresh missing")?;
                self.view.directory_after = refresh.after;
                // Preserve authoritative role labels already fetched for surviving accounts.
                let mut members = refresh.members;
                for member in &mut members {
                    if let Some(old) = self.view.members.iter().find(|old| old.id == member.id) {
                        member.roles.clone_from(&old.roles);
                    }
                }
                self.view.members = members;
                self.view.devices = refresh.devices;
                self.view.directory_loaded = true;
                self.directory_due = Instant::now() + Duration::from_mins(1);
            }
        } else {
            let mut accounts: Vec<_> = self
                .view
                .role_members
                .rows
                .iter()
                .map(|row| row.account.clone())
                .collect();
            accounts.extend(
                self.view
                    .messages
                    .iter()
                    .rev()
                    .take(100)
                    .map(|message| message.account.clone())
                    .collect::<Vec<_>>(),
            );
            accounts.extend(self.view.members.iter().map(|member| member.id.clone()));
            let mut unique = std::collections::BTreeSet::new();
            accounts.retain(|account| unique.insert(account.clone()));
            accounts.truncate(128);
            self.people.retain(|account, _| {
                accounts.contains(account)
                    || self
                        .view
                        .requests
                        .iter()
                        .any(|row| row.has_profile && row.account == *account)
            });
            self.profile_attempts
                .retain(|account, _| accounts.contains(account));
            if let Some(account) = accounts.into_iter().find(|account| {
                self.profile_attempts
                    .get(account)
                    .is_none_or(|attempt| attempt.elapsed() >= Duration::from_mins(2))
            }) {
                self.profile_attempts
                    .insert(account.clone(), Instant::now());
                let profile = self
                    .client
                    .as_mut()
                    .context("Account locked")?
                    .account_profile(&account)
                    .await?;
                self.cache_person(&account, &profile.state, profile.image.as_deref());
                if let Some(pending) = profile.pending_publication {
                    self.view.presentation_error = pending;
                    return Ok(());
                }
            }
        }
        self.view.presentation_error.clear();
        Ok(())
    }

    fn cache_person(
        &mut self,
        account: &str,
        state: &cords_protocol::profiles::ProfileState,
        image: Option<&str>,
    ) {
        let shape = state
            .agreed
            .as_ref()
            .and_then(|profile| profile.avatar.as_ref())
            .map_or("circle", |avatar| avatar.shape.as_str());
        let image = image
            .map(|image| format!("data:image/jxl;base64,{image}"))
            .unwrap_or_default();
        self.people.insert(
            account.into(),
            ffi::PersonRow {
                id: account.into(),
                name: state
                    .agreed
                    .as_ref()
                    .map(|profile| profile.display_name.clone())
                    .unwrap_or_default(),
                image,
                shape: shape.into(),
            },
        );
        // One compressed source per account, shared by all message/member surfaces.
        // Evict imagery rather than retaining an unbounded in-memory media cache.
        let mut bytes: usize = self.people.values().map(|person| person.image.len()).sum();
        for person in self.people.values_mut() {
            if bytes <= 16 * 1024 * 1024 {
                break;
            }
            bytes -= person.image.len();
            person.image.clear();
        }
    }

    async fn requests(&mut self) -> Result<()> {
        self.view.requests_loaded = false;
        self.view.requests = self
            .client
            .as_mut()
            .context("Account locked")?
            .membership_requests()
            .await?
            .into_iter()
            .map(|request| ffi::RequestRow {
                has_profile: request.has_profile && !request.identity_burned,
                id: request.device_id,
                account: request.account_id,
                name: request
                    .user_card
                    .map_or_else(String::new, |card| card.value.nickname),
                state: request.status,
                requested_at: request.requested_at,
            })
            .collect();
        self.view.requests_loaded = true;
        Ok(())
    }
    async fn load_role_target(&mut self, account: &str) -> Result<()> {
        self.view.role_target = empty_role_target();
        let result = self
            .client
            .as_mut()
            .context("Account locked")?
            .role_target_actions(account)
            .await?;
        for member in &mut self.view.members {
            if member.id == account {
                member.roles = result.role_ids.iter().cloned().collect();
            }
        }
        if result.catalog.revision != self.view.revision || self.view.roles.is_empty() {
            self.view.can_create_roles = false;
            self.catalog(result.catalog.clone())?;
        }
        self.view.role_target = ffi::RoleTarget {
            account: result.target_account_id,
            revision: result.catalog.revision,
            loaded: true,
            assigned: result.role_ids.into_iter().collect(),
            assignable: result.assignable.into_iter().collect(),
            removable: result.removable.into_iter().collect(),
        };
        Ok(())
    }
    fn role_workspace(&mut self, workspace: cords_protocol::roles::RoleWorkspace) -> Result<()> {
        self.catalog(workspace.catalog)?;
        self.view.can_create_roles = workspace.can_create;
        for row in &mut self.view.roles {
            row.editable = workspace.editable.contains(&row.id);
            row.deletable = workspace.deletable.contains(&row.id);
            row.member_count = workspace.counts.get(&row.id).copied().unwrap_or(0);
        }
        Ok(())
    }
    fn catalog(&mut self, catalog: RoleCatalog) -> Result<()> {
        if catalog.revision != self.view.role_members.revision {
            self.view.role_members = empty_role_members();
        }
        self.view.revision = catalog.revision;
        self.view.roles_active = catalog.active;
        self.view.roles = catalog
            .roles
            .into_iter()
            .map(|role| {
                Ok(ffi::RoleRow {
                    editable: false,
                    deletable: false,
                    member_count: 0,
                    id: role.id,
                    name: role.name,
                    color: role.color,
                    description: role.description,
                    priority: role.priority,
                    permissions: role
                        .permissions
                        .into_iter()
                        .map(|permission| {
                            serde_json::to_value(permission)?
                                .as_str()
                                .map(str::to_owned)
                                .context("Invalid permission encoding")
                        })
                        .collect::<Result<_>>()?,
                    mentionable: role.mentionable,
                })
            })
            .collect::<Result<_>>()?;
        self.view
            .roles
            .sort_by(|a, b| b.priority.cmp(&a.priority).then_with(|| a.id.cmp(&b.id)));
        Ok(())
    }
    async fn profile(&mut self, account: &str) -> Result<()> {
        let result = self
            .client
            .as_mut()
            .context("Account locked")?
            .account_profile(account)
            .await?;
        self.cache_person(account, &result.state, result.image.as_deref());
        let (name, shape) = result.state.agreed.as_ref().map_or_else(
            || (String::new(), "circle".into()),
            |profile| {
                (
                    profile.display_name.clone(),
                    profile
                        .avatar
                        .as_ref()
                        .map_or("circle", |avatar| avatar.shape.as_str())
                        .to_owned(),
                )
            },
        );
        for member in &mut self.view.members {
            if member.id == account && !name.is_empty() {
                member.name.clone_from(&name);
            }
        }
        self.view.profile = ffi::Profile {
            account: account.into(),
            name,
            shape,
            image: result
                .image
                .map(|image| format!("data:image/jxl;base64,{image}"))
                .unwrap_or_default(),
            heads: result.state.heads,
            conflicts: result
                .state
                .conflicts
                .into_iter()
                .map(|field| format!("{field:?}"))
                .collect(),
            pending: result.pending_publication.unwrap_or_default(),
        };
        Ok(())
    }
    async fn refresh_accounts(&mut self) -> Result<()> {
        self.view.legacy = self.registry.legacy_vault_exists();
        self.view.accounts = self
            .registry
            .list()
            .await?
            .into_iter()
            .enumerate()
            .map(|(index, account)| ffi::AccountRow {
                id: account.account_id,
                name: if account.hide_nickname_on_lock {
                    format!("Account {}", index + 1)
                } else {
                    account.nickname
                },
                avatar: if account.genericize {
                    String::new()
                } else {
                    account.avatar_data
                },
                shape: if account.genericize {
                    "circle".into()
                } else {
                    account.avatar_shape
                },
                x_milli: account.avatar_x_milli,
                y_milli: account.avatar_y_milli,
                zoom_milli: u32::from(account.avatar_zoom_milli),
            })
            .collect();
        Ok(())
    }
    async fn refresh(&mut self) -> Result<()> {
        self.check_search();
        self.refresh_accounts().await?;
        let Some(client) = self.client.as_ref() else {
            return Ok(());
        };
        let status = client.status();
        self.view.deployment_recovery = client
            .deployment_recovery()
            .map(|record| {
                let (host, port, user) = record.endpoint.parts();
                ffi::DeploymentRecoveryRow {
                    id: record.id.clone(),
                    method: match record.method {
                        Method::Docker => "Docker",
                        Method::Native => "Native",
                    }
                    .into(),
                    host: host.into(),
                    port,
                    user: user.into(),
                    origin: record.origin.clone(),
                    backend_port: record.backend_port,
                    routing_mode: record.routing_mode,
                    upstream_name: record.upstream_name.clone(),
                    proxy_address: record.proxy_address.clone(),
                    administrator_certificate: record.administrator_certificate,
                    certificate: String::from_utf8_lossy(&record.certificate).into_owned(),
                }
            })
            .collect();
        let identity = client.identity_view();
        if self.view.account != status.account_id || self.view.server != status.server_id {
            self.view.channel_overrides.clear();
        }
        self.view.unlocked = true;
        self.view.account = status.account_id;
        self.view.device = status.device_id;
        if self.view.server == status.server_id {
            update_admission_notice(
                &mut self.view.notice,
                &self.view.admission,
                &status.admission_state,
            );
        }
        if self.view.server != status.server_id {
            self.view.link_result.clear();
        }
        self.view.server = status.server_id;
        self.view.root_present = client.root_present();
        self.view.origin = status.origin;
        self.view.ownership = status.ownership_state;
        self.view.admission = status.admission_state;
        self.view.join_policy = status.join_policy;
        self.view.burned = status.burned;
        self.view.revoked = identity["revoked"].as_bool().unwrap_or(true);
        let capabilities = identity
            .pointer("/membership/capabilities")
            .and_then(serde_json::Value::as_array);
        let has = |capability: &str| {
            if client.role_policy_enforced() {
                return serde_json::from_value::<Permission>(serde_json::Value::String(
                    capability.into(),
                ))
                .is_ok_and(|permission| {
                    client
                        .cached_effective_actions(None)
                        .is_some_and(|actions| {
                            actions.active && actions.permissions.contains(&permission)
                        })
                });
            }
            capabilities.is_some_and(|values| {
                values
                    .iter()
                    .any(|value| value.as_str() == Some(capability))
            })
        };
        let server_icon = client.cached_server_icon(&self.view.server).await?;
        let presentation = client.cached_server_profile();
        self.view.server_profile = ffi::ServerPresentation {
            supported: client.supports_server_profile(),
            loaded: presentation.is_some(),
            can_edit: has("server.manage"),
            revision: presentation.map_or(0, |p| p.revision),
            name: client.server_name(&self.view.server),
            description: presentation.map_or_else(String::new, |p| p.description.clone()),
            background: presentation.map_or_else(|| "#314452".into(), |p| p.background.clone()),
            image: server_icon.as_ref().map_or_else(String::new, |(image, _)| {
                format!("data:image/jxl;base64,{image}")
            }),
            shape: server_icon
                .as_ref()
                .map_or_else(|| "circle".into(), |(_, shape)| shape.clone()),
            has_icon: presentation.is_some_and(|profile| profile.icon.is_some()),
        };
        self.view.can_create = has("channel.create");
        let legacy_manage = !client.role_policy_enforced() && has("server.manage");
        self.view.can_approve =
            legacy_manage || has("server.member.approve") || has("server.device.approve");
        self.view.can_roles = legacy_manage || has("server.roles.manage");
        self.view.can_assign = legacy_manage || has("server.roles.assign");
        self.view.can_audit = legacy_manage || has("server.audit.read");
        self.view.can_recover = client.role_policy_enforced()
            && client
                .cached_effective_actions(None)
                .is_some_and(|actions| {
                    actions.owner && actions.permissions.contains(&Permission::CreateChannels)
                });
        self.view.servers = server_rows(client, &self.server_health, &self.server_order);
        // Bound copied Qt snapshot media independently of the 128 MiB disk cache.
        // Prioritize the selected server; remaining rail entries retain initials
        // when their full animated image would exceed this presentation budget.
        let mut icon_budget = 16 * 1024 * 1024_usize;
        let selected = self.view.server.clone();
        let mut icon_order: Vec<usize> = (0..self.view.servers.len()).collect();
        icon_order.sort_by_key(|index| self.view.servers[*index].id != selected);
        for index in icon_order {
            let server = &mut self.view.servers[index];
            if let Some((image, shape)) = client.cached_server_icon(&server.id).await? {
                if image.len() <= icon_budget {
                    icon_budget -= image.len();
                    server.image = format!("data:image/jxl;base64,{image}");
                    server.shape = shape;
                }
            }
        }
        if let Some((connected, error)) = self.server_health.get(&self.view.server) {
            self.view.connected = *connected && self.view.admission == "active";
            if !error.is_empty() && self.view.error.is_empty() {
                self.view.error = format!("Synchronization failed: {error}");
            }
        }
        self.view.channels = client
            .cached_channels()
            .into_iter()
            .map(|channel| {
                let actions = client
                    .cached_effective_actions(Some(&channel.channel_id))
                    .filter(|actions| {
                        actions.active && actions.policy_revision >= self.view.revision
                    });
                let activity = client.channel_activity(&self.view.server, &channel.channel_id);
                ffi::ChannelRow {
                    unread: activity.unread,
                    mentions: activity.mentions,
                    first_unread: activity.first,
                    first_mention: activity.mention,
                    last_unread: activity.latest,
                    saved_place: activity.saved,
                    favorite: activity.favorite,
                    id: channel.channel_id.clone(),
                    name: channel.name,
                    mode: if channel.confidentiality_mode == ConfidentialityMode::Public {
                        "public"
                    } else {
                        "encrypted"
                    }
                    .into(),
                    epoch: channel.epoch,
                    joined: channel
                        .members
                        .iter()
                        .any(|contact| contact.authorization.value.device_id == self.view.device),
                    retired: channel.locally_archived
                        || channel
                            .transition
                            .as_ref()
                            .is_some_and(|transition| transition.value.retired),
                    acknowledgement: channel.requires_public_acknowledgement,
                    can_manage: if client.role_policy_enforced() {
                        client
                            .cached_effective_actions(Some(&channel.channel_id))
                            .is_some_and(|actions| {
                                actions.active
                                    && actions.permissions.contains(&Permission::ManageChannel)
                            })
                    } else {
                        channel.creator_device_id == self.view.device || has("channel.manage")
                    },
                    can_roster: !channel.locally_archived
                        && channel.confidentiality_mode == ConfidentialityMode::Encrypted
                        && if client.role_policy_enforced() {
                            client
                                .cached_effective_actions(Some(&channel.channel_id))
                                .is_some_and(|actions| {
                                    actions.permissions.contains(&Permission::CommitMls)
                                        && actions
                                            .permissions
                                            .contains(&Permission::ManageChannelMembers)
                                })
                        } else {
                            channel.creator_device_id == self.view.device || has("channel.manage")
                        },
                    can_retire: !channel.locally_archived
                        && if client.role_policy_enforced() {
                            client
                                .cached_effective_actions(Some(&channel.channel_id))
                                .is_some_and(|actions| {
                                    actions.permissions.contains(&Permission::RetireChannel)
                                })
                        } else {
                            channel.creator_device_id == self.view.device || has("channel.manage")
                        },
                    can_replace: !channel.locally_archived
                        && self.view.can_create
                        && client
                            .cached_effective_actions(None)
                            .is_some_and(|actions| actions.owner)
                        && if client.role_policy_enforced() {
                            client
                                .cached_effective_actions(Some(&channel.channel_id))
                                .is_some_and(|actions| {
                                    actions.permissions.contains(&Permission::ManageChannel)
                                })
                        } else {
                            channel.creator_device_id == self.view.device || has("channel.manage")
                        },
                    permissions_known: actions.is_some(),
                    can_view_channel: actions
                        .is_some_and(|value| value.permissions.contains(&Permission::ViewChannel)),
                    can_read_messages: actions
                        .is_some_and(|value| value.permissions.contains(&Permission::ReadMessages)),
                    can_send_messages: actions
                        .is_some_and(|value| value.permissions.contains(&Permission::SendMessages)),
                }
            })
            .collect();
        self.view.channels.sort_by_key(|row| !row.favorite);
        self.view.categories.clear();
        self.view.loose.clear();
        self.view.can_organize = false;
        self.view.category_revision = 0;
        if let Some(layout) = client.layout() {
            self.view.can_organize = layout.manage;
            self.view.category_revision = layout.revision;
            let visible: BTreeSet<_> = self
                .view
                .channels
                .iter()
                .filter(|ch| !ch.retired)
                .map(|ch| &ch.id)
                .collect();
            let allowed = |ids: &[String]| {
                ids.iter()
                    .filter(|id| visible.contains(id))
                    .cloned()
                    .collect::<Vec<_>>()
            };
            self.view.loose = allowed(&layout.loose);
            for group in &layout.groups {
                let routes = allowed(&group.routes);
                if !routes.is_empty() || layout.manage {
                    self.view.categories.push(ffi::Category {
                        id: group.id.clone(),
                        name: group.name.clone(),
                        routes,
                        collapsed: client.collapsed(&group.id),
                    });
                }
            }
        }
        if !self
            .view
            .channels
            .iter()
            .any(|channel| channel.id == self.view.route)
        {
            self.view.route = self
                .channel_by_server
                .get(&self.view.server)
                .cloned()
                .filter(|id| self.view.channels.iter().any(|channel| &channel.id == id))
                .or_else(|| self.view.channels.first().map(|channel| channel.id.clone()))
                .unwrap_or_default();
        }
        self.view.preferences = preferences(&client.ui_preferences());
        let notification_preferences = notification_preferences(&client.ui_preferences())?;
        self.view.server_muted = notification_preferences
            .muted_servers
            .contains(&self.view.server);
        self.view.route_muted =
            notification_preferences
                .muted_routes
                .contains(&notifications::Route {
                    server: self.view.server.clone(),
                    channel: self.view.route.clone(),
                });
        self.refresh_notifications()?;
        self.check_search();
        self.refresh_messages().await
    }

    fn refresh_notifications(&mut self) -> Result<()> {
        let client = self.client.as_ref().context("Account locked")?;
        // An archive may still exist in the vault after loss of access.
        // Neither pending previews nor their activation targets may outlive
        // the latest authorized listing, including on background servers.
        self.alert_targets.retain(|alert| {
            client
                .cached_channel_name(&alert.route.server, &alert.route.channel)
                .is_some()
        });
        let servers = client.servers();
        if self.environment.visible.load(Ordering::Acquire) {
            self.alert_targets.retain(|alert| {
                alert.route.server != self.view.server || alert.route.channel != self.view.route
            });
        }
        self.alerts
            .lock()
            .map_err(|_| anyhow::anyhow!("Notification exchange failed"))?
            .retain(|queued| {
                self.alert_targets
                    .iter()
                    .any(|target| target.id == queued.id)
            });
        self.view.notifications = self
            .alert_targets
            .iter()
            .map(|alert| {
                let origin = servers
                    .iter()
                    .find(|server| server.server_id == alert.route.server)
                    .map_or_else(
                        || alert.route.server.clone(),
                        |server| server.origin.clone(),
                    );
                ffi::Alert {
                    id: alert.id.clone(),
                    title: alert.title.clone(),
                    body: alert.body.clone(),
                    label: format!(
                        "{} · {origin}",
                        client
                            .cached_channel_name(&alert.route.server, &alert.route.channel)
                            .unwrap_or_else(|| "Conversation unavailable".into())
                    ),
                }
            })
            .collect();
        Ok(())
    }

    async fn refresh_messages(&mut self) -> Result<()> {
        let client = self.client.as_ref().context("Account locked")?;
        self.view.composer_text.clear();
        self.view.composer_revision.clear();
        if !self.view.route.is_empty() {
            match client.composer_draft(&self.view.route).await {
                Ok(Some((revision, text))) => {
                    self.view.composer_text = text.to_string();
                    self.view.composer_revision = revision;
                }
                Ok(None) => {}
                Err(error) => {
                    self.view.error = format!("Could not restore composer draft: {error:#}")
                }
            }
        }
        self.view.supports_attachments = client.supports_attachments();
        self.view.supports_interactions = client.supports_interactions();
        self.view.supports_direct = client.supports_direct();
        self.view.direct_incomplete = client.direct_incomplete();
        self.view.direct_threads = client
            .conversations()
            .into_iter()
            .map(|thread| {
                let selected = thread.id == self.view.direct_focus;
                ffi::DirectThread {
                    id: thread.id.into(),
                    peer: thread.account.into(),
                    server: thread.server.into(),
                    phase: format!("{:?}", thread.phase),
                    unread: u32::try_from(thread.unread).unwrap_or_default(),
                    pending_close: thread.pending_close,
                    pending_action: thread.pending_action.into(),
                    private_activity: thread.private_activity.into(),
                    mentions: thread.mentions,
                    favorite: thread.favorite,
                    can_move: thread.can_move,
                    can_cancel: thread.can_cancel,
                    can_activate: thread.can_activate,
                    votes: u32::try_from(thread.votes).unwrap_or_default(),
                    required_votes: u32::try_from(thread.required).unwrap_or_default(),
                    moves: u32::try_from(thread.moves).unwrap_or_default(),
                    endpoints: thread
                        .devices
                        .iter()
                        .map(|(_, id)| (*id).to_owned())
                        .collect(),
                    amendment: if selected {
                        thread
                            .amendment
                            .and_then(|a| serde_json::to_string(a).ok())
                            .unwrap_or_default()
                    } else {
                        String::new()
                    },
                    can_link: thread.can_link,
                    files: thread.files,
                    actions: thread.actions,
                    draft: if selected {
                        thread.draft.into()
                    } else {
                        String::new()
                    },
                    posts: if selected {
                        thread
                            .posts(&self.view.account)
                            .into_iter()
                            .map(|row| ffi::DirectPost {
                                mentioned: row.mentioned,
                                id: row.message.message_id,
                                edited: row.edited,
                                reply: row.reply,
                                liked: row
                                    .reactions
                                    .iter()
                                    .any(|(emoji, _, mine)| emoji == "👍" && *mine),
                                reactions: row
                                    .reactions
                                    .into_iter()
                                    .map(|(emoji, count, _)| format!("{emoji} {count}"))
                                    .collect::<Vec<_>>()
                                    .join("  "),
                                mine: row.message.sender_account_id == self.view.account,
                                body: row.message.body,
                                timestamp: row.message.client_timestamp,
                                files: row
                                    .message
                                    .attachments
                                    .iter()
                                    .map(|file| ffi::DirectFile {
                                        id: file.object_id.to_string(),
                                        name: file.filename.clone(),
                                        size: file.plaintext_len,
                                        media: file.media_type.clone(),
                                        server: file.server_id.clone(),
                                    })
                                    .collect(),
                            })
                            .collect()
                    } else {
                        Vec::new()
                    },
                }
            })
            .collect();
        self.view.supports_activity = client.supports_activity();
        self.view.presence = client.shares_availability();
        self.view.direct_drafts.clear();
        if let Some(thread) = self
            .view
            .direct_threads
            .iter()
            .find(|t| t.id == self.view.direct_focus && t.files && t.phase == "Ready")
        {
            self.view.direct_drafts = client
                .attachment_drafts(thread.id.parse()?)
                .await?
                .into_iter()
                .map(|(id, name)| ffi::AttachmentRow {
                    id: id.to_string(),
                    name,
                    size: 0,
                    media: String::new(),
                })
                .collect();
        }
        self.view.typing_allowed = client.typing_allowed(&self.view.route);
        self.view.typing = client.shares_typing(&self.view.route);
        self.view.pinned_ids = client.pinned_messages(&self.view.route);
        self.view.attachment_drafts.clear();
        if self.view.supports_attachments
            && let Ok(route) = self.view.route.parse()
        {
            self.view.attachment_drafts = client
                .attachment_drafts(route)
                .await?
                .into_iter()
                .map(|(id, name)| ffi::AttachmentRow {
                    size: 0,
                    media: String::new(),
                    id: id.to_string(),
                    name,
                })
                .collect();
        }
        let scope = (
            self.view.account.clone(),
            self.view.server.clone(),
            self.view.route.clone(),
        );
        if self.history_scope != scope {
            self.history_scope = scope;
            self.jump_focus = None;
            self.history_end = None;
            self.history_limit = 100;
        }
        self.view.history_older = false;
        self.view.history_newer = false;
        self.view.history_browsing = self.history_end.is_some();
        self.view.history_anchor = self.jump_focus.clone().unwrap_or_default();
        self.view.history_loaded = self
            .loaded_routes
            .get(&self.view.server)
            .is_some_and(|routes| routes.contains(&self.view.route));
        self.view.messages = if self.view.route.is_empty() {
            Vec::new()
        } else {
            let window = client
                .history_window(
                    &self.view.route,
                    self.history_end.as_deref(),
                    self.history_limit,
                )
                .await?;
            self.view.history_older = window.has_older;
            self.view.history_newer = window.has_newer;
            let outgoing = window.outgoing;
            let mut decorations = window.decorations;
            window
                .messages
                .into_iter()
                .map(|message| {
                    use cords_client_core::client::OutgoingState;
                    let transmission = match outgoing.get(&message.message_id) {
                        Some(OutgoingState::Pending) => "Pending transmission",
                        Some(OutgoingState::Accepted) => "Accepted by server",
                        Some(OutgoingState::Rejected) => "Send failed",
                        Some(OutgoingState::Uncertain) => "Transmission outcome unknown",
                        None => "",
                    };
                    let meta = decorations.remove(&message.message_id).unwrap_or_default();
                    let mention = meta.mention.unwrap_or_default();
                    let mention_name = self
                        .view
                        .members
                        .iter()
                        .find(|m| m.id == mention && !m.name.is_empty())
                        .map_or_else(|| mention.clone(), |m| m.name.clone());
                    let account = message.sender_account_id;
                    let author = client
                        .cached_account_profile_state(&account)?
                        .agreed
                        .map(|profile| profile.display_name)
                        .filter(|name| !name.is_empty())
                        .unwrap_or_else(|| account.clone());
                    Ok(ffi::MessageRow {
                        link: cords_client_core::links::candidate(&message.body)
                            .unwrap_or_default()
                            .to_owned(),
                        edited: meta.edited,
                        deleted: meta.deleted,
                        pinned: meta.pinned,
                        actionable: !meta.deleted
                            && matches!(transmission, "" | "Accepted by server"),
                        reply: meta.reply.unwrap_or_default(),
                        mention,
                        mention_name,
                        reactions: meta
                            .reactions
                            .into_iter()
                            .map(|(emoji, count, mine)| ffi::ReactionRow {
                                emoji,
                                count: u32::try_from(count).unwrap_or(u32::MAX),
                                mine,
                            })
                            .collect(),
                        id: message.message_id.clone(),
                        account,
                        author,
                        body: message.body,
                        timestamp: message.client_timestamp,
                        transmission: transmission.into(),
                        attachments: if client.supports_attachments()
                            && !matches!(
                                outgoing.get(&message.message_id),
                                Some(
                                    OutgoingState::Pending
                                        | OutgoingState::Rejected
                                        | OutgoingState::Uncertain
                                ),
                            ) {
                            message
                                .attachments
                                .iter()
                                .map(|file| ffi::AttachmentRow {
                                    size: file.plaintext_len,
                                    media: file.media_type.clone(),
                                    id: file.object_id.to_string(),
                                    name: file.filename.clone(),
                                })
                                .collect()
                        } else {
                            Vec::new()
                        },
                    })
                })
                .collect::<Result<_>>()?
        };
        for member in &mut self.view.members {
            member.name = client
                .cached_account_profile_state(&member.id)?
                .agreed
                .map(|profile| profile.display_name)
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| member.id.clone());
        }
        // Restore visible presentation from the selected account's sealed vault
        // before any network refresh. Server switches clear `people`, but must
        // not discard the account-wide verified profile cache.
        let mut accounts: Vec<_> = self
            .view
            .messages
            .iter()
            .rev()
            .map(|message| message.account.clone())
            .chain(std::iter::once(self.view.account.clone()))
            .chain(self.view.members.iter().map(|member| member.id.clone()))
            .chain(
                self.view
                    .role_members
                    .rows
                    .iter()
                    .map(|row| row.account.clone()),
            )
            .collect();
        let mut unique = std::collections::BTreeSet::new();
        accounts.retain(|account| unique.insert(account.clone()));
        accounts.truncate(128);
        for account in accounts {
            if !self.people.contains_key(&account) {
                let profile = self
                    .client
                    .as_ref()
                    .context("Account locked")?
                    .cached_account_profile(&account)
                    .await?;
                self.cache_person(&account, &profile.state, profile.image.as_deref());
            }
        }
        self.view.people = self.people.values().cloned().collect();
        let client = self.client.as_ref().context("Account locked")?;
        for person in &mut self.view.people {
            if person.name.is_empty()
                && client
                    .cached_account_profile_state(&person.id)?
                    .heads
                    .is_empty()
            {
                person.name = agreed_device_nickname(&self.view.devices, &person.id);
            }
        }
        Ok(())
    }
}

fn agreed_device_nickname(devices: &[ffi::DeviceRow], account: &str) -> String {
    let mut names = devices
        .iter()
        .filter(|device| device.account == account)
        .map(|device| device.name.as_str());
    names
        .next()
        .filter(|first| names.all(|name| name == *first))
        .unwrap_or_default()
        .into()
}

fn append_directory(
    members: &mut Vec<ffi::MemberRow>,
    devices: &mut Vec<ffi::DeviceRow>,
    page: cords_protocol::directory::AccountDirectoryPage,
) {
    for account in page.accounts {
        if members.iter().any(|row| row.id == account.account_id) {
            continue;
        }
        // Legacy device labels never resolve a conflicting canonical name.
        members.push(ffi::MemberRow {
            id: account.account_id.clone(),
            name: account.account_id.clone(),
            roles: Vec::new(),
            group: "Members".into(),
            color: String::new(),
        });
        devices.extend(account.devices.into_iter().map(|device| {
            ffi::DeviceRow {
                id: device.authorization.value.device_id,
                account: account.account_id.clone(),
                name: device
                    .user_card
                    .map_or_else(String::new, |card| card.value.nickname),
                generation: device.authorization.value.generation,
            }
        }));
    }
}
fn server_rows(
    client: &Client,
    health: &BTreeMap<String, (bool, String)>,
    order: &[String],
) -> Vec<ffi::ServerRow> {
    let mut servers = client.servers();
    servers.sort_by_key(|server| {
        order
            .iter()
            .position(|id| id == &server.server_id)
            .unwrap_or(usize::MAX)
    });
    servers
        .into_iter()
        .map(|server| {
            let status = health.get(&server.server_id).cloned().unwrap_or_default();
            let (unread_count, mentions) = if server.archived || server.admission_state != "active"
            {
                (0, 0)
            } else {
                client.server_activity(&server.server_id)
            };
            ffi::ServerRow {
                name: server.name,
                image: String::new(),
                shape: "circle".into(),
                id: server.server_id,
                origin: server.origin,
                state: if server.ownership_state == "UNCLAIMED" {
                    server.ownership_state
                } else {
                    server.admission_state.clone()
                },
                selected: server.active,
                archived: server.archived,
                connected: status.0 && server.admission_state == "active",
                error: status.1,
                unread: unread_count > 0,
                unread_count,
                mentions,
            }
        })
        .collect()
}
fn mode(public: bool) -> ConfidentialityMode {
    if public {
        ConfidentialityMode::Public
    } else {
        ConfidentialityMode::Encrypted
    }
}
fn preferences(value: &serde_json::Value) -> ffi::Preferences {
    let mut result = default_preferences();
    if let Some(name) = value["displayName"].as_str() {
        result.name = name.into();
    }
    if let Some(theme @ ("dark" | "light" | "midnight")) = value["theme"].as_str() {
        result.theme = theme.into();
    }
    result.compact = value["compact"].as_bool().unwrap_or(false);
    result.text_scale_percent = value["qtTextScalePercent"]
        .as_u64()
        .and_then(|size| u32::try_from(size).ok())
        .filter(|size| (100..=200).contains(size))
        .unwrap_or(100);
    result.server_icon_size = value["qtServerIconSize"]
        .as_u64()
        .and_then(|size| u32::try_from(size).ok())
        .filter(|size| [40, 48, 56].contains(size))
        .unwrap_or(48);
    result.reduced_motion = value["reducedMotion"].as_bool().unwrap_or(false);
    result.disable_animations = value["disableAvatarAnimations"].as_bool().unwrap_or(false);
    result.show_members = value["showMembers"].as_bool().unwrap_or(true);
    result.genericize = value["genericize"].as_bool().unwrap_or(false);
    result.hide_name = value["hideNicknameOnLock"].as_bool().unwrap_or(false);
    result.lock_on_suspend = value["lockOnSuspend"].as_bool().unwrap_or(true);
    result.lock_on_os_lock = value["lockOnOsLock"].as_bool().unwrap_or(true);
    result.notifications = value
        .pointer("/notifications/enabled")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(true);
    result.link_previews = value["linkPreviews"].as_bool().unwrap_or(false);
    result.notification_previews = value
        .pointer("/notifications/previews")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    result.do_not_disturb = value
        .pointer("/notifications/do_not_disturb")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    result.auto_lock_minutes = if value
        .get("autoLockMinutes")
        .is_some_and(serde_json::Value::is_null)
    {
        0
    } else {
        value["autoLockMinutes"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(15)
    };
    result
}

fn notification_preferences(value: &serde_json::Value) -> Result<notifications::Preferences> {
    value.get("notifications").map_or_else(
        || Ok(notifications::Preferences::default()),
        |value| {
            serde_json::from_value(value.clone())
                .context("Invalid encrypted notification preferences")
        },
    )
}

// Navigation lives in the existing encrypted per-account preference document.
// It is presentation state, never evidence of membership or channel access.
fn navigation(value: &serde_json::Value) -> Result<(Vec<String>, BTreeMap<String, String>)> {
    let Some(value) = value.get("qtNavigation") else {
        return Ok((Vec::new(), BTreeMap::new()));
    };
    ensure!(
        value.is_object(),
        "Invalid encrypted navigation preferences"
    );
    let order: Vec<String> = serde_json::from_value(
        value
            .get("serverOrder")
            .cloned()
            .unwrap_or_else(|| serde_json::json!([])),
    )
    .context("Invalid encrypted server order")?;
    let channels = serde_json::from_value(
        value
            .get("channels")
            .cloned()
            .unwrap_or_else(|| serde_json::json!({})),
    )
    .context("Invalid encrypted channel navigation")?;
    ensure!(
        order
            .iter()
            .enumerate()
            .all(|(index, id)| !order[..index].contains(id)),
        "Duplicate server in navigation order"
    );
    Ok((order, channels))
}

#[cfg(test)]
mod navigation_tests {
    use super::*;

    #[test]
    fn navigation_rejects_malformed_and_duplicate_ids() -> Result<()> {
        let empty = navigation(&serde_json::json!({}))?;
        assert!(empty.0.is_empty() && empty.1.is_empty());
        assert!(navigation(&serde_json::json!({"qtNavigation": []})).is_err());
        assert!(
            navigation(&serde_json::json!({"qtNavigation": {"serverOrder": ["a", "a"]}})).is_err()
        );
        assert!(navigation(&serde_json::json!({"qtNavigation": {"channels": {"a": 4}}})).is_err());
        Ok(())
    }

    #[tokio::test]
    async fn navigation_persists_independently_in_real_vaults() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let migrations =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../../migrations/sqlite");
        let registry = AccountRegistry::open(directory.path(), &migrations, None).await?;
        let first_password = "Mango Lantern independent navigation 83";
        let second_password = "Mango Lantern independent navigation 27";
        let mut first = registry.create("First", first_password, false).await?;
        let first_id = first.status().account_id;
        let mut value = first.ui_preferences();
        assert!(!super::preferences(&value).link_previews);
        value["linkPreviews"] = serde_json::json!(true);
        value["qtNavigation"] = serde_json::json!({"serverOrder": ["private-navigation-marker-a", "shared"], "channels": {"shared": "first-channel"}});
        first.save_ui_preferences(value.clone()).await?;
        first.shutdown().await;
        let mut second = registry.create("Second", second_password, false).await?;
        let second_id = second.status().account_id;
        let mut second_value = second.ui_preferences();
        assert!(navigation(&second_value)?.0.is_empty());
        second_value["qtNavigation"] = serde_json::json!({"serverOrder": ["shared", "b"], "channels": {"shared": "second-channel"}});
        second.save_ui_preferences(second_value.clone()).await?;
        second.shutdown().await;
        drop(registry);
        let registry = AccountRegistry::open(directory.path(), &migrations, None).await?;
        assert!(registry.unlock(&first_id, second_password).await.is_err());
        let first = registry.unlock(&first_id, first_password).await?;
        assert_eq!(first.ui_preferences(), value);
        assert!(super::preferences(&first.ui_preferences()).link_previews);
        // Presentation IDs do not create server memberships or credentials.
        assert!(first.servers().is_empty());
        assert!(first.identity_view()["membership"].is_null());
        first.shutdown().await;
        let second = registry.unlock(&second_id, second_password).await?;
        assert_eq!(second.ui_preferences(), second_value);
        assert!(!super::preferences(&second.ui_preferences()).link_previews);
        assert!(second.servers().is_empty());
        second.shutdown().await;
        Ok(())
    }
}

fn admission_notice(state: &str) -> &'static str {
    match state {
        "pending" => {
            "Your membership request has been submitted. Waiting for administrator approval."
        }
        "rejected" => "Your membership request was denied. You may submit a new request.",
        "active" => "Membership approved. Server access is available.",
        _ => "Server status updated.",
    }
}

fn update_admission_notice(notice: &mut String, previous: &str, current: &str) {
    if previous == "pending" && previous != current && notice == admission_notice(previous) {
        *notice = admission_notice(current).into();
    }
}

#[cfg(test)]
mod transfer_tests {
    use super::TransferSignal;

    #[tokio::test]
    async fn stale_cancellation_cannot_change_the_active_transfer() {
        let signal = TransferSignal::default();
        signal.activate(1);
        signal.cancel(1);
        signal.activate(0);
        signal.activate(2);
        signal.cancel(1);
        assert!(!signal.cancelled(2));

        signal.cancel(2);
        signal.cancel(1);
        assert!(signal.cancelled(2));
        signal.wait(2).await;

        signal.activate(0);
        signal.cancel(2);
        assert!(!signal.cancelled(2));
    }
}

#[cfg(test)]
mod admission_presentation_tests {
    use super::*;

    #[test]
    fn background_approval_replaces_the_pending_notice_only() {
        let mut notice = admission_notice("pending").to_owned();
        update_admission_notice(&mut notice, "pending", "active");
        assert_eq!(notice, admission_notice("active"));
        let mut unrelated = "Role policy saved".to_owned();
        update_admission_notice(&mut unrelated, "pending", "active");
        assert_eq!(unrelated, "Role policy saved");
    }

    #[test]
    fn disagreeing_device_names_do_not_pick_an_account_name() {
        let device = |id: &str, name: &str| ffi::DeviceRow {
            id: id.into(),
            account: "account".into(),
            name: name.into(),
            generation: 1,
        };
        assert_eq!(
            agreed_device_nickname(&[device("one", "Alice"), device("two", "Alice")], "account"),
            "Alice"
        );
        assert!(
            agreed_device_nickname(&[device("one", "Alice"), device("two", "Other")], "account")
                .is_empty()
        );
    }
}
