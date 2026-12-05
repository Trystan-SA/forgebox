//! Brain orchestration: file CRUD with metadata extraction, embedding, graph
//! recompute, archive purge and semantic search.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::Utc;
use fb_sdk::{BrainFile, BrainFileWithMeta, BrainRecord, BrainStore};
use regex::Regex;
use tracing::{error, warn};

use crate::embedder::Embedder;
use crate::parser::{extract_hashtags, extract_links};
use crate::{Error, Result};

/// How long soft-deleted brain files remain recoverable before the cleanup
/// pass purges them.
pub const ARCHIVE_RETENTION: Duration = Duration::from_secs(30 * 24 * 60 * 60);

const GRAPH_RECOMPUTE_TIMEOUT: Duration = Duration::from_secs(60);

/// Optional store capability: resolves file titles to ids within a brain.
/// When the service has none, link resolution is skipped for non-empty links.
#[async_trait]
pub trait TitleResolver: Send + Sync {
    /// Maps each known title to its file id; unknown titles are omitted.
    async fn resolve_file_ids_by_title(
        &self,
        brain_id: &str,
        titles: &[String],
    ) -> fb_sdk::Result<HashMap<String, String>>;
}

/// Orchestrates brain operations.
pub struct Service {
    pub(crate) store: Arc<dyn BrainStore>,
    embedder: Arc<dyn Embedder>,
    resolver: Option<Arc<dyn TitleResolver>>,
}

impl Service {
    /// Creates a brain service without a title resolver.
    pub fn new(store: Arc<dyn BrainStore>, embedder: Arc<dyn Embedder>) -> Self {
        Self {
            store,
            embedder,
            resolver: None,
        }
    }

    /// Sets the store capability used to resolve `[[link]]` titles to file ids.
    #[must_use]
    pub fn with_title_resolver(mut self, resolver: Arc<dyn TitleResolver>) -> Self {
        self.resolver = Some(resolver);
        self
    }

    /// Recomputes the graph synchronously (60s limit) so the persisted view
    /// stays consistent with the latest mutation; failures are logged.
    async fn schedule_graph_recompute(&self, brain_id: &str) {
        match tokio::time::timeout(GRAPH_RECOMPUTE_TIMEOUT, self.compute_graph(brain_id)).await {
            Ok(Ok(_)) => {}
            Ok(Err(err)) => error!(brain_id, error = %err, "brain graph recompute failed"),
            Err(_) => error!(
                brain_id,
                error = "timed out",
                "brain graph recompute failed"
            ),
        }
    }

    /// Returns the brain of an automation, creating one if the lookup fails.
    pub async fn get_or_create_brain(&self, automation_id: &str) -> Result<BrainRecord> {
        if let Ok(brain) = self.store.get_brain_by_automation(automation_id).await {
            return Ok(brain);
        }

        let now = Utc::now();
        let brain = BrainRecord {
            id: uuid::Uuid::new_v4().to_string(),
            automation_id: automation_id.to_owned(),
            embedding_dimension: i64::try_from(self.embedder.dimension()).unwrap_or(i64::MAX),
            created_at: now,
            updated_at: now,
            ..BrainRecord::default()
        };
        self.store
            .create_brain(&brain)
            .await
            .map_err(|source| Error::Store {
                context: "create brain",
                source,
            })?;
        Ok(brain)
    }

