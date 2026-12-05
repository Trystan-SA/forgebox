//! Human decisions on destructive tool calls (specs 5.4.0, 14.3.5).
//!
//! The Go registry kept channels in a map, so the answer had to reach the
//! process that was waiting. Here a pending decision is a row in PostgreSQL:
//! any gateway replica can answer it ([`Approvals::resolve`]) and the waiting
//! worker sees the answer by polling the row ([`Approvals::await_decision`]).
//! The first answer wins. Timeout, and dropping the waiting future, deny.
//!
//! # Ownership
//!
//! `Approvals` holds no state besides the store handle and is cheap to clone.
//! The only task it ever spawns is the best-effort cancellation of a pending
//! row when a waiting future is dropped; it owns a store handle and ends after
//! one query.

use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use fb_storage::{ApprovalStatus, ApprovalStore, NewApproval};

use crate::error::{Error, Result};

/// How long a worker waits for a person (specs 5.4.0).
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);

/// How often the waiting worker re-reads the pending decision.
pub const DEFAULT_POLL_INTERVAL: Duration = Duration::from_millis(250);

/// Random bytes in an approval id (before base64), as in Go.
const ID_BYTES: usize = 12;

/// The answer to a human decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// A person approved.
    Approved {
        /// Who answered.
        by: String,
    },
    /// A person denied.
    Denied {
        /// Who answered.
        by: String,
    },
    /// Nobody answered in time (or the decision was withdrawn): a denial.
    TimedOut,
}

impl Decision {
    /// True only for an approval.
    #[must_use]
    pub fn is_approved(&self) -> bool {
        matches!(self, Self::Approved { .. })
    }

    /// Who answered, if somebody did.
    #[must_use]
    pub fn decided_by(&self) -> Option<&str> {
        match self {
            Self::Approved { by } | Self::Denied { by } => Some(by),
            Self::TimedOut => None,
        }
    }
}

/// Registry of pending human decisions, backed by an [`ApprovalStore`].
#[derive(Clone)]
pub struct Approvals {
    store: Arc<dyn ApprovalStore>,
    poll_interval: Duration,
}

impl std::fmt::Debug for Approvals {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Approvals")
            .field("poll_interval", &self.poll_interval)
            .finish_non_exhaustive()
    }
}

/// Cancels the pending row if the waiting future is dropped before it
/// decided (the Go `defer Cancel` / context cancellation).
struct CancelOnDrop {
    store: Arc<dyn ApprovalStore>,
    id: String,
    armed: bool,
}

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let store = Arc::clone(&self.store);
        let id = std::mem::take(&mut self.id);
        runtime.spawn(async move {
            if let Err(err) = store.cancel_approval(&id).await {
                tracing::warn!(approval_id = %id, error = %err, "cancel of dropped approval failed");
            }
        });
    }
}

impl Approvals {
    /// Approvals on `store`, polling every [`DEFAULT_POLL_INTERVAL`].
    pub fn new(store: Arc<dyn ApprovalStore>) -> Self {
        Self::with_poll_interval(store, DEFAULT_POLL_INTERVAL)
    }

    /// Approvals polling every `poll_interval`.
    pub fn with_poll_interval(store: Arc<dyn ApprovalStore>, poll_interval: Duration) -> Self {
        Self {
            store,
            poll_interval,
        }
    }

    /// Stores a new pending decision about `tool_call_id` of `task_id` and
    /// returns its unguessable id. Pair it with [`Approvals::await_decision`].
    pub async fn register(&self, task_id: &str, tool_call_id: &str, tool: &str) -> Result<String> {
        let mut raw = [0_u8; ID_BYTES];
        getrandom::fill(&mut raw)?;
        let id = URL_SAFE_NO_PAD.encode(raw);
        self.store
            .create_approval(&NewApproval {
                id: id.clone(),
                task_id: task_id.to_owned(),
                tool_call_id: tool_call_id.to_owned(),
                tool: tool.to_owned(),
            })
            .await
            .map_err(Error::store("register approval"))?;
        Ok(id)
    }

    /// Delivers a person's decision. `false` when the id is unknown or was
    /// already settled (a late answer after a timeout is dropped silently).
    pub async fn resolve(&self, id: &str, approved: bool, resolved_by: &str) -> Result<bool> {
        self.store
            .resolve_approval(id, approved, resolved_by)
            .await
            .map_err(Error::store("resolve approval"))
    }

