//! Native client orchestration shared by the CLI and desktop frontends.
pub mod activity;
mod attachment_transfer;
pub mod direct;
pub use attachment_transfer::PreparedAttachmentDownload;
mod composer_drafts;
pub mod interactions;
pub mod organization;
pub mod search;
pub(crate) mod server_tls;
pub mod signals;
use anyhow::{Context as _, Result, bail, ensure};
use cords_crypto::{
    conversation::{ConversationCrypto, Processed},
    protection,
};
use cords_identity::{Identity, validate_contact, validate_transition};
use cords_protocol::{
    ServerOrigin, SignedServerMetadataV1,
    messaging::{
        Challenge, ChallengeRequest, Channel, ChannelBind, ChannelCreate, ChannelReplace,
        ChannelSuccession, CommitUpload, ConfidentialityMode, Contact, DepartureProof,
        DepartureReceipt, DepartureRequest, DeviceAuthorization, EventUpload, GroupBinding,
        IdentityBurn, KeyPackageUpload, MAX_TEXT, MembershipRequest, Message, OwnershipClaim,
        OwnershipProof, OwnershipRecoveryClaim, OwnershipRecoveryProof, OwnershipState,
        PolicyRemoval, PublicMessage, RevocationRequest, RosterAction, RosterOperation,
        RosterRequest, RouteEvent, ServerDeparture, Session, SessionRequest, Signed,
        SuccessorAcceptance, SuccessorDesignation, SuccessorRequest, WS_PROTOCOL, canonical,
        decode, encode, hash,
    },
};
use cords_storage::SqliteStore;
use futures_util::{SinkExt as _, StreamExt as _};
use rustls::pki_types::pem::PemObject as _;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sqlx::Row as _;
use std::{
    collections::BTreeMap,
    fs::{File, OpenOptions},
    path::Path,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio_tungstenite::{
    Connector, connect_async_tls_with_config,
    tungstenite::{Message as SocketMessage, client::IntoClientRequest as _},
};
use zeroize::Zeroize as _;
use zeroize::Zeroizing;

/// Identity information received over validated HTTPS before requesting admission.
#[derive(Clone, Debug)]
pub struct JoinIdentity {
    pub origin: String,
    pub server_name: String,
    pub server_id: String,
    pub ownership: String,
    pub description: Option<String>,
    pub owner_account_id: Option<String>,
    pub tls_public_key: String,
    pub certificate_trust: &'static str,
    imported_pem: Option<Vec<u8>>,
}

const DISCOVERY_NETWORK_ERROR: &str = "Could not reach the server over verified HTTPS";

/// Explain socket failures without hiding outer access, verification or recovery errors.
#[must_use]
pub fn sync_failure(error: &anyhow::Error) -> String {
    use std::io::ErrorKind;
    // Inspect only the outer error. Traversing the whole chain for a
    // connection failure would also match failed certificate recovery.
    let direct = error
        .chain()
        .next()
        .and_then(|cause| cause.downcast_ref::<reqwest::Error>())
        .is_some_and(reqwest::Error::is_connect);
    if (direct || error.to_string() == DISCOVERY_NETWORK_ERROR)
        && let Some(cause) = error.root_cause().downcast_ref::<std::io::Error>()
    {
        match cause.kind() {
            ErrorKind::NetworkUnreachable | ErrorKind::HostUnreachable => {
                return "Server unreachable. Check your network and reconnect.".into();
            }
            ErrorKind::ConnectionRefused => {
                return "Connection refused. Check that the server is running.".into();
            }
            _ => {}
        }
    }
    format!("{error:#}")
}

fn transport_connect_error(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause
            .downcast_ref::<reqwest::Error>()
            .is_some_and(reqwest::Error::is_connect)
    })
}

#[derive(Default, Serialize, Deserialize)]
struct Durable {
    #[serde(default)]
    direct: direct::Mailbox,
    #[serde(default)]
    navigation: BTreeMap<String, organization::Navigation>,
    #[serde(default)]
    deployment_recovery: BTreeMap<String, crate::deployment::Recovery>,
    #[serde(default)]
    deployment_enrollments: std::collections::BTreeSet<String>,
    #[serde(default)]
    tls_rotation_pins: BTreeMap<String, TlsRotationPin>,
    #[serde(default)]
    deployment_ssh_hosts: BTreeMap<String, String>,
    #[serde(default)]
    server_trust_pem: BTreeMap<String, Vec<u8>>,
    #[serde(default)]
    server_profiles: BTreeMap<String, cords_protocol::server_profile::ServerProfile>,
    #[serde(default)]
    server_names: BTreeMap<String, String>,
    #[serde(default)]
    server_features: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    role_revisions: BTreeMap<String, u64>,
    #[serde(default)]
    role_enforced: std::collections::BTreeSet<String>,
    #[serde(default)]
    role_actions: BTreeMap<String, cords_protocol::roles::EffectiveActions>,

    #[serde(default)]
    account_profiles: BTreeMap<String, cords_protocol::profiles::ProfileGraph>,
    #[serde(default)]
    member_profiles: BTreeMap<String, Contact>,
    #[serde(default)]
    profile_refresh: BTreeMap<String, u64>,
    #[serde(default)]
    ui_preferences: serde_json::Value,
    #[serde(default)]
    revoked: bool,
    identity: String,
    crypto: String,
    origin: String,
    server_id: String,
    server_key: String,
    #[serde(default)]
    ownership_state: String,
    #[serde(default)]
    ownership_generation: u64,
    #[serde(default)]
    admission_state: String,
    #[serde(default)]
    join_policy: Vec<String>,
    session: Option<Session>,
    cursors: BTreeMap<String, u64>,
    contacts: BTreeMap<String, Signed<DeviceAuthorization>>,
    pending: Option<Pending>,
    own_events: BTreeMap<String, String>,
    last_upload: Option<EventUpload>,
    #[serde(default)]
    reserved_roster: Option<(String, RosterOperation)>,
    #[serde(default)]
    servers: BTreeMap<String, ServerSnapshot>,
    #[serde(default)]
    archived_servers: BTreeMap<String, ArchivedServer>,
    #[serde(default)]
    pending_burns: BTreeMap<String, PendingBurn>,
    #[serde(default)]
    pending_departures: BTreeMap<String, DepartureRequest<ServerDeparture>>,
    #[serde(default)]
    burned: bool,
    #[serde(default)]
    channel_identities: BTreeMap<String, LocalChannel>,
    #[serde(default)]
    outgoing: BTreeMap<String, OutgoingState>,
    #[serde(default)]
    timelines: BTreeMap<String, interactions::Timeline>,
    #[serde(default)]
    reading: BTreeMap<String, activity::Position>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct TlsRotationPin {
    key: String,
    sequence: u64,
}
#[path = "client_profiles.rs"]
mod profiles;
#[path = "client_server_profile.rs"]
mod server_profile;
#[derive(Clone, Serialize, Deserialize)]
struct LocalChannel {
    channel: Channel,
    acknowledged: bool,
    #[serde(default)]
    archived: bool,
    // Retain signed identity/history after access loss, but remove navigation.
    // Old vaults refresh their authoritative list before exposing old entries.
    #[serde(default)]
    listed: bool,
}
#[derive(Clone, Serialize, Deserialize)]
struct ServerSnapshot {
    origin: String,
    server_id: String,
    server_key: String,
    ownership_state: String,
    #[serde(default)]
    ownership_generation: u64,
    #[serde(default)]
    admission_state: String,
    join_policy: Vec<String>,
    session: Option<Session>,
    cursors: BTreeMap<String, u64>,
    contacts: BTreeMap<String, Signed<DeviceAuthorization>>,
    pending: Option<Pending>,
    own_events: BTreeMap<String, String>,
    last_upload: Option<EventUpload>,
    reserved_roster: Option<(String, RosterOperation)>,
    crypto: String,
}
impl Durable {
    fn activate_server(&mut self, server: ServerSnapshot) {
        self.origin = server.origin;
        self.server_id = server.server_id;
        self.server_key = server.server_key;
        self.ownership_state = server.ownership_state;
        self.ownership_generation = server.ownership_generation;
        self.admission_state = server.admission_state;
        self.join_policy = server.join_policy;
        self.session = server.session;
        self.cursors = server.cursors;
        self.contacts = server.contacts;
        self.pending = server.pending;
        self.own_events = server.own_events;
        self.last_upload = server.last_upload;
        self.reserved_roster = server.reserved_roster;
        self.crypto = server.crypto;
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ArchivedServer {
    pub origin: String,
    pub server_id: String,
    pub archived_at: u64,
    pub remote_drop_confirmed: bool,
}
#[derive(Clone, Serialize, Deserialize)]
struct PendingBurn {
    origin: String,
    server_key: String,
    record: Signed<cords_protocol::messaging::IdentityBurn>,
    idempotency_key: String,
    #[serde(default)]
    attempts: u32,
    #[serde(default)]
    next_retry_at: u64,
    #[serde(default)]
    last_error: Option<String>,
}
#[derive(Clone, Debug, Serialize)]
pub struct ServerListing {
    pub name: String,
    pub admission_state: String,
    pub origin: String,
    pub server_id: String,
    pub ownership_state: String,
    pub active: bool,
    pub archived: bool,
    pub remote_drop_confirmed: bool,
}
#[derive(Clone, Debug, Serialize)]
pub struct DepartureOutcome {
    pub remote_confirmed: bool,
    pub warning: Option<String>,
}
#[derive(Clone, Debug, Serialize)]
pub struct BurnOutcome {
    pub confirmed: usize,
    pub pending: Vec<String>,
}
impl Drop for Durable {
    fn drop(&mut self) {
        self.identity.zeroize();
        self.crypto.zeroize();
        if let Some(session) = self.session.as_mut() {
            session.token.zeroize();
        }
        for server in self.servers.values_mut() {
            server.crypto.zeroize();
            if let Some(session) = server.session.as_mut() {
                session.token.zeroize();
            }
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
struct Pending {
    path: String,
    body: serde_json::Value,
    kind: String,
    route: String,
}

pub struct Client {
    store: SqliteStore,
    key: Zeroizing<[u8; 32]>,
    installation: String,
    durable: Durable,
    identity: Identity,
    crypto: ConversationCrypto,
    http: reqwest::Client,
    tls: Arc<rustls::ClientConfig>,
    origin_transports: BTreeMap<String, server_tls::Transport>,
    // Background synchronization persists server progress while retaining the
    // user's foreground selection, including if the process exits mid-sync.
    background_foreground: Option<Box<ServerSnapshot>>,
    _lock: File,
}
impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("installation", &self.installation)
            .finish_non_exhaustive()
    }
}
#[derive(Debug, Serialize)]
pub struct Status {
    pub account_id: String,
    pub device_id: String,
    pub server_id: String,
    pub origin: String,
    pub ownership_state: String,
    pub ownership_generation: u64,
    pub burned: bool,
    pub admission_state: String,
    pub join_policy: Vec<String>,
    pub cursors: BTreeMap<String, u64>,
}
#[derive(Debug, Serialize)]
pub struct SyncResult {
    pub fetched: usize,
    /// Routes fetched successfully through the end of currently available history,
    /// including routes with no application messages. Local archives are excluded.
    pub loaded_routes: Vec<String>,
    pub messages: Vec<Message>,
    /// Verified route for each message, in the same order. This is local
    /// delivery metadata; it does not alter the wire event or encrypted body.
    pub message_routes: Vec<String>,
}
#[derive(Debug)]
pub struct HistoryWindow {
    pub decorations: BTreeMap<String, interactions::Decorations>,
    pub messages: Vec<Message>,
    pub outgoing: BTreeMap<String, OutgoingState>,
    pub has_older: bool,
    pub has_newer: bool,
}
/// Local transmission state. Acceptance describes only the relay's acknowledgement.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum OutgoingState {
    Pending,
    Accepted,
    Rejected,
    Uncertain,
}
#[derive(Debug)]
pub enum Notification {
    Advanced,
    Disconnected,
}

#[derive(Debug, thiserror::Error)]
#[error("{code}: HTTP {status}")]
pub struct ApiFailure {
    pub code: &'static str,
    pub status: reqwest::StatusCode,
}

fn now() -> Result<u64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())
}
fn id() -> String {
    uuid::Uuid::now_v7().to_string()
}

// Explicit integration-test build only. Exit without unwinding at a durable boundary.
fn crash_boundary(stage: &str, operation: &str) {
    #[cfg(feature = "fault-injection")]
    if std::env::var("CORDS_TEST_CRASH_AT")
        .is_ok_and(|value| value == format!("{stage}.{operation}"))
    {
        std::process::exit(73);
    }
    #[cfg(not(feature = "fault-injection"))]
    let _ = (stage, operation);
}

#[derive(Deserialize)]
struct Welcome {
    sequence: u64,
    welcome: String,
}
impl Client {
    /// Create a new password-protected vault. Desktop callers must use this instead of relying on
    /// the compatibility initialization behavior in [`Self::open`].
    /// # Errors
    /// Returns an error for an existing vault, an invalid password, or failed durable storage.
    pub async fn create(
        directory: &Path,
        migrations: &Path,
        passphrase: &[u8],
        ca: Option<&Path>,
    ) -> Result<Self> {
        Self::create_with_password_policy(directory, migrations, passphrase, ca, false).await
    }

    /// Create a vault with an explicit local password-strength override.
    /// The override permits even an empty password; encryption and authentication are unchanged.
    /// # Errors
    /// Returns an error for an existing vault, a policy rejection, or failed durable storage.
    pub async fn create_with_password_policy(
        directory: &Path,
        migrations: &Path,
        passphrase: &[u8],
        ca: Option<&Path>,
        ignore_weak: bool,
    ) -> Result<Self> {
        ensure!(
            ignore_weak || std::str::from_utf8(passphrase)?.chars().count() >= 12,
            "use a password of at least 12 characters"
        );
        ensure!(
            !directory.join("client.db").exists(),
            "account vault already exists"
        );
        Self::open_with_password_policy(
            directory,
            migrations,
            Some(passphrase),
            ca,
            ignore_weak,
            None,
        )
        .await
    }

    /// Open an existing vault without creating identity material.
    /// # Errors
    /// Returns an error when the vault does not exist or cannot be authenticated.
    pub async fn open_existing(
        directory: &Path,
        migrations: &Path,
        passphrase: &[u8],
        ca: Option<&Path>,
    ) -> Result<Self> {
        ensure!(
            directory.join("client.db").is_file(),
            "account vault is missing"
        );
        Self::open(directory, migrations, Some(passphrase), ca).await
    }

    /// Replace legacy storage-key protection with a mandatory account password without changing
    /// the storage key, account root, device key, or MLS state.
    /// # Errors
    /// Returns an error if the new password is invalid or the rewrap transaction fails.
    pub async fn rewrap_password(&mut self, passphrase: &[u8]) -> Result<()> {
        self.rewrap_password_with_policy(passphrase, false).await
    }

    /// Rewrap legacy storage using the explicitly selected local password policy.
    /// # Errors
    /// Returns policy, key derivation, encryption or durable storage failures.
    pub async fn rewrap_password_with_policy(
        &mut self,
        passphrase: &[u8],
        ignore_weak: bool,
    ) -> Result<()> {
        ensure!(
            ignore_weak || std::str::from_utf8(passphrase)?.chars().count() >= 12,
            "use a password of at least 12 characters"
        );
        let salt = protection::random_key();
        let wrapping = protection::derive_wrapping_key(passphrase, salt.as_ref())?;
        let wrapped = protection::seal(
            &wrapping,
            format!("{}/master/v1", self.installation).as_bytes(),
            self.key.as_ref(),
        )?;
        sqlx::query(
            "UPDATE installation SET protection='passphrase',salt=?1,wrapped_key=?2 WHERE singleton=1",
        )
        .bind(salt.as_ref())
        .bind(wrapped)
        .execute(self.store.pool())
        .await?;
        Ok(())
    }

    /// Authenticate the current password and atomically rewrap the same vault key.
    /// This changes neither identity nor conversation state. Older backups keep their wrapper.
    /// # Errors
    /// Returns an error for a wrong current password, invalid new password, stale wrapper or
    /// failed storage write. A failed operation leaves the previous password usable.
    pub async fn change_password(&mut self, current: &[u8], new: &[u8]) -> Result<()> {
        self.change_password_with_policy(current, new, false).await
    }

    /// Authenticate the current password and rewrap with an explicit strength override.
    /// This override never skips current-password verification or stale-wrapper checks.
    /// # Errors
    /// Returns authentication, policy, concurrency or storage errors without changing the wrapper.
    pub async fn change_password_with_policy(
        &mut self,
        current: &[u8],
        new: &[u8],
        ignore_weak: bool,
    ) -> Result<()> {
        use subtle::ConstantTimeEq as _;
        ensure!(
            ignore_weak || std::str::from_utf8(new)?.chars().count() >= 12,
            "use a password of at least 12 characters"
        );
        let row = sqlx::query(
            "SELECT id,protection,salt,wrapped_key FROM installation WHERE singleton=1",
        )
        .fetch_one(self.store.pool())
        .await?;
        ensure!(
            row.try_get::<String, _>("id")? == self.installation,
            "vault identity changed"
        );
        ensure!(
            row.try_get::<String, _>("protection")? == "passphrase",
            "migrate OS-protected storage before changing its password"
        );
        let previous_salt: Vec<u8> = row.try_get("salt")?;
        let previous_wrapped: Vec<u8> = row.try_get("wrapped_key")?;
        let wrapping = protection::derive_wrapping_key(current, &previous_salt)?;
        let context = format!("{}/master/v1", self.installation);
        let unlocked = protection::open(&wrapping, context.as_bytes(), &previous_wrapped)
            .context("current password was not accepted")?;
        ensure!(
            bool::from(unlocked.as_slice().ct_eq(self.key.as_ref())),
            "vault key changed; lock and unlock this account again"
        );
        let salt = protection::random_key();
        let wrapping = protection::derive_wrapping_key(new, salt.as_ref())?;
        let wrapped = protection::seal(&wrapping, context.as_bytes(), self.key.as_ref())?;
        let result = sqlx::query("UPDATE installation SET salt=?1,wrapped_key=?2 WHERE singleton=1 AND id=?3 AND protection='passphrase' AND salt=?4 AND wrapped_key=?5")
            .bind(salt.as_ref()).bind(wrapped).bind(&self.installation)
            .bind(previous_salt).bind(previous_wrapped).execute(self.store.pool()).await?;
        ensure!(
            result.rows_affected() == 1,
            "password protection changed concurrently; retry with the current password"
        );
        Ok(())
    }

    /// Clear the current server bearer session while preserving the encrypted local vault.
    /// # Errors
    /// Returns an error when the cleared state cannot be persisted.
    pub async fn sign_out(&mut self) -> Result<()> {
        if let Some(mut session) = self.durable.session.take() {
            session.token.zeroize();
        }
        self.persist(&[], &[]).await
    }

    /// Close `SQLite` before a vault directory is moved or removed.
    pub async fn shutdown(self) {
        self.store.pool().close().await;
    }

    /// Local presentation preferences, protected by the installation storage key.
    #[must_use]
    pub fn ui_preferences(&self) -> serde_json::Value {
        self.durable.ui_preferences.clone()
    }

    /// Public identity and session metadata; never includes bearer tokens or secrets.
    #[must_use]
    pub fn identity_view(&self) -> serde_json::Value {
        serde_json::json!({
            "authorization": self.identity.authorization.value,
            "revoked": self.durable.revoked,
            "membership": self.durable.session.as_ref().map(|s| &s.membership.value),
            "session_expires_at": self.durable.session.as_ref().map(|s| s.expires_at),
            "burn_deliveries": self.durable.pending_burns.values().map(|notice| serde_json::json!({
                "origin": notice.origin, "last_error": notice.last_error, "next_retry_at": notice.next_retry_at
            })).collect::<Vec<_>>(),
        })
    }

    fn self_contact(&self) -> Result<Contact> {
        let preferences = &self.durable.ui_preferences;
        let nickname = preferences
            .get("displayName")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("You")
            .to_owned();
        // URL profile pictures were removed. Private PNG previews must never be
        // published as a substitute for the pending canonical lossless JXL path.
        let avatar = None;
        let mut contact = self.identity.contact(&self.crypto.public_key())?;
        contact.user_card = Some(self.identity.sign_device(
            cords_protocol::messaging::UserCard {
                version: 1,
                account_id: self.identity.authorization.value.account_id.clone(),
                device_id: self.identity.authorization.value.device_id.clone(),
                nickname,
                avatar,
                issued_at: now()?,
            },
        )?);
        validate_contact(&contact, now()?).context("self-declared user card is invalid")?;
        Ok(contact)
    }

    /// # Errors
    /// Rejects oversized preferences and failed durable writes. Reload after failure.
    pub async fn save_ui_preferences(&mut self, value: serde_json::Value) -> Result<()> {
        ensure!(value.is_object(), "preferences must be an object");
        ensure!(
            serde_json::to_vec(&value)?.len() <= 2_000_000,
            "preferences exceed storage limit"
        );
        let profile_changed = self.durable.ui_preferences.get("displayName")
            != value.get("displayName")
            || self.durable.ui_preferences.get("avatar") != value.get("avatar");
        self.durable.ui_preferences = value;
        if profile_changed {
            // Renew device proof with the new signed card on next synchronization.
            // Saving local preferences remains available while a server is offline.
            self.durable.session = None;
            for server in self.durable.servers.values_mut() {
                server.session = None;
            }
        }
        self.persist(&[], &[]).await
    }

    /// # Errors
    /// Returns an error on invalid trust or protocol state, unavailable transport, or failed authenticated storage. Reload durable state after a failed operation.
    pub async fn open(
        directory: &Path,
        migrations: &Path,
        passphrase: Option<&[u8]>,
        ca: Option<&Path>,
    ) -> Result<Self> {
        Self::open_with_password_policy(directory, migrations, passphrase, ca, false, None).await
    }

    pub(crate) async fn open_with_password_policy(
        directory: &Path,
        migrations: &Path,
        passphrase: Option<&[u8]>,
        ca: Option<&Path>,
        ignore_weak: bool,
        linked: Option<Identity>,
    ) -> Result<Self> {
        std::fs::create_dir_all(directory)?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(directory.join("installation.lock"))?;
        fs2::FileExt::try_lock_exclusive(&lock)
            .context("installation is already open in another process")?;
        let database = directory.join("client.db");
        ensure!(
            linked.is_none() || !database.exists(),
            "Linked device needs a fresh vault"
        );
        let store =
            SqliteStore::connect(&format!("sqlite://{}?mode=rwc", database.to_string_lossy()))
                .await?;
        store.migrate(migrations).await?;
        let (installation, key) =
            Self::unlock_storage(&store, passphrase, ignore_weak, linked).await?;
        let encrypted: Option<Vec<u8>> =
            sqlx::query_scalar("SELECT sealed FROM client_state WHERE singleton=1")
                .fetch_optional(store.pool())
                .await?;
        let (durable, identity, crypto) = if let Some(bytes) = encrypted {
            let plain =
                protection::open(&key, format!("{installation}/state/v1").as_bytes(), &bytes)?;
            let durable: Durable = serde_json::from_slice(&plain)?;
            let requires_direct: bool =
                sqlx::query_scalar("SELECT direct_reader FROM client_state WHERE singleton=1")
                    .fetch_one(store.pool())
                    .await?;
            ensure!(
                (!requires_direct || !durable.direct.threads.is_empty())
                    && durable.direct.providers_intact(),
                "Direct-message state missing. Restore the matching vault before continuing."
            );
            let identity =
                Identity::import_secret(&Zeroizing::new(decode(&durable.identity)?), now()?)?;
            let crypto = ConversationCrypto::restore(&Zeroizing::new(decode(&durable.crypto)?))?;
            (durable, identity, crypto)
        } else {
            bail!(
                "installation metadata exists but identity state is missing; restore matching client state"
            )
        };
        let (http, tls) = Self::transport(ca)?;
        let origin_transports = durable
            .server_trust_pem
            .iter()
            .map(|(origin, pem)| Ok((origin.clone(), server_tls::Transport::from_pem(pem)?)))
            .collect::<Result<_>>()?;
        let mut client = Self {
            store,
            key,
            installation,
            durable,
            identity,
            crypto,
            http,
            tls,
            origin_transports,
            background_foreground: None,
            _lock: lock,
        };
        client.migrate_legacy_cache().await?;
        client.reclaim_rejected_attachment_stages().await?;
        client.persist(&[], &[]).await?;
        Ok(client)
    }
    async fn unlock_storage(
        store: &SqliteStore,
        passphrase: Option<&[u8]>,
        ignore_weak: bool,
        linked: Option<Identity>,
    ) -> Result<(String, Zeroizing<[u8; 32]>)> {
        let row = sqlx::query(
            "SELECT id,protection,salt,wrapped_key FROM installation WHERE singleton=1",
        )
        .fetch_optional(store.pool())
        .await?;
        let result = if let Some(row) = row {
            let installation: String = row.try_get("id")?;
            let key = match row.try_get::<String, _>("protection")?.as_str() {
                "passphrase" => {
                    let pass = passphrase.context("this installation requires a passphrase")?;
                    let wrapping =
                        protection::derive_wrapping_key(pass, &row.try_get::<Vec<u8>, _>("salt")?)?;
                    let bytes = protection::open(
                        &wrapping,
                        format!("{installation}/master/v1").as_bytes(),
                        &row.try_get::<Vec<u8>, _>("wrapped_key")?,
                    )?;
                    Zeroizing::new(bytes.as_slice().try_into().context("invalid master key")?)
                }
                "os" => {
                    let bytes =
                        Zeroizing::new(keyring::Entry::new("Cords", &installation)?.get_secret()?);
                    Zeroizing::new(
                        bytes
                            .as_slice()
                            .try_into()
                            .context("invalid OS master key")?,
                    )
                }
                _ => bail!("unsupported installation protection"),
            };
            (installation, key)
        } else {
            let installation = id();
            let key = protection::random_key();
            let salt = protection::random_key();
            let (mode, wrapped) = if let Some(pass) = passphrase {
                ensure!(
                    ignore_weak || pass.len() >= 12,
                    "use a passphrase of at least 12 bytes"
                );
                let wrapping = protection::derive_wrapping_key(pass, salt.as_ref())?;
                (
                    "passphrase",
                    protection::seal(
                        &wrapping,
                        format!("{installation}/master/v1").as_bytes(),
                        key.as_ref(),
                    )?,
                )
            } else {
                keyring::Entry::new("Cords", &installation)
                    .context("OS credential store unavailable; supply an explicit passphrase")?
                    .set_secret(key.as_ref())?;
                ("os", Vec::new())
            };
            let identity = match linked {
                Some(device) => device,
                None => Identity::generate(now()?)?,
            };
            let crypto = ConversationCrypto::new(identity.authorization.value.device_id.clone())?;
            let mut durable = Durable::default();
            durable.identity = encode(identity.export_secret()?.as_slice());
            durable.crypto = encode(crypto.snapshot()?.as_slice());
            let sealed = protection::seal(
                &key,
                format!("{installation}/state/v1").as_bytes(),
                &Zeroizing::new(serde_json::to_vec(&durable)?),
            )?;
            let mut tx = store.pool().begin().await?;
            sqlx::query("INSERT INTO installation(singleton,id,protection,salt,wrapped_key) VALUES(1,?1,?2,?3,?4)").bind(&installation).bind(mode).bind(salt.as_ref()).bind(wrapped).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO client_state(singleton,sealed) VALUES(1,?1)")
                .bind(sealed)
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            (installation, key)
        };
        Ok(result)
    }
    fn http_builder() -> reqwest::ClientBuilder {
        reqwest::Client::builder()
            .default_headers(reqwest::header::HeaderMap::from_iter([(
                reqwest::header::HeaderName::from_static(
                    cords_protocol::attachments::ATTACHMENT_FEATURE_HEADER,
                ),
                reqwest::header::HeaderValue::from_static(
                    cords_protocol::attachments::ATTACHMENT_FORMAT_HEADER_V1,
                ),
            )]))
            .timeout(Duration::from_secs(15))
            .https_only(true)
            .tls_info(true)
            .redirect(reqwest::redirect::Policy::none())
    }

