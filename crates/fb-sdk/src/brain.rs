//! Brain (agent knowledge base) store trait and record types.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::util::is_zero_f64;
use crate::util::is_zero_i64;

/// Brain persistence. Getters return [`Error::NotFound`](crate::Error::NotFound)
/// when the record is missing.
#[async_trait]
pub trait BrainStore: Send + Sync {
    /// Inserts a brain.
    async fn create_brain(&self, brain: &BrainRecord) -> Result<()>;
    /// Fetches a brain by id.
    async fn get_brain(&self, id: &str) -> Result<BrainRecord>;
    /// Fetches the brain of an automation.
    async fn get_brain_by_automation(&self, automation_id: &str) -> Result<BrainRecord>;
    /// Updates a brain.
    async fn update_brain(&self, brain: &BrainRecord) -> Result<()>;
    /// Deletes a brain.
    async fn delete_brain(&self, id: &str) -> Result<()>;

    /// Inserts a file.
    async fn create_file(&self, file: &BrainFile) -> Result<()>;
    /// Updates a file.
    async fn update_file(&self, file: &BrainFile) -> Result<()>;
    /// Soft-deletes (archives) a file.
    async fn delete_file(&self, file_id: &str) -> Result<()>;
    /// Permanently deletes a file.
    async fn hard_delete_file(&self, file_id: &str) -> Result<()>;
    /// Lists archived files archived before the given time.
    async fn list_expired_archived_files(&self, before: DateTime<Utc>) -> Result<Vec<BrainFile>>;
    /// Fetches a file by id.
    async fn get_file(&self, file_id: &str) -> Result<BrainFile>;
    /// Lists the files of a brain.
    async fn list_files(&self, brain_id: &str) -> Result<Vec<BrainFile>>;
    /// Nearest-neighbour search over file embeddings.
    async fn search_by_embedding(
        &self,
        brain_id: &str,
        vec: &[f32],
        limit: i64,
    ) -> Result<Vec<BrainFileWithMeta>>;

    /// Replaces the hashtags of a file.
    async fn set_file_hashtags(&self, file_id: &str, tags: &[String]) -> Result<()>;
    /// Returns the hashtags of a file.
    async fn get_file_hashtags(&self, file_id: &str) -> Result<Vec<String>>;
    /// Lists the distinct hashtags of a brain.
    async fn list_hashtags(&self, brain_id: &str) -> Result<Vec<String>>;

    /// Replaces the outgoing links of a file.
    async fn set_file_links(&self, source_file_id: &str, target_file_ids: &[String]) -> Result<()>;
    /// Returns every link of a brain.
    async fn get_file_links(&self, brain_id: &str) -> Result<Vec<BrainLink>>;

    /// Stores the precomputed graph of a brain.
    async fn save_graph(&self, graph: &BrainGraph) -> Result<()>;
    /// Fetches the precomputed graph of a brain.
    async fn get_graph(&self, brain_id: &str) -> Result<BrainGraph>;

    /// Inserts a dream proposal.
    async fn create_dream_proposal(&self, proposal: &DreamProposal) -> Result<()>;
    /// Fetches a dream proposal by id.
    async fn get_dream_proposal(&self, proposal_id: &str) -> Result<DreamProposal>;
    /// Lists the dream proposals of a brain.
    async fn list_dream_proposals(&self, brain_id: &str) -> Result<Vec<DreamProposal>>;
    /// Resolves a proposal with a new status.
    async fn update_dream_proposal_status(
        &self,
        proposal_id: &str,
        status: DreamProposalStatus,
        resolved_by: &str,
    ) -> Result<()>;
}

/// An agent's knowledge base.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrainRecord {
    /// Brain id.
    pub id: String,
    /// Owning automation id.
    pub automation_id: String,
    /// Embedding provider name.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub embedding_provider: String,
    /// Embedding model id.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub embedding_model: String,
    /// Embedding vector size.
    #[serde(skip_serializing_if = "is_zero_i64")]
    pub embedding_dimension: i64,
    /// Creation time.
    pub created_at: DateTime<Utc>,
    /// Last update time.
    pub updated_at: DateTime<Utc>,
}

/// A markdown document within a brain.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrainFile {
    /// File id.
    pub id: String,
    /// Owning brain id.
    pub brain_id: String,
    /// Title.
    pub title: String,
    /// Markdown content.
    pub content: String,
    /// Embedding vector; never serialized. Empty means none (Go nil).
    #[serde(skip)]
    pub embedding: Vec<f32>,
    /// Semantic cluster id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cluster_id: Option<i64>,
    /// Creation time.
    pub created_at: DateTime<Utc>,
    /// Last update time.
    pub updated_at: DateTime<Utc>,
    /// "agent" or a user UUID.
    pub created_by: String,
}

