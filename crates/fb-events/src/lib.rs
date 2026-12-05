//! Typed event bus on PostgreSQL `LISTEN`/`NOTIFY`: the Rust port of
//! `internal/events` (specs 7.4.3.2, 4.4.1).
//!
//! The Go bus fanned out inside one process (specs 4.4.3). Here
//! [`Bus::publish`] issues `pg_notify` and every [`Bus`] of every replica,
//! the publisher's own included, receives the event from PostgreSQL and fans
//! it out to its local subscribers. So an event produced on one replica
//! reaches WebSocket clients connected to any other (specs 14.3.4, 14.3.7),
//! with no broker beyond the required database.
//!
//! # Ownership
//!
//! Each [`Bus`] runs one background task that owns the dedicated `LISTEN`
//! connection and the list of local subscriber channels. [`Bus::subscribe`]
//! hands it a channel over a command queue; nothing is shared behind a lock.
//! The task ends when the last clone of the [`Bus`] is dropped.
//!
//! # Delivery guarantees
//!
//! Notifications, not a log: delivery is at most once, in order per
//! publisher.
//! - A subscriber whose channel is full misses the event (as in Go);
//!   delivery never blocks.
//! - Events published while a replica's listener connection is down are lost
//!   for that replica; the listener reconnects by itself.
//! - A payload is limited by PostgreSQL to 8000 bytes; larger events are
//!   refused with [`Error::PayloadTooLarge`] rather than truncated.
//! - Events are not durable. State that must survive is written to the step
//!   journal (specs 15.0.0), which clients re-read after a reconnect.

use std::time::Duration;

use fb_storage::PgStore;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgPool;
use sqlx::postgres::PgListener;
use tokio::sync::mpsc;

/// The PostgreSQL channel carrying every event.
pub const CHANNEL: &str = "fb_events";

/// Subscriber buffer used when the caller asks for a non-positive size.
pub const DEFAULT_BUF_SIZE: usize = 256;

/// Largest serialised event accepted. PostgreSQL refuses notifications of
/// 8000 bytes or more; the margin leaves room for the encoding.
pub const MAX_EVENT_BYTES: usize = 7_900;

/// Pause before the listener retries after a connection error.
const RETRY_DELAY: Duration = Duration::from_secs(1);

/// Result alias of this crate.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Event bus failures.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The `LISTEN` connection could not be set up.
    #[error("events: listen on {CHANNEL}: {0}")]
    Listen(#[source] sqlx::Error),

    /// `pg_notify` failed.
    #[error("events: publish: {0}")]
    Publish(#[source] sqlx::Error),

    /// The event does not fit in one notification.
    #[error("events: event is {size} bytes, limit is {MAX_EVENT_BYTES}")]
    PayloadTooLarge {
        /// Serialised size of the event.
        size: usize,
    },

    /// The event could not be serialised.
    #[error("events: encode event: {0}")]
    Encode(#[source] serde_json::Error),
}

/// The unit of delivery on the bus.
///
/// Serialised for clients (`Serialize`) it is `{"type", "payload"}`;
/// `user_id` is the audience and is never sent to clients, like the Go
/// `json:"-"` field. Inside the bus the full event travels in a private
/// envelope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// Routing key such as `task.updated` or `notification`.
    #[serde(rename = "type")]
    pub event_type: String,
    /// The audience: only connections registered under this id receive the
    /// event.
    #[serde(skip_serializing, default)]
    pub user_id: String,
    /// Type-specific body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<Value>,
}

impl Event {
    /// An event of `event_type` for `user_id` with no payload.
    pub fn new(event_type: impl Into<String>, user_id: impl Into<String>) -> Self {
        Self {
            event_type: event_type.into(),
            user_id: user_id.into(),
            payload: None,
        }
    }

    /// Sets the payload.
    #[must_use]
    pub fn with_payload(mut self, payload: Value) -> Self {
        self.payload = Some(payload);
        self
    }
}

/// What actually crosses PostgreSQL: the event including its audience.
#[derive(Serialize, Deserialize)]
struct Wire {
    #[serde(rename = "type")]
    event_type: String,
    user_id: String,
    #[serde(default)]
    payload: Option<Value>,
}

impl Wire {
    fn encode(event: &Event) -> Result<String> {
        let wire = Self {
            event_type: event.event_type.clone(),
            user_id: event.user_id.clone(),
            payload: event.payload.clone(),
        };
        let text = serde_json::to_string(&wire).map_err(Error::Encode)?;
        if text.len() > MAX_EVENT_BYTES {
            return Err(Error::PayloadTooLarge { size: text.len() });
        }
        Ok(text)
    }

    fn decode(text: &str) -> Result<Event, serde_json::Error> {
        let wire: Self = serde_json::from_str(text)?;
        Ok(Event {
            event_type: wire.event_type,
            user_id: wire.user_id,
            payload: wire.payload,
        })
    }
}

/// Receiving end of a subscription. Dropping it unsubscribes.
#[derive(Debug)]
pub struct Subscription {
    rx: mpsc::Receiver<Event>,
}

impl Subscription {
    /// Waits for the next event. `None` once the bus has shut down.
    pub async fn recv(&mut self) -> Option<Event> {
        self.rx.recv().await
    }

    /// Returns a buffered event without waiting.
    pub fn try_recv(&mut self) -> Result<Event, mpsc::error::TryRecvError> {
        self.rx.try_recv()
    }
}

enum Command {
    Subscribe(mpsc::Sender<Event>),
}

/// Fan-out event bus over PostgreSQL. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Bus {
    pool: PgPool,
    commands: mpsc::UnboundedSender<Command>,
    buf_size: usize,
}

