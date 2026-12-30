//! Project authenticated inner events without changing signed or cached bytes.
use super::*;
pub use cords_protocol::interactions::Action;
use cords_protocol::interactions::{FEATURE, KIND};
use std::collections::BTreeSet;

/// Stored inside the sealed vault, never sent to the relay.
#[derive(Default, Serialize, Deserialize)]
pub(super) struct Timeline {
    hidden: BTreeSet<String>,
    changes: BTreeMap<String, Changes>,
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Changes {
    pub(super) edit: Option<(u64, String)>,
    deleted: bool,
    pin: Option<(u64, bool)>,
    pub(super) reactions: BTreeMap<String, BTreeMap<String, (u64, bool)>>,
}

impl Changes {
    pub(super) fn apply(
        &mut self,
        sequence: u64,
        actor: &str,
        author: &str,
        action: &Action,
        id: &str,
    ) {
        if self.deleted {
            return;
        }
        match action {
            Action::Delete { .. } if actor == author => {
                *self = Self {
                    deleted: true,
                    ..Self::default()
                };
            }
            Action::Edit { .. }
                if actor == author
                    && self.edit.as_ref().is_none_or(|(last, _)| sequence > *last) =>
            {
                self.edit = Some((sequence, id.to_owned()));
            }
            Action::Pin { active, .. } if self.pin.is_none_or(|(last, _)| sequence > last) => {
                self.pin = Some((sequence, *active));
            }
            Action::Reaction { emoji, active, .. } => {
                let entry = self
                    .reactions
                    .entry(emoji.clone())
                    .or_default()
                    .entry(actor.into())
                    .or_default();
                if sequence > entry.0 {
                    *entry = (sequence, *active);
                }
            }
            _ => {}
        }
    }
}

/// Presentation metadata for one authenticated, visible message.
#[derive(Default, Debug)]
pub struct Decorations {
    pub edited: bool,
    pub deleted: bool,
    pub pinned: bool,
    pub reply: Option<String>,
    pub mention: Option<String>,
    pub reactions: Vec<(String, usize, bool)>,
}

impl Client {
    #[must_use]
    pub fn supports_interactions(&self) -> bool {
        self.durable
            .server_features
            .get(&self.durable.server_id)
            .is_some_and(|features| features.iter().any(|f| f == FEATURE))
    }

    /// Submit through the same replay-safe application outbox as ordinary messages.
    /// # Errors
    /// Returns stale target, author, membership, transport or storage errors.
    pub async fn stage_action(&mut self, route: &str, action: Action) -> Result<String> {
        ensure!(
            self.supports_interactions(),
            "This server does not advertise message actions"
        );
        ensure!(action.valid(), "Invalid message action");
        let body = serde_json::to_string(&action)?;
        self.stage_application(route, &body, Vec::new(), None, Some(&action))
            .await
    }

    pub(super) async fn check_action(&self, route: &str, action: &Action) -> Result<()> {
        if let Action::Post {
            mention: Some(id), ..
        } = action
        {
            ensure!(
                self.cached_members()
                    .iter()
                    .any(|c| &c.authorization.value.account_id == id),
                "Choose a verified account from this server"
            );
        }
        if let Some(target) = action.target() {
            let (author, _) = self
                .target_author(route, target)
                .await?
                .context("Original message is unavailable")?;
            ensure!(
                !self
                    .changes(&self.durable.server_id, route, target)
                    .is_some_and(|c| c.deleted),
                "Message was deleted"
            );
            if matches!(action, Action::Edit { .. } | Action::Delete { .. }) {
                ensure!(
                    author == self.identity.authorization.value.account_id,
                    "Only the author may change this message"
                );
            }
        }
        Ok(())
    }

    async fn target_author(&self, route: &str, id: &str) -> Result<Option<(String, u64)>> {
        let sequence:Option<i64>=sqlx::query_scalar("SELECT sequence FROM message_cache WHERE server_id=?1 AND route_id=?2 AND message_id=?3 AND sequence>0")
            .bind(&self.durable.server_id).bind(route).bind(id).fetch_optional(self.store.pool()).await?;
        let Some(seq) = sequence else { return Ok(None) };
        let m = self.cached_message(route, id).await?;
        if m.event_kind == "message.create" || matches!(m.action(), Some(Action::Post { .. })) {
            return Ok(Some((m.sender_account_id, u64::try_from(seq)?)));
        }
        Ok(None)
    }

    pub(super) async fn project_action(
        &mut self,
        route: &str,
        sequence: u64,
        message: &Message,
    ) -> Result<()> {
        if sequence == 0 || message.event_kind != KIND {
            return Ok(());
        }
        let Some(action) = message.action() else {
            return Ok(());
        };
        if matches!(action, Action::Post { .. }) {
            return Ok(());
        }
        let target = action.target().context("Missing action target")?;
        let key = format!("{}/{route}", self.durable.server_id);
        let original = self.target_author(route, target).await?;
        let timeline = self.durable.timelines.entry(key).or_default();
        if !timeline.hidden.insert(message.message_id.clone()) {
            return Ok(());
        }
        // Missing history (including pre-Welcome history) never grants a target.
        if let Some((author, created)) = original
            && sequence > created
        {
            let actor = &message.sender_account_id;
            if actor != &author && matches!(action, Action::Edit { .. } | Action::Delete { .. }) {
                return Ok(());
            }
            timeline
                .changes
                .entry(target.to_owned())
                .or_default()
                .apply(sequence, actor, &author, &action, &message.message_id);
        }
        Ok(())
    }

    pub(super) fn deleted(&self, route: &str, id: &str) -> bool {
        self.changes(&self.durable.server_id, route, id)
            .is_some_and(|c| c.deleted)
    }

