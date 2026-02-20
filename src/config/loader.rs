//! Configuration loading with layered merge.
//!
//! Layers: global (~/.nexus3/) OR defaults → ancestor dirs → local (cwd/.nexus3/)
//! Deep merge: later layers override earlier, preserving unset keys.

use std::path::{Path, PathBuf};

use tracing::{debug, info};

use crate::config::schema::Config;
use crate::core::errors::NexusError;

/// Load configuration from explicit path or layered discovery.
///
/// When path is None, merges from multiple layers:
/// 1. Global (~/.nexus3/config.json) OR bundled defaults (if no global)
/// 2. Ancestor directories (up to N levels above cwd)
/// 3. Local (cwd/.nexus3/config.json)
pub fn load_config(path: Option<&Path>, cwd: Option<&Path>) -> Result<Config, NexusError> {
    if let Some(p) = path {
        return load_from_path(p);
    }

    let effective_cwd = match cwd {
        Some(c) => c.to_path_buf(),
        None => std::env::current_dir().map_err(|e| {
            NexusError::Config(format!("Cannot determine cwd: {e}"))
        })?,
    };

    let mut merged = serde_json::Value::Object(serde_json::Map::new());
    let mut loaded_from: Vec<PathBuf> = Vec::new();

    // Layer 1: Global config OR bundled defaults
    let global_dir = nexus_dir();
    let global_config = global_dir.join("config.json");

    if let Some(global_data) = load_json_optional(&global_config)? {
        deep_merge(&mut merged, global_data);
        loaded_from.push(global_config.clone());
        debug!("Using global config: {}", global_config.display());
    } else {
        debug!(
            "No global config at {}, using bundled defaults",
            global_config.display()
        );
        let default_data: serde_json::Value =
            serde_json::from_str(crate::defaults::DEFAULT_CONFIG_JSON).map_err(|e| {
                NexusError::Config(format!("Invalid bundled default config: {e}"))
            })?;
        deep_merge(&mut merged, default_data);
    }

    // Determine ancestor_depth from what we've loaded so far
    let ancestor_depth = merged
        .get("context")
        .and_then(|c| c.get("ancestor_depth"))
        .and_then(|d| d.as_u64())
        .unwrap_or(2) as u32;

    // Layer 2: Ancestor directories
    let ancestor_dirs =
        find_ancestor_config_dirs(&effective_cwd, ancestor_depth, Some(&global_dir));

    for ancestor_dir in ancestor_dirs {
        let ancestor_config = ancestor_dir.join("config.json");
        if let Some(ancestor_data) = load_json_optional(&ancestor_config)? {
            deep_merge(&mut merged, ancestor_data);
            loaded_from.push(ancestor_config);
        }
    }

    // Layer 3: Local project config
    let local_config = effective_cwd.join(".nexus3").join("config.json");
    if let Some(local_data) = load_json_optional(&local_config)? {
        deep_merge(&mut merged, local_data);
        loaded_from.push(local_config);
    }

    if !loaded_from.is_empty() {
        let sources: Vec<String> = loaded_from.iter().map(|p| p.display().to_string()).collect();
        info!("Config loaded from: {:?}", sources);
    } else {
        debug!("No config files found, using defaults");
    }

    // Deserialize merged JSON to Config
    serde_json::from_value(merged).map_err(|e| {
        let sources: Vec<String> = loaded_from.iter().map(|p| p.display().to_string()).collect();
        NexusError::Config(format!(
            "Config validation failed (merged from {:?}): {e}",
            sources
        ))
    })
}

/// Load config from a single JSON file path.
fn load_from_path(path: &Path) -> Result<Config, NexusError> {
    let contents = std::fs::read_to_string(path).map_err(|e| {
        NexusError::Config(format!("Cannot read config {}: {e}", path.display()))
    })?;
    serde_json::from_str(&contents).map_err(|e| {
        NexusError::Config(format!(
            "Invalid config {}: {e}",
            path.display()
        ))
    })
}

/// Load a JSON file, returning None if it doesn't exist.
fn load_json_optional(path: &Path) -> Result<Option<serde_json::Value>, NexusError> {
    if !path.exists() {
        return Ok(None);
    }
    let contents = std::fs::read_to_string(path).map_err(|e| {
        NexusError::Config(format!("Cannot read {}: {e}", path.display()))
    })?;
    let value: serde_json::Value = serde_json::from_str(&contents).map_err(|e| {
        NexusError::Config(format!("Invalid JSON in {}: {e}", path.display()))
    })?;
    Ok(Some(value))
}

