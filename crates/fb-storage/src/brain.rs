//! Brain storage: brains, files with pgvector embeddings, hashtags, links,
//! the precomputed graph and dream proposals (port of `brain.go`).
//!
//! Columns of type `vector` and `jsonb` are written and read through their
//! text form (`$n::text::vector`, `$n::text::jsonb`, `col::text`), because
//! the SDK records carry them as strings and no pgvector crate is needed.

use std::collections::HashMap;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use fb_sdk::{
    BrainFile, BrainFileWithMeta, BrainGraph, BrainLink, BrainRecord, BrainStore, DreamProposal,
    DreamProposalStatus,
};
use sqlx::postgres::PgRow;

use crate::codec::{decode_list, narrow, parse_dream_status, vector_literal};
use crate::error::{Error, Result};
use crate::rows::{get, opt_time, require, text};
use crate::store::PgStore;

const BRAIN_COLUMNS: &str = "id, automation_id, embedding_provider, embedding_model, embedding_dimension, created_at, updated_at";
const FILE_COLUMNS: &str =
    "id, brain_id, title, content, cluster_id, created_at, updated_at, created_by";

fn brain_row(row: &PgRow) -> Result<BrainRecord> {
    const C: &str = "scan brain";
    Ok(BrainRecord {
        id: get(row, "id", C)?,
        automation_id: get(row, "automation_id", C)?,
        embedding_provider: get(row, "embedding_provider", C)?,
        embedding_model: get(row, "embedding_model", C)?,
        embedding_dimension: i64::from(get::<i32>(row, "embedding_dimension", C)?),
        created_at: get(row, "created_at", C)?,
        updated_at: get(row, "updated_at", C)?,
    })
}

fn file_row(row: &PgRow) -> Result<BrainFile> {
    const C: &str = "scan brain file";
    Ok(BrainFile {
        id: get(row, "id", C)?,
        brain_id: get(row, "brain_id", C)?,
        title: get(row, "title", C)?,
        content: get(row, "content", C)?,
        embedding: Vec::new(),
        cluster_id: get::<Option<i32>>(row, "cluster_id", C)?.map(i64::from),
        created_at: get(row, "created_at", C)?,
        updated_at: get(row, "updated_at", C)?,
        created_by: get(row, "created_by", C)?,
    })
}

/// `None` (SQL NULL) when the file has no embedding.
fn embedding_param(file: &BrainFile) -> Result<Option<String>> {
    if file.embedding.is_empty() {
        Ok(None)
    } else {
        vector_literal(&file.embedding).map(Some)
    }
}

fn cluster_param(file: &BrainFile) -> Result<Option<i32>> {
    file.cluster_id.map(|c| narrow("cluster_id", c)).transpose()
}

fn proposal_row(row: &PgRow) -> Result<DreamProposal> {
    const C: &str = "scan dream proposal";
    Ok(DreamProposal {
        id: get(row, "id", C)?,
        brain_id: get(row, "brain_id", C)?,
        snapshot: text(row, "snapshot", C)?,
        changes: text(row, "changes", C)?,
        summary: get(row, "summary", C)?,
        status: parse_dream_status(&get::<String>(row, "status", C)?)?,
        created_at: get(row, "created_at", C)?,
        resolved_at: opt_time(row, "resolved_at", C)?,
        resolved_by: text(row, "resolved_by", C)?,
    })
}

impl PgStore {
    /// Updates the embedding configuration of a brain, stamping `updated_at`
    /// with now, and returns the stored record.
    pub async fn modify_brain(&self, brain: &BrainRecord) -> Result<BrainRecord> {
        let mut stored = brain.clone();
        stored.updated_at = Utc::now();
        let dimension = narrow("embedding_dimension", stored.embedding_dimension)?;
        sqlx::query(
            "UPDATE brains SET embedding_provider=$1, embedding_model=$2, embedding_dimension=$3, updated_at=$4 WHERE id=$5",
        )
        .bind(&stored.embedding_provider)
        .bind(&stored.embedding_model)
        .bind(dimension)
        .bind(stored.updated_at)
        .bind(&stored.id)
        .execute(&self.pool)
        .await
        .map_err(Error::query("update brain"))?;
        Ok(stored)
    }