impl Bus {
    /// Starts listening on [`CHANNEL`] and returns the bus. Each subscriber
    /// gets a channel buffered to `buf_size` events; zero means
    /// [`DEFAULT_BUF_SIZE`].
    pub async fn start(store: &PgStore, buf_size: usize) -> Result<Self> {
        let pool = store.pool().clone();
        let mut listener = PgListener::connect_with(&pool)
            .await
            .map_err(Error::Listen)?;
        listener.listen(CHANNEL).await.map_err(Error::Listen)?;
        let (commands, command_rx) = mpsc::unbounded_channel();
        tokio::spawn(run(listener, command_rx));
        Ok(Self {
            pool,
            commands,
            buf_size: effective_buf_size(buf_size),
        })
    }

    /// Returns a subscription that receives every event published, on any
    /// replica, after the call. Drop it to unsubscribe.
    pub fn subscribe(&self) -> Subscription {
        let (tx, rx) = mpsc::channel(self.buf_size);
        // If the listener task is gone the sender is dropped with the failed
        // command and the subscription reads as closed.
        if self.commands.send(Command::Subscribe(tx)).is_err() {
            tracing::warn!("event bus listener is not running; subscription is closed");
        }
        Subscription { rx }
    }

    /// Publishes `event` to every replica. Returns once PostgreSQL has
    /// accepted the notification; delivery to subscribers is asynchronous.
    pub async fn publish(&self, event: &Event) -> Result<()> {
        let text = Wire::encode(event)?;
        sqlx::query("SELECT pg_notify($1, $2)")
            .bind(CHANNEL)
            .bind(text)
            .execute(&self.pool)
            .await
            .map_err(Error::Publish)?;
        Ok(())
    }

    /// Buffer size of each subscriber channel.
    pub fn buf_size(&self) -> usize {
        self.buf_size
    }
}

fn effective_buf_size(requested: usize) -> usize {
    if requested == 0 {
        DEFAULT_BUF_SIZE
    } else {
        requested
    }
}

/// The listener task: sole owner of the `LISTEN` connection and of the
/// subscriber list.
async fn run(mut listener: PgListener, mut commands: mpsc::UnboundedReceiver<Command>) {
    let mut fanout = Fanout::default();
    loop {
        tokio::select! {
            biased;
            command = commands.recv() => match command {
                Some(Command::Subscribe(tx)) => fanout.add(tx),
                None => break,
            },
            notification = listener.recv() => match notification {
                Ok(n) => match Wire::decode(n.payload()) {
                    Ok(event) => fanout.deliver(&event),
                    Err(err) => tracing::warn!(error = %err, "dropping malformed event"),
                },
                Err(err) => {
                    // recv reconnects and re-listens on the next call.
                    tracing::error!(error = %err, "event listener connection error");
                    tokio::time::sleep(RETRY_DELAY).await;
                }
            },
        }
    }
    tracing::debug!("event bus listener stopped");
}

/// Local subscriber channels. Pure logic, no I/O.
#[derive(Default)]
struct Fanout {
    subscribers: Vec<mpsc::Sender<Event>>,
}

impl Fanout {
    fn add(&mut self, tx: mpsc::Sender<Event>) {
        self.subscribers.push(tx);
    }