    /// Creates a brain file, extracts links/hashtags, embeds it and recomputes
    /// the graph. An embedding failure saves the file without an embedding.
    pub async fn create_file(
        &self,
        brain_id: &str,
        title: &str,
        content: &str,
        created_by: &str,
    ) -> Result<BrainFile> {
        let now = Utc::now();
        let mut file = BrainFile {
            id: uuid::Uuid::new_v4().to_string(),
            brain_id: brain_id.to_owned(),
            title: title.to_owned(),
            content: content.to_owned(),
            created_at: now,
            updated_at: now,
            created_by: created_by.to_owned(),
            ..BrainFile::default()
        };

        match self.embedder.embed(&format!("{title}\n{content}")).await {
            Ok(embedding) => file.embedding = embedding,
            Err(err) => {
                warn!(error = %err, file_id = %file.id, "embedding failed, saving file without embedding");
            }
        }

        self.store
            .create_file(&file)
            .await
            .map_err(|source| Error::Store {
                context: "create file",
                source,
            })?;

        let tags = extract_hashtags(content);
        if !tags.is_empty()
            && let Err(err) = self.store.set_file_hashtags(&file.id, &tags).await
        {
            warn!(error = %err, file_id = %file.id, "failed to save hashtags");
        }

        let link_titles = extract_links(content);
        if let Err(err) = self
            .resolve_and_save_links(brain_id, &file.id, &link_titles)
            .await
        {
            warn!(error = %err, file_id = %file.id, "failed to save links");
        }

        self.schedule_graph_recompute(brain_id).await;
        Ok(file)
    }

    /// Updates a brain file, re-extracts links/hashtags, re-embeds and
    /// recomputes the graph.
    pub async fn update_file(
        &self,
        file_id: &str,
        title: &str,
        content: &str,
    ) -> Result<BrainFile> {
        let file = self
            .update_file_no_recompute(file_id, title, content)
            .await?;
        self.schedule_graph_recompute(&file.brain_id).await;
        Ok(file)
    }

    async fn update_file_no_recompute(
        &self,
        file_id: &str,
        title: &str,
        content: &str,
    ) -> Result<BrainFile> {
        let mut file = self
            .store
            .get_file(file_id)
            .await
            .map_err(|source| Error::Store {
                context: "get file",
                source,
            })?;

        file.title = title.to_owned();
        file.content = content.to_owned();

        match self.embedder.embed(&format!("{title}\n{content}")).await {
            Ok(embedding) => file.embedding = embedding,
            Err(err) => {
                warn!(error = %err, file_id = %file.id, "embedding failed, keeping old embedding");
            }
        }

        self.store
            .update_file(&file)
            .await
            .map_err(|source| Error::Store {
                context: "update file",
                source,
            })?;

        let tags = extract_hashtags(content);
        if let Err(err) = self.store.set_file_hashtags(&file.id, &tags).await {
            warn!(error = %err, file_id = %file.id, "failed to save hashtags");
        }

        let link_titles = extract_links(content);
        if let Err(err) = self
            .resolve_and_save_links(&file.brain_id, &file.id, &link_titles)
            .await
        {
            warn!(error = %err, file_id = %file.id, "failed to save links");
        }

        Ok(file)
    }

    /// Soft-deletes a brain file and recomputes the graph.
    pub async fn delete_file(&self, file_id: &str) -> Result<()> {
        let file = self
            .store
            .get_file(file_id)
            .await
            .map_err(|source| Error::Store {
                context: "get file",
                source,
            })?;
        self.store
            .delete_file(file_id)
            .await
            .map_err(|source| Error::Store {
                context: "delete file",
                source,
            })?;
        self.schedule_graph_recompute(&file.brain_id).await;
        Ok(())
    }

    /// Hard-deletes soft-deleted files archived longer than `retention` ago.
    /// For each purged file, `[[Title]]` references in still-active files of the
    /// same brain are removed so links don't dangle. Returns the purge count.
    pub async fn purge_archived(&self, retention: Duration) -> Result<usize> {
        let retention =
            chrono::Duration::from_std(retention).map_err(|e| Error::Retention(e.to_string()))?;
        let cutoff = Utc::now() - retention;
        let expired = self
            .store
            .list_expired_archived_files(cutoff)
            .await
            .map_err(|source| Error::Store {
                context: "list expired archived",
                source,
            })?;

        let mut purged = 0;
        for file in expired {
            if let Err(err) = self
                .remove_link_references(&file.brain_id, &file.title)
                .await
            {
                warn!(file_id = %file.id, title = %file.title, error = %err,
                    "failed to clean link references before purge");
            }
            if let Err(err) = self.store.hard_delete_file(&file.id).await {
                error!(file_id = %file.id, error = %err, "hard-delete failed");
                continue;
            }
            purged += 1;
            self.schedule_graph_recompute(&file.brain_id).await;
        }
        Ok(purged)
    }

