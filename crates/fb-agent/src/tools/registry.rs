use std::collections::BTreeMap;
use std::sync::Arc;

use super::Tool;

/// The set of tools available inside the VM.
///
/// Filled once at startup, then shared read-only as `Arc<Registry>`.
#[derive(Default)]
pub struct Registry {
    tools: BTreeMap<String, Arc<dyn Tool>>,
}

impl Registry {
    /// Creates an empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a tool; a later registration under the same name replaces the earlier one.
    pub fn register(&mut self, tool: Arc<dyn Tool>) {
        self.tools.insert(tool.name().to_string(), tool);
    }

    /// Returns a tool by name.
    pub fn get(&self, name: &str) -> Option<Arc<dyn Tool>> {
        self.tools.get(name).cloned()
    }

    /// Returns all registered tools, ordered by name.
    pub fn list(&self) -> Vec<Arc<dyn Tool>> {
        self.tools.values().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use async_trait::async_trait;

    use super::*;
    use crate::tools::{CancellationToken, ToolError, ToolResult};

    struct Stub(&'static str);

    #[async_trait]
    impl Tool for Stub {
        fn name(&self) -> &str {
            self.0
        }

        async fn execute(
            &self,
            _ctx: &CancellationToken,
            _input: &[u8],
        ) -> Result<ToolResult, ToolError> {
            Ok(ToolResult::ok("ok"))
        }
    }

    #[test]
    fn register_and_get() {
        let mut r = Registry::new();
        r.register(Arc::new(Stub("bash")));
        let got = r.get("bash");
        assert_eq!(got.map(|t| t.name().to_string()), Some("bash".to_string()));
    }

    #[test]
    fn get_missing_tool() {
        assert!(Registry::new().get("nonexistent").is_none());
    }

    #[test]
    fn list_returns_all_tools() {
        let mut r = Registry::new();
        for name in ["bash", "glob", "grep"] {
            r.register(Arc::new(Stub(name)));
        }
        assert_eq!(r.list().len(), 3);
    }

    #[test]
    fn list_empty_registry() {
        assert!(Registry::new().list().is_empty());
    }

    #[test]
    fn register_overwrites_existing() {
        let mut r = Registry::new();
        r.register(Arc::new(Stub("bash")));
        r.register(Arc::new(Stub("bash")));
        assert_eq!(r.list().len(), 1);
    }

    #[tokio::test]
    async fn concurrent_reads_on_shared_registry() {
        let mut r = Registry::new();
        r.register(Arc::new(Stub("tool")));
        let r = Arc::new(r);
        let mut handles = Vec::new();
        for _ in 0..50 {
            let r = Arc::clone(&r);
            handles.push(tokio::spawn(async move {
                assert!(r.get("tool").is_some());
                assert_eq!(r.list().len(), 1);
            }));
        }
        for h in handles {
            assert!(h.await.is_ok());
        }
    }
}
