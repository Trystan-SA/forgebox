mod container;
mod git;
mod local;
mod orchestrator;
mod pty;

pub use container::Container;
pub use git::GitCheckout;
pub use local::{LocalExecutor, env_from_context};
pub use orchestrator::{AllocRequest, Error, ExecResult, Orchestrator};

#[cfg(test)]
pub(crate) fn executable(script: &std::path::Path) {
    for _ in 0..400 {
        match std::process::Command::new(script).arg("probe").status() {
            Err(err) if err.raw_os_error() == Some(26) => {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            _ => return,
        }
    }
}