/// A [`BrainFile`] with extracted metadata for API responses.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrainFileWithMeta {
    /// The file, flattened into the same JSON object.
    #[serde(flatten)]
    pub file: BrainFile,
    /// Hashtags.
    pub hashtags: Vec<String>,
    /// Titles of linked files.
    pub links: Vec<String>,
    /// Relevance score from search.
    #[serde(skip_serializing_if = "is_zero_f64")]
    pub score: f64,
}

/// A `[[link]]` between two brain files.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrainLink {
    /// Linking file id.
    pub source_file_id: String,
    /// Linked file id.
    pub target_file_id: String,
}

/// Precomputed visualization data for a brain.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrainGraph {
    /// Brain id.
    pub brain_id: String,
    /// Semantic clusters.
    pub clusters: Vec<GraphCluster>,
    /// Positioned files.
    pub nodes: Vec<GraphNode>,
    /// Links between files.
    pub links: Vec<BrainLink>,
    /// When the graph was computed.
    pub computed_at: DateTime<Utc>,
}

/// A semantic cluster of brain files.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GraphCluster {
    /// Cluster id.
    pub id: i64,
    /// Display color.
    pub color: String,
    /// Display label.
    pub label: String,
}

/// A positioned brain file in the graph.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GraphNode {
    /// File id.
    pub file_id: String,
    /// File title.
    pub title: String,
    /// X coordinate.
    pub x: f64,
    /// Y coordinate.
    pub y: f64,
    /// Cluster id.
    pub cluster_id: i64,
    /// Hashtags.
    pub hashtags: Vec<String>,
}

/// Lifecycle state of a dream proposal.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DreamProposalStatus {
    /// Awaiting review.
    #[default]
    Pending,
    /// Approved.
    Approved,
    /// Rejected.
    Rejected,
}

impl DreamProposalStatus {
    /// Wire string of the status.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Rejected => "rejected",
        }
    }
}

/// A pending brain reorganization from the dream cycle.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DreamProposal {
    /// Proposal id.
    pub id: String,
    /// Brain id.
    pub brain_id: String,
    /// JSON blob snapshot.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub snapshot: String,
    /// JSON array of [`DreamChange`].
    pub changes: String,
    /// Summary text.
    pub summary: String,
    /// Lifecycle state.
    pub status: DreamProposalStatus,
    /// Creation time.
    pub created_at: DateTime<Utc>,
    /// Resolution time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolved_at: Option<DateTime<Utc>>,
    /// Resolver user id.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub resolved_by: String,
}

/// A single mutation proposed by the dream cycle.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DreamChange {
    /// "create", "edit" or "delete".
    pub action: String,
    /// Target file id.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub file_id: String,
    /// New title.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub new_title: String,
    /// New content.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub new_content: String,
    /// Why the change is proposed.
    pub reason: String,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn file_with_meta_flattens_and_hides_embedding() {
        let meta = BrainFileWithMeta {
            file: BrainFile {
                id: "f".into(),
                embedding: vec![0.1, 0.2],
                cluster_id: Some(3),
                ..Default::default()
            },
            hashtags: vec!["a".into()],
            ..Default::default()
        };
        let v = serde_json::to_value(&meta).unwrap();
        assert_eq!(v["id"], "f");
        assert_eq!(v["cluster_id"], 3);
        assert_eq!(v["hashtags"], json!(["a"]));
        assert_eq!(v["links"], json!([]));
        assert!(v.get("embedding").is_none());
        assert!(v.get("score").is_none());
    }

    #[test]
    fn dream_status_wire_values() {
        let cases = [
            (DreamProposalStatus::Pending, "pending"),
            (DreamProposalStatus::Approved, "approved"),
            (DreamProposalStatus::Rejected, "rejected"),
        ];
        for (status, want) in cases {
            assert_eq!(serde_json::to_value(status).unwrap(), json!(want));
            assert_eq!(status.as_str(), want);
        }
    }

    #[test]
    fn brain_record_omits_empty_embedding_fields() {
        let v = serde_json::to_value(BrainRecord::default()).unwrap();
        let obj = v.as_object().unwrap();
        for key in [
            "embedding_provider",
            "embedding_model",
            "embedding_dimension",
        ] {
            assert!(!obj.contains_key(key), "{key}");
        }
    }
}
