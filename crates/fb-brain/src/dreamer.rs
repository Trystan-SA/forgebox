//! The dream cycle: asks an LLM to propose consolidation changes for a brain.

use std::sync::Arc;

use chrono::Utc;
use fb_sdk::{
    BrainStore, CompletionRequest, DreamChange, DreamProposal, DreamProposalStatus, Message,
    ProviderPlugin,
};
use tracing::info;

use crate::parser::extract_hashtags;
use crate::{Error, Result};

/// Runs the dream cycle for brain consolidation.
pub struct Dreamer {
    store: Arc<dyn BrainStore>,
    provider: Arc<dyn ProviderPlugin>,
    model: String,
}

impl Dreamer {
    /// Creates a dreamer that asks `provider` (using `model`) for proposals.
    pub fn new(
        store: Arc<dyn BrainStore>,
        provider: Arc<dyn ProviderPlugin>,
        model: impl Into<String>,
    ) -> Self {
        Self {
            store,
            provider,
            model: model.into(),
        }
    }

    /// Runs the consolidation cycle for one brain. Returns `None` when the
    /// brain has fewer than two files or the LLM proposed no changes.
    pub async fn dream(&self, brain_id: &str) -> Result<Option<DreamProposal>> {
        let files = self
            .store
            .list_files(brain_id)
            .await
            .map_err(|source| Error::Store {
                context: "list files",
                source,
            })?;
        if files.len() < 2 {
            info!(
                brain_id,
                file_count = files.len(),
                "brain too small for dreaming"
            );
            return Ok(None);
        }

        let snapshot = serde_json::to_string(&files).map_err(|source| Error::Json {
            context: "marshal snapshot",
            source,
        })?;

        let mut file_list = String::new();
        for f in &files {
            let tags = extract_hashtags(&f.content);
            let tag_str = if tags.is_empty() {
                String::new()
            } else {
                format!(" [tags: [{}]]", tags.join(" "))
            };
            file_list.push_str(&format!(
                "### {} (id: {}){}\n{}\n\n",
                f.title, f.id, tag_str, f.content
            ));
        }

        let prompt = format!(
            "You are reviewing a knowledge base containing {} files. Your job is to consolidate, deduplicate, and reorganize this memory.\n\nReview these files and propose changes:\n\n{}\n\nReturn a JSON array of changes. Each change has: action (\"create\", \"edit\", or \"delete\"), file_id (for edit/delete), new_title (for create/edit), new_content (for create/edit), and reason.\n\nOnly propose changes that meaningfully improve the knowledge base. Do not change files that are already well-organized.\n\nRespond with ONLY valid JSON — no markdown fences, no explanation.",
            files.len(),
            file_list
        );

        let resp = self
            .provider
            .complete(&CompletionRequest {
                model: self.model.clone(),
                messages: vec![Message {
                    role: "user".into(),
                    content: prompt,
                    ..Message::default()
                }],
                max_tokens: 4096,
                ..CompletionRequest::default()
            })
            .await
            .map_err(|source| Error::Llm {
                context: "LLM call",
                source,
            })?;

        let changes: Option<Vec<DreamChange>> =
            serde_json::from_str(&resp.content).map_err(|source| Error::Json {
                context: "parse LLM response as changes",
                source,
            })?;
        let changes = changes.unwrap_or_default();

        if changes.is_empty() {
            info!(brain_id, "dream produced no changes");
            return Ok(None);
        }

        let changes_json = serde_json::to_string(&changes).map_err(|source| Error::Json {
            context: "marshal changes",
            source,
        })?;

        let mut summary = format!("Proposed {} changes: ", changes.len());
        let (mut creates, mut edits, mut deletes) = (0, 0, 0);
        for c in &changes {
            match c.action.as_str() {
                "create" => creates += 1,
                "edit" => edits += 1,
                "delete" => deletes += 1,
                _ => {}
            }
        }
        if creates > 0 {
            summary.push_str(&format!("{creates} new files, "));
        }
        if edits > 0 {
            summary.push_str(&format!("{edits} edits, "));
        }
        if deletes > 0 {
            summary.push_str(&format!("{deletes} deletions, "));
        }

        let proposal = DreamProposal {
            id: uuid::Uuid::new_v4().to_string(),
            brain_id: brain_id.to_owned(),
            snapshot,
            changes: changes_json,
            summary,
            status: DreamProposalStatus::Pending,
            created_at: Utc::now(),
            ..DreamProposal::default()
        };

        self.store
            .create_dream_proposal(&proposal)
            .await
            .map_err(|source| Error::Store {
                context: "save dream proposal",
                source,
            })?;

        info!(brain_id, proposal_id = %proposal.id, changes = changes.len(), "dream proposal created");
        Ok(Some(proposal))
    }
}

