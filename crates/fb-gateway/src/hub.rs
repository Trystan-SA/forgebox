//! Port of `internal/gateway/hub.go`: fans events from the bus out to the
//! WebSocket clients of the event's audience (specs 4.4.2).
//!
//! # Ownership
//!
//! A [`HubTask`] owns the event source, the command queue and the table of
//! connected clients; nothing is shared behind a lock. Connection handlers
//! talk to it through a cloneable [`Hub`] handle (a command channel) and own
//! the receiving end of their own client channel. The task never blocks on a
//! slow client: delivery uses `try_send`, and a client whose buffer is full
//! is evicted (its channel closes, which ends its connection).
//!
//! The table is local to the process (specs 14.2.4: connection state is the
//! one kind of state a process may hold); cross-replica delivery is the
//! event bus's job (specs 14.3.4).

use std::collections::HashMap;

use fb_events::Event;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::http::marshal_go_json;
use crate::ports::EventSource;

/// Per-client outbound buffer when the caller passes zero.
pub const DEFAULT_SEND_BUF: usize = 64;

/// A connected WebSocket as the hub sees it. The connection handler drains
/// [`HubClient::rx`]; `None` from it means the hub dropped the client
/// (unregistered, evicted or stopped).
#[derive(Debug)]
pub struct HubClient {
    /// Connection id.
    pub id: String,
    /// Audience key the client registered under.
    pub user_id: String,
    /// Encoded messages to write to the socket.
    pub rx: mpsc::Receiver<String>,
}

enum Command {
    Register {
        user_id: String,
        reply: oneshot::Sender<HubClient>,
    },
    Unregister {
        user_id: String,
        conn_id: String,
    },
    Count {
        user_id: String,
        reply: oneshot::Sender<usize>,
    },
}

/// Handle used by connection handlers.
#[derive(Debug, Clone)]
pub struct Hub {
    commands: mpsc::Sender<Command>,
}

/// The event-dispatch loop; see [`HubTask::run`].
pub struct HubTask {
    source: Box<dyn EventSource>,
    commands: mpsc::Receiver<Command>,
    send_buf: usize,
    clients: HashMap<String, HashMap<String, mpsc::Sender<String>>>,
}

impl Hub {
    /// Creates a hub fed by `source`. `send_buf` is the per-client buffer
    /// (zero means [`DEFAULT_SEND_BUF`]). Events published before the task
    /// runs wait in the source.
    pub fn new(source: Box<dyn EventSource>, send_buf: usize) -> (Self, HubTask) {
        let (commands, command_rx) = mpsc::channel(64);
        let task = HubTask {
            source,
            commands: command_rx,
            send_buf: if send_buf == 0 {
                DEFAULT_SEND_BUF
            } else {
                send_buf
            },
            clients: HashMap::new(),
        };
        (Self { commands }, task)
    }

    /// Registers a client for `user_id`. `None` when the hub has stopped.
    pub async fn register(&self, user_id: &str) -> Option<HubClient> {
        let (reply, answer) = oneshot::channel();
        self.commands
            .send(Command::Register {
                user_id: user_id.to_owned(),
                reply,
            })
            .await
            .ok()?;
        answer.await.ok()
    }

    /// Removes a client and closes its channel. Safe to call twice.
    pub async fn unregister(&self, client: &HubClient) {
        let _ = self
            .commands
            .send(Command::Unregister {
                user_id: client.user_id.clone(),
                conn_id: client.id.clone(),
            })
            .await;
    }

    /// Number of clients registered under `user_id`.
    pub async fn client_count(&self, user_id: &str) -> usize {
        let (reply, answer) = oneshot::channel();
        if self
            .commands
            .send(Command::Count {
                user_id: user_id.to_owned(),
                reply,
            })
            .await
            .is_err()
        {
            return 0;
        }
        answer.await.unwrap_or(0)
    }
}

impl HubTask {
    /// Dispatches events and serves commands until `cancel` fires or the
    /// event source ends, then closes every client.
    pub async fn run(mut self, cancel: CancellationToken) {
        loop {
            // Commands first: a client that registered before an event was
            // published must receive it, and one that unregistered must not.
            tokio::select! {
                biased;
                () = cancel.cancelled() => break,
                command = self.commands.recv() => match command {
                    Some(command) => self.handle(command),
                    None => break,
                },
                event = self.source.recv() => match event {
                    Some(event) => self.dispatch(&event),
                    None => break,
                },
            }
        }
        // Dropping the senders closes every client channel.
        self.clients.clear();
    }

    fn handle(&mut self, command: Command) {
        match command {
            Command::Register { user_id, reply } => {
                let (tx, rx) = mpsc::channel(self.send_buf);
                let id = uuid::Uuid::new_v4().to_string();
                self.clients
                    .entry(user_id.clone())
                    .or_default()
                    .insert(id.clone(), tx);
                // The handler may have gone away; then the client is
                // removed by the next failed delivery.
                let _ = reply.send(HubClient { id, user_id, rx });
            }
            Command::Unregister { user_id, conn_id } => self.remove(&user_id, &conn_id),
            Command::Count { user_id, reply } => {
                let _ = reply.send(self.clients.get(&user_id).map_or(0, HashMap::len));
            }
        }
    }