    fn http_for(&self, origin: &str) -> &reqwest::Client {
        self.origin_transports
            .get(origin)
            .map_or(&self.http, |transport| &transport.http)
    }

    fn active_http(&self) -> &reqwest::Client {
        self.http_for(&self.durable.origin)
    }

    fn tls_for(&self, origin: &str) -> Arc<rustls::ClientConfig> {
        self.origin_transports
            .get(origin)
            .map_or_else(|| self.tls.clone(), |transport| transport.tls.clone())
    }

    /// Installed deployments with outstanding verification or enrollment.
    pub fn deployment_recovery(&self) -> impl Iterator<Item = &crate::deployment::Recovery> {
        self.durable.deployment_recovery.values().rev()
    }

    pub(crate) async fn save_deployment_recovery(
        &mut self,
        record: crate::deployment::Recovery,
    ) -> Result<()> {
        let id = record.id.clone();
        let previous = self.durable.deployment_recovery.insert(id.clone(), record);
        if let Err(error) = self.persist(&[], &[]).await {
            self.durable.deployment_recovery.remove(&id);
            if let Some(previous) = previous {
                self.durable.deployment_recovery.insert(id, previous);
            }
            return Err(error);
        }
        Ok(())
    }

    /// Forget the local record without contacting or modifying the server.
    ///
    /// # Errors
    /// Returns an error if the vault update fails.
    pub async fn dismiss_deployment_recovery(&mut self, id: &str) -> Result<()> {
        if let Some(previous) = self.durable.deployment_recovery.remove(id)
            && let Err(error) = self.persist(&[], &[]).await
        {
            self.durable
                .deployment_recovery
                .insert(id.to_owned(), previous);
            return Err(error);
        }
        Ok(())
    }

    /// Retain an address for the local Nginx example.
    ///
    /// # Errors
    /// Returns an error if the record is missing, the address is too long, or
    /// the vault cannot be updated.
    pub async fn save_deployment_proxy_address(&mut self, id: &str, address: String) -> Result<()> {
        ensure!(
            address.len() <= 253 && !address.contains(char::is_control),
            "Enter a valid backend address"
        );
        let mut record = self
            .durable
            .deployment_recovery
            .get(id)
            .context("The saved deployment could not be found")?
            .clone();
        record.proxy_address = address;
        self.save_deployment_recovery(record).await
    }

    pub(crate) async fn inspect_deployment_endpoint(
        &self,
        url: &str,
        pem: Option<Vec<u8>>,
    ) -> Result<JoinIdentity> {
        let origin = ServerOrigin::parse(url)?;
        let imported = pem
            .as_deref()
            .map(server_tls::Transport::from_pem)
            .transpose()?;
        let http = imported.as_ref().map_or_else(
            || self.http_for(origin.as_str()),
            |transport| &transport.http,
        );
        let response = http
            .get(origin.join("/health/ready")?)
            .send()
            .await
            .context("The client-facing HTTPS endpoint is unreachable or could not be verified")?;
        ensure!(
            response.status().is_success(),
            "The server is not currently ready at the client-facing endpoint (HTTP {})",
            response.status()
        );
        self.inspect_join_with_pem(url, pem).await
    }

    /// Test authentication and read Linux inventory after verifying the host key.
    ///
    /// # Errors
    /// Returns validation, transport, authentication, or inventory failures.
    pub async fn test_deployment_connection(
        &self,
        endpoint: &crate::deployment::SshEndpoint,
        authentication: crate::deployment::SshAuthentication,
    ) -> Result<crate::deployment::ConnectionTest> {
        let pin = self
            .durable
            .deployment_ssh_hosts
            .get(&endpoint.trust_key())
            .map(String::as_str);
        tokio::time::timeout(
            Duration::from_secs(45),
            crate::deployment::test_connection(endpoint, authentication, pin),
        )
        .await
        .context("SSH authentication or host inventory timed out")?
    }

    /// Save the exact key accepted by the operator after host review.
    ///
    /// # Errors
    /// Returns an error if trust changed concurrently or storage failed.
    pub async fn confirm_deployment_host(
        &mut self,
        review: &crate::deployment::HostKeyReview,
    ) -> Result<()> {
        let key = format!("[{}]:{}", review.host, review.port);
        ensure!(
            self.durable.deployment_ssh_hosts.get(&key) == review.previous.as_ref(),
            "SSH host trust changed; verify again"
        );
        self.durable
            .deployment_ssh_hosts
            .insert(key.clone(), review.fingerprint.clone());
        if let Err(error) = self.persist(&[], &[]).await {
            if let Some(previous) = &review.previous {
                self.durable
                    .deployment_ssh_hosts
                    .insert(key, previous.clone());
            } else {
                self.durable.deployment_ssh_hosts.remove(&key);
            }
            return Err(error);
        }
        Ok(())
    }

    fn transport(ca: Option<&Path>) -> Result<(reqwest::Client, Arc<rustls::ClientConfig>)> {
        let mut roots = rustls::RootCertStore::empty();
        for cert in rustls_native_certs::load_native_certs().certs {
            roots.add(cert)?;
        }
        let mut http = Self::http_builder();
        if let Some(path) = ca {
            let pem = std::fs::read(path)?;
            http = http.add_root_certificate(reqwest::Certificate::from_pem(&pem)?);
            for certificate in rustls::pki_types::CertificateDer::pem_slice_iter(&pem) {
                roots.add(certificate?)?;
            }
        }
        let tls = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_root_certificates(roots)
        .with_no_client_auth();
        Ok((
            http.min_tls_version(reqwest::tls::Version::TLS_1_3)
                .build()?,
            Arc::new(tls),
        ))
    }
    pub fn status(&self) -> Status {
        Status {
            account_id: self.identity.authorization.value.account_id.clone(),
            device_id: self.identity.authorization.value.device_id.clone(),
            server_id: self.durable.server_id.clone(),
            origin: self.durable.origin.clone(),
            ownership_state: self.durable.ownership_state.clone(),
            ownership_generation: self.durable.ownership_generation,
            burned: self.durable.burned,
            admission_state: self.durable.admission_state.clone(),
            join_policy: self.durable.join_policy.clone(),
            cursors: self.durable.cursors.clone(),
        }
    }
    fn active_snapshot(&self) -> Result<ServerSnapshot> {
        Ok(ServerSnapshot {
            origin: self.durable.origin.clone(),
            server_id: self.durable.server_id.clone(),
            server_key: self.durable.server_key.clone(),
            ownership_state: self.durable.ownership_state.clone(),
            ownership_generation: self.durable.ownership_generation,
            admission_state: self.durable.admission_state.clone(),
            join_policy: self.durable.join_policy.clone(),
            session: self.durable.session.clone(),
            cursors: self.durable.cursors.clone(),
            contacts: self.durable.contacts.clone(),
            pending: self.durable.pending.clone(),
            own_events: self.durable.own_events.clone(),
            last_upload: self.durable.last_upload.clone(),
            reserved_roster: self.durable.reserved_roster.clone(),
            crypto: encode(self.crypto.snapshot()?.as_slice()),
        })
    }
    fn activate_snapshot(&mut self, server: ServerSnapshot) -> Result<()> {
        self.crypto = ConversationCrypto::restore(&Zeroizing::new(decode(&server.crypto)?))?;
        self.durable.activate_server(server);
        Ok(())
    }
    fn clear_active_server(&mut self) -> Result<()> {
        self.crypto = ConversationCrypto::new(self.identity.authorization.value.device_id.clone())?;
        self.durable.origin.clear();
        self.durable.server_id.clear();
        self.durable.server_key.clear();
        self.durable.ownership_state.clear();
        self.durable.ownership_generation = 0;
        self.durable.admission_state.clear();
        self.durable.join_policy.clear();
        self.durable.session = None;
        self.durable.cursors.clear();
        self.durable.contacts.clear();
        self.durable.pending = None;
        self.durable.own_events.clear();
        self.durable.last_upload = None;
        self.durable.reserved_roster = None;
        Ok(())
    }
    async fn migrate_legacy_cache(&self) -> Result<()> {
        let has_legacy: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM message_cache WHERE server_id='')")
                .fetch_one(self.store.pool())
                .await?;
        let has_ciphertext: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM ciphertext_cache WHERE server_id='')")
                .fetch_one(self.store.pool())
                .await?;
        if !has_legacy && !has_ciphertext {
            return Ok(());
        }
        ensure!(
            !self.durable.server_id.is_empty(),
            "legacy cache has no pinned server identity"
        );
        let mut tx = self.store.pool().begin().await?;
        while let Some(row) = sqlx::query(
            "SELECT route_id,message_id,sealed FROM message_cache WHERE server_id='' LIMIT 1",
        )
        .fetch_optional(&mut *tx)
        .await?
        {
            let route: String = row.try_get("route_id")?;
            let message: String = row.try_get("message_id")?;
            let sealed: Vec<u8> = row.try_get("sealed")?;
            let old_context = format!("{}/cache/{route}/{message}/v1", self.installation);
            let plain = Zeroizing::new(protection::open(
                &self.key,
                old_context.as_bytes(),
                &sealed,
            )?);
            let context = format!(
                "{}/cache/{}/{route}/{message}/v2",
                self.installation, self.durable.server_id
            );
            let resealed = protection::seal(&self.key, context.as_bytes(), &plain)?;
            sqlx::query("UPDATE message_cache SET server_id=?1,sealed=?2 WHERE server_id='' AND route_id=?3 AND message_id=?4")
                .bind(&self.durable.server_id).bind(resealed).bind(route).bind(message).execute(&mut *tx).await?;
        }
        sqlx::query("UPDATE ciphertext_cache SET server_id=?1 WHERE server_id=''")
            .bind(&self.durable.server_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }
    pub fn servers(&self) -> Vec<ServerListing> {
        let mut result: Vec<_> = self
            .durable
            .servers
            .values()
            .filter(|server| {
                !self
                    .durable
                    .deployment_enrollments
                    .contains(&server.server_id)
            })
            .map(|s| ServerListing {
                name: self.server_name(&s.server_id),
                admission_state: s.admission_state.clone(),
                origin: s.origin.clone(),
                server_id: s.server_id.clone(),
                ownership_state: s.ownership_state.clone(),
                active: s.server_id == self.durable.server_id,
                archived: false,
                remote_drop_confirmed: false,
            })
            .collect();
        for s in self.durable.archived_servers.values() {
            result.push(ServerListing {
                name: self.server_name(&s.server_id),
                admission_state: "archived".into(),
                origin: s.origin.clone(),
                server_id: s.server_id.clone(),
                ownership_state: String::new(),
                active: false,
                archived: true,
                remote_drop_confirmed: s.remote_drop_confirmed,
            });
        }
        result
    }
    pub fn is_burned(&self) -> bool {
        self.durable.burned
    }
    /// Poll signed owner state without initiating recovery or opening any UI.
    /// # Errors
    /// Refuses invalid signatures, state rollback, unavailable transport or failed storage.
    pub async fn refresh_ownership_state(&mut self) -> Result<String> {
        if self.durable.server_id.is_empty() {
            return Ok(String::new());
        }
        let state: Signed<OwnershipState> = Self::response(
            self.active_http()
                .get(format!("{}/api/v1/ownership", self.durable.origin))
                .send()
                .await?,
        )
        .await?;
        state.verify(&self.durable.server_key)?;
        ensure!(
            state.value.version == 1
                && state.value.server_id == self.durable.server_id
                && matches!(
                    state.value.state.as_str(),
                    "UNCLAIMED" | "CLAIMED" | "OWNER_LOCKDOWN"
                ),
            "invalid signed owner state"
        );
        ensure!(
            state.value.generation >= self.durable.ownership_generation,
            "CORDS_OWNERSHIP_STATE_ROLLBACK"
        );
        ensure!(
            state.value.generation != self.durable.ownership_generation
                || state.value.state == self.durable.ownership_state,
            "CORDS_OWNERSHIP_STATE_CONFLICT"
        );
        if self.durable.ownership_state != state.value.state
            || self.durable.ownership_generation != state.value.generation
        {
            // Transfers/recovery reissue credentials and invalidate sessions. Renew by device
            // proof, never by automatically submitting a new membership request.
            if let Some(session) = &mut self.durable.session {
                session.expires_at = 0;
            }
            self.durable.ownership_state = state.value.state;
            self.durable.ownership_generation = state.value.generation;
            self.persist(&[], &[]).await?;
        }
        Ok(self.durable.ownership_state.clone())
    }
    /// Select an already pinned server without changing its trusted identity.
    /// # Errors
    /// Refuses burned identities, unknown servers or unreadable persistent MLS state.
    pub async fn select_server(&mut self, server_id: &str) -> Result<Status> {
        ensure!(!self.durable.burned, "identity has been burned");
        let server = self
            .durable
            .servers
            .get(server_id)
            .cloned()
            .context("server not tracked")?;
        self.activate_snapshot(server)?;
        self.persist(&[], &[]).await?;
        Ok(self.status())
    }
    /// Clear the active server without removing its trusted snapshot or cached data.
    /// # Errors
    /// Refuses unreadable state or failed persistent storage.
    pub async fn deselect_server(&mut self) -> Result<Status> {
        if !self.durable.server_id.is_empty() {
            self.durable
                .servers
                .insert(self.durable.server_id.clone(), self.active_snapshot()?);
        }
        self.clear_active_server()?;
        self.persist(&[], &[]).await?;
        Ok(self.status())
    }
    async fn persist(
        &mut self,
        messages: &[(String, u64, Message)],
        events: &[RouteEvent],
    ) -> Result<()> {
        self.persist_with_composer_handoff(messages, events, None)
            .await
    }

