use std::any::Any;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;

use crate::{AllocRequest, Error, ExecResult};

#[derive(Clone)]
pub struct Handle {
    id: String,
    state: Arc<dyn Any + Send + Sync>,
}

impl Handle {
    pub fn new<T: Any + Send + Sync>(id: impl Into<String>, state: T) -> Self {
        Self {
            id: id.into(),
            state: Arc::new(state),
        }
    }

    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    #[must_use]
    pub fn state<T: Any>(&self) -> Option<&T> {
        self.state.downcast_ref::<T>()
    }
}

impl fmt::Debug for Handle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Handle").field("id", &self.id).finish()
    }
}

#[cfg_attr(any(test, feature = "mocks"), mockall::automock)]
#[async_trait]
pub trait Backend: Send + Sync {
    fn name(&self) -> &'static str;

    async fn boot(&self, request: &AllocRequest) -> Result<Handle, Error>;

    async fn exec(
        &self,
        handle: &Handle,
        tool: &str,
        input: &Value,
        timeout: Option<Duration>,
    ) -> Result<ExecResult, Error>;

    async fn destroy(&self, handle: &Handle) -> Result<(), Error>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handle_gives_back_the_state_of_its_own_type_only() {
        let handle = Handle::new("a", 7_u32);
        assert_eq!(handle.id(), "a");
        assert_eq!(handle.state::<u32>(), Some(&7));
        assert_eq!(handle.state::<String>(), None);
    }

    #[test]
    fn the_debug_of_a_handle_shows_its_id_only() {
        let shown = format!("{:?}", Handle::new("a", "secret".to_owned()));
        assert!(shown.contains('a'));
        assert!(!shown.contains("secret"));
    }
}
