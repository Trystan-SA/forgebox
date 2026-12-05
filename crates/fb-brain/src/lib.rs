//! Per-automation knowledge base: markdown files with hashtags and `[[links]]`,
//! embeddings, a precomputed cluster graph and the "dream" consolidation step.

pub mod clusterer;
pub mod dreamer;
pub mod embedder;
mod gorand;
mod gorand_table;
pub mod graph;
pub mod parser;
pub mod service;

pub use clusterer::{CLUSTER_COLORS, assign_clusters, project_2d};
pub use dreamer::Dreamer;
pub use embedder::{Embedder, MockEmbedder, OpenAiEmbedder};
pub use graph::circle_place;
pub use parser::{extract_hashtags, extract_links};
pub use service::{ARCHIVE_RETENTION, Service, TitleResolver};

/// Failures of brain operations. Each variant carries the step that failed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The brain store failed.
    #[error("{context}: {source}")]
    Store {
        /// Failed step.
        context: &'static str,
        /// Store error.
        #[source]
        source: fb_sdk::Error,
    },
    /// The embedder failed.
    #[error("{context}: {source}")]
    Embed {
        /// Failed step.
        context: &'static str,
        /// Embedder error.
        #[source]
        source: fb_sdk::Error,
    },
    /// The LLM provider failed.
    #[error("{context}: {source}")]
    Llm {
        /// Failed step.
        context: &'static str,
        /// Provider error.
        #[source]
        source: fb_sdk::Error,
    },
    /// JSON encoding or decoding failed.
    #[error("{context}: {source}")]
    Json {
        /// Failed step.
        context: &'static str,
        /// JSON error.
        #[source]
        source: serde_json::Error,
    },
    /// A link-reference pattern could not be compiled.
    #[error("compile link pattern: {0}")]
    Pattern(#[from] regex::Error),
    /// A retention duration is too large to convert.
    #[error("retention out of range: {0}")]
    Retention(String),
    /// Updating a linking sibling failed while purging.
    #[error("update sibling {file_id}: {source}")]
    Sibling {
        /// Sibling file id.
        file_id: String,
        /// Underlying error.
        #[source]
        source: Box<Error>,
    },
    /// An error passed through unchanged from the store or embedder.
    #[error(transparent)]
    Sdk(#[from] fb_sdk::Error),
}

/// Result alias of this crate.
pub type Result<T, E = Error> = std::result::Result<T, E>;
