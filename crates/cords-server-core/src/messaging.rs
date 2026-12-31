//! Authenticated encrypted-channel services. `PostgreSQL` is authoritative.
use axum::{
    Json, Router,
    extract::{
        Path, Query, State, WebSocketUpgrade,
        ws::{Message as WsMessage, WebSocket},
    },
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use cords_identity::{validate_contact, validate_transition};
use cords_protocol::messaging::{
    Challenge, ChallengeRequest, Channel, ChannelCreate, ChannelIdentity, ChannelReplace,
    ChannelTransition, CommitUpload, ConfidentialityMode, Contact, EventUpload, InvalidObject,
    KeyPackageUpload, MAX_ENVELOPE, Membership, MembershipRequest, OwnershipClaim, OwnershipState,
    RosterAction, RosterOperation, RosterRequest, RouteEvent, Session, SessionRequest, Signed,
    Statement, WS_PROTOCOL, canonical, decode, encode, hash, notification,
};
use cords_storage::PostgresStore;
use rand_core::{OsRng, RngCore as _};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sqlx::{Postgres, Row as _, Transaction};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use subtle::ConstantTimeEq as _;
use tokio::sync::broadcast;

type Tx<'a> = Transaction<'a, Postgres>;
type Result<T> = std::result::Result<T, ApiError>;

#[derive(Clone, Debug)]
pub struct Service(Arc<Inner>);
#[derive(Clone, Debug)]
enum Notice {
    Route(String, u64),
    // No channel identifier may be disclosed following loss of read access.
    AccessChanged,
    DeviceAccessChanged(String),
}

#[derive(Debug)]
struct Inner {
    store: PostgresStore,
    identity: crate::ServerIdentity,
    notifications: broadcast::Sender<Notice>,
    activity: activity::Hub,
    challenge_seconds: u64,
    session_seconds: u64,
    authentication_budget: Mutex<(Instant, u32)>,
    ownership_budget: Mutex<(Instant, u32)>,
    profile_validation: Arc<tokio::sync::Semaphore>,
    join_policy: JoinPolicy,
    attachment_blobs: Option<Arc<crate::attachment_blobs::LocalAttachmentBlobs>>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JoinPolicy {
    Public,
    #[default]
    ModeratorApproval,
}
impl JoinPolicy {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::ModeratorApproval => "moderator_approval",
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("{1}")]
pub struct ApiError(StatusCode, &'static str);
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let retry = match self.1 {
            "CORDS_APPROVAL_PENDING" => "after_approval",
            "CORDS_JOIN_REJECTED" => "contact_owner",
            _ => "never",
        };
        (
            self.0,
            Json(serde_json::json!({"code":self.1,"message":self.1,"retry":retry})),
        )
            .into_response()
    }
}
impl From<sqlx::Error> for ApiError {
    fn from(error: sqlx::Error) -> Self {
        tracing::error!(kind = ?error.as_database_error().map(sqlx::error::DatabaseError::code), "persistent operation failed");
        Self(StatusCode::SERVICE_UNAVAILABLE, "CORDS_STORAGE_UNAVAILABLE")
    }
}
impl From<serde_json::Error> for ApiError {
    fn from(_: serde_json::Error) -> Self {
        bad()
    }
}
impl From<InvalidObject> for ApiError {
    fn from(_: InvalidObject) -> Self {
        bad()
    }
}
impl From<cords_crypto::conversation::CryptoError> for ApiError {
    fn from(_: cords_crypto::conversation::CryptoError) -> Self {
        bad()
    }
}
fn bad() -> ApiError {
    ApiError(StatusCode::BAD_REQUEST, "CORDS_INVALID_OBJECT")
}
fn denied() -> ApiError {
    ApiError(StatusCode::FORBIDDEN, "CORDS_PERMISSION_DENIED")
}
fn conflict() -> ApiError {
    ApiError(StatusCode::CONFLICT, "CORDS_STATE_CONFLICT")
}
fn now() -> Result<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|v| v.as_secs())
        .map_err(|_| bad())
}
fn int(v: u64) -> Result<i64> {
    i64::try_from(v).map_err(|_| bad())
}
fn uint(v: i64) -> Result<u64> {
    u64::try_from(v).map_err(|_| bad())
}
fn id() -> String {
    uuid::Uuid::now_v7().to_string()
}
fn json<T: Serialize>(v: &T) -> Result<String> {
    Ok(serde_json::to_string(v)?)
}
fn parse<T: DeserializeOwned>(v: &str) -> Result<T> {
    Ok(serde_json::from_str(v)?)
}

impl Service {
    /// # Errors
    /// Returns an error when authentication lifetime settings are outside supported bounds.
    pub fn new(
        store: PostgresStore,
        identity: crate::ServerIdentity,
        challenge_seconds: u64,
        session_seconds: u64,
    ) -> Result<Self> {
        Self::with_policy(
            store,
            identity,
            challenge_seconds,
            session_seconds,
            JoinPolicy::ModeratorApproval,
        )
    }

    /// # Errors
    /// Returns an error when authentication lifetime settings are outside supported bounds.
    pub fn with_policy(
        store: PostgresStore,
        identity: crate::ServerIdentity,
        challenge_seconds: u64,
        session_seconds: u64,
        join_policy: JoinPolicy,
    ) -> Result<Self> {
        if !(1..=600).contains(&challenge_seconds) || !(1..=86400).contains(&session_seconds) {
            return Err(bad());
        }
        Ok(Self(Arc::new(Inner {
            store,
            identity,
            notifications: broadcast::channel(256).0,
            activity: activity::Hub::default(),
            challenge_seconds,
            session_seconds,
            authentication_budget: Mutex::new((Instant::now(), 0)),
            ownership_budget: Mutex::new((Instant::now(), 0)),
            profile_validation: Arc::new(tokio::sync::Semaphore::new(1)),
            join_policy,
            attachment_blobs: None,
        })))
    }
    /// Enable local attachment transfers on this server instance.
    #[must_use]
    pub fn with_attachment_blobs(
        mut self,
        blobs: crate::attachment_blobs::LocalAttachmentBlobs,
    ) -> Self {
        if let Some(inner) = Arc::get_mut(&mut self.0) {
            inner.attachment_blobs = Some(Arc::new(blobs));
        }
        self
    }

