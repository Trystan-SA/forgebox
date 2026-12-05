//! Conversation sessions and transcripts.
//!
//! Unlike the Go `Manager`, this one keeps no cache: replicas must see each
//! other's writes (specs 14.2.0, 14.4.0), so every call goes to the store.

use std::sync::Arc;

use chrono::Utc;
use fb_sdk::{Message, SessionFilter, SessionRecord, SessionStore};

/// Session lifecycle on top of a shared [`SessionStore`]. Holds no other state.
pub struct Manager {
    store: Arc<dyn SessionStore>,
}

impl Manager {
    /// Creates a session manager backed by the given store.
    #[must_use]
    pub fn new(store: Arc<dyn SessionStore>) -> Self {
        Self { store }
    }

    /// Starts a new session.
    ///
    /// # Errors
    ///
    /// Returns the store's error if the session cannot be created.
    pub async fn create(
        &self,
        user_id: &str,
        provider: &str,
        model: &str,
    ) -> fb_sdk::Result<SessionRecord> {
        let now = Utc::now();
        let session = SessionRecord {
            id: uuid::Uuid::new_v4().to_string(),
            user_id: user_id.to_owned(),
            provider: provider.to_owned(),
            model: model.to_owned(),
            created_at: now,
            updated_at: now,
        };
        self.store.create_session(&session).await?;
        Ok(session)
    }

    /// Returns a session by id, always read from the store.
    ///
    /// # Errors
    ///
    /// Returns the store's error, e.g. when the session does not exist.
    pub async fn get(&self, id: &str) -> fb_sdk::Result<SessionRecord> {
        self.store.get_session(id).await
    }

    /// Appends a message to a session's transcript.
    ///
    /// # Errors
    ///
    /// Returns the store's error if the message cannot be appended.
    pub async fn add_message(&self, session_id: &str, msg: &Message) -> fb_sdk::Result<()> {
        self.store.append_message(session_id, msg).await
    }

    /// Retrieves the full message history of a session.
    ///
    /// # Errors
    ///
    /// Returns the store's error if the transcript cannot be read.
    pub async fn get_transcript(&self, session_id: &str) -> fb_sdk::Result<Vec<Message>> {
        self.store.get_transcript(session_id).await
    }

