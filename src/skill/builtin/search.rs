//! Search skills: grep, glob.

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use regex::Regex;

use crate::core::types::ToolResult;
use crate::skill::base::Skill;
use crate::skill::registry::SkillRegistry;
use crate::skill::services::ServiceContainer;

/// Register search skills.
pub fn register(registry: &mut SkillRegistry) {
    registry.register(
        "grep",
        Box::new(|svc| Arc::new(GrepSkill { services: svc })),
        "Search file contents with regex pattern",
        serde_json::json!({
            "type": "object",
            "properties": {
                "pattern": {"type": "string", "description": "Regex pattern to search for"},
                "path": {"type": "string", "description": "File or directory to search (default: CWD)"},
                "include": {"type": "string", "description": "Glob pattern for files to include (e.g., '*.rs')"},
                "context": {"type": "integer", "description": "Lines of context around matches (default: 0)"}
            },
            "required": ["pattern"]
        }),
    );

    registry.register(
        "glob",
        Box::new(|svc| Arc::new(GlobSkill { services: svc })),
        "Find files matching glob pattern",
        serde_json::json!({
            "type": "object",
            "properties": {
                "pattern": {"type": "string", "description": "Glob pattern (e.g., '**/*.rs')"},
                "path": {"type": "string", "description": "Base directory (default: CWD)"},
                "exclude": {"type": "string", "description": "Exclusion patterns (comma-separated)"}
            },
            "required": ["pattern"]
        }),
    );

    registry.register(
        "regex_replace",
        Box::new(|svc| Arc::new(RegexReplaceSkill { services: svc })),
        "Pattern-based find/replace in files (read file first!)",
        serde_json::json!({
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": "File path"},
                "pattern": {"type": "string", "description": "Regex pattern to match"},
                "replacement": {"type": "string", "description": "Replacement string (supports $1, $2 capture groups)"},
                "count": {"type": "integer", "description": "Max replacements (0 = all, default: 0)"},
                "ignore_case": {"type": "boolean", "description": "Case-insensitive matching"},
                "multiline": {"type": "boolean", "description": "Enable multiline mode (^ and $ match line boundaries)"},
                "dotall": {"type": "boolean", "description": "Make . match newlines"}
            },
            "required": ["path", "pattern", "replacement"]
        }),
    );
}

// ── grep ────────────────────────────────────────────────────────────────────

struct GrepSkill {
    services: Arc<dyn ServiceContainer>,
}

#[async_trait]
impl Skill for GrepSkill {
    fn name(&self) -> &str { "grep" }
    fn description(&self) -> &str { "Search file contents with regex" }
    fn parameters(&self) -> serde_json::Value { serde_json::json!({}) }

    async fn execute(&self, args: serde_json::Value) -> ToolResult {
        let pattern = args.get("pattern").and_then(|v| v.as_str()).unwrap_or("");
        let path_str = args.get("path").and_then(|v| v.as_str()).unwrap_or(".");
        let include = args.get("include").and_then(|v| v.as_str()).map(String::from);
        let context = args.get("context").and_then(|v| v.as_u64()).unwrap_or(0) as usize;

        if pattern.is_empty() {
            return ToolResult::err("Pattern cannot be empty");
        }

        let regex = match Regex::new(pattern) {
            Ok(r) => r,
            Err(e) => return ToolResult::err(format!("Invalid regex: {e}")),
        };

        let base = if path_str.starts_with('/') {
            PathBuf::from(path_str)
        } else {
            self.services.get_cwd().join(path_str)
        };

        let result = tokio::task::spawn_blocking(move || {
            let mut results = Vec::new();
            let mut files_searched = 0u32;
            let max_results = 500;

            if base.is_file() {
                grep_file(&base, &regex, context, &mut results, max_results);
                files_searched = 1;
            } else if base.is_dir() {
                let walker = walkdir::WalkDir::new(&base)
                    .max_depth(10)
                    .into_iter()
                    .filter_map(|e| e.ok())
                    .filter(|e| e.file_type().is_file());

                for entry in walker {
                    let path = entry.path();
                    if let Some(ref include_pattern) = include {
                        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                        if !glob_match(include_pattern, name) {
                            continue;
                        }
                    }
                    files_searched += 1;
                    grep_file(path, &regex, context, &mut results, max_results);
                    if results.len() >= max_results {
                        break;
                    }
                }
            } else {
                return Err(format!("{} does not exist", base.display()));
            }

            if results.is_empty() {
                Ok(format!("No matches found ({files_searched} files searched)"))
            } else {
                let header = format!("{} match(es) in {} file(s):\n", results.len(), files_searched);
                Ok(header + &results.join("\n"))
            }
        })
        .await
        .unwrap_or_else(|e| Err(format!("Task join error: {e}")));

        match result {
            Ok(output) => ToolResult::ok(output),
            Err(e) => ToolResult::err(e),
        }
    }
}

