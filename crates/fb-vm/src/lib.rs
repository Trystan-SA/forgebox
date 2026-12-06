//! Host-side orchestrator of tool execution environments.
//!
//! Mode `"local"` runs tools in-process with no isolation (development only).
//! Mode `"firecracker"` is a pool of microVMs, but VM boot and the call to the in-VM
//! agent are still stubs, as in the Go code.

mod container;
mod git;
mod local;
mod orchestrator;
mod pty;

pub use container::Container;
pub use git::GitCheckout;
pub use local::{LocalExecutor, env_from_context};
pub use orchestrator::{
    AgentCallError, AllocRequest, BootError, Error, ExecResult, Orchestrator, Status, Vm,
};
