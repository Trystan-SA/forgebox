use std::time::Duration;

use fb_storage::PgStore;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgPool;
use sqlx::postgres::PgListener;
use tokio::sync::mpsc;

pub const CHANNEL: &str = "fb_events";

pub const DEFAULT_BUF_SIZE: usize = 256;

pub const MAX_EVENT_BYTES: usize = 7_900;

const RETRY_DELAY: Duration = Duration::from_secs(1);

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("events: listen on {CHANNEL}: {0}")]
    Listen(#[source] sqlx::Error),

    #[error("events: publish: {0}")]
    Publish(#[source] sqlx::Error),

    #[error("events: event is {size} bytes, limit is {MAX_EVENT_BYTES}")]
    PayloadTooLarge { size: usize },

    #[error("events: encode event: {0}")]
    Encode(#[source] serde_json::Error),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    #[serde(rename = "type")]
    pub event_type: String,
    #[serde(skip_serializing, default)]
    pub user_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<Value>,
}

impl Event {
    pub fn new(event_type: impl Into<String>, user_id: impl Into<String>) -> Self {
        Self {
            event_type: event_type.into(),
            user_id: user_id.into(),
            payload: None,
        }
    }

    #[must_use]
    pub fn with_payload(mut self, payload: Value) -> Self {
        self.payload = Some(payload);
        self
    }
}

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

#[derive(Debug)]
pub struct Subscription {
    rx: mpsc::Receiver<Event>,
}

impl Subscription {
    pub async fn recv(&mut self) -> Option<Event> {
        self.rx.recv().await
    }

    pub fn try_recv(&mut self) -> Result<Event, mpsc::error::TryRecvError> {
        self.rx.try_recv()
    }
}

enum Command {
    Subscribe(mpsc::Sender<Event>),
}

#[derive(Debug, Clone)]
pub struct Bus {
    pool: PgPool,
    commands: mpsc::UnboundedSender<Command>,
    buf_size: usize,
}

impl Bus {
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

    pub fn subscribe(&self) -> Subscription {
        let (tx, rx) = mpsc::channel(self.buf_size);
        if self.commands.send(Command::Subscribe(tx)).is_err() {
            tracing::warn!("event bus listener is not running; subscription is closed");
        }
        Subscription { rx }
    }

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
                    tracing::error!(error = %err, "event listener connection error");
                    tokio::time::sleep(RETRY_DELAY).await;
                }
            },
        }
    }
    tracing::debug!("event bus listener stopped");
}

#[derive(Default)]
struct Fanout {
    subscribers: Vec<mpsc::Sender<Event>>,
}

impl Fanout {
    fn add(&mut self, tx: mpsc::Sender<Event>) {
        self.subscribers.push(tx);
    }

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