    /// Strips `[[title]]` occurrences from the content of all active files of
    /// the brain.
    async fn remove_link_references(&self, brain_id: &str, title: &str) -> Result<()> {
        let siblings = self
            .store
            .list_files(brain_id)
            .await
            .map_err(|source| Error::Store {
                context: "list files",
                source,
            })?;

        // `[\t\n\f\r ]` is Go's ASCII-only `\s`.
        let pattern = Regex::new(&format!(
            r"\[\[[\t\n\f\r ]*{}[\t\n\f\r ]*\]\]",
            regex::escape(title)
        ))?;
        for sibling in siblings {
            if !pattern.is_match(&sibling.content) {
                continue;
            }
            let new_content = pattern.replace_all(&sibling.content, "");
            let new_content = new_content.trim();
            self.update_file_no_recompute(&sibling.id, &sibling.title, new_content)
                .await
                .map_err(|source| Error::Sibling {
                    file_id: sibling.id.clone(),
                    source: Box::new(source),
                })?;
        }
        Ok(())
    }

    /// Semantic search across brain files.
    pub async fn search(
        &self,
        brain_id: &str,
        query: &str,
        limit: i64,
    ) -> Result<Vec<BrainFileWithMeta>> {
        let vec = self
            .embedder
            .embed(query)
            .await
            .map_err(|source| Error::Embed {
                context: "embed query",
                source,
            })?;
        Ok(self
            .store
            .search_by_embedding(brain_id, &vec, limit)
            .await?)
    }

    async fn resolve_and_save_links(
        &self,
        brain_id: &str,
        source_file_id: &str,
        titles: &[String],
    ) -> Result<()> {
        if titles.is_empty() {
            return Ok(self.store.set_file_links(source_file_id, &[]).await?);
        }
        let Some(resolver) = &self.resolver else {
            return Ok(());
        };

        let title_to_id = resolver
            .resolve_file_ids_by_title(brain_id, titles)
            .await
            .map_err(|source| Error::Store {
                context: "resolve titles",
                source,
            })?;

        let target_ids: Vec<String> = titles
            .iter()
            .filter_map(|t| title_to_id.get(t).cloned())
            .collect();
        Ok(self
            .store
            .set_file_links(source_file_id, &target_ids)
            .await?)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Mutex;

    use chrono::{DateTime, Utc};
    use fb_sdk::{BrainGraph, BrainLink, DreamProposal, DreamProposalStatus, Error as SdkError};

    use super::*;
    use crate::embedder::MockEmbedder;

    #[derive(Default)]
    pub(crate) struct State {
        pub brains: Vec<BrainRecord>,
        pub files: Vec<BrainFile>,
        pub archived: Vec<BrainFile>,
        pub hashtags: HashMap<String, Vec<String>>,
        pub links: HashMap<String, Vec<String>>,
        pub graphs: Vec<BrainGraph>,
        pub proposals: Vec<DreamProposal>,
        pub hard_deleted: Vec<String>,
    }

    /// In-memory `BrainStore`; `files` are active, `archived` are soft-deleted.
    #[derive(Default)]
    pub(crate) struct FakeStore {
        pub state: Mutex<State>,
    }

    impl FakeStore {
        pub(crate) fn lock(&self) -> std::sync::MutexGuard<'_, State> {
            self.state.lock().unwrap()
        }
    }

    fn not_found(what: &str) -> SdkError {
        SdkError::NotFound(what.to_owned())
    }

