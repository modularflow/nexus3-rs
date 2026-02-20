//! Structured skills: git, outline, concat_files, sleep.

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;

use crate::core::types::ToolResult;
use crate::skill::base::Skill;
use crate::skill::registry::SkillRegistry;
use crate::skill::services::ServiceContainer;

/// Register structured skills.
pub fn register(registry: &mut SkillRegistry) {
    registry.register(
        "sleep",
        Box::new(|_svc| Arc::new(SleepSkill)),
        "Pause execution (for testing)",
        serde_json::json!({
            "type": "object",
            "properties": {
                "seconds": {"type": "number", "description": "Seconds to sleep"},
                "label": {"type": "string", "description": "Optional label for the sleep"}
            },
            "required": ["seconds"]
        }),
    );

    registry.register(
        "outline",
        Box::new(|svc| Arc::new(OutlineSkill { services: svc })),
        "Structural outline of file/directory (headings, classes, functions, keys)",
        serde_json::json!({
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": "File or directory path"},
                "depth": {"type": "integer", "description": "Max depth for directory (default: 2)"},
                "signatures": {"type": "boolean", "description": "Show function/class signatures"},
                "line_numbers": {"type": "boolean", "description": "Show line numbers"},
                "symbol": {"type": "string", "description": "Filter to specific symbol name"}
            },
            "required": ["path"]
        }),
    );

    registry.register(
        "concat_files",
        Box::new(|svc| Arc::new(ConcatFilesSkill { services: svc })),
        "Concatenate files by extension with token estimation (dry_run=true by default)",
        serde_json::json!({
            "type": "object",
            "properties": {
                "extensions": {"type": "string", "description": "Comma-separated extensions (e.g., 'rs,toml')"},
                "path": {"type": "string", "description": "Base directory (default: CWD)"},
                "exclude": {"type": "string", "description": "Exclusion patterns (comma-separated)"},
                "max_total": {"type": "integer", "description": "Max total characters"},
                "dry_run": {"type": "boolean", "description": "Only count files/tokens (default: true)"},
                "gitignore": {"type": "boolean", "description": "Respect .gitignore (default: true)"}
            },
            "required": ["extensions"]
        }),
    );
}

// ── sleep ──────────────────────────────────────────────────────────────────

struct SleepSkill;

#[async_trait]
impl Skill for SleepSkill {
    fn name(&self) -> &str { "sleep" }
    fn description(&self) -> &str { "Pause execution" }
    fn parameters(&self) -> serde_json::Value { serde_json::json!({}) }

    async fn execute(&self, args: serde_json::Value) -> ToolResult {
        let seconds = args.get("seconds").and_then(|v| v.as_f64()).unwrap_or(1.0);
        let label = args.get("label").and_then(|v| v.as_str()).unwrap_or("sleep");

        if seconds < 0.0 || seconds > 300.0 {
            return ToolResult::err("Seconds must be between 0 and 300");
        }

        tokio::time::sleep(std::time::Duration::from_secs_f64(seconds)).await;
        ToolResult::ok(format!("{label}: slept for {seconds}s"))
    }
}

// ── outline ────────────────────────────────────────────────────────────────

struct OutlineSkill {
    services: Arc<dyn ServiceContainer>,
}

#[async_trait]
impl Skill for OutlineSkill {
    fn name(&self) -> &str { "outline" }
    fn description(&self) -> &str { "Structural outline of file/directory" }
    fn parameters(&self) -> serde_json::Value { serde_json::json!({}) }

    async fn execute(&self, args: serde_json::Value) -> ToolResult {
        let path_str = args.get("path").and_then(|v| v.as_str()).unwrap_or(".");
        let depth = args.get("depth").and_then(|v| v.as_u64()).unwrap_or(2) as usize;
        let show_signatures = args.get("signatures").and_then(|v| v.as_bool()).unwrap_or(false);
        let show_line_numbers = args.get("line_numbers").and_then(|v| v.as_bool()).unwrap_or(true);
        let symbol_filter = args.get("symbol").and_then(|v| v.as_str()).map(String::from);

        let path = if path_str.starts_with('/') {
            PathBuf::from(path_str)
        } else {
            self.services.get_cwd().join(path_str)
        };

        let result = tokio::task::spawn_blocking(move || {
            if path.is_file() {
                return outline_file(&path, show_signatures, show_line_numbers, symbol_filter.as_deref());
            }

            if !path.is_dir() {
                return ToolResult::err(format!("{} does not exist", path.display()));
            }

            let mut output = Vec::new();
            outline_dir(&path, "", depth, 0, &mut output);
            ToolResult::ok(output.join("\n"))
        })
        .await;

        result.unwrap_or_else(|e| ToolResult::err(format!("Task join error: {e}")))
    }
}