    /// Run the bounded attachment reclamation loop until the server stops.
    pub async fn maintain_attachment_storage(self) {
        let mut interval = tokio::time::interval(Duration::from_secs(60));
        let mut cursor = None;
        loop {
            interval.tick().await;
            if let Err(error) = attachments::collect_batch(&self, &mut cursor).await {
                tracing::warn!(code = error.1, "attachment storage cleanup will retry");
            }
        }
    }
    fn limit_authentication(&self) -> Result<()> {
        let mut budget = self
            .0
            .authentication_budget
            .lock()
            .map_err(|_| ApiError(StatusCode::SERVICE_UNAVAILABLE, "CORDS_AUTH_UNAVAILABLE"))?;
        if budget.0.elapsed() >= Duration::from_secs(1) {
            *budget = (Instant::now(), 0);
        }
        if budget.1 >= 64 {
            return Err(ApiError(
                StatusCode::TOO_MANY_REQUESTS,
                "CORDS_RATE_LIMITED",
            ));
        }
        budget.1 += 1;
        Ok(())
    }
    fn limit_ownership(&self) -> Result<()> {
        let mut budget = self
            .0
            .ownership_budget
            .lock()
            .map_err(|_| ApiError(StatusCode::SERVICE_UNAVAILABLE, "CORDS_AUTH_UNAVAILABLE"))?;
        if budget.0.elapsed() >= Duration::from_secs(1) {
            *budget = (Instant::now(), 0);
        }
        if budget.1 >= 8 {
            return Err(ApiError(
                StatusCode::TOO_MANY_REQUESTS,
                "CORDS_RATE_LIMITED",
            ));
        }
        budget.1 += 1;
        Ok(())
    }
    async fn authenticate(
        &self,
        headers: &HeaderMap,
        capability: &str,
    ) -> Result<Signed<Membership>> {
        let token = headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .ok_or_else(denied)?;
        self.authenticate_token(token, capability).await
    }
    async fn authenticate_token(
        &self,
        token: &str,
        capability: &str,
    ) -> Result<Signed<Membership>> {
        if token.len() > 128 {
            return Err(denied());
        }
        let row = sqlx::query("SELECT m.credential,d.contact,c.challenge,s.role_policy_version FROM sessions s JOIN memberships m ON m.device_id=s.device_id JOIN device_contacts d ON d.device_id=m.device_id JOIN auth_challenges c ON c.id=s.challenge_id WHERE s.token_hash=$1 AND s.active AND m.active AND s.expires_at>$2")
            .bind(hash(token)).bind(int(now()?)?).fetch_optional(self.0.store.pool()).await?.ok_or_else(denied)?;
        let contact: Contact = parse(row.try_get("contact")?)?;
        validate_contact(&contact, now()?)?;
        let challenge: Challenge = parse(row.try_get("challenge")?)?;
        if challenge.authorization_hash != hash(canonical(&contact.authorization)?) {
            return Err(denied());
        }
        let member: Signed<Membership> = parse(row.try_get("credential")?)?;
        if member.value.status != "active" {
            return Err(denied());
        }
        let active: bool =
            sqlx::query_scalar("SELECT active FROM role_policy WHERE singleton=TRUE")
                .fetch_one(self.0.store.pool())
                .await?;
        if active {
            if row.try_get::<Option<i16>, _>("role_policy_version")? != Some(1) {
                return Err(ApiError(
                    StatusCode::UPGRADE_REQUIRED,
                    "CORDS_CLIENT_UPGRADE_REQUIRED",
                ));
            }
            // Legacy membership capabilities are not current role grants. Recheck
            // the signed durable identity and server-level permission here; route
            // handlers additionally retain a current decision through their work.
            let mut tx = self.0.store.pool().begin().await?;
            let mut headers = HeaderMap::new();
            headers.insert(
                "authorization",
                format!("Bearer {token}").parse().map_err(|_| denied())?,
            );
            self.authorize_session(&mut tx, &headers, &member).await?;
            let permission: cords_protocol::roles::Permission =
                serde_json::from_value(serde_json::Value::String(capability.to_owned()))
                    .map_err(|_| denied())?;
            self.require_current_policy(
                &mut tx,
                &member.value,
                if permission.channel_scoped() {
                    cords_protocol::roles::Permission::ViewServer
                } else {
                    permission
                },
                None,
            )
            .await?;
            tx.commit().await?;
        } else if !member.value.capabilities.iter().any(|v| v == capability) {
            return Err(denied());
        }
        Ok(member)
    }
    async fn route_access(&self, route: &str, member: &Membership, manage: bool) -> Result<()> {
        let active: bool =
            sqlx::query_scalar("SELECT active FROM role_policy WHERE singleton=TRUE")
                .fetch_one(self.0.store.pool())
                .await?;
        if active {
            let mut tx = self.0.store.pool().begin().await?;
            self.require_current_policy(
                &mut tx,
                member,
                if manage {
                    cords_protocol::roles::Permission::CommitMls
                } else {
                    cords_protocol::roles::Permission::ReadMessages
                },
                Some(route),
            )
            .await?;
            tx.commit().await?;
            return Ok(());
        }
        let row = sqlx::query("SELECT c.creator FROM channels c WHERE c.id=$1 AND (c.confidentiality_mode='public' OR EXISTS(SELECT 1 FROM channel_members m WHERE m.channel_id=c.id AND m.device_id=$2 AND m.active AND m.delivery_active))")
            .bind(route).bind(&member.device_id).fetch_optional(self.0.store.pool()).await?.ok_or_else(denied)?;
        if manage
            && row.try_get::<String, _>("creator")? != member.device_id
            && !member
                .capabilities
                .iter()
                .any(|value| value == "channel.manage")
        {
            return Err(denied());
        }
        Ok(())
    }
    // Hold account/session authorization until the operation's transaction ends.
    // Certification and revocation take the matching exclusive advisory lock.
    async fn authorize_session(
        &self,
        tx: &mut Tx<'_>,
        headers: &HeaderMap,
        member: &Signed<Membership>,
    ) -> Result<()> {
        // Ownership transitions exclude all mutation transactions before account/row locks.
        sqlx::query("SELECT pg_advisory_xact_lock_shared(hashtextextended('server-ownership',0))")
            .execute(&mut **tx)
            .await?;
        sqlx::query("SELECT pg_advisory_xact_lock_shared(hashtextextended($1,0))")
            .bind(&member.value.account_id)
            .execute(&mut **tx)
            .await?;
        let token = headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .ok_or_else(denied)?;
        let row = sqlx::query("SELECT m.credential,d.contact,c.challenge FROM sessions s JOIN memberships m ON m.device_id=s.device_id JOIN device_contacts d ON d.device_id=m.device_id JOIN auth_challenges c ON c.id=s.challenge_id WHERE s.token_hash=$1 AND s.active AND m.active AND s.expires_at>$2 FOR SHARE OF s,m,d")
            .bind(hash(token)).bind(int(now()?)?).fetch_optional(&mut **tx).await?.ok_or_else(denied)?;
        let current: Signed<Membership> = parse(row.try_get("credential")?)?;
        let contact: Contact = parse(row.try_get("contact")?)?;
        let challenge: Challenge = parse(row.try_get("challenge")?)?;
        validate_contact(&contact, now()?)?;
        if canonical(&current)? != canonical(member)?
            || challenge.authorization_hash != hash(canonical(&contact.authorization)?)
        {
            return Err(denied());
        }
        Ok(())
    }
    async fn authorize_mutation(
        &self,
        tx: &mut Tx<'_>,
        headers: &HeaderMap,
        member: &Signed<Membership>,
        route: Option<(&str, bool)>,
    ) -> Result<()> {
        self.authorize_session(tx, headers, member).await?;
        let locked: bool = sqlx::query_scalar(
            "SELECT locked_down FROM server_owner_control WHERE singleton=TRUE FOR SHARE",
        )
        .fetch_one(&mut **tx)
        .await?;
        if locked {
            return Err(ApiError(StatusCode::CONFLICT, "OWNER_RECOVERY_REQUIRED"));
        }
        if let Some((route, manage)) = route {
            let row = sqlx::query(
                "SELECT creator,confidentiality_mode,retired FROM channels WHERE id=$1 FOR UPDATE",
            )
            .bind(route)
            .fetch_optional(&mut **tx)
            .await?
            .ok_or_else(denied)?;
            let permitted: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM channel_members WHERE channel_id=$1 AND device_id=$2 AND active AND delivery_active)")
                .bind(route).bind(&member.value.device_id).fetch_one(&mut **tx).await?;
            let creator: String = row.try_get("creator")?;
            if row.try_get::<bool, _>("retired")? {
                return Err(ApiError(StatusCode::CONFLICT, "CHANNEL_RETIRED"));
            }
            let active: bool =
                sqlx::query_scalar("SELECT active FROM role_policy WHERE singleton=TRUE")
                    .fetch_one(&mut **tx)
                    .await?;
            if !active
                && ((!permitted && row.try_get::<String, _>("confidentiality_mode")? != "public")
                    || (manage
                        && creator != member.value.device_id
                        && !member
                            .value
                            .capabilities
                            .iter()
                            .any(|capability| capability == "channel.manage")))
            {
                return Err(denied());
            }
        }
        Ok(())
    }
    async fn require_policy_client(&self, version: Option<u16>) -> Result<()> {
        let active: bool =
            sqlx::query_scalar("SELECT active FROM role_policy WHERE singleton=TRUE")
                .fetch_one(self.0.store.pool())
                .await?;
        if version.is_some_and(|version| version != 1) || (active && version != Some(1)) {
            return Err(ApiError(
                StatusCode::UPGRADE_REQUIRED,
                "CORDS_CLIENT_UPGRADE_REQUIRED",
            ));
        }
        Ok(())
    }
    // Take target identity locks before policy/channel locks, matching revocation.
    async fn lock_roster_target(&self, tx: &mut Tx<'_>, device: &str) -> Result<()> {
        sqlx::query("SELECT pg_advisory_xact_lock_shared(hashtextextended('server-ownership',0))")
            .execute(&mut **tx)
            .await?;
        let account: String =
            sqlx::query_scalar("SELECT account_id FROM device_contacts WHERE device_id=$1")
                .bind(device)
                .fetch_optional(&mut **tx)
                .await?
                .ok_or_else(denied)?;
        sqlx::query("SELECT pg_advisory_xact_lock_shared(hashtextextended($1,0))")
            .bind(account)
            .execute(&mut **tx)
            .await?;
        Ok(())
    }
    async fn require_enrollment(&self, tx: &mut Tx<'_>, device: &str, route: &str) -> Result<()> {
        let active: bool =
            sqlx::query_scalar("SELECT active FROM role_policy WHERE singleton=TRUE")
                .fetch_one(&mut **tx)
                .await?;
        if active {
            let decision = crate::authorization::runtime::load(
                tx,
                device,
                &self.0.identity.server_id(),
                &encode(self.0.identity.signing_key.verifying_key().to_bytes()),
                now()?,
                Some(route),
            )
            .await?;
            // An authorized explicit add may establish account inclusion and clear
            // a local exclusion. It cannot bypass admission, root revocation or a
            // pending removal, or replace a role/category/channel deny.
            let pending: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pending_policy_removals WHERE channel_id=$1 AND device_id=$2)")
                .bind(route).bind(device).fetch_one(&mut **tx).await?;
            if !decision.policy_eligible || pending {
                return Err(denied());
            }
        }
        Ok(())
    }
    async fn initialize_channel_access(
        &self,
        tx: &mut Tx<'_>,
        member: &Membership,
        route: &str,
        mode: ConfidentialityMode,
    ) -> Result<()> {
        let active: bool =
            sqlx::query_scalar("SELECT active FROM role_policy WHERE singleton=TRUE")
                .fetch_one(&mut **tx)
                .await?;
        if active {
            let decision = crate::authorization::runtime::load(
                tx,
                &member.device_id,
                &self.0.identity.server_id(),
                &encode(self.0.identity.signing_key.verifying_key().to_bytes()),
                now()?,
                None,
            )
            .await?;
            decision.require(cords_protocol::roles::Permission::CreateChannels)?;
            let policy = crate::authorization::persistence::load(tx)
                .await?
                .policy
                .ok_or_else(denied)?;
            let access = policy
                .access(&decision.subject, &Default::default(), &Default::default())
                .map_err(crate::authorization::persistence::Error::from)?;
            if !access.eligible
                || (mode == ConfidentialityMode::Encrypted
                    && !access
                        .permissions
                        .contains(&cords_protocol::roles::Permission::CommitMls))
            {
                return Err(denied());
            }
            sqlx::query(
                "INSERT INTO channel_access_policy(channel_id,account_restricted) VALUES($1,$2)",
            )
            .bind(route)
            .bind(mode == ConfidentialityMode::Encrypted)
            .execute(&mut **tx)
            .await?;
            sqlx::query("INSERT INTO channel_account_access(channel_id,account_id) VALUES($1,$2)")
                .bind(route)
                .bind(&member.account_id)
                .execute(&mut **tx)
                .await?;
        }
        Ok(())
    }
    async fn record_admission(
        &self,
        tx: &mut Tx<'_>,
        account: &str,
        device: &str,
        approve_device: bool,
    ) -> Result<()> {
        let active: bool =
            sqlx::query_scalar("SELECT active FROM role_policy WHERE singleton=TRUE")
                .fetch_one(&mut **tx)
                .await?;
        if active {
            sqlx::query("INSERT INTO server_account_admission(account_id,accepted) VALUES($1,TRUE) ON CONFLICT(account_id) DO UPDATE SET accepted=TRUE")
                .bind(account).execute(&mut **tx).await?;
            sqlx::query("INSERT INTO server_device_admission(device_id,approved) VALUES($1,$2) ON CONFLICT(device_id) DO UPDATE SET approved=server_device_admission.approved OR EXCLUDED.approved")
                .bind(device).bind(approve_device).execute(&mut **tx).await?;
        }
        Ok(())
    }
    async fn authorize_channel_mutation(
        &self,
        tx: &mut Tx<'_>,
        headers: &HeaderMap,
        member: &Signed<Membership>,
        route: &str,
        permission: cords_protocol::roles::Permission,
    ) -> Result<()> {
        self.authorize_session(tx, headers, member).await?;
        self.require_current_policy(tx, &member.value, permission, Some(route))
            .await?;
        self.authorize_mutation(tx, headers, member, Some((route, true)))
            .await
    }
    async fn require_current_policy(
        &self,
        tx: &mut Tx<'_>,
        member: &Membership,
        permission: cords_protocol::roles::Permission,
        channel: Option<&str>,
    ) -> Result<()> {
        let active: bool =
            sqlx::query_scalar("SELECT active FROM role_policy WHERE singleton=TRUE")
                .fetch_one(&mut **tx)
                .await?;
        if !active {
            // Temporary pre-enforcement schema only. The candidate is not shipped
            // until all paths use durable authorization and startup requires it.
            return Ok(());
        }
        let decision = crate::authorization::runtime::load(
            tx,
            &member.device_id,
            &self.0.identity.server_id(),
            &encode(self.0.identity.signing_key.verifying_key().to_bytes()),
            now()?,
            channel,
        )
        .await?;
        if decision.subject.account_id != member.account_id {
            return Err(denied());
        }
        decision.require(permission)?;
        Ok(())
    }
    async fn require_admission_reviewer(
        &self,
        tx: &mut Tx<'_>,
        member: &Membership,
        account: Option<&str>,
    ) -> Result<()> {
        use cords_protocol::roles::{DeviceAdmission, Permission};
        let subject = roles::administrative_subject(
            self,
            tx,
            member,
            &[Permission::ApproveAccounts, Permission::ApproveDevices],
        )
        .await?;
        let snapshot = crate::authorization::persistence::load(tx).await?;
        if snapshot.active
            && let Some(account) = account
        {
            let policy = snapshot.policy.ok_or_else(denied)?;
            let accepted: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM server_account_admission WHERE account_id=$1 AND accepted)")
                .bind(account).fetch_one(&mut **tx).await?;
            let permissions = policy
                .access(&subject, &Default::default(), &Default::default())
                .map_err(crate::authorization::persistence::Error::from)?
                .permissions;
            if (!accepted && !permissions.contains(&Permission::ApproveAccounts))
                || ((accepted || policy.device_admission == DeviceAdmission::AdministratorApproval)
                    && !permissions.contains(&Permission::ApproveDevices))
            {
                return Err(denied());
            }
        }
        Ok(())
    }
    fn sign<T: Statement>(&self, value: T) -> Result<Signed<T>> {
        Ok(cords_identity::sign(&self.0.identity.signing_key, value)?)
    }
}

// A per-scope advisory transaction lock serializes retries including simultaneous first requests.
async fn previous<T: Serialize, R: DeserializeOwned>(
    tx: &mut Tx<'_>,
    scope: &str,
    key: &str,
    request: &T,
) -> Result<Option<R>> {
    if key.is_empty() || key.len() > 128 {
        return Err(bad());
    }
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
        .bind(format!("{scope}:{key}"))
        .execute(&mut **tx)
        .await?;
    let row = sqlx::query(
        "SELECT request_hash,result FROM request_results WHERE scope=$1 AND request_key=$2",
    )
    .bind(scope)
    .bind(key)
    .fetch_optional(&mut **tx)
    .await?;
    if let Some(row) = row {
        if row.try_get::<String, _>("request_hash")? != hash(canonical(request)?) {
            return Err(conflict());
        }
        Ok(Some(parse(row.try_get("result")?)?))
    } else {
        Ok(None)
    }
}
async fn remember<T: Serialize, R: Serialize>(
    tx: &mut Tx<'_>,
    scope: &str,
    key: &str,
    request: &T,
    result: &R,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO request_results(scope,request_key,request_hash,result) VALUES($1,$2,$3,$4)",
    )
    .bind(scope)
    .bind(key)
    .bind(hash(canonical(request)?))
    .bind(json(result)?)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub fn router(service: Service) -> Router {
    let routes = Router::new();
    #[cfg(any(test, feature = "direct-pilot"))]
    let routes = routes
        .route("/api/v1/direct", get(direct::index).post(direct::append))
        .route("/api/v1/direct/heads", get(direct::heads))
        .route("/api/v1/direct/{id}/pages/{after}", get(direct::page))
        .route("/api/v1/direct/{id}", get(direct::read));
    routes
        .route("/api/v1/join/request", post(join_challenge))
        .route("/api/v1/auth/challenge", post(auth_challenge))
        .route("/api/v1/ownership", get(ownership_state))
        .route("/api/v1/join-identity", get(join_identity))
        .route("/api/v1/ownership/challenge", post(ownership_challenge))
        .route("/api/v1/ownership/claim", post(claim_ownership))
        .route("/api/v1/devices/revoke", post(lifecycle::revoke))
        .route("/api/v1/membership/drop", post(departure::drop_membership))
        .route("/api/v1/identity/burn", post(departure::burn_identity))
        .route(
            "/api/v1/ownership/successor",
            post(departure::designate_successor),
        )
        .route(
            "/api/v1/ownership/successor/accept",
            post(departure::accept_successor),
        )
        .route(
            "/api/v1/ownership/recovery/challenge",
            post(departure::recovery_challenge),
        )
        .route(
            "/api/v1/ownership/recovery/claim",
            post(departure::recover_owner),
        )
        .route("/api/v1/members", get(members))
        .route("/api/v1/account-directory", get(directory::accounts))
        .route("/api/v1/account-profiles/{account}", get(profiles::history))
        .route(
            "/api/v1/account-profiles/{account}/images/{image}",
            get(profiles::image),
        )
        .route(
            "/api/v1/server-profile",
            get(server_profile::read).post(server_profile::update),
        )
        .route(
            "/api/v1/server-profile/images/{image}",
            get(server_profile::image),
        )
        .route("/api/v1/membership-requests", get(membership_requests))
        .route(
            "/api/v1/membership-requests/{device}/profile",
            get(profiles::admission_read),
        )
        .route(
            "/api/v1/membership-requests/{device}/approve",
            post(approve_membership),
        )
        .route(
            "/api/v1/membership-requests/{device}/reject",
            post(reject_membership),
        )
        .route("/api/v1/key-packages", post(upload_package))
        .route("/api/v1/key-packages/{account}", get(packages))
        .route(
            "/api/v1/layout",
            get(organization::read).post(organization::write),
        )
        .route("/api/v1/channels", get(channels).post(create_channel))
        .route("/api/v1/channels/{route}/replace", post(replace_channel))
        .route("/api/v1/channels/{route}/retire", post(retire_channel))
        .route("/api/v1/channels/{route}", get(channel))
        .route(
            "/api/v1/channels/{route}/overrides",
            get(roles::channel_overrides),
        )
        .route("/api/v1/channels/{route}/binding", post(lifecycle::bind))
        .route(
            "/api/v1/channels/{route}/pending-removals",
            get(lifecycle::pending_removals),
        )
        .route("/api/v1/channels/{route}/roster-requests", post(roster))
        .route("/api/v1/channels/{route}/commits", post(commit))
        .route("/api/v1/channels/{route}/welcome", get(welcome))
        .route(
            "/api/v1/routes/{route}/events",
            get(history).post(upload_event),
        )
        .route(
            "/api/v1/role-policy",
            get(roles::catalog).post(roles::change),
        )
        .route(
            "/api/v1/role-policy/accounts/{account}",
            get(roles::account_roles),
        )
        .route("/api/v1/role-policy/audit", get(roles::audit))
        .route("/api/v1/role-policy/actions", get(roles::actions))
        .route(
            "/api/v1/role-policy/workspace",
            get(role_workspace::workspace),
        )
        .route(
            "/api/v1/role-policy/targets/{account}",
            get(role_workspace::target),
        )
        .route(
            "/api/v1/role-policy/roles/{role}/members",
            get(role_workspace::members),
        )
        .route("/api/v1/channels/recovery", get(recovery::list))
        .route("/api/v1/events", get(websocket))
        .layer(tower_http::limit::RequestBodyLimitLayer::new(MAX_ENVELOPE))
        .merge(attachments::router())
        .merge(
            Router::new()
                .route("/api/v1/auth/session", post(session_upload))
                .route("/api/v1/account-profiles", post(profiles::publish))
                .route(
                    "/api/v1/server-profile/icon",
                    post(server_profile::update_icon),
                )
                .layer(tower_http::limit::RequestBodyLimitLayer::new(
                    8 * 1024 * 1024,
                )),
        )
        .with_state(service)
}