    fn changes(&self, server: &str, route: &str, id: &str) -> Option<&Changes> {
        self.durable
            .timelines
            .get(&format!("{server}/{route}"))?
            .changes
            .get(id)
    }

    pub(super) fn hidden_actions(&self, server: &str, route: &str) -> Option<&BTreeSet<String>> {
        self.durable
            .timelines
            .get(&format!("{server}/{route}"))
            .map(|t| &t.hidden)
    }

    /// Most recently pinned messages in the active channel's local history.
    #[must_use]
    pub fn pinned_messages(&self, route: &str) -> Vec<String> {
        let mut ids: Vec<_> = self
            .durable
            .timelines
            .get(&format!("{}/{route}", self.durable.server_id))
            .into_iter()
            .flat_map(|t| &t.changes)
            .filter_map(|(id, c)| {
                let (sequence, true) = c.pin? else {
                    return None;
                };
                (!c.deleted).then_some((sequence, id.clone()))
            })
            .collect();
        ids.sort_unstable_by(|a, b| b.cmp(a));
        ids.into_iter().map(|(_, id)| id).collect()
    }

    pub(super) async fn present(
        &self,
        server: &str,
        route: &str,
        mut m: Message,
    ) -> Result<(Message, Decorations)> {
        let mut meta = Decorations::default();
        if m.event_kind == KIND {
            // This clone is now presentation text. Never interpret user text as another action.
            let action = m.action();
            m.event_kind = "message.create".into();
            match action {
                Some(Action::Post {
                    text,
                    reply,
                    mention,
                }) => {
                    m.body = text;
                    meta.mention = mention;
                    meta.reply = reply;
                }
                _ => {
                    m.body = "Message action".into();
                    return Ok((m, meta));
                }
            }
        }
        if let Some(c) = self.changes(server, route, &m.message_id) {
            meta.deleted = c.deleted;
            if c.deleted {
                m.body = "Message deleted".into();
                m.attachments.clear();
                meta.reply = None;
                meta.mention = None;
                return Ok((m, meta));
            }
            if let Some((_, id)) = &c.edit {
                let edit = self.cached_message_for_server(server, route, id).await?;
                if let Some(Action::Edit { target, text }) = edit.action()
                    && target == m.message_id
                    && edit.sender_account_id == m.sender_account_id
                {
                    m.body = text;
                    meta.edited = true;
                }
            }
            meta.pinned = c.pin.is_some_and(|(_, active)| active);
            for (emoji, actors) in &c.reactions {
                let count = actors.values().filter(|(_, active)| *active).count();
                if count > 0 {
                    let mine = actors
                        .get(&self.identity.authorization.value.account_id)
                        .is_some_and(|(_, v)| *v);
                    meta.reactions.push((emoji.clone(), count, mine));
                }
            }
        }
        Ok((m, meta))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "manual release projection scaling probe"]
    fn projection_scaling() -> Result<()> {
        let mut projection = Timeline::default();
        let key = protection::random_key();
        for i in 1_u64..=100_000 {
            projection
                .hidden
                .insert(uuid::Uuid::from_u128(i.into()).to_string());
            // Ten operations per target. Keep the latest pin and reaction.
            let target = uuid::Uuid::from_u128(1_000_000 + u128::from((i - 1) / 10)).to_string();
            let changes = projection.changes.entry(target).or_default();
            changes.pin = Some((i, true));
            changes
                .reactions
                .entry("ok".into())
                .or_default()
                .insert("synthetic actor".into(), (i, true));
            if matches!(i, 1000 | 10_000 | 100_000) {
                let mut times = Vec::new();
                let mut bytes = 0;
                for _ in 0..7 {
                    let start = std::time::Instant::now();
                    let sealed =
                        protection::seal(&key, b"probe", &serde_json::to_vec(&projection)?)?;
                    bytes = sealed.len();
                    let saved = start.elapsed();
                    let restore = std::time::Instant::now();
                    let loaded: Timeline =
                        serde_json::from_slice(&protection::open(&key, b"probe", &sealed)?)?;
                    times.push((saved, restore.elapsed()));
                    assert_eq!(loaded.hidden.len(), projection.hidden.len());
                }
                times.sort_unstable();
                let save = times[3].0;
                times.sort_unstable_by_key(|t| t.1);
                println!(
                    "actions={i} sealed={bytes} save={save:?} restore={:?}",
                    times[3].1
                );
            }
        }
        Ok(())
    }

    #[test]
    fn author_and_sequence_bound_mutations() {
        let mut c = Changes::default();
        let edit = Action::Edit {
            target: "target".into(),
            text: "edited".into(),
        };
        c.apply(2, "other", "author", &edit, "bad");
        assert!(c.edit.is_none());
        c.apply(4, "author", "author", &edit, "new");
        c.apply(3, "author", "author", &edit, "old");
        assert_eq!(c.edit.as_ref().unwrap().1, "new");
        let react = |active| Action::Reaction {
            target: "target".into(),
            emoji: "ok".into(),
            active,
        };
        c.apply(6, "other", "author", &react(false), "off");
        c.apply(5, "other", "author", &react(true), "on");
        c.apply(7, "author", "author", &react(true), "on");
        assert_eq!(c.reactions["ok"]["other"], (6, false));
        assert_eq!(c.reactions["ok"]["author"], (7, true));
        let delete = Action::Delete {
            target: "target".into(),
        };
        c.apply(8, "other", "author", &delete, "bad");
        assert!(!c.deleted);
        c.apply(9, "author", "author", &delete, "ok");
        c.apply(10, "author", "author", &edit, "late");
        assert!(c.deleted && c.edit.is_none() && c.reactions.is_empty());
    }
}
