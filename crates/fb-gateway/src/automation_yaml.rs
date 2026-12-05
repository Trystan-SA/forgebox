//! Port of `internal/gateway/automation_yaml.go`: renders a stored
//! automation as the YAML document a human reads or reviews.

use fb_sdk::AutomationRecord;
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::http::nullable;
use crate::yaml::{self, Node};

/// Failure to render an automation.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The stored `nodes` JSON is not a list of nodes.
    #[error("parse nodes: {0}")]
    Nodes(#[source] serde_json::Error),
    /// The stored `edges` JSON is not a list of edges.
    #[error("parse edges: {0}")]
    Edges(#[source] serde_json::Error),
}

#[derive(Debug, Default, Deserialize)]
struct FlowNode {
    #[serde(default, deserialize_with = "nullable")]
    id: String,
    #[serde(default, rename = "type", deserialize_with = "nullable")]
    node_type: String,
    #[serde(default, deserialize_with = "nullable")]
    position: Map<String, Value>,
    #[serde(default, deserialize_with = "nullable")]
    data: Map<String, Value>,
}

#[derive(Debug, Default, Deserialize)]
struct FlowEdge {
    #[serde(default, deserialize_with = "nullable")]
    source: String,
    #[serde(default, deserialize_with = "nullable")]
    target: String,
    #[serde(default, rename = "sourceHandle", deserialize_with = "nullable")]
    source_handle: String,
    #[serde(default, rename = "targetHandle", deserialize_with = "nullable")]
    target_handle: String,
}

fn parse_list<T: for<'de> Deserialize<'de>>(raw: &str) -> Result<Vec<T>, serde_json::Error> {
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    Ok(
        Option::<Vec<T>>::deserialize(&mut serde_json::Deserializer::from_str(raw))?
            .unwrap_or_default(),
    )
}

/// `[x, y]` of a node position, or `None` when neither coordinate is a number.
fn position_xy(position: &Map<String, Value>) -> Option<Vec<i64>> {
    let x = position.get("x").and_then(Value::as_f64);
    let y = position.get("y").and_then(Value::as_f64);
    if x.is_none() && y.is_none() {
        return None;
    }
    // Go converts with `int(x)`: truncation toward zero.
    Some(vec![x.unwrap_or(0.0) as i64, y.unwrap_or(0.0) as i64])
}

fn trigger_from_node(node: &FlowNode) -> Vec<(String, Node)> {
    let mut out = Vec::new();
    if let Some(Value::String(cron)) = node.data.get("cron")
        && !cron.is_empty()
    {
        out.push(("cron".to_owned(), Node::Str(cron.clone())));
    }
    let trigger_type = match node.data.get("triggerType") {
        Some(Value::String(t)) if !t.is_empty() => t.clone(),
        _ => "manual".to_owned(),
    };
    out.push(("type".to_owned(), Node::Str(trigger_type)));
    yaml::sort_keys(&mut out);
    out
}

/// Renders `automation` as YAML (`GET /api/v1/automations/{id}/yaml`).
pub fn automation_to_yaml(automation: &AutomationRecord) -> Result<String, Error> {
    let nodes: Vec<FlowNode> = parse_list(&automation.nodes).map_err(Error::Nodes)?;

    let mut doc: Vec<(String, Node)> = vec![("name".into(), Node::Str(automation.name.clone()))];
    if !automation.description.is_empty() {
        doc.push((
            "description".into(),
            Node::Str(automation.description.clone()),
        ));
    }
    doc.push(("sharing".into(), Node::Str(automation.sharing.clone())));
    doc.push(("enabled".into(), Node::Bool(automation.enabled)));
    if let Some(trigger) = nodes.iter().find(|n| n.node_type == "trigger") {
        doc.push(("trigger".into(), Node::Map(trigger_from_node(trigger))));
    }

    let node_docs = nodes
        .iter()
        .map(|n| {
            let mut entry = vec![
                ("id".to_owned(), Node::Str(n.id.clone())),
                ("type".to_owned(), Node::Str(n.node_type.clone())),
            ];
            if let Some(xy) = position_xy(&n.position) {
                entry.push(("position".to_owned(), Node::FlowInts(xy)));
            }
            if !n.data.is_empty() {
                entry.push((
                    "data".to_owned(),
                    Node::from_json(&Value::Object(n.data.clone())),
                ));
            }
            Node::Map(entry)
        })
        .collect();
    doc.push(("nodes".into(), Node::Seq(node_docs)));

    let edges: Vec<FlowEdge> = parse_list(&automation.edges).map_err(Error::Edges)?;
    let edge_docs = edges
        .iter()
        .map(|e| {
            let mut entry = vec![
                ("from".to_owned(), Node::Str(e.source.clone())),
                ("to".to_owned(), Node::Str(e.target.clone())),
            ];
            if !e.source_handle.is_empty() {
                entry.push((
                    "sourceHandle".to_owned(),
                    Node::Str(e.source_handle.clone()),
                ));
            }
            if !e.target_handle.is_empty() {
                entry.push((
                    "targetHandle".to_owned(),
                    Node::Str(e.target_handle.clone()),
                ));
            }
            Node::Map(entry)
        })
        .collect();
    doc.push(("edges".into(), Node::Seq(edge_docs)));

    Ok(yaml::to_string(&doc))
}