fn member_capabilities(owner: bool) -> Vec<String> {
    let mut capabilities = vec![
        "channel.read".into(),
        "channel.write".into(),
        "channel.mls.commit".into(),
        "keypackage.publish".into(),
    ];
    if owner {
        capabilities.extend([
            "server.manage".into(),
            "server.member.ban".into(),
            "server.invite.create".into(),
            "channel.manage".into(),
            "channel.create".into(),
        ]);
    }
    capabilities
}

async fn join_challenge(
    State(s): State<Service>,
    Json(request): Json<ChallengeRequest>,
) -> Result<Json<Challenge>> {
    if request.purpose != "join" {
        return Err(bad());
    }
    require_ownership_state(&s, "CLAIMED").await?;
    challenge(&s, request).await.map(Json)
}
async fn ownership_challenge(
    State(s): State<Service>,
    Json(request): Json<ChallengeRequest>,
) -> Result<Json<Challenge>> {
    if request.purpose != "claim_ownership" {
        return Err(bad());
    }
    s.limit_ownership()?;
    require_ownership_state(&s, "UNCLAIMED").await?;
    challenge(&s, request).await.map(Json)
}
async fn auth_challenge(
    State(s): State<Service>,
    Json(request): Json<ChallengeRequest>,
) -> Result<Json<Challenge>> {
    if request.purpose != "authenticate" {
        return Err(bad());
    }
    challenge(&s, request).await.map(Json)
}
async fn challenge(s: &Service, request: ChallengeRequest) -> Result<Challenge> {
    s.limit_authentication()?;
    let time = now()?;
    if request.contact.authorization.value.created_at
        > time.saturating_add(cords_identity::STATEMENT_CLOCK_SKEW_SECONDS)
    {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "CORDS_IDENTITY_NOT_YET_VALID",
        ));
    }
    validate_contact(&request.contact, time)?;
    let a = &request.contact.authorization.value;
    let mut tx = s.0.store.pool().begin().await?;
    let scope = format!("challenge:{}", a.device_id);
    if let Some(result) = previous(&mut tx, &scope, &request.idempotency_key, &request).await? {
        return Ok(result);
    }
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM auth_challenges WHERE device_id=$1 AND expires_at>$2",
    )
    .bind(&a.device_id)
    .bind(int(time)?)
    .fetch_one(&mut *tx)
    .await?;
    if count >= 8 {
        return Err(ApiError(
            StatusCode::TOO_MANY_REQUESTS,
            "CORDS_RATE_LIMITED",
        ));
    }
    if request.purpose == "authenticate" {
        let active: Option<bool> =
            sqlx::query_scalar("SELECT active FROM memberships WHERE device_id=$1")
                .bind(&a.device_id)
                .fetch_optional(&mut *tx)
                .await?;
        if active != Some(true) {
            return Err(denied());
        }
    }
    let mut nonce = [0; 32];
    OsRng.fill_bytes(&mut nonce);
    let result = Challenge {
        version: 1,
        challenge_id: id(),
        server_id: s.0.identity.server_id(),
        account_id: a.account_id.clone(),
        device_id: a.device_id.clone(),
        authorization_hash: hash(canonical(&request.contact.authorization)?),
        purpose: request.purpose.clone(),
        nonce: encode(nonce),
        expires_at: time + s.0.challenge_seconds,
    };
    sqlx::query("INSERT INTO auth_challenges(id,device_id,challenge,contact,expires_at) VALUES($1,$2,$3,$4,$5)")
        .bind(&result.challenge_id).bind(&a.device_id).bind(json(&result)?).bind(json(&request.contact)?).bind(int(result.expires_at)?).execute(&mut *tx).await?;
    remember(&mut tx, &scope, &request.idempotency_key, &request, &result).await?;
    tx.commit().await?;
    Ok(result)
}

async fn require_ownership_state(s: &Service, expected: &str) -> Result<()> {
    let locked: bool =
        sqlx::query_scalar("SELECT locked_down FROM server_owner_control WHERE singleton=TRUE")
            .fetch_one(s.0.store.pool())
            .await?;
    if locked {
        return Err(ApiError(StatusCode::CONFLICT, "OWNER_RECOVERY_REQUIRED"));
    }
    let state: Option<String> =
        sqlx::query_scalar("SELECT state FROM server_ownership_bootstrap WHERE singleton=TRUE")
            .fetch_optional(s.0.store.pool())
            .await?;
    if state.as_deref() != Some(expected) {
        return Err(ApiError(
            StatusCode::CONFLICT,
            "CORDS_OWNERSHIP_STATE_CONFLICT",
        ));
    }
    Ok(())
}

async fn ownership_state(State(s): State<Service>) -> Result<Json<Signed<OwnershipState>>> {
    let row =
        sqlx::query("SELECT b.state,b.generation,c.locked_down FROM server_ownership_bootstrap b JOIN server_owner_control c ON c.singleton=b.singleton WHERE b.singleton=TRUE")
            .fetch_optional(s.0.store.pool())
            .await?
            .ok_or(ApiError(
                StatusCode::SERVICE_UNAVAILABLE,
                "CORDS_OWNERSHIP_UNAVAILABLE",
            ))?;
    let generation = uint(row.try_get("generation")?)?;
    let locked: bool = row.try_get("locked_down")?;
    Ok(Json(s.sign(OwnershipState {
        version: 1,
        server_id: s.0.identity.server_id(),
        state: if locked {
            "OWNER_LOCKDOWN".into()
        } else {
            row.try_get("state")?
        },
        generation,
    })?))
}

async fn join_identity(
    State(s): State<Service>,
) -> Result<Json<Signed<cords_protocol::server_profile::JoinIdentityClaims>>> {
    let (description, owner_account_id) = sqlx::query_as::<_, (String, Option<String>)>(
        "SELECT p.description, o.account_id FROM server_profile p \
         LEFT JOIN server_ownership o ON o.singleton=p.singleton WHERE p.singleton=TRUE",
    )
    .fetch_one(s.0.store.pool())
    .await?;
    Ok(Json(s.sign(
        cords_protocol::server_profile::JoinIdentityClaims {
            version: 1,
            server_id: s.0.identity.server_id(),
            description,
            owner_account_id,
        },
    )?))
}

#[derive(Serialize)]
struct SessionSeed<'a> {
    challenge_id: &'a str,
    expires_at: u64,
}
impl Statement for SessionSeed<'_> {
    const DOMAIN: &'static str = "CORDS-PRIVATE-SESSION-SEED-V1";
}
fn session_token(s: &Service, challenge_id: &str, expires_at: u64) -> Result<String> {
    Ok(hash(
        s.sign(SessionSeed {
            challenge_id,
            expires_at,
        })?
        .signature,
    ))
}

async fn session_upload(
    State(s): State<Service>,
    request: axum::extract::Request,
) -> Result<Json<Session>> {
    s.limit_authentication()?;
    let permit =
        s.0.profile_validation
            .clone()
            .try_acquire_owned()
            .map_err(|_| ApiError(StatusCode::TOO_MANY_REQUESTS, "CORDS_PROFILE_BUSY"))?;
    let bytes = tokio::time::timeout(
        Duration::from_secs(15),
        axum::body::to_bytes(request.into_body(), 8 * 1024 * 1024),
    )
    .await
    .map_err(|_| bad())?
    .map_err(|_| bad())?;
    let request = serde_json::from_slice(&bytes)?;
    drop(bytes);
    session_with_permit(State(s), Json(request), permit).await
}

#[cfg(test)]
async fn session(
    State(s): State<Service>,
    Json(request): Json<SessionRequest>,
) -> Result<Json<Session>> {
    s.limit_authentication()?;
    let permit =
        s.0.profile_validation
            .clone()
            .try_acquire_owned()
            .map_err(|_| ApiError(StatusCode::TOO_MANY_REQUESTS, "CORDS_PROFILE_BUSY"))?;
    session_with_permit(State(s), Json(request), permit).await
}

