//! A separate, expendable WSS stream. No history cursor, draft or MLS interaction.
use super::*;
use cords_protocol::activity::{Entry, FEATURE, MAX_FRAME, PROTOCOL, Pulse, Reply};
use std::{collections::BTreeSet, sync::Mutex, time::Instant};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct View {
    pub available: BTreeSet<String>,
    pub typing: BTreeSet<String>,
    pub ready: bool,
}

#[derive(Default)]
struct State {
    reply: Option<(Instant, Vec<Entry>)>,
    composing: Option<Instant>,
    last: Option<Instant>,
    sent: Option<Instant>,
    ready: bool,
}
impl State {
    fn input(&mut self, active: bool, now: Instant) {
        if !active {
            self.composing = None;
        } else if self.ready
            && self
                .last
                .is_none_or(|t| now.duration_since(t) >= Duration::from_secs(3))
        {
            self.last = Some(now);
            self.composing = Some(now);
        }
    }
    fn pulse(&mut self, serial: u64, available: bool, route: &str, now: Instant) -> Pulse {
        let mut p = Pulse {
            serial,
            available,
            ..Pulse::default()
        };
        if let Some(time) = self.composing
            && !route.is_empty()
        {
            let age = now.duration_since(time);
            if age < Duration::from_secs(6) {
                p.route = route.to_owned();
                if self.sent != Some(time) {
                    p.remaining_ms = 6000 - u32::try_from(age.as_millis()).unwrap_or(6000);
                    self.sent = Some(time);
                }
            }
        }
        p
    }
    fn view(&self, online: bool, route: &str, now: Instant) -> View {
        let mut v = View {
            ready: self.ready,
            ..View::default()
        };
        if let Some((sent, rows)) = &self.reply {
            let elapsed = now.duration_since(*sent).as_millis();
            for row in rows {
                if online && elapsed < u128::from(row.online_ms) {
                    v.available.insert(row.account.clone());
                }
                if !route.is_empty() && route == row.route && elapsed < u128::from(row.typing_ms) {
                    v.typing.insert(row.account.clone());
                }
            }
        }
        v
    }
}

#[derive(PartialEq, Eq)]
struct Scope {
    account: String,
    server: String,
    token: String,
    online: bool,
    route: String,
}
#[derive(Default)]
pub struct Link {
    state: Arc<Mutex<State>>,
    scope: Option<Scope>,
    job: Option<tokio::task::JoinHandle<()>>,
    retry: Option<Instant>,
}
impl std::fmt::Debug for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Activity [private]")
    }
}
impl Drop for Link {
    fn drop(&mut self) {
        self.clear();
    }
}
impl Link {
    pub fn clear(&mut self) {
        if let Some(job) = self.job.take() {
            job.abort();
        }
        if self.scope.take().is_some() {
            self.state = Arc::default();
        }
        self.retry = None;
    }
    /// Called only for explicit local editing. No text enters this path.
    pub fn input(&self, route: &str, active: bool) {
        if self
            .scope
            .as_ref()
            .is_some_and(|s| !route.is_empty() && s.route == route)
            && let Ok(mut state) = self.state.lock()
        {
            state.input(active, Instant::now());
        }
    }
    #[must_use]
    pub fn view(&self, account: &str, server: &str, route: &str) -> View {
        if let Some(scope) = &self.scope
            && scope.account == account
            && scope.server == server
            && self.job.as_ref().is_some_and(|job| !job.is_finished())
            && let Ok(state) = self.state.lock()
        {
            return state.view(
                scope.online,
                if route == scope.route { route } else { "" },
                Instant::now(),
            );
        }
        View::default()
    }
}

impl Client {
    #[must_use]
    pub fn supports_activity(&self) -> bool {
        self.feature(FEATURE) && self.role_policy_enforced() && !self.direct_privacy_hold()
    }
    #[must_use]
    pub fn shares_availability(&self) -> bool {
        self.supports_activity() && self.navigation().is_some_and(|n| n.presence)
    }
    #[must_use]
    pub fn typing_allowed(&self, route: &str) -> bool {
        let server = &self.durable.server_id;
        let key = format!("{server}/{route}");
        self.supports_activity()
            && self.activity_allowed(server, &key)
            && self
                .durable
                .channel_identities
                .get(&key)
                .is_some_and(|l| l.channel.confidentiality_mode == ConfidentialityMode::Public)
            && self.cached_effective_actions(Some(route)).is_some_and(|a| {
                a.permissions
                    .contains(&cords_protocol::roles::Permission::SendMessages)
            })
    }
    #[must_use]
    pub fn shares_typing(&self, route: &str) -> bool {
        self.typing_allowed(route) && self.navigation().is_some_and(|n| n.typing.contains(route))
    }
    /// None selects availability. A route selects only that public conversation.
    /// # Errors
    /// Refuses unnegotiated disclosure, unsupported conversations and failed vault writes.
    pub async fn share_activity(&mut self, route: Option<&str>, enabled: bool) -> Result<()> {
        ensure!(
            self.supports_activity() && self.durable.admission_state == "active",
            "Live activity unavailable"
        );
        if let Some(route) = route {
            if enabled {
                ensure!(
                    self.typing_allowed(route),
                    "Typing is unavailable in this channel"
                );
                self.navigation_mut().typing.insert(route.into());
            } else {
                self.navigation_mut().typing.remove(route);
            }
        } else {
            self.navigation_mut().presence = enabled;
        }
        if let Err(e) = self.persist(&[], &[]).await {
            if enabled {
                if let Some(route) = route {
                    self.navigation_mut().typing.remove(route);
                } else {
                    self.navigation_mut().presence = false;
                }
            }
            return Err(e);
        }
        Ok(())
    }

