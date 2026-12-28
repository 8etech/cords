//! Private read positions. Neither transport cursors nor alert delivery acknowledge posts.
use super::*;
use cords_protocol::{interactions::Action, roles::Permission};

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Position {
    through: u64,
    #[serde(default)]
    saved: String,
    #[serde(default)]
    favorite: bool,
    // Relay order is independent of local arrival and UUID ordering.
    pending: BTreeMap<u64, String>,
    mentions: std::collections::BTreeSet<u64>,
}

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Activity {
    pub unread: u64,
    pub mentions: u64,
    pub first: String,
    pub mention: String,
    pub latest: String,
    pub saved: String,
    pub favorite: bool,
}

impl Position {
    fn record(&mut self, sequence: u64, id: &str, mention: bool) {
        if sequence > self.through
            && let std::collections::btree_map::Entry::Vacant(slot) = self.pending.entry(sequence)
        {
            slot.insert(id.to_owned());
            if mention {
                self.mentions.insert(sequence);
            }
        }
    }
    fn summary(&self) -> Activity {
        let mut result = Activity {
            saved: self.saved.clone(),
            favorite: self.favorite,
            ..Activity::default()
        };
        if let Some((_, first)) = self.pending.first_key_value() {
            result.first.clone_from(first);
        }
        if let Some((_, latest)) = self.pending.last_key_value() {
            result.latest.clone_from(latest);
        }
        result.unread = self.pending.len() as u64;
        result.mentions = self.mentions.len() as u64;
        if let Some(id) = self.mentions.first().and_then(|seq| self.pending.get(seq)) {
            result.mention.clone_from(id);
        }
        result
    }
    fn acknowledge(&mut self, target: &str) -> bool {
        let Some((&seq, _)) = self.pending.iter().find(|(_, id)| id.as_str() == target) else {
            return false;
        };
        self.through = seq;
        self.pending.retain(|&key, _| key > seq);
        self.mentions.retain(|&key| key > seq);
        true
    }
}

impl Client {
    pub(super) fn observe_activity(&mut self, route: &str, sequence: u64, m: &Message) {
        if sequence == 0 {
            return;
        }
        let key = format!("{}/{route}", self.durable.server_id);
        let mention = match m.action() {
            Some(Action::Delete { target }) => {
                if self.deleted(route, &target)
                    && let Some(p) = self.durable.reading.get_mut(&key)
                {
                    if p.saved == target {
                        p.saved.clear();
                    }
                    p.pending.retain(|_, id| *id != target);
                    p.mentions.retain(|seq| p.pending.contains_key(seq));
                }
                return;
            }
            Some(Action::Post { mention, .. }) => mention,
            None if m.event_kind == "message.create" => None,
            _ => return,
        };
        let me = &self.identity.authorization.value.account_id;
        if me != &m.sender_account_id && !self.deleted(route, &m.message_id) {
            self.durable.reading.entry(key).or_default().record(
                sequence,
                &m.message_id,
                mention.as_ref() == Some(me),
            );
        }
    }

    pub(super) fn activity_allowed(&self, server: &str, key: &str) -> bool {
        let Some(local) = self.durable.channel_identities.get(key) else {
            return false;
        };
        let ch = &local.channel;
        let admitted = if server == self.durable.server_id {
            self.durable.admission_state == "active"
        } else {
            self.durable
                .servers
                .get(server)
                .is_some_and(|s| s.admission_state == "active")
        };
        let revision = self
            .durable
            .role_revisions
            .get(server)
            .copied()
            .unwrap_or(0);
        let scoped = self.durable.role_actions.get(key);
        admitted
            && !self.durable.burned
            && !self.durable.revoked
            && local.listed
            && !local.archived
            && !ch.locally_archived
            && !ch.transition.as_ref().is_some_and(|t| t.value.retired)
            && ch
                .identity
                .as_ref()
                .is_some_and(|id| id.value.server_id == server)
            && (ch.confidentiality_mode == ConfidentialityMode::Public
                || ch.members.iter().any(|m| {
                    m.authorization.value.device_id == self.identity.authorization.value.device_id
                }))
            && (!self.durable.role_enforced.contains(server)
                || scoped.is_some_and(|s| s.active && s.policy_revision >= revision))
            && scoped.is_none_or(|s| {
                !s.active
                    || (s.permissions.contains(&Permission::ViewChannel)
                        && s.permissions.contains(&Permission::ReadMessages))
            })
    }

    /// Return a visible inclusive page end after an authenticated jump.
    /// # Errors
    /// Rejects hidden, missing and inaccessible targets or storage errors.
    pub async fn page_after(&self, route: &str, target: &str, following: usize) -> Result<String> {
        let server = &self.durable.server_id;
        let key = format!("{server}/{route}");
        ensure!(
            self.activity_allowed(server, &key) && following < 100,
            "Channel unavailable"
        );
        self.next_visible_end(route, target, following).await
    }

