//! One explicitly selected mutual courier. No fallback to channel authorization.
use super::*;
use cords_protocol::direct::{
    Action, Endpoint, FEATURE, Frame, ROUTES, Record, Scope, TEXT, Transcript, predecessor,
};
use std::collections::BTreeSet;

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Mailbox {
    pub(super) threads: BTreeMap<String, Thread>,
    blocked: BTreeSet<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Thread {
    scope: Scope,
    frames: Vec<Record>,
    pending: Option<(Record, Option<Message>)>,
    messages: Vec<Message>,
    terminated: bool,
    read: usize,
    draft: String,
}
impl Thread {
    fn new(scope: Scope) -> Self {
        Self {
            scope,
            frames: Vec::new(),
            pending: None,
            messages: Vec::new(),
            terminated: false,
            read: 0,
            draft: String::new(),
        }
    }
    fn closed(&self) -> bool {
        self.terminated
            || self
                .frames
                .last()
                .is_some_and(|r| matches!(r.value.action, Action::Close))
    }
    fn peer(&self, device: &str) -> Result<&str> {
        Ok(&self
            .scope
            .peer(device)
            .context("Direct route belongs to another device")?
            .account)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Incoming,
    Waiting,
    Establish,
    Joining,
    Ready,
    Closed,
    Blocked,
    Pending,
}
pub struct Conversation<'a> {
    pub id: &'a str,
    pub server: &'a str,
    pub account: &'a str,
    pub phase: Phase,
    pub messages: &'a [Message],
    pub draft: &'a str,
    pub pending_close: bool,
    pub unread: usize,
}
pub enum Operation {
    Accept,
    Establish,
    Send(String),
    Close,
    Retry,
    Block,
    Unblock,
    Read,
    Draft(String),
}

fn courier_error(error: anyhow::Error) -> anyhow::Error {
    match error.downcast_ref::<ApiFailure>().map(|e| e.status) {
        Some(reqwest::StatusCode::FORBIDDEN) => {
            anyhow::anyhow!("Direct delivery unavailable. Check both memberships and devices.")
        }
        Some(reqwest::StatusCode::CONFLICT) => {
            anyhow::anyhow!("Direct route changed or pilot limit reached. Refresh the inbox.")
        }
        Some(reqwest::StatusCode::SERVICE_UNAVAILABLE) => {
            anyhow::anyhow!("Courier unavailable. Refresh before retrying delivery.")
        }
        _ => error,
    }
}

fn check_roster(group: &str, crypto: &ConversationCrypto, contacts: &[Contact; 2]) -> Result<()> {
    let roster = crypto.roster(group)?;
    ensure!(
        crypto.epoch(group)? == 1
            && roster.len() == 2
            && contacts.iter().all(|c| roster
                .iter()
                .any(|(d, k)| d == &c.authorization.value.device_id
                    && encode(k) == c.mls_binding.value.mls_public_key)),
        "Unexpected direct-message membership"
    );
    Ok(())
}

impl Client {
    #[must_use]
    pub fn supports_direct(&self) -> bool {
        self.feature(FEATURE)
            && self.role_policy_enforced()
            && self.durable.admission_state == "active"
            && !self.durable.revoked
            && !self.durable.burned
    }
    pub(super) fn direct_privacy_hold(&self) -> bool {
        !self.durable.direct.blocked.is_empty()
    }
    /// Read only what this installation received, including while disconnected.
    #[must_use]
    pub fn conversations(&self) -> Vec<Conversation<'_>> {
        let me = &self.identity.authorization.value.device_id;
        self.durable
            .direct
            .threads
            .values()
            .filter_map(|t| {
                let peer = t.peer(me).ok()?;
                let first = t.scope.first.device == *me;
                let blocked = self.durable.direct.blocked.contains(peer);
                let phase = if blocked {
                    Phase::Blocked
                } else if t.closed() {
                    Phase::Closed
                } else if t.pending.is_some() {
                    Phase::Pending
                } else {
                    match (t.frames.len(), first) {
                        (1, false) => Phase::Incoming,
                        (1, true) => Phase::Waiting,
                        (2, true) => Phase::Establish,
                        (2, false) => Phase::Joining,
                        _ => Phase::Ready,
                    }
                };
                Some(Conversation {
                    id: &t.scope.id,
                    server: &t.scope.server,
                    account: peer,
                    phase,
                    messages: if blocked { &[] } else { &t.messages },
                    draft: if blocked { "" } else { &t.draft },
                    pending_close: t.terminated && t.pending.is_some(),
                    unread: if blocked {
                        0
                    } else {
                        t.messages
                            .iter()
                            .skip(t.read)
                            .filter(|m| m.sender_device_id != *me)
                            .count()
                    },
                })
            })
            .collect()
    }

    async fn save_direct(&mut self, t: Thread) -> Result<()> {
        let key = t.scope.id.clone();
        if let Some(old) = self.durable.direct.threads.get(&key) {
            ensure!(old.scope == t.scope, "Conflicting direct identity");
        } else {
            ensure!(
                self.durable.direct.threads.len() < ROUTES,
                "Direct pilot storage full"
            );
        }
        self.durable.direct.threads.insert(key, t);
        if let Err(e) = self.persist(&[], &[]).await {
            self.reload().await?;
            return Err(e);
        }
        Ok(())
    }
    async fn stage_direct(
        &mut self,
        mut t: Thread,
        action: Action,
        body: Option<Message>,
    ) -> Result<()> {
        ensure!(
            t.pending.is_none() && !t.closed(),
            "Review pending delivery first"
        );
        let sender = self.identity.authorization.value.device_id.clone();
        let previous = predecessor(&t.scope, &t.frames, &sender, &action)?;
        let record = self.identity.sign_device(Frame {
            scope: t.scope.clone(),
            sender,
            previous,
            action,
        })?;
        t.pending = Some((record, body));
        // Save the private KeyPackage, sender ratchet or group and exact wire bytes
        // together before attempting any network effect.
        self.save_direct(t.clone()).await?;
        self.retry_direct(t).await
    }
    async fn retry_direct(&mut self, t: Thread) -> Result<()> {
        let (record, _) = t.pending.as_ref().context("No pending direct message")?;
        let ack: String = self
            .post("/api/v1/direct", record, true)
            .await
            .map_err(courier_error)?;
        ensure!(
            ack == hash(canonical(record)?),
            "Direct courier acknowledgement did not match"
        );
        self.pull_direct(t.scope).await
    }
    /// # Errors
    /// Requires one current certified device per account and a negotiated courier.
    pub async fn request_direct(&mut self, account: &str) -> Result<String> {
        ensure!(self.supports_direct(), "Direct messaging unavailable");
        let me = self.identity.authorization.value.clone();
        ensure!(
            account != me.account_id && !self.durable.direct.blocked.contains(account),
            "Contact unavailable"
        );
        ensure!(
            !self
                .durable
                .direct
                .threads
                .values()
                .any(|t| t.peer(&me.device_id).is_ok_and(|p| p == account)),
            "Open the existing direct conversation"
        );
        let members = self.members().await?;
        let one = |who: &str| -> Result<Contact> {
            let mut iter = members
                .iter()
                .filter(|c| c.authorization.value.account_id == who);
            let c = iter.next().context("Contact unavailable")?;
            ensure!(
                iter.next().is_none(),
                "Direct pilot requires one device per account"
            );
            Ok(c.clone())
        };
        let first = Endpoint::from_contact(&one(&me.account_id)?)?;
        ensure!(
            first == Endpoint::from_contact(&self.self_contact()?)?,
            "Unexpected local identity"
        );
        let other = one(account)?;
        self.observe_contact(&other)?;
        let scope = Scope {
            id: id(),
            server: self.durable.server_id.clone(),
            first,
            second: Endpoint::from_contact(&other)?,
        };
        let key = scope.id.clone();
        self.stage_direct(Thread::new(scope), Action::Request, None)
            .await?;
        Ok(key)
    }

    /// Explicit refresh. Does not consume or retry any outstanding submission.
    /// # Errors
    /// Fails on unavailable courier, identity change, rollback or invalid MLS content.
    pub async fn refresh_direct(&mut self) -> Result<()> {
        ensure!(self.supports_direct(), "Direct messaging unavailable");
        self.ensure_session().await?;
        let list: Vec<Scope> = self.get("/api/v1/direct").await.map_err(courier_error)?;
        ensure!(list.len() <= ROUTES, "Direct inbox too large");
        let me = self.identity.authorization.value.device_id.clone();
        let mut missing = false;
        for t in self.durable.direct.threads.values() {
            if self.durable.server_id == t.scope.server
                && !t.closed()
                && !t.frames.is_empty()
                && !list.contains(&t.scope)
            {
                missing = true;
            }
        }
        for scope in list {
            let peer = scope.peer(&me).context("Unexpected inbox participant")?;
            if !self.durable.direct.blocked.contains(&peer.account) {
                self.pull_direct(scope).await?;
            }
        }
        ensure!(
            !missing,
            "A direct conversation is unavailable. Check shared membership and devices."
        );
        Ok(())
    }
    async fn pull_direct(&mut self, scope: Scope) -> Result<()> {
        ensure!(
            scope.valid() && scope.server == self.durable.server_id,
            "Direct courier changed"
        );
        let me = self.identity.authorization.value.device_id.clone();
        let peer = scope.peer(&me).context("Not a direct participant")?;
        ensure!(
            !self.durable.direct.blocked.contains(&peer.account),
            "Contact blocked"
        );
        let mut t = if let Some(local) = self.durable.direct.threads.get(&scope.id) {
            ensure!(local.scope == scope, "Direct courier or roster changed");
            if local.terminated {
                return Ok(());
            }
            local.clone()
        } else {
            ensure!(
                scope.second.device == me
                    && self.durable.direct.threads.len() < ROUTES
                    && !self
                        .durable
                        .direct
                        .threads
                        .values()
                        .any(|other| other.peer(&me).is_ok_and(|p| p == peer.account)),
                "Unexpected direct route"
            );
            Thread::new(scope.clone())
        };
        let transcript: Transcript = self
            .get(&format!("/api/v1/direct/{}", scope.id))
            .await
            .map_err(courier_error)?;
        ensure!(transcript.scope == scope, "Unexpected direct scope");
        for c in &transcript.contacts {
            validate_contact(c, now()?)?;
            if c.authorization.value.device_id == me {
                ensure!(
                    Endpoint::from_contact(c)? == Endpoint::from_contact(&self.self_contact()?)?,
                    "Direct device changed"
                );
            } else {
                self.observe_contact(c)?;
            }
        }
        transcript.verify()?;
        let n = t.frames.len();
        ensure!(
            transcript.frames.len() >= n
                && canonical(&transcript.frames[..n].to_vec())? == canonical(&t.frames)?,
            "Direct history conflict"
        );
        if transcript.frames.len() == n {
            return Ok(());
        }
        let group = scope.group();
        // A malformed Welcome, hidden leaf, injected Commit or failed check
        // must never mutate the active provider.
        let candidate = ConversationCrypto::restore(&self.crypto.snapshot()?)?;
        for r in &transcript.frames[n..] {
            let v = &r.value;
            if v.sender == me {
                let (local, body) = t.pending.take().context("Unrecognized local delivery")?;
                ensure!(
                    canonical(&local)? == canonical(r)?,
                    "Conflicting direct receipt"
                );
                if matches!(v.action, Action::Welcome(_)) {
                    candidate.merge_pending(&group)?;
                    check_roster(&group, &candidate, &transcript.contacts)?;
                }
                if let Some(message) = body {
                    if t.draft == message.body {
                        t.draft.clear();
                    }
                    t.messages.push(message);
                }
            } else {
                match &v.action {
                    Action::Request => {}
                    Action::Close => {
                        t.pending = None;
                    }
                    Action::Accept(kp) => ConversationCrypto::validate_key_package(
                        &decode(kp)?,
                        &peer.device,
                        &decode(&transcript.contacts[1].mls_binding.value.mls_public_key)?,
                    )?,
                    Action::Welcome(w) => {
                        let welcome = decode(w)?;
                        ConversationCrypto::single_welcome(&welcome)?;
                        candidate.join(&group, &welcome)?;
                        check_roster(&group, &candidate, &transcript.contacts)?;
                    }
                    Action::Message(e) => {
                        check_roster(&group, &candidate, &transcript.contacts)?;
                        let ciphertext = decode(&e.ciphertext)?;
                        ensure!(
                            ConversationCrypto::application_epoch(&group, &ciphertext)? == 1,
                            "Wrong direct epoch"
                        );
                        let Processed::Application {
                            device_id,
                            plaintext,
                        } = candidate.process(&group, &ciphertext)?
                        else {
                            bail!("Unexpected direct membership change")
                        };
                        let m: Message = serde_json::from_slice(&plaintext)?;
                        ensure!(
                            device_id == peer.device
                                && m.sender_device_id == device_id
                                && m.sender_account_id == peer.account
                                && m.schema_version == 1
                                && m.event_kind == "message.create"
                                && m.message_id == e.event_id
                                && m.client_timestamp == e.client_created_at
                                && m.attachments.is_empty()
                                && m.body.len() <= TEXT
                                && !m.body.trim().is_empty(),
                            "Invalid direct message"
                        );
                        t.messages.push(m);
                    }
                }
            }
        }
        t.frames = transcript.frames;
        self.crypto = candidate;
        self.save_direct(t).await
    }

    /// # Errors
    /// Rejects wrong courier, invalid stage or blocked peer. Reload after storage errors.
    pub async fn direct(&mut self, key: &str, op: Operation) -> Result<()> {
        let mut t = self
            .durable
            .direct
            .threads
            .get(key)
            .context("Unknown direct conversation")?
            .clone();
        let me = self.identity.authorization.value.clone();
        let peer = t.peer(&me.device_id)?.to_owned();
        if matches!(op, Operation::Read)
            && (t.terminated || self.durable.direct.blocked.contains(&peer))
        {
            return Ok(());
        }
        if matches!(op, Operation::Block | Operation::Unblock) {
            if matches!(op, Operation::Unblock) {
                self.durable.direct.blocked.remove(&peer);
                return self.save_direct(t).await;
            }
            self.durable.direct.blocked.insert(peer);
            // No queued application may escape after the block, including after unlock.
            t.terminated = true;
            // A lost request acknowledgement can leave the other device with
            // a request. Preserve the signed predecessor only to address close.
            if t.frames.is_empty()
                && let Some((request, _)) = &t.pending
            {
                ensure!(
                    matches!(request.value.action, Action::Request),
                    "Invalid pending request"
                );
                t.frames.push(request.clone());
            }
            t.pending = None;
            t.draft.clear();
            if !t.frames.is_empty()
                && !t
                    .frames
                    .last()
                    .is_some_and(|r| matches!(r.value.action, Action::Close))
            {
                let action = Action::Close;
                let previous = predecessor(&t.scope, &t.frames, &me.device_id, &action)?;
                let record = self.identity.sign_device(Frame {
                    scope: t.scope.clone(),
                    sender: me.device_id.clone(),
                    previous,
                    action,
                })?;
                t.pending = Some((record, None));
            }
            self.save_direct(t.clone()).await?;
            if t.pending.is_none() {
                return Ok(());
            }
            return self.finish_termination(t).await;
        }
        if t.terminated && matches!(op, Operation::Retry) {
            return self.finish_termination(t).await;
        }
        ensure!(
            !self.durable.direct.blocked.contains(&peer) && !t.terminated,
            "Contact blocked or terminated"
        );
        if matches!(op, Operation::Read) {
            t.read = t.messages.len();
            return self.save_direct(t).await;
        }
        ensure!(!t.closed(), "Direct conversation closed");
        if let Operation::Draft(text) = op {
            ensure!(
                text.len() <= TEXT && t.frames.len() >= 3,
                "Direct draft unavailable or too long"
            );
            t.draft = text;
            return self.save_direct(t).await;
        }
        ensure!(
            self.supports_direct() && t.scope.server == self.durable.server_id,
            "Select the original mutual server"
        );
        self.ensure_session().await?;
        if matches!(op, Operation::Retry) {
            return self.retry_direct(t).await;
        }
        ensure!(t.pending.is_none(), "Retry the pending delivery first");
        self.pull_direct(t.scope.clone()).await?;
        let t = self
            .durable
            .direct
            .threads
            .get(key)
            .context("Missing direct route")?
            .clone();
        ensure!(!t.closed(), "Direct conversation closed");
        let group = t.scope.group();
        let (action, body) = match op {
            Operation::Accept if t.frames.len() == 1 && t.scope.second.device == me.device_id => {
                (Action::Accept(encode(self.crypto.key_package()?)), None)
            }
            Operation::Establish if t.frames.len() == 2 && t.scope.first.device == me.device_id => {
                let Action::Accept(package) = &t.frames[1].value.action else {
                    bail!("Acceptance missing")
                };
                let contacts = self.members().await?;
                let mut matches = contacts
                    .iter()
                    .filter(|c| c.authorization.value.account_id == peer);
                let other = matches.next().context("Peer unavailable")?;
                ensure!(
                    matches.next().is_none() && Endpoint::from_contact(other)? == t.scope.second,
                    "Peer identity changed"
                );
                let kp = decode(package)?;
                ConversationCrypto::validate_key_package(
                    &kp,
                    &t.scope.second.device,
                    &decode(&other.mls_binding.value.mls_public_key)?,
                )?;
                let candidate = ConversationCrypto::restore(&self.crypto.snapshot()?)?;
                candidate.create(&group)?;
                let welcome = candidate.add(&group, &kp)?.welcome;
                self.crypto = candidate;
                (Action::Welcome(encode(welcome)), None)
            }
            Operation::Send(body) if t.frames.len() >= 3 => {
                ensure!(
                    t.messages.len() < cords_protocol::direct::MESSAGES
                        && !body.trim().is_empty()
                        && body.len() <= TEXT,
                    "Direct message limit reached or invalid text"
                );
                let m = Message {
                    schema_version: 1,
                    message_id: id(),
                    sender_account_id: me.account_id,
                    sender_device_id: me.device_id,
                    client_timestamp: now()?,
                    event_kind: "message.create".into(),
                    body,
                    attachments: Vec::new(),
                };
                let member = self
                    .durable
                    .session
                    .as_ref()
                    .context("Direct courier unavailable")?
                    .membership
                    .value
                    .member_id
                    .clone();
                let ciphertext = encode(
                    self.crypto
                        .encrypt(&group, &Zeroizing::new(serde_json::to_vec(&m)?))?,
                );
                let upload = EventUpload {
                    protocol_version: 1,
                    event_id: m.message_id.clone(),
                    route_kind: "dm".into(),
                    route_id: key.into(),
                    sender_member_id: member,
                    sender_device_id: m.sender_device_id.clone(),
                    client_created_at: m.client_timestamp,
                    content_encoding: "mls.application".into(),
                    ciphertext,
                    idempotency_key: id(),
                    attachment_references: Vec::new(),
                    public_message: None,
                };
                (Action::Message(Box::new(upload)), Some(m))
            }
            Operation::Close => (Action::Close, None),
            _ => bail!("Direct conversation changed. Refresh before continuing."),
        };
        self.stage_direct(t, action, body).await
    }
    async fn finish_termination(&mut self, mut t: Thread) -> Result<()> {
        ensure!(
            self.supports_direct() && t.scope.server == self.durable.server_id,
            "Blocked locally. Select the original courier to retry termination."
        );
        self.ensure_session().await?;
        let (record, _) = t.pending.as_ref().context("No pending termination")?;
        ensure!(
            matches!(record.value.action, Action::Close),
            "Unexpected termination"
        );
        let ack: String = self
            .post("/api/v1/direct", record, true)
            .await
            .map_err(courier_error)?;
        ensure!(ack == hash(canonical(record)?), "Termination unconfirmed");
        t.pending = None;
        self.save_direct(t).await
    }
}

impl std::fmt::Debug for Operation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Direct operation [private]")
    }
}
impl std::fmt::Debug for Conversation<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Direct conversation [private]")
    }
}