    #[async_trait]
    impl BrainStore for FakeStore {
        async fn create_brain(&self, brain: &BrainRecord) -> fb_sdk::Result<()> {
            self.lock().brains.push(brain.clone());
            Ok(())
        }
        async fn get_brain(&self, id: &str) -> fb_sdk::Result<BrainRecord> {
            let st = self.lock();
            st.brains
                .iter()
                .find(|b| b.id == id)
                .cloned()
                .ok_or_else(|| not_found("brain"))
        }
        async fn get_brain_by_automation(
            &self,
            automation_id: &str,
        ) -> fb_sdk::Result<BrainRecord> {
            let st = self.lock();
            st.brains
                .iter()
                .find(|b| b.automation_id == automation_id)
                .cloned()
                .ok_or_else(|| not_found("brain"))
        }
        async fn update_brain(&self, _brain: &BrainRecord) -> fb_sdk::Result<()> {
            Ok(())
        }
        async fn delete_brain(&self, _id: &str) -> fb_sdk::Result<()> {
            Ok(())
        }
        async fn create_file(&self, file: &BrainFile) -> fb_sdk::Result<()> {
            self.lock().files.push(file.clone());
            Ok(())
        }
        async fn update_file(&self, file: &BrainFile) -> fb_sdk::Result<()> {
            let mut st = self.lock();
            let slot = st
                .files
                .iter_mut()
                .find(|f| f.id == file.id)
                .ok_or_else(|| not_found("file"))?;
            *slot = file.clone();
            Ok(())
        }
        async fn delete_file(&self, file_id: &str) -> fb_sdk::Result<()> {
            let mut st = self.lock();
            let pos = st
                .files
                .iter()
                .position(|f| f.id == file_id)
                .ok_or_else(|| not_found("file"))?;
            let f = st.files.remove(pos);
            st.archived.push(f);
            Ok(())
        }
        async fn hard_delete_file(&self, file_id: &str) -> fb_sdk::Result<()> {
            let mut st = self.lock();
            st.archived.retain(|f| f.id != file_id);
            st.hard_deleted.push(file_id.to_owned());
            Ok(())
        }
        async fn list_expired_archived_files(
            &self,
            _before: DateTime<Utc>,
        ) -> fb_sdk::Result<Vec<BrainFile>> {
            Ok(self.lock().archived.clone())
        }
        async fn get_file(&self, file_id: &str) -> fb_sdk::Result<BrainFile> {
            let st = self.lock();
            st.files
                .iter()
                .chain(st.archived.iter())
                .find(|f| f.id == file_id)
                .cloned()
                .ok_or_else(|| not_found("file"))
        }
        async fn list_files(&self, brain_id: &str) -> fb_sdk::Result<Vec<BrainFile>> {
            let st = self.lock();
            Ok(st
                .files
                .iter()
                .filter(|f| f.brain_id == brain_id)
                .cloned()
                .collect())
        }
        async fn search_by_embedding(
            &self,
            _brain_id: &str,
            _vec: &[f32],
            _limit: i64,
        ) -> fb_sdk::Result<Vec<BrainFileWithMeta>> {
            Ok(self
                .lock()
                .files
                .iter()
                .map(|f| BrainFileWithMeta {
                    file: f.clone(),
                    ..Default::default()
                })
                .collect())
        }
        async fn set_file_hashtags(&self, file_id: &str, tags: &[String]) -> fb_sdk::Result<()> {
            self.lock()
                .hashtags
                .insert(file_id.to_owned(), tags.to_vec());
            Ok(())
        }
        async fn get_file_hashtags(&self, file_id: &str) -> fb_sdk::Result<Vec<String>> {
            Ok(self
                .lock()
                .hashtags
                .get(file_id)
                .cloned()
                .unwrap_or_default())
        }
        async fn list_hashtags(&self, _brain_id: &str) -> fb_sdk::Result<Vec<String>> {
            Ok(Vec::new())
        }
        async fn set_file_links(&self, source: &str, targets: &[String]) -> fb_sdk::Result<()> {
            self.lock()
                .links
                .insert(source.to_owned(), targets.to_vec());
            Ok(())
        }
        async fn get_file_links(&self, _brain_id: &str) -> fb_sdk::Result<Vec<BrainLink>> {
            let st = self.lock();
            let mut out: Vec<BrainLink> = st
                .links
                .iter()
                .flat_map(|(s, ts)| {
                    ts.iter().map(move |t| BrainLink {
                        source_file_id: s.clone(),
                        target_file_id: t.clone(),
                    })
                })
                .collect();
            out.sort_by(|a, b| {
                (&a.source_file_id, &a.target_file_id).cmp(&(&b.source_file_id, &b.target_file_id))
            });
            Ok(out)
        }
        async fn save_graph(&self, graph: &BrainGraph) -> fb_sdk::Result<()> {
            self.lock().graphs.push(graph.clone());
            Ok(())
        }
        async fn get_graph(&self, _brain_id: &str) -> fb_sdk::Result<BrainGraph> {
            self.lock()
                .graphs
                .last()
                .cloned()
                .ok_or_else(|| not_found("graph"))
        }
        async fn create_dream_proposal(&self, p: &DreamProposal) -> fb_sdk::Result<()> {
            self.lock().proposals.push(p.clone());
            Ok(())
        }
        async fn get_dream_proposal(&self, id: &str) -> fb_sdk::Result<DreamProposal> {
            let st = self.lock();
            st.proposals
                .iter()
                .find(|p| p.id == id)
                .cloned()
                .ok_or_else(|| not_found("proposal"))
        }
        async fn list_dream_proposals(
            &self,
            _brain_id: &str,
        ) -> fb_sdk::Result<Vec<DreamProposal>> {
            Ok(self.lock().proposals.clone())
        }
        async fn update_dream_proposal_status(
            &self,
            _id: &str,
            _status: DreamProposalStatus,
            _by: &str,
        ) -> fb_sdk::Result<()> {
            Ok(())
        }
    }

