//! The engine's views of the VM orchestrator and of the task-token store, as
//! traits so tests can mock them (the Go engine used the concrete types).

use std::time::Duration;

use async_trait::async_trait;
use fb_vm::{AllocRequest, ExecResult, Orchestrator};

/// A failure of the sandbox (allocation or tool execution).
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct SandboxError(#[source] pub Box<dyn std::error::Error + Send + Sync>);

/// Where tools run: microVMs (`CLAUDE.md`, architecture rule 1).
#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait Sandbox: Send + Sync {
    /// Default per-task timeout.
    fn default_timeout(&self) -> Duration;

    /// Boots or assigns an environment and returns its id.
    async fn allocate(&self, req: &AllocRequest) -> Result<String, SandboxError>;

    /// Runs a tool in the environment `vm_id` with the JSON `input`.
    async fn execute(
        &self,
        vm_id: &str,
        tool_name: &str,
        input: &[u8],
    ) -> Result<ExecResult, SandboxError>;

    /// Destroys the environment. Unknown ids are ignored.
    async fn release(&self, vm_id: &str);
}

#[async_trait]
impl Sandbox for Orchestrator {
    fn default_timeout(&self) -> Duration {
        Orchestrator::default_timeout(self)
    }

    async fn allocate(&self, req: &AllocRequest) -> Result<String, SandboxError> {
        Orchestrator::allocate(self, req)
            .await
            .map_err(|e| SandboxError(Box::new(e)))
    }

    async fn execute(
        &self,
        vm_id: &str,
        tool_name: &str,
        input: &[u8],
    ) -> Result<ExecResult, SandboxError> {
        Orchestrator::execute(self, vm_id, tool_name, input)
            .await
            .map_err(|e| SandboxError(Box::new(e)))
    }

    async fn release(&self, vm_id: &str) {
        Orchestrator::release(self, vm_id).await;
    }
}

/// Issues the token the in-VM tools use to call the gateway (specs 5.3.0).
#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait TaskTokens: Send + Sync {
    /// Mints a token for `(user_id, task_id)` valid for `ttl`.
    async fn issue(
        &self,
        user_id: &str,
        task_id: &str,
        ttl: Duration,
    ) -> Result<String, fb_tasktoken::Error>;

    /// Revokes a token. Idempotent.
    async fn revoke(&self, token: &str) -> Result<(), fb_tasktoken::Error>;
}

#[async_trait]
impl TaskTokens for fb_tasktoken::TokenStore {
    async fn issue(
        &self,
        user_id: &str,
        task_id: &str,
        ttl: Duration,
    ) -> Result<String, fb_tasktoken::Error> {
        fb_tasktoken::TokenStore::issue(self, user_id, task_id, ttl).await
    }

    async fn revoke(&self, token: &str) -> Result<(), fb_tasktoken::Error> {
        fb_tasktoken::TokenStore::revoke(self, token).await
    }
}