fn is_likely_binary(path: &std::path::Path) -> bool {
    let mut buf = [0u8; 8192];
    let Ok(mut file) = std::fs::File::open(path) else { return true };
    let Ok(n) = std::io::Read::read(&mut file, &mut buf) else { return true };
    buf[..n].contains(&0)
}

fn grep_file(
    path: &std::path::Path,
    regex: &Regex,
    context: usize,
    results: &mut Vec<String>,
    max_results: usize,
) {
    if is_likely_binary(path) {
        return;
    }

    let content = match std::fs::read_to_string(path) {
        Ok(c) => c,
        Err(_) => return,
    };

    let lines: Vec<&str> = content.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        if results.len() >= max_results {
            return;
        }
        if regex.is_match(line) {
            let start = i.saturating_sub(context);
            let end = (i + context + 1).min(lines.len());

            let mut match_block = format!("{}:{}:", path.display(), i + 1);
            if context > 0 {
                match_block.push('\n');
                for j in start..end {
                    let prefix = if j == i { ">" } else { " " };
                    match_block.push_str(&format!("{prefix} {:>4}| {}\n", j + 1, lines[j]));
                }
            } else {
                match_block.push_str(line);
            }
            results.push(match_block);
        }
    }
}

/// Simple glob matching (*, ?).
fn glob_match(pattern: &str, name: &str) -> bool {
    if pattern == "*" {
        return true;
    }
    if let Some(ext) = pattern.strip_prefix("*.") {
        return name.ends_with(&format!(".{ext}"));
    }
    name.contains(pattern.trim_matches('*'))
}

// ── glob ────────────────────────────────────────────────────────────────────

struct GlobSkill {
    services: Arc<dyn ServiceContainer>,
}

#[async_trait]
impl Skill for GlobSkill {
    fn name(&self) -> &str { "glob" }
    fn description(&self) -> &str { "Find files matching glob pattern" }
    fn parameters(&self) -> serde_json::Value { serde_json::json!({}) }

    async fn execute(&self, args: serde_json::Value) -> ToolResult {
        let pattern = args.get("pattern").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let path_str = args.get("path").and_then(|v| v.as_str()).map(String::from);

        if pattern.is_empty() {
            return ToolResult::err("Pattern cannot be empty");
        }

        let cwd = self.services.get_cwd();
        let base = match path_str {
            Some(ref p) if p.starts_with('/') => PathBuf::from(p),
            Some(ref p) => cwd.join(p),
            None => cwd,
        };

        let result = tokio::task::spawn_blocking(move || {
            let walker = match globwalk::GlobWalkerBuilder::from_patterns(&base, &[pattern.as_str()])
                .max_depth(15)
                .build()
            {
                Ok(w) => w,
                Err(e) => return ToolResult::err(format!("Invalid glob pattern: {e}")),
            };

            let mut entries: Vec<String> = Vec::new();
            for entry in walker.into_iter().filter_map(|e| e.ok()) {
                entries.push(entry.path().display().to_string());
                if entries.len() >= 1000 {
                    entries.push("... (truncated at 1000 results)".into());
                    break;
                }
            }

            if entries.is_empty() {
                ToolResult::ok(format!("No files matching '{}' in {}", pattern, base.display()))
            } else {
                entries.sort();
                ToolResult::ok(entries.join("\n"))
            }
        })
        .await;

        result.unwrap_or_else(|e| ToolResult::err(format!("Task join error: {e}")))
    }
}

