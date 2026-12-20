use anyhow::Result;
use cords_client_core::client::{Client, Notification};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    time::{Duration, Instant},
};
use tokio::{sync::mpsc, task::JoinHandle};

const FALLBACK: Duration = Duration::from_secs(15);
const RECONCILIATION: Duration = Duration::from_secs(60);

#[derive(Clone, Copy)]
enum Change {
    Connected,
    Activity,
    Disconnected,
}

pub(super) struct Event {
    server: String,
    generation: u64,
    change: Change,
}

struct Subscription {
    generation: u64,
    task: Option<JoinHandle<()>>,
    healthy: bool,
    retry_at: Instant,
    retry_delay: Duration,
    sync_at: Instant,
}

impl Subscription {
    fn new(now: Instant) -> Self {
        Self {
            generation: 0,
            task: None,
            healthy: false,
            retry_at: now,
            retry_delay: Duration::from_secs(3),
            sync_at: now,
        }
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if let Some(task) = &self.task {
            task.abort();
        }
    }
}

pub(super) struct Live {
    subscriptions: BTreeMap<String, Subscription>,
    generation: u64,
    events: mpsc::Sender<Event>,
    diagnostics: bool,
}

impl Live {
    pub(super) fn new(events: mpsc::Sender<Event>) -> Self {
        Self {
            subscriptions: BTreeMap::new(),
            generation: 0,
            events,
            diagnostics: std::env::var_os("CORDS_LIVE_DIAGNOSTICS").as_deref()
                == Some(std::ffi::OsStr::new("1")),
        }
    }

    pub(super) fn clear(&mut self) {
        self.subscriptions.clear();
    }

    pub(super) fn update(&mut self, client: &Client) -> Result<()> {
        let eligible: BTreeSet<_> = client
            .servers()
            .into_iter()
            .filter(|server| {
                !server.archived && server.admission_state == "active" && !client.is_burned()
            })
            .map(|server| server.server_id)
            .collect();
        self.subscriptions.retain(|id, _| eligible.contains(id));
        let now = Instant::now();
        for server in eligible {
            let subscription = self
                .subscriptions
                .entry(server.clone())
                .or_insert_with(|| Subscription::new(now));
            if subscription.task.is_some() || now < subscription.retry_at {
                continue;
            }
            let Some(connection) = client.notification_connection(&server)? else {
                continue;
            };
            self.generation += 1;
            let generation = self.generation;
            subscription.generation = generation;
            let events = self.events.clone();
            subscription.task = Some(tokio::spawn(async move {
                let notify = |change| {
                    events.send(Event {
                        server: server.clone(),
                        generation,
                        change,
                    })
                };
                if let Ok(Ok((_socket, mut incoming))) =
                    tokio::time::timeout(Duration::from_secs(10), connection).await
                {
                    if notify(Change::Connected).await.is_err() {
                        return;
                    }
                    while let Some(Notification::Advanced) = incoming.recv().await {
                        if notify(Change::Activity).await.is_err() {
                            return;
                        }
                    }
                }
                let _ = notify(Change::Disconnected).await;
            }));
        }
        Ok(())
    }

    pub(super) fn receive(&mut self, event: Event) -> Option<String> {
        let subscription = self.subscriptions.get_mut(&event.server)?;
        if subscription.generation != event.generation {
            return None;
        }
        match event.change {
            Change::Connected => {
                subscription.healthy = true;
                subscription.retry_delay = Duration::from_secs(3);
            }
            Change::Activity => {}
            Change::Disconnected => {
                subscription.healthy = false;
                subscription.task = None;
                subscription.retry_at = Instant::now() + subscription.retry_delay;
                subscription.retry_delay =
                    (subscription.retry_delay * 2).min(Duration::from_secs(30));
            }
        }
        if self.diagnostics {
            let action = match event.change {
                Change::Connected => "upgraded",
                Change::Activity => "activity",
                Change::Disconnected => "disconnected",
            };
            write_diagnostic(io::stderr().lock(), action, &event.server);
        }
        Some(event.server)
    }

    pub(super) fn sync_due(&self, server: &str) -> bool {
        self.subscriptions
            .get(server)
            .is_none_or(|subscription| Instant::now() >= subscription.sync_at)
    }

    pub(super) fn synced(&mut self, server: &str) {
        if let Some(subscription) = self.subscriptions.get_mut(server) {
            let interval = if subscription.healthy {
                RECONCILIATION
            } else {
                FALLBACK
            };
            subscription.sync_at = Instant::now() + interval;
        }
    }
}

fn write_diagnostic(mut output: impl io::Write, action: &str, server: &str) {
    // A GUI process may outlive the launcher that supplied stderr.
    let _ = writeln!(output, "Cords WSS {action} server={server}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostics_tolerate_a_closed_launcher_pipe() {
        struct ClosedPipe;
        impl io::Write for ClosedPipe {
            fn write(&mut self, _: &[u8]) -> io::Result<usize> {
                Err(io::ErrorKind::BrokenPipe.into())
            }

            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }

        write_diagnostic(ClosedPipe, "activity", "fixture");
        let mut output = Vec::new();
        write_diagnostic(&mut output, "activity", "fixture");
        assert_eq!(output, b"Cords WSS activity server=fixture\n");
    }

    #[tokio::test]
    async fn account_close_aborts_each_server_and_ignores_queued_events() {
        let mut live = Live::new(mpsc::channel(1).0);
        let mut task_stops = Vec::new();
        for (server, generation) in [("first", 1), ("second", 2)] {
            let mut subscription = Subscription::new(Instant::now());
            subscription.generation = generation;
            let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
            subscription.task = Some(tokio::spawn(async move {
                let _stop = stop;
                std::future::pending::<()>().await;
            }));
            task_stops.push(stopped);
            live.subscriptions.insert(server.into(), subscription);
        }
        assert_eq!(
            live.receive(Event {
                server: "second".into(),
                generation: 2,
                change: Change::Connected,
            })
            .as_deref(),
            Some("second")
        );
        live.synced("second");
        assert!(live.sync_due("first"));
        assert!(!live.sync_due("second"));
        live.clear();
        for stopped in task_stops {
            assert!(
                tokio::time::timeout(Duration::from_secs(1), stopped)
                    .await
                    .unwrap()
                    .is_err()
            );
        }
        let mut replacement = Subscription::new(Instant::now());
        replacement.generation = 3;
        live.subscriptions.insert("second".into(), replacement);
        assert!(
            live.receive(Event {
                server: "second".into(),
                generation: 2,
                change: Change::Activity,
            })
            .is_none()
        );
        assert!(
            live.receive(Event {
                server: "second".into(),
                generation: 3,
                change: Change::Activity,
            })
            .is_some()
        );
    }

    #[test]
    fn reconnect_requests_reconciliation_with_bounded_retry() {
        let mut live = Live::new(mpsc::channel(1).0);
        live.subscriptions
            .insert("server".into(), Subscription::new(Instant::now()));
        let event = |change| Event {
            server: "server".into(),
            generation: 0,
            change,
        };
        for _ in 0..8 {
            assert!(live.receive(event(Change::Disconnected)).is_some());
        }
        assert_eq!(
            live.subscriptions["server"].retry_delay,
            Duration::from_secs(30)
        );
        live.synced("server");
        assert!(!live.sync_due("server"));
        assert!(live.receive(event(Change::Connected)).is_some());
        assert!(live.subscriptions["server"].healthy);
        assert_eq!(
            live.subscriptions["server"].retry_delay,
            Duration::from_secs(3)
        );
    }
}
