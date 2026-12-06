//! ForgeBox configuration: defaults, YAML loading and environment overrides.
//!
//! Layering (lowest to highest precedence): built-in defaults, the YAML file
//! passed to [`Config::load`], then `FORGEBOX_*` environment variables.

pub mod build_info;
mod config;
pub mod duration;

pub use config::{
    Auth, Brain, Config, Error, Oidc, ProviderSettings, Server, Storage, Telemetry, Vm, Workbench,
    WorkbenchBackend,
};