    /// Withdraws a pending decision. Idempotent.
    pub async fn cancel(&self, id: &str) -> Result<()> {
        self.store
            .cancel_approval(id)
            .await
            .map(drop)
            .map_err(Error::store("cancel approval"))
    }

    /// Waits until a person decides or `timeout` elapses. A timeout cancels
    /// the pending decision and denies; so does dropping the returned future.
    pub async fn await_decision(&self, id: &str, timeout: Duration) -> Result<Decision> {
        let mut guard = CancelOnDrop {
            store: Arc::clone(&self.store),
            id: id.to_owned(),
            armed: true,
        };
        let waited = tokio::time::timeout(timeout, self.poll(id)).await;
        guard.armed = false;
        match waited {
            Ok(decision) => decision,
            Err(_elapsed) => {
                self.cancel(id).await?;
                Ok(Decision::TimedOut)
            }
        }
    }

    async fn poll(&self, id: &str) -> Result<Decision> {
        loop {
            let record = self
                .store
                .get_approval(id)
                .await
                .map_err(Error::store("read approval"))?;
            if let Some(record) = record {
                let by = record.resolved_by.unwrap_or_default();
                match record.status {
                    ApprovalStatus::Approved => return Ok(Decision::Approved { by }),
                    ApprovalStatus::Denied => return Ok(Decision::Denied { by }),
                    ApprovalStatus::Canceled => return Ok(Decision::TimedOut),
                    ApprovalStatus::Pending => {}
                }
            }
            tokio::time::sleep(self.poll_interval).await;
        }
    }
}

#[cfg(test)]
pub(crate) mod testing {
    //! An in-memory [`ApprovalStore`] with the semantics of the PostgreSQL
    //! one, for tests.

    use std::collections::HashMap;
    use std::sync::Mutex;

    use async_trait::async_trait;
    use fb_storage::{ApprovalRecord, ApprovalStatus, ApprovalStore, NewApproval};

    #[derive(Default)]
    pub(crate) struct MemApprovals {
        rows: Mutex<HashMap<String, ApprovalRecord>>,
        order: Mutex<Vec<NewApproval>>,
    }

    impl MemApprovals {
        pub(crate) fn created(&self) -> Vec<NewApproval> {
            self.order.lock().unwrap().clone()
        }

        pub(crate) fn status(&self, id: &str) -> Option<ApprovalStatus> {
            self.rows.lock().unwrap().get(id).map(|r| r.status)
        }
    }

    #[async_trait]
    impl ApprovalStore for MemApprovals {
        async fn create_approval(&self, approval: &NewApproval) -> fb_storage::Result<()> {
            self.order.lock().unwrap().push(approval.clone());
            self.rows.lock().unwrap().insert(
                approval.id.clone(),
                ApprovalRecord {
                    status: ApprovalStatus::Pending,
                    resolved_by: None,
                },
            );
            Ok(())
        }

        async fn resolve_approval(
            &self,
            id: &str,
            approved: bool,
            resolved_by: &str,
        ) -> fb_storage::Result<bool> {
            let mut rows = self.rows.lock().unwrap();
            match rows.get_mut(id) {
                Some(row) if row.status == ApprovalStatus::Pending => {
                    row.status = if approved {
                        ApprovalStatus::Approved
                    } else {
                        ApprovalStatus::Denied
                    };
                    row.resolved_by = Some(resolved_by.to_owned());
                    Ok(true)
                }
                _ => Ok(false),
            }
        }

        async fn cancel_approval(&self, id: &str) -> fb_storage::Result<bool> {
            let mut rows = self.rows.lock().unwrap();
            match rows.get_mut(id) {
                Some(row) if row.status == ApprovalStatus::Pending => {
                    row.status = ApprovalStatus::Canceled;
                    Ok(true)
                }
                _ => Ok(false),
            }
        }

        async fn get_approval(&self, id: &str) -> fb_storage::Result<Option<ApprovalRecord>> {
            Ok(self.rows.lock().unwrap().get(id).cloned())
        }
    }
}