    struct TitleMap(Vec<(String, String)>);

    #[async_trait]
    impl TitleResolver for TitleMap {
        async fn resolve_file_ids_by_title(
            &self,
            _brain_id: &str,
            titles: &[String],
        ) -> fb_sdk::Result<HashMap<String, String>> {
            Ok(self
                .0
                .iter()
                .filter(|(t, _)| titles.contains(t))
                .cloned()
                .collect())
        }
    }

    fn service(store: &Arc<FakeStore>) -> Service {
        let embedder = Arc::new(MockEmbedder::new(8));
        Service::new(store.clone(), embedder)
    }

    #[test]
    fn archive_retention_is_thirty_days() {
        assert_eq!(ARCHIVE_RETENTION, Duration::from_secs(2_592_000));
    }

    #[tokio::test]
    async fn get_or_create_brain_creates_once() {
        let store = Arc::new(FakeStore::default());
        let svc = service(&store);
        let a = svc.get_or_create_brain("auto-1").await.unwrap();
        let b = svc.get_or_create_brain("auto-1").await.unwrap();
        assert_eq!(a.id, b.id);
        assert_eq!(a.embedding_dimension, 8);
        assert_eq!(store.lock().brains.len(), 1);
    }

    #[tokio::test]
    async fn create_file_extracts_metadata_embeds_and_builds_graph() {
        let store = Arc::new(FakeStore::default());
        let target_id = "target-id".to_owned();
        let svc = service(&store).with_title_resolver(Arc::new(TitleMap(vec![(
            "Auth Setup".into(),
            target_id.clone(),
        )])));
        let content =
            "# Deployment Guide\n\nSee [[Auth Setup]] for auth. #deployment #infrastructure";
        let file = svc
            .create_file("b1", "Deploy", content, "agent")
            .await
            .unwrap();

        assert_eq!(file.embedding.len(), 8);
        let st = store.lock();
        assert_eq!(st.hashtags[&file.id], ["deployment", "infrastructure"]);
        assert_eq!(st.links[&file.id], [target_id]);
        assert_eq!(st.graphs.len(), 1);
        assert_eq!(st.graphs[0].nodes.len(), 1);
        assert_eq!(st.graphs[0].clusters.len(), 1);
    }

    #[tokio::test]
    async fn links_skipped_without_resolver_but_cleared_when_no_titles() {
        let store = Arc::new(FakeStore::default());
        let svc = service(&store);
        let with = svc.create_file("b1", "A", "[[B]]", "agent").await.unwrap();
        let without = svc.create_file("b1", "C", "plain", "agent").await.unwrap();
        let st = store.lock();
        assert!(!st.links.contains_key(&with.id));
        assert!(st.links[&without.id].is_empty());
    }