    /// Updates title, content, embedding and cluster of a file, stamping
    /// `updated_at` with now, and returns the stored record.
    pub async fn modify_file(&self, file: &BrainFile) -> Result<BrainFile> {
        let mut stored = file.clone();
        stored.updated_at = Utc::now();
        let embedding = embedding_param(&stored)?;
        let cluster = cluster_param(&stored)?;
        sqlx::query(
            "UPDATE brain_files SET title=$1, content=$2, embedding=$3::text::vector, cluster_id=$4, updated_at=$5 WHERE id=$6",
        )
        .bind(&stored.title)
        .bind(&stored.content)
        .bind(embedding)
        .bind(cluster)
        .bind(stored.updated_at)
        .bind(&stored.id)
        .execute(&self.pool)
        .await
        .map_err(Error::query("update brain file"))?;
        Ok(stored)
    }

    /// Converts `[[link]]` titles to file ids within a brain. Titles with no
    /// active file are absent from the result.
    pub async fn resolve_file_ids_by_title(
        &self,
        brain_id: &str,
        titles: &[String],
    ) -> Result<HashMap<String, String>> {
        if titles.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = sqlx::query(
            "SELECT id, title FROM brain_files WHERE brain_id = $1 AND deleted_at IS NULL AND title = ANY($2)",
        )
        .bind(brain_id)
        .bind(titles)
        .fetch_all(&self.pool)
        .await
        .map_err(Error::query("resolve file ids by title"))?;
        rows.iter()
            .map(|row| {
                let id: String = get(row, "id", "scan brain file id")?;
                let title: String = get(row, "title", "scan brain file id")?;
                Ok((title, id))
            })
            .collect()
    }
}

