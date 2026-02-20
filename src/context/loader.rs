//! Context loader — layered instruction file discovery.
//!
//! Layer 1a: NEXUS-DEFAULT.md (bundled in binary)
//! Layer 1b: ~/.nexus3/NEXUS.md (user global)
//! Layer 2: Ancestors (up to N levels above CWD)
//! Layer 3: CWD/.nexus3/ — priority: NEXUS.md, AGENTS.md, CLAUDE.md, README.md
//! First file found per layer wins.

use std::path::{Path, PathBuf};

use crate::config::loader::nexus_dir;
use crate::config::schema::ContextConfig;

/// Search directories for each instruction filename, relative to project root.
fn instruction_file_search_dirs(filename: &str) -> &[&str] {
    match filename {
        "NEXUS.md" => &[".nexus3", "."],
        "AGENTS.md" => &[".nexus3", ".agents", "."],
        "CLAUDE.md" => &[".nexus3", ".claude", ".agents", "."],
        "README.md" => &["."],
        _ => &[".nexus3", "."],
    }
}

/// Result of searching for an instruction file.
#[derive(Debug, Clone)]
pub struct InstructionFileResult {
    pub content: String,
    pub source_path: PathBuf,
    pub filename: String,
    pub is_readme: bool,
}

/// A single layer of loaded context.
#[derive(Debug, Clone)]
pub struct InstructionLayer {
    pub label: String,
    pub content: String,
    pub path: Option<PathBuf>,
}

/// Tracks where each piece of context came from.
#[derive(Debug, Clone, Default)]
pub struct ContextSources {
    pub prompt_sources: Vec<(PathBuf, String)>, // (path, layer_name)
}

/// Result of loading all context layers.
#[derive(Debug, Clone)]
pub struct LoadedContext {
    pub system_prompt: String,
    pub sources: ContextSources,
}

/// Search for the first matching instruction file in a project root.
fn find_instruction_file(
    project_root: &Path,
    instruction_files: &[String],
) -> Option<InstructionFileResult> {
    for filename in instruction_files {
        let search_dirs = instruction_file_search_dirs(filename);
        for dir_name in search_dirs {
            let location = if *dir_name == "." {
                project_root.join(filename)
            } else {
                project_root.join(dir_name).join(filename)
            };
            if location.is_file() {
                if let Ok(content) = std::fs::read_to_string(&location) {
                    return Some(InstructionFileResult {
                        content,
                        source_path: location,
                        filename: filename.clone(),
                        is_readme: filename.eq_ignore_ascii_case("README.md"),
                    });
                }
            }
        }
    }
    None
}

/// Format README content with documentation boundaries.
fn format_readme_section(content: &str, source_path: &Path) -> String {
    format!(
        "================================================================================\n\
         DOCUMENTATION (README.md - not agent instructions)\n\
         Source: {}\n\
         ================================================================================\n\n\
         {}\n\n\
         ================================================================================\n\
         END DOCUMENTATION\n\
         ================================================================================",
        source_path.display(),
        content.trim()
    )
}

/// Load context from all layers and merge into a system prompt.
pub fn load_context(cwd: &Path, config: &ContextConfig) -> Vec<InstructionLayer> {
    let mut layers: Vec<InstructionLayer> = Vec::new();
    let global_dir = nexus_dir();

    // Layer 1a: Bundled system defaults (NEXUS-DEFAULT.md)
    let default_prompt = crate::defaults::DEFAULT_SYSTEM_PROMPT;
    if !default_prompt.trim().is_empty() {
        layers.push(InstructionLayer {
            label: "System Defaults".into(),
            content: default_prompt.to_string(),
            path: None,
        });
    }

    // Layer 1b: User's global NEXUS.md (~/.nexus3/NEXUS.md)
    let global_nexus = global_dir.join("NEXUS.md");
    if global_nexus.is_file() {
        if let Ok(content) = std::fs::read_to_string(&global_nexus) {
            layers.push(InstructionLayer {
                label: "Global Configuration".into(),
                content,
                path: Some(global_nexus),
            });
        }
    }

    // Layer 2: Ancestors (up to ancestor_depth levels above CWD)
    let ancestor_dirs = find_ancestor_nexus_dirs(cwd, config.ancestor_depth, Some(&global_dir));
    for ancestor_dir in ancestor_dirs {
        let project_root = ancestor_dir
            .parent()
            .unwrap_or(&ancestor_dir)
            .to_path_buf();
        let project_name = project_root
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "unknown".into());

        if let Some(result) = find_instruction_file(&project_root, &config.instruction_files) {
            let content = if result.is_readme {
                format_readme_section(&result.content, &result.source_path)
            } else {
                result.content
            };
            layers.push(InstructionLayer {
                label: format!("Ancestor Configuration ({project_name})"),
                content,
                path: Some(result.source_path),
            });
        }
    }

    // Layer 3: Local (CWD)
    if let Some(result) = find_instruction_file(cwd, &config.instruction_files) {
        let content = if result.is_readme {
            format_readme_section(&result.content, &result.source_path)
        } else {
            result.content
        };
        layers.push(InstructionLayer {
            label: "Project Configuration".into(),
            content,
            path: Some(result.source_path),
        });
    }

    layers
}