#[cfg(test)]
mod tests {
    use async_trait::async_trait;
    use fb_sdk::{BrainFile, CompletionResponse, Model, Plugin, StreamResponse};
    use std::sync::Mutex;

    use super::*;
    use crate::service::tests::FakeStore;

    struct Canned {
        reply: String,
        seen: Mutex<Vec<CompletionRequest>>,
    }

    #[async_trait]
    impl Plugin for Canned {
        fn name(&self) -> &str {
            "canned"
        }
        fn version(&self) -> &str {
            "0"
        }
        async fn init(
            &self,
            _cfg: serde_json::Map<String, serde_json::Value>,
        ) -> fb_sdk::Result<()> {
            Ok(())
        }
        async fn shutdown(&self) -> fb_sdk::Result<()> {
            Ok(())
        }
    }

    #[async_trait]
    impl ProviderPlugin for Canned {
        fn models(&self) -> Vec<Model> {
            Vec::new()
        }
        async fn stream(&self, _req: &CompletionRequest) -> fb_sdk::Result<StreamResponse> {
            Err(fb_sdk::Error::other("unused"))
        }
        async fn complete(&self, req: &CompletionRequest) -> fb_sdk::Result<CompletionResponse> {
            self.seen.lock().unwrap().push(req.clone());
            Ok(CompletionResponse {
                content: self.reply.clone(),
                ..Default::default()
            })
        }
    }

    fn store_with(n: usize) -> Arc<FakeStore> {
        let store = Arc::new(FakeStore::default());
        store.lock().files = (0..n)
            .map(|i| BrainFile {
                id: format!("f{i}"),
                brain_id: "b".into(),
                title: format!("Title{i}"),
                content: format!("body #Tag{i}"),
                ..Default::default()
            })
            .collect();
        store
    }

    fn dreamer(store: &Arc<FakeStore>, reply: &str) -> (Dreamer, Arc<Canned>) {
        let provider = Arc::new(Canned {
            reply: reply.into(),
            seen: Mutex::new(Vec::new()),
        });
        (Dreamer::new(store.clone(), provider.clone(), "m"), provider)
    }

    #[tokio::test]
    async fn too_small_brain_is_skipped() {
        let store = store_with(1);
        let (d, provider) = dreamer(&store, "[]");
        assert!(d.dream("b").await.unwrap().is_none());
        assert!(provider.seen.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn proposal_is_created_with_summary() {
        let store = store_with(2);
        let reply = r#"[{"action":"create","new_title":"n","new_content":"c","reason":"r"},
            {"action":"edit","file_id":"f0","reason":"r"},{"action":"edit","file_id":"f1","reason":"r"},
            {"action":"delete","file_id":"f1","reason":"r"}]"#;
        let (d, provider) = dreamer(&store, reply);
        let p = d.dream("b").await.unwrap().unwrap();
        assert_eq!(
            p.summary,
            "Proposed 4 changes: 1 new files, 2 edits, 1 deletions, "
        );
        assert_eq!(p.status, DreamProposalStatus::Pending);
        assert_eq!(store.lock().proposals.len(), 1);
        let changes: Vec<DreamChange> = serde_json::from_str(&p.changes).unwrap();
        assert_eq!(changes.len(), 4);
        assert!(p.snapshot.contains("\"Title0\""));

        let seen = provider.seen.lock().unwrap();
        assert_eq!(seen[0].max_tokens, 4096);
        let prompt = &seen[0].messages[0].content;
        assert!(prompt.contains("containing 2 files."));
        assert!(prompt.contains("### Title0 (id: f0) [tags: [tag0]]\nbody #Tag0\n\n"));
    }

    #[tokio::test]
    async fn empty_null_and_invalid_replies() {
        let store = store_with(2);
        for reply in ["[]", "null"] {
            let (d, _) = dreamer(&store, reply);
            assert!(d.dream("b").await.unwrap().is_none(), "{reply}");
        }
        let (d, _) = dreamer(&store, "```json\n[]\n```");
        let err = d.dream("b").await.unwrap_err();
        assert!(
            err.to_string()
                .starts_with("parse LLM response as changes: ")
        );
        assert!(store.lock().proposals.is_empty());
    }
}