#[allow(clippy::too_many_lines)] // Keep proof, admission, and token issuance in one auditable transaction.
async fn session_with_permit(
    State(s): State<Service>,
    Json(request): Json<SessionRequest>,
    permit: tokio::sync::OwnedSemaphorePermit,
) -> Result<Json<Session>> {
    s.require_policy_client(request.role_policy_version).await?;
    let time = now()?;
    let mut tx = s.0.store.pool().begin().await?;
    let row = sqlx::query(
        "SELECT challenge,contact,consumed FROM auth_challenges WHERE id=$1 FOR UPDATE",
    )
    .bind(&request.proof.value.challenge_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(denied)?;
    let expected: Challenge = parse(row.try_get("challenge")?)?;
    let contact: Contact = parse(row.try_get("contact")?)?;
    validate_contact(&contact, time)?;
    request
        .proof
        .verify(&contact.authorization.value.device_public_key)?;
    if canonical(&expected)? != canonical(&request.proof.value)?
        || expected.server_id != s.0.identity.server_id()
    {
        return Err(denied());
    }
    let device = &expected.device_id;
    if row.try_get::<bool, _>("consumed")? {
        return recover_session(&s, &mut tx, &request, &expected, time).await;
    }
    if expected.expires_at <= time {
        return Err(ApiError(
            StatusCode::UNAUTHORIZED,
            "CORDS_AUTH_CHALLENGE_EXPIRED",
        ));
    }
    // Decode media before taking account/ownership locks. Possession is already
    // verified, but the payload grants no membership or profile-publication right.
    if let Some(profile) = &request.admission_profile {
        if expected.purpose != "join" {
            return Err(bad());
        }
        profiles::admission_validate(&s, profile, &expected.account_id, permit).await?;
    }
    sqlx::query("SELECT pg_advisory_xact_lock_shared(hashtextextended('server-ownership',0))")
        .execute(&mut *tx)
        .await?;
    let locked: bool = sqlx::query_scalar(
        "SELECT locked_down FROM server_owner_control WHERE singleton=TRUE FOR SHARE",
    )
    .fetch_one(&mut *tx)
    .await?;
    if locked {
        return Err(ApiError(StatusCode::CONFLICT, "OWNER_RECOVERY_REQUIRED"));
    }
    persist_contact(&mut tx, &contact).await?;
    if let Some(profile) = &request.admission_profile {
        for record in &profile.records {
            profiles::authorize_author(&mut tx, record).await?;
        }
    }
    let old = sqlx::query("SELECT credential,active FROM memberships WHERE device_id=$1")
        .bind(device)
        .fetch_optional(&mut *tx)
        .await?;
    let mut active_old = old
        .as_ref()
        .map(|row| row.try_get::<bool, _>("active"))
        .transpose()?
        .unwrap_or(false);
    let (enforced, device_mode): (bool, String) = sqlx::query_as(
        "SELECT active,device_admission FROM role_policy WHERE singleton=TRUE FOR UPDATE",
    )
    .fetch_one(&mut *tx)
    .await?;
    let (accepted, approved): (Option<bool>, bool) = if enforced {
        let accepted =
            sqlx::query_scalar("SELECT accepted FROM server_account_admission WHERE account_id=$1")
                .bind(&expected.account_id)
                .fetch_optional(&mut *tx)
                .await?;
        let approved: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM server_device_admission WHERE device_id=$1 AND approved)",
        )
        .bind(device)
        .fetch_one(&mut *tx)
        .await?;
        (accepted, approved)
    } else {
        (None, false)
    };
    if enforced
        && (accepted != Some(true) || (device_mode == "administrator_approval" && !approved))
    {
        active_old = false;
    }
    let membership = if active_old {
        let mut current: Signed<Membership> =
            parse(old.as_ref().ok_or_else(denied)?.try_get("credential")?)?;
        let owner: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM server_ownership WHERE account_id=$1)")
                .bind(&expected.account_id)
                .fetch_one(&mut *tx)
                .await?;
        let capabilities = member_capabilities(owner);
        if current.value.capabilities != capabilities {
            current.value.capabilities = capabilities;
            current.value.generation = current.value.generation.checked_add(1).ok_or_else(bad)?;
            current.value.issued_at = time;
            current = s.sign(current.value)?;
            sqlx::query("UPDATE memberships SET credential=$1 WHERE device_id=$2")
                .bind(json(&current)?)
                .bind(device)
                .execute(&mut *tx)
                .await?;
        }
        current
    } else {
        if expected.purpose != "join" {
            return Err(denied());
        }
        let ownership_state: Option<String> = sqlx::query_scalar(
            "SELECT state FROM server_ownership_bootstrap WHERE singleton=TRUE FOR SHARE",
        )
        .fetch_optional(&mut *tx)
        .await?;
        if ownership_state.as_deref() != Some("CLAIMED") {
            return Err(ApiError(
                StatusCode::CONFLICT,
                "CORDS_OWNERSHIP_STATE_CONFLICT",
            ));
        }
        let locked: bool = sqlx::query_scalar(
            "SELECT locked_down FROM server_owner_control WHERE singleton=TRUE FOR SHARE",
        )
        .fetch_one(&mut *tx)
        .await?;
        if locked {
            return Err(ApiError(StatusCode::CONFLICT, "OWNER_RECOVERY_REQUIRED"));
        }
        let burned: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM identity_burns WHERE account_id=$1)")
                .bind(&expected.account_id)
                .fetch_one(&mut *tx)
                .await?;
        let owner: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM server_ownership WHERE account_id=$1)")
                .bind(&expected.account_id)
                .fetch_one(&mut *tx)
                .await?;
        let needs_review = burned
            || if enforced {
                accepted == Some(false)
                    || (accepted != Some(true)
                        && !owner
                        && s.0.join_policy == JoinPolicy::ModeratorApproval)
                    || (device_mode == "administrator_approval" && !approved)
            } else {
                !owner && s.0.join_policy == JoinPolicy::ModeratorApproval
            };
        if needs_review {
            let prior: Option<String> = sqlx::query_scalar(
                "SELECT status FROM membership_requests WHERE device_id=$1 FOR UPDATE",
            )
            .bind(device)
            .fetch_optional(&mut *tx)
            .await?;
            if prior.as_deref() != Some("approved") || burned {
                let result_code = if prior.as_deref() == Some("rejected") {
                    "CORDS_JOIN_REJECTED"
                } else {
                    "CORDS_APPROVAL_PENDING"
                };
                if burned {
                    // Preserve staff visibility of a proven burned identity,
                    // without publishing its picture or permitting admission.
                    sqlx::query("INSERT INTO membership_requests(device_id,account_id,contact,requested_at,status) VALUES($1,$2,$3,$4,'pending') ON CONFLICT(device_id) DO UPDATE SET contact=EXCLUDED.contact,status='pending',admission_profile=NULL")
                        .bind(device).bind(&expected.account_id).bind(json(&contact)?).bind(int(time)?)
                        .execute(&mut *tx).await?;
                } else if prior.is_none() {
                    sqlx::query("INSERT INTO membership_requests(device_id,account_id,contact,requested_at,status) VALUES($1,$2,$3,$4,'pending')")
                        .bind(device).bind(&expected.account_id).bind(json(&contact)?).bind(int(time)?)
                        .execute(&mut *tx).await?;
                } else if prior.as_deref() == Some("pending") {
                    sqlx::query("UPDATE membership_requests SET contact=$2 WHERE device_id=$1 AND account_id=$3 AND status='pending'")
                        .bind(device).bind(json(&contact)?).bind(&expected.account_id)
                        .execute(&mut *tx).await?;
                } else if prior.as_deref() == Some("rejected") {
                    // Report the rejection once to the proven device, then allow a
                    // later fresh request instead of leaving it permanently stuck.
                    sqlx::query("DELETE FROM membership_requests WHERE device_id=$1")
                        .bind(device)
                        .execute(&mut *tx)
                        .await?;
                }
                if prior.as_deref() != Some("rejected")
                    && !burned
                    && let Some(profile) = &request.admission_profile
                {
                    profiles::admission_store(&mut tx, device, profile).await?;
                }
                sqlx::query("UPDATE auth_challenges SET consumed=TRUE,pending_request_hash=$2,pending_idempotency_key=$3,pending_result_code=$4 WHERE id=$1")
                    .bind(&expected.challenge_id)
                    .bind(hash(canonical(&request)?))
                    .bind(&request.idempotency_key)
                    .bind(result_code)
                    .execute(&mut *tx)
                    .await?;
                tx.commit().await?;
                return Err(ApiError(StatusCode::FORBIDDEN, result_code));
            }
        }
        let (member_id, generation) = if let Some(ref old) = old {
            let old: Signed<Membership> = parse(old.try_get("credential")?)?;
            (
                old.value.member_id,
                old.value.generation.checked_add(1).ok_or_else(bad)?,
            )
        } else {
            (id(), 1)
        };
        let credential = s.sign(Membership {
            version: 1,
            server_id: s.0.identity.server_id(),
            member_id,
            account_id: expected.account_id.clone(),
            device_id: device.clone(),
            generation,
            issued_at: time,
            capabilities: member_capabilities(owner),
            status: "active".into(),
        })?;
        sqlx::query("INSERT INTO memberships(device_id,credential,active) VALUES($1,$2,TRUE) ON CONFLICT(device_id) DO UPDATE SET credential=EXCLUDED.credential,active=TRUE")
            .bind(device)
            .bind(json(&credential)?)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM membership_requests WHERE device_id=$1")
            .bind(device)
            .execute(&mut *tx)
            .await?;
        s.record_admission(&mut tx, &expected.account_id, device, false)
            .await?;
        credential
    };
    let expires_at = time + s.0.session_seconds;
    let token = session_token(&s, &expected.challenge_id, expires_at)?;
    sqlx::query("INSERT INTO sessions(token_hash,device_id,expires_at,challenge_id,request_hash,idempotency_key,role_policy_version) VALUES($1,$2,$3,$4,$5,$6,$7)").bind(hash(&token)).bind(device).bind(int(expires_at)?).bind(&expected.challenge_id).bind(hash(canonical(&request)?)).bind(&request.idempotency_key).bind(request.role_policy_version.map(|_| 1_i16)).execute(&mut *tx).await?;
    sqlx::query("UPDATE auth_challenges SET consumed=TRUE WHERE id=$1")
        .bind(&expected.challenge_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(Session {
        token,
        expires_at,
        membership,
    }))
}

#[allow(clippy::too_many_lines)] // Keep proof validation and the atomic state transition auditable together.
async fn claim_ownership(
    State(s): State<Service>,
    Json(request): Json<OwnershipClaim>,
) -> Result<Json<Session>> {
    s.require_policy_client(request.role_policy_version).await?;
    s.limit_ownership()?;
    if request.claim_code.len() != 43
        || request.claim_code.chars().any(char::is_whitespace)
        || request.idempotency_key.is_empty()
        || request.idempotency_key.len() > 128
    {
        return Err(denied());
    }
    let time = now()?;
    validate_contact(&request.contact, time)?;
    let authorization = &request.contact.authorization.value;
    request
        .device_proof
        .verify(&authorization.device_public_key)?;
    request.root_proof.verify(&authorization.root_public_key)?;
    let proof = &request.root_proof.value;
    let supplied_challenge = &request.device_proof.value;
    if proof.version != 1
        || proof.server_id != s.0.identity.server_id()
        || proof.account_id != authorization.account_id
        || proof.device_id != authorization.device_id
        || proof.challenge_hash != hash(canonical(supplied_challenge)?)
    {
        return Err(denied());
    }
    let mut tx = s.0.store.pool().begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('server-ownership',0))")
        .execute(&mut *tx)
        .await?;
    let row = sqlx::query(
        "SELECT challenge,contact,consumed FROM auth_challenges WHERE id=$1 FOR UPDATE",
    )
    .bind(&supplied_challenge.challenge_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(denied)?;
    let expected: Challenge = parse(row.try_get("challenge")?)?;
    let expected_contact: Contact = parse(row.try_get("contact")?)?;
    if row.try_get::<bool, _>("consumed")?
        || expected.purpose != "claim_ownership"
        || expected.expires_at <= time
        || expected.server_id != s.0.identity.server_id()
        || canonical(&expected)? != canonical(supplied_challenge)?
        || canonical(&expected_contact)? != canonical(&request.contact)?
    {
        return Err(denied());
    }
    let bootstrap = sqlx::query("SELECT state,claim_code_hash FROM server_ownership_bootstrap WHERE singleton=TRUE FOR UPDATE")
        .fetch_optional(&mut *tx).await?.ok_or_else(denied)?;
    if bootstrap.try_get::<String, _>("state")? != "UNCLAIMED" {
        return Err(conflict());
    }
    let expected_hash: String = bootstrap.try_get("claim_code_hash")?;
    let presented =
        crate::ownership::claim_code_hash(&s.0.identity.server_id(), &request.claim_code);
    if !bool::from(expected_hash.as_bytes().ct_eq(presented.as_bytes())) {
        return Err(denied());
    }
    persist_contact(&mut tx, &request.contact).await?;
    let old: Option<String> =
        sqlx::query_scalar("SELECT credential FROM memberships WHERE device_id=$1 FOR UPDATE")
            .bind(&authorization.device_id)
            .fetch_optional(&mut *tx)
            .await?;
    let (member_id, generation) = if let Some(old) = old {
        let old: Signed<Membership> = parse(&old)?;
        (old.value.member_id, old.value.generation.saturating_add(1))
    } else {
        (id(), 1)
    };
    let membership = s.sign(Membership {
        version: 1,
        server_id: s.0.identity.server_id(),
        member_id,
        account_id: authorization.account_id.clone(),
        device_id: authorization.device_id.clone(),
        generation,
        issued_at: time,
        capabilities: member_capabilities(true),
        status: "active".into(),
    })?;
    sqlx::query("INSERT INTO memberships(device_id,credential,active) VALUES($1,$2,TRUE) ON CONFLICT(device_id) DO UPDATE SET credential=EXCLUDED.credential,active=TRUE")
        .bind(&authorization.device_id)
        .bind(json(&membership)?)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO server_ownership(singleton,account_id,claimed_by_device_id,claimed_at) VALUES(TRUE,$1,$2,$3)")
        .bind(&authorization.account_id)
        .bind(&authorization.device_id)
        .bind(int(time)?)
        .execute(&mut *tx)
        .await?;
    s.record_admission(
        &mut tx,
        &authorization.account_id,
        &authorization.device_id,
        true,
    )
    .await?;
    sqlx::query("UPDATE server_ownership_bootstrap SET state='CLAIMED',claim_code_hash=NULL,claimed_at=$1,generation=generation+1 WHERE singleton=TRUE AND state='UNCLAIMED'")
        .bind(int(time)?).execute(&mut *tx).await?;
    let expires_at = time + s.0.session_seconds;
    let token = session_token(&s, &expected.challenge_id, expires_at)?;
    sqlx::query("INSERT INTO sessions(token_hash,device_id,expires_at,challenge_id,request_hash,idempotency_key,role_policy_version) VALUES($1,$2,$3,$4,$5,$6,$7)")
        .bind(hash(&token)).bind(&authorization.device_id).bind(int(expires_at)?).bind(&expected.challenge_id).bind(hash(canonical(&request.root_proof)?)).bind(&request.idempotency_key).bind(request.role_policy_version.map(|_| 1_i16)).execute(&mut *tx).await?;
    sqlx::query("UPDATE auth_challenges SET consumed=TRUE WHERE id=$1")
        .bind(&expected.challenge_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(Session {
        token,
        expires_at,
        membership,
    }))
}