/// Find .nexus3/ directories in ancestor directories.
/// Returns ordered from farthest ancestor to nearest.
fn find_ancestor_nexus_dirs(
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
            if let Some(excluded) = exclude {
                if config_dir == *excluded {
                    continue;
                }
            }
            dirs.push(config_dir);
        }
    }

    dirs.reverse();
    dirs
}

/// Get system environment info for context injection.
pub fn get_system_info(cwd: &Path, is_repl: bool) -> String {
    let mut parts = vec!["# Environment".to_string()];

    parts.push(format!("Working directory: {}", cwd.display()));

    // OS detection
    #[cfg(target_os = "linux")]
    {
        let release = std::fs::read_to_string("/proc/version").unwrap_or_default();
        if release.to_lowercase().contains("microsoft") {
            parts.push("Operating system: Linux (WSL2 on Windows)".into());
        } else if let Ok(os_release) = std::fs::read_to_string("/etc/os-release") {
            let distro = os_release
                .lines()
                .find(|l| l.starts_with("PRETTY_NAME="))
                .map(|l| l.split_once('=').map(|(_, v)| v.trim_matches('"').to_string()))
                .flatten()
                .unwrap_or_else(|| "Linux".into());
            parts.push(format!("Operating system: {distro}"));
        } else {
            parts.push("Operating system: Linux".into());
        }
    }
    #[cfg(target_os = "macos")]
    {
        parts.push("Operating system: macOS".into());
    }
    #[cfg(target_os = "windows")]
    {
        parts.push("Operating system: Windows".into());
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        parts.push(format!("Operating system: {}", std::env::consts::OS));
    }

    if is_repl {
        parts.push("Mode: Interactive REPL".into());
    } else {
        parts.push("Mode: HTTP JSON-RPC Server".into());
    }

    parts.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_find_instruction_file_nonexistent() {
        let files = vec!["NEXUS.md".into(), "AGENTS.md".into()];
        let result = find_instruction_file(Path::new("/nonexistent"), &files);
        assert!(result.is_none());
    }

    #[test]
    fn test_load_context_includes_defaults() {
        let config = ContextConfig::default();
        let layers = load_context(Path::new("/nonexistent"), &config);
        assert!(!layers.is_empty());
        assert_eq!(layers[0].label, "System Defaults");
    }

    #[test]
    fn test_get_system_info_repl() {
        let info = get_system_info(Path::new("/tmp"), true);
        assert!(info.contains("# Environment"));
        assert!(info.contains("Working directory: /tmp"));
        assert!(info.contains("Mode: Interactive REPL"));
    }

    #[test]
    fn test_get_system_info_server() {
        let info = get_system_info(Path::new("/tmp"), false);
        assert!(info.contains("Mode: HTTP JSON-RPC Server"));
    }

    #[test]
    fn test_format_readme_section() {
        let section = format_readme_section("# My Project", Path::new("/tmp/README.md"));
        assert!(section.contains("DOCUMENTATION"));
        assert!(section.contains("# My Project"));
        assert!(section.contains("END DOCUMENTATION"));
    }

    #[test]
    fn test_ancestor_dirs_empty() {
        let dirs = find_ancestor_nexus_dirs(Path::new("/tmp"), 2, None);
        // Should not panic
        let _ = dirs;
    }
}