#[cfg(test)]
mod tests {
    use fb_storage::MockApprovalStore;

    use super::testing::MemApprovals;
    use super::*;

    fn approvals(store: Arc<MemApprovals>) -> Approvals {
        Approvals::with_poll_interval(store, Duration::from_millis(1))
    }

    #[tokio::test]
    async fn register_resolve_approve() {
        let store = Arc::new(MemApprovals::default());
        let a = approvals(store.clone());
        let id = a.register("t1", "c1", "bash").await.unwrap();
        assert!(!id.is_empty());
        assert_eq!(store.created()[0].tool, "bash");

        let resolver = a.clone();
        let rid = id.clone();
        tokio::spawn(async move { resolver.resolve(&rid, true, "alice").await });

        let decision = a.await_decision(&id, Duration::from_secs(1)).await.unwrap();
        assert_eq!(decision, Decision::Approved { by: "alice".into() });
        assert!(decision.is_approved());
        assert_eq!(decision.decided_by(), Some("alice"));
    }

    #[tokio::test]
    async fn ids_are_distinct_and_url_safe() {
        let a = approvals(Arc::new(MemApprovals::default()));
        let first = a.register("t", "c", "bash").await.unwrap();
        let second = a.register("t", "c", "bash").await.unwrap();
        assert_ne!(first, second);
        assert_eq!(first.len(), 16);
        assert!(
            first
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
    }

    #[tokio::test]
    async fn resolve_unknown_is_a_noop() {
        let a = approvals(Arc::new(MemApprovals::default()));
        assert!(!a.resolve("missing", true, "alice").await.unwrap());
    }

    #[tokio::test]
    async fn first_answer_wins() {
        let a = approvals(Arc::new(MemApprovals::default()));
        let id = a.register("t", "c", "bash").await.unwrap();
        assert!(a.resolve(&id, false, "alice").await.unwrap());
        assert!(!a.resolve(&id, true, "bob").await.unwrap());
        let decision = a.await_decision(&id, Duration::from_secs(1)).await.unwrap();
        assert_eq!(decision, Decision::Denied { by: "alice".into() });
        assert!(!decision.is_approved());
    }

    #[tokio::test]
    async fn await_timeout_denies_and_cancels() {
        let store = Arc::new(MemApprovals::default());
        let a = approvals(store.clone());
        let id = a.register("t", "c", "bash").await.unwrap();
        let decision = a
            .await_decision(&id, Duration::from_millis(5))
            .await
            .unwrap();
        assert_eq!(decision, Decision::TimedOut);
        assert!(!decision.is_approved());
        assert_eq!(decision.decided_by(), None);
        assert_eq!(store.status(&id), Some(ApprovalStatus::Canceled));
        // A late answer is dropped silently.
        assert!(!a.resolve(&id, true, "alice").await.unwrap());
    }

    #[tokio::test]
    async fn dropping_the_wait_cancels_the_decision() {
        let store = Arc::new(MemApprovals::default());
        let a = approvals(store.clone());
        let id = a.register("t", "c", "bash").await.unwrap();
        let waited = tokio::time::timeout(
            Duration::from_millis(5),
            a.await_decision(&id, Duration::from_secs(60)),
        )
        .await;
        assert!(waited.is_err(), "the wait itself must not end");
        for _ in 0..50 {
            if store.status(&id) == Some(ApprovalStatus::Canceled) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        assert_eq!(store.status(&id), Some(ApprovalStatus::Canceled));
    }

    #[tokio::test]
    async fn store_errors_are_reported() {
        let mut mock = MockApprovalStore::new();
        mock.expect_get_approval()
            .returning(|_| Err(fb_storage::Error::NotFound("approval")));
        let a = Approvals::new(Arc::new(mock));
        let err = a
            .await_decision("x", Duration::from_secs(1))
            .await
            .unwrap_err();
        assert!(matches!(err, Error::Store { .. }), "{err}");
    }

    #[tokio::test]
    async fn cancel_is_idempotent() {
        let mut mock = MockApprovalStore::new();
        mock.expect_cancel_approval()
            .times(2)
            .returning(|_| Ok(false));
        let a = Approvals::new(Arc::new(mock));
        a.cancel("x").await.unwrap();
        a.cancel("x").await.unwrap();
    }
}
