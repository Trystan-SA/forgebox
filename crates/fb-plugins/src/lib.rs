//! Plugin registry: holds providers, channels and tools, loads built-in and
//! database-stored providers, and defines the host-side built-in tool schemas.

mod error;
mod factory;
mod registry;
mod tools;

pub use error::Error;
pub use factory::{label_for_type, new_provider};
pub use registry::Registry;