async fn persist_contact(tx: &mut Tx<'_>, contact: &Contact) -> Result<()> {
    let authorization = &contact.authorization.value;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
        .bind(&authorization.account_id)
        .execute(&mut **tx)
        .await?;
    let head: Option<String> =
        sqlx::query_scalar("SELECT authorization_record FROM account_heads WHERE account_id=$1")
            .bind(&authorization.account_id)
            .fetch_optional(&mut **tx)
            .await?;
    if let Some(head) = head {
        lifecycle::validate_current_head(tx, &parse(&head)?, &contact.authorization).await?;
    } else if authorization.generation != 1 || authorization.previous_record_hash.is_some() {
        return Err(denied());
    }
    let revoked: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM device_revocations WHERE device_id=$1)")
            .bind(&authorization.device_id)
            .fetch_one(&mut **tx)
            .await?;
    if revoked {
        return Err(denied());
    }
    sqlx::query("INSERT INTO account_heads(account_id,authorization_record) VALUES($1,$2) ON CONFLICT(account_id) DO UPDATE SET authorization_record=EXCLUDED.authorization_record").bind(&authorization.account_id).bind(json(&contact.authorization)?).execute(&mut **tx).await?;
    // A conflicting global device ID must not inherit another account's membership.
    let affected = sqlx::query("INSERT INTO device_contacts(device_id,account_id,contact) VALUES($1,$2,$3) ON CONFLICT(device_id) DO UPDATE SET contact=EXCLUDED.contact WHERE device_contacts.account_id=EXCLUDED.account_id")
        .bind(&authorization.device_id).bind(&authorization.account_id).bind(json(contact)?).execute(&mut **tx).await?.rows_affected();
    if affected != 1 {
        return Err(denied());
    }
    Ok(())
}

async fn recover_session(
    s: &Service,
    tx: &mut Tx<'_>,
    request: &SessionRequest,
    expected: &Challenge,
    time: u64,
) -> Result<Json<Session>> {
    let pending = sqlx::query("SELECT pending_request_hash,pending_idempotency_key,pending_result_code FROM auth_challenges WHERE id=$1")
        .bind(&expected.challenge_id).fetch_one(&mut **tx).await?;
    if let (Some(request_hash), Some(key)) = (
        pending.try_get::<Option<String>, _>("pending_request_hash")?,
        pending.try_get::<Option<String>, _>("pending_idempotency_key")?,
    ) {
        if request_hash != hash(canonical(request)?) || key != request.idempotency_key {
            return Err(conflict());
        }
        let code: Option<String> = pending.try_get("pending_result_code")?;
        return Err(ApiError(
            StatusCode::FORBIDDEN,
            if code.as_deref() == Some("CORDS_JOIN_REJECTED") {
                "CORDS_JOIN_REJECTED"
            } else {
                "CORDS_APPROVAL_PENDING"
            },
        ));
    }
    let old=sqlx::query("SELECT s.expires_at,s.request_hash,s.idempotency_key,m.credential FROM sessions s JOIN memberships m ON m.device_id=s.device_id WHERE s.challenge_id=$1 AND s.active AND m.active").bind(&expected.challenge_id).fetch_optional(&mut **tx).await?.ok_or_else(denied)?;
    let expiry = uint(old.try_get("expires_at")?)?;
    if old.try_get::<String, _>("request_hash")? != hash(canonical(&request)?)
        || old.try_get::<String, _>("idempotency_key")? != request.idempotency_key
        || expiry <= time
    {
        return Err(denied());
    }
    let token = session_token(s, &expected.challenge_id, expiry)?;
    s.authenticate_token(&token, "channel.read").await?;
    Ok(Json(Session {
        token,
        expires_at: expiry,
        membership: parse(old.try_get("credential")?)?,
    }))
}