    pub(super) async fn next_visible_end(
        &self,
        route: &str,
        target: &str,
        following: usize,
    ) -> Result<String> {
        let server = &self.durable.server_id;
        let hidden = self.hidden_actions(server, route);
        ensure!(
            !hidden.is_some_and(|set| set.contains(target)),
            "Invalid message anchor"
        );
        let seq: i64 = sqlx::query_scalar("SELECT sequence FROM message_cache WHERE server_id=?1 AND route_id=?2 AND message_id=?3")
            .bind(server).bind(route).bind(target).fetch_one(self.store.pool()).await?;
        let mut ids = sqlx::query_scalar::<_, String>(
            "SELECT message_id FROM message_cache WHERE server_id=?1 AND route_id=?2
             AND (sequence=0,sequence,message_id)>(?3=0,?3,?4)
             ORDER BY (sequence=0),sequence,message_id",
        )
        .bind(server)
        .bind(route)
        .bind(seq)
        .bind(target)
        .fetch(self.store.pool());
        let mut end = target.to_owned();
        let mut remaining = following;
        while remaining > 0 {
            let Some(row) = ids.next().await else { break };
            let id = row?;
            if !hidden.is_some_and(|set| set.contains(&id)) {
                end = id;
                remaining -= 1;
            }
        }
        Ok(end)
    }

    /// Current authorized unread summary. Empty when access is unavailable.
    #[must_use]
    pub fn channel_activity(&self, server: &str, route: &str) -> Activity {
        let key = format!("{server}/{route}");
        self.durable
            .reading
            .get(&key)
            .filter(|_| self.activity_allowed(server, &key))
            .map(Position::summary)
            .unwrap_or_default()
    }

    /// Aggregate authorized post and direct mention counts for the server rail.
    #[must_use]
    pub fn server_activity(&self, server: &str) -> (u64, u64) {
        let prefix = format!("{server}/");
        self.durable
            .reading
            .range(prefix.clone()..)
            .take_while(|(k, _)| k.starts_with(&prefix))
            .filter(|(k, _)| self.activity_allowed(server, k))
            .fold((0, 0), |(posts, mentions), (_, p)| {
                (
                    posts + p.pending.len() as u64,
                    mentions + p.mentions.len() as u64,
                )
            })
    }

    /// Prioritize a channel on this device, independently of shared pins.
    /// # Errors
    /// Rejects changed access or scope and failed authenticated storage.
    pub async fn favorite_channel(
        &mut self,
        account: &str,
        server: &str,
        route: &str,
        favorite: bool,
    ) -> Result<()> {
        let key = self.reading_scope(account, server, route)?;
        self.durable.reading.entry(key).or_default().favorite = favorite;
        self.persist(&[], &[]).await
    }

    /// Set a private return point independently of read counts and shared pins.
    /// # Errors
    /// Rejects missing, deleted or inaccessible posts and stale contexts.
    pub async fn save_place(
        &mut self,
        account: &str,
        server: &str,
        route: &str,
        target: &str,
    ) -> Result<()> {
        let key = self.reading_scope(account, server, route)?;
        if !target.is_empty() {
            ensure!(!self.deleted(route, target), "Message no longer available");
            let page = self.history_window(route, Some(target), 1).await?;
            ensure!(
                page.messages.last().is_some_and(|m| m.message_id == target),
                "Message unavailable"
            );
        }
        target.clone_into(&mut self.durable.reading.entry(key).or_default().saved);
        self.persist(&[], &[]).await
    }

    fn reading_scope(&self, account: &str, server: &str, route: &str) -> Result<String> {
        let key = format!("{server}/{route}");
        ensure!(
            self.identity.authorization.value.account_id == account
                && server == self.durable.server_id
                && self.activity_allowed(server, &key),
            "Reading context changed"
        );
        Ok(key)
    }

    /// Mark through an observed incoming post, leaving later arrivals unread.
    /// # Errors
    /// Refuses changed authority or scope and failed authenticated persistence.
    pub async fn mark_read(
        &mut self,
        account: &str,
        server: &str,
        route: &str,
        target: &str,
    ) -> Result<()> {
        let key = self.reading_scope(account, server, route)?;
        if let Some(p) = self.durable.reading.get_mut(&key)
            && p.acknowledge(target)
        {
            self.persist(&[], &[]).await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "manual release unread scaling probe"]
    fn unread_scaling() -> Result<()> {
        let key = protection::random_key();
        let mut p = Position::default();
        for seq in 1_u64..=100_000 {
            p.record(
                seq,
                &uuid::Uuid::from_u128(seq.into()).to_string(),
                seq % 50 == 0,
            );
            if matches!(seq, 1000 | 10_000 | 100_000) {
                let mut samples = Vec::new();
                for _ in 0..7 {
                    let start = std::time::Instant::now();
                    let sealed = protection::seal(&key, b"probe", &serde_json::to_vec(&p)?)?;
                    samples.push((start.elapsed(), sealed.len()));
                }
                samples.sort_unstable();
                let start = std::time::Instant::now();
                for _ in 0..1000 {
                    std::hint::black_box(p.summary());
                }
                println!(
                    "pending={seq} save={:?} bytes={} summaries_1000={:?}",
                    samples[3].0,
                    samples[3].1,
                    start.elapsed()
                );
            }
        }
        Ok(())
    }

    #[test]
    fn acknowledgements_are_ordered_idempotent_and_bounded_by_snapshot() -> Result<()> {
        let mut p = Position::default();
        p.record(5, "second", true);
        p.record(2, "first", false);
        let old = p.summary();
        assert_eq!(old.first, "first");
        assert_eq!(old.mention, "second");
        p.record(6, "later", true);
        assert!(p.acknowledge(&old.latest));
        let mut p: Position = serde_json::from_slice(&serde_json::to_vec(&p)?)?;
        p.record(2, "first", false);
        assert!(!p.acknowledge(&old.latest));
        assert_eq!(p.summary().first, "later");
        assert_eq!(p.summary().unread, 1);
        assert!(p.acknowledge("later"));
        assert_eq!(p.summary(), Activity::default());
        Ok(())
    }
}
