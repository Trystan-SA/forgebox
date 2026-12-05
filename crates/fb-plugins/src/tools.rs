//! Host-side built-in tool definitions sent to the LLM.
//!
//! Execution happens inside the VM (`fb-agent`); these only carry the schema.

use std::sync::Arc;

use async_trait::async_trait;
use fb_sdk::{Plugin, ToolExecResult, ToolPlugin, ToolSchema};
use serde_json::{Map, Value, json};

/// A host-side tool definition.
#[derive(Debug, Clone)]
pub(crate) struct BuiltinTool {
    pub(crate) name: String,
    pub(crate) desc: String,
    pub(crate) schema: Map<String, Value>,
    pub(crate) destructive: bool,
}

fn string_prop(desc: &str) -> Value {
    json!({"type": "string", "description": desc})
}

fn object_schema(props: Value, required: &[&str]) -> Map<String, Value> {
    let mut s = Map::new();
    s.insert("type".into(), json!("object"));
    s.insert("properties".into(), props);
    if !required.is_empty() {
        s.insert("required".into(), json!(required));
    }
    s
}

fn tool(name: &str, desc: &str, schema: Map<String, Value>) -> BuiltinTool {
    BuiltinTool {
        name: name.into(),
        desc: desc.into(),
        schema,
        destructive: false,
    }
}

fn destructive(mut t: BuiltinTool) -> BuiltinTool {
    t.destructive = true;
    t
}

