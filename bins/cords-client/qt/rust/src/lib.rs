//! Typed native presentation boundary. The worker, never Qt, owns the unlocked core.
//!
//! There are no `QObject` pointers in Rust and no JSON command dispatcher. Snapshots
//! contain verified presentation data only. Short exchanges do not span I/O awaits.

mod avatar;
mod download_publication;
mod inline;
mod live;
mod media;
mod preview;
use inline::previews_allowed;
mod runtime;
mod startup;
use anyhow::{Context as _, Result};
pub use media::{NativeImage, open_image};
use runtime::{Command, DraftEdits, Envelope, Environment, LockSignal, Scope, Worker};
use std::{
    cell::Cell,
    io::Write as _,
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};
use tokio::sync::mpsc;
use zeroize::Zeroizing;

#[allow(unsafe_code)] // CXX-generated glue only; no handwritten unsafe code.
#[cxx::bridge(namespace = "cords")]
pub mod ffi {
    #[derive(Debug)]
    struct NativeFrame {
        width: u32,
        height: u32,
        bits: u32,
        duration_ticks: u32,
        ticks_numerator: u32,
        ticks_denominator: u32,
        loops: u32,
        last: bool,
        pixels: Vec<u8>,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct AccountRow {
        id: String,
        name: String,
        avatar: String,
        shape: String,
        x_milli: u32,
        y_milli: u32,
        zoom_milli: u32,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct ServerRow {
        name: String,
        image: String,
        shape: String,
        id: String,
        origin: String,
        state: String,
        selected: bool,
        archived: bool,
        connected: bool,
        error: String,
        unread: bool,
        unread_count: u64,
        mentions: u64,
    }
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    struct ActivityView {
        available: Vec<String>,
        typing: Vec<String>,
        ready: bool,
    }
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    struct Category {
        id: String,
        name: String,
        routes: Vec<String>,
        collapsed: bool,
    }
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    struct ChannelRow {
        unread: u64,
        mentions: u64,
        first_unread: String,
        first_mention: String,
        last_unread: String,
        saved_place: String,
        favorite: bool,
        id: String,
        name: String,
        mode: String,
        epoch: u64,
        joined: bool,
        retired: bool,
        acknowledgement: bool,
        can_manage: bool,
        can_roster: bool,
        can_retire: bool,
        can_replace: bool,
        permissions_known: bool,
        can_view_channel: bool,
        can_read_messages: bool,
        can_send_messages: bool,
    }
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    struct MessageRow {
        link: String,
        id: String,
        account: String,
        author: String,
        body: String,
        timestamp: u64,
        transmission: String,
        attachments: Vec<AttachmentRow>,
        edited: bool,
        deleted: bool,
        pinned: bool,
        actionable: bool,
        reply: String,
        mention: String,
        mention_name: String,
        reactions: Vec<ReactionRow>,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct ReactionRow {
        emoji: String,
        count: u32,
        mine: bool,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct AttachmentRow {
        size: u64,
        media: String,
        id: String,
        name: String,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct RecoveryRow {
        id: String,
        epoch: u64,
        revision: u64,
        committer_available: bool,
    }
    #[derive(Clone, PartialEq, Eq)]
    struct DirectFile {
        id: String,
        server: String,
        media: String,
        name: String,
        size: u64,
    }
    #[derive(Clone, PartialEq, Eq)]
    struct DirectPost {
        mentioned: bool,
        id: String,
        edited: bool,
        reply: String,
        reactions: String,
        liked: bool,
        mine: bool,
        body: String,
        timestamp: u64,
        files: Vec<DirectFile>,
    }
    #[derive(Clone, PartialEq, Eq)]
    struct DirectThread {
        favorite: bool,
        mentions: bool,
        id: String,
        peer: String,
        server: String,
        phase: String,
        unread: u32,
        pending_close: bool,
        pending_action: String,
        private_activity: String,
        can_move: bool,
        can_cancel: bool,
        can_activate: bool,
        votes: u32,
        required_votes: u32,
        endpoints: Vec<String>,
        amendment: String,
        can_link: bool,
        files: bool,
        moves: u32,
        actions: bool,
        draft: String,
        posts: Vec<DirectPost>,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct MemberRow {
        id: String,
        name: String,
        roles: Vec<String>,
        group: String,
        color: String,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct PersonRow {
        id: String,
        name: String,
        image: String,
        shape: String,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct DeviceRow {
        id: String,
        account: String,
        name: String,
        generation: u64,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct RequestRow {
        has_profile: bool,
        requested_at: u64,
        id: String,
        account: String,
        name: String,
        state: String,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct RoleRow {
        editable: bool,
        deletable: bool,
        member_count: u64,
        id: String,
        name: String,
        color: String,
        description: String,
        priority: u32,
        permissions: Vec<String>,
        mentionable: bool,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct RolePositionRow {
        id: String,
        priority: u32,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct RoleMemberRow {
        account: String,
        can_assign: bool,
        can_remove: bool,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct RoleMembers {
        role: String,
        assigned: bool,
        revision: u64,
        loaded: bool,
        next_after: String,
        member_count: u64,
        rows: Vec<RoleMemberRow>,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct RoleTarget {
        account: String,
        revision: u64,
        loaded: bool,
        assigned: Vec<String>,
        assignable: Vec<String>,
        removable: Vec<String>,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct AuditRow {
        revision: u64,
        actor: String,
        operation: String,
        target: String,
        timestamp: u64,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct Profile {
        account: String,
        name: String,
        image: String,
        shape: String,
        heads: Vec<String>,
        conflicts: Vec<String>,
        pending: String,
    }
    #[derive(Clone, Debug, Default)]
    struct AvatarDraft {
        id: String,
        image: String,
        width: u32,
        height: u32,
    }
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    struct ServerPresentation {
        supported: bool,
        loaded: bool,
        can_edit: bool,
        revision: u64,
        name: String,
        description: String,
        background: String,
        image: String,
        shape: String,
        has_icon: bool,
    }
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct Preferences {
        name: String,
        theme: String,
        compact: bool,
        text_scale_percent: u32,
        server_icon_size: u32,
        reduced_motion: bool,
        disable_animations: bool,
        show_members: bool,
        auto_lock_minutes: u32,
        genericize: bool,
        hide_name: bool,
        lock_on_suspend: bool,
        lock_on_os_lock: bool,
        notifications: bool,
        notification_previews: bool,
        link_previews: bool,
        do_not_disturb: bool,
    }
    #[derive(Clone, Debug)]
    struct Alert {
        id: String,
        title: String,
        body: String,
        label: String,
    }
    #[derive(Clone, Debug, Default)]
    struct DeploymentPreflight {
        host: String,
        port: u16,
        algorithm: String,
        fingerprint: String,
        previous: String,
        architecture: String,
        distribution: String,
        distribution_like: String,
        distribution_version: String,
        native_status: String,
        native_available: bool,
        root: bool,
        docker: bool,
        compose: bool,
        docker_access: bool,
        passwordless_sudo: bool,
        sudo_verified: bool,
        plan_id: String,
        plan_summary: String,
        plan_needs_password: bool,
        backend_ready: bool,
        backend_certificate_pem: String,
        stage: String,
        finished: bool,
    }

    #[derive(Debug)]
    struct DeploymentTransport {
        backend_port: u16,
        terminating_proxy: bool,
        names: String,
        organization: String,
        certificate_path: String,
        key_path: String,
        ca_path: String,
        upstream_name: String,
        proxy_address: String,
    }
    #[derive(Clone, Debug)]
    struct DeploymentRecoveryRow {
        id: String,
        method: String,
        host: String,
        port: u16,
        user: String,
        origin: String,
        backend_port: u16,
        routing_mode: u8,
        upstream_name: String,
        proxy_address: String,
        administrator_certificate: bool,
        certificate: String,
    }
    #[derive(Default)]
    struct FilePreview {
        website_failure: String,
        ticket: u64,
        video: Vec<u8>,
        audio_only: bool,
        account: String,
        server: String,
        route: String,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        text: String,
    }
    #[derive(Clone)]
    struct SearchHit {
        channel: String,
        route: String,
        id: String,
        author: String,
        account: String,
        excerpt: String,
        timestamp: u64,
        pinned: bool,
    }
    #[derive(Clone, Debug)]
    struct Snapshot {
        search_token: String,
        search_running: bool,
        search_more: bool,
        search_hits: Vec<SearchHit>,
        completed: u64,
        recorded_submission: u64,
        recorded_interaction: u64,
        recorded_attachment_submission: u64,
        unlocked: bool,
        legacy: bool,
        account: String,
        device: String,
        server: String,
        origin: String,
        ownership: String,
        admission: String,
        join_policy: Vec<String>,
        route: String,
        error: String,
        notice: String,
        join_origin: String,
        join_name: String,
        join_server_id: String,
        join_ownership: String,
        join_description: String,
        join_owner: String,
        join_tls_key: String,
        join_certificate_trust: String,
        deployment: DeploymentPreflight,
        deployment_recovery: Vec<DeploymentRecoveryRow>,
        connected: bool,
        can_create: bool,
        can_approve: bool,
        can_roles: bool,
        can_create_roles: bool,
        can_assign: bool,
        can_audit: bool,
        revoked: bool,
        burned: bool,
        revision: u64,
        roles_active: bool,
        server_muted: bool,
        route_muted: bool,
        history_older: bool,
        history_newer: bool,
        history_browsing: bool,
        history_loaded: bool,
        directory_after: String,
        presentation_error: String,
        directory_loaded: bool,
        audit_after: u64,
        accounts: Vec<AccountRow>,
        servers: Vec<ServerRow>,
        channels: Vec<ChannelRow>,
        messages: Vec<MessageRow>,
        attachment_drafts: Vec<AttachmentRow>,
        composer_text: String,
        composer_revision: String,
        supports_attachments: bool,
        supports_interactions: bool,
        category_revision: u64,
        can_organize: bool,
        supports_direct: bool,
        direct_incomplete: bool,
        direct_focus: String,
        direct_drafts: Vec<AttachmentRow>,
        device_pilot: bool,
        root_present: bool,
        link_public: String,
        link_result: String,
        direct_threads: Vec<DirectThread>,
        supports_activity: bool,
        presence: bool,
        typing: bool,
        typing_allowed: bool,
        categories: Vec<Category>,
        loose: Vec<String>,
        pinned_ids: Vec<String>,
        history_anchor: String,
        transfer_id: u32,
        transfer_route: String,
        transfer_server: String,
        transfer_kind: String,
        transfer_file: u32,
        transfer_files: u32,
        transfer_done: u64,
        transfer_total: u64,
        members: Vec<MemberRow>,
        people: Vec<PersonRow>,
        devices: Vec<DeviceRow>,
        requests: Vec<RequestRow>,
        requests_loaded: bool,
        recoveries: Vec<RecoveryRow>,
        recoveries_loaded: bool,
        recovery_after: String,
        can_recover: bool,
        roles: Vec<RoleRow>,
        role_target: RoleTarget,
        role_members: RoleMembers,
        channel_overrides: String,
        audit: Vec<AuditRow>,
        profile: Profile,
        avatar_draft: AvatarDraft,
        server_icon_draft: AvatarDraft,
        server_profile: ServerPresentation,
        preferences: Preferences,
        notifications: Vec<Alert>,
    }
    extern "Rust" {
        type NativeImage;
        fn open_image(source: &str) -> Result<Box<NativeImage>>;
        fn next_frame(self: &mut NativeImage) -> Result<NativeFrame>;
        type Desktop;
        fn start_desktop(state: String, migrations: String, ca: String) -> Result<Box<Desktop>>;
        fn take_updates(self: &Desktop) -> Result<Vec<Snapshot>>;
        fn take_alerts(self: &Desktop) -> Result<Vec<Alert>>;
        fn notification_environment(self: &Desktop, visible: bool, allowed: bool);
        fn activate_alert(self: &Desktop, id: String) -> Result<()>;
        fn mute_server(self: &Desktop, muted: bool) -> Result<()>;
        fn mute_route(self: &Desktop, route: String, muted: bool) -> Result<()>;
        fn refresh(self: &Desktop) -> Result<()>;
        fn link_account(
            self: &Desktop,
            name: String,
            password: String,
            account: String,
            certificate: String,
        ) -> Result<()>;
        fn create_account(
            self: &Desktop,
            name: String,
            password: String,
            allow_weak: bool,
        ) -> Result<()>;
        fn unlock_account(self: &Desktop, account: String, password: String) -> Result<()>;
        fn unlock_stdin(self: &Desktop, account: String) -> Result<()>;
        fn migrate_account(
            self: &Desktop,
            name: String,
            old_password: String,
            password: String,
            allow_weak: bool,
        ) -> Result<()>;
        fn lock_account(self: &Desktop, sign_out: bool) -> Result<()>;
        fn platform_lock(self: &Desktop, suspended: bool) -> Result<bool>;
        fn remove_account(self: &Desktop, account: String, password: String) -> Result<()>;
        fn change_password(
            self: &Desktop,
            account: String,
            old_password: String,
            password: String,
            allow_weak: bool,
        ) -> Result<()>;
        fn activity(self: &Desktop);
        fn trust_server(self: &Desktop, origin: String) -> Result<()>;
        fn inspect_join(self: &Desktop, origin: String) -> Result<()>;
        fn inspect_join_certificate(self: &Desktop, origin: String, file: String) -> Result<()>;
        fn confirm_join(self: &Desktop, origin: String) -> Result<()>;
        fn test_deployment(
            self: &Desktop,
            host: String,
            port: u16,
            user: String,
            method: u8,
            file: String,
            secret: String,
        ) -> Result<()>;
        fn confirm_deployment_host(self: &Desktop, fingerprint: String) -> Result<()>;
        fn verify_deployment_sudo(self: &Desktop, password: String) -> Result<()>;
        fn close_deployment_preflight(self: &Desktop) -> Result<()>;
        fn resume_deployment(self: &Desktop, id: String, password: String) -> Result<()>;
        fn dismiss_deployment(self: &Desktop, id: String) -> Result<()>;
        fn save_deployment_proxy_address(self: &Desktop, id: String, address: String)
        -> Result<()>;
        fn prepare_deployment(
            self: &Desktop,
            name: String,
            origin: String,
            image: String,
            native: bool,
            transport: DeploymentTransport,
        ) -> Result<()>;
        fn apply_deployment(self: &Desktop, confirmation: String, password: String) -> Result<()>;
        fn cancel_deployment(self: &Desktop);
        fn select_server(self: &Desktop, server: String) -> Result<()>;
        fn authenticate(self: &Desktop) -> Result<()>;
        fn claim_ownership(self: &Desktop, code: String) -> Result<()>;
        fn recover_ownership(self: &Desktop, code: String) -> Result<()>;
        fn designate_successor(self: &Desktop, account: String) -> Result<()>;
        fn accept_successor(self: &Desktop, hash: String) -> Result<()>;
        fn remove_server(self: &Desktop, server: String, local_only: bool) -> Result<()>;
        fn archive_server(self: &Desktop, server: String) -> Result<()>;
        fn burn_identity(self: &Desktop) -> Result<()>;
        fn retry_burns(self: &Desktop) -> Result<()>;
        fn select_channel(self: &Desktop, channel: String) -> Result<()>;
        fn newer_messages(self: &Desktop, channel: String) -> Result<()>;
        fn older_messages(self: &Desktop, channel: String) -> Result<()>;
        fn latest_messages(self: &Desktop, channel: String) -> Result<()>;
        fn create_channel(self: &Desktop, name: String, is_public: bool) -> Result<()>;
        fn replace_channel(
            self: &Desktop,
            channel: String,
            name: String,
            is_public: bool,
        ) -> Result<()>;
        fn retire_channel(self: &Desktop, channel: String) -> Result<()>;
        fn load_recoveries(self: &Desktop, after: String) -> Result<()>;
        fn recover_channel(self: &Desktop, channel: String, name: String) -> Result<()>;
        fn acknowledge_public(self: &Desktop, channel: String) -> Result<()>;
        fn join_channel(self: &Desktop, channel: String) -> Result<()>;
        fn publish_keys(self: &Desktop) -> Result<()>;
        fn reference_message(
            self: &Desktop,
            channel: String,
            text: String,
            reply: String,
            mention: String,
        ) -> Result<()>;
        fn edit_message(
            self: &Desktop,
            channel: String,
            target: String,
            text: String,
        ) -> Result<()>;
        fn delete_message(self: &Desktop, channel: String, target: String) -> Result<()>;
        fn react(
            self: &Desktop,
            channel: String,
            target: String,
            emoji: String,
            active: bool,
        ) -> Result<()>;
        fn pin_message(self: &Desktop, channel: String, target: String, active: bool)
        -> Result<()>;
        fn find_posts(
            self: &Desktop,
            token: String,
            query: String,
            author: String,
            all: bool,
            pinned: bool,
            files: bool,
        ) -> Result<()>;
        fn search_page(self: &Desktop, token: String, more: bool) -> Result<()>;
        fn direct_action(self: &Desktop, key: String, action: String, text: String) -> Result<()>;
        fn share_activity(self: &Desktop, route: String, enabled: bool) -> Result<()>;
        fn typing_input(self: &Desktop, route: String, active: bool);
        fn activity_view(
            self: &Desktop,
            account: String,
            server: String,
            route: String,
        ) -> ActivityView;
        fn organize(
            self: &Desktop,
            revision: u64,
            action: String,
            group: String,
            value: String,
            before: String,
        ) -> Result<()>;
        fn collapse_category(self: &Desktop, group: String, collapsed: bool) -> Result<()>;
        fn favorite_channel(self: &Desktop, route: String, favorite: bool) -> Result<()>;
        fn open_saved(self: &Desktop, route: String, target: String) -> Result<()>;
        fn open_hit(self: &Desktop, token: String, index: u32) -> Result<()>;
        fn save_place(self: &Desktop, channel: String, target: String) -> Result<()>;
        fn mark_read(self: &Desktop, channel: String, target: String) -> Result<()>;
        fn jump_message(self: &Desktop, channel: String, target: String) -> Result<()>;
        fn send_message(self: &Desktop, channel: String, body: String) -> Result<()>;
        fn edit_composer_draft(
            self: &Desktop,
            account: String,
            server: String,
            channel: String,
            body: String,
        ) -> Result<String>;
        fn send_composer_draft(
            self: &Desktop,
            account: String,
            server: String,
            channel: String,
            body: String,
            objects: Vec<String>,
            revision: String,
        ) -> Result<()>;
        fn send_with_attachments(
            self: &Desktop,
            channel: String,
            body: String,
            objects: Vec<String>,
        ) -> Result<()>;
        fn paste_png(self: &Desktop, channel: String, bytes: &[u8]) -> Result<()>;
        fn open_attachment(
            self: &Desktop,
            channel: String,
            message: String,
            object: String,
        ) -> Result<()>;
        fn request_inline(
            self: &Desktop,
            ticket: u64,
            route: String,
            message: String,
            object: String,
            link: String,
            expanded: bool,
        ) -> bool;
        fn previews_allowed(view: &Snapshot) -> bool;
        fn inline_percent(self: &Desktop) -> u8;
        fn cancel_inline(self: &Desktop);
        fn inline_active(self: &Desktop) -> bool;
        fn take_inline(self: &Desktop) -> Vec<FilePreview>;
        fn take_previews(self: &Desktop) -> Result<Vec<FilePreview>>;
        fn stage_attachments(self: &Desktop, channel: String, paths: Vec<String>) -> Result<()>;
        fn remove_attachment(self: &Desktop, channel: String, object: String) -> Result<()>;
        fn cancel_transfer(self: &Desktop, id: u32);

        fn save_attachment(
            self: &Desktop,
            channel: String,
            message: String,
            object: String,
            destination: String,
        ) -> Result<()>;
        fn synchronize(self: &Desktop) -> Result<()>;
        fn load_directory(self: &Desktop, after: String) -> Result<()>;
        fn load_server_profile(self: &Desktop) -> Result<()>;
        fn save_server_profile(
            self: &Desktop,
            name: String,
            description: String,
            background: String,
            revision: u64,
            request_id: String,
        ) -> Result<()>;
        fn load_requests(self: &Desktop) -> Result<()>;
        fn load_request_profile(self: &Desktop, device: String) -> Result<()>;
        fn approve_request(self: &Desktop, device: String) -> Result<()>;
        fn reject_request(self: &Desktop, device: String) -> Result<()>;
        fn add_device(self: &Desktop, channel: String, device: String) -> Result<()>;
        fn remove_device(self: &Desktop, channel: String, device: String) -> Result<()>;
        fn revoke_device(self: &Desktop) -> Result<()>;
        fn load_roles(self: &Desktop) -> Result<()>;
        fn load_channel_overrides(self: &Desktop, route: String) -> Result<()>;
        fn save_channel_override(
            self: &Desktop,
            route: String,
            role: String,
            revision: i64,
            view: i32,
            read: i32,
            write: i32,
        ) -> Result<()>;
        fn load_account_roles(self: &Desktop, account: String) -> Result<()>;
        fn load_role_members(
            self: &Desktop,
            role: String,
            assigned: bool,
            after: String,
        ) -> Result<()>;
        fn reorder_roles(
            self: &Desktop,
            positions: Vec<RolePositionRow>,
            revision: u64,
            request_id: String,
        ) -> Result<()>;
        fn put_role(self: &Desktop, role: RoleRow, revision: u64, request_id: String)
        -> Result<()>;
        fn delete_role(
            self: &Desktop,
            role: String,
            revision: u64,
            request_id: String,
        ) -> Result<()>;
        fn assign_role(
            self: &Desktop,
            account: String,
            role: String,
            remove: bool,
            revision: u64,
            request_id: String,
        ) -> Result<()>;
        fn load_audit(self: &Desktop, after: u64) -> Result<()>;
        fn load_profile(self: &Desktop, account: String) -> Result<()>;
        fn save_profile_name(self: &Desktop, name: String, heads: Vec<String>) -> Result<()>;
        fn prepare_avatar(self: &Desktop, path: String) -> Result<()>;
        fn prepare_server_icon(self: &Desktop, path: String) -> Result<()>;
        fn save_server_icon(
            self: &Desktop,
            id: String,
            x: f64,
            y: f64,
            zoom: f64,
            shape: String,
        ) -> Result<()>;
        fn cancel_server_icon(self: &Desktop) -> Result<()>;
        fn remove_server_icon(self: &Desktop, revision: u64, request_id: String) -> Result<()>;
        fn save_avatar(
            self: &Desktop,
            id: String,
            x: f64,
            y: f64,
            zoom: f64,
            shape: String,
        ) -> Result<()>;
        fn cancel_avatar(self: &Desktop) -> Result<()>;
        fn remove_avatar(self: &Desktop, heads: Vec<String>) -> Result<()>;
        fn save_preferences(self: &Desktop, preferences: Preferences) -> Result<()>;
    }
}

/// Owns bounded worker input and presentation output; never stores a core Client.
pub struct Desktop {
    sender: Option<mpsc::Sender<Envelope>>,
    updates: Arc<Mutex<Option<ffi::Snapshot>>>,
    activity: Arc<AtomicBool>,
    stopping: Arc<AtomicBool>,
    lock: Arc<LockSignal>,
    transfers: Arc<runtime::TransferSignal>,
    deployment_cancel: Arc<AtomicBool>,
    environment: Arc<Environment>,
    alerts: Arc<Mutex<std::collections::VecDeque<ffi::Alert>>>,
    scope: Arc<Mutex<Scope>>,
    draft_edits: Arc<DraftEdits>,
    worker: Option<JoinHandle<()>>,
}
impl std::fmt::Debug for Desktop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Desktop").finish_non_exhaustive()
    }
}

fn report_worker_failure(
    updates: &Mutex<Option<ffi::Snapshot>>,
    scope: &Mutex<Scope>,
    alerts: &Mutex<std::collections::VecDeque<ffi::Alert>>,
    draft_edits: &DraftEdits,
    transfers: &runtime::TransferSignal,
    phase: &str,
) {
    *scope
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Scope::default();
    alerts
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear();
    draft_edits
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear();
    transfers.inline.clear();
    // A panic can race the UI poll after a verified preview was published.
    // Clear it even if publishing poisoned the exchange itself.
    transfers
        .preview
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    transfers.preview.clear_poison();
    draft_edits.clear_poison();
    let mut view = runtime::empty_snapshot();
    view.error =
        format!("Account worker stopped during {phase}. Restart Cords to unlock your vault.");
    *updates
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(view);
    updates.clear_poison();
    alerts.clear_poison();
    scope.clear_poison();
    let _ = writeln!(
        std::io::stderr().lock(),
        "Cords account worker stopped: {phase}"
    );
}

#[cfg(test)]
#[test]
fn worker_failure_replaces_the_unlocked_presentation_and_clears_alerts() {
    let mut previous = runtime::empty_snapshot();
    previous.unlocked = true;
    previous.account = "synthetic account".into();
    let updates = Mutex::new(Some(previous));
    let scope = Mutex::new(Scope::default());
    let alerts = Mutex::new(std::collections::VecDeque::from([ffi::Alert {
        id: "fixture".into(),
        title: "private title".into(),
        body: "private content".into(),
        label: String::new(),
    }]));
    let edits = DraftEdits::default();
    edits.lock().unwrap().insert(
        ("account".into(), "server".into(), "route".into()),
        ("revision".into(), Zeroizing::new("private composer".into())),
    );
    let transfers = runtime::TransferSignal::default();
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let mut slot = transfers.preview.lock().unwrap();
        *slot = Some(ffi::FilePreview {
            text: "private text".into(),
            ..Default::default()
        });
        panic!("synthetic worker failure");
    }));
    assert!(transfers.preview.is_poisoned());
    report_worker_failure(
        &updates,
        &scope,
        &alerts,
        &edits,
        &transfers,
        "MLS roster change",
    );
    assert!(transfers.preview.lock().unwrap().is_none());
    let view = updates.into_inner().unwrap().unwrap();
    assert!(!view.unlocked);
    assert!(view.account.is_empty());
    assert!(view.error.contains("MLS roster change"));
    assert!(alerts.into_inner().unwrap().is_empty());
    assert!(edits.into_inner().unwrap().is_empty());
}

/// Start one account runtime. Paths are supplied by the native platform adapter.
/// # Errors
/// Returns an error if the worker cannot be started.
pub fn start_desktop(state: String, migrations: String, ca: String) -> Result<Box<Desktop>> {
    let (sender, receiver) = mpsc::channel(32);
    let updates = Arc::new(Mutex::new(None));
    let activity = Arc::new(AtomicBool::new(false));
    let stopping = Arc::new(AtomicBool::new(false));
    let scope = Arc::new(Mutex::new(Scope::default()));
    let output = updates.clone();
    let input_activity = activity.clone();
    let worker_stopping = stopping.clone();
    let worker_scope = scope.clone();
    let lock = Arc::new(LockSignal::default());
    let worker_lock = lock.clone();
    let transfers = Arc::new(runtime::TransferSignal::default());
    let worker_transfers = transfers.clone();
    let environment = Arc::new(Environment::default());
    let worker_environment = environment.clone();
    let alerts = Arc::new(Mutex::new(std::collections::VecDeque::new()));
    let worker_alerts = alerts.clone();
    let draft_edits = Arc::new(DraftEdits::default());
    let worker_edits = draft_edits.clone();
    let worker = std::thread::Builder::new()
        .name("cords-account".into())
        // MLS and TLS chain validation also run here in debug packages.
        .stack_size(8 * 1024 * 1024)
        .spawn(move || {
            let result = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build();
            match result {
                Ok(runtime) => {
                    let phase = Cell::new("startup");
                    if catch_unwind(AssertUnwindSafe(|| {
                        runtime.block_on(Worker::run(
                            PathBuf::from(state),
                            PathBuf::from(migrations),
                            (!ca.is_empty()).then(|| PathBuf::from(ca)),
                            receiver,
                            output.clone(),
                            input_activity,
                            worker_stopping,
                            worker_scope.clone(),
                            worker_lock,
                            worker_transfers.clone(),
                            worker_environment.clone(),
                            worker_alerts.clone(),
                            worker_edits.clone(),
                            &phase,
                        ))
                    }))
                    .is_err()
                    {
                        if let Ok(mut link) = worker_environment.signals.lock() {
                            link.clear();
                        }
                        report_worker_failure(
                            &output,
                            &worker_scope,
                            &worker_alerts,
                            &worker_edits,
                            &worker_transfers,
                            phase.get(),
                        );
                    }
                }
                Err(error) => {
                    if let Ok(mut slot) = output.lock() {
                        let mut snapshot = runtime::empty_snapshot();
                        snapshot.error = format!("Cannot start account runtime: {error}");
                        *slot = Some(snapshot);
                    }
                }
            }
        })?;
    Ok(Box::new(Desktop {
        sender: Some(sender),
        updates,
        activity,
        stopping,
        lock,
        transfers,
        deployment_cancel: Arc::new(AtomicBool::new(false)),
        environment,
        alerts,
        scope,
        draft_edits,
        worker: Some(worker),
    }))
}

impl Desktop {
    fn submit(&self, command: Command) -> Result<()> {
        let expected = self
            .scope
            .lock()
            .map_err(|_| anyhow::anyhow!("Account scope exchange failed"))?
            .clone();
        self.submit_in_scope(command, expected)
    }

    fn submit_in_scope(&self, command: Command, expected: Scope) -> Result<()> {
        anyhow::ensure!(
            !self.lock.pending(),
            "Account is locking; wait for the locked picker"
        );
        self.sender
            .as_ref()
            .context("Desktop is shutting down")?
            .try_send(Envelope { command, expected })
            .map_err(|error| {
                anyhow::anyhow!(
                    "Account worker is busy or closed: {}",
                    match error {
                        mpsc::error::TrySendError::Full(_) =>
                            "request queue is full; retry after the current operation",
                        mpsc::error::TrySendError::Closed(_) => "worker stopped; restart Cords",
                    }
                )
            })
    }
    /// Drain at most one immutable snapshot without blocking on application I/O.
    /// # Errors
    /// Reports an invalid worker exchange instead of silently losing updates.
    pub fn take_updates(&self) -> Result<Vec<ffi::Snapshot>> {
        Ok(self
            .updates
            .lock()
            .map_err(|_| anyhow::anyhow!("Presentation exchange failed"))?
            .take()
            .into_iter()
            .collect())
    }
    pub fn activity(&self) {
        self.activity.store(true, Ordering::Release);
    }
    /// Drain bounded, already approved notifications for the native presenter.
    /// # Errors
    /// Reports a failed exchange rather than presenting unverified fallback data.
    pub fn take_alerts(&self) -> Result<Vec<ffi::Alert>> {
        let mut alerts = self
            .alerts
            .lock()
            .map_err(|_| anyhow::anyhow!("Notification exchange failed"))?;
        if self.lock.pending() {
            alerts.clear();
        }
        Ok(alerts.drain(..).collect())
    }
    pub fn notification_environment(&self, visible: bool, allowed: bool) {
        self.environment.visible.store(visible, Ordering::Release);
        self.environment.allowed.store(allowed, Ordering::Release);
    }
    /// # Errors
    /// Returns stale notification, account scope, or authoritative selection errors.
    pub fn activate_alert(&self, id: String) -> Result<()> {
        self.submit(Command::ActivateAlert(id))
    }
    /// # Errors
    /// Returns invalid scope or encrypted preference storage errors.
    pub fn mute_server(&self, muted: bool) -> Result<()> {
        self.submit(Command::MuteServer(muted))
    }
    /// # Errors
    /// Returns invalid route or encrypted preference storage errors.
    pub fn mute_route(&self, route: String, muted: bool) -> Result<()> {
        self.submit(Command::MuteRoute(route, muted))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn refresh(&self) -> Result<()> {
        self.submit(Command::Refresh)
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn link_account(
        &self,
        name: String,
        password: String,
        account: String,
        certificate: String,
    ) -> Result<()> {
        anyhow::ensure!(
            certificate.len() <= 4096 && account.len() == 43,
            "Check the complete account ID and certificate"
        );
        self.submit(Command::Link(
            name,
            Zeroizing::new(password),
            account,
            certificate,
        ))
    }
    /// # Errors
    /// Rejects unavailable workers or invalid input.
    pub fn create_account(&self, name: String, password: String, allow_weak: bool) -> Result<()> {
        self.submit(Command::Create(name, Zeroizing::new(password), allow_weak))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn unlock_account(&self, account: String, password: String) -> Result<()> {
        self.submit(Command::Unlock(account, Zeroizing::new(password)))
    }
    /// Read bounded redirected credentials directly in Rust during local startup.
    /// # Errors
    /// Returns invalid account, input, or worker submission errors.
    pub fn unlock_stdin(&self, account: String) -> Result<()> {
        anyhow::ensure!(
            account.len() == 43
                && account
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-'),
            "Use the exact account ID from --list-accounts"
        );
        self.submit(Command::Unlock(account, startup::password_stdin()?))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn migrate_account(
        &self,
        name: String,
        old_password: String,
        password: String,
        allow_weak: bool,
    ) -> Result<()> {
        self.submit(Command::Migrate(
            name,
            Zeroizing::new(old_password),
            Zeroizing::new(password),
            allow_weak,
        ))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn lock_account(&self, sign_out: bool) -> Result<()> {
        anyhow::ensure!(
            self.sender
                .as_ref()
                .is_some_and(|sender| !sender.is_closed()),
            "Account worker stopped; restart Cords"
        );
        self.lock.request(sign_out);
        if let Ok(mut link) = self.environment.signals.lock() {
            link.clear();
        }
        Ok(())
    }
    /// Apply the verified local account policy to an operating-system event.
    /// # Errors
    /// Reports a stopped account runtime instead of claiming the vault locked.
    pub fn platform_lock(&self, suspended: bool) -> Result<bool> {
        anyhow::ensure!(
            self.sender
                .as_ref()
                .is_some_and(|sender| !sender.is_closed()),
            "Account worker stopped; restart Cords"
        );
        let requested = self.lock.platform_request(suspended);
        if requested && let Ok(mut link) = self.environment.signals.lock() {
            link.clear();
        }
        Ok(requested)
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn remove_account(&self, account: String, password: String) -> Result<()> {
        self.submit(Command::RemoveAccount(account, Zeroizing::new(password)))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn change_password(
        &self,
        account: String,
        old_password: String,
        password: String,
        allow_weak: bool,
    ) -> Result<()> {
        self.submit(Command::Password(
            account,
            Zeroizing::new(old_password),
            Zeroizing::new(password),
            allow_weak,
        ))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn trust_server(&self, origin: String) -> Result<()> {
        self.submit(Command::Trust(origin))
    }

    pub fn inspect_join(&self, origin: String) -> Result<()> {
        self.submit(Command::InspectJoin(origin, None))
    }

    pub fn inspect_join_certificate(&self, origin: String, file: String) -> Result<()> {
        self.submit(Command::InspectJoin(origin, Some(PathBuf::from(file))))
    }

    pub fn confirm_join(&self, origin: String) -> Result<()> {
        self.submit(Command::ConfirmJoin(origin))
    }

    pub fn test_deployment(
        &self,
        host: String,
        port: u16,
        user: String,
        method: u8,
        file: String,
        secret: String,
    ) -> Result<()> {
        use cords_client_core::deployment::{SshAuthentication, SshEndpoint};
        let secret = Zeroizing::new(secret);
        let endpoint = SshEndpoint::new(&host, port, &user)?;
        let authentication = match method {
            0 => SshAuthentication::Key {
                path: PathBuf::from(file),
                passphrase: secret,
            },
            1 => SshAuthentication::Password(secret),
            2 => SshAuthentication::Agent,
            _ => anyhow::bail!("Choose an SSH authentication method"),
        };
        self.submit(Command::TestDeployment(endpoint, authentication))
    }

    pub fn confirm_deployment_host(&self, fingerprint: String) -> Result<()> {
        self.submit(Command::ConfirmDeploymentHost(fingerprint))
    }

    pub fn verify_deployment_sudo(&self, password: String) -> Result<()> {
        self.submit(Command::VerifyDeploymentSudo(Zeroizing::new(password)))
    }

    pub fn close_deployment_preflight(&self) -> Result<()> {
        self.submit(Command::CloseDeploymentPreflight)
    }

    pub fn prepare_deployment(
        &self,
        name: String,
        origin: String,
        image: String,
        native: bool,
        transport: ffi::DeploymentTransport,
    ) -> Result<()> {
        use cords_client_core::deployment::{Method, Options};
        let method = if native {
            Method::Native
        } else {
            Method::Docker
        };
        let mut options = Options::new(
            transport.backend_port,
            transport.terminating_proxy,
            &transport.names,
            &transport.organization,
        )?;
        options.set_proxy_address(transport.proxy_address, transport.upstream_name.clone());
        self.submit(Command::PrepareDeployment(
            method,
            name,
            origin,
            image,
            options,
            [
                transport.certificate_path,
                transport.key_path,
                transport.ca_path,
                transport.upstream_name,
            ],
        ))
    }

    pub fn apply_deployment(&self, confirmation: String, password: String) -> Result<()> {
        self.deployment_cancel.store(false, Ordering::Release);
        self.submit(Command::ApplyDeployment(
            confirmation,
            Zeroizing::new(password),
            self.deployment_cancel.clone(),
        ))
    }

    pub fn cancel_deployment(&self) {
        self.deployment_cancel.store(true, Ordering::Release);
    }
    pub fn resume_deployment(&self, id: String, password: String) -> Result<()> {
        self.deployment_cancel.store(false, Ordering::Release);
        self.submit(Command::ResumeDeployment(
            id,
            Zeroizing::new(password),
            self.deployment_cancel.clone(),
        ))
    }

    pub fn dismiss_deployment(&self, id: String) -> Result<()> {
        self.submit(Command::DismissDeployment(id))
    }

    pub fn save_deployment_proxy_address(&self, id: String, address: String) -> Result<()> {
        self.submit(Command::SaveDeploymentProxyAddress(id, address))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn select_server(&self, server: String) -> Result<()> {
        self.submit(Command::SelectServer(server))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn authenticate(&self) -> Result<()> {
        self.submit(Command::Authenticate)
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn claim_ownership(&self, code: String) -> Result<()> {
        self.submit(Command::Claim(Zeroizing::new(code)))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn recover_ownership(&self, code: String) -> Result<()> {
        self.submit(Command::Recover(Zeroizing::new(code)))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn designate_successor(&self, account: String) -> Result<()> {
        self.submit(Command::Designate(account))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn accept_successor(&self, hash: String) -> Result<()> {
        self.submit(Command::Accept(hash))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn remove_server(&self, server: String, local_only: bool) -> Result<()> {
        self.submit(Command::RemoveServer(server, local_only))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn archive_server(&self, server: String) -> Result<()> {
        self.submit(Command::ArchiveServer(server))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn burn_identity(&self) -> Result<()> {
        self.submit(Command::Burn)
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn retry_burns(&self) -> Result<()> {
        self.submit(Command::RetryBurns)
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn select_channel(&self, channel: String) -> Result<()> {
        self.submit(Command::SelectChannel(channel))
    }
    /// # Errors
    /// Returns a worker submission or stale-conversation error.
    pub fn newer_messages(&self, channel: String) -> Result<()> {
        self.submit(Command::NewerMessages(channel))
    }
    /// # Errors
    /// Rejects unavailable or stale worker submissions.
    pub fn older_messages(&self, channel: String) -> Result<()> {
        self.submit(Command::OlderMessages(channel))
    }
    /// # Errors
    /// Returns a worker submission or stale-conversation error.
    pub fn latest_messages(&self, channel: String) -> Result<()> {
        self.submit(Command::LatestMessages(channel))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn create_channel(&self, name: String, is_public: bool) -> Result<()> {
        self.submit(Command::CreateChannel(name, is_public))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn replace_channel(&self, channel: String, name: String, is_public: bool) -> Result<()> {
        self.submit(Command::ReplaceChannel(channel, name, is_public))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn retire_channel(&self, channel: String) -> Result<()> {
        self.submit(Command::RetireChannel(channel))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn load_recoveries(&self, after: String) -> Result<()> {
        self.submit(Command::Recoveries(after))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn recover_channel(&self, channel: String, name: String) -> Result<()> {
        self.submit(Command::RecoverChannel(channel, name))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn acknowledge_public(&self, channel: String) -> Result<()> {
        self.submit(Command::Acknowledge(channel))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn join_channel(&self, channel: String) -> Result<()> {
        self.submit(Command::Join(channel))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn publish_keys(&self) -> Result<()> {
        self.submit(Command::Publish)
    }
    /// # Errors
    /// Rejects unavailable or stale worker submissions.
    pub fn reference_message(
        &self,
        channel: String,
        text: String,
        reply: String,
        mention: String,
    ) -> Result<()> {
        self.submit(Command::Interact(
            channel,
            cords_client_core::client::interactions::Action::Post {
                text,
                reply: (!reply.is_empty()).then_some(reply),
                mention: (!mention.is_empty()).then_some(mention),
            },
        ))
    }
    /// # Errors
    /// Rejects unavailable or stale worker submissions.
    pub fn edit_message(&self, channel: String, target: String, text: String) -> Result<()> {
        self.submit(Command::Interact(
            channel,
            cords_client_core::client::interactions::Action::Edit { target, text },
        ))
    }
    /// # Errors
    /// Rejects unavailable or stale worker submissions.
    pub fn delete_message(&self, channel: String, target: String) -> Result<()> {
        self.submit(Command::Interact(
            channel,
            cords_client_core::client::interactions::Action::Delete { target },
        ))
    }
    /// # Errors
    /// Rejects unavailable or stale worker submissions.
    pub fn react(
        &self,
        channel: String,
        target: String,
        emoji: String,
        active: bool,
    ) -> Result<()> {
        self.submit(Command::Interact(
            channel,
            cords_client_core::client::interactions::Action::Reaction {
                target,
                emoji,
                active,
            },
        ))
    }
    /// # Errors
    /// Rejects unavailable or stale worker submissions.
    pub fn pin_message(&self, channel: String, target: String, active: bool) -> Result<()> {
        self.submit(Command::Interact(
            channel,
            cords_client_core::client::interactions::Action::Pin { target, active },
        ))
    }
    /// # Errors
    /// Rejects unavailable or stale worker submissions.
    pub fn find_posts(
        &self,
        token: String,
        query: String,
        author: String,
        all: bool,
        pinned: bool,
        files: bool,
    ) -> Result<()> {
        self.submit(Command::FindPosts(
            token,
            Zeroizing::new(query),
            author,
            all,
            pinned,
            files,
        ))
    }
    /// # Errors
    /// Refuses stale or unavailable worker submissions.
    pub fn search_page(&self, token: String, more: bool) -> Result<()> {
        self.submit(Command::SearchPage(token, more))
    }
    /// # Errors
    /// Refuses stale or unavailable worker submissions.
    pub fn direct_action(&self, key: String, action: String, text: String) -> Result<()> {
        use cords_client_core::client::direct::Operation;
        anyhow::ensure!(
            key.len() <= 128
                && text.len()
                    <= match action.as_str() {
                        "include" => 49152,
                        "importProof" => 524288,
                        _ => 4096,
                    },
            "Direct message exceeds size limit"
        );
        let op = match action.as_str() {
            "beginLink" => return self.submit(Command::BeginLink),
            "certify" | "offer" | "exportProof" | "importProof" | "clearLink" => {
                return self.submit(Command::LinkData(action, text));
            }
            "include" => Operation::AddDevice(Box::new(
                serde_json::from_str(&text)
                    .map_err(|_| anyhow::anyhow!("Invalid device package"))?,
            )),
            "exclude" => Operation::RemoveDevice(text),
            "refresh" => return self.submit(Command::DirectRefresh),
            "request" => return self.submit(Command::DirectRequest(key)),
            "hide" => return self.submit(Command::DirectHide),
            "read" => Operation::Read,
            "accept" => Operation::Accept,
            "favorite" => Operation::Favorite,
            "move" => Operation::Move,
            "activate" => Operation::Activate,
            "withdraw" => Operation::Withdraw,
            "amend" => Operation::Amend(if text.is_empty() {
                None
            } else {
                Some(serde_json::from_str(&text).context("Invalid draft")?)
            }),
            "interact" => Operation::Interact(
                serde_json::from_str(&text)
                    .map_err(|_| anyhow::anyhow!("Invalid direct action"))?,
            ),
            "establish" => Operation::Establish,
            "send" => Operation::Send(text),
            "draft" => Operation::Draft(text),
            "close" => Operation::Close,
            "retry" => Operation::Retry,
            "block" => Operation::Block,
            "unblock" => Operation::Unblock,
            _ => anyhow::bail!("Unknown direct action"),
        };
        self.submit(Command::Direct(key, op))
    }
    /// # Errors
    /// Refuses stale or unavailable worker submissions.
    pub fn share_activity(&self, route: String, enabled: bool) -> Result<()> {
        self.submit(Command::ShareActivity(route, enabled))
    }
    pub fn typing_input(&self, route: String, active: bool) {
        if !self.lock.pending()
            && let Ok(link) = self.environment.signals.lock()
        {
            link.input(&route, active);
        }
    }
    pub fn activity_view(
        &self,
        account: String,
        server: String,
        route: String,
    ) -> ffi::ActivityView {
        if self.lock.pending() {
            return ffi::ActivityView::default();
        }
        let Ok(link) = self.environment.signals.lock() else {
            return ffi::ActivityView::default();
        };
        let view = link.view(&account, &server, &route);
        ffi::ActivityView {
            available: view.available.into_iter().collect(),
            typing: view.typing.into_iter().collect(),
            ready: view.ready,
        }
    }
    /// # Errors
    /// Refuses an unknown action or unavailable worker.
    pub fn organize(
        &self,
        revision: u64,
        action: String,
        group: String,
        value: String,
        before: String,
    ) -> Result<()> {
        use cords_protocol::organization::{Change, Edit};
        let before = (!before.is_empty()).then_some(before);
        let change = match action.as_str() {
            "create" => Change::Create { name: value },
            "rename" => Change::Rename { group, name: value },
            "remove" => Change::Remove { group },
            "order" => Change::Order { group, before },
            "move" => Change::Move {
                route: value,
                group: (!group.is_empty()).then_some(group),
                before,
            },
            _ => anyhow::bail!("Unknown category action"),
        };
        self.submit(Command::Organize(Edit { revision, change }))
    }
    /// # Errors
    /// Requires an available account worker.
    pub fn collapse_category(&self, group: String, collapsed: bool) -> Result<()> {
        self.submit(Command::Collapse(group, collapsed))
    }
    /// # Errors
    /// Requires an available account worker.
    pub fn favorite_channel(&self, route: String, favorite: bool) -> Result<()> {
        self.submit(Command::Favorite(route, favorite))
    }
    /// # Errors
    /// Refuses stale or unavailable worker submissions.
    pub fn open_saved(&self, route: String, target: String) -> Result<()> {
        self.submit(Command::OpenSaved(route, target))
    }
    /// # Errors
    /// Refuses stale or unavailable worker submissions.
    pub fn open_hit(&self, token: String, index: u32) -> Result<()> {
        self.submit(Command::OpenHit(token, index))
    }
    /// # Errors
    /// Refuses stale or unavailable worker submissions.
    pub fn save_place(&self, channel: String, target: String) -> Result<()> {
        self.submit(Command::SavePlace(channel, target))
    }
    /// # Errors
    /// Rejects unavailable or stale worker submissions.
    pub fn mark_read(&self, channel: String, target: String) -> Result<()> {
        self.submit(Command::MarkRead(channel, target))
    }
    /// # Errors
    /// Rejects unavailable or stale worker submissions.
    pub fn jump_message(&self, channel: String, target: String) -> Result<()> {
        self.submit(Command::Jump(channel, target))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn send_message(&self, channel: String, body: String) -> Result<()> {
        self.send_with_attachments(channel, body, Vec::new())
    }
    /// # Errors
    /// Returns an error if the worker cannot accept the submission.
    pub fn send_with_attachments(
        &self,
        channel: String,
        body: String,
        objects: Vec<String>,
    ) -> Result<()> {
        self.submit(Command::Send(channel, body, objects, None))
    }

    /// Queue an edit without occupying the native command queue or blocking the composer.
    /// # Errors
    /// Rejects edits outside the current unlocked conversation or above the storage bound.
    pub fn edit_composer_draft(
        &self,
        account: String,
        server: String,
        channel: String,
        body: String,
    ) -> Result<String> {
        let body = Zeroizing::new(body);
        anyhow::ensure!(!self.lock.pending(), "Account is locking");
        anyhow::ensure!(
            self.sender
                .as_ref()
                .is_some_and(|sender| !sender.is_closed()),
            "Account worker stopped; restart Cords"
        );
        anyhow::ensure!(
            body.len() <= cords_protocol::messaging::MAX_TEXT,
            "Draft exceeds the message text limit"
        );
        let scope = self
            .scope
            .lock()
            .map_err(|_| anyhow::anyhow!("Account scope exchange failed"))?
            .clone();
        anyhow::ensure!(
            !account.is_empty()
                && !server.is_empty()
                && !channel.is_empty()
                && account == scope.account
                && server == scope.server
                && channel == scope.route,
            "Composer scope changed"
        );
        let key = (account, server, channel);
        let mut edits = self
            .draft_edits
            .lock()
            .map_err(|_| anyhow::anyhow!("Composer draft exchange failed"))?;
        anyhow::ensure!(
            edits.len() < 32 || edits.contains_key(&key),
            "Too many pending draft edits"
        );
        let revision = uuid::Uuid::now_v7().to_string();
        edits.insert(key, (revision.clone(), body));
        Ok(revision)
    }

    /// Submit the current composer version. A later edit remains a separate draft.
    /// # Errors
    /// Returns a worker submission or invalid revision error.
    pub fn send_composer_draft(
        &self,
        account: String,
        server: String,
        channel: String,
        body: String,
        objects: Vec<String>,
        revision: String,
    ) -> Result<()> {
        if !revision.is_empty() {
            let _: uuid::Uuid = revision.parse()?;
        }
        let expected = Scope {
            account,
            server,
            route: channel.clone(),
            direct_focus: String::new(),
        };
        self.submit_in_scope(
            Command::Send(
                channel,
                body,
                objects,
                (!revision.is_empty()).then_some(revision),
            ),
            expected,
        )
    }
    /// # Errors
    /// Returns an error if the worker cannot accept the selected files.
    pub fn paste_png(&self, channel: String, bytes: &[u8]) -> Result<()> {
        anyhow::ensure!(
            bytes.len() <= preview::MAX_BYTES && bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
            "Paste a PNG image up to 8 MiB"
        );
        self.submit(Command::PastePng(
            channel,
            zeroize::Zeroizing::new(bytes.to_vec()),
        ))
    }
    /// # Errors
    /// Returns a submission error if the account worker cannot accept a request.
    pub fn open_attachment(&self, channel: String, message: String, object: String) -> Result<()> {
        self.submit(Command::SaveAttachment(channel, message, object, None))
    }
    /// Consume bounded local previews only while the originating view remains active.
    /// # Errors
    /// Fails closed if the transfer exchange cannot be read.
    pub fn take_previews(&self) -> Result<Vec<ffi::FilePreview>> {
        let preview = self
            .transfers
            .preview
            .lock()
            .map_err(|_| anyhow::anyhow!("Preview exchange failed"))?
            .take();
        let scope = self
            .scope
            .lock()
            .map_err(|_| anyhow::anyhow!("Preview scope unavailable"))?;
        Ok(preview
            .into_iter()
            .filter(|item| {
                !self.lock.pending()
                    && item.account == scope.account
                    && item.server == scope.server
                    && item.route == scope.route
            })
            .collect())
    }
    /// # Errors
    /// Returns a submission error if the account worker cannot accept files.
    pub fn stage_attachments(&self, channel: String, paths: Vec<String>) -> Result<()> {
        self.submit(Command::StageAttachments(channel, paths))
    }
    /// # Errors
    /// Returns an error if the worker cannot accept the draft removal.
    pub fn remove_attachment(&self, channel: String, object: String) -> Result<()> {
        self.submit(Command::RemoveAttachment(channel, object))
    }
    /// Cancel only the upload or download represented by the presented ID.
    pub fn cancel_transfer(&self, id: u32) {
        self.transfers.cancel(id);
    }
    /// # Errors
    /// Returns an error if the worker cannot accept the operation.
    pub fn save_attachment(
        &self,
        channel: String,
        message: String,
        object: String,
        destination: String,
    ) -> Result<()> {
        self.submit(Command::SaveAttachment(
            channel,
            message,
            object,
            Some(destination),
        ))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn synchronize(&self) -> Result<()> {
        self.submit(Command::Sync)
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn load_directory(&self, after: String) -> Result<()> {
        self.submit(Command::Directory(after))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn load_server_profile(&self) -> Result<()> {
        self.submit(Command::ServerProfile)
    }
    /// # Errors
    /// Returns a scoped command submission error.
    pub fn save_server_profile(
        &self,
        name: String,
        description: String,
        background: String,
        revision: u64,
        request_id: String,
    ) -> Result<()> {
        self.submit(Command::SaveServerProfile(
            cords_protocol::server_profile::ServerProfileChange {
                request_id,
                expected_revision: revision,
                name,
                description,
                background,
            },
        ))
    }
    /// # Errors
    /// Returns a worker submission error.
    pub fn load_requests(&self) -> Result<()> {
        self.submit(Command::Requests)
    }
    /// # Errors
    /// Returns a worker submission error.
    pub fn load_request_profile(&self, device: String) -> Result<()> {
        self.submit(Command::RequestProfile(device))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn approve_request(&self, device: String) -> Result<()> {
        self.submit(Command::Approve(device))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn reject_request(&self, device: String) -> Result<()> {
        self.submit(Command::Reject(device))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn add_device(&self, channel: String, device: String) -> Result<()> {
        self.submit(Command::Add(channel, device))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn remove_device(&self, channel: String, device: String) -> Result<()> {
        self.submit(Command::Remove(channel, device))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn revoke_device(&self) -> Result<()> {
        self.submit(Command::Revoke)
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn load_roles(&self) -> Result<()> {
        self.submit(Command::Roles)
    }
    pub fn load_channel_overrides(&self, route: String) -> Result<()> {
        self.submit(Command::ChannelOverrides(route))
    }
    pub fn save_channel_override(
        &self,
        route: String,
        role: String,
        revision: i64,
        view: i32,
        read: i32,
        write: i32,
    ) -> Result<()> {
        use cords_protocol::roles::{Override, Permission, RoleChange, RoleChangeRequest};
        let mut rule = Override::default();
        for (permission, value) in [
            (Permission::ViewChannel, view),
            (Permission::ReadMessages, read),
            (Permission::SendMessages, write),
        ] {
            match value {
                0 => (),
                1 => {
                    rule.allow.insert(permission);
                }
                2 => {
                    rule.deny.insert(permission);
                }
                _ => anyhow::bail!("Invalid permission override"),
            }
        }
        self.submit(Command::SaveChannelOverride(RoleChangeRequest {
            expected_revision: revision,
            request_id: uuid::Uuid::now_v7().to_string(),
            change: RoleChange::SetChannelOverride {
                channel_id: route,
                role_id: role,
                rule,
            },
        }))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn load_account_roles(&self, account: String) -> Result<()> {
        self.submit(Command::AccountRoles(account))
    }
    /// # Errors
    /// Returns a worker submission or signed page validation error.
    pub fn load_role_members(&self, role: String, assigned: bool, after: String) -> Result<()> {
        self.submit(Command::RoleMembers(role, assigned, after))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn put_role(&self, role: ffi::RoleRow, revision: u64, request_id: String) -> Result<()> {
        let permissions = role
            .permissions
            .iter()
            .map(|name| serde_json::from_value(serde_json::Value::String(name.clone())))
            .collect::<std::result::Result<_, _>>()?;
        self.submit(Command::RoleChange(
            cords_protocol::roles::RoleChangeRequest {
                expected_revision: revision.try_into()?,
                request_id,
                change: cords_protocol::roles::RoleChange::PutRole {
                    role: cords_protocol::roles::Role {
                        id: role.id,
                        name: role.name,
                        color: role.color,
                        description: role.description,
                        priority: role.priority,
                        permissions,
                        mentionable: role.mentionable,
                    },
                },
            },
        ))
    }
    /// # Errors
    /// Returns worker submission, bounds or revision conversion errors.
    pub fn reorder_roles(
        &self,
        positions: Vec<ffi::RolePositionRow>,
        revision: u64,
        request_id: String,
    ) -> Result<()> {
        anyhow::ensure!(
            positions.len() <= cords_protocol::roles::MAX_ROLES,
            "too many role positions"
        );
        self.submit(Command::RoleChange(
            cords_protocol::roles::RoleChangeRequest {
                expected_revision: revision.try_into()?,
                request_id,
                change: cords_protocol::roles::RoleChange::ReorderRoles {
                    positions: positions
                        .into_iter()
                        .map(|row| cords_protocol::roles::RolePosition {
                            role_id: row.id,
                            priority: row.priority,
                        })
                        .collect(),
                },
            },
        ))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn delete_role(&self, role: String, revision: u64, request_id: String) -> Result<()> {
        self.submit(Command::RoleChange(
            cords_protocol::roles::RoleChangeRequest {
                expected_revision: revision.try_into()?,
                request_id,
                change: cords_protocol::roles::RoleChange::DeleteRole { role_id: role },
            },
        ))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn assign_role(
        &self,
        account: String,
        role: String,
        remove: bool,
        revision: u64,
        request_id: String,
    ) -> Result<()> {
        use cords_protocol::roles::RoleChange;
        self.submit(Command::RoleChange(
            cords_protocol::roles::RoleChangeRequest {
                expected_revision: revision.try_into()?,
                request_id,
                change: if remove {
                    RoleChange::RevokeRole {
                        account_id: account,
                        role_id: role,
                    }
                } else {
                    RoleChange::AssignRole {
                        account_id: account,
                        role_id: role,
                    }
                },
            },
        ))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn load_audit(&self, after: u64) -> Result<()> {
        self.submit(Command::Audit(after))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn load_profile(&self, account: String) -> Result<()> {
        self.submit(Command::Profile(account))
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn save_profile_name(&self, name: String, heads: Vec<String>) -> Result<()> {
        self.submit(Command::ProfileName(name, heads))
    }
    /// Stage a bounded local image without publication.
    /// # Errors
    /// Reports a locked runtime or full command queue.
    pub fn prepare_avatar(&self, path: String) -> Result<()> {
        self.submit(Command::PrepareAvatar(path))
    }
    /// # Errors
    /// Returns a scoped command submission error.
    pub fn prepare_server_icon(&self, path: String) -> Result<()> {
        self.submit(Command::PrepareServerIcon(path))
    }
    /// # Errors
    /// Returns a scoped command submission error.
    pub fn save_server_icon(
        &self,
        id: String,
        x: f64,
        y: f64,
        zoom: f64,
        shape: String,
    ) -> Result<()> {
        self.submit(Command::SaveServerIcon(id, x, y, zoom, shape))
    }
    /// # Errors
    /// Returns a scoped command submission error.
    pub fn cancel_server_icon(&self) -> Result<()> {
        self.submit(Command::CancelServerIcon)
    }
    /// # Errors
    /// Returns a scoped command submission error.
    pub fn remove_server_icon(&self, revision: u64, request_id: String) -> Result<()> {
        self.submit(Command::RemoveServerIcon(revision, request_id))
    }
    /// Sign and save a reviewed crop of the active account's staged image.
    /// # Errors
    /// Reports a locked runtime or full command queue.
    pub fn save_avatar(&self, id: String, x: f64, y: f64, zoom: f64, shape: String) -> Result<()> {
        self.submit(Command::SaveAvatar(id, x, y, zoom, shape))
    }
    /// Discard transient staged image data.
    /// # Errors
    /// Reports a locked runtime or full command queue.
    pub fn remove_avatar(&self, heads: Vec<String>) -> Result<()> {
        self.submit(Command::RemoveAvatar(heads))
    }
    /// # Errors
    /// Returns a worker submission error.
    pub fn cancel_avatar(&self) -> Result<()> {
        self.submit(Command::CancelAvatar)
    }
    /// # Errors
    /// Returns a worker submission or input validation error.
    pub fn save_preferences(&self, preferences: ffi::Preferences) -> Result<()> {
        self.submit(Command::Preferences(preferences))
    }
}
impl Drop for Desktop {
    fn drop(&mut self) {
        // Closing input wakes the worker. Do not abort a vault write or detach it.
        self.stopping.store(true, Ordering::Release);
        self.lock.request(false);
        self.sender.take();
        if let Some(worker) = self.worker.take()
            && worker.join().is_err()
        {
            eprintln!("Cords account worker failed during shutdown");
        }
    }
}

impl std::fmt::Debug for ffi::SearchHit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SearchHit [private]")
    }
}

impl std::fmt::Debug for ffi::DirectThread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Direct thread [private]")
    }
}

impl std::fmt::Debug for ffi::DirectFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Direct file [private]")
    }
}
impl std::fmt::Debug for ffi::DirectPost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Direct post [private]")
    }
}
