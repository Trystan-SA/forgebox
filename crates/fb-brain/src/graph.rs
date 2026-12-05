//! Graph computation: clustering, 2D layout and fallback circle placement.

use std::collections::BTreeMap;

use chrono::Utc;
use fb_sdk::{BrainFile, BrainGraph, GraphCluster, GraphNode};

use crate::clusterer::{CLUSTER_COLORS, assign_clusters, project_2d};
use crate::parser::extract_hashtags;
use crate::service::Service;
use crate::{Error, Result};

const CANVAS_CENTER_X: f64 = 500.0;
const CANVAS_CENTER_Y: f64 = 400.0;
const FALLBACK_RADIUS: f64 = 250.0;

impl Service {
    /// Builds and persists the visualization graph for a brain. Files with
    /// embeddings are clustered (k-means) and projected to 2D; files without
    /// are placed on a fallback circle so they remain visible.
    pub async fn compute_graph(&self, brain_id: &str) -> Result<BrainGraph> {
        let files = self
            .store
            .list_files(brain_id)
            .await
            .map_err(|source| Error::Store {
                context: "list files",
                source,
            })?;

        let file_tags: BTreeMap<&str, Vec<String>> = files
            .iter()
            .map(|f| (f.id.as_str(), extract_hashtags(&f.content)))
            .collect();

        let (emb_files, no_emb_files): (Vec<&BrainFile>, Vec<&BrainFile>) =
            files.iter().partition(|f| !f.embedding.is_empty());
        let embeddings: Vec<Vec<f32>> = emb_files.iter().map(|f| f.embedding.clone()).collect();

        let mut clusters = Vec::new();
        let mut nodes = Vec::new();

        if emb_files.len() >= 3 {
            let k = (emb_files.len() / 2).clamp(2, CLUSTER_COLORS.len());

            let assignments = assign_clusters(&embeddings, k);
            let points = project_2d(&embeddings);

            let mut tag_freq: BTreeMap<usize, BTreeMap<&str, usize>> = BTreeMap::new();
            for (i, &c) in assignments.iter().enumerate() {
                let freq = tag_freq.entry(c).or_default();
                if let Some(tags) = file_tags.get(emb_files[i].id.as_str()) {
                    for t in tags {
                        *freq.entry(t.as_str()).or_insert(0) += 1;
                    }
                }
            }

            for (c, freq) in &tag_freq {
                clusters.push(GraphCluster {
                    id: *c as i64,
                    color: CLUSTER_COLORS[c % CLUSTER_COLORS.len()].to_owned(),
                    label: top_tag(freq),
                });
            }

            for (i, f) in emb_files.iter().enumerate() {
                nodes.push(GraphNode {
                    file_id: f.id.clone(),
                    title: f.title.clone(),
                    x: points[i][0],
                    y: points[i][1],
                    cluster_id: assignments[i] as i64,
                    hashtags: file_tags.get(f.id.as_str()).cloned().unwrap_or_default(),
                });
            }
        } else {
            if !files.is_empty() {
                clusters.push(GraphCluster {
                    id: 0,
                    color: CLUSTER_COLORS[0].to_owned(),
                    label: String::new(),
                });
            }
            nodes.extend(circle_place(&emb_files, &file_tags, FALLBACK_RADIUS * 0.6));
        }

        if !no_emb_files.is_empty() {
            nodes.extend(circle_place(&no_emb_files, &file_tags, FALLBACK_RADIUS));
        }

        let links = self
            .store
            .get_file_links(brain_id)
            .await
            .map_err(|source| Error::Store {
                context: "get links",
                source,
            })?;

        let graph = BrainGraph {
            brain_id: brain_id.to_owned(),
            clusters,
            nodes,
            links,
            computed_at: Utc::now(),
        };

        self.store
            .save_graph(&graph)
            .await
            .map_err(|source| Error::Store {
                context: "save graph",
                source,
            })?;
        Ok(graph)
    }
}

/// Lays files out on a circle around the canvas center.
pub fn circle_place(
    files: &[&BrainFile],
    tags: &BTreeMap<&str, Vec<String>>,
    radius: f64,
) -> Vec<GraphNode> {
    let n = files.len();
    files
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let angle = 2.0 * std::f64::consts::PI * i as f64 / n as f64;
            GraphNode {
                file_id: f.id.clone(),
                title: f.title.clone(),
                x: CANVAS_CENTER_X + radius * angle.cos(),
                y: CANVAS_CENTER_Y + radius * angle.sin(),
                cluster_id: 0,
                hashtags: tags.get(f.id.as_str()).cloned().unwrap_or_default(),
            }
        })
        .collect()
}

#[cfg(test)]
pub(crate) fn top_tag_for_test(freq: &BTreeMap<&str, usize>) -> String {
    top_tag(freq)
}

/// Most frequent hashtag (ties broken by the smaller tag), or "" if empty.
fn top_tag(freq: &BTreeMap<&str, usize>) -> String {
    let mut best = "";
    let mut best_n = 0;
    for (&tag, &n) in freq {
        if n > best_n || (n == best_n && tag < best) {
            best = tag;
            best_n = n;
        }
    }
    best.to_owned()
}
