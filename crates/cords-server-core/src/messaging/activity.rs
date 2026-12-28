//! One bounded, volatile slot per live connection. No durable event pathway.
use super::*;
use cords_protocol::{
    activity::{Entry, LIMIT, PROTOCOL, Pulse, Reply},
    roles::Permission,
};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Hub {
    state: Mutex<StateMap>,
}
impl std::fmt::Debug for Hub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Hub [private]")
    }
}
#[derive(Default)]
struct StateMap {
    revision: u64,
    entries: BTreeMap<String, Lease>,
}
#[derive(Clone)]
struct Lease {
    member: Arc<Signed<Membership>>,
    headers: Arc<HeaderMap>,
    online: Option<Instant>,
    typing: Option<(String, Instant)>,
    last: Option<Instant>,
}
// Keep exact, authorized deadlines for this reader only. Changes to the
// service-wide revision must never become a wire-visible change flag.
#[derive(Default, PartialEq, Eq)]
struct Visible {
    online: BTreeMap<String, Instant>,
    typing: BTreeMap<(String, String), Instant>,
}
impl Visible {
    fn expire(&mut self, now: Instant) {
        self.online.retain(|_, end| remaining(Some(*end), now) > 0);
        self.typing.retain(|_, end| remaining(Some(*end), now) > 0);
    }
    fn rows(&self, now: Instant) -> Vec<Entry> {
        let mut online = self.online.clone();
        let mut rows = Vec::new();
        for ((account, route), end) in &self.typing {
            rows.push(Entry {
                account: account.clone(),
                online_ms: remaining(online.remove(account), now),
                route: route.clone(),
                typing_ms: remaining(Some(*end), now),
            });
        }
        for (account, end) in online {
            rows.push(Entry {
                account,
                online_ms: remaining(Some(end), now),
                ..Entry::default()
            });
        }
        rows
    }
}
struct Reader {
    revision: Option<u64>,
    auth_due: Instant,
    visible: Visible,
}

struct Connection {
    service: Service,
    key: String,
}
impl Drop for Connection {
    fn drop(&mut self) {
        if let Ok(mut hub) = self.service.0.activity.state.lock() {
            hub.entries.remove(&self.key);
            hub.revision = hub.revision.wrapping_add(1);
        }
    }
}