    /// Non-blocking delivery: a full channel misses the event, a closed one
    /// (its [`Subscription`] was dropped) is removed.
    fn deliver(&mut self, event: &Event) {
        self.subscribers.retain(|tx| match tx.try_send(event.clone()) {
            Ok(()) => true,
            Err(mpsc::error::TrySendError::Full(_)) => {
                tracing::warn!(event_type = %event.event_type, "subscriber full, event dropped");
                true
            }
            Err(mpsc::error::TrySendError::Closed(_)) => false,
        });
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn sample() -> Event {
        Event::new("task.updated", "u1").with_payload(json!({"id": "t1"}))
    }

    #[test]
    fn fanout_delivers_to_all_subscribers() {
        let mut fanout = Fanout::default();
        let (a_tx, mut a) = mpsc::channel(8);
        let (c_tx, mut c) = mpsc::channel(8);
        fanout.add(a_tx);
        fanout.add(c_tx);

        fanout.deliver(&sample());

        assert_eq!(a.try_recv().unwrap(), sample());
        assert_eq!(c.try_recv().unwrap(), sample());
    }

    #[test]
    fn fanout_removes_closed_subscribers_and_survives_publish() {
        let mut fanout = Fanout::default();
        let (tx, mut rx) = mpsc::channel(4);
        fanout.add(tx);
        rx.close();
        assert!(rx.try_recv().is_err());

        fanout.deliver(&Event::new("x", ""));

        assert!(fanout.subscribers.is_empty());
    }

    #[test]
    fn fanout_does_not_block_when_subscriber_is_full() {
        let mut fanout = Fanout::default();
        let (tx, mut rx) = mpsc::channel(1);
        fanout.add(tx);

        fanout.deliver(&Event::new("first", ""));
        fanout.deliver(&Event::new("second", ""));

        assert_eq!(rx.try_recv().unwrap().event_type, "first");
        assert!(rx.try_recv().is_err(), "second event must be dropped");
        assert_eq!(fanout.subscribers.len(), 1, "full subscriber is kept");
    }

    #[test]
    fn full_subscriber_does_not_stop_others() {
        let mut fanout = Fanout::default();
        let (slow_tx, _slow) = mpsc::channel(1);
        let (fast_tx, fast) = mpsc::channel(8);
        fanout.add(slow_tx);
        fanout.add(fast_tx);

        for _ in 0..3 {
            fanout.deliver(&sample());
        }

        assert_eq!(fast.len(), 3);
    }

    #[test]
    fn non_positive_buffer_size_defaults() {
        assert_eq!(effective_buf_size(0), 256);
        assert_eq!(effective_buf_size(8), 8);
    }

    #[test]
    fn wire_round_trip_keeps_the_audience() {
        let text = Wire::encode(&sample()).unwrap();
        assert_eq!(Wire::decode(&text).unwrap(), sample());
    }

    #[test]
    fn client_json_omits_the_audience_and_empty_payload() {
        let with = serde_json::to_value(sample()).unwrap();
        assert_eq!(
            with,
            json!({"type": "task.updated", "payload": {"id": "t1"}})
        );
        let without = serde_json::to_value(Event::new("ping", "u1")).unwrap();
        assert_eq!(without, json!({"type": "ping"}));
    }

    #[test]
    fn oversized_event_is_refused() {
        let big = Event::new("t", "u").with_payload(json!("x".repeat(MAX_EVENT_BYTES)));
        assert!(matches!(
            Wire::encode(&big),
            Err(Error::PayloadTooLarge { .. })
        ));
    }

    #[tokio::test]
    async fn publish_refuses_oversized_event_before_any_query() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://u:p@127.0.0.1:1/db")
            .unwrap();
        let (commands, _rx) = mpsc::unbounded_channel();
        let bus = Bus {
            pool,
            commands,
            buf_size: 1,
        };
        let big = Event::new("t", "u").with_payload(json!("x".repeat(MAX_EVENT_BYTES)));
        assert!(matches!(
            bus.publish(&big).await,
            Err(Error::PayloadTooLarge { .. })
        ));
    }

    #[tokio::test]
    async fn subscription_is_closed_when_the_listener_is_gone() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://u:p@127.0.0.1:1/db")
            .unwrap();
        let (commands, rx) = mpsc::unbounded_channel();
        drop(rx);
        let bus = Bus {
            pool,
            commands,
            buf_size: 1,
        };
        assert!(bus.subscribe().recv().await.is_none());
    }
}
