//! One explicitly selected mutual courier. No fallback to channel authorization.
use super::*;
use cords_protocol::direct as wire;
pub mod devices;
mod handoff;
mod lineage;

// Timing is restricted to the opt-in synthetic fault harness. No identifiers.
macro_rules! measured {
    ($stage:literal, $operation:expr) => {{
        #[cfg(feature = "fault-injection")]
        let start = std::time::Instant::now();
        let value = $operation;
        #[cfg(feature = "fault-injection")]
        if std::env::var_os("CORDS_DIRECT_TIMING").is_some() {
            eprintln!("direct_us {} {}", $stage, start.elapsed().as_micros());
        }
        value
    }};
}
use cords_protocol::direct::{
    Action, Endpoint, FEATURE, Frame, ROUTES, Record, Scope, TEXT, Transcript, predecessor,
};
use cords_protocol::interactions::{Action as Interaction, KIND};
use std::collections::BTreeSet;

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Mailbox {
    pub(super) threads: BTreeMap<String, Thread>,
    blocked: BTreeSet<String>,
    #[serde(skip)]
    pub(super) stage_change: Option<(String, String, Message, bool)>,
    #[serde(default)]
    issued: Vec<devices::Issued>,
    #[serde(default)]
    waiting: BTreeMap<String, devices::Waiting>,
    #[serde(skip)]
    pub(super) incomplete: BTreeSet<String>,
}

