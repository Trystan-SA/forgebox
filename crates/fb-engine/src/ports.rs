use std::time::Duration;

use async_trait::async_trait;
use fb_vm::{AllocRequest, ExecResult, Orchestrator};

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct SandboxError(#[source] pub Box<dyn std::error::Error + Send + Sync>);

#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait Sandbox: Send + Sync {
    fn default_timeout(&self) -> Duration;

    async fn allocate(&self, req: &AllocRequest) -> Result<String, SandboxError>;

    async fn execute(
        &self,
        vm_id: &str,
        tool_name: &str,
        input: &[u8],
    ) -> Result<ExecResult, SandboxError>;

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

#[cfg_attr(test, mockall::automock)]
#[async_trait]
pub trait TaskTokens: Send + Sync {
    async fn issue(
        &self,
        user_id: &str,
        task_id: &str,
        ttl: Duration,
    ) -> Result<String, fb_tasktoken::Error>;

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