/// Get ~/.nexus3/ directory path.
pub fn nexus_dir() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".nexus3")
}

/// Get ~/.nexus3/config.json path.
pub fn global_config_path() -> PathBuf {
    nexus_dir().join("config.json")
}

/// Find .nexus3/ directories in ancestor directories.
///
/// Walks up from `cwd` up to `depth` levels, collecting directories
/// that contain a .nexus3/ subdirectory. Results are ordered from
/// farthest ancestor to nearest (so nearest overrides farthest in merge).
fn find_ancestor_config_dirs(
    cwd: &Path,
    depth: u32,
    exclude: Option<&Path>,
) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut current = cwd.to_path_buf();

    for _ in 0..depth {
        if !current.pop() {
            break;
        }

        let config_dir = current.join(".nexus3");
        if config_dir.is_dir() {
            // Skip if it's the excluded directory (e.g., global dir)
            if let Some(excluded) = exclude {
                if config_dir == *excluded {
                    continue;
                }
            }
            dirs.push(config_dir);
        }
    }

    // Reverse so farthest ancestor is first (nearest overrides in merge order)
    dirs.reverse();
    dirs
}

/// Deep merge two JSON values. `override_val` takes precedence.
///
/// For objects: recursively merge keys, override_val keys win.
/// For all other types: override_val replaces base entirely.
pub fn deep_merge(base: &mut serde_json::Value, override_val: serde_json::Value) {
    match (base, override_val) {
        (serde_json::Value::Object(base_map), serde_json::Value::Object(override_map)) => {
            for (key, value) in override_map {
                let entry = base_map
                    .entry(key)
                    .or_insert(serde_json::Value::Null);
                deep_merge(entry, value);
            }
        }
        (base, override_val) => {
            *base = override_val;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_deep_merge_objects() {
        let mut base = serde_json::json!({
            "a": 1,
            "b": {"x": 10, "y": 20},
            "c": 3
        });
        let override_val = serde_json::json!({
            "b": {"y": 99, "z": 30},
            "d": 4
        });
        deep_merge(&mut base, override_val);

        assert_eq!(base["a"], 1);
        assert_eq!(base["b"]["x"], 10);
        assert_eq!(base["b"]["y"], 99);
        assert_eq!(base["b"]["z"], 30);
        assert_eq!(base["c"], 3);
        assert_eq!(base["d"], 4);
    }

    #[test]
    fn test_deep_merge_override_scalar() {
        let mut base = serde_json::json!({"a": 1});
        let override_val = serde_json::json!({"a": 2});
        deep_merge(&mut base, override_val);
        assert_eq!(base["a"], 2);
    }

    #[test]
    fn test_deep_merge_array_replaced() {
        let mut base = serde_json::json!({"a": [1, 2, 3]});
        let override_val = serde_json::json!({"a": [4, 5]});
        deep_merge(&mut base, override_val);
        assert_eq!(base["a"], serde_json::json!([4, 5]));
    }

    #[test]
    fn test_load_config_defaults() {
        // When no config files exist, should use bundled defaults
        let config = load_config(None, Some(Path::new("/nonexistent/path"))).unwrap();
        assert_eq!(config.default_model, "sonnet");
        assert!(config.providers.contains_key("openrouter"));
    }

    #[test]
    fn test_load_config_from_bundled_json() {
        let json = crate::defaults::DEFAULT_CONFIG_JSON;
        let config: Config = serde_json::from_str(json).unwrap();
        assert!(config.stream_output);
    }

    #[test]
    fn test_load_from_path_nonexistent() {
        let result = load_from_path(Path::new("/nonexistent/config.json"));
        assert!(result.is_err());
    }

    #[test]
    fn test_find_ancestor_dirs() {
        // Should not panic on reasonable input
        let dirs = find_ancestor_config_dirs(Path::new("/tmp"), 2, None);
        // /tmp likely doesn't have .nexus3/ subdirs, so empty is fine
        let _ = dirs;
    }

    #[test]
    fn test_nexus_dir() {
        let dir = nexus_dir();
        assert!(dir.ends_with(".nexus3"));
    }
}