async fn members(
    State(s): State<Service>,
    headers: HeaderMap,
    Query(page): Query<MembershipPage>,
) -> Result<Json<Vec<Contact>>> {
    let member = s.authenticate(&headers, "channel.read").await?;
    if page.after.len() > 128 {
        return Err(bad());
    }
    let mut tx = s.0.store.pool().begin().await?;
    s.authorize_session(&mut tx, &headers, &member).await?;
    s.require_current_policy(
        &mut tx,
        &member.value,
        cords_protocol::roles::Permission::ViewServer,
        None,
    )
    .await?;
    let values:Vec<String>=sqlx::query_scalar("SELECT d.contact FROM device_contacts d JOIN memberships m ON m.device_id=d.device_id WHERE m.active AND d.device_id>$1 ORDER BY d.device_id LIMIT 16").bind(page.after).fetch_all(&mut *tx).await?;
    let result = values.iter().map(|v| parse(v)).collect::<Result<_>>()?;
    tx.commit().await?;
    Ok(Json(result))
}
#[derive(Default, Deserialize)]
struct MembershipPage {
    #[serde(default)]
    after: String,
    #[serde(default)]
    profiles: bool,
}
async fn membership_requests(
    State(s): State<Service>,
    headers: HeaderMap,
    Query(page): Query<MembershipPage>,
) -> Result<Json<Vec<MembershipRequest>>> {
    let member = s.authenticate(&headers, "channel.read").await?;
    let mut tx = s.0.store.pool().begin().await?;
    s.authorize_session(&mut tx, &headers, &member).await?;
    s.require_admission_reviewer(&mut tx, &member.value, None)
        .await?;
    if page.after.len() > 128 {
        return Err(bad());
    }
    let rows = sqlx::query("SELECT r.account_id,r.device_id,r.requested_at,r.status,r.contact,(b.account_id IS NOT NULL) AS identity_burned,(r.admission_profile IS NOT NULL AND b.account_id IS NULL) AS has_profile FROM membership_requests r LEFT JOIN identity_burns b ON b.account_id=r.account_id WHERE r.status IN ('pending','rejected') AND r.device_id>$1 ORDER BY r.device_id LIMIT 16")
        .bind(page.after).fetch_all(&mut *tx).await?;
    let result = rows
        .into_iter()
        .map(|row| {
            let contact: Contact = parse(row.try_get("contact")?)?;
            Ok(MembershipRequest {
                account_id: row.try_get("account_id")?,
                device_id: row.try_get("device_id")?,
                requested_at: uint(row.try_get("requested_at")?)?,
                status: row.try_get("status")?,
                identity_burned: row.try_get("identity_burned")?,
                has_profile: page.profiles && row.try_get("has_profile")?,
                user_card: contact.user_card,
                authorization: Some(contact.authorization),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    tx.commit().await?;
    Ok(Json(result))
}
async fn approve_membership(
    State(s): State<Service>,
    headers: HeaderMap,
    Path(device): Path<String>,
) -> Result<Json<Signed<Membership>>> {
    let actor = s.authenticate(&headers, "channel.read").await?;
    let mut tx = s.0.store.pool().begin().await?;
    s.authorize_mutation(&mut tx, &headers, &actor, None)
        .await?;

    let row =
        sqlx::query("SELECT account_id,contact,status FROM membership_requests WHERE device_id=$1")
            .bind(&device)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(denied)?;
    if !matches!(
        row.try_get::<String, _>("status")?.as_str(),
        "pending" | "rejected"
    ) {
        return Err(conflict());
    }
    let contact: Contact = parse(row.try_get("contact")?)?;
    validate_contact(&contact, now()?)?;
    let account: String = row.try_get("account_id")?;
    if contact.authorization.value.account_id != account
        || contact.authorization.value.device_id != device
    {
        return Err(denied());
    }
    // Revalidate revocation and the current account head at the approval boundary.
    // Session/status refresh takes the identity lock before the request row. Keep
    // that order here, then recheck the unlocked request read before accepting it.
    persist_contact(&mut tx, &contact).await?;
    s.require_admission_reviewer(&mut tx, &actor.value, Some(&account))
        .await?;
    let reviewed = sqlx::query(
        "SELECT account_id,contact,status FROM membership_requests WHERE device_id=$1 FOR UPDATE",
    )
    .bind(&device)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(conflict)?;
    if reviewed.try_get::<String, _>("account_id")? != account
        || !matches!(
            reviewed.try_get::<String, _>("status")?.as_str(),
            "pending" | "rejected"
        )
    {
        return Err(conflict());
    }
    // A refresh may replace its signed presentation card while approval waits.
    // Review the latest evidence under the already-held identity lock rather
    // than rejecting a harmless timestamp/name update. Identity is never inferred
    // from that presentation label, and current generation/revocation still apply.
    let latest: Contact = parse(reviewed.try_get("contact")?)?;
    validate_contact(&latest, now()?)?;
    if latest.authorization.value.account_id != account
        || latest.authorization.value.device_id != device
    {
        return Err(denied());
    }
    persist_contact(&mut tx, &latest).await?;
    let time = now()?;
    let old: Option<String> =
        sqlx::query_scalar("SELECT credential FROM memberships WHERE device_id=$1 FOR UPDATE")
            .bind(&device)
            .fetch_optional(&mut *tx)
            .await?;
    let (member_id, generation) = if let Some(old) = old {
        let old: Signed<Membership> = parse(&old)?;
        (
            old.value.member_id,
            old.value.generation.checked_add(1).ok_or_else(bad)?,
        )
    } else {
        (id(), 1)
    };
    let credential = s.sign(Membership {
        version: 1,
        server_id: s.0.identity.server_id(),
        member_id,
        account_id: account,
        device_id: device.clone(),
        generation,
        issued_at: time,
        capabilities: member_capabilities(false),
        status: "active".into(),
    })?;
    sqlx::query("INSERT INTO memberships(device_id,credential,active) VALUES($1,$2,TRUE) ON CONFLICT(device_id) DO UPDATE SET credential=EXCLUDED.credential,active=TRUE")
        .bind(&device)
        .bind(json(&credential)?)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE membership_requests SET status='approved',admission_profile=NULL,decided_by=$2,decided_at=$3 WHERE device_id=$1")
        .bind(&device).bind(&actor.value.device_id).bind(int(time)?).execute(&mut *tx).await?;
    s.record_admission(&mut tx, &credential.value.account_id, &device, true)
        .await?;
    tx.commit().await?;
    Ok(Json(credential))
}
async fn reject_membership(
    State(s): State<Service>,
    headers: HeaderMap,
    Path(device): Path<String>,
) -> Result<StatusCode> {
    let actor = s.authenticate(&headers, "channel.read").await?;
    let mut tx = s.0.store.pool().begin().await?;
    s.authorize_mutation(&mut tx, &headers, &actor, None)
        .await?;

    let account: String =
        sqlx::query_scalar("SELECT account_id FROM membership_requests WHERE device_id=$1")
            .bind(&device)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(denied)?;
    s.require_admission_reviewer(&mut tx, &actor.value, Some(&account))
        .await?;
    let changed = sqlx::query("UPDATE membership_requests SET status='rejected',decided_by=$2,decided_at=$3 WHERE device_id=$1 AND status='pending'")
        .bind(&device).bind(&actor.value.device_id).bind(int(now()?)?).execute(&mut *tx).await?.rows_affected();
    if changed != 1 {
        return Err(conflict());
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
async fn upload_package(
    State(s): State<Service>,
    headers: HeaderMap,
    Json(request): Json<KeyPackageUpload>,
) -> Result<Json<String>> {
    let member = s.authenticate(&headers, "keypackage.publish").await?;
    let device = &member.value.device_id;
    let stored: String =
        sqlx::query_scalar("SELECT contact FROM device_contacts WHERE device_id=$1")
            .bind(device)
            .fetch_one(s.0.store.pool())
            .await?;
    let contact: Contact = parse(&stored)?;
    let bytes = decode(&request.key_package)?;
    cords_crypto::conversation::ConversationCrypto::validate_key_package(
        &bytes,
        device,
        &decode(&contact.mls_binding.value.mls_public_key)?,
    )?;
    let mut tx = s.0.store.pool().begin().await?;
    let scope = format!("keypackage:{device}");
    s.authorize_session(&mut tx, &headers, &member).await?;
    s.require_current_policy(
        &mut tx,
        &member.value,
        cords_protocol::roles::Permission::PublishKeyPackage,
        None,
    )
    .await?;
    s.authorize_mutation(&mut tx, &headers, &member, None)
        .await?;
    if let Some(result) = previous(&mut tx, &scope, &request.idempotency_key, &request).await? {
        return Ok(Json(result));
    }
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM key_packages WHERE device_id=$1 AND NOT consumed")
            .bind(device)
            .fetch_one(&mut *tx)
            .await?;
    if count >= 32 {
        return Err(conflict());
    }
    let package_id = hash(bytes);
    sqlx::query("INSERT INTO key_packages(id,device_id,package) VALUES($1,$2,$3)")
        .bind(&package_id)
        .bind(device)
        .bind(&request.key_package)
        .execute(&mut *tx)
        .await?;
    remember(
        &mut tx,
        &scope,
        &request.idempotency_key,
        &request,
        &package_id,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(package_id))
}
async fn packages(
    State(s): State<Service>,
    headers: HeaderMap,
    Path(account): Path<String>,
) -> Result<Json<Vec<String>>> {
    let member = s.authenticate(&headers, "channel.read").await?;
    if account.len() > 128 {
        return Err(bad());
    }
    let mut tx = s.0.store.pool().begin().await?;
    s.authorize_session(&mut tx, &headers, &member).await?;
    s.require_current_policy(
        &mut tx,
        &member.value,
        cords_protocol::roles::Permission::ViewServer,
        None,
    )
    .await?;
    let result = sqlx::query_scalar("SELECT k.package FROM key_packages k JOIN device_contacts d ON d.device_id=k.device_id JOIN memberships m ON m.device_id=d.device_id WHERE d.account_id=$1 AND m.active AND NOT k.consumed AND k.reserved_by IS NULL LIMIT 32").bind(account).fetch_all(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(result))
}

async fn create_channel(
    State(s): State<Service>,
    headers: HeaderMap,
    Json(request): Json<ChannelCreate>,
) -> Result<Json<String>> {
    let member = s.authenticate(&headers, "channel.create").await?;
    if request.name.is_empty() || request.name.chars().count() > 100 {
        return Err(bad());
    }
    let mut tx = s.0.store.pool().begin().await?;
    let scope = format!("channel:{}", member.value.device_id);
    s.authorize_mutation(&mut tx, &headers, &member, None)
        .await?;
    let active: bool = sqlx::query_scalar("SELECT active FROM role_policy WHERE singleton=TRUE")
        .fetch_one(&mut *tx)
        .await?;
    if active {
        s.require_current_policy(
            &mut tx,
            &member.value,
            cords_protocol::roles::Permission::CreateChannels,
            None,
        )
        .await?;
    } else {
        // Older credentials cannot retain the former public channel.create grant.
        let owner: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM server_ownership WHERE account_id=$1)")
                .bind(&member.value.account_id)
                .fetch_one(&mut *tx)
                .await?;
        if !owner {
            return Err(denied());
        }
    }
    if let Some(result) = previous(&mut tx, &scope, &request.idempotency_key, &request).await? {
        return Ok(Json(result));
    }
    let route = id();
    sqlx::query("INSERT INTO channels(id,name,creator,confidentiality_mode,created_at) VALUES($1,$2,$3,$4,$5)")
        .bind(&route)
        .bind(&request.name)
        .bind(&member.value.device_id)
        .bind(request.confidentiality_mode.as_str())
        .bind(int(now()?)?)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO channel_members(channel_id,device_id) VALUES($1,$2)")
        .bind(&route)
        .bind(&member.value.device_id)
        .execute(&mut *tx)
        .await?;
    s.initialize_channel_access(&mut tx, &member.value, &route, request.confidentiality_mode)
        .await?;
    remember(&mut tx, &scope, &request.idempotency_key, &request, &route).await?;
    tx.commit().await?;
    let _ = s.0.notifications.send(Notice::AccessChanged);
    Ok(Json(route))
}
async fn channel_view(s: &Service, route: &str) -> Result<Channel> {
    let mut tx = s.0.store.pool().begin().await?;
    let view = signed_channel_view(s, &mut tx, route).await?;
    tx.commit().await?;
    Ok(view)
}
async fn signed_channel_view(s: &Service, tx: &mut Tx<'_>, route: &str) -> Result<Channel> {
    let mut view = channel_view_in(tx, route).await?;
    let row = sqlx::query(
        "SELECT created_at,retired,succession,predecessor_succession FROM channels WHERE id=$1",
    )
    .bind(route)
    .fetch_one(&mut **tx)
    .await?;
    view.identity = Some(s.sign(ChannelIdentity {
        version: 1,
        server_id: s.0.identity.server_id(),
        channel_id: route.into(),
        name: view.name.clone(),
        creator_device_id: view.creator_device_id.clone(),
        confidentiality_mode: view.confidentiality_mode,
        created_at: uint(row.try_get("created_at")?)?,
    })?);
    let succession = row
        .try_get::<Option<String>, _>("succession")?
        .map(|v| parse(&v))
        .transpose()?;
    let predecessor_succession = row
        .try_get::<Option<String>, _>("predecessor_succession")?
        .map(|v| parse(&v))
        .transpose()?;
    let retired = row.try_get("retired")?;
    view.transition = Some(Box::new(s.sign(ChannelTransition {
        version: 1,
        server_id: s.0.identity.server_id(),
        channel_id: route.into(),
        retired,
        generation: if retired {
            3
        } else if predecessor_succession.is_some() {
            2
        } else {
            0
        },
        succession,
        predecessor_succession,
    })?));
    Ok(view)
}

async fn replace_channel(
    State(s): State<Service>,
    headers: HeaderMap,
    Path(route): Path<String>,
    Json(request): Json<ChannelReplace>,
) -> Result<Json<String>> {
    let member = s.authenticate(&headers, "channel.create").await?;
    let mut tx = s.0.store.pool().begin().await?;
    s.authorize_mutation(&mut tx, &headers, &member, None)
        .await?;
    let scope = format!("replace:{route}:{}", member.value.device_id);
    if let Some(result) = previous(&mut tx, &scope, &request.idempotency_key, &request).await? {
        return Ok(Json(result));
    }
    s.authorize_channel_mutation(
        &mut tx,
        &headers,
        &member,
        &route,
        cords_protocol::roles::Permission::ManageChannel,
    )
    .await?;
    let owner: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM server_ownership WHERE account_id=$1)")
            .bind(&member.value.account_id)
            .fetch_one(&mut *tx)
            .await?;
    if !owner {
        return Err(denied());
    }
    let v = &request.record.value;
    let key = encode(s.0.identity.signing_key.verifying_key().as_bytes());
    v.predecessor.verify(&key)?;
    validate_contact(&v.initiator, now()?)?;
    request
        .record
        .verify(&v.initiator.authorization.value.device_public_key)?;
    let predecessor = channel_view_in(&mut tx, &route).await?;
    let stored: String =
        sqlx::query_scalar("SELECT contact FROM device_contacts WHERE device_id=$1")
            .bind(&member.value.device_id)
            .fetch_one(&mut *tx)
            .await?;
    let stored: Contact = parse(&stored)?;
    if v.version != 1
        || v.server_id != s.0.identity.server_id()
        || v.predecessor.value.server_id != v.server_id
        || v.predecessor.value.channel_id != route
        || v.predecessor.value.confidentiality_mode != predecessor.confidentiality_mode
        || v.predecessor.value.creator_device_id != predecessor.creator_device_id
        || v.predecessor.value.name != predecessor.name
        || canonical(&stored.authorization)? != canonical(&v.initiator.authorization)?
        || canonical(&v.membership)? != canonical(&member)?
        || v.name.is_empty()
        || v.name.chars().count() > 100
        || uuid::Uuid::parse_str(&v.successor_channel_id).is_err()
        || v.successor_channel_id == route
        || uuid::Uuid::parse_str(&v.nonce).is_err()
        || v.issued_at > now()?.saturating_add(cords_identity::STATEMENT_CLOCK_SKEW_SECONDS)
        || now()?.saturating_sub(v.issued_at) > 300
    {
        return Err(bad());
    }
    let pending: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM roster_operations WHERE channel_id=$1 AND NOT complete AND NOT cancelled)",
    )
    .bind(&route)
    .fetch_one(&mut *tx)
    .await?;
    let removing: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM pending_policy_removals WHERE channel_id=$1)",
    )
    .bind(&route)
    .fetch_one(&mut *tx)
    .await?;
    if request.recovery.is_some() {
        recovery::validate(&s, &mut tx, &member.value, &route, &request).await?;
    } else if pending || removing {
        return Err(conflict());
    }
    let evidence = json(&request.record)?;
    sqlx::query("INSERT INTO channels(id,name,creator,confidentiality_mode,created_at,predecessor_succession,replaces_channel_id) VALUES($1,$2,$3,$4,$5,$6,$7)")
        .bind(&v.successor_channel_id).bind(&v.name).bind(&member.value.device_id)
        .bind(v.confidentiality_mode.as_str()).bind(int(now()?)?).bind(&evidence).bind(&route)
        .execute(&mut *tx).await?;
    sqlx::query("INSERT INTO channel_members(channel_id,device_id) VALUES($1,$2)")
        .bind(&v.successor_channel_id)
        .bind(&member.value.device_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE channels SET retired=TRUE,succession=$1 WHERE id=$2")
        .bind(evidence)
        .bind(&route)
        .execute(&mut *tx)
        .await?;
    s.initialize_channel_access(
        &mut tx,
        &member.value,
        &v.successor_channel_id,
        v.confidentiality_mode,
    )
    .await?;
    if request.recovery.is_some() {
        recovery::record(&mut tx, &route, &request).await?;
    }
    remember(
        &mut tx,
        &scope,
        &request.idempotency_key,
        &request,
        &v.successor_channel_id,
    )
    .await?;
    tx.commit().await?;
    let _ = s.0.notifications.send(Notice::AccessChanged);
    Ok(Json(v.successor_channel_id.clone()))
}

async fn retire_channel(
    State(s): State<Service>,
    headers: HeaderMap,
    Path(route): Path<String>,
    Json(key): Json<String>,
) -> Result<Json<bool>> {
    let member = s.authenticate(&headers, "channel.read").await?;
    let mut tx = s.0.store.pool().begin().await?;
    s.authorize_mutation(&mut tx, &headers, &member, None)
        .await?;
    let scope = format!("retire:{route}:{}", member.value.device_id);
    if let Some(result) = previous(&mut tx, &scope, &key, &key).await? {
        return Ok(Json(result));
    }
    s.authorize_channel_mutation(
        &mut tx,
        &headers,
        &member,
        &route,
        cords_protocol::roles::Permission::RetireChannel,
    )
    .await?;
    let pending: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM roster_operations WHERE channel_id=$1 AND NOT complete AND NOT cancelled)",
    )
    .bind(&route)
    .fetch_one(&mut *tx)
    .await?;
    if pending {
        return Err(conflict());
    }
    sqlx::query("UPDATE channels SET retired=TRUE WHERE id=$1")
        .bind(&route)
        .execute(&mut *tx)
        .await?;
    remember(&mut tx, &scope, &key, &key, &true).await?;
    tx.commit().await?;
    let _ = s.0.notifications.send(Notice::AccessChanged);
    Ok(Json(true))
}
fn roster_contact(record: &str) -> Result<Contact> {
    let mut contact: Contact = parse(record)?;
    // Presentation is paginated separately; do not multiply avatar blobs in MLS epoch snapshots.
    contact.user_card = None;
    Ok(contact)
}
async fn channel_view_in(tx: &mut Tx<'_>, route: &str) -> Result<Channel> {
    let row = sqlx::query("SELECT name,creator,epoch,binding,confidentiality_mode FROM channels WHERE id=$1 FOR SHARE")
        .bind(route)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(denied)?;
    let contacts:Vec<String>=sqlx::query_scalar("SELECT d.contact FROM channel_members m JOIN device_contacts d ON d.device_id=m.device_id WHERE m.channel_id=$1 AND m.active ORDER BY d.device_id").bind(route).fetch_all(&mut **tx).await?;
    Ok(Channel {
        joined_sequence: None,
        confidentiality_mode: if row.try_get::<String, _>("confidentiality_mode")? == "public" {
            ConfidentialityMode::Public
        } else {
            ConfidentialityMode::Encrypted
        },
        identity: None,
        transition: None,
        requires_public_acknowledgement: false,
        locally_archived: false,
        channel_id: route.into(),
        name: row.try_get("name")?,
        creator_device_id: row.try_get("creator")?,
        epoch: uint(row.try_get("epoch")?)?,
        members: contacts
            .iter()
            .map(|v| roster_contact(v))
            .collect::<Result<_>>()?,
        binding: row
            .try_get::<Option<String>, _>("binding")?
            .map(|v| parse(&v))
            .transpose()?,
    })
}
async fn channels(State(s): State<Service>, headers: HeaderMap) -> Result<Json<Vec<Channel>>> {
    let member = s.authenticate(&headers, "channel.read").await?;
    let mut tx = s.0.store.pool().begin().await?;
    s.authorize_session(&mut tx, &headers, &member).await?;
    s.require_current_policy(
        &mut tx,
        &member.value,
        cords_protocol::roles::Permission::ViewServer,
        None,
    )
    .await?;
    let rows = sqlx::query("SELECT c.id,EXISTS(SELECT 1 FROM channel_members m WHERE m.channel_id=c.id AND m.device_id=$1 AND m.active AND m.delivery_active) AS joined FROM channels c ORDER BY c.id LIMIT 1000")
        .bind(&member.value.device_id).fetch_all(&mut *tx).await?;
    let mut result = Vec::new();
    for row in rows {
        let route: String = row.try_get("id")?;
        match s
            .require_current_policy(
                &mut tx,
                &member.value,
                cords_protocol::roles::Permission::ViewChannel,
                Some(&route),
            )
            .await
        {
            Ok(()) => (),
            Err(error) if error.0 == StatusCode::FORBIDDEN => continue,
            Err(error) => return Err(error),
        }
        let readable = match s
            .require_current_policy(
                &mut tx,
                &member.value,
                cords_protocol::roles::Permission::ReadMessages,
                Some(&route),
            )
            .await
        {
            Ok(()) => true,
            Err(error) if error.0 == StatusCode::FORBIDDEN => false,
            Err(error) => return Err(error),
        };
        // Navigation exposes readable channels, not metadata-only invitations.
        // MLS device eligibility remains independent of account/role grants.
        if !readable {
            continue;
        }
        let view = signed_channel_view(&s, &mut tx, &route).await?;
        if !row.try_get::<bool, _>("joined")?
            && view.confidentiality_mode == ConfidentialityMode::Encrypted
        {
            continue;
        }
        result.push(view);
    }
    tx.commit().await?;
    Ok(Json(result))
}
#[derive(Deserialize)]
struct ChannelQuery {
    epoch: Option<u64>,
}
async fn channel(
    State(s): State<Service>,
    headers: HeaderMap,
    Path(route): Path<String>,
    Query(query): Query<ChannelQuery>,
) -> Result<Json<Channel>> {
    let member = s.authenticate(&headers, "channel.read").await?;
    s.route_access(&route, &member.value, false).await?;
    let mut tx = s.0.store.pool().begin().await?;
    s.authorize_session(&mut tx, &headers, &member).await?;
    s.require_current_policy(
        &mut tx,
        &member.value,
        cords_protocol::roles::Permission::ReadMessages,
        Some(&route),
    )
    .await?;
    let current = signed_channel_view(&s, &mut tx, &route).await?;
    let mut result = if let Some(epoch) = query.epoch {
        let view: Option<String> =
            sqlx::query_scalar("SELECT view FROM channel_epochs WHERE channel_id=$1 AND epoch=$2")
                .bind(&route)
                .bind(int(epoch)?)
                .fetch_optional(&mut *tx)
                .await?;
        if let Some(view) = view {
            let mut historical: Channel = parse(&view)?;
            historical.identity = current.identity;
            historical.transition = current.transition;
            historical.confidentiality_mode = current.confidentiality_mode;
            historical
        } else {
            if current.epoch != epoch {
                return Err(conflict());
            }
            current
        }
    } else {
        current
    };
    let enforced: bool = sqlx::query_scalar("SELECT active FROM role_policy WHERE singleton=TRUE")
        .fetch_one(&mut *tx)
        .await?;
    if enforced
        && query.epoch.is_none()
        && result.confidentiality_mode == ConfidentialityMode::Encrypted
    {
        let sequence: i64 = sqlx::query_scalar("SELECT joined_sequence FROM channel_members WHERE channel_id=$1 AND device_id=$2 AND active AND delivery_active")
            .bind(&route).bind(&member.value.device_id).fetch_one(&mut *tx).await?;
        result.joined_sequence = Some(uint(sequence)?);
    }
    tx.commit().await?;
    Ok(Json(result))
}