impl Mailbox {
    pub(super) fn providers_intact(&self) -> bool {
        self.threads
            .values()
            .all(|t| t.provider.is_some() || (t.prior.is_empty() && !(t.actions() && t.ready())))
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Thread {
    scope: Scope,
    #[serde(default)]
    prior: Vec<Record>,
    #[serde(default)]
    anchors: BTreeMap<String, [Contact; 2]>,
    #[serde(default)]
    withdrawals: BTreeMap<String, (Record, Record)>,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    original: Option<Box<[Contact; 2]>>,
    frames: Vec<Record>,
    pending: Option<(Record, Option<Message>)>,
    messages: Vec<Message>,
    terminated: bool,
    read: usize,
    #[serde(default)]
    favorite: bool,
    draft: String,
    #[serde(default)]
    amendment: Option<Interaction>,
}
impl Thread {
    fn new(scope: Scope) -> Self {
        Self {
            scope,
            prior: Vec::new(),
            anchors: BTreeMap::new(),
            withdrawals: BTreeMap::new(),
            provider: None,
            original: None,
            frames: Vec::new(),
            pending: None,
            messages: Vec::new(),
            terminated: false,
            read: 0,
            favorite: false,
            draft: String::new(),
            amendment: None,
        }
    }
    fn provider(&self, active: &ConversationCrypto) -> Result<ConversationCrypto> {
        match &self.provider {
            Some(snapshot) => Ok(ConversationCrypto::restore(&Zeroizing::new(decode(
                snapshot,
            )?))?),
            None => {
                ensure!(self.prior.is_empty(), "Missing direct group state");
                Ok(ConversationCrypto::restore(&active.snapshot()?)?)
            }
        }
    }
    fn save_provider(
        &mut self,
        provider: ConversationCrypto,
        active: &mut ConversationCrypto,
    ) -> Result<()> {
        if self.provider.is_some() {
            self.provider = Some(encode(provider.snapshot()?.as_slice()));
        } else {
            *active = provider;
        }
        Ok(())
    }
    fn mentions(&self) -> bool {
        matches!(
            self.prior
                .first()
                .or_else(|| self.frames.first())
                .map(|r| &r.value.action),
            Some(Action::RequestContinuity)
        )
    }
    fn actions(&self) -> bool {
        self.prior
            .first()
            .or_else(|| self.frames.first())
            .is_some_and(|r| {
                matches!(
                    r.value.action,
                    Action::RequestActions | Action::RequestDevices | Action::RequestContinuity
                )
            })
    }
    fn ready(&self) -> bool {
        self.frames.len() >= wire::start(&self.frames)
            && wire::activated(&self.frames)
            && !self.closed()
    }
    fn generation(&self) -> usize {
        self.prior
            .iter()
            .map(|f| &f.value.scope.server)
            .collect::<BTreeSet<_>>()
            .len()
    }
    fn unused_courier(&self, id: &str) -> bool {
        self.generation() < 8
            && self.scope.server != id
            && !self.prior.iter().any(|r| r.value.scope.server == id)
            && !self.withdrawals.contains_key(id)
            && self.withdrawals.len() < 8
    }
    fn approval(&self) -> Result<Vec<u8>> {
        let old = &self
            .prior
            .last()
            .context("Missing previous courier")?
            .value
            .scope;
        ensure!(
            old.server != self.scope.server
                && old.id == self.scope.id
                && old.first.device == self.scope.first.device
                && old.first.account == self.scope.first.account
                && old.second.device == self.scope.second.device
                && old.second.account == self.scope.second.account,
            "Changed participants"
        );
        Ok(canonical(&(
            "cords.dm.cutover",
            self.generation(),
            old,
            &self.scope,
            hash(canonical(&self.prior)?),
            1,
        ))?)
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
    Moving,
}
pub struct Conversation<'a> {
    pub id: &'a str,
    pub server: &'a str,
    pub account: &'a str,
    pub phase: Phase,
    pub messages: &'a [Message],
    pub draft: &'a str,
    pub amendment: Option<&'a Interaction>,
    pub pending_close: bool,
    /// Highest priority unread activity. Only for the unlocked private inbox.
    pub private_activity: &'static str,
    pub pending_action: &'static str,
    pub favorite: bool,
    pub mentions: bool,
    pub can_move: bool,
    pub can_cancel: bool,
    pub can_activate: bool,
    pub votes: usize,
    pub required: usize,
    pub actions: bool,
    pub files: bool,
    pub devices: Vec<(&'a str, &'a str)>,
    pub moves: usize,
    pub can_link: bool,
    pub unread: usize,
}
fn allowed(action: &Interaction, mentions: bool, other: &str) -> bool {
    if let Interaction::Post {
        reply: Some(_),
        mention: Some(id),
        ..
    } = action
    {
        return mentions && id == other;
    }
    matches!(
        action,
        Interaction::Post {
            reply: Some(_),
            mention: None,
            ..
        } | Interaction::Edit { .. }
            | Interaction::Reaction { .. }
    )
}

fn visible_post(m: &Message) -> bool {
    m.event_kind == "message.create" || matches!(m.action(), Some(Interaction::Post { .. }))
}

/// Local display row. Raw action records stay in the sealed vault.
pub struct Post {
    pub message: Message,
    pub mentioned: bool,
    pub edited: bool,
    pub reply: String,
    pub reactions: Vec<(String, usize, bool)>,
}
impl std::fmt::Debug for Post {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Direct post [private]")
    }
}

impl Conversation<'_> {
    /// Apply authenticated changes to their preceding targets. The bounded
    /// direct transcript is local. No channel cache lookup or remote search.
    #[must_use]
    pub fn posts(&self, viewer: &str) -> Vec<Post> {
        let mut originals = BTreeMap::<&str, &str>::new();
        let mut changes = BTreeMap::<&str, interactions::Changes>::new();
        let mut edits = BTreeMap::new();
        let mut posts = Vec::new();
        for (seq, m) in (1u64..).zip(self.messages) {
            let mut message = m.clone();
            let mut reply = String::new();
            match m.action() {
                Some(Interaction::Post {
                    text,
                    reply: parent,
                    ..
                }) => {
                    message.body = text;
                    message.event_kind = "message.create".into();
                    if let Some(id) = parent
                        && originals.contains_key(id.as_str())
                    {
                        reply = id;
                    }
                }
                Some(action) => {
                    if let Some(target) = action.target()
                        && let Some((&id, &author)) = originals.get_key_value(target)
                    {
                        changes.entry(id).or_default().apply(
                            seq,
                            &m.sender_account_id,
                            author,
                            &action,
                            &m.message_id,
                        );
                        if let Interaction::Edit { text, .. } = action {
                            edits.insert(m.message_id.clone(), text);
                        }
                    }
                    continue;
                }
                None if m.event_kind != "message.create" => continue,
                None => {}
            }
            originals.insert(m.message_id.as_str(), m.sender_account_id.as_str());
            posts.push(Post {
                mentioned:matches!(m.action(),Some(Interaction::Post{mention:Some(id),..}) if id==viewer),
                message,
                reply,
                edited: false,
                reactions: Vec::new(),
            });
        }
        for row in &mut posts {
            if let Some(ch) = changes.get(row.message.message_id.as_str()) {
                if let Some((_, id)) = &ch.edit
                    && let Some(text) = edits.get(id)
                {
                    row.message.body.clone_from(text);
                    row.edited = true;
                }
                for (emoji, people) in &ch.reactions {
                    let count = people.values().filter(|(_, active)| *active).count();
                    if count > 0 {
                        row.reactions.push((
                            emoji.clone(),
                            count,
                            people.get(viewer).is_some_and(|v| v.1),
                        ));
                    }
                }
            }
        }
        let excerpts: BTreeMap<_, _> = posts
            .iter()
            .map(|row| {
                (
                    row.message.message_id.clone(),
                    row.message.body.chars().take(96).collect::<String>(),
                )
            })
            .collect();
        for row in &mut posts {
            row.reply = excerpts.get(&row.reply).cloned().unwrap_or_default();
        }
        posts
    }
}