pub(super) async fn socket(
    State(s): State<Service>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Result<Response> {
    if headers
        .get("sec-websocket-protocol")
        .and_then(|v| v.to_str().ok())
        != Some(PROTOCOL)
    {
        return Err(bad());
    }
    let member = s.authenticate(&headers, "channel.read").await?;
    if !sqlx::query_scalar::<_, bool>("SELECT active FROM role_policy WHERE singleton")
        .fetch_one(s.0.store.pool())
        .await?
    {
        return Err(denied());
    }
    let mut auth = HeaderMap::new();
    auth.insert(
        "authorization",
        headers.get("authorization").ok_or_else(denied)?.clone(),
    );
    let lease = Lease {
        member: Arc::new(member),
        headers: Arc::new(auth),
        online: None,
        typing: None,
        last: None,
    };
    let key = id();
    {
        let mut hub = s.0.activity.state.lock().map_err(|_| denied())?;
        if hub.entries.len() >= LIMIT
            || hub
                .entries
                .values()
                .filter(|e| e.member.value.account_id == lease.member.value.account_id)
                .count()
                >= 8
        {
            return Err(ApiError(
                StatusCode::TOO_MANY_REQUESTS,
                "CORDS_ACTIVITY_BUSY",
            ));
        }
        hub.entries.insert(key.clone(), lease.clone());
    }
    let guard = Connection { service: s, key };
    Ok(upgrade
        .protocols([PROTOCOL])
        .max_message_size(256)
        .max_frame_size(256)
        .on_upgrade(move |socket| guard.run(socket, lease))
        .into_response())
}

fn remaining(end: Option<Instant>, now: Instant) -> u32 {
    end.and_then(|t| u32::try_from(t.saturating_duration_since(now).as_millis()).ok())
        .unwrap_or(0)
}

impl Connection {
    async fn run(self, mut socket: WebSocket, me: Lease) {
        let mut serial = 0;
        let mut reader = Reader {
            revision: None,
            auth_due: Instant::now(),
            visible: Visible::default(),
        };
        let mut last = None;
        let mut notices = self.service.0.notifications.subscribe();
        let mut sent = Instant::now();
        loop {
            let deadline = tokio::time::sleep(Duration::from_secs(4));
            tokio::pin!(deadline);
            let bytes = loop {
                tokio::select! {
                    ()=&mut deadline=>return,
                    event=notices.recv()=>if !matches!(event,Ok(Notice::Route(..))){return},
                    frame=socket.recv()=>match frame{
                        Some(Ok(WsMessage::Binary(bytes)))=>break bytes,
                        _=>return,
                    }
                }
            };
            let Some(p) = Pulse::decode(&bytes) else {
                return;
            };
            let now = Instant::now();
            serial += 1;
            if p.serial != serial
                || last.is_some_and(|t| now.duration_since(t) < Duration::from_millis(500))
            {
                return;
            }
            last = Some(now);
            let Ok(Ok(next)) = tokio::time::timeout(
                Duration::from_secs(2),
                self.exchange(&mut socket, &me, p, &mut reader, sent),
            )
            .await
            else {
                return;
            };
            reader.revision = Some(next);
            sent = now;
        }
    }

    async fn authorize(
        &self,
        tx: &mut Tx<'_>,
        lease: &Lease,
        route: Option<&str>,
        permission: Permission,
    ) -> Result<()> {
        let s = &self.service;
        s.authorize_session(tx, &lease.headers, &lease.member)
            .await?;
        s.require_current_policy(tx, &lease.member.value, Permission::ViewServer, None)
            .await?;
        if let Some(id) = route {
            s.require_current_policy(tx, &lease.member.value, Permission::ReadMessages, Some(id))
                .await?;
            if permission == Permission::SendMessages {
                s.require_current_policy(tx, &lease.member.value, permission, Some(id))
                    .await?;
            }
            let public:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM channels WHERE id=$1 AND NOT retired AND confidentiality_mode='public')").bind(id).fetch_one(&mut **tx).await?;
            if !public {
                return Err(denied());
            }
        }
        Ok(())
    }

    async fn exchange(
        &self,
        socket: &mut WebSocket,
        me: &Lease,
        p: Pulse,
        reader: &mut Reader,
        sent: Instant,
    ) -> Result<u64> {
        let now = Instant::now();
        let s = &self.service;
        let (renew, stop, changed) = {
            let hub = s.0.activity.state.lock().map_err(|_| denied())?;
            let e = hub.entries.get(&self.key).ok_or_else(denied)?;
            (
                p.available && remaining(e.online, now) <= 30000,
                (!p.available && e.online.is_some())
                    || e.typing.as_ref().is_some_and(|(id, _)| id != &p.route),
                reader.revision != Some(hub.revision),
            )
        };
        let start = p.remaining_ms > 0;
        if !renew && !stop && !start && !changed && now < reader.auth_due {
            send(
                socket,
                Reply {
                    serial: p.serial,
                    entries: None,
                },
            )
            .await?;
            return reader.revision.ok_or_else(bad);
        }
        let mut tx = s.0.store.pool().begin().await?;
        self.authorize(
            &mut tx,
            me,
            start.then_some(p.route.as_str()),
            Permission::SendMessages,
        )
        .await?;
        reader.auth_due = now + Duration::from_secs(15);
        let (revision, entries) = {
            let mut hub = s.0.activity.state.lock().map_err(|_| denied())?;
            let limited = hub.entries.values().any(|e| {
                e.member.value.device_id == me.member.value.device_id
                    && e.last
                        .is_some_and(|t| now.saturating_duration_since(t) < Duration::from_secs(3))
            });
            let slot = hub.entries.get_mut(&self.key).ok_or_else(denied)?;
            if !p.available {
                slot.online = None;
            } else if renew {
                slot.online = Some(sent + Duration::from_secs(60));
            }
            if slot
                .typing
                .as_ref()
                .is_some_and(|(route, _)| route != &p.route)
            {
                slot.typing = None;
            }
            if start && !limited {
                slot.last = Some(now);
                slot.typing = Some((p.route, sent + Duration::from_millis(p.remaining_ms.into())));
            }
            if renew || stop || (start && !limited) {
                hub.revision = hub.revision.wrapping_add(1);
            }
            (
                hub.revision,
                hub.entries
                    .values()
                    .filter(|e| e.member.value.account_id != me.member.value.account_id)
                    .cloned()
                    .collect::<Vec<_>>(),
            )
        };
        let mut visible = Visible::default();
        for entry in entries {
            let online = remaining(entry.online, now);
            let typing = remaining(entry.typing.as_ref().map(|t| t.1), now);
            if online == 0 && typing == 0 {
                continue;
            }
            match self
                .authorize(&mut tx, &entry, None, Permission::ViewServer)
                .await
            {
                Err(e) if e.0 == StatusCode::FORBIDDEN => continue,
                Err(e) => return Err(e),
                Ok(()) => (),
            }
            let account = &entry.member.value.account_id;
            if let Some(end) = entry.online
                && online > 0
            {
                let deadline = visible.online.entry(account.clone()).or_insert(end);
                *deadline = (*deadline).max(end);
            }
            if let Some((route, end)) = &entry.typing
                && typing > 0
            {
                let access = async {
                    self.authorize(&mut tx, &entry, Some(route), Permission::SendMessages)
                        .await?;
                    self.authorize(&mut tx, me, Some(route), Permission::ReadMessages)
                        .await
                }
                .await;
                match access {
                    Ok(()) => {
                        let deadline = visible
                            .typing
                            .entry((account.clone(), route.clone()))
                            .or_insert(*end);
                        *deadline = (*deadline).max(*end);
                    }
                    Err(e) if e.0 == StatusCode::FORBIDDEN => (),
                    Err(e) => return Err(e),
                }
            }
        }
        let now = Instant::now();
        visible.expire(now);
        reader.visible.expire(now);
        let changed = reader.revision.is_none() || reader.visible != visible;
        send(
            socket,
            Reply {
                serial: p.serial,
                entries: changed.then(|| visible.rows(now)),
            },
        )
        .await?;
        reader.visible = visible;
        tx.commit().await?;
        Ok(revision)
    }
}
async fn send(socket: &mut WebSocket, reply: Reply) -> Result<()> {
    socket
        .send(WsMessage::Binary(reply.encode().into()))
        .await
        .map_err(|_| denied())
}