fn outline_file(
    path: &std::path::Path,
    show_sigs: bool,
    show_line_nums: bool,
    symbol_filter: Option<&str>,
) -> ToolResult {
    let content = match std::fs::read_to_string(path) {
        Ok(c) => c,
        Err(e) => return ToolResult::err(format!("Cannot read {}: {e}", path.display())),
    };

    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let mut items = Vec::new();

    for (i, line) in content.lines().enumerate() {
        let trimmed = line.trim();
        let is_structural = match ext {
            "rs" => {
                trimmed.starts_with("pub fn ")
                    || trimmed.starts_with("fn ")
                    || trimmed.starts_with("pub struct ")
                    || trimmed.starts_with("struct ")
                    || trimmed.starts_with("pub enum ")
                    || trimmed.starts_with("enum ")
                    || trimmed.starts_with("pub trait ")
                    || trimmed.starts_with("trait ")
                    || trimmed.starts_with("impl ")
                    || trimmed.starts_with("pub mod ")
                    || trimmed.starts_with("mod ")
            }
            "py" => {
                trimmed.starts_with("def ")
                    || trimmed.starts_with("async def ")
                    || trimmed.starts_with("class ")
            }
            "js" | "ts" | "jsx" | "tsx" => {
                trimmed.starts_with("function ")
                    || trimmed.starts_with("async function ")
                    || trimmed.starts_with("class ")
                    || trimmed.starts_with("export function ")
                    || trimmed.starts_with("export class ")
                    || trimmed.starts_with("export default ")
                    || trimmed.contains("const ") && trimmed.contains(" = ")
            }
            "md" => trimmed.starts_with('#'),
            "toml" | "yaml" | "yml" => {
                !trimmed.is_empty() && !trimmed.starts_with('#') && !trimmed.starts_with('-')
                    && (trimmed.contains(':') || trimmed.starts_with('['))
            }
            "json" => false, // JSON doesn't have meaningful structural lines
            _ => {
                trimmed.starts_with("fn ")
                    || trimmed.starts_with("def ")
                    || trimmed.starts_with("class ")
                    || trimmed.starts_with("function ")
            }
        };

        if !is_structural {
            continue;
        }

        if let Some(filter) = symbol_filter {
            if !trimmed.contains(filter) {
                continue;
            }
        }

        let display_line = if show_sigs {
            trimmed.to_string()
        } else {
            // Truncate at opening brace/paren/colon for a clean signature
            let truncated = trimmed
                .find('{')
                .or_else(|| trimmed.find(':'))
                .map(|idx| trimmed[..idx].trim())
                .unwrap_or(trimmed);
            truncated.to_string()
        };

        if show_line_nums {
            items.push(format!("{:>4}| {}", i + 1, display_line));
        } else {
            items.push(format!("  {}", display_line));
        }
    }

    if items.is_empty() {
        ToolResult::ok(format!("No structural elements found in {}", path.display()))
    } else {
        ToolResult::ok(format!("{}:\n{}", path.display(), items.join("\n")))
    }
}

fn outline_dir(
    path: &std::path::Path,
    prefix: &str,
    max_depth: usize,
    current_depth: usize,
    output: &mut Vec<String>,
) {
    if current_depth >= max_depth {
        return;
    }

    let mut entries: Vec<_> = match std::fs::read_dir(path) {
        Ok(iter) => iter.filter_map(|e| e.ok()).collect(),
        Err(_) => return,
    };
    entries.sort_by_key(|e| e.file_name());

    for (i, entry) in entries.iter().enumerate() {
        let name = entry.file_name().to_string_lossy().to_string();

        // Skip hidden dirs and common noise
        if name.starts_with('.') || name == "node_modules" || name == "target" || name == "__pycache__" {
            continue;
        }

        let is_last = i == entries.len() - 1;
        let connector = if is_last { "└── " } else { "├── " };
        let ft = entry.file_type().ok();
        let is_dir = ft.map(|f| f.is_dir()).unwrap_or(false);
        let suffix = if is_dir { "/" } else { "" };

        output.push(format!("{prefix}{connector}{name}{suffix}"));

        if is_dir {
            let child_prefix = if is_last {
                format!("{prefix}    ")
            } else {
                format!("{prefix}│   ")
            };
            outline_dir(&entry.path(), &child_prefix, max_depth, current_depth + 1, output);
        }
    }
}

// ── concat_files ───────────────────────────────────────────────────────────

struct ConcatFilesSkill {
    services: Arc<dyn ServiceContainer>,
}

#[async_trait]
impl Skill for ConcatFilesSkill {
    fn name(&self) -> &str { "concat_files" }
    fn description(&self) -> &str { "Concatenate files by extension" }
    fn parameters(&self) -> serde_json::Value { serde_json::json!({}) }