// ── regex_replace ──────────────────────────────────────────────────────────

struct RegexReplaceSkill {
    services: Arc<dyn ServiceContainer>,
}

#[async_trait]
impl Skill for RegexReplaceSkill {
    fn name(&self) -> &str { "regex_replace" }
    fn description(&self) -> &str { "Pattern-based find/replace in files" }
    fn parameters(&self) -> serde_json::Value { serde_json::json!({}) }

    async fn execute(&self, args: serde_json::Value) -> ToolResult {
        let path_str = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
        let pattern = args.get("pattern").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let replacement = args.get("replacement").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let count = args.get("count").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let ignore_case = args.get("ignore_case").and_then(|v| v.as_bool()).unwrap_or(false);
        let multiline = args.get("multiline").and_then(|v| v.as_bool()).unwrap_or(false);
        let dotall = args.get("dotall").and_then(|v| v.as_bool()).unwrap_or(false);

        if pattern.is_empty() {
            return ToolResult::err("Pattern cannot be empty");
        }

        let mut flags = String::new();
        if ignore_case { flags.push('i'); }
        if multiline { flags.push('m'); }
        if dotall { flags.push('s'); }

        let full_pattern = if flags.is_empty() {
            pattern.clone()
        } else {
            format!("(?{flags}){pattern}")
        };

        let regex = match Regex::new(&full_pattern) {
            Ok(r) => r,
            Err(e) => return ToolResult::err(format!("Invalid regex: {e}")),
        };

        let path = if path_str.starts_with('/') {
            PathBuf::from(path_str)
        } else {
            self.services.get_cwd().join(path_str)
        };

        let result = tokio::task::spawn_blocking(move || {
            let content = std::fs::read_to_string(&path)
                .map_err(|e| format!("Cannot read {}: {e}", path.display()))?;

            let matches_found = regex.find_iter(&content).count();
            if matches_found == 0 {
                return Ok(format!("No matches for pattern in {}", path.display()));
            }

            let new_content = if count == 0 {
                regex.replace_all(&content, replacement.as_str()).to_string()
            } else {
                regex.replacen(&content, count, replacement.as_str()).to_string()
            };

            let replacements_made = if count == 0 { matches_found } else { count.min(matches_found) };

            std::fs::write(&path, &new_content)
                .map_err(|e| format!("Cannot write {}: {e}", path.display()))?;

            Ok(format!("Replaced {replacements_made} occurrence(s) in {}", path.display()))
        })
        .await
        .unwrap_or_else(|e| Err(format!("Task join error: {e}")));

        match result {
            Ok(msg) => ToolResult::ok(msg),
            Err(e) => ToolResult::err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::permissions::PermissionLevel;
    use crate::skill::services::DefaultServiceContainer;

    fn make_services() -> Arc<dyn ServiceContainer> {
        Arc::new(DefaultServiceContainer::new(
            "/home/rob/NEXUS3/nexus3-rs".into(),
            PermissionLevel::Trusted,
            30.0,
        ))
    }

    #[tokio::test]
    async fn test_grep_in_file() {
        let svc = make_services();
        let skill = GrepSkill { services: svc };
        let result = skill
            .execute(serde_json::json!({
                "pattern": "nexus3",
                "path": "/home/rob/NEXUS3/nexus3-rs/Cargo.toml"
            }))
            .await;
        assert!(result.success());
        assert!(result.output.contains("match"));
    }

    #[tokio::test]
    async fn test_glob_find_rs_files() {
        let svc = make_services();
        let skill = GlobSkill { services: svc };
        let result = skill
            .execute(serde_json::json!({"pattern": "**/*.rs"}))
            .await;
        assert!(result.success());
        assert!(result.output.contains(".rs"));
    }

    #[test]
    fn test_glob_match() {
        assert!(glob_match("*.rs", "main.rs"));
        assert!(!glob_match("*.rs", "main.py"));
        assert!(glob_match("*", "anything"));
    }
}