/// The 15 built-in tool definitions, in Go registration order.
pub(crate) fn builtin_tools() -> Vec<BuiltinTool> {
    vec![
        tool(
            "bash",
            "Execute a shell command inside the task VM.",
            object_schema(
                json!({"command": string_prop("The shell command to run.")}),
                &["command"],
            ),
        ),
        tool(
            "file_read",
            "Read a file from the task VM filesystem.",
            object_schema(
                json!({"path": string_prop("Absolute path of the file to read.")}),
                &["path"],
            ),
        ),
        tool(
            "file_write",
            "Write a file in the task VM filesystem, replacing existing content.",
            object_schema(
                json!({
                    "path": string_prop("Absolute path of the file to write."),
                    "content": string_prop("Full file contents to write."),
                }),
                &["path", "content"],
            ),
        ),
        tool(
            "file_edit",
            "Edit a file via exact string replacement.",
            object_schema(
                json!({
                    "path": string_prop("Absolute path of the file to edit."),
                    "old_string": string_prop("Existing text to replace; must match exactly once."),
                    "new_string": string_prop("Replacement text."),
                }),
                &["path", "old_string", "new_string"],
            ),
        ),
        tool(
            "glob",
            "Find files matching a glob pattern.",
            object_schema(
                json!({"pattern": string_prop("Glob pattern, e.g. **/*.go.")}),
                &["pattern"],
            ),
        ),
        tool(
            "grep",
            "Search file contents for a pattern.",
            object_schema(
                json!({
                    "pattern": string_prop("Regular expression to search for."),
                    "path": string_prop("Optional path or glob to scope the search."),
                }),
                &["pattern"],
            ),
        ),
        tool(
            "web_fetch",
            "Fetch a URL and return its body as text.",
            object_schema(
                json!({"url": string_prop("Absolute http(s) URL to fetch.")}),
                &["url"],
            ),
        ),
        tool(
            "brain",
            "Search, read, and write to your persistent memory. Actions: search (query your memory), read (get a specific file), write (create or update a file), list (list all files), delete (remove a file).",
            object_schema(
                json!({
                    "action": {
                        "type": "string",
                        "enum": ["search", "read", "write", "list", "delete"],
                        "description": "Memory operation to perform.",
                    },
                    "query": string_prop("Search query (action=search)."),
                    "path": string_prop("File path (action=read|write|delete)."),
                    "content": string_prop("File contents (action=write)."),
                }),
                &["action"],
            ),
        ),
        tool(
            "list_agents",
            "List ForgeBox agents visible to the calling user. Optional filter by sharing scope.",
            object_schema(
                json!({
                    "sharing": {
                        "type": "string",
                        "enum": ["personal", "team", "org"],
                        "description": "Optional filter by sharing scope.",
                    },
                }),
                &[],
            ),
        ),
        tool(
            "get_agent",
            "Return the full record for one ForgeBox agent by id.",
            object_schema(json!({"id": string_prop("Agent id.")}), &["id"]),
        ),
        tool(
            "create_agent",
            "Create a new ForgeBox agent. Required: name. Optional: description, system_prompt, provider, model, tools (JSON-encoded array of tool names), sharing (personal|team|org), team_id.",
            object_schema(
                json!({
                    "name": string_prop("Display name (non-empty)."),
                    "description": string_prop("Optional free-form description."),
                    "system_prompt": string_prop("Optional system prompt prepended to the agent's conversations."),
                    "provider": string_prop("Provider registry name (call list_providers to see options)."),
                    "model": string_prop("Model id from the chosen provider's catalog (call list_models_for_provider to see options)."),
                    "tools": string_prop("JSON-encoded array of allowed tool names, e.g. '[\"bash\",\"file_read\"]'."),
                    "sharing": {
                        "type": "string",
                        "enum": ["personal", "team", "org"],
                        "default": "personal",
                        "description": "Visibility scope.",
                    },
                    "team_id": string_prop("Required when sharing=team."),
                }),
                &["name"],
            ),
        ),
        destructive(tool(
            "update_agent",
            "Patch an existing ForgeBox agent by id. Only fields present in the input are updated. This is a destructive action — the dashboard will ask the user to approve before it runs.",
            object_schema(
                json!({
                    "id": string_prop("Agent id (required)."),
                    "name": string_prop("New display name."),
                    "description": string_prop("New description."),
                    "system_prompt": string_prop("New system prompt."),
                    "provider": string_prop("New provider registry name."),
                    "model": string_prop("New model id."),
                    "tools": string_prop("New JSON-encoded array of allowed tool names."),
                    "sharing": {
                        "type": "string",
                        "enum": ["personal", "team", "org"],
                        "description": "New sharing scope.",
                    },
                    "team_id": string_prop("New team id; required when sharing=team."),
                }),
                &["id"],
            ),
        )),
        destructive(tool(
            "delete_agent",
            "Permanently delete a ForgeBox agent by id. Hard delete; not recoverable. The dashboard will ask the user to approve before it runs.",
            object_schema(json!({"id": string_prop("Agent id to delete.")}), &["id"]),
        )),
        tool(
            "list_providers",
            "List configured LLM providers (name, provider_type, builtin). Use list_models_for_provider to fetch the model catalog for one of them.",
            object_schema(json!({}), &[]),
        ),
        tool(
            "list_models_for_provider",
            "List models available on a configured provider, most-powerful-first. Pass the provider's name as returned by list_providers.",
            object_schema(
                json!({"provider": string_prop("Provider name as returned by list_providers.")}),
                &["provider"],
            ),
        ),
    ]
}

/// Wraps the definitions as registrable tool plugins.
pub(crate) fn builtin_tool_plugins() -> Vec<Arc<dyn ToolPlugin>> {
    builtin_tools()
        .into_iter()
        .map(|t| Arc::new(t) as Arc<dyn ToolPlugin>)
        .collect()
}

#[async_trait]
impl Plugin for BuiltinTool {
    fn name(&self) -> &str {
        &self.name
    }

    fn version(&self) -> &str {
        "1.0.0"
    }

    async fn init(&self, _config: Map<String, Value>) -> fb_sdk::Result<()> {
        Ok(())
    }

    async fn shutdown(&self) -> fb_sdk::Result<()> {
        Ok(())
    }
}

#[async_trait]
impl ToolPlugin for BuiltinTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema {
            name: self.name.clone(),
            description: self.desc.clone(),
            input_schema: self.schema.clone(),
        }
    }

    async fn execute(&self, _input: &Value) -> fb_sdk::Result<ToolExecResult> {
        Ok(ToolExecResult {
            content: "tool execution must be routed through VM orchestrator".into(),
            is_error: true,
            ..Default::default()
        })
    }

    fn is_read_only(&self, _input: &Value) -> bool {
        matches!(self.name.as_str(), "file_read" | "glob" | "grep")
    }

    fn is_destructive(&self, _input: &Value) -> bool {
        self.destructive
    }
}