    async fn persist_with_composer_handoff(
        &mut self,
        messages: &[(String, u64, Message)],
        events: &[RouteEvent],
        submitted_draft: Option<(&str, &str)>,
    ) -> Result<()> {
        for (route, sequence, message) in messages {
            self.project_action(route, *sequence, message).await?;
            self.observe_activity(route, *sequence, message);
        }
        self.durable.identity = encode(self.identity.export_secret()?.as_slice());
        self.durable.crypto = encode(self.crypto.snapshot()?.as_slice());
        if !self.durable.server_id.is_empty() {
            self.durable
                .servers
                .insert(self.durable.server_id.clone(), self.active_snapshot()?);
        }
        let serialized = if let Some(foreground) = &self.background_foreground {
            let working = self.active_snapshot()?;
            self.durable.activate_server((**foreground).clone());
            let serialized = serde_json::to_vec(&self.durable);
            self.durable.activate_server(working);
            serialized
        } else {
            serde_json::to_vec(&self.durable)
        };
        let plain = Zeroizing::new(serialized?);
        let sealed = protection::seal(
            &self.key,
            format!("{}/state/v1", self.installation).as_bytes(),
            &plain,
        )?;
        let mut tx = self.store.pool().begin().await?;
        sqlx::query("INSERT INTO client_state(singleton,sealed) VALUES(1,?1) ON CONFLICT(singleton) DO UPDATE SET sealed=excluded.sealed").bind(sealed).execute(&mut *tx).await?;
        if let Some((server, route, message, terminal)) = &self.durable.direct.stage_change {
            self.update_attachment_stages(&mut tx, server, route, message, *terminal)
                .await?;
        }
        if !self.durable.direct.threads.is_empty() {
            sqlx::query(
                "UPDATE client_state SET direct_reader=1 WHERE singleton=1 AND direct_reader=0",
            )
            .execute(&mut *tx)
            .await?;
        }
        for (route, sequence, message) in messages {
            let context = format!(
                "{}/cache/{}/{route}/{}/v2",
                self.installation, self.durable.server_id, message.message_id
            );
            let sealed = protection::seal(
                &self.key,
                context.as_bytes(),
                &Zeroizing::new(serde_json::to_vec(message)?),
            )?;
            sqlx::query("INSERT INTO message_cache(server_id,route_id,message_id,sequence,sealed) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(server_id,route_id,message_id) DO UPDATE SET sequence=excluded.sequence,sealed=excluded.sealed")
                .bind(&self.durable.server_id).bind(route).bind(&message.message_id).bind(i64::try_from(*sequence)?).bind(sealed).execute(&mut *tx).await?;
            if message.sender_device_id == self.identity.authorization.value.device_id {
                let terminal = *sequence > 0
                    || self
                        .durable
                        .outgoing
                        .get(&self.outgoing_key(route, &message.message_id))
                        == Some(&OutgoingState::Rejected);
                self.update_attachment_stages(
                    &mut tx,
                    &self.durable.server_id,
                    route,
                    message,
                    terminal,
                )
                .await?;
            }
        }
        for event in events {
            sqlx::query("INSERT INTO ciphertext_cache(server_id,route_id,sequence,envelope) VALUES(?1,?2,?3,?4) ON CONFLICT(server_id,route_id,sequence) DO NOTHING")
                .bind(&self.durable.server_id).bind(&event.envelope.route_id).bind(i64::try_from(event.server_sequence)?).bind(protection::seal(&self.key, format!("{}/event/{}/{}/{}", self.installation, self.durable.server_id, event.envelope.route_id, event.server_sequence).as_bytes(), &Zeroizing::new(serde_json::to_vec(event)?))?).execute(&mut *tx).await?;
        }
        if let Some((route, revision)) = submitted_draft {
            sqlx::query(
                "DELETE FROM composer_drafts WHERE server_id=?1 AND route_id=?2 AND revision=?3",
            )
            .bind(&self.durable.server_id)
            .bind(route)
            .bind(revision)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }
    /// # Errors
    /// Returns an error on invalid trust or protocol state, unavailable transport, or failed authenticated storage. Reload durable state after a failed operation.
    pub async fn reload(&mut self) -> Result<()> {
        let sealed: Vec<u8> =
            sqlx::query_scalar("SELECT sealed FROM client_state WHERE singleton=1")
                .fetch_one(self.store.pool())
                .await?;
        self.durable = serde_json::from_slice(&protection::open(
            &self.key,
            format!("{}/state/v1", self.installation).as_bytes(),
            &sealed,
        )?)?;
        self.crypto = ConversationCrypto::restore(&Zeroizing::new(decode(&self.durable.crypto)?))?;
        if !self.origin_transports.is_empty() || !self.durable.server_trust_pem.is_empty() {
            self.origin_transports = self
                .durable
                .server_trust_pem
                .iter()
                .map(|(origin, pem)| Ok((origin.clone(), server_tls::Transport::from_pem(pem)?)))
                .collect::<Result<_>>()?;
        }
        self.background_foreground = None;
        Ok(())
    }
    async fn response<T: DeserializeOwned>(mut response: reqwest::Response) -> Result<T> {
        let status = response.status();
        if response
            .content_length()
            .is_some_and(|n| n > 16 * 1024 * 1024)
        {
            bail!("server response too large");
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            ensure!(
                bytes.len().saturating_add(chunk.len()) <= 16 * 1024 * 1024,
                "server response too large"
            );
            bytes.extend_from_slice(&chunk);
        }
        if !status.is_success() {
            let error: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_default();
            let code = match error.get("code").and_then(serde_json::Value::as_str) {
                Some("CORDS_INVALID_OBJECT") => "CORDS_INVALID_OBJECT",
                Some("CORDS_IDENTITY_NOT_YET_VALID") => {
                    "CORDS_IDENTITY_NOT_YET_VALID (check client and server clocks)"
                }
                Some("CORDS_PERMISSION_DENIED") => "CORDS_PERMISSION_DENIED",
                Some("CORDS_CLIENT_UPGRADE_REQUIRED") => "CORDS_CLIENT_UPGRADE_REQUIRED",
                Some("CORDS_CHANNEL_REMOVAL_PENDING") => "CORDS_CHANNEL_REMOVAL_PENDING",
                Some("CORDS_MLS_EPOCH_CONFLICT") => "CORDS_MLS_EPOCH_CONFLICT",
                Some("CORDS_MLS_RESERVATION_LOST") => "CORDS_MLS_RESERVATION_LOST",
                Some("CORDS_RECOVERY_STATE_CHANGED") => "CORDS_RECOVERY_STATE_CHANGED",
                Some("CORDS_RECOVERY_QUEUE_LIMIT") => "CORDS_RECOVERY_QUEUE_LIMIT",
                Some("CORDS_POLICY_CONFLICT") => "CORDS_POLICY_CONFLICT",
                Some("CORDS_IDEMPOTENCY_CONFLICT") => "CORDS_IDEMPOTENCY_CONFLICT",
                Some("CORDS_POLICY_UNAVAILABLE") => "CORDS_POLICY_UNAVAILABLE",
                Some("CORDS_INVALID_ROLE_POLICY") => "CORDS_INVALID_ROLE_POLICY",
                Some("CORDS_STATE_CONFLICT") => "CORDS_STATE_CONFLICT",
                Some("CORDS_SERVER_PROFILE_CONFLICT") => "CORDS_SERVER_PROFILE_CONFLICT",
                Some("CHANNEL_RETIRED") => "CHANNEL_RETIRED",
                Some("CORDS_AUTH_CHALLENGE_EXPIRED") => "CORDS_AUTH_CHALLENGE_EXPIRED",
                Some("CORDS_RATE_LIMITED") => "CORDS_RATE_LIMITED",
                Some("CORDS_ATTACHMENT_FORMAT_REQUIRED") => "CORDS_ATTACHMENT_FORMAT_REQUIRED",
                Some("CORDS_STORAGE_UNAVAILABLE") => "CORDS_STORAGE_UNAVAILABLE",
                Some("CORDS_OWNERSHIP_STATE_CONFLICT") => "CORDS_OWNERSHIP_STATE_CONFLICT",
                Some("CORDS_OWNERSHIP_UNAVAILABLE") => "CORDS_OWNERSHIP_UNAVAILABLE",
                Some("CORDS_APPROVAL_PENDING") => "CORDS_APPROVAL_PENDING",
                Some("CORDS_JOIN_REJECTED") => "CORDS_JOIN_REJECTED",
                Some("OWNER_RECOVERY_REQUIRED") => "OWNER_RECOVERY_REQUIRED",
                _ => "CORDS_HTTP_ERROR",
            };
            return Err(ApiFailure { code, status }.into());
        }
        Ok(serde_json::from_slice(&bytes)?)
    }
    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let session = self.durable.session.as_ref().context("not authenticated")?;
        Self::response(
            self.active_http()
                .get(format!("{}{path}", self.durable.origin))
                .bearer_auth(&session.token)
                .send()
                .await?,
        )
        .await
    }
    async fn post<T: Serialize, R: DeserializeOwned>(
        &self,
        path: &str,
        body: &T,
        authenticated: bool,
    ) -> Result<R> {
        let mut request = self
            .active_http()
            .post(format!("{}{path}", self.durable.origin))
            .json(body);
        if authenticated {
            request = request.bearer_auth(
                &self
                    .durable
                    .session
                    .as_ref()
                    .context("not authenticated")?
                    .token,
            );
        }
        Self::response(request.send().await?)
            .await
            .with_context(|| format!("request {path} failed"))
    }
    async fn verify_pinned_server(
        &self,
        origin: &str,
        server_id: &str,
        server_key: &str,
    ) -> Result<()> {
        let origin = ServerOrigin::parse(origin)?;
        let signed: SignedServerMetadataV1 = Self::response(
            self.http_for(origin.as_str())
                .get(origin.join("/.well-known/cords/server")?)
                .send()
                .await?,
        )
        .await?;
        signed.metadata.verify(&signed.signature)?;
        ensure!(
            signed.metadata.server_id == server_id
                && signed.metadata.server_signing_key == server_key,
            "CORDS_SERVER_KEY_CHANGED"
        );
        Ok(())
    }
    async fn signed_departure(
        &mut self,
        origin: &str,
        server_id: &str,
        server_key: &str,
    ) -> Result<()> {
        self.verify_pinned_server(origin, server_id, server_key)
            .await?;
        let request = if let Some(request) = self.durable.pending_departures.get(server_id) {
            request.clone()
        } else {
            let record = self.identity.sign_root(ServerDeparture {
                version: 1,
                server_id: server_id.into(),
                account_id: self.identity.authorization.value.account_id.clone(),
                issued_at: now()?,
                nonce: encode(protection::random_key().as_ref()),
            })?;
            let request = DepartureRequest {
                record: record.clone(),
                idempotency_key: id(),
            };
            self.durable
                .pending_departures
                .insert(server_id.into(), request.clone());
            self.persist(&[], &[]).await?;
            request
        };
        let receipt: Signed<DepartureReceipt> = Self::response(
            self.http_for(&origin)
                .post(format!("{origin}/api/v1/membership/drop"))
                .json(&request)
                .send()
                .await?,
        )
        .await?;
        receipt.verify(server_key)?;
        ensure!(
            receipt.value.version == 1
                && receipt.value.server_id == server_id
                && receipt.value.account_id == self.identity.authorization.value.account_id
                && receipt.value.kind == "drop"
                && receipt.value.request_hash == hash(canonical(&request.record)?),
            "invalid server departure confirmation"
        );
        Ok(())
    }
    async fn persist_purging_server(&mut self, server_id: &str) -> Result<()> {
        self.durable.identity = encode(self.identity.export_secret()?.as_slice());
        self.durable.crypto = encode(self.crypto.snapshot()?.as_slice());
        let sealed = protection::seal(
            &self.key,
            format!("{}/state/v1", self.installation).as_bytes(),
            &Zeroizing::new(serde_json::to_vec(&self.durable)?),
        )?;
        let mut tx = self.store.pool().begin().await?;
        sqlx::query("DELETE FROM composer_drafts WHERE server_id=?1")
            .bind(server_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE client_state SET sealed=?1 WHERE singleton=1")
            .bind(sealed)
            .execute(&mut *tx)
            .await?;
        let routes: Vec<String> = sqlx::query_scalar("SELECT route_id FROM message_cache WHERE server_id=?1 UNION SELECT route_id FROM ciphertext_cache WHERE server_id=?1")
            .bind(server_id).fetch_all(&mut *tx).await?;
        for route in routes {
            let retained = self
                .durable
                .channel_identities
                .get(&format!("{server_id}/{route}"))
                .is_some_and(|local| local.archived);
            if !retained {
                sqlx::query("DELETE FROM message_cache WHERE server_id=?1 AND route_id=?2")
                    .bind(server_id)
                    .bind(&route)
                    .execute(&mut *tx)
                    .await?;
                sqlx::query("DELETE FROM ciphertext_cache WHERE server_id=?1 AND route_id=?2")
                    .bind(server_id)
                    .bind(&route)
                    .execute(&mut *tx)
                    .await?;
            }
        }
        tx.commit().await?;
        Ok(())
    }
    fn detach_server(&mut self, server_id: &str) -> Result<()> {
        let prefix = format!("{server_id}/");
        self.durable
            .member_profiles
            .retain(|key, _| !key.starts_with(&prefix));
        self.durable
            .reading
            .retain(|key, _| !key.starts_with(&prefix));
        self.durable.timelines.retain(|key, _| {
            !key.starts_with(&prefix)
                || self
                    .durable
                    .channel_identities
                    .get(key)
                    .is_some_and(|local| local.archived)
        });
        self.durable.profile_refresh.remove(server_id);
        self.durable.navigation.remove(server_id);
        self.durable.pending_departures.remove(server_id);
        self.durable.servers.remove(server_id);
        if self.durable.server_id == server_id {
            self.clear_active_server()?;
            if let Some(next) = self.durable.servers.values().next().cloned() {
                self.activate_snapshot(next)?;
            }
        }
        Ok(())
    }
    /// Remove the selected server and its cached data. Local-only removal must be a separate,
    /// explicitly confirmed UI action after a failed authenticated departure.
    /// # Errors
    /// Refuses unknown servers, unverified remote departure or failed local storage.
    pub async fn remove_server(
        &mut self,
        server_id: &str,
        local_only: bool,
    ) -> Result<DepartureOutcome> {
        let server = self
            .durable
            .servers
            .get(server_id)
            .cloned()
            .context("server not tracked")?;
        if !local_only {
            self.signed_departure(&server.origin, &server.server_id, &server.server_key)
                .await?;
        }
        self.detach_server(server_id)?;
        self.persist_purging_server(server_id).await?;
        Ok(DepartureOutcome {
            remote_confirmed: !local_only,
            warning: local_only.then(|| "Remote membership removal was not verified.".into()),
        })
    }
    /// Archive only the origin, pinned identity, and departure outcome; active MLS state and
    /// cached conversations are erased even if the remote request cannot be delivered.
    /// # Errors
    /// Refuses unknown servers or failed local storage; delivery errors are returned as warnings.
    pub async fn archive_server(&mut self, server_id: &str) -> Result<DepartureOutcome> {
        let server = self
            .durable
            .servers
            .get(server_id)
            .cloned()
            .context("server not tracked")?;
        let remote = self
            .signed_departure(&server.origin, &server.server_id, &server.server_key)
            .await;
        let confirmed = remote.is_ok();
        self.detach_server(server_id)?;
        self.durable.archived_servers.insert(
            server_id.into(),
            ArchivedServer {
                origin: server.origin,
                server_id: server_id.into(),
                archived_at: now()?,
                remote_drop_confirmed: confirmed,
            },
        );
        self.persist_purging_server(server_id).await?;
        Ok(DepartureOutcome {
            remote_confirmed: confirmed,
            warning: remote.err().map(|e| {
                format!("Archived locally; remote membership removal was not verified: {e}")
            }),
        })
    }
    /// Persist every root-signed notice before network delivery. This account cannot resume
    /// ordinary messaging after the burn begins; failed destinations remain in the retry queue.
    /// # Errors
    /// Refuses a repeated burn or failed signing/storage; delivery errors remain in the queue.
    pub async fn burn_identity(&mut self) -> Result<BurnOutcome> {
        ensure!(!self.durable.burned, "identity burn has already started");
        let mut targets: Vec<(String, String, String)> = self
            .durable
            .servers
            .values()
            .map(|s| (s.server_id.clone(), s.origin.clone(), s.server_key.clone()))
            .collect();
        for archived in self
            .durable
            .archived_servers
            .values()
            .filter(|s| !s.remote_drop_confirmed)
        {
            if !targets.iter().any(|t| t.0 == archived.server_id) {
                // An archived server has only a fingerprint, not its raw public signing key.
                // The notice remains unresolved unless the key is safely rediscovered.
                targets.push((
                    archived.server_id.clone(),
                    archived.origin.clone(),
                    String::new(),
                ));
            }
        }
        for (server_id, origin, server_key) in targets {
            let record = self.identity.sign_root(IdentityBurn {
                version: 1,
                server_id: server_id.clone(),
                account_id: self.identity.authorization.value.account_id.clone(),
                issued_at: now()?,
                nonce: encode(protection::random_key().as_ref()),
            })?;
            self.durable.pending_burns.insert(
                server_id,
                PendingBurn {
                    origin,
                    server_key,
                    record,
                    idempotency_key: id(),
                    attempts: 0,
                    next_retry_at: 0,
                    last_error: None,
                },
            );
        }
        self.durable.burned = true;
        self.persist(&[], &[]).await?;
        self.retry_pending_burns().await
    }
    /// Retry one due destination and persist its result and backoff.
    /// # Errors
    /// Returns clock/storage errors; destination failures are preserved in the returned pending list.
    pub async fn retry_pending_burns(&mut self) -> Result<BurnOutcome> {
        let time = now()?;
        let pending: Vec<_> = self
            .durable
            .pending_burns
            .iter()
            .filter(|(_, notice)| notice.next_retry_at <= time)
            .take(1)
            .map(|(id, notice)| (id.clone(), notice.clone()))
            .collect();
        let mut confirmed = 0;
        for (server_id, notice) in pending {
            let delivered = self.deliver_burn(&server_id, &notice).await;
            match delivered {
                Ok(()) => {
                    self.durable.pending_burns.remove(&server_id);
                    confirmed += 1;
                }
                Err(error) => {
                    let notice = self
                        .durable
                        .pending_burns
                        .get_mut(&server_id)
                        .context("missing burn notice")?;
                    notice.attempts = notice.attempts.saturating_add(1);
                    notice.next_retry_at =
                        time.saturating_add(30 * (1_u64 << notice.attempts.min(7)));
                    notice.last_error = Some(format!("{error:#}"));
                }
            }
            self.persist(&[], &[]).await?;
        }
        Ok(BurnOutcome {
            confirmed,
            pending: self
                .durable
                .pending_burns
                .values()
                .map(|notice| {
                    format!(
                        "{}: {}",
                        notice.origin,
                        notice.last_error.as_deref().unwrap_or("awaiting delivery")
                    )
                })
                .collect(),
        })
    }
    async fn deliver_burn(&self, server_id: &str, notice: &PendingBurn) -> Result<()> {
        // For archived records with no retained raw key, discovery can recover the key only
        // if its hash matches the old pin. A changed identity is never trusted silently.
        let key = if notice.server_key.is_empty() {
            let origin = ServerOrigin::parse(&notice.origin)?;
            let signed: SignedServerMetadataV1 = Self::response(
                self.http_for(origin.as_str())
                    .get(origin.join("/.well-known/cords/server")?)
                    .send()
                    .await?,
            )
            .await?;
            signed.metadata.verify(&signed.signature)?;
            ensure!(
                signed.metadata.server_id == server_id,
                "CORDS_SERVER_KEY_CHANGED"
            );
            signed.metadata.server_signing_key
        } else {
            notice.server_key.clone()
        };
        self.verify_pinned_server(&notice.origin, server_id, &key)
            .await?;
        let request = DepartureRequest {
            record: notice.record.clone(),
            idempotency_key: notice.idempotency_key.clone(),
        };
        let response: Result<Signed<DepartureReceipt>> = async {
            Self::response(
                self.http_for(&notice.origin)
                    .post(format!("{}/api/v1/identity/burn", notice.origin))
                    .json(&request)
                    .send()
                    .await?,
            )
            .await
        }
        .await;
        let receipt = response?;
        receipt.verify(&key)?;
        ensure!(
            receipt.value.version == 1
                && receipt.value.server_id == server_id
                && receipt.value.account_id == self.identity.authorization.value.account_id
                && receipt.value.kind == "burn"
                && receipt.value.request_hash == hash(canonical(&notice.record)?),
            "invalid identity burn confirmation"
        );
        Ok(())
    }
    async fn join_identity(
        &self,
        origin: &ServerOrigin,
        http: &reqwest::Client,
    ) -> Result<(SignedServerMetadataV1, Signed<OwnershipState>, String)> {
        ensure!(!self.durable.burned, "CORDS_IDENTITY_BURNED");
        let response = http
            .get(origin.join("/.well-known/cords/server")?)
            .send()
            .await
            .context(DISCOVERY_NETWORK_ERROR)?;
        let peer = response
            .extensions()
            .get::<reqwest::tls::TlsInfo>()
            .and_then(reqwest::tls::TlsInfo::peer_certificate)
            .context("The server's verified TLS certificate was unavailable")?;
        let tls_public_key = server_tls::key_fingerprint(peer)?;
        let signed: SignedServerMetadataV1 = Self::response(response).await?;
        signed.metadata.verify(&signed.signature)?;
        ensure!(
            signed.metadata.protocol_min <= 1 && signed.metadata.protocol_max >= 1,
            "no common protocol"
        );
        let discovered = signed.metadata.server_id.clone();
        ensure!(
            signed
                .metadata
                .features
                .iter()
                .any(|feature| feature == "user-cards-v1")
                && signed
                    .metadata
                    .features
                    .iter()
                    .any(|feature| feature == "member-pages-v1"),
            "CORDS_SERVER_UPGRADE_REQUIRED: signed user cards and paginated membership are unavailable; update the server before joining"
        );
        let known = self
            .durable
            .servers
            .values()
            .find(|server| server.origin == origin.to_string())
            .cloned();
        if let Some(server) = &known {
            ensure!(
                server.server_id == discovered
                    && server.server_key == signed.metadata.server_signing_key,
                "CORDS_SERVER_KEY_CHANGED"
            );
        } else {
            ensure!(
                !self.durable.servers.contains_key(&discovered),
                "CORDS_SERVER_ORIGIN_CHANGED"
            );
        }
        let ownership: Signed<OwnershipState> =
            Self::response(http.get(origin.join("/api/v1/ownership")?).send().await?).await?;
        ownership.verify(&signed.metadata.server_signing_key)?;
        ensure!(
            ownership.value.version == 1
                && ownership.value.server_id == discovered
                && matches!(
                    ownership.value.state.as_str(),
                    "UNCLAIMED" | "CLAIMED" | "OWNER_LOCKDOWN"
                )
                && ownership.value.generation > 0,
            "invalid ownership state"
        );
        if let Some(server) = &known {
            ensure!(
                ownership.value.generation >= server.ownership_generation,
                "CORDS_OWNERSHIP_STATE_ROLLBACK"
            );
            ensure!(
                ownership.value.generation != server.ownership_generation
                    || ownership.value.state == server.ownership_state,
                "CORDS_OWNERSHIP_STATE_CONFLICT"
            );
        }
        Ok((signed, ownership, tls_public_key))
    }

    /// Inspect a server before sending local account information.
    ///
    /// # Errors
    /// Returns HTTPS validation, network, and signed identity errors.
    pub async fn inspect_join_identity(&self, origin: &str) -> Result<JoinIdentity> {
        self.inspect_join_with_pem(origin, None).await
    }

    /// Verify a server with a certificate or CA supplied by the operator.
    ///
    /// # Errors
    /// Returns an error for an invalid certificate or endpoint identity.
    pub async fn inspect_join_with_pem(
        &self,
        origin: &str,
        pem: Option<Vec<u8>>,
    ) -> Result<JoinIdentity> {
        let origin = ServerOrigin::parse(origin)?;
        let pem = pem.as_deref().map(server_tls::public_pem).transpose()?;
        let imported = pem
            .as_deref()
            .map(server_tls::Transport::from_pem)
            .transpose()?;
        let replacing = pem.is_some()
            && self
                .durable
                .server_trust_pem
                .get(origin.as_str())
                .is_some_and(|current| Some(current) != pem.as_ref());
        let transport = imported
            .as_ref()
            .or_else(|| self.origin_transports.get(origin.as_str()));
        let http = transport.map_or(&self.http, |transport| &transport.http);
        let (signed, ownership, tls_public_key) = self.join_identity(&origin, http).await?;
        let (description, owner_account_id) = if signed
            .metadata
            .features
            .iter()
            .any(|feature| feature == cords_protocol::server_profile::JOIN_IDENTITY_FEATURE)
        {
            let claims: Signed<cords_protocol::server_profile::JoinIdentityClaims> =
                Self::response(
                    http.get(origin.join("/api/v1/join-identity")?)
                        .send()
                        .await?,
                )
                .await?;
            claims.verify(&signed.metadata.server_signing_key)?;
            ensure!(
                claims.value.version == 1 && claims.value.server_id == signed.metadata.server_id,
                "Invalid signed server identity claims"
            );
            (
                Some(claims.value.description),
                claims.value.owner_account_id,
            )
        } else {
            (None, None)
        };
        Ok(JoinIdentity {
            origin: origin.to_string(),
            server_name: signed.metadata.server_name,
            server_id: signed.metadata.server_id,
            ownership: ownership.value.state,
            description,
            owner_account_id,
            tls_public_key,
            certificate_trust: if replacing {
                "Replacement certificate trust supplied for explicit confirmation"
            } else {
                transport.map_or(
                    "System or configured certificate authorities",
                    |transport| transport.trust,
                )
            },
            imported_pem: pem,
        })
    }

    /// Confirm the identity shown to the user and persist the Cords signing pin.
    ///
    /// # Errors
    /// Returns an error if verification fails or either identity changes.
    pub async fn trust_inspected(&mut self, preview: &JoinIdentity) -> Result<Status> {
        self.trust_identity(&preview.origin, Some(preview)).await
    }

    pub(crate) async fn enroll_deployed_server(
        &mut self,
        preview: &JoinIdentity,
        code: Option<&str>,
    ) -> Result<()> {
        ensure!(
            self.background_foreground.is_none(),
            "Another server operation is active"
        );
        let foreground = self.active_snapshot()?;
        if !self.durable.servers.contains_key(&preview.server_id) {
            self.durable
                .deployment_enrollments
                .insert(preview.server_id.clone());
        }
        self.background_foreground = Some(Box::new(foreground));
        let result = async {
            self.trust_inspected(preview).await?;
            if self.durable.ownership_state == "UNCLAIMED" {
                let code =
                    code.context("Server bootstrap code is unavailable; inspect its private logs")?;
                self.claim_ownership(code).await?;
            } else {
                ensure!(
                    preview.owner_account_id.as_deref() == Some(self.status().account_id.as_str()),
                    "The server is already owned by a different account"
                );
                let status = self.request_admission().await?;
                ensure!(
                    status.admission_state == "active",
                    "The owner is not active on the deployed server"
                );
            }
            Ok::<(), anyhow::Error>(())
        }
        .await;
        let foreground = self
            .background_foreground
            .take()
            .context("Deployment foreground was lost")?;
        if let Err(error) = result {
            self.activate_snapshot(*foreground)?;
            return Err(error);
        }
        self.durable
            .deployment_enrollments
            .remove(&preview.server_id);
        self.persist(&[], &[]).await
    }

    /// # Errors
    /// Returns an error on invalid trust or protocol state, unavailable transport, or failed authenticated storage. Reload durable state after a failed operation.
    pub async fn trust(&mut self, origin: &str) -> Result<Status> {
        self.trust_identity(origin, None).await
    }

    async fn trust_identity(
        &mut self,
        origin: &str,
        expected: Option<&JoinIdentity>,
    ) -> Result<Status> {
        let origin = ServerOrigin::parse(origin)?;
        let pem = expected.and_then(|preview| preview.imported_pem.as_deref());
        let imported = pem.map(server_tls::Transport::from_pem).transpose()?;
        let first = self
            .join_identity(
                &origin,
                imported.as_ref().map_or_else(
                    || self.http_for(origin.as_str()),
                    |transport| &transport.http,
                ),
            )
            .await;
        let (signed, ownership, tls_public_key) = match first {
            Err(error)
                if imported.is_none()
                    && transport_connect_error(&error)
                    && self.durable.tls_rotation_pins.contains_key(origin.as_str()) =>
            {
                self.recover_pinned_tls(&origin)
                    .await
                    .context("The HTTPS key changed or could not be verified")?;
                self.join_identity(&origin, self.http_for(origin.as_str()))
                    .await?
            }
            other => other?,
        };
        let discovered = signed.metadata.server_id.clone();
        if let Some(expected) = expected {
            ensure!(
                expected.server_id == discovered && expected.tls_public_key == tls_public_key,
                "The server identity changed after verification. Verify the server again."
            );
        }
        let known = self
            .durable
            .servers
            .values()
            .find(|server| server.origin == origin.as_str())
            .cloned();
        if let Some(server) = known {
            self.activate_snapshot(server)?;
        } else if self.durable.origin != origin.to_string() {
            self.clear_active_server()?;
        }
        self.durable.origin = origin.to_string();
        self.durable
            .server_names
            .insert(discovered.clone(), signed.metadata.server_name.clone());
        self.durable
            .server_features
            .insert(discovered.clone(), signed.metadata.features.clone());
        self.durable.server_id = discovered;
        self.durable.server_key = signed.metadata.server_signing_key;
        self.durable.join_policy = signed.metadata.join_policy;
        self.durable.ownership_state = ownership.value.state;
        self.durable.ownership_generation = ownership.value.generation;
        let binding_transport = imported.as_ref().or_else(|| {
            if self.durable.tls_rotation_pins.contains_key(origin.as_str()) {
                None
            } else {
                self.origin_transports
                    .get(origin.as_str())
                    .filter(|transport| transport.self_signed_key.is_some())
            }
        });
        let prior_pin = if let Some(transport) = binding_transport {
            let previous = self.durable.tls_rotation_pins.remove(origin.as_str());
            if transport.self_signed_key.as_deref() == Some(tls_public_key.as_str())
                && let Some(pin) = Self::verified_backend_pin(
                    &transport.http,
                    &origin,
                    &self.durable.server_id,
                    &self.durable.server_key,
                    &tls_public_key,
                )
                .await
            {
                self.durable
                    .tls_rotation_pins
                    .insert(origin.to_string(), pin);
            }
            Some(previous)
        } else {
            None
        };
        let prior_pem = pem.map(|pem| {
            self.durable
                .server_trust_pem
                .insert(origin.to_string(), pem.to_vec())
        });
        if let Err(error) = self.persist(&[], &[]).await {
            if let Some(previous) = prior_pin {
                self.durable.tls_rotation_pins.remove(origin.as_str());
                if let Some(previous) = previous {
                    self.durable
                        .tls_rotation_pins
                        .insert(origin.to_string(), previous);
                }
            }
            if let Some(previous) = prior_pem {
                if let Some(previous) = previous {
                    self.durable
                        .server_trust_pem
                        .insert(origin.to_string(), previous);
                } else {
                    self.durable.server_trust_pem.remove(origin.as_str());
                }
            }
            return Err(error);
        }
        if let Some(transport) = imported {
            self.origin_transports.insert(origin.to_string(), transport);
        }
        Ok(self.status())
    }

    async fn verified_backend_pin(
        http: &reqwest::Client,
        origin: &ServerOrigin,
        server: &str,
        signing_key: &str,
        tls_key: &str,
    ) -> Option<TlsRotationPin> {
        // A terminating proxy normally has a different TLS key. Never grant
        // the upstream server authority to rotate that independent proxy key.
        let response = http
            .get(origin.join(cords_protocol::tls_rotation::PATH).ok()?)
            .send()
            .await
            .ok()?
            .error_for_status()
            .ok()?;
        let evidence: cords_protocol::tls_rotation::Evidence =
            server_tls::read_evidence(response).await.ok()?;
        evidence.endpoint.verify(signing_key).ok()?;
        let endpoint = evidence.endpoint.value;
        (endpoint.server_id == server && endpoint.tls_key == tls_key).then_some(TlsRotationPin {
            key: endpoint.tls_key,
            sequence: endpoint.sequence,
        })
    }

    async fn recover_pinned_tls(&mut self, origin: &ServerOrigin) -> Result<()> {
        let pin = self
            .durable
            .tls_rotation_pins
            .get(origin.as_str())
            .cloned()
            .context("The TLS endpoint requires manual trust verification")?;
        let server = self
            .durable
            .servers
            .values()
            .find(|server| server.origin == origin.as_str())
            .context("The Cords signing identity is not pinned")?;
        let (evidence, pem, key) = server_tls::rotation_evidence(origin).await?;
        let sequence = cords_protocol::tls_rotation::verify(
            &evidence,
            &server.server_key,
            &server.server_id,
            &pin.key,
            pin.sequence,
            &key,
            now()?,
        )
        .context("The HTTPS replacement certificate requires explicit verification")?;
        ensure!(
            sequence > pin.sequence,
            "The existing TLS key did not pass certificate validation"
        );
        let transport = server_tls::Transport::from_pem(&pem)?;
        let (signed, _, observed_key) = self.join_identity(origin, &transport.http).await?;
        ensure!(
            signed.metadata.server_signing_key == server.server_key
                && signed.metadata.server_id == server.server_id
                && observed_key == key,
            "Verified rotation does not match the Cords or TLS identity at the HTTPS origin"
        );
        let old_pem = self
            .durable
            .server_trust_pem
            .insert(origin.to_string(), pem);
        self.durable
            .tls_rotation_pins
            .insert(origin.to_string(), TlsRotationPin { key, sequence });
        if let Err(error) = self.persist(&[], &[]).await {
            self.durable
                .tls_rotation_pins
                .insert(origin.to_string(), pin);
            self.durable.server_trust_pem.remove(origin.as_str());
            if let Some(previous) = old_pem {
                self.durable
                    .server_trust_pem
                    .insert(origin.to_string(), previous);
            }
            return Err(error);
        }
        self.origin_transports.insert(origin.to_string(), transport);
        Ok(())
    }
    /// # Errors
    /// Returns an error on invalid trust or protocol state, unavailable transport, or failed authenticated storage. Reload durable state after a failed operation.
    pub async fn authenticate(&mut self) -> Result<Status> {
        self.authenticate_with_rejoin(true).await
    }
    /// Submit or check admission using the existing device possession challenge.
    /// Pending requests are upserted by device by the server, never duplicated.
    /// Expected pending/rejected responses are durable states, not transport failures.
    /// # Errors
    /// Returns genuine transport, authentication, trust or storage failures.
    pub async fn request_admission(&mut self) -> Result<Status> {
        match self.authenticate().await {
            Ok(status) => Ok(status),
            Err(error)
                if error.downcast_ref::<ApiFailure>().is_some_and(|failure| {
                    matches!(
                        failure.code,
                        "CORDS_APPROVAL_PENDING" | "CORDS_JOIN_REJECTED"
                    )
                }) =>
            {
                Ok(self.status())
            }
            Err(error) => Err(error),
        }
    }

    #[allow(clippy::too_many_lines)] // Keep challenge binding, explicit rejoin and credential validation together.
    async fn authenticate_with_rejoin(&mut self, allow_rejoin: bool) -> Result<Status> {
        ensure!(!self.durable.burned, "CORDS_IDENTITY_BURNED");
        ensure!(
            !self.durable.revoked,
            "this installation's device is revoked"
        );
        let origin = self.durable.origin.clone();
        let fingerprint = self.durable.server_id.clone();
        ensure!(
            !fingerprint.is_empty(),
            "inspect and accept server identity first"
        );
        self.trust(&origin).await?;
        ensure!(
            self.identity.holds_root() || self.feature(cords_protocol::direct::DEVICES),
            "Linked pilot devices require an eligible development server"
        );
        ensure!(
            self.durable.ownership_state == "CLAIMED",
            "{}",
            if self.durable.ownership_state == "OWNER_LOCKDOWN" {
                "OWNER_RECOVERY_REQUIRED"
            } else {
                "CORDS_SERVER_UNCLAIMED"
            }
        );
        let mut purpose = if self.durable.session.is_some() || !allow_rejoin {
            "authenticate"
        } else {
            "join"
        };
        let mut request = ChallengeRequest {
            contact: self.self_contact()?,
            purpose: purpose.into(),
            idempotency_key: id(),
        };
        validate_contact(&request.contact, now()?).context("local identity validation failed")?;
        let response: Result<Challenge> = self
            .post(
                if purpose == "join" {
                    "/api/v1/join/request"
                } else {
                    "/api/v1/auth/challenge"
                },
                &request,
                false,
            )
            .await;
        let challenge = match response {
            Ok(challenge) => challenge,
            Err(error)
                if purpose == "authenticate"
                    && error
                        .downcast_ref::<ApiFailure>()
                        .is_some_and(|failure| failure.code == "CORDS_PERMISSION_DENIED") =>
            {
                self.durable.session = None;
                self.durable.admission_state = "removed".into();
                self.persist(&[], &[]).await?;
                if !allow_rejoin {
                    return Err(error);
                }
                purpose = "join";
                request.purpose = purpose.into();
                request.idempotency_key = id();
                self.post("/api/v1/join/request", &request, false).await?
            }
            Err(error) => return Err(error),
        };
        ensure!(
            challenge.server_id == fingerprint
                && challenge.device_id == request.contact.authorization.value.device_id
                && challenge.account_id == request.contact.authorization.value.account_id
                && challenge.authorization_hash == hash(canonical(&request.contact.authorization)?)
                && challenge.purpose == purpose
                && challenge.expires_at > now()?,
            "invalid authentication challenge context"
        );
        let request = SessionRequest {
            role_policy_version: self.role_policy_version(),
            proof: self.identity.sign_device(challenge)?,
            idempotency_key: id(),
            admission_profile: if purpose == "join" {
                self.admission_profile_payload().await?
            } else {
                None
            },
        };
        let session: Session = match self.post("/api/v1/auth/session", &request, false).await {
            Ok(session) => session,
            Err(error) => {
                if let Some(failure) = error.downcast_ref::<ApiFailure>() {
                    match failure.code {
                        "CORDS_APPROVAL_PENDING" => self.durable.admission_state = "pending".into(),
                        "CORDS_JOIN_REJECTED" => self.durable.admission_state = "rejected".into(),
                        _ => return Err(error),
                    }
                    self.durable.session = None;
                    self.persist(&[], &[]).await?;
                }
                return Err(error);
            }
        };
        session.membership.verify(&self.durable.server_key)?;
        ensure!(
            session.membership.value.server_id == fingerprint
                && session.membership.value.account_id
                    == self.identity.authorization.value.account_id
                && session.membership.value.device_id
                    == self.identity.authorization.value.device_id
                && session.membership.value.status == "active",
            "invalid membership"
        );
        self.durable.session = Some(session);
        self.durable.admission_state = "active".into();
        self.persist(&[], &[]).await?;
        self.flush().await?;
        Ok(self.status())
    }

    /// Claim persistently unclaimed server ownership with its server-generated one-time code.
    /// # Errors
    /// Returns an error when the claim is unavailable, invalid, already owned by another account,
    /// or the signed replacement membership is invalid.
    pub async fn claim_ownership(&mut self, claim_code: &str) -> Result<Status> {
        ensure!(!self.durable.burned, "CORDS_IDENTITY_BURNED");
        ensure!(claim_code.len() == 43, "invalid ownership claim code");
        ensure!(!self.durable.server_id.is_empty(), "trust the server first");
        self.trust(&self.durable.origin.clone()).await?;
        ensure!(
            self.durable.ownership_state == "UNCLAIMED",
            "server is not unclaimed"
        );
        let contact = self.self_contact()?;
        let challenge_request = ChallengeRequest {
            contact: contact.clone(),
            purpose: "claim_ownership".into(),
            idempotency_key: id(),
        };
        let challenge: Challenge = self
            .post("/api/v1/ownership/challenge", &challenge_request, false)
            .await?;
        ensure!(
            challenge.server_id == self.durable.server_id
                && challenge.account_id == self.identity.authorization.value.account_id
                && challenge.device_id == self.identity.authorization.value.device_id
                && challenge.authorization_hash == hash(canonical(&contact.authorization)?)
                && challenge.purpose == "claim_ownership"
                && challenge.expires_at > now()?,
            "invalid ownership challenge context"
        );
        let root_proof = self.identity.sign_root(OwnershipProof {
            version: 1,
            server_id: challenge.server_id.clone(),
            account_id: challenge.account_id.clone(),
            device_id: challenge.device_id.clone(),
            challenge_hash: hash(canonical(&challenge)?),
        })?;
        let request = OwnershipClaim {
            role_policy_version: self.role_policy_version(),
            claim_code: claim_code.into(),
            contact,
            device_proof: self.identity.sign_device(challenge)?,
            root_proof,
            idempotency_key: id(),
        };
        let session: Session = self
            .post("/api/v1/ownership/claim", &request, false)
            .await?;
        session.membership.verify(&self.durable.server_key)?;
        ensure!(
            session.membership.value.server_id == self.durable.server_id
                && session.membership.value.account_id
                    == self.identity.authorization.value.account_id
                && session.membership.value.device_id
                    == self.identity.authorization.value.device_id
                && session.membership.value.status == "active"
                && session
                    .membership
                    .value
                    .capabilities
                    .iter()
                    .any(|capability| capability == "server.manage"),
            "invalid ownership membership"
        );
        self.durable.session = Some(session);
        self.durable.ownership_state = "CLAIMED".into();
        self.durable.admission_state = "active".into();
        self.persist(&[], &[]).await?;
        self.flush().await?;
        Ok(self.status())
    }
    /// Designate an existing server member as successor. The server starts its 30-day clock
    /// only when it accepts the signed designation.
    /// Designate a successor using the owner account root.
    /// # Errors
    /// Returns signing, authorization, server-policy or transport errors.
    pub async fn designate_successor(&mut self, successor_account_id: &str) -> Result<String> {
        ensure!(!self.durable.burned, "CORDS_IDENTITY_BURNED");
        ensure!(!self.durable.server_id.is_empty(), "select a server first");
        let record = self.identity.sign_root(SuccessorDesignation {
            version: 1,
            server_id: self.durable.server_id.clone(),
            owner_account_id: self.identity.authorization.value.account_id.clone(),
            successor_account_id: successor_account_id.into(),
            nonce: encode(protection::random_key().as_ref()),
        })?;
        self.post(
            "/api/v1/ownership/successor",
            &SuccessorRequest {
                record,
                idempotency_key: id(),
            },
            false,
        )
        .await
    }
    /// Countersign the exact designation as its designated successor.
    /// # Errors
    /// Returns signing, authorization, server-policy or transport errors.
    pub async fn accept_successor(&mut self, designation_hash: &str) -> Result<()> {
        ensure!(!self.durable.burned, "CORDS_IDENTITY_BURNED");
        ensure!(!self.durable.server_id.is_empty(), "select a server first");
        let record = self.identity.sign_root(SuccessorAcceptance {
            version: 1,
            server_id: self.durable.server_id.clone(),
            successor_account_id: self.identity.authorization.value.account_id.clone(),
            designation_hash: designation_hash.into(),
            nonce: encode(protection::random_key().as_ref()),
        })?;
        let accepted: bool = self
            .post(
                "/api/v1/ownership/successor/accept",
                &SuccessorRequest {
                    record,
                    idempotency_key: id(),
                },
                false,
            )
            .await?;
        ensure!(accepted, "successor acceptance was not confirmed");
        Ok(())
    }
    /// Operator-code recovery is deliberately interactive and never called by background sync.
    /// Submit an operator recovery code with fresh root/device possession proofs.
    /// # Errors
    /// Refuses burned identities, wrong state/code, invalid server responses or failed storage.
    pub async fn recover_owner(&mut self, code: &str) -> Result<Status> {
        ensure!(!self.durable.burned, "CORDS_IDENTITY_BURNED");
        ensure!(code.len() == 43, "invalid operator recovery code");
        ensure!(!self.durable.server_id.is_empty(), "select a server first");
        self.trust(&self.durable.origin.clone()).await?;
        ensure!(
            self.durable.ownership_state == "OWNER_LOCKDOWN",
            "server is not in owner lockdown"
        );
        let contact = self.self_contact()?;
        let request = ChallengeRequest {
            contact: contact.clone(),
            purpose: "recover_ownership".into(),
            idempotency_key: id(),
        };
        let challenge: Challenge = self
            .post("/api/v1/ownership/recovery/challenge", &request, false)
            .await?;
        ensure!(
            challenge.server_id == self.durable.server_id
                && challenge.account_id == self.identity.authorization.value.account_id
                && challenge.device_id == self.identity.authorization.value.device_id
                && challenge.authorization_hash == hash(canonical(&contact.authorization)?)
                && challenge.purpose == "recover_ownership"
                && challenge.expires_at > now()?,
            "invalid owner recovery challenge"
        );
        let root_proof = self.identity.sign_root(OwnershipRecoveryProof {
            version: 1,
            server_id: challenge.server_id.clone(),
            account_id: challenge.account_id.clone(),
            device_id: challenge.device_id.clone(),
            challenge_hash: hash(canonical(&challenge)?),
        })?;
        let claim = OwnershipRecoveryClaim {
            role_policy_version: self.role_policy_version(),
            recovery_code: code.into(),
            contact,
            device_proof: self.identity.sign_device(challenge)?,
            root_proof,
            idempotency_key: id(),
        };
        let session: Session = self
            .post("/api/v1/ownership/recovery/claim", &claim, false)
            .await?;
        session.membership.verify(&self.durable.server_key)?;
        ensure!(
            session.membership.value.server_id == self.durable.server_id
                && session.membership.value.account_id
                    == self.identity.authorization.value.account_id
                && session.membership.value.device_id
                    == self.identity.authorization.value.device_id
                && session.membership.value.status == "active"
                && session
                    .membership
                    .value
                    .capabilities
                    .iter()
                    .any(|c| c == "server.manage"),
            "invalid recovered owner membership"
        );
        self.durable.session = Some(session);
        self.durable.ownership_state = "CLAIMED".into();
        self.durable.admission_state = "active".into();
        self.persist(&[], &[]).await?;
        Ok(self.status())
    }
    async fn ensure_session(&mut self) -> Result<()> {
        ensure!(!self.durable.burned, "CORDS_IDENTITY_BURNED");
        ensure!(
            self.durable.admission_state != "pending",
            "CORDS_APPROVAL_PENDING"
        );
        ensure!(
            self.durable.admission_state != "rejected",
            "CORDS_JOIN_REJECTED"
        );
        ensure!(
            self.durable.admission_state != "removed",
            "CORDS_MEMBERSHIP_REMOVED: explicitly request membership again or leave this server"
        );
        ensure!(
            !self.durable.revoked,
            "this installation's device is revoked"
        );
        let renewal_time = now()?.saturating_add(5);
        if self
            .durable
            .session
            .as_ref()
            .is_none_or(|s| s.expires_at <= renewal_time)
        {
            self.authenticate_with_rejoin(false).await?;
        }
        Ok(())
    }
    async fn queue<T: Serialize>(
        &mut self,
        path: String,
        body: T,
        kind: &str,
        route: &str,
    ) -> Result<serde_json::Value> {
        ensure!(
            self.durable.pending.is_none(),
            "a previous operation must be recovered first"
        );
        self.durable.pending = Some(Pending {
            path,
            body: serde_json::to_value(body)?,
            kind: kind.into(),
            route: route.into(),
        });
        self.persist(&[], &[]).await?;
        self.flush().await
    }
    /// # Errors
    /// Returns an error on invalid trust or protocol state, unavailable transport, or failed authenticated storage. Reload durable state after a failed operation.
    pub async fn flush(&mut self) -> Result<serde_json::Value> {
        ensure!(!self.durable.burned, "CORDS_IDENTITY_BURNED");
        let mut first_result = None;
        loop {
            let Some(pending) = self.durable.pending.clone() else {
                return Ok(first_result.unwrap_or(serde_json::Value::Null));
            };
            let application = if pending.kind == "application" {
                let upload: EventUpload = serde_json::from_value(pending.body.clone())?;
                let message = self
                    .durable
                    .own_events
                    .get(&upload.event_id)
                    .context("outgoing event is missing its local message")?
                    .clone();
                let key = self.outgoing_key(&pending.route, &message);
                let first_attempt =
                    self.durable.outgoing.get(&key) == Some(&OutgoingState::Pending);
                if first_attempt {
                    // Cancellation or process loss after this write can leave the
                    // request in flight. Restart must reconcile the same envelope.
                    self.durable
                        .outgoing
                        .insert(key.clone(), OutgoingState::Uncertain);
                    self.persist(&[], &[]).await?;
                }
                Some((upload, key, message, first_attempt))
            } else {
                None
            };
            let response: Result<serde_json::Value> = self
                .post(&pending.path, &pending.body, pending.kind != "revoke")
                .await;
            let value = match response {
                Ok(value) => value,
                Err(error) => {
                    if pending.kind == "commit"
                        && error.downcast_ref::<ApiFailure>().is_some_and(|failure| {
                            matches!(
                                failure.code,
                                "CORDS_MLS_EPOCH_CONFLICT" | "CORDS_MLS_RESERVATION_LOST"
                            )
                        })
                    {
                        // The relay checks the idempotency receipt before returning
                        // either conflict. An accepted commit must never be discarded.
                        self.crypto.discard_rejected_commit(&pending.route)?;
                        self.durable.reserved_roster = None;
                        self.durable.pending = None;
                        self.persist(&[], &[]).await?;
                        return Err(error);
                    }
                    if error.downcast_ref::<ApiFailure>().is_some_and(|failure| {
                        if application.is_some()
                            && matches!(failure.status.as_u16(), 400 | 403 | 404 | 413 | 422)
                        {
                            return true;
                        }
                        matches!(failure.code, "CORDS_PERMISSION_DENIED" | "CHANNEL_RETIRED")
                            || (pending.kind == "application"
                                && matches!(
                                    failure.code,
                                    "CORDS_CHANNEL_REMOVAL_PENDING" | "CORDS_MLS_EPOCH_CONFLICT"
                                ))
                            // Roster admission checks a matching receipt before returning a
                            // state conflict (already enrolled or no available KeyPackage).
                            || (pending.kind == "roster" && failure.code == "CORDS_STATE_CONFLICT")
                            || (matches!(pending.kind.as_str(), "replace" | "retire")
                                && matches!(
                                    failure.code,
                                    "CORDS_INVALID_OBJECT"
                                        | "CORDS_STATE_CONFLICT"
                                        | "CORDS_RECOVERY_STATE_CHANGED"
                                ))
                    }) {
                        // A refusal stops replay. If a previous attempt had an
                        // unknown outcome, current access may prevent the relay
                        // from returning its earlier receipt.
                        if let Some((_, key, message_id, true)) = application {
                            let message = self.cached_message(&pending.route, &message_id).await?;
                            self.durable.pending = None;
                            self.durable.outgoing.insert(key, OutgoingState::Rejected);
                            self.persist(&[(pending.route, 0, message)], &[]).await?;
                        } else {
                            self.durable.pending = None;
                            self.persist(&[], &[]).await?;
                        }
                    }
                    return Err(error);
                }
            };
            crash_boundary("response_received", &pending.kind);
            first_result.get_or_insert_with(|| value.clone());
            let mut followup = None;
            match pending.kind.as_str() {
                "application" => {
                    let (upload, _, _, _) = application.context("missing outgoing upload")?;
                    let event = serde_json::from_value(value)?;
                    self.record_application_acceptance(&upload, &event, true)
                        .await?;
                    continue;
                }
                "revoke" => {
                    self.durable.revoked = true;
                    self.durable.session = None;
                }
                "create" | "replace" => {
                    let route = value.as_str().context("invalid channel response")?;
                    let channel = self.fetch_channel(route).await?;
                    self.durable.cursors.insert(route.into(), 0);
                    if channel.confidentiality_mode == ConfidentialityMode::Public {
                        self.durable.pending = None;
                        self.persist(&[], &[]).await?;
                        continue;
                    }
                    self.crypto.create(route)?;
                    let binding = self.identity.sign_device(GroupBinding {
                        version: 1,
                        server_id: self.durable.server_id.clone(),
                        channel_id: route.into(),
                        group_id: route.into(),
                        creator_device_id: self.identity.authorization.value.device_id.clone(),
                    })?;
                    followup = Some(Pending {
                        path: format!("/api/v1/channels/{route}/binding"),
                        body: serde_json::to_value(ChannelBind {
                            binding,
                            idempotency_key: id(),
                        })?,
                        kind: "binding".into(),
                        route: route.into(),
                    });
                }
                "commit" => {
                    let event: RouteEvent = serde_json::from_value(value.clone())?;
                    self.crypto.merge_pending(&pending.route)?;
                    self.validate_roster(&pending.route).await?;
                    self.durable.reserved_roster = None;
                    self.durable
                        .own_events
                        .insert(event.envelope.event_id.clone(), "commit".into());
                }
                "roster" => {
                    self.durable.reserved_roster = Some((
                        pending.route.clone(),
                        serde_json::from_value(value.clone())?,
                    ));
                }
                _ => {}
            }
            self.durable.pending = followup;
            self.persist(&[], &[]).await?;
        }
    }
    /// # Errors
    /// Returns an error on invalid trust or protocol state, unavailable transport, or failed authenticated storage. Reload durable state after a failed operation.
    pub async fn publish_key_package(&mut self) -> Result<serde_json::Value> {
        self.ensure_session().await?;
        self.flush().await?;
        let request = KeyPackageUpload {
            key_package: encode(self.crypto.key_package()?),
            idempotency_key: id(),
        };
        self.queue("/api/v1/key-packages".into(), request, "keypackage", "")
            .await
    }
    /// # Errors
    /// Returns an error on invalid trust or protocol state, unavailable transport, or failed authenticated storage. Reload durable state after a failed operation.
    pub async fn create_channel(&mut self, name: &str) -> Result<String> {
        self.create_channel_with_mode(name, ConfidentialityMode::Encrypted)
            .await
    }
    /// Create a permanently classified channel; encryption remains the default.
    /// # Errors
    /// Rejects invalid trust, authorization, lifecycle state, transport or durable storage.
    pub async fn create_channel_with_mode(
        &mut self,
        name: &str,
        mode: ConfidentialityMode,
    ) -> Result<String> {
        self.ensure_session().await?;
        self.flush().await?;
        let value = self
            .queue(
                "/api/v1/channels".into(),
                ChannelCreate {
                    confidentiality_mode: mode,
                    name: name.into(),
                    idempotency_key: id(),
                },
                "create",
                "",
            )
            .await?;
        Ok(value.as_str().context("invalid channel response")?.into())
    }
    /// # Errors
    /// Returns an error on invalid trust or protocol state, unavailable transport, or failed authenticated storage. Reload durable state after a failed operation.
    pub async fn members(&mut self) -> Result<Vec<Contact>> {
        self.ensure_session().await?;
        let mut contacts = Vec::new();
        let mut after = String::new();
        loop {
            let page: Vec<Contact> = self.get(&format!("/api/v1/members?after={after}")).await?;
            ensure!(page.len() <= 16, "oversized member page");
            for contact in &page {
                validate_contact(contact, now()?)?;
                let device = &contact.authorization.value.device_id;
                ensure!(
                    device > &after
                        && device.len() <= 128
                        && device
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-'),
                    "invalid member page cursor"
                );
                after.clone_from(device);
            }
            let complete = page.len() < 16;
            contacts.extend(page);
            ensure!(
                contacts.len() <= 1000,
                "member directory exceeds supported client size"
            );
            if complete {
                break;
            }
        }
        for contact in &contacts {
            self.durable.member_profiles.insert(
                format!(
                    "{}/{}",
                    self.durable.server_id, contact.authorization.value.device_id
                ),
                contact.clone(),
            );
        }
        self.durable
            .profile_refresh
            .insert(self.durable.server_id.clone(), now()?);
        self.persist(&[], &[]).await?;
        Ok(contacts)
    }
    /// Read one admitted-account page. Membership is server asserted; every
    /// attached device/card is independently verified before reaching the UI.
    /// # Errors
    /// Rejects invalid identity evidence, ordering, bounds, or unavailable servers.
    pub async fn account_directory(
        &mut self,
        after: &str,
    ) -> Result<cords_protocol::directory::AccountDirectoryPage> {
        ensure!(
            after.len() <= 128
                && after
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)),
            "invalid account cursor"
        );
        self.ensure_session().await?;
        let page: cords_protocol::directory::AccountDirectoryPage = self
            .get(&format!("/api/v1/account-directory?after={after}"))
            .await?;
        ensure!(
            page.version == 1
                && page.server_id == self.durable.server_id
                && page.accounts.len() <= 16,
            "invalid account directory page"
        );
        let mut previous = after;
        for account in &page.accounts {
            ensure!(
                account.account_id.as_str() > previous
                    && account.account_id.len() <= 128
                    && !account.devices.is_empty()
                    && account.devices.len() <= 64,
                "invalid directory account"
            );
            let mut last_device = "";
            for device in &account.devices {
                validate_contact(device, now()?)?;
                let authorization = &device.authorization.value;
                ensure!(
                    authorization.account_id == account.account_id
                        && authorization.device_id.as_str() > last_device,
                    "substituted directory device"
                );
                last_device = &authorization.device_id;
            }
            previous = &account.account_id;
        }
        ensure!(
            page.next_after
                .as_deref()
                .is_none_or(|next| page.accounts.len() == 16 && next == previous),
            "invalid directory continuation"
        );
        Ok(page)
    }
    /// Verified presentation contacts for the selected server, retained in the sealed vault.
    #[must_use]
    pub fn cached_members(&self) -> Vec<Contact> {
        let prefix = format!("{}/", self.durable.server_id);
        self.durable
            .member_profiles
            .iter()
            .filter(|(key, _)| key.starts_with(&prefix))
            .map(|(_, contact)| contact.clone())
            .collect()
    }
    /// # Errors
    /// Returns an error on invalid trust or protocol state, unavailable transport, or failed authenticated storage. Reload durable state after a failed operation.
    pub async fn channels(&mut self) -> Result<Vec<Channel>> {
        self.ensure_session().await?;
        let channels: Vec<Channel> = self.get("/api/v1/channels").await?;
        // Optional layout failure cannot delay a permission loss or replace
        // the signed channel list. Hide grouping until it can be verified.
        if self.refresh_layout().await.is_err() {
            self.hide_layout();
        }
        for local in self.durable.channel_identities.values_mut() {
            if local
                .channel
                .identity
                .as_ref()
                .is_some_and(|identity| identity.value.server_id == self.durable.server_id)
            {
                local.listed = false;
            }
        }
        let mut verified = Vec::new();
        for channel in channels {
            // Older servers may still return metadata-only encrypted channels.
            // A listed channel cannot establish device/MLS authorization.
            if channel.confidentiality_mode == ConfidentialityMode::Encrypted
                && !channel.members.iter().any(|contact| {
                    contact.authorization.value.device_id
                        == self.identity.authorization.value.device_id
                })
            {
                continue;
            }
            verified.push(self.observe_channel(channel).await?);
        }
        if let Some(nav) = self.durable.navigation.get_mut(&self.durable.server_id) {
            let readable: std::collections::BTreeSet<_> = verified
                .iter()
                .filter(|ch| {
                    !ch.locally_archived
                        && !ch.transition.as_ref().is_some_and(|t| t.value.retired)
                        && ch.confidentiality_mode == ConfidentialityMode::Public
                })
                .map(|ch| ch.channel_id.as_str())
                .collect();
            nav.typing.retain(|route| readable.contains(route.as_str()));
        }
        self.persist(&[], &[]).await?;
        Ok(verified)
    }

    async fn fetch_channel(&mut self, route: &str) -> Result<Channel> {
        let channel: Channel = self.get(&format!("/api/v1/channels/{route}")).await?;
        ensure!(
            channel.channel_id == route,
            "Channel Identity Conflict: response changed the requested channel identity"
        );
        self.observe_channel(channel).await
    }

    #[allow(clippy::too_many_lines)] // Verify the complete trust transition before changing durable state.
    async fn observe_channel(&mut self, mut channel: Channel) -> Result<Channel> {
        const CONFLICT: &str = "Channel Identity Conflict: This server attempted to change the confidentiality mode or established identity of an existing channel. Cords has rejected the change because it violates the channel's established security properties.";
        let identity = channel
            .identity
            .as_ref()
            .context("Channel identity verification unavailable: upgrade the server")?;
        identity.verify(&self.durable.server_key)?;
        let identity_record = &identity.value;
        ensure!(
            identity_record.version == 1
                && identity_record.server_id == self.durable.server_id
                && identity_record.channel_id == channel.channel_id
                && uuid::Uuid::parse_str(&identity_record.channel_id).is_ok()
                && identity_record.confidentiality_mode == channel.confidentiality_mode
                && identity_record.name == channel.name
                && identity_record.creator_device_id == channel.creator_device_id,
            CONFLICT
        );
        let transition = channel
            .transition
            .as_ref()
            .context("missing authenticated channel state")?;
        transition.verify(&self.durable.server_key)?;
        let state = &transition.value;
        ensure!(
            state.version == 1
                && state.server_id == identity_record.server_id
                && state.channel_id == identity_record.channel_id,
            CONFLICT
        );
        let key = format!(
            "{}/{}",
            identity_record.server_id, identity_record.channel_id
        );
        // Upgrade continuity: existing MLS state predates signed mode metadata.
        // It is already proof that this locally established route is encrypted.
        if self.crypto.epoch(&channel.channel_id).is_ok() {
            ensure!(
                identity_record.confidentiality_mode == ConfidentialityMode::Encrypted,
                CONFLICT
            );
        }
        let previous = self.durable.channel_identities.get(&key).cloned();
        if let Some(previous) = &previous {
            ensure!(
                canonical(&previous.channel.identity)? == canonical(&channel.identity)?,
                CONFLICT
            );
            let old = previous
                .channel
                .transition
                .as_ref()
                .context("missing retained channel state")?;
            ensure!(
                state.generation >= old.value.generation
                    && (state.generation != old.value.generation
                        || canonical(transition)? == canonical(old)?)
                    && (!old.value.retired || state.retired),
                "Channel Identity Conflict: retired or authenticated channel state was rolled back"
            );
            if old.value.succession.is_some() {
                ensure!(
                    if old
                        .value
                        .succession
                        .as_ref()
                        .is_some_and(|record| record.value.successor_channel_id
                            == identity_record.channel_id)
                    {
                        canonical(&old.value.succession)?
                            == canonical(&state.predecessor_succession)?
                    } else {
                        canonical(&old.value.succession)? == canonical(&state.succession)?
                    },
                    "Channel Identity Conflict: succession changed"
                );
            }
        }
        if let Some(previous) = &previous {
            let old = previous
                .channel
                .transition
                .as_ref()
                .context("missing retained transition")?;
            if old.value.predecessor_succession.is_some() {
                ensure!(
                    canonical(&old.value.predecessor_succession)?
                        == canonical(&state.predecessor_succession)?,
                    "Channel Identity Conflict: predecessor succession changed"
                );
            }
        }
        let mut downgrade = false;
        let mut predecessor_archived = false;
        for (record, incoming) in state
            .succession
            .as_ref()
            .map(|r| (r, false))
            .into_iter()
            .chain(state.predecessor_succession.as_deref().map(|r| (r, true)))
        {
            let succession = &record.value;
            succession.predecessor.verify(&self.durable.server_key)?;
            validate_contact(&succession.initiator, succession.issued_at)?;
            record.verify(&succession.initiator.authorization.value.device_public_key)?;
            succession.membership.verify(&self.durable.server_key)?;
            let membership = &succession.membership.value;
            let authorization = &succession.initiator.authorization.value;
            let original = &succession.predecessor.value;
            ensure!(
                succession.version == 1
                    && original.version == 1
                    && succession.server_id == identity_record.server_id
                    && original.server_id == identity_record.server_id
                    && original.channel_id != succession.successor_channel_id
                    && uuid::Uuid::parse_str(&succession.successor_channel_id).is_ok()
                    && uuid::Uuid::parse_str(&succession.nonce).is_ok()
                    && membership.server_id == identity_record.server_id
                    && membership.status == "active"
                    && membership.device_id == authorization.device_id
                    && membership.account_id == authorization.account_id
                    && membership
                        .capabilities
                        .iter()
                        .any(|c| c == "channel.create")
                    && (original.creator_device_id == authorization.device_id
                        || membership
                            .capabilities
                            .iter()
                            .any(|c| c == "channel.manage")),
                "invalid channel succession authority"
            );
            let original_key = format!("{}/{}", identity_record.server_id, original.channel_id);
            if let Some(known) = self.durable.channel_identities.get(&original_key) {
                ensure!(
                    canonical(&known.channel.identity)?
                        == canonical(&Some(succession.predecessor.clone()))?,
                    CONFLICT
                );
            }
            if incoming {
                ensure!(
                    identity_record.channel_id == succession.successor_channel_id
                        && identity_record.confidentiality_mode == succession.confidentiality_mode
                        && identity_record.name == succession.name
                        && identity_record.creator_device_id == authorization.device_id,
                    "invalid successor identity"
                );
                downgrade = original.confidentiality_mode == ConfidentialityMode::Encrypted
                    && identity_record.confidentiality_mode == ConfidentialityMode::Public;
                if let Some(known) = self.durable.channel_identities.get_mut(&original_key)
                    && !known.archived
                {
                    known.archived = true;
                    known.channel.locally_archived = true;
                    predecessor_archived = true;
                }
            } else {
                ensure!(
                    state.retired
                        && identity_record.channel_id == original.channel_id
                        && canonical(identity)? == canonical(&succession.predecessor)?,
                    "invalid predecessor retirement"
                );
            }
        }
        let archived = state.retired || previous.as_ref().is_some_and(|p| p.archived);
        let acknowledged = previous.as_ref().is_some_and(|p| p.acknowledged);
        channel.requires_public_acknowledgement = downgrade && !acknowledged;
        channel.locally_archived = archived;
        let unchanged = if let Some(old) = &previous {
            old.listed
                && old.archived == archived
                && canonical(&old.channel)? == canonical(&channel)?
        } else {
            false
        };
        self.durable.channel_identities.insert(
            key,
            LocalChannel {
                channel: channel.clone(),
                acknowledged,
                archived,
                listed: true,
            },
        );
        if !unchanged || predecessor_archived {
            self.persist(&[], &[]).await?;
        }
        Ok(channel)
    }

    /// Explicit user action, durably scoped to this successor identity.
    /// # Errors
    /// Rejects invalid trust, authorization, lifecycle state, transport or durable storage.
    pub async fn acknowledge_public_successor(&mut self, route: &str) -> Result<()> {
        let channel = self.fetch_channel(route).await?;
        ensure!(
            channel.confidentiality_mode == ConfidentialityMode::Public
                && !channel.locally_archived,
            "not an active public channel"
        );
        let local = self
            .durable
            .channel_identities
            .get_mut(&format!("{}/{route}", self.durable.server_id))
            .context("missing channel identity")?;
        local.acknowledged = true;
        self.persist(&[], &[]).await
    }

    /// Atomically retire the predecessor and establish a fresh server-adopted UUID.
    /// # Errors
    /// Rejects invalid trust, authorization, lifecycle state, transport or durable storage.
    pub async fn replace_channel(
        &mut self,
        route: &str,
        name: &str,
        mode: ConfidentialityMode,
    ) -> Result<String> {
        self.ensure_session().await?;
        self.flush().await?;
        let channel = self.fetch_channel(route).await?;
        ensure!(!channel.locally_archived, "CHANNEL_RETIRED");
        let request = ChannelReplace {
            recovery: None,
            record: self.identity.sign_device(ChannelSuccession {
                version: 1,
                server_id: self.durable.server_id.clone(),
                predecessor: channel.identity.context("missing predecessor identity")?,
                successor_channel_id: id(),
                name: name.into(),
                confidentiality_mode: mode,
                initiator: self.identity.contact(&self.crypto.public_key())?,
                membership: self
                    .durable
                    .session
                    .as_ref()
                    .context("missing session")?
                    .membership
                    .clone(),
                issued_at: now()?,
                nonce: id(),
            })?,
            idempotency_key: id(),
        };
        let value = self
            .queue(
                format!("/api/v1/channels/{route}/replace"),
                request,
                "replace",
                route,
            )
            .await?;
        self.fetch_channel(route).await?;
        Ok(value
            .as_str()
            .context("invalid replacement response")?
            .into())
    }

    fn validate_recovery_candidate(
        &self,
        value: &cords_protocol::roles::ChannelRecoveryCandidate,
    ) -> Result<()> {
        ensure!(
            self.role_policy_version() == Some(1),
            "CORDS_SERVER_UPGRADE_REQUIRED"
        );
        value.predecessor.verify(&self.durable.server_key)?;
        let original = &value.predecessor.value;
        ensure!(
            value.version == 1
                && value.server_id == self.durable.server_id
                && value.account_id == self.identity.authorization.value.account_id
                && value.device_id == self.identity.authorization.value.device_id
                && original.version == 1
                && original.server_id == value.server_id
                && original.confidentiality_mode == ConfidentialityMode::Encrypted
                && uuid::Uuid::parse_str(&original.channel_id).is_ok()
                && decode(&value.pending_digest)?.len() == 32,
            "invalid recovery metadata scope"
        );
        Ok(())
    }

    /// Owner-only bounded metadata, including channels whose history is inaccessible.
    /// # Errors
    /// Rejects substituted scopes/signatures, ordering, downgrade and known rollback.
    pub async fn recovery_candidates(
        &mut self,
        after: &str,
    ) -> Result<Vec<cords_protocol::roles::ChannelRecoveryCandidate>> {
        ensure!(
            after.is_empty() || uuid::Uuid::parse_str(after).is_ok(),
            "invalid recovery cursor"
        );
        ensure!(
            self.role_policy_version() == Some(1),
            "CORDS_SERVER_UPGRADE_REQUIRED"
        );
        self.ensure_session().await?;
        let page: Vec<Signed<cords_protocol::roles::ChannelRecoveryCandidate>> = self
            .get(&format!("/api/v1/channels/recovery?after={after}"))
            .await?;
        ensure!(page.len() <= 16, "recovery page exceeds limit");
        let mut previous = after.to_owned();
        let mut result = Vec::new();
        for signed in page {
            signed.verify(&self.durable.server_key)?;
            self.validate_recovery_candidate(&signed.value)?;
            ensure!(
                signed.value.predecessor.value.channel_id > previous,
                "invalid recovery ordering"
            );
            previous.clone_from(&signed.value.predecessor.value.channel_id);
            self.observe_role_revision(signed.value.policy_revision, true)
                .await?;
            result.push(signed.value);
        }
        Ok(result)
    }

    /// Explicitly abandon a fenced predecessor for a distinct encrypted group.
    /// The native UI confirms that old keys/history are not transferred.
    /// # Errors
    /// Rejects stale evidence, available committers, unauthorized replacement or storage failure.
    pub async fn recover_channel(
        &mut self,
        candidate: &cords_protocol::roles::ChannelRecoveryCandidate,
        name: &str,
    ) -> Result<String> {
        self.ensure_session().await?;
        self.flush().await?;
        self.validate_recovery_candidate(candidate)?;
        ensure!(
            !candidate.committer_available,
            "An eligible committer can finish the original group removal"
        );
        let route = &candidate.predecessor.value.channel_id;
        let record = self.identity.sign_device(ChannelSuccession {
            version: 1,
            server_id: self.durable.server_id.clone(),
            predecessor: candidate.predecessor.clone(),
            successor_channel_id: id(),
            name: name.into(),
            confidentiality_mode: ConfidentialityMode::Encrypted,
            initiator: self.identity.contact(&self.crypto.public_key())?,
            membership: self
                .durable
                .session
                .as_ref()
                .context("missing session")?
                .membership
                .clone(),
            issued_at: now()?,
            nonce: id(),
        })?;
        let proof = self
            .identity
            .sign_device(cords_protocol::roles::ChannelRemovalRecovery {
                version: 1,
                server_id: self.durable.server_id.clone(),
                account_id: candidate.account_id.clone(),
                device_id: candidate.device_id.clone(),
                channel_id: route.clone(),
                policy_revision: candidate.policy_revision,
                channel_epoch: candidate.channel_epoch,
                pending_digest: candidate.pending_digest.clone(),
                succession_digest: hash(canonical(&record)?),
            })?;
        let value = self
            .queue(
                format!("/api/v1/channels/{route}/replace"),
                ChannelReplace {
                    record,
                    recovery: Some(proof),
                    idempotency_key: id(),
                },
                "replace",
                route,
            )
            .await?;
        let successor = value
            .as_str()
            .context("invalid recovery response")?
            .to_owned();
        // The adopted successor's authenticated transition was checked by flush.
        // Preserve this device's partial archive without claiming missing history.
        if let Some(original) = self
            .durable
            .channel_identities
            .get_mut(&format!("{}/{route}", self.durable.server_id))
        {
            original.archived = true;
            original.channel.locally_archived = true;
        }
        self.persist(&[], &[]).await?;
        Ok(successor)
    }

    /// # Errors
    /// Rejects invalid trust, authorization, lifecycle state, transport or durable storage.
    pub async fn retire_channel(&mut self, route: &str) -> Result<()> {
        self.ensure_session().await?;
        self.flush().await?;
        self.queue(
            format!("/api/v1/channels/{route}/retire"),
            id(),
            "retire",
            route,
        )
        .await?;
        self.fetch_channel(route).await?;
        Ok(())
    }

    /// Partial history actually received by this vault, always read-only and sealed at rest.
    pub fn channel_archives(&self) -> Vec<Channel> {
        self.durable
            .channel_identities
            .values()
            .filter(|l| l.archived)
            .map(|l| {
                let mut channel = l.channel.clone();
                channel.locally_archived = true;
                channel
            })
            .collect()
    }
    /// # Errors
    /// Rejects invalid trust, authorization, lifecycle state, transport or durable storage.
    pub async fn archived_channel_history(
        &self,
        server: &str,
        route: &str,
    ) -> Result<Vec<Message>> {
        let local = self
            .durable
            .channel_identities
            .get(&format!("{server}/{route}"))
            .context("channel archive unavailable")?;
        ensure!(local.archived, "channel is not archived");
        self.history_for_server(server, route).await
    }
    /// Current locally verified channel views for the presentation layer; no network trust decisions.
    pub fn cached_channels(&self) -> Vec<Channel> {
        self.durable
            .channel_identities
            .values()
            .filter(|local| {
                local.listed
                    && local
                        .channel
                        .identity
                        .as_ref()
                        .is_some_and(|identity| identity.value.server_id == self.durable.server_id)
            })
            .map(|local| local.channel.clone())
            .collect()
    }
    /// Presentation label only while the channel remains listed on this server.
    #[must_use]
    pub fn cached_channel_name(&self, server: &str, route: &str) -> Option<String> {
        let local = self
            .durable
            .channel_identities
            .get(&format!("{server}/{route}"))?;
        (local.listed && local.channel.identity.as_ref()?.value.server_id == server)
            .then(|| local.channel.name.clone())
    }
    /// List pending requests visible to a server manager.
    /// # Errors
    /// Returns an error when the session lacks server management permission or transport fails.
    pub async fn membership_requests(&mut self) -> Result<Vec<MembershipRequest>> {
        self.ensure_session().await?;
        let mut requests: Vec<MembershipRequest> = Vec::new();
        let mut after = String::new();
        loop {
            let page: Vec<MembershipRequest> = self
                .get(&format!(
                    "/api/v1/membership-requests?after={after}&profiles=true"
                ))
                .await?;
            ensure!(page.len() <= 16, "oversized membership request page");
            for request in &page {
                ensure!(
                    request.device_id > after
                        && request.device_id.len() <= 128
                        && request
                            .device_id
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-'),
                    "invalid membership page cursor"
                );
                after.clone_from(&request.device_id);
            }
            let complete = page.len() < 16;
            requests.extend(page);
            ensure!(
                requests.len() <= 1000,
                "membership queue exceeds supported client size"
            );
            if complete {
                break;
            }
        }
        for request in &requests {
            if let Some(card) = &request.user_card {
                let authorization = request
                    .authorization
                    .as_ref()
                    .context("user card lacks its certified device identity")?;
                cords_identity::validate_user_card(authorization, card, now()?)?;
                ensure!(
                    request.account_id == card.value.account_id
                        && request.device_id == card.value.device_id,
                    "membership request user card identity mismatch"
                );
            }
        }
        Ok(requests)
    }
    fn role_policy_version(&self) -> Option<u16> {
        self.durable
            .server_features
            .get(&self.durable.server_id)
            .is_some_and(|features| {
                features
                    .iter()
                    .any(|feature| feature == cords_protocol::roles::ENFORCEMENT_FEATURE)
            })
            .then_some(1)
    }

    async fn observe_role_revision(&mut self, revision: u64, active: bool) -> Result<()> {
        let known = self
            .durable
            .role_revisions
            .get(&self.durable.server_id)
            .copied()
            .unwrap_or(0);
        ensure!(revision >= known, "CORDS_ROLE_POLICY_ROLLBACK");
        ensure!(
            active || !self.durable.role_enforced.contains(&self.durable.server_id),
            "CORDS_ROLE_POLICY_DOWNGRADE"
        );
        let newly_active = active
            && self
                .durable
                .role_enforced
                .insert(self.durable.server_id.clone());
        if revision > known || newly_active {
            self.durable
                .role_revisions
                .insert(self.durable.server_id.clone(), revision);
            self.persist(&[], &[]).await?;
        }
        Ok(())
    }

    /// Last verified presentation hint. Mutations always authorize again at the server.
    #[must_use]
    pub fn role_policy_enforced(&self) -> bool {
        self.durable.role_enforced.contains(&self.durable.server_id)
    }

    #[must_use]
    pub fn supports_role_policy(&self) -> bool {
        self.role_policy_version() == Some(1)
    }

    /// Last verified presentation hint. Mutations always authorize again at the server.
    #[must_use]
    pub fn cached_effective_actions(
        &self,
        channel: Option<&str>,
    ) -> Option<&cords_protocol::roles::EffectiveActions> {
        self.durable.role_actions.get(&format!(
            "{}/{}",
            self.durable.server_id,
            channel.unwrap_or("")
        ))
    }

    /// Fetch current server or channel actions, bound to the selected account and device.
    /// # Errors
    /// Rejects unnegotiated support, wrong scopes/signatures and known policy rollback.
    pub async fn effective_actions(
        &mut self,
        channel: Option<&str>,
    ) -> Result<cords_protocol::roles::EffectiveActions> {
        ensure!(
            self.role_policy_version() == Some(1),
            "CORDS_SERVER_UPGRADE_REQUIRED"
        );
        if let Some(route) = channel {
            ensure!(
                uuid::Uuid::parse_str(route).is_ok(),
                "invalid channel identifier"
            );
        }
        self.ensure_session().await?;
        let path = channel.map_or_else(
            || "/api/v1/role-policy/actions".into(),
            |route| format!("/api/v1/role-policy/actions?channel={route}"),
        );
        let signed: Signed<cords_protocol::roles::EffectiveActions> = self.get(&path).await?;
        signed.verify(&self.durable.server_key)?;
        let value = signed.value;
        ensure!(
            value.version == 1
                && value.server_id == self.durable.server_id
                && value.account_id == self.identity.authorization.value.account_id
                && value.device_id == self.identity.authorization.value.device_id
                && value.channel_id.as_deref() == channel
                && (channel.is_some()
                    || value
                        .permissions
                        .iter()
                        .all(|permission| !permission.channel_scoped())),
            "invalid effective action scope"
        );
        self.observe_role_revision(value.policy_revision, value.active)
            .await?;
        // An observed denial ends consent. Restoring send rights must
        // not silently start transmitting future composer activity.
        if let Some(route) = channel
            && value.active
            && !value
                .permissions
                .contains(&cords_protocol::roles::Permission::SendMessages)
            && let Some(nav) = self.durable.navigation.get_mut(&self.durable.server_id)
        {
            nav.typing.remove(route);
        }
        self.durable.role_actions.insert(
            format!("{}/{}", self.durable.server_id, channel.unwrap_or("")),
            value.clone(),
        );
        self.persist(&[], &[]).await?;
        Ok(value)
    }

    /// Read the owner-only preparatory catalog using the pinned server identity.
    /// # Errors
    /// Rejects unsupported/active policy versions, invalid signatures and transport failures.
    pub async fn role_catalog(&mut self) -> Result<cords_protocol::roles::RoleCatalog> {
        self.ensure_session().await?;
        let catalog: Signed<cords_protocol::roles::RoleCatalog> =
            self.get("/api/v1/role-policy").await?;
        catalog.verify(&self.durable.server_key)?;
        ensure!(
            catalog.value.version == 1
                && catalog.value.server_id == self.durable.server_id
                && catalog.value.roles.len() <= cords_protocol::roles::MAX_ROLES,
            "invalid role catalog"
        );
        ensure!(
            !catalog.value.active || self.role_policy_version() == Some(1),
            "active role policy requires the upgraded enforcement client"
        );
        self.observe_role_revision(catalog.value.revision, catalog.value.active)
            .await?;
        Ok(catalog.value)
    }

    /// Load current definition controls and account counts for this actor.
    /// # Errors
    /// Rejects substituted scope, malformed sets, rollback and transport failures.
    pub async fn role_workspace(&mut self) -> Result<cords_protocol::roles::RoleWorkspace> {
        self.ensure_session().await?;
        let signed: Signed<cords_protocol::roles::RoleWorkspace> =
            self.get("/api/v1/role-policy/workspace").await?;
        signed.verify(&self.durable.server_key)?;
        let value = signed.value;
        self.validate_role_presentation(
            value.version,
            &value.server_id,
            &value.account_id,
            &value.device_id,
            &value.catalog,
        )?;
        let ids: std::collections::BTreeSet<_> = value
            .catalog
            .roles
            .iter()
            .map(|role| role.id.clone())
            .collect();
        ensure!(
            value
                .counts
                .keys()
                .cloned()
                .collect::<std::collections::BTreeSet<_>>()
                == ids
                && value.editable.is_subset(&ids)
                && value.deletable.is_subset(&ids)
                && !value.deletable.iter().any(|id| matches!(
                    id.as_str(),
                    "builtin:default" | "builtin:admin" | "builtin:moderator"
                )),
            "invalid role workspace actions"
        );
        self.observe_role_revision(value.catalog.revision, value.catalog.active)
            .await?;
        Ok(value)
    }

    /// Load assign/remove hints bound to the current actor and exact target.
    /// # Errors
    /// Rejects substituted targets, malformed action sets, rollback and transport failures.
    pub async fn role_target_actions(
        &mut self,
        account: &str,
    ) -> Result<cords_protocol::roles::RoleTargetActions> {
        ensure!(
            !account.is_empty()
                && account.len() <= 128
                && account
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')),
            "invalid account identifier"
        );
        self.ensure_session().await?;
        let signed: Signed<cords_protocol::roles::RoleTargetActions> = self
            .get(&format!("/api/v1/role-policy/targets/{account}"))
            .await?;
        signed.verify(&self.durable.server_key)?;
        let value = signed.value;
        self.validate_role_presentation(
            value.version,
            &value.server_id,
            &value.account_id,
            &value.device_id,
            &value.catalog,
        )?;
        let ids: std::collections::BTreeSet<_> = value
            .catalog
            .roles
            .iter()
            .map(|role| role.id.clone())
            .filter(|id| id != cords_protocol::roles::DEFAULT_ROLE)
            .collect();
        ensure!(
            value.target_account_id == account
                && value.role_ids.is_subset(&ids)
                && value.assignable.is_subset(&ids)
                && value.removable.is_subset(&value.role_ids)
                && value.assignable.is_disjoint(&value.role_ids)
                && (value.eligible || value.assignable.is_empty())
                && (value.catalog.active
                    || (value.assignable.is_empty() && value.removable.is_empty()))
                && (account != self.identity.authorization.value.account_id
                    || (value.assignable.is_empty() && value.removable.is_empty())),
            "invalid role target actions"
        );
        self.observe_role_revision(value.catalog.revision, value.catalog.active)
            .await?;
        Ok(value)
    }

    /// Read an assigned or unassigned page for a role, with target action hints.
    /// # Errors
    /// Rejects substituted scope, invalid pagination, inconsistent actions and rollback.
    pub async fn role_members(
        &mut self,
        role: &str,
        assigned: bool,
        after: &str,
    ) -> Result<cords_protocol::roles::RoleMembersPage> {
        use cords_protocol::roles::{
            ADMIN_ROLE, DEFAULT_ROLE, MODERATOR_ROLE, ROLE_MEMBERS_PAGE_SIZE, RoleMembersPage,
        };
        ensure!(
            matches!(role, DEFAULT_ROLE | ADMIN_ROLE | MODERATOR_ROLE)
                || uuid::Uuid::parse_str(role).is_ok_and(|id| id.to_string() == role),
            "invalid role identifier"
        );
        ensure!(
            after.len() <= 128
                && after
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')),
            "invalid role member cursor"
        );
        self.ensure_session().await?;
        let signed: Signed<RoleMembersPage> = self
            .get(&format!(
                "/api/v1/role-policy/roles/{role}/members?assigned={assigned}&after={after}"
            ))
            .await?;
        signed.verify(&self.durable.server_key)?;
        let value = signed.value;
        self.validate_role_presentation(
            value.version,
            &value.server_id,
            &value.account_id,
            &value.device_id,
            &value.catalog,
        )?;
        ensure!(
            value.role_id == role
                && value.assigned == assigned
                && value.after == after
                && value.catalog.roles.iter().any(|entry| entry.id == role)
                && value.members.len() <= ROLE_MEMBERS_PAGE_SIZE
                && value
                    .next_after
                    .as_ref()
                    .is_none_or(|next| next.len() <= 128
                        && next.as_str() > after
                        && next.bytes().all(
                            |byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')
                        )),
            "invalid role member page scope or cursor"
        );
        let mut previous = after;
        for member in &value.members {
            ensure!(
                member.account_id.len() <= 128
                    && member.account_id.as_str() > previous
                    && member
                        .account_id
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
                    && member.assigned == assigned
                    && !(member.can_assign && member.can_remove)
                    && (!member.can_assign || !assigned)
                    && (!member.can_remove || assigned)
                    && (value.catalog.active || (!member.can_assign && !member.can_remove))
                    && (role != DEFAULT_ROLE
                        || (assigned && !member.can_assign && !member.can_remove))
                    && (member.account_id != self.identity.authorization.value.account_id
                        || (!member.can_assign && !member.can_remove))
                    && value
                        .next_after
                        .as_ref()
                        .is_none_or(|next| member.account_id <= *next),
                "invalid role member identity, ordering or actions"
            );
            previous = &member.account_id;
        }
        self.observe_role_revision(value.catalog.revision, value.catalog.active)
            .await?;
        Ok(value)
    }

    fn validate_role_presentation(
        &self,
        version: u16,
        server: &str,
        account: &str,
        device: &str,
        catalog: &cords_protocol::roles::RoleCatalog,
    ) -> Result<()> {
        ensure!(
            version == 1
                && server == self.durable.server_id
                && account == self.identity.authorization.value.account_id
                && device == self.identity.authorization.value.device_id
                && catalog.version == 1
                && catalog.server_id == server
                && (!catalog.active || self.role_policy_version() == Some(1))
                && catalog.roles.len() <= cords_protocol::roles::MAX_ROLES
                && catalog
                    .roles
                    .iter()
                    .map(|role| &role.id)
                    .collect::<std::collections::BTreeSet<_>>()
                    .len()
                    == catalog.roles.len(),
            "invalid role presentation scope or catalog"
        );
        Ok(())
    }

    /// Load a signed account assignment snapshot without combining different revisions.
    /// # Errors
    /// Rejects wrong account/server bindings, unknown roles and unsupported active policies.
    pub async fn account_roles(
        &mut self,
        account: &str,
    ) -> Result<cords_protocol::roles::AccountRoles> {
        ensure!(
            !account.is_empty()
                && account.len() <= 128
                && account
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')),
            "invalid account identifier"
        );
        self.ensure_session().await?;
        let state: Signed<cords_protocol::roles::AccountRoles> = self
            .get(&format!("/api/v1/role-policy/accounts/{account}"))
            .await?;
        state.verify(&self.durable.server_key)?;
        let value = &state.value;
        ensure!(
            value.account_id == account
                && value.catalog.version == 1
                && value.catalog.server_id == self.durable.server_id
                && (!value.catalog.active || self.role_policy_version() == Some(1))
                && value.catalog.roles.len() <= cords_protocol::roles::MAX_ROLES
                && value.role_ids.len() <= cords_protocol::roles::MAX_ROLES
                && value
                    .role_ids
                    .iter()
                    .all(|id| id != cords_protocol::roles::DEFAULT_ROLE
                        && value.catalog.roles.iter().any(|role| &role.id == id)),
            "invalid or unsupported account role snapshot"
        );
        self.observe_role_revision(state.value.catalog.revision, state.value.catalog.active)
            .await?;
        Ok(state.value)
    }

    /// Read a bounded, contiguous page of role administration metadata.
    /// # Errors
    /// Rejects unsigned, substituted, truncated and out-of-order responses.
    pub async fn role_audit(&mut self, after: u64) -> Result<cords_protocol::roles::RoleAuditPage> {
        use cords_protocol::roles::{ROLE_AUDIT_PAGE_SIZE, RoleAuditPage};
        self.ensure_session().await?;
        let page: Signed<RoleAuditPage> = self
            .get(&format!("/api/v1/role-policy/audit?after={after}"))
            .await?;
        page.verify(&self.durable.server_key)?;
        let value = &page.value;
        ensure!(
            value.version == 1
                && value.server_id == self.durable.server_id
                && value.after_revision == after
                && value.head_revision >= after
                && value.entries.len()
                    == usize::try_from(
                        (value.head_revision - after).min(ROLE_AUDIT_PAGE_SIZE as u64)
                    )?,
            "invalid role audit page"
        );
        for (index, entry) in value.entries.iter().enumerate() {
            ensure!(
                entry.revision == after + u64::try_from(index)? + 1
                    && matches!(
                        entry.operation.as_str(),
                        "initialize"
                            | "put_role"
                            | "delete_role"
                            | "assign_role"
                            | "revoke_role"
                            | "reorder_roles"
                            | "set_channel_override"
                    ),
                "invalid role audit ordering or operation"
            );
        }
        Ok(page.value)
    }

    /// Read the signed channel override editor state.
    /// # Errors
    /// Rejects unauthorized, stale, or incorrectly scoped responses.
    pub async fn channel_overrides(
        &mut self,
        route: &str,
    ) -> Result<cords_protocol::roles::ChannelOverrides> {
        uuid::Uuid::parse_str(route).context("Invalid channel ID")?;
        self.ensure_session().await?;
        let state: Signed<cords_protocol::roles::ChannelOverrides> = self
            .get(&format!("/api/v1/channels/{route}/overrides"))
            .await?;
        state.verify(&self.durable.server_key)?;
        ensure!(
            state.value.server_id == self.durable.server_id && state.value.channel_id == route,
            "Incorrect channel override scope"
        );
        self.observe_role_revision(state.value.revision, true)
            .await?;
        Ok(state.value)
    }

    /// Persist a preparatory role change; this does not activate channel permissions.
    /// Keep the same request ID and contents when retrying an uncertain response.
    /// # Errors
    /// Rejects mismatched receipts, stale revisions and unauthorized changes.
    pub async fn change_role_policy(
        &mut self,
        request: &cords_protocol::roles::RoleChangeRequest,
    ) -> Result<cords_protocol::roles::RoleChangeReceipt> {
        self.ensure_session().await?;
        ensure!(request.expected_revision >= 0, "invalid policy revision");
        let receipt: Signed<cords_protocol::roles::RoleChangeReceipt> =
            self.post("/api/v1/role-policy", request, true).await?;
        receipt.verify(&self.durable.server_key)?;
        ensure!(
            receipt.value.version == 1
                && receipt.value.server_id == self.durable.server_id
                && receipt.value.request_id == request.request_id
                && receipt.value.request_digest == hash(canonical(request)?)
                && receipt.value.actor_device_id == self.identity.authorization.value.device_id
                && receipt.value.revision
                    == u64::try_from(request.expected_revision)?
                        .checked_add(1)
                        .context("policy revision overflow")?,
            "invalid role change receipt"
        );
        // An idempotent retry can legitimately return an older committed receipt.
        // Retain the newest observed revision without treating that receipt as state.
        let known = self
            .durable
            .role_revisions
            .get(&self.durable.server_id)
            .copied()
            .unwrap_or(0);
        if receipt.value.revision > known {
            self.durable
                .role_revisions
                .insert(self.durable.server_id.clone(), receipt.value.revision);
            self.persist(&[], &[]).await?;
        }
        Ok(receipt.value)
    }
    /// Approve a verified pending device request.
    /// # Errors
    /// Returns an error when approval is unauthorized or the request is no longer pending.
    pub async fn approve_membership(
        &mut self,
        device: &str,
    ) -> Result<Signed<cords_protocol::messaging::Membership>> {
        self.ensure_session().await?;
        let result: Signed<cords_protocol::messaging::Membership> = self
            .post(
                &format!("/api/v1/membership-requests/{device}/approve"),
                &serde_json::json!({}),
                true,
            )
            .await?;
        result.verify(&self.durable.server_key)?;
        ensure!(
            result.value.server_id == self.durable.server_id
                && result.value.device_id == device
                && result.value.status == "active",
            "invalid approved membership"
        );
        Ok(result)
    }
    /// Reject a pending device request.
    /// # Errors
    /// Returns an error when rejection is unauthorized or the request is no longer pending.
    pub async fn reject_membership(&mut self, device: &str) -> Result<()> {
        self.ensure_session().await?;
        let session = self.durable.session.as_ref().context("not authenticated")?;
        let response = self
            .active_http()
            .post(format!(
                "{}/api/v1/membership-requests/{device}/reject",
                self.durable.origin
            ))
            .bearer_auth(&session.token)
            .send()
            .await?;
        ensure!(
            response.status() == reqwest::StatusCode::NO_CONTENT,
            "membership rejection failed: HTTP {}",
            response.status()
        );
        Ok(())
    }
    fn observe_contact(&mut self, contact: &Contact) -> Result<()> {
        validate_contact(contact, now()?)?;
        let account = &contact.authorization.value.account_id;
        if let Some(previous) = self.durable.contacts.get(account) {
            validate_transition(previous, &contact.authorization)?;
        }
        self.durable
            .contacts
            .insert(account.clone(), contact.authorization.clone());
        Ok(())
    }
    async fn validate_roster(&mut self, route: &str) -> Result<()> {
        let epoch = self.crypto.epoch(route)?;
        let channel: Channel = self
            .get(&format!("/api/v1/channels/{route}?epoch={epoch}"))
            .await?;
        self.observe_channel(channel.clone()).await?;
        ensure!(
            channel.confidentiality_mode == ConfidentialityMode::Encrypted
                && channel.channel_id == route
                && channel.epoch == epoch,
            "channel binding mismatch"
        );
        let binding = channel
            .binding
            .as_ref()
            .context("channel has no signed group binding")?;
        // The immutable channel creator may have left. Each commit publishes a
        // binding signed by its current committer; that signer must still be an
        // actual, independently verified MLS participant in this epoch.
        let signer = channel
            .members
            .iter()
            .find(|c| c.authorization.value.device_id == binding.value.creator_device_id)
            .context("missing group binding signer identity")?;
        binding.verify(&signer.authorization.value.device_public_key)?;
        ensure!(
            binding.value.server_id == self.durable.server_id
                && binding.value.channel_id == route
                && binding.value.group_id == route
                && binding.value.creator_device_id == signer.authorization.value.device_id,
            "invalid group binding"
        );
        let actual = self.crypto.roster(route)?;
        ensure!(
            actual.len() == channel.members.len(),
            "undisclosed MLS participant"
        );
        for contact in &channel.members {
            self.observe_contact(contact)?;
            ensure!(
                actual.iter().any(
                    |(device, key)| device == &contact.authorization.value.device_id
                        && encode(key) == contact.mls_binding.value.mls_public_key
                ),
                "MLS identity substitution"
            );
        }
        Ok(())
    }
    /// # Errors
    /// Returns an error on invalid trust or protocol state, unavailable transport, or failed authenticated storage. Reload durable state after a failed operation.
    pub async fn add_member(&mut self, route: &str, device: &str) -> Result<()> {
        self.change_member(route, device, RosterAction::Add).await
    }
    /// # Errors
    /// Returns an error if the current device cannot manage the channel or removal cannot be committed.
    pub async fn remove_member(&mut self, route: &str, device: &str) -> Result<()> {
        self.change_member(route, device, RosterAction::Remove)
            .await
    }
    /// Return root-authenticated removal requests awaiting an MLS commit.
    /// # Errors
    /// Returns an error if permission, signature, or channel identity validation fails.
    pub async fn pending_removals(&mut self, route: &str) -> Result<Vec<PolicyRemoval>> {
        self.ensure_session().await?;
        let channel: Channel = self.get(&format!("/api/v1/channels/{route}")).await?;
        let records: Vec<PolicyRemoval> = self
            .get(&format!("/api/v1/channels/{route}/pending-removals"))
            .await?;
        for record in &records {
            let device = match record {
                PolicyRemoval::Revocation(record) => &record.value.revoked_device_id,
                PolicyRemoval::Account { device_id, .. }
                | PolicyRemoval::ServerPolicy { device_id, .. } => device_id,
            };
            let contact = channel
                .members
                .iter()
                .find(|c| &c.authorization.value.device_id == device)
                .context("revoked device is absent from the MLS roster")?;
            self.observe_contact(contact)?;
            if let PolicyRemoval::ServerPolicy { device_id, policy } = record {
                ensure!(
                    self.durable
                        .server_features
                        .get(&self.durable.server_id)
                        .is_some_and(|features| features
                            .iter()
                            .any(|feature| feature == cords_protocol::roles::ENFORCEMENT_FEATURE)),
                    "CORDS_SERVER_UPGRADE_REQUIRED: unnegotiated policy removal"
                );
                policy.verify(&self.durable.server_key)?;
                let evidence = &policy.value;
                ensure!(
                    evidence.version == 1
                        && evidence.server_id == self.durable.server_id
                        && evidence.channel_id == route
                        && &evidence.device_id == device_id
                        && evidence.account_id == contact.authorization.value.account_id
                        && evidence.channel_epoch <= channel.epoch
                        && evidence.issued_at
                            <= now()?.saturating_add(cords_identity::STATEMENT_CLOCK_SKEW_SECONDS),
                    "invalid server channel-access removal evidence"
                );
                continue;
            }
            if let PolicyRemoval::Account { proof, .. } = record {
                let root = &contact.authorization.value.root_public_key;
                let (version, server, account, issued_at) = match proof {
                    DepartureProof::Drop(record) => {
                        record.verify(root)?;
                        let v = &record.value;
                        (v.version, &v.server_id, &v.account_id, v.issued_at)
                    }
                    DepartureProof::Burn(record) => {
                        record.verify(root)?;
                        let v = &record.value;
                        (v.version, &v.server_id, &v.account_id, v.issued_at)
                    }
                };
                ensure!(
                    version == 1
                        && server == &self.durable.server_id
                        && account == &contact.authorization.value.account_id
                        && issued_at
                            <= now()?.saturating_add(cords_identity::STATEMENT_CLOCK_SKEW_SECONDS),
                    "invalid root departure evidence"
                );
                continue;
            }
            let PolicyRemoval::Revocation(record) = record else {
                unreachable!()
            };
            record.verify(&contact.authorization.value.root_public_key)?;
            ensure!(
                record.value.version == 1
                    && record.value.account_id == contact.authorization.value.account_id
                    && record.value.generation > contact.authorization.value.generation
                    && record.value.issued_at
                        <= now()?.saturating_add(cords_identity::STATEMENT_CLOCK_SKEW_SECONDS),
                "invalid channel device revocation"
            );
        }
        Ok(records)
    }
    /// Permanently revoke this device using its account root; local history remains readable.
    /// # Errors
    /// Returns an error if the root statement or persistent server transition is rejected.
    pub async fn revoke_device(&mut self) -> Result<()> {
        self.flush().await?;
        if self.durable.revoked {
            return Ok(());
        }
        let request = RevocationRequest {
            record: self.identity.revoke(now()?)?,
            idempotency_key: id(),
        };
        self.queue("/api/v1/devices/revoke".into(), request, "revoke", "")
            .await?;
        Ok(())
    }
    async fn change_member(
        &mut self,
        route: &str,
        device: &str,
        action: RosterAction,
    ) -> Result<()> {
        self.ensure_session().await?;
        self.flush().await?;
        self.sync_route(route).await?;
        if self.durable.reserved_roster.is_none() {
            self.queue(
                format!("/api/v1/channels/{route}/roster-requests"),
                RosterRequest {
                    action,
                    target_device_id: device.into(),
                    idempotency_key: id(),
                },
                "roster",
                route,
            )
            .await?;
        }
        let (reserved_route, operation) = self
            .durable
            .reserved_roster
            .clone()
            .context("missing reserved roster operation")?;
        ensure!(
            reserved_route == route
                && operation.target.authorization.value.device_id == device
                && operation.action == action,
            "finish the previously approved roster operation before adding another device"
        );
        self.observe_contact(&operation.target)?;
        let current_epoch = self.crypto.epoch(route)?;
        if operation.base_epoch < current_epoch {
            self.durable.reserved_roster = None;
            self.persist(&[], &[]).await?;
            anyhow::bail!("Roster reservation belongs to an earlier MLS epoch");
        }
        ensure!(
            operation.base_epoch == current_epoch,
            "MLS epoch differs from server epoch"
        );
        let commit = if action == RosterAction::Add {
            let package = decode(&operation.key_package)?;
            ConversationCrypto::validate_key_package(
                &package,
                device,
                &decode(&operation.target.mls_binding.value.mls_public_key)?,
            )?;
            self.crypto.add(route, &package)?
        } else {
            cords_crypto::conversation::Commit {
                commit: self.crypto.remove(route, device)?,
                welcome: Vec::new(),
            }
        };
        let binding = self.identity.sign_device(GroupBinding {
            version: 1,
            server_id: self.durable.server_id.clone(),
            channel_id: route.into(),
            creator_device_id: self.identity.authorization.value.device_id.clone(),
            group_id: route.into(),
        })?;
        self.queue(
            format!("/api/v1/channels/{route}/commits"),
            CommitUpload {
                operation_id: operation.operation_id,
                base_epoch: operation.base_epoch,
                commit: encode(commit.commit),
                welcome: encode(commit.welcome),
                binding,
                idempotency_key: id(),
            },
            "commit",
            route,
        )
        .await?;
        self.validate_roster(route).await?;
        self.persist(&[], &[]).await?;
        self.sync_route(route).await?;
        Ok(())
    }
    /// # Errors
    /// Returns an error on invalid trust or protocol state, unavailable transport, or failed authenticated storage. Reload durable state after a failed operation.
    pub async fn join_channel(&mut self, route: &str) -> Result<()> {
        self.ensure_session().await?;
        let channel = self.fetch_channel(route).await?;
        self.initialize_channel(&channel).await?;
        if channel.confidentiality_mode == ConfidentialityMode::Public && !channel.locally_archived
        {
            self.sync_route(route).await?;
        }
        Ok(())
    }

    // Local setup for a server-authorized channel, never a membership grant.
    async fn initialize_channel(&mut self, channel: &Channel) -> Result<()> {
        let route = channel.channel_id.as_str();
        if channel.locally_archived {
            return Ok(());
        }
        let rejoining = self
            .durable
            .cursors
            .get(route)
            .zip(channel.joined_sequence)
            .is_some_and(|(cursor, joined)| joined > *cursor);
        if self.durable.cursors.contains_key(route) && !rejoining {
            return Ok(());
        }
        if channel.confidentiality_mode == ConfidentialityMode::Public {
            self.durable.cursors.entry(route.into()).or_insert(0);
            self.persist(&[], &[]).await?;
            return Ok(());
        }
        let welcome: Welcome = self
            .get(&format!("/api/v1/channels/{route}/welcome"))
            .await?;
        if rejoining {
            ensure!(
                self.role_policy_version() == Some(1)
                    && channel.joined_sequence == Some(welcome.sequence),
                "invalid fresh enrollment boundary"
            );
            let replacement = self.crypto.rejoin(route, &decode(&welcome.welcome)?)?;
            let previous = std::mem::replace(&mut self.crypto, replacement);
            if let Err(error) = self.validate_roster(route).await {
                self.crypto = previous;
                return Err(error);
            }
        } else {
            self.crypto.join(route, &decode(&welcome.welcome)?)?;
        }
        self.validate_roster(route).await?;
        self.durable.cursors.insert(route.into(), welcome.sequence);
        self.persist(&[], &[]).await?;
        Ok(())
    }
    /// # Errors
    /// Returns an error on invalid trust or protocol state, unavailable transport, or failed authenticated storage. Reload durable state after a failed operation.
    pub async fn send(&mut self, route: &str, body: &str) -> Result<String> {
        let message_id = self.stage_send(route, body).await?;
        self.flush().await?;
        Ok(message_id)
    }

    /// Transfer a draft into the sealed outbox without transmitting that draft.
    ///
    /// # Errors
    /// Returns an error before recording the draft if validation, synchronization,
    /// or authenticated storage fails. Reload durable state on error.
    pub async fn stage_send(&mut self, route: &str, body: &str) -> Result<String> {
        self.stage_send_with_attachments(route, body, Vec::new())
            .await
    }

    /// Stage an application message using completed attachment descriptors.
    ///
    /// # Errors
    /// Returns an error on validation, synchronization or durable storage failure.
    pub async fn stage_send_with_attachments(
        &mut self,
        route: &str,
        body: &str,
        attachments: Vec<cords_protocol::attachments::AttachmentDescriptorV1>,
    ) -> Result<String> {
        self.stage_composer_message(route, body, attachments, None)
            .await
    }

    /// Record the outgoing message and consume its matching composer draft in one transaction.
    /// # Errors
    /// Returns an error on validation, synchronization or durable storage failure.
    pub async fn stage_composer_message(
        &mut self,
        route: &str,
        body: &str,
        attachments: Vec<cords_protocol::attachments::AttachmentDescriptorV1>,
        revision: Option<&str>,
    ) -> Result<String> {
        self.stage_application(route, body, attachments, revision, None)
            .await
    }

    async fn stage_application(
        &mut self,
        route: &str,
        body: &str,
        attachments: Vec<cords_protocol::attachments::AttachmentDescriptorV1>,
        revision: Option<&str>,
        action: Option<&interactions::Action>,
    ) -> Result<String> {
        if !attachments.is_empty() {
            self.require_attachment_support()?;
        }
        self.ensure_session().await?;
        self.flush().await?;
        self.sync_route(route).await?;
        if let Some(action) = action {
            self.check_action(route, action).await?;
        }
        let channel = self.fetch_channel(route).await?;
        ensure!(
            !channel.locally_archived,
            "CHANNEL_RETIRED: archived channels are read-only"
        );
        ensure!(
            !channel.requires_public_acknowledgement,
            "PUBLIC_ACKNOWLEDGEMENT_REQUIRED: future messages will not be end-to-end encrypted"
        );
        ensure!(body.len() <= MAX_TEXT, "message exceeds text limit");
        ensure!(attachments.len() <= 8, "too many message attachments");
        let attachment_references = attachments
            .iter()
            .map(
                |descriptor| cords_protocol::attachments::AttachmentReferenceV1 {
                    object_id: descriptor.object_id,
                    server_id: descriptor.server_id.clone(),
                },
            )
            .collect();
        let message = Message {
            schema_version: 1,
            message_id: id(),
            sender_account_id: self.identity.authorization.value.account_id.clone(),
            sender_device_id: self.identity.authorization.value.device_id.clone(),
            client_timestamp: now()?,
            attachments,
            event_kind: if action.is_some() {
                cords_protocol::interactions::KIND
            } else {
                "message.create"
            }
            .into(),
            body: body.into(),
        };
        let session = self
            .durable
            .session
            .as_ref()
            .context("missing membership")?;
        let mut request = EventUpload {
            protocol_version: 1,
            event_id: id(),
            route_kind: "channel".into(),
            route_id: route.into(),
            sender_member_id: session.membership.value.member_id.clone(),
            sender_device_id: message.sender_device_id.clone(),
            client_created_at: message.client_timestamp,
            content_encoding: "mls.application".into(),
            ciphertext: String::new(),
            idempotency_key: id(),
            attachment_references,
            public_message: None,
        };
        if channel.confidentiality_mode == ConfidentialityMode::Public {
            request.content_encoding = "public.signed".into();
            request.public_message = Some(Box::new(self.identity.sign_device(PublicMessage {
                version: 1,
                server_id: self.durable.server_id.clone(),
                channel_id: route.into(),
                event_id: request.event_id.clone(),
                idempotency_key: request.idempotency_key.clone(),
                contact: self.identity.contact(&self.crypto.public_key())?,
                membership: session.membership.clone(),
                message: message.clone(),
            })?));
        } else {
            request.ciphertext = encode(
                self.crypto
                    .encrypt(route, &Zeroizing::new(serde_json::to_vec(&message)?))?,
            );
        }
        self.durable
            .own_events
            .insert(request.event_id.clone(), message.message_id.clone());
        self.durable.last_upload = Some(request.clone());
        let key = self.outgoing_key(route, &message.message_id);
        self.durable.outgoing.insert(key, OutgoingState::Pending);
        self.durable.pending = Some(Pending {
            path: format!("/api/v1/routes/{route}/events"),
            body: serde_json::to_value(&request)?,
            kind: "application".into(),
            route: route.into(),
        });
        self.persist_with_composer_handoff(
            &[(route.into(), 0, message.clone())],
            &[],
            revision.map(|revision| (route, revision)),
        )
        .await?;
        crash_boundary("outbox_persisted", "application");
        Ok(message.message_id)
    }

    /// Record a completed background upload in its original server scope.
    ///
    /// # Errors
    /// Fails if the server is untracked, permission was lost, MLS changed, or durable recording failed.
    pub async fn stage_uploaded_message(
        &mut self,
        server: &str,
        route: &str,
        body: &str,
        attachments: Vec<cords_protocol::attachments::AttachmentDescriptorV1>,
    ) -> Result<()> {
        self.stage_uploaded_composer_message(server, route, body, attachments, None)
            .await
    }

    /// Record a completed transfer and consume its matching draft in the originating server.
    /// # Errors
    /// Fails if the server is untracked, permission was lost, MLS changed, or storage failed.
    pub async fn stage_uploaded_composer_message(
        &mut self,
        server: &str,
        route: &str,
        body: &str,
        attachments: Vec<cords_protocol::attachments::AttachmentDescriptorV1>,
        revision: Option<&str>,
    ) -> Result<()> {
        if self.durable.server_id == server {
            self.stage_composer_message(route, body, attachments, revision)
                .await?;
            return Ok(());
        }
        ensure!(
            self.background_foreground.is_none(),
            "server scope already active"
        );
        let target = self
            .durable
            .servers
            .get(server)
            .cloned()
            .context("server not tracked")?;
        let foreground = self.active_snapshot()?;
        self.activate_snapshot(target)?;
        self.background_foreground = Some(Box::new(foreground));
        let result = self
            .stage_composer_message(route, body, attachments, revision)
            .await;
        // The staged write retains foreground selection. Reload both snapshots
        // before any other account command and after partial failures.
        self.reload().await?;
        result.map(|_| ())
    }
    /// # Errors
    /// Returns an error on invalid trust or protocol state, unavailable transport, or failed authenticated storage. Reload durable state after a failed operation.
    pub async fn retry_last(&mut self) -> Result<RouteEvent> {
        self.ensure_session().await?;
        let request = self
            .durable
            .last_upload
            .clone()
            .context("no previous upload")?;
        let event = self
            .post(
                &format!("/api/v1/routes/{}/events", request.route_id),
                &request,
                true,
            )
            .await?;
        self.record_application_acceptance(&request, &event, false)
            .await?;
        Ok(event)
    }

    fn outgoing_key(&self, route: &str, message: &str) -> String {
        format!("{}/{route}/{message}", self.durable.server_id)
    }

    async fn record_application_acceptance(
        &mut self,
        upload: &EventUpload,
        event: &RouteEvent,
        clear_pending: bool,
    ) -> Result<()> {
        ensure!(
            event.server_sequence > 0 && canonical(&event.envelope)? == canonical(upload)?,
            "relay receipt does not match the outgoing event"
        );
        let id = self
            .durable
            .own_events
            .get(&upload.event_id)
            .context("outgoing event is missing its local message")?;
        let message = self.cached_message(&upload.route_id, id).await?;
        let key = self.outgoing_key(&upload.route_id, id);
        self.durable.outgoing.remove(&key);
        if clear_pending {
            self.durable.pending = None;
        }
        // The upload receipt identifies this event only. Advancing the
        // history cursor here would skip concurrent messages before it.
        self.persist(
            &[(upload.route_id.clone(), event.server_sequence, message)],
            &[],
        )
        .await
    }
    async fn accept_public_event(&mut self, route: &str, event: &RouteEvent) -> Result<Message> {
        let signed = event
            .envelope
            .public_message
            .as_ref()
            .context("missing signed public message")?;
        signed.validate(&self.durable.server_id, route, &self.durable.server_key)?;
        let v = &signed.value;
        ensure!(
            event.envelope.protocol_version == 1
                && event.envelope.route_kind == "channel"
                && event.envelope.content_encoding == "public.signed"
                && event.envelope.ciphertext.is_empty()
                && v.event_id == event.envelope.event_id
                && v.idempotency_key == event.envelope.idempotency_key
                && v.membership.value.member_id == event.envelope.sender_member_id
                && v.message.sender_device_id == event.envelope.sender_device_id
                && v.message.client_timestamp == event.envelope.client_created_at
                && v.message
                    .matches_attachments(&event.envelope.attachment_references),
            "invalid public envelope binding"
        );
        self.observe_contact(&v.contact)?;
        let own = self.durable.own_events.get(&event.envelope.event_id);
        let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM message_cache WHERE server_id=?1 AND route_id=?2 AND message_id=?3)")
                        .bind(&self.durable.server_id).bind(route).bind(&v.message.message_id).fetch_one(self.store.pool()).await?;
        ensure!(
            !exists || own == Some(&v.message.message_id),
            "replayed public message identifier"
        );
        if let Some(own) = own {
            ensure!(
                canonical(&self.cached_message(route, own).await?)? == canonical(&v.message)?,
                "altered own public message"
            );
        }
        self.durable
            .cursors
            .insert(route.into(), event.server_sequence);
        self.persist(
            &[(route.into(), event.server_sequence, v.message.clone())],
            std::slice::from_ref(event),
        )
        .await?;
        Ok(v.message.clone())
    }
    /// # Errors
    /// Returns an error on invalid trust or protocol state, unavailable transport, or failed authenticated storage. Reload durable state after a failed operation.
    #[allow(clippy::too_many_lines)] // Apply an ordered MLS/public stream with atomic cursor/cache persistence.
    pub async fn sync_route(&mut self, route: &str) -> Result<SyncResult> {
        let channel = self.fetch_channel(route).await?;
        if channel.locally_archived {
            return Ok(SyncResult {
                fetched: 0,
                loaded_routes: Vec::new(),
                messages: Vec::new(),
                message_routes: Vec::new(),
            });
        }
        self.initialize_channel(&channel).await?;
        let mut fetched = 0;
        let mut messages = Vec::new();
        loop {
            let after = *self
                .durable
                .cursors
                .get(route)
                .context("channel history initialization is unavailable")?;
            let path = format!("/api/v1/routes/{route}/events?after={after}");
            let session = self.durable.session.as_ref().context("not authenticated")?;
            let events: Vec<RouteEvent> = Self::response(
                self.active_http()
                    .get(format!("{}{path}", self.durable.origin))
                    .header(
                        cords_protocol::interactions::READER_HEADER,
                        cords_protocol::interactions::FEATURE,
                    )
                    .bearer_auth(&session.token)
                    .send()
                    .await?,
            )
            .await?;
            if events.is_empty() {
                break;
            }
            for event in events {
                let cursor = *self.durable.cursors.get(route).context("missing cursor")?;
                if event.server_sequence <= cursor {
                    continue;
                }
                ensure!(
                    event.server_sequence == cursor + 1 && event.envelope.route_id == route,
                    "CORDS_MLS_EPOCH_GAP"
                );
                if channel.confidentiality_mode == ConfidentialityMode::Public {
                    messages.push(self.accept_public_event(route, &event).await?);
                    fetched += 1;
                    continue;
                }
                ensure!(
                    event.envelope.public_message.is_none()
                        && matches!(
                            event.envelope.content_encoding.as_str(),
                            "mls.application" | "mls.commit"
                        ),
                    "encrypted channel received non-MLS data"
                );
                if let Some(own) = self
                    .durable
                    .own_events
                    .get(&event.envelope.event_id)
                    .cloned()
                {
                    if own == "commit" {
                        self.durable
                            .cursors
                            .insert(route.into(), event.server_sequence);
                        self.persist(&[], std::slice::from_ref(&event)).await?;
                    } else {
                        let message = self.cached_message(route, &own).await?;
                        self.durable
                            .cursors
                            .insert(route.into(), event.server_sequence);
                        self.persist(
                            &[(route.into(), event.server_sequence, message)],
                            std::slice::from_ref(&event),
                        )
                        .await?;
                    }
                } else {
                    let result = self
                        .crypto
                        .process(route, &decode(&event.envelope.ciphertext)?)?;
                    let mut saved = Vec::new();
                    match result {
                        Processed::Application {
                            device_id,
                            plaintext,
                        } => {
                            let message: Message = serde_json::from_slice(&plaintext)?;
                            ensure!(
                                message.valid_content()
                                    && uuid::Uuid::parse_str(&message.message_id).is_ok()
                                    && message.body.len() <= MAX_TEXT
                                    && message.sender_device_id == device_id
                                    && event.envelope.sender_device_id == device_id
                                    && message
                                        .matches_attachments(&event.envelope.attachment_references),
                                "invalid encrypted message identity"
                            );
                            let epoch = self.crypto.epoch(route)?;
                            let channel: Channel = self
                                .get(&format!("/api/v1/channels/{route}?epoch={epoch}"))
                                .await?;
                            let sender = channel
                                .members
                                .iter()
                                .find(|c| c.authorization.value.device_id == device_id)
                                .context("sender is not authorized")?;
                            self.observe_contact(sender)?;
                            ensure!(
                                message.sender_account_id == sender.authorization.value.account_id,
                                "sender account mismatch"
                            );
                            let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM message_cache WHERE server_id=?1 AND route_id=?2 AND message_id=?3)")
                                .bind(&self.durable.server_id).bind(route).bind(&message.message_id).fetch_one(self.store.pool()).await?;
                            ensure!(!exists, "duplicate encrypted message identifier");
                            saved.push((route.into(), event.server_sequence, message.clone()));
                            messages.push(message);
                        }
                        Processed::Commit => {
                            self.validate_roster(route).await?;
                        }
                    }
                    self.durable
                        .cursors
                        .insert(route.into(), event.server_sequence);
                    self.persist(&saved, std::slice::from_ref(&event)).await?;
                }
                fetched += 1;
            }
        }
        Ok(SyncResult {
            fetched,
            loaded_routes: vec![route.to_owned()],
            message_routes: vec![route.to_owned(); messages.len()],
            messages,
        })
    }
    /// # Errors
    /// Returns an error on invalid trust or protocol state, unavailable transport, or failed authenticated storage. Reload durable state after a failed operation.
    pub async fn synchronize(&mut self) -> Result<SyncResult> {
        let result = self.synchronize_current_transport().await;
        if let Err(error) = &result
            && transport_connect_error(error)
            && self
                .durable
                .tls_rotation_pins
                .contains_key(&self.durable.origin)
        {
            let origin = ServerOrigin::parse(&self.durable.origin)?;
            self.recover_pinned_tls(&origin)
                .await
                .context("The HTTPS key changed or could not be verified")?;
            return self.synchronize_current_transport().await;
        }
        result
    }

    async fn synchronize_current_transport(&mut self) -> Result<SyncResult> {
        if self.durable.admission_state == "pending" {
            self.request_admission().await?;
        }
        if matches!(
            self.durable.admission_state.as_str(),
            "pending" | "rejected"
        ) {
            return Ok(SyncResult {
                fetched: 0,
                loaded_routes: Vec::new(),
                messages: Vec::new(),
                message_routes: Vec::new(),
            });
        }
        self.ensure_session().await?;
        self.flush().await?;
        // A crash between the reservation receipt and staging the commit leaves
        // no outbox entry. Complete that reservation before choosing another target.
        if let Some((route, operation)) = self.durable.reserved_roster.clone() {
            self.change_member(
                &route,
                &operation.target.authorization.value.device_id,
                operation.action,
            )
            .await?;
        }
        // Discover retirement and successors even when this device was offline for the notice.
        let current_actions = if self.role_policy_version() == Some(1) {
            Some(self.effective_actions(None).await?)
        } else {
            None
        };
        let channels = self.channels().await?;
        let current = now()?;
        if self
            .durable
            .profile_refresh
            .get(&self.durable.server_id)
            .is_none_or(|time| current >= time.saturating_add(30))
        {
            self.members().await?;
        }
        // Synchronize readable channels automatically, including newly visible
        // public channels and MLS welcomes granted by an authorized committer.
        // Keep inaccessible cursors/keys sealed for archives, never poll them.
        let routes: Vec<_> = channels
            .into_iter()
            .map(|channel| channel.channel_id)
            .collect();
        let mut result = SyncResult {
            fetched: 0,
            loaded_routes: Vec::new(),
            messages: Vec::new(),
            message_routes: Vec::new(),
        };
        for route in routes {
            let next = self.sync_route(&route).await?;
            result.fetched += next.fetched;
            result.loaded_routes.extend(next.loaded_routes);
            result.messages.extend(next.messages);
            result.message_routes.extend(next.message_routes);
            let channel = self.fetch_channel(&route).await?;
            if channel.locally_archived {
                continue;
            }
            let scoped_actions = if current_actions
                .as_ref()
                .is_some_and(|actions| actions.active)
            {
                Some(self.effective_actions(Some(&route)).await?)
            } else {
                None
            };
            if channel.confidentiality_mode == ConfidentialityMode::Public {
                continue;
            }
            let manage = self.durable.session.as_ref().is_some_and(|session| {
                session
                    .membership
                    .value
                    .capabilities
                    .iter()
                    .any(|cap| cap == "channel.manage")
            });
            let can_commit = if let Some(actions) = scoped_actions {
                actions
                    .permissions
                    .contains(&cords_protocol::roles::Permission::CommitMls)
            } else {
                channel.creator_device_id == self.identity.authorization.value.device_id || manage
            };
            if can_commit {
                let removals = self.pending_removals(&route).await?;
                let mut targets = std::collections::BTreeSet::new();
                for removal in removals {
                    let device = match removal {
                        PolicyRemoval::Revocation(record) => record.value.revoked_device_id,
                        PolicyRemoval::Account { device_id, .. }
                        | PolicyRemoval::ServerPolicy { device_id, .. } => device_id,
                    };
                    targets.insert(device);
                }
                for target in targets {
                    self.remove_member(&route, &target).await?;
                }
            }
        }
        Ok(result)
    }
    async fn reconcile_live(&mut self) -> Result<SyncResult> {
        let result = self.synchronize().await?;
        if self.supports_direct() && self.feature(cords_protocol::direct::HEADS) {
            let background = self.background_foreground.is_some();
            let server = self.durable.server_id.clone();
            let incomplete = self.sync_inbox(true).await.is_err();
            // Reload on a failed persist can end a temporary server scope.
            ensure!(
                background == self.background_foreground.is_some(),
                "Direct sync scope changed"
            );
            if incomplete {
                self.durable.direct.incomplete.insert(server);
            } else {
                self.durable.direct.incomplete.remove(&server);
            }
        }
        Ok(result)
    }
    /// Synchronize one tracked server without changing the foreground selection.
    /// Work is bounded so an unavailable server cannot indefinitely starve peers.
    /// Every durable write retains the original selection, including crash recovery.
    /// # Errors
    /// Rejects archived/unknown servers, concurrent scopes, protocol errors and
    /// timeouts. Failed work is reloaded from authenticated durable storage.
    pub async fn synchronize_server(&mut self, server_id: &str) -> Result<SyncResult> {
        ensure!(!self.durable.burned, "identity has been burned");
        ensure!(
            self.background_foreground.is_none(),
            "server synchronization scope is already active"
        );
        if self.durable.server_id == server_id {
            let result = tokio::time::timeout(Duration::from_secs(30), self.reconcile_live())
                .await
                .context("Server synchronization exceeded 30 seconds")
                .and_then(std::convert::identity);
            if result.is_err() {
                self.reload()
                    .await
                    .context("Could not recover after synchronization failure")?;
            }
            return result;
        }
        let target = self
            .durable
            .servers
            .get(server_id)
            .cloned()
            .context("server not tracked")?;
        let foreground = self.active_snapshot()?;
        self.activate_snapshot(target)?;
        self.background_foreground = Some(Box::new(foreground));
        let outcome = tokio::time::timeout(Duration::from_secs(30), self.reconcile_live())
            .await
            .context("Server synchronization exceeded 30 seconds")
            .and_then(std::convert::identity);
        if outcome.is_err() {
            // A cancelled HTTP or SQLite future may have made partial durable
            // progress. Reload before exposing this account to another operation.
            let recovery = self.reload().await;
            self.background_foreground = None;
            recovery.context("Could not recover after background synchronization failure")?;
        } else {
            self.durable
                .servers
                .insert(server_id.to_owned(), self.active_snapshot()?);
            let foreground = self
                .background_foreground
                .take()
                .context("missing foreground selection")?;
            self.activate_snapshot(*foreground)?;
            self.persist(&[], &[]).await?;
        }
        outcome
    }
    async fn cached_message(&self, route: &str, message: &str) -> Result<Message> {
        self.cached_message_for_server(&self.durable.server_id, route, message)
            .await
    }
    async fn cached_message_for_server(
        &self,
        server: &str,
        route: &str,
        message: &str,
    ) -> Result<Message> {
        let sealed: Vec<u8> = sqlx::query_scalar(
            "SELECT sealed FROM message_cache WHERE server_id=?1 AND route_id=?2 AND message_id=?3",
        )
        .bind(server)
        .bind(route)
        .bind(message)
        .fetch_one(self.store.pool())
        .await?;
        self.open_cached_message(server, route, message, &sealed)
    }

    async fn cached_batch(
        &self,
        server: &str,
        route: &str,
        batch: &[(String, i64)],
    ) -> Result<BTreeMap<String, Vec<u8>>> {
        let mut query = sqlx::QueryBuilder::<sqlx::Sqlite>::new(
            "SELECT message_id,sealed FROM message_cache WHERE server_id=",
        );
        query
            .push_bind(server)
            .push(" AND route_id=")
            .push_bind(route)
            .push(" AND message_id IN (");
        let mut list = query.separated(",");
        for (id, _) in batch {
            list.push_bind(id);
        }
        query.push(")");
        Ok(query
            .build_query_as()
            .fetch_all(self.store.pool())
            .await?
            .into_iter()
            .collect())
    }

    fn open_cached_message(
        &self,
        server: &str,
        route: &str,
        message: &str,
        sealed: &[u8],
    ) -> Result<Message> {
        Ok(serde_json::from_slice(&protection::open(
            &self.key,
            format!(
                "{}/cache/{}/{route}/{message}/v2",
                self.installation, server
            )
            .as_bytes(),
            sealed,
        )?)?)
    }
    /// # Errors
    /// Returns an error on invalid trust or protocol state, unavailable transport, or failed authenticated storage. Reload durable state after a failed operation.
    pub async fn history(&self, route: &str) -> Result<Vec<Message>> {
        self.history_for_server(&self.durable.server_id, route)
            .await
    }
    /// Read a bounded window ending at an inclusive message ID, or the latest
    /// cached message when `end` is absent. Ordering matches server delivery,
    /// with message IDs breaking sequence ties. Only this server/route is read.
    ///
    /// # Errors
    /// Rejects limits outside 1..=300, unavailable anchors, database failures,
    /// and any message that fails authenticated local-cache decryption.
    pub async fn history_window(
        &self,
        route: &str,
        end: Option<&str>,
        limit: u32,
    ) -> Result<HistoryWindow> {
        ensure!((1..=300).contains(&limit), "History limit must be 1 to 300");
        let server = &self.durable.server_id;
        let hidden = self.hidden_actions(server, route);
        let sequence: Option<i64> = if let Some(anchor) = end {
            ensure!(
                !hidden.is_some_and(|set| set.contains(anchor)),
                "Invalid message anchor"
            );
            Some(sqlx::query_scalar(
                "SELECT sequence FROM message_cache WHERE server_id=?1 AND route_id=?2 AND message_id=?3",
            ).bind(server).bind(route).bind(anchor).fetch_optional(self.store.pool()).await?
                .context("History anchor is unavailable in this conversation")?)
        } else {
            None
        };
        // Stream identifiers only, stopping after enough visible messages.
        // No plaintext action type or target column is needed in SQLite.
        let mut rows: Vec<(String, i64)> = Vec::new();
        let mut has_newer = false;
        {
            let mut ids = sqlx::query_as::<_, (String, i64)>(
                "SELECT message_id,sequence FROM message_cache WHERE server_id=?1 AND route_id=?2
                 AND (?3 IS NULL OR (sequence=0,sequence,message_id)<=(?3=0,?3,?4))
                 ORDER BY (sequence=0) DESC,sequence DESC,message_id DESC",
            )
            .bind(server)
            .bind(route)
            .bind(sequence)
            .bind(end)
            .fetch(self.store.pool());
            while let Some(row) = ids.next().await {
                let row = row?;
                if !hidden.is_some_and(|set| set.contains(&row.0)) {
                    rows.push(row);
                }
                if rows.len() > limit as usize {
                    break;
                }
            }
        }
        if let Some(sequence) = sequence {
            let mut ids = sqlx::query_scalar::<_, String>(
                "SELECT message_id FROM message_cache WHERE server_id=?1 AND route_id=?2
                 AND (sequence=0,sequence,message_id)>(?3=0,?3,?4)",
            )
            .bind(server)
            .bind(route)
            .bind(sequence)
            .bind(end)
            .fetch(self.store.pool());
            while let Some(id) = ids.next().await {
                let id = id?;
                if !hidden.is_some_and(|set| set.contains(&id)) {
                    has_newer = true;
                    break;
                }
            }
        }
        let has_older = rows.len() > limit as usize;
        rows.truncate(limit as usize);
        rows.reverse();
        let mut messages = Vec::with_capacity(rows.len());
        let mut outgoing = BTreeMap::new();
        let mut decorations = BTreeMap::new();
        // Read only the selected identifiers, in bounded batches. The IN
        // query does not define display order. Bind every ciphertext to its
        // original cache context before applying edits or other decorations.
        for batch in rows.chunks(32) {
            let mut sealed = self.cached_batch(server, route, batch).await?;
            for (id, sequence) in batch {
                let ciphertext = sealed.remove(id).context("Missing cached message")?;
                let raw = self.open_cached_message(server, route, id, &ciphertext)?;
                let (message, meta) = self.present(server, route, raw).await?;
                decorations.insert(id.clone(), meta);
                if message.sender_device_id == self.identity.authorization.value.device_id {
                    let state = if *sequence > 0 {
                        OutgoingState::Accepted
                    } else {
                        self.durable
                            .outgoing
                            .get(&self.outgoing_key(route, id))
                            .copied()
                            .unwrap_or(OutgoingState::Uncertain)
                    };
                    outgoing.insert(id.clone(), state);
                }
                messages.push(message);
            }
        }
        Ok(HistoryWindow {
            decorations,
            messages,
            outgoing,
            has_older,
            has_newer,
        })
    }
    async fn history_for_server(&self, server: &str, route: &str) -> Result<Vec<Message>> {
        let ids: Vec<String> = sqlx::query_scalar(
            "SELECT message_id FROM message_cache WHERE server_id=?1 AND route_id=?2 ORDER BY sequence,message_id",
        )
        .bind(server)
        .bind(route)
        .fetch_all(self.store.pool())
        .await?;
        let mut messages = Vec::new();
        let hidden = self.hidden_actions(server, route);
        for id in ids {
            if hidden.is_some_and(|set| set.contains(&id)) {
                continue;
            }
            let raw = self.cached_message_for_server(server, route, &id).await?;
            messages.push(self.present(server, route, raw).await?.0);
        }
        Ok(messages)
    }
    /// # Errors
    /// Returns an error on invalid trust or protocol state, unavailable transport, or failed authenticated storage. Reload durable state after a failed operation.
    pub async fn notifications(
        &mut self,
    ) -> Result<(
        tokio::task::JoinHandle<()>,
        tokio::sync::mpsc::Receiver<Notification>,
    )> {
        self.ensure_session().await?;
        self.notification_connection(&self.durable.server_id)?
            .context("no current session for WebSocket notifications")?
            .await
    }

    /// Prepare an owned WSS connection for an admitted server without switching
    /// the foreground or borrowing the vault during the network handshake.
    /// A missing or expired session requires normal HTTPS synchronization first.
    ///
    /// # Errors
    /// Returns an error if the clock or WebSocket request is invalid.
    pub fn notification_connection(
        &self,
        server_id: &str,
    ) -> Result<
        Option<
            impl Future<
                Output = Result<(
                    tokio::task::JoinHandle<()>,
                    tokio::sync::mpsc::Receiver<Notification>,
                )>,
            > + use<>,
        >,
    > {
        if self.durable.burned || self.durable.revoked {
            return Ok(None);
        }
        let (origin, admission, session) = if self.durable.server_id == server_id {
            (
                &self.durable.origin,
                &self.durable.admission_state,
                &self.durable.session,
            )
        } else if let Some(server) = self.durable.servers.get(server_id) {
            (&server.origin, &server.admission_state, &server.session)
        } else {
            return Ok(None);
        };
        let renewal_time = now()?.saturating_add(5);
        let Some(session) = session
            .as_ref()
            .filter(|session| session.expires_at > renewal_time)
        else {
            return Ok(None);
        };
        if admission != "active" || origin.is_empty() {
            return Ok(None);
        }
        let url = format!("{}/api/v1/events", origin.replacen("https://", "wss://", 1));
        let mut request = url.into_client_request()?;
        request.headers_mut().insert(
            "authorization",
            format!("Bearer {}", session.token).parse()?,
        );
        request
            .headers_mut()
            .insert("sec-websocket-protocol", WS_PROTOCOL.parse()?);
        Ok(Some(Self::connect_notifications(
            request,
            self.tls_for(origin),
        )))
    }

    async fn connect_notifications(
        request: tokio_tungstenite::tungstenite::handshake::client::Request,
        tls: Arc<rustls::ClientConfig>,
    ) -> Result<(
        tokio::task::JoinHandle<()>,
        tokio::sync::mpsc::Receiver<Notification>,
    )> {
        let mut socket_config =
            tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default();
        socket_config.max_message_size = Some(4096);
        socket_config.max_frame_size = Some(4096);
        let (mut socket, response) = connect_async_tls_with_config(
            request,
            Some(socket_config),
            false,
            Some(Connector::Rustls(tls)),
        )
        .await?;
        ensure!(
            response
                .headers()
                .get("sec-websocket-protocol")
                .is_some_and(|v| v == WS_PROTOCOL),
            "WebSocket subprotocol not negotiated"
        );
        let (send, receive) = tokio::sync::mpsc::channel(32);
        let task = tokio::spawn(async move {
            loop {
                let frame = tokio::select! {
                    () = send.closed() => break,
                    frame = tokio::time::timeout(Duration::from_secs(45), socket.next()) => match frame {
                        Ok(Some(frame)) => frame,
                        _ => break,
                    },
                };
                match frame {
                    Ok(SocketMessage::Binary(bytes)) => {
                        if bytes.len() > 4096 {
                            break;
                        }
                        let mut decoder = minicbor::Decoder::new(&bytes);
                        let valid = (|| -> Result<()> {
                            ensure!(
                                decoder.array()? == Some(4)
                                    && decoder.u16()? == 1
                                    && decoder.str()? == "route.advanced",
                                "invalid notification"
                            );
                            decoder.str()?;
                            decoder.u64()?;
                            ensure!(
                                decoder.position() == bytes.len(),
                                "trailing notification bytes"
                            );
                            Ok(())
                        })();
                        if valid.is_err() {
                            break;
                        }
                        if send.send(Notification::Advanced).await.is_err() {
                            break;
                        }
                    }
                    Ok(SocketMessage::Ping(payload)) => {
                        if socket.send(SocketMessage::Pong(payload)).await.is_err() {
                            break;
                        }
                    }
                    Ok(SocketMessage::Pong(_)) => {}
                    _ => break,
                }
            }
            let _ = send.send(Notification::Disconnected).await;
        });
        Ok((task, receive))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreachable_discovery_preserves_certificate_and_other_failures() {
        use std::io::ErrorKind;
        let discovery = DISCOVERY_NETWORK_ERROR;
        let error = anyhow::Error::from(std::io::Error::from(ErrorKind::NetworkUnreachable))
            .context(discovery);
        assert!(sync_failure(&error).contains("Check your network"));
        let recovery = error.context("The HTTPS key changed or could not be verified");
        assert_eq!(sync_failure(&recovery), format!("{recovery:#}"));
        let certificate = anyhow::anyhow!("invalid peer certificate").context(discovery);
        assert_eq!(sync_failure(&certificate), format!("{certificate:#}"));
    }

    #[tokio::test]
    async fn direct_sync_refusal_omits_url_and_preserves_access_context() -> Result<()> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let url = format!(
            "https://{}/api/v1/role-policy/actions",
            listener.local_addr()?
        );
        drop(listener);
        let client = reqwest::Client::builder()
            .no_proxy()
            .min_tls_version(reqwest::tls::Version::TLS_1_3)
            .timeout(std::time::Duration::from_secs(8))
            .build()?;
        let Err(refusal) = client.get(url).send().await else {
            anyhow::bail!("unexpected response from closed loopback port");
        };
        let error = anyhow::Error::from(refusal);
        assert_eq!(
            sync_failure(&error),
            "Connection refused. Check that the server is running."
        );
        let denied = error.context("Channel access denied");
        assert_eq!(sync_failure(&denied), format!("{denied:#}"));
        Ok(())
    }

    fn migrations() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations/sqlite")
    }
    const PASS: &[u8] = b"independent test installation passphrase";
    #[tokio::test]
    async fn definite_roster_conflict_does_not_block_corrected_requests_after_restart() -> Result<()>
    {
        use cords_protocol::messaging::Membership;
        use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
        use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _};

        let directory = tempfile::tempdir()?;
        let mut client = Client::create(directory.path(), &migrations(), PASS, None).await?;
        let certificate = rcgen::generate_simple_self_signed(["localhost".into()])?;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let origin = format!("https://localhost:{}", listener.local_addr()?.port());
        client.origin_transports.insert(
            origin.clone(),
            server_tls::Transport::from_pem(certificate.cert.pem().as_bytes())?,
        );
        client.durable.origin = origin;
        client.durable.session = Some(Session {
            token: "synthetic transport fixture".into(),
            expires_at: u64::MAX,
            membership: Signed {
                value: Membership {
                    version: 1,
                    server_id: "test-server".into(),
                    member_id: "test-member".into(),
                    account_id: client.status().account_id,
                    device_id: client.status().device_id,
                    generation: 1,
                    issued_at: 0,
                    capabilities: Vec::new(),
                    status: "active".into(),
                },
                signature: String::new(),
            },
        });
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_no_client_auth()
        .with_single_cert(
            vec![certificate.cert.der().clone()],
            PrivateKeyDer::from(PrivatePkcs8KeyDer::from(
                certificate.signing_key.serialize_der(),
            )),
        )?;
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
        let server = tokio::spawn(async move {
            let (socket, _) = listener.accept().await?;
            let mut stream = tokio::io::BufReader::new(acceptor.accept(socket).await?);
            let mut line = String::new();
            stream.read_line(&mut line).await?;
            assert!(line.starts_with("POST /api/v1/channels/route/roster-requests "));
            let mut content_length = 0;
            loop {
                line.clear();
                if stream.read_line(&mut line).await? == 0 || line == "\r\n" {
                    break;
                }
                if let Some(length) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    content_length = length.trim().parse()?;
                }
            }
            let mut request = vec![0; content_length];
            stream.read_exact(&mut request).await?;
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&request)?["target_device_id"],
                "first-device"
            );
            let body = r#"{"code":"CORDS_STATE_CONFLICT"}"#;
            let response = format!(
                "HTTP/1.1 409 Conflict\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.get_mut().write_all(response.as_bytes()).await?;
            stream.get_mut().shutdown().await?;
            Ok::<_, anyhow::Error>(())
        });
        let error = client
            .queue(
                "/api/v1/channels/route/roster-requests".into(),
                RosterRequest {
                    action: RosterAction::Add,
                    target_device_id: "first-device".into(),
                    idempotency_key: id(),
                },
                "roster",
                "route",
            )
            .await
            .unwrap_err();
        assert_eq!(
            error.downcast_ref::<ApiFailure>().unwrap().code,
            "CORDS_STATE_CONFLICT"
        );
        server.await??;
        client.shutdown().await;
        let mut reopened =
            Client::open_existing(directory.path(), &migrations(), PASS, None).await?;
        assert!(reopened.durable.pending.is_none());
        assert!(reopened.flush().await?.is_null());
        Ok(())
    }
    #[tokio::test]
    async fn password_change_is_atomic_and_preserves_account_state() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let other = tempfile::tempdir()?;
        let mut client = Client::create(temp.path(), &migrations(), PASS, None).await?;
        let independent = Client::create(other.path(), &migrations(), PASS, None).await?;
        let independent_id = independent.status().account_id;
        independent.shutdown().await;
        seed_server(&mut client, "retained-pin", "received secret history").await?;
        client
            .save_ui_preferences(serde_json::json!({"displayName":"private nickname"}))
            .await?;
        client.durable.pending = Some(Pending {
            path: "/pending-existing-operation".into(),
            body: serde_json::json!({"idempotency_key":"stable"}),
            kind: "roster".into(),
            route: "same-route".into(),
        });
        client.persist(&[], &[]).await?;
        let before = client.status();
        let key = Zeroizing::new(*client.key);
        let crypto = client.crypto.snapshot()?;
        let sealed: Vec<u8> = sqlx::query_scalar("SELECT sealed FROM client_state")
            .fetch_one(client.store.pool())
            .await?;
        let wrapper: Vec<u8> = sqlx::query_scalar("SELECT wrapped_key FROM installation")
            .fetch_one(client.store.pool())
            .await?;
        let new = b"different account password with enough entropy";
        assert!(
            client
                .change_password(b"incorrect current password", new)
                .await
                .is_err()
        );
        assert!(client.change_password(PASS, b"short").await.is_err());
        sqlx::raw_sql("CREATE TRIGGER refuse_password_change BEFORE UPDATE ON installation BEGIN SELECT RAISE(ABORT,'injected password write failure'); END;").execute(client.store.pool()).await?;
        assert!(client.change_password(PASS, new).await.is_err());
        assert_eq!(
            sqlx::query_scalar::<_, Vec<u8>>("SELECT wrapped_key FROM installation")
                .fetch_one(client.store.pool())
                .await?,
            wrapper
        );
        sqlx::query("DROP TRIGGER refuse_password_change")
            .execute(client.store.pool())
            .await?;
        client.change_password(PASS, new).await?;
        assert!(client.change_password(PASS, new).await.is_err());
        client.change_password(new, new).await?;
        assert_ne!(
            sqlx::query_scalar::<_, Vec<u8>>("SELECT wrapped_key FROM installation")
                .fetch_one(client.store.pool())
                .await?,
            wrapper
        );
        assert_eq!(
            sqlx::query_scalar::<_, Vec<u8>>("SELECT sealed FROM client_state")
                .fetch_one(client.store.pool())
                .await?,
            sealed
        );
        client.shutdown().await;
        assert!(
            Client::open_existing(temp.path(), &migrations(), PASS, None)
                .await
                .is_err()
        );
        let client = Client::open_existing(temp.path(), &migrations(), new, None).await?;
        assert_eq!(client.status().account_id, before.account_id);
        assert_eq!(client.status().device_id, before.device_id);
        assert_eq!(client.status().server_id, before.server_id);
        assert_eq!(client.key.as_ref(), key.as_ref());
        assert_eq!(client.crypto.snapshot()?, crypto);
        assert_eq!(
            client.history("same-route").await?[0].body,
            "received secret history"
        );
        assert_eq!(client.ui_preferences()["displayName"], "private nickname");
        assert_eq!(
            client
                .durable
                .pending
                .as_ref()
                .context("pending request was not preserved")?
                .body["idempotency_key"],
            "stable"
        );
        let independent = Client::open_existing(other.path(), &migrations(), PASS, None).await?;
        assert_eq!(independent.status().account_id, independent_id);
        Ok(())
    }
    async fn seed_server(client: &mut Client, server: &str, body: &str) -> Result<()> {
        client.clear_active_server()?;
        client.durable.server_id = server.into();
        client.durable.origin = "https://127.0.0.1:9".into();
        client.durable.server_key = "unreachable-test-pin".into();
        client.durable.ownership_state = "CLAIMED".into();
        client.durable.ownership_generation = 2;
        client.crypto.create("same-route")?;
        client.durable.cursors.insert("same-route".into(), 1);
        let message = Message {
            schema_version: 1,
            message_id: "same-message".into(),
            sender_account_id: client.status().account_id,
            sender_device_id: client.status().device_id,
            client_timestamp: now()?,
            attachments: Vec::new(),
            event_kind: "message.create".into(),
            body: body.into(),
        };
        client
            .persist(&[("same-route".into(), 1, message)], &[])
            .await
    }
    #[tokio::test]
    async fn history_windows_are_bounded_scoped_ordered_and_authenticated_after_restart()
    -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut client = Client::open(temp.path(), &migrations(), Some(PASS), None).await?;
        seed_server(&mut client, "server-a", "A").await?;
        let message = |id: String, body: &str| Message {
            schema_version: 1,
            message_id: id,
            sender_account_id: client.status().account_id,
            sender_device_id: client.status().device_id,
            client_timestamp: 1,
            attachments: Vec::new(),
            event_kind: "message.create".into(),
            body: body.into(),
        };
        let mut batch: Vec<_> = (0..1001)
            .map(|index| {
                (
                    "history".into(),
                    // Relay sequences start at one. Zero identifies a
                    // local row awaiting proof of server acceptance.
                    index / 2 + 1,
                    message(format!("m{index:04}"), "sealed body"),
                )
            })
            .collect();
        batch.push((
            "other-route".into(),
            0,
            message("foreign-route".into(), "other route"),
        ));
        client.persist(&batch, &[]).await?;
        seed_server(&mut client, "server-b", "B").await?;
        let mut foreign = batch[0].2.clone();
        foreign.message_id = "foreign-server".into();
        client
            .persist(&[("history".into(), 0, foreign)], &[])
            .await?;
        client.select_server("server-a").await?;
        client.shutdown().await;
        let opened = std::time::Instant::now();
        let client = Client::open_existing(temp.path(), &migrations(), PASS, None).await?;
        if std::env::var_os("CORDS_MEASURE_HISTORY").is_some() {
            println!("vault reopen={:?}", opened.elapsed());
            for size in [100, 300] {
                let mut samples = Vec::new();
                for _ in 0..21 {
                    let start = std::time::Instant::now();
                    let window = client.history_window("history", None, size).await?;
                    samples.push(start.elapsed());
                    assert_eq!(window.messages.len(), size as usize);
                }
                samples.sort_unstable();
                println!(
                    "history rows={size} median={:?} p95={:?}",
                    samples[10], samples[19]
                );
            }
        }
        let plan: Vec<String> = sqlx::query(
            "EXPLAIN QUERY PLAN SELECT message_id,sequence FROM message_cache
             WHERE server_id=?1 AND route_id=?2
             AND (?3 IS NULL OR (sequence=0,sequence,message_id)<=(?3=0,?3,?4))
             ORDER BY (sequence=0) DESC,sequence DESC,message_id DESC",
        )
        .bind("server-a")
        .bind("history")
        .bind(Option::<i64>::None)
        .bind(Option::<String>::None)
        .fetch_all(client.store.pool())
        .await?
        .iter()
        .map(|row| sqlx::Row::get(row, "detail"))
        .collect();
        assert!(
            plan.iter()
                .any(|line| line.contains("message_cache_display_order"))
        );
        assert!(!plan.iter().any(|line| line.contains("TEMP B-TREE")));
        let latest = client.history_window("history", None, 100).await?;
        assert_eq!(latest.messages.len(), 100);
        assert_eq!(latest.messages[0].message_id, "m0901");
        assert_eq!(latest.messages[99].message_id, "m1000");
        assert!(latest.has_older && !latest.has_newer);
        let older = client.history_window("history", Some("m0750"), 300).await?;
        assert_eq!(older.messages.len(), 300);
        assert_eq!(older.messages[0].message_id, "m0451");
        assert_eq!(older.messages[299].message_id, "m0750");
        assert!(older.has_older && older.has_newer);
        let mut anchor = "m0000".to_owned();
        for i in 1..=12 {
            let next = client.next_visible_end("history", &anchor, 90).await?;
            assert_eq!(next, format!("m{:04}", (i * 90).min(1000)));
            let page = client.history_window("history", Some(&next), 100).await?;
            assert!(page.messages.iter().any(|m| m.message_id == anchor));
            anchor = next;
        }
        assert!(
            client
                .next_visible_end("history", "foreign-route", 1)
                .await
                .is_err()
        );
        let first = client.history_window("history", Some("m0000"), 300).await?;
        assert_eq!(first.messages.len(), 1);
        assert!(!first.has_older && first.has_newer);
        let legacy_outgoing = client.history_window("other-route", None, 100).await?;
        assert_eq!(
            legacy_outgoing.outgoing.get("foreign-route"),
            Some(&OutgoingState::Uncertain)
        );
        for anchor in ["foreign-route", "foreign-server", "missing"] {
            assert!(
                client
                    .history_window("history", Some(anchor), 100)
                    .await
                    .is_err()
            );
        }
        assert!(client.history_window("history", None, 0).await.is_err());
        assert!(client.history_window("history", None, 301).await.is_err());
        // The next batch must authenticate the selected row, even when
        // the substituted ciphertext belongs to the same server and route.
        sqlx::query("UPDATE message_cache SET sealed=(SELECT sealed FROM message_cache WHERE server_id='server-a' AND route_id='history' AND message_id='m0800') WHERE server_id='server-a' AND route_id='history' AND message_id='m0850'")
            .execute(client.store.pool()).await?;
        assert!(client.history_window("history", None, 300).await.is_err());
        sqlx::query("UPDATE message_cache SET sealed=zeroblob(64) WHERE server_id='server-a' AND route_id='history' AND message_id='m0000'")
            .execute(client.store.pool()).await?;
        assert_eq!(
            client
                .history_window("history", None, 100)
                .await?
                .messages
                .len(),
            100
        );
        assert!(
            client
                .history_window("history", Some("m0000"), 100)
                .await
                .is_err()
        );
        Ok(())
    }
    #[tokio::test]
    async fn background_sync_failure_and_interrupted_writes_preserve_foreground() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut client = Client::open(temp.path(), &migrations(), Some(PASS), None).await?;
        seed_server(&mut client, "foreground", "foreground history").await?;
        seed_server(&mut client, "background", "background history").await?;
        client.select_server("foreground").await?;
        assert!(client.synchronize_server("background").await.is_err());
        assert_eq!(client.status().server_id, "foreground");
        assert!(client.synchronize_server("unknown").await.is_err());
        assert_eq!(client.status().server_id, "foreground");
        let foreground = client.active_snapshot()?;
        let background = client.durable.servers["background"].clone();
        client.activate_snapshot(background)?;
        client.background_foreground = Some(Box::new(foreground));
        // Simulate a durable write before the background operation completes.
        client.persist(&[], &[]).await?;
        client.reload().await?;
        assert!(client.background_foreground.is_none());
        assert_eq!(client.status().server_id, "foreground");
        let foreground = client.active_snapshot()?;
        let background = client.durable.servers["background"].clone();
        client.activate_snapshot(background)?;
        client.background_foreground = Some(Box::new(foreground));
        client.persist(&[], &[]).await?;
        client.shutdown().await;
        let client = Client::open(temp.path(), &migrations(), Some(PASS), None).await?;
        assert_eq!(client.status().server_id, "foreground");
        assert_eq!(
            client.history("same-route").await?[0].body,
            "foreground history"
        );
        assert_eq!(client.servers().len(), 2);
        Ok(())
    }
    #[tokio::test]
    async fn legacy_cache_is_rekeyed_under_the_original_pin_before_server_switching() -> Result<()>
    {
        let temp = tempfile::tempdir()?;
        let mut client = Client::open(temp.path(), &migrations(), Some(PASS), None).await?;
        seed_server(&mut client, "original-pin", "original history").await?;
        let message = Message {
            schema_version: 1,
            message_id: "legacy-message".into(),
            sender_account_id: client.status().account_id,
            sender_device_id: client.status().device_id,
            client_timestamp: now()?,
            attachments: Vec::new(),
            event_kind: "message.create".into(),
            body: "retained legacy encrypted history".into(),
        };
        let context = format!(
            "{}/cache/legacy-route/legacy-message/v1",
            client.installation
        );
        let sealed = protection::seal(
            &client.key,
            context.as_bytes(),
            &serde_json::to_vec(&message)?,
        )?;
        sqlx::query("INSERT INTO message_cache(server_id,route_id,message_id,sequence,sealed) VALUES('','legacy-route','legacy-message',1,?1)")
            .bind(sealed).execute(client.store.pool()).await?;
        client.shutdown().await;
        let client = Client::open(temp.path(), &migrations(), Some(PASS), None).await?;
        assert_eq!(client.history("legacy-route").await?[0].body, message.body);
        let server: String = sqlx::query_scalar(
            "SELECT server_id FROM message_cache WHERE message_id='legacy-message'",
        )
        .fetch_one(client.store.pool())
        .await?;
        assert_eq!(server, "original-pin");
        Ok(())
    }
    #[tokio::test]
    async fn multiserver_cache_restart_local_remove_and_archive_are_isolated() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut client = Client::open(temp.path(), &migrations(), Some(PASS), None).await?;
        seed_server(&mut client, "server-a", "only server A").await?;
        seed_server(&mut client, "server-b", "only server B").await?;
        client.select_server("server-a").await?;
        assert_eq!(client.history("same-route").await?[0].body, "only server A");
        client.shutdown().await;
        let mut client = Client::open(temp.path(), &migrations(), Some(PASS), None).await?;
        assert_eq!(client.servers().len(), 2);
        client.select_server("server-b").await?;
        assert_eq!(client.history("same-route").await?[0].body, "only server B");
        assert!(
            !client
                .remove_server("server-a", true)
                .await?
                .remote_confirmed
        );
        assert_eq!(client.history("same-route").await?[0].body, "only server B");
        let outcome = client.archive_server("server-b").await?;
        assert!(!outcome.remote_confirmed);
        assert!(outcome.warning.is_some());
        assert!(client.status().server_id.is_empty());
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM message_cache")
            .fetch_one(client.store.pool())
            .await?;
        assert_eq!(count, 0);
        client.shutdown().await;
        let mut client = Client::open(temp.path(), &migrations(), Some(PASS), None).await?;
        assert_eq!(client.servers().len(), 1);
        assert!(client.servers()[0].archived);
        assert_eq!(client.servers()[0].server_id, "server-b");
        assert!(client.select_server("server-b").await.is_err());
        assert!(client.status().server_id.is_empty());
        Ok(())
    }
    #[tokio::test]
    async fn deselected_server_remains_trusted_and_can_be_reselected_after_restart() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut client = Client::open(temp.path(), &migrations(), Some(PASS), None).await?;
        seed_server(&mut client, "server-a", "retained server A history").await?;

        let status = client.deselect_server().await?;
        assert!(status.server_id.is_empty());
        assert_eq!(client.servers().len(), 1);
        assert!(!client.servers()[0].active);
        client.shutdown().await;

        let mut client = Client::open(temp.path(), &migrations(), Some(PASS), None).await?;
        assert!(client.status().server_id.is_empty());
        assert!(!client.servers()[0].active);
        client.select_server("server-a").await?;
        assert_eq!(client.status().server_id, "server-a");
        assert_eq!(
            client.history("same-route").await?[0].body,
            "retained server A history"
        );
        Ok(())
    }
    #[tokio::test]
    async fn member_profiles_are_sealed_server_scoped_and_removed_locally() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut client = Client::open(temp.path(), &migrations(), Some(PASS), None).await?;
        seed_server(&mut client, "server-a", "A").await?;
        client
            .save_ui_preferences(serde_json::json!({"displayName":"REMOTE_PROFILE_MARKER"}))
            .await?;
        let contact = client.self_contact()?;
        validate_contact(&contact, now()?)?;
        client
            .durable
            .member_profiles
            .insert(format!("server-a/{}", client.status().device_id), contact);
        client.persist(&[], &[]).await?;
        client.shutdown().await;
        let mut client = Client::open(temp.path(), &migrations(), Some(PASS), None).await?;
        assert_eq!(
            client.cached_members()[0]
                .user_card
                .as_ref()
                .context("missing profile")?
                .value
                .nickname,
            "REMOTE_PROFILE_MARKER"
        );
        seed_server(&mut client, "server-b", "B").await?;
        assert!(client.cached_members().is_empty());
        client.remove_server("server-a", true).await?;
        client.shutdown().await;
        let client = Client::open(temp.path(), &migrations(), Some(PASS), None).await?;
        assert!(client.durable.member_profiles.is_empty());
        client.shutdown().await;
        for entry in std::fs::read_dir(temp.path())? {
            let entry = entry?;
            if entry.file_type()?.is_file() {
                assert!(
                    !std::fs::read(entry.path())?
                        .windows(b"REMOTE_PROFILE_MARKER".len())
                        .any(|bytes| bytes == b"REMOTE_PROFILE_MARKER")
                );
            }
        }
        Ok(())
    }
    #[tokio::test]
    async fn user_card_never_publishes_removed_avatar_url_or_private_preview() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut client = Client::open(temp.path(), &migrations(), Some(PASS), None).await?;
        client
            .save_ui_preferences(serde_json::json!({
                "version": 1,
                "displayName": "URL profile",
                "avatar": {
                    "url": "https://images.example/profile.webp",
                    "data": "data:image/png;base64,local-only-cache",
                    "shape": "square",
                    "x": 25,
                    "y": 75,
                    "zoom": 1.5
                }
            }))
            .await?;

        let contact = client.self_contact()?;
        let card = contact.user_card.context("missing user card")?;
        assert!(card.value.avatar.is_none());
        let encoded = serde_json::to_string(&card)?;
        assert!(!encoded.contains("images.example"));
        assert!(!encoded.contains("local-only-cache"));
        Ok(())
    }
    #[tokio::test]
    async fn burn_delivery_failures_persist_backoff_and_disable_ordinary_requests() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut client = Client::open(temp.path(), &migrations(), Some(PASS), None).await?;
        seed_server(&mut client, "server-a", "A").await?;
        seed_server(&mut client, "server-b", "B").await?;
        let result = client.burn_identity().await?;
        assert_eq!(result.confirmed, 0);
        assert_eq!(result.pending.len(), 2);
        let notice = &client.durable.pending_burns["server-a"];
        assert_eq!(notice.attempts, 1);
        assert!(notice.last_error.is_some());
        assert!(notice.next_retry_at > now()?);
        assert!(client.authenticate().await.is_err());
        assert!(client.flush().await.is_err());
        assert!(client.select_server("server-a").await.is_err());
        client.shutdown().await;
        let mut client = Client::open(temp.path(), &migrations(), Some(PASS), None).await?;
        assert!(client.is_burned());
        client.retry_pending_burns().await?;
        assert!(
            client
                .durable
                .pending_burns
                .values()
                .all(|notice| notice.attempts == 1)
        );
        assert_eq!(
            client.identity_view()["burn_deliveries"]
                .as_array()
                .context("missing burn delivery state")?
                .len(),
            2
        );
        Ok(())
    }
    #[tokio::test]
    async fn persisted_identity_lock_wrong_passphrase_and_missing_state() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut a = Client::open(temp.path(), &migrations(), Some(PASS), None).await?;
        let expected = a.status();
        let preferences = serde_json::json!({"version":1,"displayName":"protected local profile","jewelOpensDms":false});
        a.save_ui_preferences(preferences.clone()).await?;
        assert!(
            a.save_ui_preferences(serde_json::json!([1, 2]))
                .await
                .is_err()
        );
        let sealed: Vec<u8> = sqlx::query_scalar("SELECT sealed FROM client_state")
            .fetch_one(a.store.pool())
            .await?;
        assert!(!sealed.windows(23).any(|v| v == b"protected local profile"));
        assert!(a.identity_view().get("token").is_none());
        assert!(
            Client::open(temp.path(), &migrations(), Some(PASS), None)
                .await
                .is_err()
        );
        a.store.pool().close().await;
        drop(a);
        assert!(
            Client::open(
                temp.path(),
                &migrations(),
                Some(b"incorrect passphrase"),
                None
            )
            .await
            .is_err()
        );
        let a = Client::open(temp.path(), &migrations(), Some(PASS), None).await?;
        assert_eq!(a.status().device_id, expected.device_id);
        assert_eq!(a.status().account_id, expected.account_id);
        assert_eq!(a.ui_preferences(), preferences);
        sqlx::query("DELETE FROM client_state")
            .execute(a.store.pool())
            .await?;
        a.store.pool().close().await;
        drop(a);
        assert!(
            Client::open(temp.path(), &migrations(), Some(PASS), None)
                .await
                .is_err()
        );
        Ok(())
    }
    #[tokio::test]
    async fn failed_sqlite_commit_restores_cursor_cache_and_mls_together() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let mut a = Client::open(temp.path(), &migrations(), Some(PASS), None).await?;
        let route = "atomic-test";
        a.crypto.create(route)?;
        a.durable.cursors.insert(route.into(), 0);
        a.persist(&[], &[]).await?;
        let before = a.crypto.snapshot()?;
        let message = Message {
            schema_version: 1,
            message_id: id(),
            sender_account_id: a.status().account_id,
            sender_device_id: a.status().device_id,
            client_timestamp: now()?,
            attachments: Vec::new(),
            event_kind: "message.create".into(),
            body: "independently protected cache".into(),
        };
        sqlx::raw_sql("CREATE TRIGGER injected_failure BEFORE INSERT ON message_cache BEGIN SELECT RAISE(ABORT,'injected storage failure'); END;").execute(a.store.pool()).await?;
        a.crypto.encrypt(route, b"tentative message")?;
        a.durable.cursors.insert(route.into(), 1);
        assert!(
            a.persist(&[(route.into(), 1, message.clone())], &[])
                .await
                .is_err()
        );
        a.reload().await?;
        assert_eq!(a.durable.cursors[route], 0);
        assert_eq!(*before, *a.crypto.snapshot()?);
        assert!(a.history(route).await?.is_empty());
        sqlx::raw_sql("DROP TRIGGER injected_failure")
            .execute(a.store.pool())
            .await?;
        a.persist(&[(route.into(), 1, message.clone())], &[])
            .await?;
        let encrypted: Vec<u8> = sqlx::query_scalar("SELECT sealed FROM message_cache")
            .fetch_one(a.store.pool())
            .await?;
        assert!(
            !encrypted
                .windows(message.body.len())
                .any(|v| v == message.body.as_bytes())
        );
        // A cache entry still opens under the installation key after all MLS state is discarded.
        a.crypto = ConversationCrypto::new(a.status().device_id)?;
        assert_eq!(a.history(route).await?[0].body, message.body);
        let mut damaged = encrypted;
        damaged[30] ^= 1;
        sqlx::query("UPDATE message_cache SET sealed=?1")
            .bind(damaged)
            .execute(a.store.pool())
            .await?;
        assert!(a.history(route).await.is_err());
        Ok(())
    }
    #[tokio::test]
    async fn local_search_pages_accepted_posts_and_rejects_tampered_cache() -> Result<()> {
        use cords_protocol::messaging::{ChannelIdentity, ChannelTransition};
        let temp = tempfile::tempdir()?;
        let server = Identity::generate(now()?)?;
        let mut client = Client::open(temp.path(), &migrations(), Some(PASS), None).await?;
        client.durable.server_id = "test-server".into();
        client.durable.server_key = server.authorization.value.root_public_key.clone();
        client.durable.origin = "https://example.com".into();
        client.durable.admission_state = "active".into();
        let route = id();
        let mut channel = Channel {
            joined_sequence: None,
            channel_id: route.clone(),
            name: "same display name".into(),
            creator_device_id: client.status().device_id,
            epoch: 0,
            members: Vec::new(),
            binding: None,
            confidentiality_mode: ConfidentialityMode::Public,
            identity: None,
            transition: None,
            requires_public_acknowledgement: false,
            locally_archived: false,
        };
        channel.identity = Some(server.sign_root(ChannelIdentity {
            version: 1,
            server_id: "test-server".into(),
            channel_id: route.clone(),
            name: channel.name.clone(),
            creator_device_id: channel.creator_device_id.clone(),
            confidentiality_mode: ConfidentialityMode::Public,
            created_at: 1,
        })?);
        channel.transition = Some(Box::new(server.sign_root(ChannelTransition {
            version: 1,
            server_id: "test-server".into(),
            channel_id: route.clone(),
            retired: false,
            generation: 0,
            succession: None,
            predecessor_succession: None,
        })?));
        client.observe_channel(channel.clone()).await?;
        let author = client.status().account_id;
        let device = client.status().device_id;
        let large = std::env::var_os("CORDS_MEASURE_HISTORY").is_some();
        let count = if large { 10_000 } else { 130 };
        let posts: Vec<_> = (0..=count)
            .map(|i| {
                (
                    route.clone(),
                    (i + 1) / 2,
                    Message {
                        schema_version: 1,
                        message_id: format!("item-{i:05}"),
                        sender_account_id: author.clone(),
                        sender_device_id: device.clone(),
                        client_timestamp: 10,
                        attachments: Vec::new(),
                        event_kind: "message.create".into(),
                        body: format!("Synthetic line {i} and retained text"),
                    },
                )
            })
            .collect();
        client.persist(&posts, &[]).await?;
        let mut find =
            client.search_local(&route, false, "synthetic LINE", &author, false, false)?;
        let start = std::time::Instant::now();
        let mut seen = 0;
        let mut pages = 0;
        loop {
            while find.scanning() {
                find.step(&client, &route).await?;
            }
            pages += 1;
            let hits = find.hits(&client, &route);
            assert!(hits.len() <= 32);
            for hit in hits {
                assert_eq!(hit.id, format!("item-{:05}", count - seen));
                seen += 1;
            }
            if !find.more() {
                break;
            }
            find.resume();
        }
        assert_eq!(seen, count);
        let paged = start.elapsed();
        let start = std::time::Instant::now();
        let mut absent = client.search_local(&route, true, "absent marker", "", false, false)?;
        while absent.scanning() {
            absent.step(&client, &route).await?;
        }
        assert!(absent.hits(&client, &route).is_empty());
        if large {
            println!(
                "search posts={seen} pages={pages} matches={paged:?} absent={:?}",
                start.elapsed()
            );
        }
        let mut damaged = client.search_local(&route, false, "retained", "", false, false)?;
        sqlx::query("UPDATE message_cache SET sealed=zeroblob(64) WHERE message_id=?1")
            .bind(format!("item-{count:05}"))
            .execute(client.store.pool())
            .await?;
        assert!(damaged.step(&client, &route).await.is_err());
        assert!(damaged.hits(&client, &route).is_empty());
        Ok(())
    }

    #[tokio::test]
    #[allow(clippy::too_many_lines)] // One durable identity/archive/restart security scenario.
    async fn channel_identity_conflict_tombstone_survives_restart() -> Result<()> {
        use cords_protocol::messaging::{ChannelIdentity, ChannelTransition};
        let temp = tempfile::tempdir()?;
        let server = Identity::generate(now()?)?;
        let mut client = Client::open(temp.path(), &migrations(), Some(PASS), None).await?;
        client.durable.server_id = "test-server".into();
        client.durable.server_key = server.authorization.value.root_public_key.clone();
        client.durable.origin = "https://example.com".into();
        let route = id();
        let mut channel = Channel {
            joined_sequence: None,
            channel_id: route.clone(),
            name: "same display name".into(),
            creator_device_id: client.status().device_id,
            epoch: 0,
            members: Vec::new(),
            binding: None,
            confidentiality_mode: ConfidentialityMode::Encrypted,
            identity: None,
            transition: None,
            requires_public_acknowledgement: false,
            locally_archived: false,
        };
        channel.identity = Some(server.sign_root(ChannelIdentity {
            version: 1,
            server_id: "test-server".into(),
            channel_id: route.clone(),
            name: channel.name.clone(),
            creator_device_id: channel.creator_device_id.clone(),
            confidentiality_mode: ConfidentialityMode::Encrypted,
            created_at: 1,
        })?);
        channel.transition = Some(Box::new(server.sign_root(ChannelTransition {
            version: 1,
            server_id: "test-server".into(),
            channel_id: route.clone(),
            retired: false,
            generation: 0,
            succession: None,
            predecessor_succession: None,
        })?));
        client.observe_channel(channel.clone()).await?;
        let message = Message {
            schema_version: 1,
            message_id: id(),
            sender_account_id: client.status().account_id,
            sender_device_id: client.status().device_id,
            client_timestamp: now()?,
            attachments: Vec::new(),
            event_kind: "message.create".into(),
            body: "SEALED_ARCHIVE_SECRET".into(),
        };
        client.persist(&[(route.clone(), 1, message)], &[]).await?;
        channel.transition = Some(Box::new(server.sign_root(ChannelTransition {
            version: 1,
            server_id: "test-server".into(),
            channel_id: route.clone(),
            retired: true,
            generation: 2,
            succession: None,
            predecessor_succession: None,
        })?));
        assert!(
            client
                .observe_channel(channel.clone())
                .await?
                .locally_archived
        );
        assert_eq!(
            client
                .archived_channel_history("test-server", &route)
                .await?
                .len(),
            1
        );
        client.shutdown().await;
        let mut client = Client::open(temp.path(), &migrations(), Some(PASS), None).await?;
        let mut conflicting = channel.clone();
        conflicting.confidentiality_mode = ConfidentialityMode::Public;
        let mut identity = conflicting
            .identity
            .as_ref()
            .context("identity")?
            .value
            .clone();
        identity.confidentiality_mode = ConfidentialityMode::Public;
        conflicting.identity = Some(server.sign_root(identity)?);
        let error = client
            .observe_channel(conflicting)
            .await
            .err()
            .context("accepted identity reuse")?;
        assert!(error.to_string().contains("Channel Identity Conflict"));
        let mut rollback = channel.clone();
        rollback.transition = Some(Box::new(server.sign_root(ChannelTransition {
            version: 1,
            server_id: "test-server".into(),
            channel_id: route.clone(),
            retired: false,
            generation: 0,
            succession: None,
            predecessor_succession: None,
        })?));
        assert!(client.observe_channel(rollback).await.is_err());
        assert_eq!(
            client.channel_archives()[0].confidentiality_mode,
            ConfidentialityMode::Encrypted
        );
        assert_eq!(
            client.history(&route).await?[0].body,
            "SEALED_ARCHIVE_SECRET"
        );
        Ok(())
    }
}
