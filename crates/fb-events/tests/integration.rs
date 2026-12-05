//! Tests against a live PostgreSQL (port of `internal/events/bus_test.go`,
//! plus cross-replica delivery, specs 14.3.4).
//!
//! Run with `FORGEBOX_TEST_DATABASE_URL=postgres://... cargo test -p
//! fb-events --features integration`.
#![cfg(feature = "integration")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use fb_events::{Bus, DEFAULT_BUF_SIZE, Event, Subscription};
use fb_storage::PgStore;
use serde_json::json;
use tokio::time::timeout;
use uuid::Uuid;

async fn bus(buf: usize) -> Bus {
    let dsn = std::env::var("FORGEBOX_TEST_DATABASE_URL")
        .expect("FORGEBOX_TEST_DATABASE_URL must point at a PostgreSQL with pgvector");
    let pg = PgStore::connect(&dsn).await.expect("connect and migrate");
    Bus::start(&pg, buf).await.expect("start bus")
}

/// Tests share one database and channel, so each filters on its own audience.
fn audience() -> String {
    format!("u-{}", Uuid::new_v4())
}

async fn receive(sub: &mut Subscription) -> Event {
    timeout(Duration::from_secs(5), sub.recv())
        .await
        .expect("timed out waiting for event")
        .expect("bus closed")
}

#[tokio::test]
async fn publish_delivers_to_all_subscribers() {
    let b = bus(8).await;
    let mut a = b.subscribe();
    let mut c = b.subscribe();
    let user = audience();

    let ev = Event::new("task.updated", &user).with_payload(json!({"id": "t1"}));
    b.publish(&ev).await.unwrap();

    assert_eq!(receive(&mut a).await, ev);
    assert_eq!(receive(&mut c).await, ev);
}

#[tokio::test]
async fn dropped_subscription_stops_delivery_and_publish_still_works() {
    let b = bus(4).await;
    let gone = b.subscribe();
    let mut kept = b.subscribe();
    drop(gone);

    let ev = Event::new("x", audience());
    b.publish(&ev).await.unwrap();
    assert_eq!(receive(&mut kept).await, ev);
}

#[tokio::test]
async fn publish_does_not_block_when_subscriber_is_full() {
    let b = bus(1).await;
    let mut slow = b.subscribe();
    let mut probe = b.subscribe();
    let user = audience();

    b.publish(&Event::new("first", &user)).await.unwrap();
    b.publish(&Event::new("second", &user)).await.unwrap();

    // The probe has the same buffer of 1, so both subscribers saw "first" and
    // dropped "second"; publishing itself never waited.
    assert_eq!(receive(&mut slow).await.event_type, "first");
    assert_eq!(receive(&mut probe).await.event_type, "first");
    assert!(
        timeout(Duration::from_millis(300), slow.recv())
            .await
            .is_err(),
        "second event must have been dropped"
    );
}

#[tokio::test]
async fn zero_buffer_size_uses_the_default() {
    assert_eq!(bus(0).await.buf_size(), DEFAULT_BUF_SIZE);
}

#[tokio::test]
async fn concurrent_publish_reaches_every_subscriber_in_order() {
    let b = bus(64).await;
    let mut subs: Vec<_> = (0..4).map(|_| b.subscribe()).collect();
    let user = audience();

    let publisher = {
        let b = b.clone();
        let user = user.clone();
        tokio::spawn(async move {
            for i in 0..32 {
                b.publish(&Event::new("task.updated", &user).with_payload(json!(i)))
                    .await
                    .unwrap();
            }
        })
    };
    publisher.await.unwrap();

    for sub in &mut subs {
        for i in 0..32 {
            let ev = receive(sub).await;
            assert_eq!(ev.payload, Some(json!(i)));
        }
    }
}

/// 14.3.4: a second bus has its own pool and listener, like another replica.
#[tokio::test]
async fn event_crosses_replicas() {
    let a = bus(8).await;
    let b = bus(8).await;
    let mut on_b = b.subscribe();

    let ev = Event::new("notification", audience()).with_payload(json!({"n": 1}));
    a.publish(&ev).await.unwrap();

    assert_eq!(receive(&mut on_b).await, ev);
}