pub enum Operation {
    AddDevice(Box<devices::Offer>),
    RemoveDevice(String),
    Accept,
    Favorite,
    Move,
    Activate,
    Withdraw,
    Establish,
    Send(String),
    Files(
        String,
        Vec<cords_protocol::attachments::AttachmentDescriptorV1>,
    ),
    Interact(Interaction),
    Close,
    Retry,
    Block,
    Unblock,
    Read,
    Draft(String),
    Amend(Option<Interaction>),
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

pub mod roster;

fn check_roster(t: &Thread, crypto: &ConversationCrypto) -> Result<()> {
    t.roster()?.verify(crypto, now()?)
}

fn correspondent<'a>(scope: &'a Scope, account: &str) -> Result<&'a Endpoint> {
    if scope.first.account == account {
        Ok(&scope.second)
    } else if scope.second.account == account {
        Ok(&scope.first)
    } else {
        bail!("Not a direct participant")
    }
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
    #[must_use]
    pub fn direct_incomplete(&self) -> bool {
        self.durable
            .direct
            .incomplete
            .contains(&self.durable.server_id)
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
                let peer = &correspondent(&t.scope, &self.identity.authorization.value.account_id)
                    .ok()?
                    .account;
                let first = t.scope.first.device == *me;
                let blocked = self.durable.direct.blocked.contains(peer);
                let phase = if blocked {
                    Phase::Blocked
                } else if t.closed() {
                    Phase::Closed
                } else if t.pending.is_some() {
                    Phase::Pending
                } else {
                    if !t.prior.is_empty() {
                        if t.ready() {
                            Phase::Ready
                        } else {
                            Phase::Moving
                        }
                    } else {
                        match (t.frames.len(), first) {
                            (1, false) => Phase::Incoming,
                            (1, true) => Phase::Waiting,
                            (2, true) => Phase::Establish,
                            (2, false) => Phase::Joining,
                            _ => Phase::Ready,
                        }
                    }
                };
                let viewer=&self.identity.authorization.value.account_id;
                let mut unread=0;
                let mut mention=false;
                let mut file=false;
                if !blocked {
                    for m in t.messages.iter().skip(t.read).filter(|m|m.sender_account_id!=*viewer && visible_post(m)) {
                        unread+=1;
                        file|=!m.attachments.is_empty();
                        mention|=matches!(m.action(), Some(Interaction::Post{mention:Some(id),..}) if id==*viewer);
                    }
                }
                Some(Conversation {
                    id: &t.scope.id,
                    server: &t.scope.server,
                    account: peer,
                    phase,
                    messages: if blocked { &[] } else { &t.messages },
                    draft: if blocked { "" } else { &t.draft },
                    amendment: if blocked || t.closed() {
                        None
                    } else {
                        t.amendment.as_ref()
                    },
                    actions: t.actions(),
                    files: t.scope.server == self.durable.server_id
                        && (wire::devices(&t.frames) || !t.prior.is_empty())
                        && self.feature(wire::FILES)
                        && self.supports_attachments(),
                    moves: t.generation(),
                    can_link: phase == Phase::Ready
                        && wire::devices(&t.frames)
                        && self.identity.holds_root()
                        && self.feature(wire::DEVICES),
                    devices: if blocked || !t.ready() {
                        Vec::new()
                    } else {
                        let mut devices = vec![
                            (
                                t.scope.first.account.as_str(),
                                t.scope.first.device.as_str(),
                            ),
                            (
                                t.scope.second.account.as_str(),
                                t.scope.second.device.as_str(),
                            ),
                        ];
                        devices.extend(
                            wire::linked(&t.frames)
                                .into_iter()
                                .map(|(d, c)| (c.authorization.value.account_id.as_str(), d)),
                        );
                        devices
                    },
                    favorite: t.favorite && !blocked,
                    mentions: t.mentions(),
                    can_cancel: first && phase == Phase::Moving && t.deciding(),
                    can_activate: first
                        && phase == Phase::Moving
                        && t.deciding()
                        && t.frames.len() + 1 == wire::start(&t.frames),
                    votes: if t.deciding() { t.frames.len() } else { 0 },
                    required: if t.deciding() {
                        wire::start(&t.frames) - 1
                    } else {
                        0
                    },
                    can_move: phase == Phase::Ready
                        && wire::devices(&t.frames)
                        && self.feature(wire::UNANIMOUS)
                        && t.provider.is_some()
                        && t.unused_courier(&self.durable.server_id)
                        && self.feature(cords_protocol::direct::CUTOVER)
                        && self.durable.server_id != t.scope.server
                        && self.supports_direct(),
                    pending_close: t.terminated && t.pending.is_some(),
                    pending_action: match t.pending.as_ref().map(|(r, _)| &r.value.action) {
                        Some(Action::Handoff { .. }) => "proposal",
                        Some(Action::Vote(_)) => "vote",
                        Some(Action::Activate) => "activation",
                        Some(Action::Withdraw) => "withdrawal",
                        Some(Action::Add { .. } | Action::Remove { .. }) => "membership",
                        _ => "",
                    },
                    unread,
                    private_activity: if t.closed() || self.durable.direct.incomplete.contains(&t.scope.server) {""}
                        else if mention {"mention"} else if file {"attachment"} else if unread>0 {"message"} else {""},
                })
            })
            .collect()
    }

    async fn save_direct(&mut self, t: Thread) -> Result<()> {
        let key = t.scope.id.clone();
        if let Some(old) = self.durable.direct.threads.get(&key) {
            ensure!(
                old.scope == t.scope
                    || (old.unused_courier(&t.scope.server)
                        && canonical(&t.prior)?
                            == canonical(&[old.prior.as_slice(), old.frames.as_slice()].concat())?
                        && t.approval().is_ok()),
                "Conflicting direct identity"
            );
        } else {
            ensure!(
                self.durable.direct.threads.len() < ROUTES,
                "Direct pilot storage full"
            );
        }
        let pending = |thread: &Thread| {
            thread
                .pending
                .as_ref()
                .and_then(|(_, body)| body.as_ref())
                .filter(|m| !m.attachments.is_empty())
                .cloned()
        };
        let before = self.durable.direct.threads.get(&key).and_then(pending);
        let after = pending(&t);
        self.durable.direct.stage_change = match (before, after) {
            (Some(m), None) => Some((t.scope.server.clone(), key.clone(), m, true)),
            (None, Some(m)) => Some((t.scope.server.clone(), key.clone(), m, false)),
            _ => None,
        };
        self.durable.direct.threads.insert(key, t);
        if let Err(e) = measured!("vault", self.persist(&[], &[]).await) {
            self.reload().await?;
            return Err(e);
        }
        self.durable.direct.stage_change = None;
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
        ensure!(
            canonical(&record)?.len() <= 40000
                && serde_json::to_vec(&t.frames)?.len() + serde_json::to_vec(&record)?.len() + 1
                    <= wire::byte_limit(&record.value.action),
            "Courier segment full. Move the conversation before sending."
        );
        t.pending = Some((record, body));
        // Save the private KeyPackage, sender ratchet or group and exact wire bytes
        // together before attempting any network effect.
        crash_boundary("before", "direct");
        self.save_direct(t.clone()).await?;
        crash_boundary("sealed", "direct");
        Box::pin(self.retry_direct(t)).await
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
        crash_boundary("ack", "direct");
        let key = t.scope.id.clone();
        Box::pin(self.pull_direct(t.scope)).await?;
        ensure!(
            self.durable.direct.threads.get(&key).is_some_and(|active| {
                active
                    .frames
                    .iter()
                    .any(|r| r.signature == record.signature)
                    || active
                        .withdrawals
                        .values()
                        .any(|(_, w)| w.signature == record.signature)
            }),
            "Courier receipt missing. Refresh before retrying."
        );
        crash_boundary("installed", "direct");
        Ok(())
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
        let request = if self.feature(wire::DEVICES) && self.feature(wire::UNANIMOUS) {
            Action::RequestContinuity
        } else if self.feature(wire::DEVICES) {
            Action::RequestDevices
        } else if self.feature(cords_protocol::direct::ACTIONS) {
            Action::RequestActions
        } else {
            Action::Request
        };
        if let Err(error) = self.stage_direct(Thread::new(scope), request, None).await {
            // 409 can also mean quota exhaustion. Never infer consent from it.
            if self.durable.direct.threads.contains_key(&key) {
                let _ = self.refresh_direct().await;
                if let Some(incoming) = self.conversations().iter().find(|t| {
                    t.account == account
                        && t.server == self.durable.server_id
                        && (t.phase == Phase::Incoming
                            || (t.id == key && t.phase == Phase::Waiting))
                }) {
                    return Ok(incoming.id.into());
                }
            }
            return Err(error);
        }
        Ok(key)
    }

    /// Explicit refresh. Does not consume or retry any outstanding submission.
    /// # Errors
    /// Fails on unavailable courier, identity change, rollback or invalid MLS content.
    pub async fn refresh_direct(&mut self) -> Result<()> {
        self.sync_inbox(false).await?;
        self.durable
            .direct
            .incomplete
            .remove(&self.durable.server_id);
        Ok(())
    }

    pub(super) async fn sync_inbox(&mut self, background: bool) -> Result<()> {
        ensure!(self.supports_direct(), "Direct messaging unavailable");
        self.ensure_session().await?;
        let list: Vec<(Scope, usize)> = if background && self.feature(cords_protocol::direct::HEADS)
        {
            self.get("/api/v1/direct/heads")
                .await
                .map_err(courier_error)?
        } else {
            let scopes: Vec<Scope> = self.get("/api/v1/direct").await.map_err(courier_error)?;
            scopes.into_iter().map(|s| (s, 0)).collect()
        };
        ensure!(list.len() <= ROUTES, "Direct inbox too large");
        let mut missing = self.durable.direct.threads.values().any(|t| {
            self.durable.server_id == t.scope.server
                && !t.closed()
                && !t.frames.is_empty()
                && !list.iter().any(|(s, _)| s == &t.scope)
        });
        for (scope, count) in list {
            let peer = correspondent(&scope, &self.identity.authorization.value.account_id)?;
            if self.durable.direct.blocked.contains(&peer.account) {
                continue;
            }
            if self.durable.direct.threads.get(&scope.id).is_some_and(|t| {
                t.withdrawals.contains_key(&scope.server)
                    || t.prior.iter().any(|r| r.value.scope == scope)
            }) {
                continue;
            }
            if background
                && count > 0
                && self
                    .durable
                    .direct
                    .threads
                    .get(&scope.id)
                    .is_some_and(|t| t.scope == scope && t.frames.len() == count)
            {
                continue;
            }
            // A stale or rejected route must not starve other correspondents.
            if self.pull_direct(scope).await.is_err() {
                missing = true;
            }
        }
        ensure!(
            !missing,
            "Some direct conversations could not be verified. Check shared membership and devices."
        );
        Ok(())
    }
    async fn direct_history(&self, scope: &Scope, prefix: &[Record]) -> Result<Transcript> {
        if !self.feature(wire::HISTORY) {
            return self
                .get(&format!("/api/v1/direct/{}", scope.id))
                .await
                .map_err(courier_error);
        }
        let mut frames = prefix.to_vec();
        let mut end = None;
        loop {
            let offset = frames.len();
            let page: wire::HistoryPage = self
                .get(&format!("/api/v1/direct/{}/pages/{offset}", scope.id))
                .await
                .map_err(courier_error)?;
            let total = *end.get_or_insert(page.total);
            ensure!(
                page.after == offset
                    && page.total <= wire::MAX_RECORDS
                    && page.total >= total
                    && offset <= total
                    && page.segment.scope == *scope
                    && page.prefix == hash(canonical(&frames)?)
                    && page.segment.frames.len() == wire::PAGE.min(page.total - offset),
                "Direct history changed. Refresh the inbox."
            );
            frames.extend(page.segment.frames.into_iter().take(total - offset));
            if frames.len() == total {
                ensure!(
                    serde_json::to_vec(&frames)?.len() <= wire::SEGMENT_BYTES + 8192,
                    "Direct history exceeds the storage limit"
                );
                return Ok(Transcript {
                    scope: scope.clone(),
                    contacts: page.segment.contacts,
                    frames,
                });
            }
        }
    }
    async fn pull_direct(&mut self, scope: Scope) -> Result<()> {
        ensure!(
            scope.valid() && scope.server == self.durable.server_id,
            "Direct courier changed"
        );
        let me = self.identity.authorization.value.device_id.clone();
        let peer = correspondent(&scope, &self.identity.authorization.value.account_id)?;
        let joining =
            scope.peer(&me).is_none() && !self.durable.direct.threads.contains_key(&scope.id);
        ensure!(
            !self.durable.direct.blocked.contains(&peer.account),
            "Contact blocked"
        );
        let mut crossed = None;
        let mut t = if let Some(local) = self.durable.direct.threads.get(&scope.id) {
            ensure!(local.scope == scope, "Direct courier or roster changed");
            if local.terminated {
                return Ok(());
            }
            local.clone()
        } else {
            for other in self.durable.direct.threads.values() {
                if correspondent(&other.scope, &self.identity.authorization.value.account_id)?
                    .account
                    == peer.account
                {
                    ensure!(
                        other.scope.server == scope.server
                            && other.scope.first == scope.second
                            && other.scope.second == scope.first
                            && other.frames.is_empty()
                            && !other.closed()
                            && other.messages.is_empty()
                            && matches!(&other.pending, Some((r,None)) if matches!(r.value.action, Action::Request | Action::RequestActions | Action::RequestDevices | Action::RequestContinuity)),
                        "Unexpected competing direct route"
                    );
                    crossed = Some(other.scope.id.clone());
                }
            }
            ensure!(
                (scope.second.device == me || joining)
                    && (crossed.is_some() || self.durable.direct.threads.len() < ROUTES),
                "Unexpected direct route"
            );
            let mut thread = Thread::new(scope.clone());
            if joining {
                let waiting = self
                    .durable
                    .direct
                    .waiting
                    .get(&scope.id)
                    .context("No linked invitation")?;
                ensure!(waiting.server == scope.server, "Wrong invitation courier");
                thread.provider = Some(waiting.snapshot.clone());
                if let Some(history) = &waiting.history {
                    ensure!(
                        self.feature(wire::LINEAGE),
                        "Courier lacks enrollment continuity"
                    );
                    history.restore(&mut thread)?;
                }
            }
            thread
        };
        let transcript = Box::pin(self.direct_history(&scope, &t.frames)).await?;
        ensure!(transcript.scope == scope, "Unexpected direct scope");
        for c in &transcript.contacts {
            validate_contact(c, now()?)?;
            if c.authorization.value.device_id == me {
                ensure!(
                    Endpoint::from_contact(c)? == Endpoint::from_contact(&self.self_contact()?)?,
                    "Direct device changed"
                );
            } else if c.authorization.value.account_id
                != self.identity.authorization.value.account_id
                && t.original.is_none()
            {
                self.observe_contact(c)?;
            }
        }
        measured!("transcript", transcript.verify_extension(&t.frames))?;
        ensure!(
            !wire::devices(&transcript.frames) || self.feature(wire::DEVICES),
            "Courier lacks linked delivery"
        );
        if scope.peer(&me).is_none() {
            let registered = Endpoint::from_contact(&self.self_contact()?)?;
            ensure!(
                wire::linked(&transcript.frames)
                    .get(me.as_str())
                    .is_some_and(|c| Endpoint::from_contact(c).ok() == Some(registered.clone())),
                "Device is no longer enrolled"
            );
        }
        ensure!(
            matches!(
                transcript.frames[0].value.action,
                Action::Cutover(_) | Action::Handoff { .. }
            ) == !t.prior.is_empty()
                && (!wire::handoff(&transcript.frames) || self.feature(wire::UNANIMOUS)),
            "Missing mutual courier authorization"
        );
        let n = t.frames.len();
        if transcript.frames.len() == n {
            if t.original.is_none() && t.prior.is_empty() {
                t.original = Some(Box::new(transcript.contacts));
                self.save_direct(t).await?;
            }
            return Ok(());
        }
        let group = scope.group();
        // A malformed Welcome, hidden leaf, injected Commit or failed check
        // must never mutate the active provider.
        let candidate = t.provider(&self.crypto)?;
        if t.prior.is_empty() {
            t.original = Some(Box::new(transcript.contacts.clone()));
        }
        let original = t
            .original
            .as_deref()
            .context("Missing initial device authorization")?;
        for (old, new) in original.iter().zip(&transcript.contacts) {
            ensure!(
                canonical(&old.authorization)? == canonical(&new.authorization)?,
                "Direct device authorization changed"
            );
        }
        t.anchors
            .insert(scope.server.clone(), transcript.contacts.clone());
        if joining && !t.prior.is_empty() {
            t.verify_successor(&transcript.frames)?;
        }
        let mut verified = false;
        let mut roster = t.roster()?;
        let mut pre_join = joining;
        for (index, r) in transcript.frames.iter().enumerate().skip(n) {
            let v = &r.value;
            if v.sender != me
                && t.pending
                    .as_ref()
                    .is_some_and(|(r, _)| wire::change(&r.value.action))
            {
                // The accepted prefix now differs. A commit over the old prefix can never apply.
                candidate.discard_rejected_commit(&group)?;
                t.pending = None;
            }
            if wire::change(&v.action) {
                if let Action::Add { ancestry, .. } = &v.action {
                    ensure!(*ancestry == t.ancestry()?, "Enrollment history mismatch");
                }
                roster = devices::advance(roster, &v.action)?;
                if pre_join {
                    if let Action::Add {
                        contact,
                        package,
                        welcome,
                        ..
                    } = &v.action
                        && contact.authorization.value.device_id == me
                    {
                        ensure!(
                            self.durable
                                .direct
                                .waiting
                                .get(&scope.id)
                                .is_some_and(|o| &o.package == package),
                            "Unexpected enrollment"
                        );
                        let bytes = decode(welcome)?;
                        ConversationCrypto::single_welcome(&bytes)?;
                        candidate.join(&group, &bytes)?;
                        pre_join = false;
                    } else {
                        continue;
                    }
                } else if v.sender == me {
                    let (local, _) = t.pending.take().context("Unknown local change")?;
                    ensure!(
                        canonical(&local)? == canonical(r)?,
                        "Conflicting local change"
                    );
                    candidate.merge_pending(&group)?;
                } else {
                    let commit = match &v.action {
                        Action::Add { commit, .. } | Action::Remove { commit, .. } => {
                            decode(commit)?
                        }
                        _ => bail!("Unknown commit"),
                    };
                    ensure!(
                        matches!(
                            candidate.process_from(&group, &commit, Some(&v.sender))?,
                            Processed::Commit
                        ),
                        "Expected direct commit"
                    );
                }
                roster.verify(&candidate, now()?)?;
                verified = true;
                continue;
            }
            if pre_join {
                continue;
            }
            if let Action::Message(event) = &v.action {
                ensure!(
                    !t.messages.iter().any(|m| m.message_id == event.event_id),
                    "Duplicated direct event"
                );
            }
            if v.sender == me {
                let (local, body) = t.pending.take().context("Unrecognized local delivery")?;
                ensure!(
                    canonical(&local)? == canonical(r)?,
                    "Conflicting direct receipt"
                );
                if matches!(v.action, Action::Welcome(_)) {
                    candidate.merge_pending(&group)?;
                    measured!("roster", check_roster(&t, &candidate))?;
                }
                if let Some(message) = body {
                    if t.amendment.is_some() && message.action() == t.amendment {
                        t.amendment = None;
                    }
                    if message.event_kind == "message.create" && t.draft == message.body {
                        t.draft.clear();
                    }
                    t.messages.push(message);
                }
            } else {
                match &v.action {
                    Action::Add { .. } | Action::Remove { .. } => bail!("Unexpected change"),
                    Action::Request
                    | Action::RequestActions
                    | Action::RequestDevices
                    | Action::RequestContinuity => {}
                    Action::Handoff { .. } | Action::Vote(_) => {
                        measured!("roster", check_roster(&t, &candidate))?;
                        t.verify_vote(&candidate, &transcript.frames[0], r)?;
                    }
                    Action::Activate | Action::Withdraw => {}
                    Action::Cutover(data) => {
                        measured!("roster", check_roster(&t, &candidate))?;
                        let wire = decode(data)?;
                        ensure!(
                            ConversationCrypto::application_epoch(&group, &wire)? == 1,
                            "Unexpected cutover epoch"
                        );
                        let Processed::Application {
                            device_id,
                            plaintext,
                        } = candidate.process(&group, &wire)?
                        else {
                            bail!("Unexpected courier control")
                        };
                        ensure!(
                            device_id == peer.device
                                && plaintext.as_slice() == t.approval()?.as_slice(),
                            "Courier approvals do not match the local conversation"
                        );
                    }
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
                        measured!("roster", check_roster(&t, &candidate))?;
                    }
                    Action::Message(e) => {
                        if !verified {
                            measured!("roster", check_roster(&t, &candidate))?;
                            verified = true;
                        }
                        let ciphertext = decode(&e.ciphertext)?;
                        ensure!(
                            ConversationCrypto::application_epoch(&group, &ciphertext)?
                                == candidate.epoch(&group)?,
                            "Wrong direct epoch"
                        );
                        let Processed::Application {
                            device_id,
                            plaintext,
                        } = measured!("decrypt", candidate.process(&group, &ciphertext))?
                        else {
                            bail!("Unexpected direct membership change")
                        };
                        let m: Message = serde_json::from_slice(&plaintext)?;
                        ensure!(
                            device_id == v.sender
                                && m.sender_device_id == device_id
                                && m.sender_account_id
                                    == if scope.peer(&device_id).is_some() {
                                        if scope.first.device == device_id {
                                            &scope.first.account
                                        } else {
                                            &scope.second.account
                                        }
                                    } else {
                                        &wire::linked(&transcript.frames[..index])
                                            .get(device_id.as_str())
                                            .context("Unknown device")?
                                            .authorization
                                            .value
                                            .account_id
                                    }
                                    .as_str()
                                && m.schema_version == 1
                                && (m.event_kind == "message.create"
                                    || (t.actions()
                                        && m.action().is_some_and(|a| allowed(
                                            &a,
                                            t.mentions(),
                                            if m.sender_account_id == scope.first.account {
                                                &scope.second.account
                                            } else {
                                                &scope.first.account
                                            }
                                        ))))
                                && m.message_id == e.event_id
                                && m.client_timestamp == e.client_created_at
                                && m.matches_attachments(&e.attachment_references)
                                && (m.attachments.is_empty()
                                    || (self.feature(wire::FILES)
                                        && m.event_kind == "message.create"))
                                && m.body.len() <= TEXT
                                && (!m.body.trim().is_empty() || !m.attachments.is_empty()),
                            "Invalid direct message"
                        );
                        t.messages.push(m);
                    }
                }
            }
        }
        // Only replace a losing unsent request after fully verifying the peer.
        if let Some(key) = crossed {
            self.durable.direct.threads.remove(&key);
        }
        ensure!(!pre_join, "Missing device Welcome");
        t.frames = transcript.frames;
        t.save_provider(candidate, &mut self.crypto)?;
        if t.frames
            .last()
            .is_some_and(|r| matches!(r.value.action, Action::Withdraw))
        {
            return self.withdrawn(t).await;
        }
        if joining {
            self.durable.direct.waiting.remove(&scope.id);
        }
        self.save_direct(t).await
    }

    /// # Errors
    /// Rejects wrong courier, invalid stage or blocked peer. Reload after storage errors.
    pub async fn direct(&mut self, key: &str, op: Operation) -> Result<()> {
        Box::pin(self.apply_direct(key, op)).await
    }

    async fn apply_direct(&mut self, key: &str, op: Operation) -> Result<()> {
        let mut t = self
            .durable
            .direct
            .threads
            .get(key)
            .context("Unknown direct conversation")?
            .clone();
        let me = self.identity.authorization.value.clone();
        let peer = correspondent(&t.scope, &me.account_id)?.account.clone();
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
                    matches!(
                        request.value.action,
                        Action::Request
                            | Action::RequestActions
                            | Action::RequestDevices
                            | Action::RequestContinuity
                            | Action::Cutover(_)
                            | Action::Handoff { .. }
                    ),
                    "Invalid pending request"
                );
                t.frames.push(request.clone());
            }
            t.pending = None;
            t.draft.clear();
            t.amendment = None;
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
        if matches!(op, Operation::Favorite) {
            t.favorite = !t.favorite;
            return self.save_direct(t).await;
        }
        if matches!(op, Operation::Read) {
            t.read = t.messages.len();
            return self.save_direct(t).await;
        }
        ensure!(!t.closed(), "Direct conversation closed");
        if let Operation::Amend(action) = op {
            ensure!(t.ready() && t.actions(), "Conversation unavailable");
            if let Some(a) = &action {
                ensure!(
                    a.valid()
                        && allowed(a, t.mentions(), &peer)
                        && matches!(a, Interaction::Edit { .. } | Interaction::Post { .. })
                        && serde_json::to_vec(a)?.len() <= TEXT,
                    "Invalid amendment"
                );
                let item = t
                    .messages
                    .iter()
                    .find(|m| visible_post(m) && Some(m.message_id.as_str()) == a.target())
                    .context("Missing original message")?;
                ensure!(
                    !matches!(a, Interaction::Edit { .. })
                        || item.sender_account_id == me.account_id,
                    "Only the author may edit"
                );
            }
            t.amendment = action;
            return self.save_direct(t).await;
        }
        if let Operation::Draft(text) = op {
            ensure!(
                text.len() <= TEXT && t.ready(),
                "Direct draft unavailable or too long"
            );
            t.draft = text;
            return self.save_direct(t).await;
        }
        if matches!(op, Operation::Move) {
            ensure!(
                self.supports_direct()
                    && self.feature(cords_protocol::direct::CUTOVER)
                    && t.unused_courier(&self.durable.server_id)
                    && t.pending.is_none()
                    && t.ready()
                    && t.scope.server != self.durable.server_id,
                "Cannot move this conversation"
            );
            let drafts: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM attachment_staging WHERE server_id=?1 AND owned=0",
            )
            .bind(&t.scope.server)
            .fetch_one(self.store.pool())
            .await?;
            if drafts > 0 {
                ensure!(
                    !self.has_staged_route(&t.scope.server, key).await?,
                    "Send or remove your attachment draft before moving"
                );
            }
            ensure!(
                wire::devices(&t.frames),
                "Use a device-enabled conversation for a new move"
            );
            return Box::pin(self.propose(t)).await;
        }
        ensure!(
            self.supports_direct() && t.scope.server == self.durable.server_id,
            "Select the original mutual server"
        );
        self.ensure_session().await?;
        if matches!(op, Operation::Retry) {
            return Box::pin(self.retry_direct(t)).await;
        }
        ensure!(t.pending.is_none(), "Retry the pending delivery first");
        Box::pin(self.pull_direct(t.scope.clone())).await?;
        let mut t = self
            .durable
            .direct
            .threads
            .get(key)
            .context("Missing direct route")?
            .clone();
        ensure!(!t.closed(), "Direct conversation closed");
        let group = t.scope.group();
        let (action, body) = match op {
            Operation::Activate | Operation::Withdraw => {
                return Box::pin(self.decide(t, matches!(op, Operation::Activate))).await;
            }
            Operation::AddDevice(_) | Operation::RemoveDevice(_) => {
                (self.device_change(&mut t, op).await?, None)
            }
            Operation::Accept if t.frames.len() == 1 && t.scope.second.device == me.device_id => {
                ensure!(t.prior.is_empty(), "Conversation already established");
                let candidate = self.crypto.isolated_provider()?;
                let kp = candidate.key_package()?;
                t.provider = Some(encode(candidate.snapshot()?.as_slice()));
                (Action::Accept(encode(kp)), None)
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
                let candidate = self.crypto.isolated_provider()?;
                candidate.create(&group)?;
                let welcome = candidate.add(&group, &kp)?.welcome;
                t.provider = Some(encode(candidate.snapshot()?.as_slice()));
                (Action::Welcome(encode(welcome)), None)
            }
            Operation::Send(_) | Operation::Files(..) | Operation::Interact(_) if t.ready() => {
                let mut attachments = Vec::new();
                let (body, kind) = match op {
                    Operation::Send(body) => (body, "message.create"),
                    Operation::Files(body, files) => {
                        ensure!(
                            self.feature(wire::FILES)
                                && self.supports_attachments()
                                && (wire::devices(&t.frames) || !t.prior.is_empty())
                                && (1..=8).contains(&files.len())
                                && files.iter().all(|f| f.server_id == t.scope.server),
                            "File courier unavailable"
                        );
                        attachments = files;
                        (body, "message.create")
                    }
                    Operation::Interact(action) => {
                        ensure!(
                            t.actions() && action.valid() && allowed(&action, t.mentions(), &peer),
                            "Direct action unavailable"
                        );
                        let target = action.target().context("Missing message target")?;
                        let original = t
                            .messages
                            .iter()
                            .find(|m| m.message_id == target && visible_post(m))
                            .context("Unknown direct message")?;
                        ensure!(
                            !matches!(action, Interaction::Edit { .. })
                                || original.sender_account_id == me.account_id,
                            "Only the author can edit a direct message"
                        );
                        (serde_json::to_string(&action)?, KIND)
                    }
                    _ => bail!("Missing direct content"),
                };
                ensure!(
                    t.frames.len()
                        < wire::start(&t.frames)
                            + if self.feature(wire::LINEAGE) {
                                wire::message_limit(&t.frames)
                            } else {
                                wire::LEGACY_MESSAGES
                            }
                        && (!body.trim().is_empty() || !attachments.is_empty())
                        && body.len() <= TEXT,
                    "Direct message limit reached or invalid text"
                );
                let m = Message {
                    schema_version: 1,
                    message_id: id(),
                    sender_account_id: me.account_id,
                    sender_device_id: me.device_id,
                    client_timestamp: now()?,
                    event_kind: kind.into(),
                    body,
                    attachments,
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
                let candidate = t.provider(&self.crypto)?;
                measured!("roster", check_roster(&t, &candidate))?;
                let ciphertext = encode(measured!(
                    "encrypt",
                    candidate.encrypt(&group, &Zeroizing::new(serde_json::to_vec(&m)?))
                )?);
                t.save_provider(candidate, &mut self.crypto)?;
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
                    attachment_references: m
                        .attachments
                        .iter()
                        .map(|d| cords_protocol::attachments::AttachmentReferenceV1 {
                            object_id: d.object_id,
                            server_id: d.server_id.clone(),
                        })
                        .collect(),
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