    fn remove(&mut self, user_id: &str, conn_id: &str) {
        if let Some(conns) = self.clients.get_mut(user_id) {
            conns.remove(conn_id);
            if conns.is_empty() {
                self.clients.remove(user_id);
            }
        }
    }

    /// Encodes `event` once and enqueues it for every client of its
    /// audience. Events without an audience are dropped; clients whose
    /// buffer is full are evicted.
    fn dispatch(&mut self, event: &Event) {
        if event.user_id.is_empty() {
            return;
        }
        let data = match marshal_go_json(event) {
            Ok(data) => String::from_utf8_lossy(&data).into_owned(),
            Err(err) => {
                tracing::error!(event_type = %event.event_type, error = %err, "hub: marshal event");
                return;
            }
        };
        let Some(conns) = self.clients.get(&event.user_id) else {
            return;
        };
        let mut gone = Vec::new();
        for (conn_id, tx) in conns {
            match tx.try_send(data.clone()) {
                Ok(()) => {}
                Err(mpsc::error::TrySendError::Full(_)) => {
                    tracing::warn!(user_id = %event.user_id, conn_id = %conn_id, "hub: slow client evicted");
                    gone.push(conn_id.clone());
                }
                Err(mpsc::error::TrySendError::Closed(_)) => gone.push(conn_id.clone()),
            }
        }
        for conn_id in gone {
            self.remove(&event.user_id, &conn_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::{Value, json};
    use tokio::time::timeout;

    use super::*;

    const WAIT: Duration = Duration::from_millis(500);

    struct Fixture {
        hub: Hub,
        bus: mpsc::Sender<Event>,
        cancel: CancellationToken,
    }

    fn start(bus_buf: usize, client_buf: usize) -> Fixture {
        let (bus, rx) = mpsc::channel(bus_buf);
        let (hub, task) = Hub::new(Box::new(rx), client_buf);
        let cancel = CancellationToken::new();
        tokio::spawn(task.run(cancel.clone()));
        Fixture { hub, bus, cancel }
    }

    async fn read_envelope(client: &mut HubClient) -> Value {
        let raw = timeout(WAIT, client.rx.recv())
            .await
            .expect("timed out waiting for outbound message")
            .expect("client channel closed");
        serde_json::from_str(&raw).unwrap()
    }

    #[tokio::test]
    async fn dispatches_to_all_clients_for_user() {
        let f = start(8, 4);
        let mut a = f.hub.register("u1").await.unwrap();
        let mut b = f.hub.register("u1").await.unwrap();
        let mut other = f.hub.register("u2").await.unwrap();

        f.bus
            .send(Event::new("task.updated", "u1").with_payload(json!({"id": "t1"})))
            .await
            .unwrap();

        assert_eq!(read_envelope(&mut a).await["type"], "task.updated");
        let got = read_envelope(&mut b).await;
        assert_eq!(got["type"], "task.updated");
        assert_eq!(got["payload"], json!({"id": "t1"}));
        assert!(
            timeout(Duration::from_millis(50), other.rx.recv())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn wire_format_omits_audience_and_empty_payload() {
        let f = start(8, 4);
        let mut c = f.hub.register("u1").await.unwrap();
        f.bus.send(Event::new("auth_ok", "u1")).await.unwrap();
        let raw = timeout(WAIT, c.rx.recv()).await.unwrap().unwrap();
        assert_eq!(raw, r#"{"type":"auth_ok"}"#);
    }

    #[tokio::test]
    async fn drops_events_with_empty_user_id() {
        let f = start(4, 4);
        let mut c = f.hub.register("u1").await.unwrap();
        f.bus.send(Event::new("task.updated", "")).await.unwrap();
        assert!(
            timeout(Duration::from_millis(50), c.rx.recv())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn unregister_removes_and_closes_client() {
        let f = start(4, 4);
        let mut c = f.hub.register("u1").await.unwrap();
        f.hub.unregister(&c).await;
        f.hub.unregister(&c).await; // idempotent
        f.bus.send(Event::new("task.updated", "u1")).await.unwrap();

        assert_eq!(timeout(WAIT, c.rx.recv()).await.unwrap(), None);
        assert_eq!(f.hub.client_count("u1").await, 0);
    }

    #[tokio::test]
    async fn evicts_slow_client() {
        let f = start(8, 1);
        let mut c = f.hub.register("u1").await.unwrap();

        f.bus.send(Event::new("first", "u1")).await.unwrap();
        f.bus.send(Event::new("second", "u1")).await.unwrap();

        // The first event is delivered; the second finds the buffer full
        // and evicts the client.
        let mut evicted = false;
        for _ in 0..50 {
            if f.hub.client_count("u1").await == 0 {
                evicted = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(evicted, "expected slow client to be evicted");
        assert_eq!(read_envelope(&mut c).await["type"], "first");
        assert_eq!(timeout(WAIT, c.rx.recv()).await.unwrap(), None);
    }

    #[tokio::test]
    async fn stop_closes_all_clients() {
        let f = start(4, 4);
        let mut c = f.hub.register("u1").await.unwrap();
        f.cancel.cancel();
        assert_eq!(timeout(WAIT, c.rx.recv()).await.unwrap(), None);
        assert!(f.hub.register("u1").await.is_none());
    }
}