#[async_trait]
impl BrainStore for PgStore {
    async fn create_brain(&self, brain: &BrainRecord) -> fb_sdk::Result<()> {
        let dimension = narrow("embedding_dimension", brain.embedding_dimension)?;
        sqlx::query(
            "INSERT INTO brains (id, automation_id, embedding_provider, embedding_model, embedding_dimension, created_at, updated_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(&brain.id)
        .bind(&brain.automation_id)
        .bind(&brain.embedding_provider)
        .bind(&brain.embedding_model)
        .bind(dimension)
        .bind(brain.created_at)
        .bind(brain.updated_at)
        .execute(&self.pool)
        .await
        .map_err(Error::query("create brain"))?;
        Ok(())
    }

    async fn get_brain(&self, id: &str) -> fb_sdk::Result<BrainRecord> {
        let row = sqlx::query(crate::rows::trusted(&format!(
            "SELECT {BRAIN_COLUMNS} FROM brains WHERE id = $1"
        )))
        .bind(id)
        .fetch_optional(&self.pool)
        .await
        .map_err(Error::query("get brain"))?;
        Ok(brain_row(&require(row, "brain")?)?)
    }

    async fn get_brain_by_automation(&self, automation_id: &str) -> fb_sdk::Result<BrainRecord> {
        let row = sqlx::query(crate::rows::trusted(&format!(
            "SELECT {BRAIN_COLUMNS} FROM brains WHERE automation_id = $1"
        )))
        .bind(automation_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(Error::query("get brain by automation"))?;
        Ok(brain_row(&require(row, "brain")?)?)
    }

    async fn update_brain(&self, brain: &BrainRecord) -> fb_sdk::Result<()> {
        self.modify_brain(brain).await?;
        Ok(())
    }

    async fn delete_brain(&self, id: &str) -> fb_sdk::Result<()> {
        sqlx::query("DELETE FROM brains WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(Error::query("delete brain"))?;
        Ok(())
    }

    async fn create_file(&self, file: &BrainFile) -> fb_sdk::Result<()> {
        let embedding = embedding_param(file)?;
        let cluster = cluster_param(file)?;
        sqlx::query(
            "INSERT INTO brain_files (id, brain_id, title, content, embedding, cluster_id, created_at, updated_at, created_by)
             VALUES ($1, $2, $3, $4, $5::text::vector, $6, $7, $8, $9)",
        )
        .bind(&file.id)
        .bind(&file.brain_id)
        .bind(&file.title)
        .bind(&file.content)
        .bind(embedding)
        .bind(cluster)
        .bind(file.created_at)
        .bind(file.updated_at)
        .bind(&file.created_by)
        .execute(&self.pool)
        .await
        .map_err(Error::query("create brain file"))?;
        Ok(())
    }

    async fn update_file(&self, file: &BrainFile) -> fb_sdk::Result<()> {
        self.modify_file(file).await?;
        Ok(())
    }

    /// Soft delete: sets `deleted_at` on a file that is not already archived.
    async fn delete_file(&self, file_id: &str) -> fb_sdk::Result<()> {
        sqlx::query(
            "UPDATE brain_files SET deleted_at = NOW() WHERE id = $1 AND deleted_at IS NULL",
        )
        .bind(file_id)
        .execute(&self.pool)
        .await
        .map_err(Error::query("archive brain file"))?;
        Ok(())
    }

    async fn hard_delete_file(&self, file_id: &str) -> fb_sdk::Result<()> {
        sqlx::query("DELETE FROM brain_files WHERE id = $1")
            .bind(file_id)
            .execute(&self.pool)
            .await
            .map_err(Error::query("delete brain file"))?;
        Ok(())
    }

    async fn list_expired_archived_files(
        &self,
        before: DateTime<Utc>,
    ) -> fb_sdk::Result<Vec<BrainFile>> {
        let rows = sqlx::query(crate::rows::trusted(&format!(
            "SELECT {FILE_COLUMNS} FROM brain_files WHERE deleted_at IS NOT NULL AND deleted_at < $1 ORDER BY deleted_at"
        )))
        .bind(before)
        .fetch_all(&self.pool)
        .await
        .map_err(Error::query("list expired archived files"))?;
        Ok(rows.iter().map(file_row).collect::<Result<_>>()?)
    }

    async fn get_file(&self, file_id: &str) -> fb_sdk::Result<BrainFile> {
        let row = sqlx::query(crate::rows::trusted(&format!(
            "SELECT {FILE_COLUMNS} FROM brain_files WHERE id = $1 AND deleted_at IS NULL"
        )))
        .bind(file_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(Error::query("get brain file"))?;
        Ok(file_row(&require(row, "brain file")?)?)
    }

    async fn list_files(&self, brain_id: &str) -> fb_sdk::Result<Vec<BrainFile>> {
        let rows = sqlx::query(crate::rows::trusted(&format!(
            "SELECT {FILE_COLUMNS} FROM brain_files WHERE brain_id = $1 AND deleted_at IS NULL ORDER BY created_at"
        )))
        .bind(brain_id)
        .fetch_all(&self.pool)
        .await
        .map_err(Error::query("list brain files"))?;
        Ok(rows.iter().map(file_row).collect::<Result<_>>()?)
    }

    async fn search_by_embedding(
        &self,
        brain_id: &str,
        vec: &[f32],
        limit: i64,
    ) -> fb_sdk::Result<Vec<BrainFileWithMeta>> {
        let literal = vector_literal(vec)?;
        let rows = sqlx::query(
            "SELECT f.id, f.brain_id, f.title, f.content, f.cluster_id, f.created_at, f.updated_at, f.created_by,
                    1 - (f.embedding <=> $1::text::vector) AS score
             FROM brain_files f
             WHERE f.brain_id = $2 AND f.embedding IS NOT NULL AND f.deleted_at IS NULL
             ORDER BY f.embedding <=> $1::text::vector
             LIMIT $3",
        )
        .bind(literal)
        .bind(brain_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await
        .map_err(Error::query("search by embedding"))?;
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            out.push(BrainFileWithMeta {
                file: file_row(row)?,
                score: get(row, "score", "scan brain file score")?,
                ..BrainFileWithMeta::default()
            });
        }
        Ok(out)
    }

    async fn set_file_hashtags(&self, file_id: &str, tags: &[String]) -> fb_sdk::Result<()> {
        const C: &str = "set file hashtags";
        let mut tx = self.pool.begin().await.map_err(Error::query(C))?;
        sqlx::query("DELETE FROM brain_hashtags WHERE file_id = $1")
            .bind(file_id)
            .execute(&mut *tx)
            .await
            .map_err(Error::query(C))?;
        for tag in tags {
            sqlx::query(
                "INSERT INTO brain_hashtags (file_id, tag) VALUES ($1, $2) ON CONFLICT DO NOTHING",
            )
            .bind(file_id)
            .bind(tag)
            .execute(&mut *tx)
            .await
            .map_err(Error::query(C))?;
        }
        tx.commit().await.map_err(Error::query(C))?;
        Ok(())
    }

    async fn get_file_hashtags(&self, file_id: &str) -> fb_sdk::Result<Vec<String>> {
        let rows = sqlx::query("SELECT tag FROM brain_hashtags WHERE file_id = $1 ORDER BY tag")
            .bind(file_id)
            .fetch_all(&self.pool)
            .await
            .map_err(Error::query("get file hashtags"))?;
        Ok(rows
            .iter()
            .map(|r| get(r, "tag", "scan hashtag"))
            .collect::<Result<_>>()?)
    }

    async fn list_hashtags(&self, brain_id: &str) -> fb_sdk::Result<Vec<String>> {
        let rows = sqlx::query(
            "SELECT DISTINCT h.tag FROM brain_hashtags h
             JOIN brain_files f ON f.id = h.file_id
             WHERE f.brain_id = $1 AND f.deleted_at IS NULL
             ORDER BY h.tag",
        )
        .bind(brain_id)
        .fetch_all(&self.pool)
        .await
        .map_err(Error::query("list hashtags"))?;
        Ok(rows
            .iter()
            .map(|r| get(r, "tag", "scan hashtag"))
            .collect::<Result<_>>()?)
    }

    async fn set_file_links(
        &self,
        source_file_id: &str,
        target_file_ids: &[String],
    ) -> fb_sdk::Result<()> {
        const C: &str = "set file links";
        let mut tx = self.pool.begin().await.map_err(Error::query(C))?;
        sqlx::query("DELETE FROM brain_links WHERE source_file_id = $1")
            .bind(source_file_id)
            .execute(&mut *tx)
            .await
            .map_err(Error::query(C))?;
        for target in target_file_ids {
            sqlx::query(
                "INSERT INTO brain_links (source_file_id, target_file_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
            )
            .bind(source_file_id)
            .bind(target)
            .execute(&mut *tx)
            .await
            .map_err(Error::query(C))?;
        }
        tx.commit().await.map_err(Error::query(C))?;
        Ok(())
    }

    async fn get_file_links(&self, brain_id: &str) -> fb_sdk::Result<Vec<BrainLink>> {
        const C: &str = "scan brain link";
        let rows = sqlx::query(
            "SELECT l.source_file_id, l.target_file_id FROM brain_links l
             JOIN brain_files f ON f.id = l.source_file_id
             JOIN brain_files t ON t.id = l.target_file_id
             WHERE f.brain_id = $1 AND f.deleted_at IS NULL AND t.deleted_at IS NULL",
        )
        .bind(brain_id)
        .fetch_all(&self.pool)
        .await
        .map_err(Error::query("get file links"))?;
        Ok(rows
            .iter()
            .map(|r| {
                Ok(BrainLink {
                    source_file_id: get(r, "source_file_id", C)?,
                    target_file_id: get(r, "target_file_id", C)?,
                })
            })
            .collect::<Result<_>>()?)
    }

    async fn save_graph(&self, graph: &BrainGraph) -> fb_sdk::Result<()> {
        let clusters =
            serde_json::to_string(&graph.clusters).map_err(Error::json("marshal clusters"))?;
        let nodes = serde_json::to_string(&graph.nodes).map_err(Error::json("marshal nodes"))?;
        sqlx::query(
            "INSERT INTO brain_graph (brain_id, clusters, nodes, computed_at)
             VALUES ($1, $2::text::jsonb, $3::text::jsonb, $4)
             ON CONFLICT (brain_id) DO UPDATE SET clusters=EXCLUDED.clusters, nodes=EXCLUDED.nodes, computed_at=EXCLUDED.computed_at",
        )
        .bind(&graph.brain_id)
        .bind(clusters)
        .bind(nodes)
        .bind(graph.computed_at)
        .execute(&self.pool)
        .await
        .map_err(Error::query("save graph"))?;
        Ok(())
    }

    async fn get_graph(&self, brain_id: &str) -> fb_sdk::Result<BrainGraph> {
        const C: &str = "scan brain graph";
        let row = sqlx::query(
            "SELECT brain_id, clusters::text AS clusters, nodes::text AS nodes, computed_at FROM brain_graph WHERE brain_id = $1",
        )
        .bind(brain_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(Error::query("get graph"))?;
        let row = require(row, "brain graph")?;
        let clusters: String = get(&row, "clusters", C)?;
        let nodes: String = get(&row, "nodes", C)?;
        let links = self
            .get_file_links(brain_id)
            .await
            .map_err(|e| fb_sdk::Error::wrap(format!("get links: {e}"), e))?;
        Ok(BrainGraph {
            brain_id: get(&row, "brain_id", C)?,
            clusters: decode_list("unmarshal clusters", Some(&clusters))?,
            nodes: decode_list("unmarshal nodes", Some(&nodes))?,
            links,
            computed_at: get(&row, "computed_at", C)?,
        })
    }

    async fn create_dream_proposal(&self, p: &DreamProposal) -> fb_sdk::Result<()> {
        sqlx::query(
            "INSERT INTO dream_proposals (id, brain_id, snapshot, changes, summary, status, created_at)
             VALUES ($1, $2, $3::text::jsonb, $4::text::jsonb, $5, $6, $7)",
        )
        .bind(&p.id)
        .bind(&p.brain_id)
        .bind(&p.snapshot)
        .bind(&p.changes)
        .bind(&p.summary)
        .bind(p.status.as_str())
        .bind(p.created_at)
        .execute(&self.pool)
        .await
        .map_err(Error::query("create dream proposal"))?;
        Ok(())
    }

    async fn get_dream_proposal(&self, proposal_id: &str) -> fb_sdk::Result<DreamProposal> {
        let row = sqlx::query(
            "SELECT id, brain_id, snapshot::text AS snapshot, changes::text AS changes, summary, status, created_at, resolved_at, resolved_by
             FROM dream_proposals WHERE id = $1",
        )
        .bind(proposal_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(Error::query("get dream proposal"))?;
        Ok(proposal_row(&require(row, "dream proposal")?)?)
    }

    /// Newest first. `snapshot` and `changes` are left empty, as in Go.
    async fn list_dream_proposals(&self, brain_id: &str) -> fb_sdk::Result<Vec<DreamProposal>> {
        let rows = sqlx::query(
            "SELECT id, brain_id, summary, status, created_at, resolved_at, resolved_by
             FROM dream_proposals WHERE brain_id = $1 ORDER BY created_at DESC",
        )
        .bind(brain_id)
        .fetch_all(&self.pool)
        .await
        .map_err(Error::query("list dream proposals"))?;
        Ok(rows
            .iter()
            .map(proposal_row_summary)
            .collect::<Result<_>>()?)
    }

    async fn update_dream_proposal_status(
        &self,
        proposal_id: &str,
        status: DreamProposalStatus,
        resolved_by: &str,
    ) -> fb_sdk::Result<()> {
        sqlx::query(
            "UPDATE dream_proposals SET status=$1, resolved_at=$2, resolved_by=$3 WHERE id=$4",
        )
        .bind(status.as_str())
        .bind(Utc::now())
        .bind(resolved_by)
        .bind(proposal_id)
        .execute(&self.pool)
        .await
        .map_err(Error::query("update dream proposal status"))?;
        Ok(())
    }
}

fn proposal_row_summary(row: &PgRow) -> Result<DreamProposal> {
    const C: &str = "scan dream proposal";
    Ok(DreamProposal {
        id: get(row, "id", C)?,
        brain_id: get(row, "brain_id", C)?,
        summary: get(row, "summary", C)?,
        status: parse_dream_status(&get::<String>(row, "status", C)?)?,
        created_at: get(row, "created_at", C)?,
        resolved_at: opt_time(row, "resolved_at", C)?,
        resolved_by: text(row, "resolved_by", C)?,
        ..DreamProposal::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_embedding_is_sql_null() {
        let file = BrainFile::default();
        assert_eq!(embedding_param(&file).unwrap(), None);
        let file = BrainFile {
            embedding: vec![1.0, 2.5],
            ..BrainFile::default()
        };
        assert_eq!(embedding_param(&file).unwrap().as_deref(), Some("[1,2.5]"));
    }

    #[test]
    fn cluster_must_fit_integer() {
        let file = BrainFile {
            cluster_id: Some(i64::MAX),
            ..BrainFile::default()
        };
        assert!(cluster_param(&file).is_err());
        let file = BrainFile {
            cluster_id: Some(4),
            ..BrainFile::default()
        };
        assert_eq!(cluster_param(&file).unwrap(), Some(4));
    }

    #[test]
    fn graph_columns_accept_go_null_arrays() {
        use fb_sdk::GraphCluster;
        let none: Vec<GraphCluster> = decode_list("c", Some("null")).unwrap();
        assert!(none.is_empty());
        let some: Vec<GraphCluster> =
            decode_list("c", Some(r##"[{"id":1,"color":"#fff","label":"a"}]"##)).unwrap();
        assert_eq!(some[0].id, 1);
    }
}