    #[tokio::test]
    async fn update_and_delete_file() {
        let store = Arc::new(FakeStore::default());
        let svc = service(&store);
        let file = svc.create_file("b1", "A", "x", "agent").await.unwrap();
        let updated = svc.update_file(&file.id, "A2", "#t body").await.unwrap();
        assert_eq!(updated.title, "A2");
        assert_eq!(store.lock().hashtags[&file.id], ["t"]);

        let err = svc.update_file("missing", "t", "c").await.unwrap_err();
        assert!(err.to_string().starts_with("get file: "));

        svc.delete_file(&file.id).await.unwrap();
        assert!(store.lock().files.is_empty());
        assert_eq!(store.lock().archived.len(), 1);
    }

    #[tokio::test]
    async fn purge_archived_strips_links_and_hard_deletes() {
        let store = Arc::new(FakeStore::default());
        let svc = service(&store);
        let keeper = svc
            .create_file(
                "b1",
                "Keeper",
                "Intro [[ Gone ]] and [[Other]] end [[Gone]]",
                "agent",
            )
            .await
            .unwrap();
        let gone = svc.create_file("b1", "Gone", "bye", "agent").await.unwrap();
        svc.delete_file(&gone.id).await.unwrap();

        let purged = svc.purge_archived(ARCHIVE_RETENTION).await.unwrap();
        assert_eq!(purged, 1);
        let st = store.lock();
        assert_eq!(st.hard_deleted, std::slice::from_ref(&gone.id));
        let content = &st.files.iter().find(|f| f.id == keeper.id).unwrap().content;
        assert_eq!(content, "Intro  and [[Other]] end");
    }

    #[tokio::test]
    async fn search_embeds_query_and_delegates() {
        let store = Arc::new(FakeStore::default());
        let svc = service(&store);
        svc.create_file("b1", "A", "x", "agent").await.unwrap();
        let hits = svc.search("b1", "query", 5).await.unwrap();
        assert_eq!(hits.len(), 1);
    }

    fn file_with_embedding(id: &str, content: &str, embedding: Vec<f32>) -> BrainFile {
        BrainFile {
            id: id.into(),
            brain_id: "b".into(),
            title: format!("T{id}"),
            content: content.into(),
            embedding,
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn compute_graph_clusters_labels_and_fallback() {
        let store = Arc::new(FakeStore::default());
        {
            let mut st = store.lock();
            st.files = vec![
                file_with_embedding("1", "#alpha #beta", vec![1.0, 0.0, 0.0, 0.0]),
                file_with_embedding("2", "#alpha", vec![0.9, 0.1, 0.0, 0.0]),
                file_with_embedding("3", "#gamma", vec![0.0, 0.0, 1.0, 0.0]),
                file_with_embedding("4", "#gamma #zeta", vec![0.0, 0.1, 0.9, 0.0]),
                file_with_embedding("5", "none", vec![]),
            ];
        }
        let graph = service(&store).compute_graph("b").await.unwrap();
        assert_eq!(graph.nodes.len(), 5);
        assert_eq!(graph.clusters.len(), 2);
        let labels: Vec<&str> = graph.clusters.iter().map(|c| c.label.as_str()).collect();
        assert!(
            labels.contains(&"alpha") && labels.contains(&"gamma"),
            "{labels:?}"
        );
        // The lone unembedded file is placed on the radius-250 circle at angle 0.
        let fallback = graph.nodes.iter().find(|n| n.file_id == "5").unwrap();
        assert_eq!(
            (fallback.x, fallback.y, fallback.cluster_id),
            (750.0, 400.0, 0)
        );
        assert_eq!(store.lock().graphs.len(), 1);
    }

    #[test]
    fn top_tag_breaks_ties_alphabetically() {
        use std::collections::BTreeMap;
        let freq: BTreeMap<&str, usize> = [("b", 2), ("a", 2), ("c", 1)].into_iter().collect();
        assert_eq!(crate::graph::top_tag_for_test(&freq), "a");
        assert_eq!(crate::graph::top_tag_for_test(&BTreeMap::new()), "");
    }
}