async fn roster(
    State(s): State<Service>,
    headers: HeaderMap,
    Path(route): Path<String>,
    Json(request): Json<RosterRequest>,
) -> Result<Json<RosterOperation>> {
    let member = s.authenticate(&headers, "channel.mls.commit").await?;
    s.route_access(&route, &member.value, true).await?;
    if channel_view(&s, &route).await?.confidentiality_mode != ConfidentialityMode::Encrypted {
        return Err(bad());
    }
    let mut tx = s.0.store.pool().begin().await?;
    let scope = format!("roster:{route}:{}", member.value.device_id);
    s.lock_roster_target(&mut tx, &request.target_device_id)
        .await?;
    s.authorize_channel_mutation(
        &mut tx,
        &headers,
        &member,
        &route,
        cords_protocol::roles::Permission::CommitMls,
    )
    .await?;
    if let Some(result) = previous(&mut tx, &scope, &request.idempotency_key, &request).await? {
        return Ok(Json(result));
    }
    let pending_removal: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM pending_policy_removals WHERE channel_id=$1 AND device_id=$2)",
    )
    .bind(&route)
    .bind(&request.target_device_id)
    .fetch_one(&mut *tx)
    .await?;
    if request.action != RosterAction::Remove || !pending_removal {
        s.require_current_policy(
            &mut tx,
            &member.value,
            cords_protocol::roles::Permission::ManageChannelMembers,
            Some(&route),
        )
        .await?;
    }
    let epoch: i64 = sqlx::query_scalar("SELECT epoch FROM channels WHERE id=$1 FOR UPDATE")
        .bind(&route)
        .fetch_one(&mut *tx)
        .await?;
    let exists:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM channel_members WHERE channel_id=$1 AND device_id=$2 AND active)").bind(&route).bind(&request.target_device_id).fetch_one(&mut *tx).await?;
    if request.action == RosterAction::Remove {
        if !exists || request.target_device_id == member.value.device_id {
            return Err(denied());
        }
        let result = lifecycle::reserve_removal(
            &mut tx,
            &route,
            &member.value.device_id,
            &request.target_device_id,
            epoch,
        )
        .await?;
        let policy = crate::authorization::persistence::load(&mut tx).await?;
        if policy.active {
            let account: String =
                sqlx::query_scalar("SELECT account_id FROM device_contacts WHERE device_id=$1")
                    .bind(&request.target_device_id)
                    .fetch_one(&mut *tx)
                    .await?;
            let proof = s.sign(cords_protocol::roles::ChannelAccessRemoval {
                version: 1,
                server_id: s.0.identity.server_id(),
                channel_id: route.clone(),
                account_id: account,
                device_id: request.target_device_id.clone(),
                policy_revision: uint(policy.revision)?,
                channel_epoch: uint(epoch)?,
                issued_at: now()?,
            })?;
            sqlx::query("INSERT INTO pending_policy_removals(channel_id,device_id) VALUES($1,$2) ON CONFLICT DO NOTHING")
                .bind(&route).bind(&request.target_device_id).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO channel_policy_removal_proofs(channel_id,device_id,proof) VALUES($1,$2,$3) ON CONFLICT DO NOTHING")
                .bind(&route).bind(&request.target_device_id).bind(json(&proof)?).execute(&mut *tx).await?;
        }
        remember(&mut tx, &scope, &request.idempotency_key, &request, &result).await?;
        tx.commit().await?;
        let _ =
            s.0.notifications
                .send(Notice::DeviceAccessChanged(request.target_device_id));
        return Ok(Json(result));
    }
    if exists {
        return Err(conflict());
    }
    s.require_enrollment(&mut tx, &request.target_device_id, &route)
        .await?;
    let contact:String=sqlx::query_scalar("SELECT d.contact FROM device_contacts d JOIN memberships m ON m.device_id=d.device_id WHERE d.device_id=$1 AND m.active").bind(&request.target_device_id).fetch_optional(&mut *tx).await?.ok_or_else(denied)?;
    let target: Contact = roster_contact(&contact)?;
    validate_contact(&target, now()?)?;
    let package=sqlx::query("SELECT id,package FROM key_packages WHERE device_id=$1 AND NOT consumed AND reserved_by IS NULL ORDER BY id LIMIT 1 FOR UPDATE").bind(&request.target_device_id).fetch_optional(&mut *tx).await?.ok_or_else(conflict)?;
    let operation_id = id();
    sqlx::query("UPDATE key_packages SET reserved_by=$1 WHERE id=$2")
        .bind(&operation_id)
        .bind(package.try_get::<String, _>("id")?)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO roster_operations(id,channel_id,requester,target,base_epoch,package_id) VALUES($1,$2,$3,$4,$5,$6)").bind(&operation_id).bind(&route).bind(&member.value.device_id).bind(&request.target_device_id).bind(epoch).bind(package.try_get::<String,_>("id")?).execute(&mut *tx).await?;
    let result = RosterOperation {
        action: RosterAction::Add,
        operation_id,
        base_epoch: uint(epoch)?,
        target,
        key_package: package.try_get("package")?,
    };
    remember(&mut tx, &scope, &request.idempotency_key, &request, &result).await?;
    tx.commit().await?;
    Ok(Json(result))
}