    /// Reconcile after session or foreground changes. Drops outstanding input
    /// on every transition. A failed activity link never forces a history sync.
    pub fn maintain_activity(&self, link: &mut Link, route: &str) {
        let online = self.shares_availability();
        let route = if self.shares_typing(route) { route } else { "" };
        let Some(session) = self
            .durable
            .session
            .as_ref()
            .filter(|s| s.expires_at > now().unwrap_or(u64::MAX))
        else {
            link.clear();
            return;
        };
        if (!online && route.is_empty())
            || self.durable.burned
            || self.durable.revoked
            || self.durable.admission_state != "active"
        {
            link.clear();
            return;
        }
        let scope = Scope {
            account: self.identity.authorization.value.account_id.clone(),
            server: self.durable.server_id.clone(),
            token: hash(&session.token),
            online,
            route: route.into(),
        };
        if link.scope.as_ref() == Some(&scope) {
            if link.job.as_ref().is_some_and(|j| !j.is_finished())
                || link.retry.is_some_and(|t| t > Instant::now())
            {
                return;
            }
        }
        link.clear();
        let origin = &self.durable.origin;
        let url = format!("{}/api/v1/events", origin.replacen("https://", "wss://", 1));
        let Ok(mut request) = url.into_client_request() else {
            return;
        };
        let Ok(auth) = format!("Bearer {}", session.token).parse() else {
            return;
        };
        request.headers_mut().insert("authorization", auth);
        request.headers_mut().insert(
            "sec-websocket-protocol",
            PROTOCOL.parse().expect("constant protocol"),
        );
        let tls = self.tls_for(origin);
        let state = link.state.clone();
        let typing = scope.route.clone();
        link.scope = Some(scope);
        link.retry = Some(Instant::now() + Duration::from_secs(8));
        link.job = Some(tokio::spawn(async move {
            let mut config = tokio_tungstenite::tungstenite::protocol::WebSocketConfig::default();
            config.max_message_size = Some(MAX_FRAME);
            config.max_frame_size = Some(MAX_FRAME);
            let connect = connect_async_tls_with_config(
                request,
                Some(config),
                false,
                Some(Connector::Rustls(tls)),
            );
            let Ok(Ok((mut socket, response))) =
                tokio::time::timeout(Duration::from_secs(5), connect).await
            else {
                return;
            };
            if !response
                .headers()
                .get("sec-websocket-protocol")
                .is_some_and(|v| v == PROTOCOL)
            {
                return;
            }
            for serial in 1..u64::MAX {
                let sent = Instant::now();
                let Ok(pulse) = state
                    .lock()
                    .map(|mut s| s.pulse(serial, online, &typing, sent))
                else {
                    return;
                };
                let exchange = async {
                    socket
                        .send(SocketMessage::Binary(pulse.encode().into()))
                        .await
                        .ok()?;
                    let SocketMessage::Binary(bytes) = socket.next().await?.ok()? else {
                        return None;
                    };
                    Reply::decode(&bytes, serial)
                };
                let Ok(Some(reply)) = tokio::time::timeout(Duration::from_secs(2), exchange).await
                else {
                    return;
                };
                if let Ok(mut s) = state.lock() {
                    if let Some(rows) = reply.entries {
                        s.reply = Some((sent, rows));
                    }
                    s.ready = true;
                }
                tokio::time::sleep(Duration::from_millis(1000)).await;
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn leases_expire_and_are_never_refreshed_by_reads() {
        let mut s = State::default();
        let t = Instant::now();
        s.input(true, t);
        assert!(s.pulse(1, false, "r", t).route.is_empty());
        s.ready = true;
        s.input(true, t);
        assert_eq!(s.pulse(2, false, "r", t).remaining_ms, 6000);
        s.input(true, t + Duration::from_secs(2));
        assert_eq!(
            s.pulse(3, false, "r", t + Duration::from_secs(2))
                .remaining_ms,
            0
        );
        s.input(false, t + Duration::from_secs(2));
        assert!(
            s.pulse(4, false, "r", t + Duration::from_secs(2))
                .route
                .is_empty()
        );
        s.reply = Some((
            t,
            vec![
                Entry {
                    account: "peer".into(),
                    online_ms: 60000,
                    typing_ms: 6000,
                    route: "r".into()
                };
                2
            ],
        ));
        assert_eq!(s.view(true, "r", t).typing.len(), 1);
        assert!(s.view(true, "other", t).typing.is_empty());
        assert!(
            s.view(true, "r", t + Duration::from_secs(6))
                .typing
                .is_empty()
        );
        assert!(
            s.view(true, "r", t + Duration::from_secs(60))
                .available
                .is_empty()
        );
    }
}