    /// Returns sessions for a user. An empty `user_id` means all users.
    ///
    /// # Errors
    ///
    /// Returns the store's error if the listing fails.
    pub async fn list(&self, user_id: &str, limit: i64) -> fb_sdk::Result<Vec<SessionRecord>> {
        self.store
            .list_sessions(&SessionFilter {
                user_id: (!user_id.is_empty()).then(|| user_id.to_owned()),
                limit,
                offset: 0,
            })
            .await
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use async_trait::async_trait;

    use super::*;

    #[derive(Default)]
    struct Inner {
        sessions: HashMap<String, SessionRecord>,
        messages: HashMap<String, Vec<Message>>,
    }

    #[derive(Default)]
    struct MockStore {
        inner: Mutex<Inner>,
        get_calls: AtomicUsize,
    }

    impl MockStore {
        fn with<T>(&self, f: impl FnOnce(&mut Inner) -> T) -> fb_sdk::Result<T> {
            let mut g = self
                .inner
                .lock()
                .map_err(|e| fb_sdk::Error::NotFound(e.to_string()))?;
            Ok(f(&mut g))
        }
    }

    #[async_trait]
    impl SessionStore for MockStore {
        async fn create_session(&self, s: &SessionRecord) -> fb_sdk::Result<()> {
            self.with(|i| i.sessions.insert(s.id.clone(), s.clone()))?;
            Ok(())
        }

        async fn get_session(&self, id: &str) -> fb_sdk::Result<SessionRecord> {
            self.get_calls.fetch_add(1, Ordering::SeqCst);
            self.with(|i| i.sessions.get(id).cloned())?
                .ok_or_else(|| fb_sdk::Error::NotFound(format!("session {id:?} not found")))
        }

        async fn update_session(&self, s: &SessionRecord) -> fb_sdk::Result<()> {
            self.with(|i| i.sessions.insert(s.id.clone(), s.clone()))?;
            Ok(())
        }

        async fn list_sessions(&self, f: &SessionFilter) -> fb_sdk::Result<Vec<SessionRecord>> {
            self.with(|i| {
                let mut out = Vec::new();
                for s in i.sessions.values() {
                    if f.user_id.as_ref().is_some_and(|u| *u != s.user_id) {
                        continue;
                    }
                    out.push(s.clone());
                    if f.limit > 0 && out.len() >= usize::try_from(f.limit).unwrap_or(usize::MAX) {
                        break;
                    }
                }
                out
            })
        }

        async fn append_message(&self, id: &str, msg: &Message) -> fb_sdk::Result<()> {
            self.with(|i| {
                i.messages
                    .entry(id.to_owned())
                    .or_default()
                    .push(msg.clone())
            })
        }

        async fn get_transcript(&self, id: &str) -> fb_sdk::Result<Vec<Message>> {
            self.with(|i| i.messages.get(id).cloned().unwrap_or_default())
        }
    }

    fn msg(role: &str, content: &str) -> Message {
        Message {
            role: role.into(),
            content: content.into(),
            ..Message::default()
        }
    }

    fn setup() -> (Manager, Arc<MockStore>) {
        let store = Arc::new(MockStore::default());
        (Manager::new(store.clone()), store)
    }

    #[tokio::test]
    async fn create_sets_required_fields() -> fb_sdk::Result<()> {
        let (mgr, store) = setup();
        let s = mgr
            .create("user-1", "anthropic", "claude-sonnet-4-6")
            .await?;
        assert!(!s.id.is_empty());
        assert_eq!(s.user_id, "user-1");
        assert_eq!(s.provider, "anthropic");
        assert_eq!(s.model, "claude-sonnet-4-6");
        assert_eq!(s.created_at, s.updated_at);
        assert!(s.created_at.timestamp() > 0);
        assert_eq!(store.get_session(&s.id).await?, s);
        Ok(())
    }

    #[tokio::test]
    async fn create_generates_unique_ids() -> fb_sdk::Result<()> {
        let (mgr, _) = setup();
        let a = mgr.create("user-1", "anthropic", "m").await?;
        let b = mgr.create("user-1", "anthropic", "m").await?;
        assert_ne!(a.id, b.id);
        Ok(())
    }

    /// Replaces Go's "cache hit must not call store.GetSession".
    #[tokio::test]
    async fn get_reads_the_store_every_time() -> fb_sdk::Result<()> {
        let (mgr, store) = setup();
        let s = mgr.create("user-1", "openai", "gpt-4").await?;
        assert_eq!(mgr.get(&s.id).await?.id, s.id);
        assert_eq!(mgr.get(&s.id).await?.id, s.id);
        assert_eq!(store.get_calls.load(Ordering::SeqCst), 2);
        Ok(())
    }

    /// Replaces the cache-staleness behaviour: another replica's update is seen.
    #[tokio::test]
    async fn get_sees_updates_made_behind_the_manager() -> fb_sdk::Result<()> {
        let (mgr, store) = setup();
        let s = mgr.create("user-1", "openai", "gpt-4").await?;
        let changed = SessionRecord {
            model: "gpt-5".into(),
            ..s.clone()
        };
        store.update_session(&changed).await?;
        assert_eq!(mgr.get(&s.id).await?.model, "gpt-5");
        Ok(())
    }

    /// Go's "falls back to store on cache miss": the only path now.
    #[tokio::test]
    async fn get_reads_session_written_directly_to_store() -> fb_sdk::Result<()> {
        let (mgr, store) = setup();
        store
            .create_session(&SessionRecord {
                id: "session-42".into(),
                user_id: "user-1".into(),
                ..SessionRecord::default()
            })
            .await?;
        assert_eq!(mgr.get("session-42").await?.id, "session-42");
        assert_eq!(store.get_calls.load(Ordering::SeqCst), 1);
        Ok(())
    }

    #[tokio::test]
    async fn get_returns_error_for_missing_session() {
        let (mgr, _) = setup();
        assert!(matches!(
            mgr.get("does-not-exist").await,
            Err(fb_sdk::Error::NotFound(_))
        ));
    }

    #[tokio::test]
    async fn add_message_stores_in_backend() -> fb_sdk::Result<()> {
        let (mgr, store) = setup();
        let s = mgr.create("user-1", "openai", "gpt-4").await?;
        mgr.add_message(&s.id, &msg("user", "hello")).await?;
        assert_eq!(store.get_transcript(&s.id).await?.len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn add_message_does_not_touch_session_record() -> fb_sdk::Result<()> {
        let (mgr, store) = setup();
        let s = mgr.create("user-1", "openai", "gpt-4").await?;
        mgr.add_message(&s.id, &msg("user", "hello")).await?;
        assert_eq!(store.get_session(&s.id).await?, s);
        Ok(())
    }

    #[tokio::test]
    async fn get_transcript_returns_all_messages() -> fb_sdk::Result<()> {
        let (mgr, _) = setup();
        let s = mgr.create("user-1", "openai", "gpt-4").await?;
        mgr.add_message(&s.id, &msg("user", "hello")).await?;
        mgr.add_message(&s.id, &msg("assistant", "world")).await?;
        let msgs = mgr.get_transcript(&s.id).await?;
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].role, "user");
        assert_eq!(msgs[1].role, "assistant");
        Ok(())
    }

    #[tokio::test]
    async fn list_filters_by_user_id() -> fb_sdk::Result<()> {
        let (mgr, _) = setup();
        mgr.create("user-1", "openai", "gpt-4").await?;
        mgr.create("user-2", "openai", "gpt-4").await?;
        let sessions = mgr.list("user-1", 10).await?;
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].user_id, "user-1");
        Ok(())
    }

    #[tokio::test]
    async fn list_with_empty_user_returns_all_and_honours_limit() -> fb_sdk::Result<()> {
        let (mgr, _) = setup();
        mgr.create("user-1", "openai", "gpt-4").await?;
        mgr.create("user-2", "openai", "gpt-4").await?;
        assert_eq!(mgr.list("", 0).await?.len(), 2);
        assert_eq!(mgr.list("", 1).await?.len(), 1);
        Ok(())
    }
}