async fn append(tx: &mut Tx<'_>, envelope: EventUpload) -> Result<RouteEvent> {
    let sequence: i64 = sqlx::query_scalar(
        "UPDATE channels SET next_sequence=next_sequence+1 WHERE id=$1 RETURNING next_sequence-1",
    )
    .bind(&envelope.route_id)
    .fetch_one(&mut **tx)
    .await?;
    let received = now()?;
    sqlx::query("INSERT INTO route_events(route_id,sequence,event_id,envelope,received_at) VALUES($1,$2,$3,$4,$5)").bind(&envelope.route_id).bind(sequence).bind(&envelope.event_id).bind(json(&envelope)?).bind(int(received)?).execute(&mut **tx).await?;
    Ok(RouteEvent {
        envelope,
        server_sequence: uint(sequence)?,
        server_received_at: received,
    })
}
async fn commit(
    State(s): State<Service>,
    headers: HeaderMap,
    Path(route): Path<String>,
    Json(request): Json<CommitUpload>,
) -> Result<Json<RouteEvent>> {
    let member = s.authenticate(&headers, "channel.mls.commit").await?;
    s.route_access(&route, &member.value, true).await?;
    if channel_view(&s, &route).await?.confidentiality_mode != ConfidentialityMode::Encrypted {
        return Err(bad());
    }
    let current = channel_view(&s, &route).await?;
    let creator = current
        .members
        .iter()
        .find(|c| c.authorization.value.device_id == member.value.device_id)
        .ok_or_else(denied)?;
    request
        .binding
        .verify(&creator.authorization.value.device_public_key)?;
    let binding = &request.binding.value;
    if binding.version != 1
        || binding.server_id != s.0.identity.server_id()
        || binding.channel_id != route
        || binding.group_id != route
        || binding.creator_device_id != member.value.device_id
        || decode(&request.commit)?.is_empty()
    {
        return Err(bad());
    }
    let mut tx = s.0.store.pool().begin().await?;
    let scope = format!("commit:{route}:{}", member.value.device_id);
    let operation_target: String = sqlx::query_scalar(
        "SELECT target FROM roster_operations WHERE id=$1 AND channel_id=$2 AND requester=$3",
    )
    .bind(&request.operation_id)
    .bind(&route)
    .bind(&member.value.device_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(conflict)?;
    s.lock_roster_target(&mut tx, &operation_target).await?;
    s.authorize_channel_mutation(
        &mut tx,
        &headers,
        &member,
        &route,
        cords_protocol::roles::Permission::CommitMls,
    )
    .await?;
    if let Some(result) = previous(&mut tx, &scope, &request.idempotency_key, &request).await? {
        return Ok(Json(result));
    }
    let epoch: i64 = sqlx::query_scalar("SELECT epoch FROM channels WHERE id=$1 FOR UPDATE")
        .bind(&route)
        .fetch_one(&mut *tx)
        .await?;
    if uint(epoch)? != request.base_epoch {
        return Err(ApiError(StatusCode::CONFLICT, "CORDS_MLS_EPOCH_CONFLICT"));
    }
    lifecycle::snapshot_epoch(&mut tx, &route).await?;
    let operation=sqlx::query("SELECT target,package_id,action FROM roster_operations WHERE id=$1 AND channel_id=$2 AND requester=$3 AND base_epoch=$4 AND NOT complete AND NOT cancelled FOR UPDATE").bind(&request.operation_id).bind(&route).bind(&member.value.device_id).bind(epoch).fetch_optional(&mut *tx).await?.ok_or(ApiError(StatusCode::CONFLICT, "CORDS_MLS_RESERVATION_LOST"))?;
    let target: String = operation.try_get("target")?;
    let active: bool =
        sqlx::query_scalar("SELECT active FROM memberships WHERE device_id=$1 FOR SHARE")
            .bind(&target)
            .fetch_one(&mut *tx)
            .await?;
    let removing = operation.try_get::<String, _>("action")? == "remove";
    let pending_removal: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM pending_policy_removals WHERE channel_id=$1 AND device_id=$2)",
    )
    .bind(&route)
    .bind(&target)
    .fetch_one(&mut *tx)
    .await?;
    if !removing || !pending_removal {
        s.require_current_policy(
            &mut tx,
            &member.value,
            cords_protocol::roles::Permission::ManageChannelMembers,
            Some(&route),
        )
        .await?;
    }
    if !removing && (!active || decode(&request.welcome)?.is_empty()) {
        return Err(denied());
    }
    if !removing {
        s.require_enrollment(&mut tx, &target, &route).await?;
    }
    if removing && !request.welcome.is_empty() {
        return Err(bad());
    }
    let event = append(
        &mut tx,
        EventUpload {
            attachment_references: Vec::new(),
            public_message: None,
            protocol_version: 1,
            event_id: id(),
            route_kind: "channel".into(),
            route_id: route.clone(),
            sender_member_id: member.value.member_id,
            sender_device_id: member.value.device_id,
            client_created_at: now()?,
            content_encoding: "mls.commit".into(),
            ciphertext: request.commit.clone(),
            idempotency_key: request.idempotency_key.clone(),
        },
    )
    .await?;
    sqlx::query("UPDATE channels SET epoch=epoch+1,binding=$1 WHERE id=$2")
        .bind(json(&request.binding)?)
        .bind(&route)
        .execute(&mut *tx)
        .await?;
    if removing {
        lifecycle::apply_remove(&mut tx, &route, &target).await?;
    } else {
        lifecycle::apply_add(
            &mut tx,
            &route,
            &target,
            event.server_sequence,
            &request.welcome,
            operation.try_get("package_id")?,
        )
        .await?;
    }
    sqlx::query("UPDATE roster_operations SET complete=TRUE WHERE id=$1")
        .bind(&request.operation_id)
        .execute(&mut *tx)
        .await?;
    if removing {
        // Another current committer may finish a durable removal after the
        // original requester disconnects. Its obsolete reservation must not
        // keep application delivery fenced after the leaf has been removed.
        sqlx::query("UPDATE roster_operations SET cancelled=TRUE WHERE channel_id=$1 AND target=$2 AND action='remove' AND NOT complete AND NOT cancelled")
            .bind(&route).bind(&target).execute(&mut *tx).await?;
    }
    lifecycle::snapshot_epoch(&mut tx, &route).await?;
    remember(&mut tx, &scope, &request.idempotency_key, &request, &event).await?;
    tx.commit().await?;
    if removing {
        let _ = s.0.notifications.send(Notice::DeviceAccessChanged(target));
    }
    let _ =
        s.0.notifications
            .send(Notice::Route(route, event.server_sequence));
    Ok(Json(event))
}
async fn welcome(
    State(s): State<Service>,
    headers: HeaderMap,
    Path(route): Path<String>,
) -> Result<Json<serde_json::Value>> {
    let member = s.authenticate(&headers, "channel.read").await?;
    s.route_access(&route, &member.value, false).await?;
    let mut tx = s.0.store.pool().begin().await?;
    s.authorize_session(&mut tx, &headers, &member).await?;
    s.require_current_policy(
        &mut tx,
        &member.value,
        cords_protocol::roles::Permission::ReadMessages,
        Some(&route),
    )
    .await?;
    if channel_view_in(&mut tx, &route).await?.confidentiality_mode
        != ConfidentialityMode::Encrypted
    {
        return Err(bad());
    }
    let row =
        sqlx::query("SELECT sequence,welcome FROM welcomes WHERE channel_id=$1 AND device_id=$2")
            .bind(route)
            .bind(&member.value.device_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(denied)?;
    let result = serde_json::json!({"sequence":row.try_get::<i64,_>("sequence")?,"welcome":row.try_get::<String,_>("welcome")?});
    tx.commit().await?;
    Ok(Json(result))
}
async fn upload_event(
    State(s): State<Service>,
    headers: HeaderMap,
    Path(route): Path<String>,
    Json(request): Json<EventUpload>,
) -> Result<Json<RouteEvent>> {
    let member = s.authenticate(&headers, "channel.write").await?;
    s.route_access(&route, &member.value, false).await?;
    if !request.attachment_references.is_empty() {
        attachments::require_format(&headers)?;
    }
    if request.protocol_version != 1
        || request.route_kind != "channel"
        || request.route_id != route
        || request.sender_device_id != member.value.device_id
        || request.sender_member_id != member.value.member_id
        || uuid::Uuid::parse_str(&request.event_id).is_err()
    {
        return Err(bad());
    }
    let current = channel_view(&s, &route).await?;
    match current.confidentiality_mode {
        ConfidentialityMode::Encrypted => {
            if request.content_encoding != "mls.application"
                || request.public_message.is_some()
                || decode(&request.ciphertext)?.is_empty()
            {
                return Err(bad());
            }
        }
        ConfidentialityMode::Public => {
            let signed = request.public_message.as_ref().ok_or_else(bad)?;
            signed.validate(
                &s.0.identity.server_id(),
                &route,
                &encode(s.0.identity.signing_key.verifying_key().as_bytes()),
            )?;
            validate_contact(&signed.value.contact, now()?)?;
            let v = &signed.value;
            if request.content_encoding != "public.signed"
                || !request.ciphertext.is_empty()
                || v.event_id != request.event_id
                || v.idempotency_key != request.idempotency_key
                || v.message.client_timestamp != request.client_created_at
                || !v
                    .message
                    .matches_attachments(&request.attachment_references)
                || canonical(&v.membership)? != canonical(&member)?
            {
                return Err(bad());
            }
            let contact: String =
                sqlx::query_scalar("SELECT contact FROM device_contacts WHERE device_id=$1")
                    .bind(&member.value.device_id)
                    .fetch_one(s.0.store.pool())
                    .await?;
            let stored: Contact = parse(&contact)?;
            if canonical(&stored.authorization)? != canonical(&v.contact.authorization)? {
                return Err(denied());
            }
        }
    }
    let mut tx = s.0.store.pool().begin().await?;
    let scope = format!("event:{route}:{}", member.value.device_id);
    s.authorize_session(&mut tx, &headers, &member).await?;
    s.require_current_policy(
        &mut tx,
        &member.value,
        cords_protocol::roles::Permission::SendMessages,
        Some(&route),
    )
    .await?;
    // Keep ownership -> account -> policy -> channel lock order. The mutation
    // helper repeats session validation before its legacy channel/retirement gate.
    s.authorize_mutation(&mut tx, &headers, &member, Some((&route, false)))
        .await?;
    if let Some(result) = previous(&mut tx, &scope, &request.idempotency_key, &request).await? {
        return Ok(Json(result));
    }
    if current.confidentiality_mode == ConfidentialityMode::Encrypted {
        let pending: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pending_policy_removals WHERE channel_id=$1) OR EXISTS(SELECT 1 FROM roster_operations WHERE channel_id=$1 AND action='remove' AND NOT complete AND NOT cancelled)")
            .bind(&route).fetch_one(&mut *tx).await?;
        if pending {
            return Err(ApiError(
                StatusCode::CONFLICT,
                "CORDS_CHANNEL_REMOVAL_PENDING",
            ));
        }
        let enforced: bool =
            sqlx::query_scalar("SELECT active FROM role_policy WHERE singleton=TRUE")
                .fetch_one(&mut *tx)
                .await?;
        if enforced {
            let epoch: i64 = sqlx::query_scalar("SELECT epoch FROM channels WHERE id=$1")
                .bind(&route)
                .fetch_one(&mut *tx)
                .await?;
            let message_epoch = cords_crypto::conversation::ConversationCrypto::application_epoch(
                &route,
                &decode(&request.ciphertext)?,
            )
            .map_err(|_| bad())?;
            if message_epoch != uint(epoch)? {
                return Err(ApiError(StatusCode::CONFLICT, "CORDS_MLS_EPOCH_CONFLICT"));
            }
        }
    }
    let event = append(&mut tx, request.clone()).await?;
    attachments::associate(&s, &mut tx, &member.value, &event).await?;
    remember(&mut tx, &scope, &request.idempotency_key, &request, &event).await?;
    tx.commit().await?;
    let _ =
        s.0.notifications
            .send(Notice::Route(route, event.server_sequence));
    Ok(Json(event))
}
#[derive(Deserialize)]
struct HistoryQuery {
    #[serde(default)]
    after: u64,
}
async fn history(
    State(s): State<Service>,
    headers: HeaderMap,
    Path(route): Path<String>,
    Query(query): Query<HistoryQuery>,
) -> Result<Json<Vec<RouteEvent>>> {
    let member = s.authenticate(&headers, "channel.read").await?;
    s.route_access(&route, &member.value, false).await?;
    let mut tx = s.0.store.pool().begin().await?;
    s.authorize_session(&mut tx, &headers, &member).await?;
    s.require_current_policy(
        &mut tx,
        &member.value,
        cords_protocol::roles::Permission::ReadMessages,
        Some(&route),
    )
    .await?;
    // Check after authorization and before reading any event. A declaration
    // cannot grant access. Old clients are checked even with pre-upgrade tokens.
    let mut readers = headers
        .get_all(cords_protocol::interactions::READER_HEADER)
        .iter();
    let compatible = readers
        .next()
        .is_some_and(|value| value == cords_protocol::interactions::FEATURE)
        && readers.next().is_none();
    if !compatible && sqlx::query_scalar::<_, bool>(
        "SELECT action_readers_required OR version=23 FROM cords_schema_metadata WHERE singleton",
    )
    .fetch_one(&mut *tx)
    .await?
    {
        return Err(ApiError(StatusCode::CONFLICT, "CORDS_HISTORY_READER_UPGRADE_REQUIRED"));
    }
    let rows=sqlx::query("SELECT e.sequence,e.envelope,e.received_at FROM route_events e JOIN channels c ON c.id=e.route_id WHERE e.route_id=$1 AND e.sequence>$3 AND (c.confidentiality_mode='public' OR EXISTS(SELECT 1 FROM channel_members m WHERE m.channel_id=c.id AND m.device_id=$2 AND m.active AND m.delivery_active AND e.sequence>m.joined_sequence)) ORDER BY e.sequence LIMIT 8")
        .bind(route).bind(&member.value.device_id).bind(int(query.after)?).fetch_all(&mut *tx).await?;
    let mut events: Vec<RouteEvent> = rows
        .iter()
        .map(|row| {
            Ok(RouteEvent {
                envelope: parse(row.try_get("envelope")?)?,
                server_sequence: uint(row.try_get("sequence")?)?,
                server_received_at: uint(row.try_get("received_at")?)?,
            })
        })
        .collect::<Result<_>>()?;
    if attachments::require_format(&headers).is_err()
        && let Some(index) = events
            .iter()
            .position(|event| !event.envelope.attachment_references.is_empty())
    {
        if index == 0 {
            attachments::require_format(&headers)?;
        }
        // Preserve the contiguous text prefix. Never skip an MLS application
        // event or rewrite a signed public envelope for an older reader.
        events.truncate(index);
    }
    tx.commit().await?;
    Ok(Json(events))
}

async fn websocket(
    State(s): State<Service>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Result<Response> {
    // Use the already configured upgrade path with an independent socket.
    if headers
        .get("sec-websocket-protocol")
        .and_then(|h| h.to_str().ok())
        == Some(cords_protocol::activity::PROTOCOL)
    {
        return activity::socket(State(s), headers, upgrade).await;
    }
    s.authenticate(&headers, "channel.read").await?;
    if !headers
        .get("sec-websocket-protocol")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|v| v.trim() == WS_PROTOCOL))
    {
        return Err(bad());
    }
    let token = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or_else(denied)?
        .to_owned();
    let receiver = s.0.notifications.subscribe();
    Ok(upgrade
        .protocols([WS_PROTOCOL])
        .max_message_size(4096)
        .max_frame_size(4096)
        .on_upgrade(move |socket| socket_loop(socket, s, token, receiver))
        .into_response())
}
async fn socket_loop(
    mut socket: WebSocket,
    s: Service,
    token: String,
    mut receiver: broadcast::Receiver<Notice>,
) {
    let mut headers = HeaderMap::new();
    let Ok(authorization) = format!("Bearer {token}").parse() else {
        return;
    };
    headers.insert("authorization", authorization);
    let mut interval = tokio::time::interval(Duration::from_secs(15));
    let mut last_pong = Instant::now();
    loop {
        tokio::select! {
            notice=receiver.recv()=>{
                let Ok(notice)=notice else {break;};
                let Ok(member)=s.authenticate_token(&token,"channel.read").await else {break;};
                match socket_notice(&s, &mut socket, &headers, &member, &notice).await {
                    Ok(()) => (),
                    Err(error) if error.0 == StatusCode::FORBIDDEN => (),
                    Err(_) => break,
                }
            }
            incoming=socket.recv()=>{match incoming {Some(Ok(WsMessage::Pong(_)))=>{last_pong = Instant::now();},Some(Ok(WsMessage::Ping(_)))=>{},_=>break}}
            _=interval.tick()=>{
                if last_pong.elapsed() > Duration::from_secs(45) || s.authenticate_token(&token,"channel.read").await.is_err() || socket.send(WsMessage::Ping(Vec::new().into())).await.is_err(){break;}
            }
        }
    }
    let _ = socket.send(WsMessage::Close(None)).await;
}

async fn socket_notice(
    s: &Service,
    socket: &mut WebSocket,
    headers: &HeaderMap,
    member: &Signed<Membership>,
    notice: &Notice,
) -> Result<()> {
    if matches!(notice, Notice::DeviceAccessChanged(target) if target != &member.value.device_id) {
        return Ok(());
    }
    let mut tx = s.0.store.pool().begin().await?;
    s.authorize_session(&mut tx, headers, member).await?;
    let bytes = match notice {
        Notice::Route(route, sequence) => {
            s.require_current_policy(
                &mut tx,
                &member.value,
                cords_protocol::roles::Permission::ReadMessages,
                Some(route),
            )
            .await?;
            let accessible: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM channels c WHERE c.id=$1 AND (c.confidentiality_mode='public' OR EXISTS(SELECT 1 FROM channel_members m WHERE m.channel_id=c.id AND m.device_id=$2 AND m.active AND m.delivery_active)))")
        .bind(route).bind(&member.value.device_id).fetch_one(&mut *tx).await?;
            if !accessible {
                return Err(denied());
            }
            notification(route, *sequence)?
        }
        Notice::AccessChanged | Notice::DeviceAccessChanged(_) => {
            s.require_current_policy(
                &mut tx,
                &member.value,
                cords_protocol::roles::Permission::ViewServer,
                None,
            )
            .await?;
            notification("", 0)?
        }
    };
    // Serialize delivery against account/policy revocation. Bound the write so
    // an unresponsive peer cannot retain authorization locks indefinitely.
    tokio::time::timeout(
        Duration::from_secs(1),
        socket.send(WsMessage::Binary(bytes.into())),
    )
    .await
    .map_err(|_| ApiError(StatusCode::SERVICE_UNAVAILABLE, "CORDS_DELIVERY_TIMEOUT"))?
    .map_err(|_| ApiError(StatusCode::SERVICE_UNAVAILABLE, "CORDS_DELIVERY_CLOSED"))?;
    tx.commit().await?;
    Ok(())
}

mod activity;
mod attachments;
mod departure;
#[cfg(any(test, feature = "direct-pilot"))]
mod direct;
mod directory;
mod lifecycle;
mod organization;
mod profiles;
mod recovery;
mod role_workspace;
mod roles;
mod server_profile;
#[cfg(test)]
mod tests;
