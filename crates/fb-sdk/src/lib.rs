//! ForgeBox plugin SDK: the traits and record types shared by providers,
//! channels, tools and storage backends.
//!
//! Cancellation: Go's `context.Context` is replaced by dropping the future (or
//! stream) returned by an async method.

pub mod brain;
pub mod channel;
pub mod error;
pub mod llmbase;
pub mod plugin;
pub mod provider;
pub mod storage;
pub mod tool;
mod util;

pub use brain::{
    BrainFile, BrainFileWithMeta, BrainGraph, BrainLink, BrainRecord, BrainStore, DreamChange,
    DreamProposal, DreamProposalStatus, GraphCluster, GraphNode,
};
pub use channel::{ChannelPlugin, InboundMessage, MessageHandler, OutboundMessage};
pub use error::{Error, ErrorKind, Result, SharedError};
pub use plugin::{Plugin, PluginMeta, PluginType};
pub use provider::{
    CompletionRequest, CompletionResponse, EventStream, Message, Model, ProviderPlugin,
    StreamEvent, StreamEventType, StreamResponse, ToolCall, ToolDef, ToolResult, Usage,
};
pub use storage::{
    AgentFilter, AgentRecord, AgentStore, AppFilter, AppRecord, AppStatus, AppStore, AuditEntry,
    AuditFilter, AuditStore, AutomationFilter, AutomationRecord, AutomationStore, ProviderRecord,
    ProviderStore, SessionFilter, SessionRecord, SessionStore, StoragePlugin, TaskFilter,
    TaskRecord, TaskStatus, TaskStore, UserRecord, UserStore,
};
pub use tool::{ToolExecResult, ToolPlugin, ToolSchema};

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[allow(dead_code)]
    fn object_safety(
        _: Arc<dyn ProviderPlugin>,
        _: Arc<dyn ChannelPlugin>,
        _: Arc<dyn ToolPlugin>,
        _: Arc<dyn StoragePlugin>,
        _: Arc<dyn BrainStore>,
        _: Arc<dyn llmbase::auth::Auth>,
    ) {
    }

    #[allow(dead_code)]
    fn is_send_sync<T: Send + Sync>() {}

    #[test]
    fn records_are_send_sync() {
        is_send_sync::<StreamEvent>();
        is_send_sync::<Error>();
    }
}
