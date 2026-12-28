//! Ephemeral, authenticated history search. See ADR 0020.
use super::*;

const BATCH: u32 = 64;
const PAGE: usize = 32;

struct Route {
    id: String,
    name: String,
    actions: usize,
}

/// Opaque continuation owned by the unlocked account worker. Never serialize it.
pub struct Search {
    account: String,
    server: String,
    origin: String,
    routes: Vec<Route>,
    at: usize,
    before: (i64, String),
    needle: Zeroizing<String>,
    author: String,
    pinned: bool,
    files: bool,
    hits: Vec<Hit>,
    paused: bool,
}

/// A bounded presentation excerpt with a stable navigation target.
pub struct Hit {
    pub route: String,
    pub channel: String,
    pub id: String,
    pub account: String,
    pub excerpt: String,
    pub timestamp: u64,
    pub pinned: bool,
}

impl std::fmt::Debug for Search {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Search [private]")
    }
}

impl std::fmt::Debug for Hit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Hit [private]")
    }
}

impl Client {
    /// Plan a local scan, starting with the current channel.
    /// # Errors
    /// Rejects overlong or empty searches and unavailable scopes.
    pub fn search_local(
        &self,
        origin: &str,
        all: bool,
        text: &str,
        author: &str,
        pinned: bool,
        files: bool,
    ) -> Result<Search> {
        let text = text.trim();
        ensure!(
            text.len() <= 1024
                && author.len() <= 256
                && (pinned || files || !text.is_empty() || !author.is_empty()),
            "Enter text or choose a filter"
        );
        let server = &self.durable.server_id;
        let mut routes = Vec::new();
        for (key, local) in &self.durable.channel_identities {
            let ch = &local.channel;
            let id = &ch.channel_id;
            if (all || origin == id) && self.activity_allowed(server, key) {
                routes.push(Route {
                    id: id.clone(),
                    name: ch.name.clone(),
                    actions: self
                        .hidden_actions(server, id)
                        .map_or(0, std::collections::BTreeSet::len),
                });
            }
        }
        routes.sort_by_key(|r| (r.id != origin, r.name.to_lowercase()));
        ensure!(
            routes.first().is_some_and(|r| r.id == origin),
            "Choose a readable channel"
        );
        Ok(Search {
            account: self.identity.authorization.value.account_id.clone(),
            server: server.clone(),
            origin: origin.into(),
            routes,
            at: 0,
            before: (i64::MAX, String::new()),
            needle: Zeroizing::new(text.to_lowercase()),
            author: author.into(),
            pinned,
            files,
            hits: Vec::new(),
            paused: false,
        })
    }
}

impl Search {
    /// Invalidate every excerpt together on any loss of authority or projection change.
    #[must_use]
    pub fn current(&self, client: &Client, origin: &str) -> bool {
        self.origin == origin
            && self.server == client.durable.server_id
            && self.account == client.identity.authorization.value.account_id
            && self.routes.iter().all(|route| {
                client.activity_allowed(&self.server, &format!("{}/{}", self.server, route.id))
                    && client
                        .hidden_actions(&self.server, &route.id)
                        .map_or(0, std::collections::BTreeSet::len)
                        == route.actions
            })
    }

    #[must_use]
    pub fn scanning(&self) -> bool {
        !self.paused && self.at < self.routes.len()
    }
    #[must_use]
    pub fn more(&self) -> bool {
        self.paused
    }
    /// Discard the previous page before continuing.
    pub fn resume(&mut self) {
        if self.paused {
            self.paused = false;
            self.hits.clear();
        }
    }

    /// Expose only complete pages in the original verified scope.
    #[must_use]
    pub fn hits(&self, client: &Client, origin: &str) -> &[Hit] {
        if self.scanning() || !self.current(client, origin) {
            return &[];
        }
        &self.hits
    }

    /// Scan a bounded slice of accepted posts. Discard the search on error.
    /// # Errors
    /// Rejects changed scope, unreadable cache rows or failed authentication.
    pub async fn step(&mut self, client: &Client, origin: &str) -> Result<()> {
        ensure!(self.current(client, origin), "Conversation changed");
        if !self.scanning() {
            return Ok(());
        }
        let route = &self.routes[self.at];
        let rows: Vec<(i64, String, Vec<u8>)> = sqlx::query_as(
            "SELECT sequence,message_id,sealed FROM message_cache
             WHERE server_id=?1 AND route_id=?2 AND sequence>0 AND (sequence,message_id)<(?3,?4)
             ORDER BY sequence DESC,message_id DESC LIMIT ?5",
        )
        .bind(&self.server)
        .bind(&route.id)
        .bind(self.before.0)
        .bind(&self.before.1)
        .bind(BATCH)
        .fetch_all(client.store.pool())
        .await?;
        let last = rows.len() < usize::try_from(BATCH)?;
        let hidden = client.hidden_actions(&self.server, &route.id);
        for (seq, id, sealed) in rows {
            self.before = (seq, id.clone());
            if hidden.is_some_and(|set| set.contains(&id)) || client.deleted(&route.id, &id) {
                continue;
            }
            let raw = client.open_cached_message(&self.server, &route.id, &id, &sealed)?;
            ensure!(raw.message_id == id, "Invalid message binding");
            if !self.author.is_empty() && self.author != raw.sender_account_id {
                continue;
            }
            if raw.event_kind != "message.create"
                && !matches!(
                    raw.action(),
                    Some(cords_protocol::interactions::Action::Post { .. })
                )
            {
                continue;
            }
            let (message, meta) = client.present(&self.server, &route.id, raw).await?;
            if meta.deleted
                || (self.pinned && !meta.pinned)
                || (self.files && message.attachments.is_empty())
            {
                continue;
            }
            let Some(excerpt) = matching_excerpt(&message.body, &self.needle) else {
                continue;
            };
            self.hits.push(Hit {
                route: route.id.clone(),
                channel: route.name.clone(),
                id,
                account: message.sender_account_id,
                excerpt,
                timestamp: message.client_timestamp,
                pinned: meta.pinned,
            });
            if self.hits.len() == PAGE {
                self.paused = true;
                return Ok(());
            }
        }
        if last {
            self.at += 1;
            self.before = (i64::MAX, String::new());
        }
        Ok(())
    }
}

fn matching_excerpt(body: &str, needle: &str) -> Option<String> {
    if body.is_empty() && needle.is_empty() {
        return Some("Attachment".into());
    }
    let lower = body.to_lowercase();
    let offset = lower.find(needle)?;
    // Case conversion can change byte length. Count scalar values in the
    // folded text, then slice only on scalar boundaries in the original.
    let start = lower[..offset].chars().count().saturating_sub(56);
    let mut chars = body.chars().skip(start);
    let mut text = String::new();
    if start != 0 {
        text.push('…');
    }
    text.extend(
        chars
            .by_ref()
            .take(200)
            .map(|c| if c.is_whitespace() { ' ' } else { c }),
    );
    if chars.next().is_some() {
        text.push('…');
    }
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unicode_and_late_matches_are_bounded() {
        let text = format!("{}İce ÉCHO{}", "🦀".repeat(200), "x".repeat(200));
        let excerpt = matching_excerpt(&text, "écho").unwrap_or_default();
        assert!(excerpt.contains("ÉCHO") && excerpt.chars().count() <= 202);
        assert!(matching_excerpt("other", "missing").is_none());
    }
}
