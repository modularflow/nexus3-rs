//! Configuration schema and layered loader.
//!
//! Schema: Config, ProviderConfig, ModelConfig, etc.
//! Loader: load_config with layered merge (global → ancestor → local).

pub mod loader;
pub mod schema;

pub use loader::{load_config, deep_merge, global_config_path, nexus_dir};
pub use schema::*;