    async fn execute(&self, args: serde_json::Value) -> ToolResult {
        let extensions = args.get("extensions").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let path_str = args.get("path").and_then(|v| v.as_str()).map(String::from);
        let max_total = args.get("max_total").and_then(|v| v.as_u64()).unwrap_or(500_000) as usize;
        let dry_run = args.get("dry_run").and_then(|v| v.as_bool()).unwrap_or(true);

        if extensions.is_empty() {
            return ToolResult::err("Extensions cannot be empty");
        }

        let cwd = self.services.get_cwd();
        let base = match path_str {
            Some(ref p) if p.starts_with('/') => PathBuf::from(p),
            Some(ref p) => cwd.join(p),
            None => cwd,
        };

        let result = tokio::task::spawn_blocking(move || {
            let ext_list: Vec<&str> = extensions.split(',').map(|e| e.trim()).collect();
            let patterns: Vec<String> = ext_list.iter().map(|e| format!("**/*.{e}")).collect();

            let pattern_refs: Vec<&str> = patterns.iter().map(|s| s.as_str()).collect();
            let walker = match globwalk::GlobWalkerBuilder::from_patterns(&base, &pattern_refs)
                .max_depth(15)
                .build()
            {
                Ok(w) => w,
                Err(e) => return ToolResult::err(format!("Invalid pattern: {e}")),
            };

            let mut files: Vec<PathBuf> = walker
                .into_iter()
                .filter_map(|e| e.ok())
                .map(|e| e.path().to_path_buf())
                .collect();
            files.sort();

            if dry_run {
                let mut total_chars = 0usize;
                let mut file_list = Vec::new();
                for f in &files {
                    let size = std::fs::metadata(f).map(|m| m.len()).unwrap_or(0);
                    total_chars += size as usize;
                    file_list.push(format!("  {} ({} bytes)", f.display(), size));
                }
                let est_tokens = total_chars / 4;
                return ToolResult::ok(format!(
                    "Dry run: {} files, ~{} chars (~{} tokens)\n{}",
                    files.len(),
                    total_chars,
                    est_tokens,
                    file_list.join("\n")
                ));
            }

            let mut output = String::new();
            let mut total_chars = 0usize;
            let mut included = 0usize;

            for f in &files {
                let content = match std::fs::read_to_string(f) {
                    Ok(c) => c,
                    Err(_) => continue,
                };

                if total_chars + content.len() > max_total {
                    output.push_str(&format!(
                        "\n... truncated at {} chars ({} files included)\n",
                        max_total, included
                    ));
                    break;
                }

                output.push_str(&format!("--- {} ---\n", f.display()));
                output.push_str(&content);
                if !content.ends_with('\n') {
                    output.push('\n');
                }
                total_chars += content.len();
                included += 1;
            }

            ToolResult::ok(output)
        })
        .await;

        result.unwrap_or_else(|e| ToolResult::err(format!("Task join error: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::permissions::PermissionLevel;
    use crate::skill::services::DefaultServiceContainer;

    fn make_services() -> Arc<dyn ServiceContainer> {
        Arc::new(DefaultServiceContainer::new(
            "/tmp".into(),
            PermissionLevel::Trusted,
            30.0,
        ))
    }

    #[tokio::test]
    async fn test_sleep() {
        let skill = SleepSkill;
        let result = skill
            .execute(serde_json::json!({"seconds": 0.01, "label": "test"}))
            .await;
        assert!(result.success());
        assert!(result.output.contains("test"));
    }

    #[tokio::test]
    async fn test_outline_file() {
        let svc = make_services();
        let skill = OutlineSkill { services: svc };
        let result = skill
            .execute(serde_json::json!({"path": "/home/rob/NEXUS3/nexus3-rs/src/main.rs"}))
            .await;
        assert!(result.success());
    }

    #[tokio::test]
    async fn test_outline_dir() {
        let svc = make_services();
        let skill = OutlineSkill { services: svc };
        let result = skill
            .execute(serde_json::json!({"path": "/home/rob/NEXUS3/nexus3-rs/src", "depth": 1}))
            .await;
        assert!(result.success());
        assert!(result.output.contains("core"));
    }

    #[tokio::test]
    async fn test_concat_files_dry_run() {
        let svc = Arc::new(DefaultServiceContainer::new(
            "/home/rob/NEXUS3/nexus3-rs".into(),
            PermissionLevel::Trusted,
            30.0,
        ));
        let skill = ConcatFilesSkill { services: svc };
        let result = skill
            .execute(serde_json::json!({
                "extensions": "toml",
                "dry_run": true
            }))
            .await;
        assert!(result.success());
        assert!(result.output.contains("Dry run"));
    }
}
