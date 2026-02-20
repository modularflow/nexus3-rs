//! File operation skills: read_file, write_file, edit_file, list_directory, etc.
//!
//! All filesystem I/O is wrapped in `spawn_blocking` to avoid blocking the
//! tokio runtime, since `std::fs` operations are synchronous.

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;

use crate::core::types::ToolResult;
use crate::skill::base::Skill;
use crate::skill::registry::SkillRegistry;
use crate::skill::services::ServiceContainer;

async fn blocking_read_to_string(path: PathBuf) -> Result<String, String> {
    let p = path.clone();
    tokio::task::spawn_blocking(move || {
        std::fs::read_to_string(&p)
            .map_err(|e| format!("Cannot read {}: {e}", p.display()))
    })
    .await
    .unwrap_or_else(|e| Err(format!("Task join error: {e}")))
}

async fn blocking_write(path: PathBuf, content: String) -> Result<(), String> {
    let p = path.clone();
    tokio::task::spawn_blocking(move || {
        std::fs::write(&p, &content)
            .map_err(|e| format!("Cannot write {}: {e}", p.display()))
    })
    .await
    .unwrap_or_else(|e| Err(format!("Task join error: {e}")))
}

/// Resolve and validate a path against allowed paths.
fn resolve_path(raw: &str, services: &dyn ServiceContainer) -> Result<PathBuf, ToolResult> {
    if raw.is_empty() {
        return Err(ToolResult::err("Path cannot be empty"));
    }

    let path = if raw.starts_with('/') || raw.starts_with('~') {
        let expanded = if raw.starts_with('~') {
            dirs::home_dir()
                .unwrap_or_else(|| PathBuf::from("/"))
                .join(&raw[2..])
        } else {
            PathBuf::from(raw)
        };
        expanded
    } else {
        services.get_cwd().join(raw)
    };

    // Normalize (resolve ..)
    let normalized = path_clean::clean(&path);

    // Check allowed paths if set
    if let Some(allowed) = services.get_tool_allowed_paths("_file") {
        let path_str = normalized.to_string_lossy();
        let in_allowed = allowed.iter().any(|ap| path_str.starts_with(&ap.to_string_lossy().to_string()));
        if !in_allowed {
            return Err(ToolResult::err(format!(
                "Path '{}' is outside allowed paths",
                normalized.display()
            )));
        }
    }

    Ok(normalized)
}

/// Register all file operation skills.
pub fn register(registry: &mut SkillRegistry) {
    // read_file
    registry.register(
        "read_file",
        Box::new(|svc| Arc::new(ReadFileSkill { services: svc })),
        "Read file contents with optional line range",
        serde_json::json!({
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": "File path to read"},
                "offset": {"type": "integer", "description": "Start line (1-based)"},
                "limit": {"type": "integer", "description": "Number of lines to read"}
            },
            "required": ["path"]
        }),
    );

    // write_file
    registry.register(
        "write_file",
        Box::new(|svc| Arc::new(WriteFileSkill { services: svc })),
        "Write content to a file (creates or overwrites)",
        serde_json::json!({
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": "File path to write"},
                "content": {"type": "string", "description": "Content to write"}
            },
            "required": ["path", "content"]
        }),
    );

    // edit_file
    registry.register(
        "edit_file",
        Box::new(|svc| Arc::new(EditFileSkill { services: svc })),
        "Replace text in a file (read file first!). Use 'edits' for multiple atomic replacements.",
        serde_json::json!({
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": "File path"},
                "old_string": {"type": "string", "description": "Text to find (single edit)"},
                "new_string": {"type": "string", "description": "Replacement text (single edit)"},
                "replace_all": {"type": "boolean", "description": "Replace all occurrences (single edit)"},
                "edits": {
                    "type": "array",
                    "description": "Batch of edits applied atomically in order",
                    "items": {
                        "type": "object",
                        "properties": {
                            "old_string": {"type": "string"},
                            "new_string": {"type": "string"},
                            "replace_all": {"type": "boolean"}
                        },
                        "required": ["old_string", "new_string"]
                    }
                }
            },
            "required": ["path"]
        }),
    );

    // list_directory
    registry.register(
        "list_directory",
        Box::new(|svc| Arc::new(ListDirectorySkill { services: svc })),
        "List directory contents",
        serde_json::json!({
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": "Directory path"}
            },
            "required": ["path"]
        }),
    );

    // append_file
    registry.register(
        "append_file",
        Box::new(|svc| Arc::new(AppendFileSkill { services: svc })),
        "Append content to a file",
        serde_json::json!({
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": "File path"},
                "content": {"type": "string", "description": "Content to append"}
            },
            "required": ["path", "content"]
        }),
    );

    // mkdir
    registry.register(
        "mkdir",
        Box::new(|svc| Arc::new(MkdirSkill { services: svc })),
        "Create directory (and parents)",
        serde_json::json!({
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": "Directory path to create"}
            },
            "required": ["path"]
        }),
    );

    // file_info
    registry.register(
        "file_info",
        Box::new(|svc| Arc::new(FileInfoSkill { services: svc })),
        "Get file/directory metadata (size, mtime, permissions)",
        serde_json::json!({
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": "File or directory path"}
            },
            "required": ["path"]
        }),
    );

    // edit_lines
    registry.register(
        "edit_lines",
        Box::new(|svc| Arc::new(EditLinesSkill { services: svc })),
        "Replace lines by number (work bottom-to-top for multiple edits)",
        serde_json::json!({
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": "File path"},
                "start_line": {"type": "integer", "description": "Start line (1-based)"},
                "end_line": {"type": "integer", "description": "End line (inclusive, default: start_line)"},
                "new_content": {"type": "string", "description": "Replacement content"}
            },
            "required": ["path", "start_line", "new_content"]
        }),
    );

    // tail
    registry.register(
        "tail",
        Box::new(|svc| Arc::new(TailSkill { services: svc })),
        "Read last N lines of a file (default: 10)",
        serde_json::json!({
            "type": "object",
            "properties": {
                "path": {"type": "string", "description": "File path"},
                "lines": {"type": "integer", "description": "Number of lines (default: 10)"}
            },
            "required": ["path"]
        }),
    );

    // copy_file
    registry.register(
        "copy_file",
        Box::new(|svc| Arc::new(CopyFileSkill { services: svc })),
        "Copy a file to a new location",
        serde_json::json!({
            "type": "object",
            "properties": {
                "source": {"type": "string", "description": "Source file path"},
                "destination": {"type": "string", "description": "Destination path"},
                "overwrite": {"type": "boolean", "description": "Overwrite if exists (default: false)"}
            },
            "required": ["source", "destination"]
        }),
    );

    // rename
    registry.register(
        "rename",
        Box::new(|svc| Arc::new(RenameSkill { services: svc })),
        "Rename or move a file/directory",
        serde_json::json!({
            "type": "object",
            "properties": {
                "source": {"type": "string", "description": "Source path"},
                "destination": {"type": "string", "description": "Destination path"},
                "overwrite": {"type": "boolean", "description": "Overwrite if exists (default: false)"}
            },
            "required": ["source", "destination"]
        }),
    );
}

// ── read_file ───────────────────────────────────────────────────────────────

struct ReadFileSkill {
    services: Arc<dyn ServiceContainer>,
}

#[async_trait]
impl Skill for ReadFileSkill {
    fn name(&self) -> &str { "read_file" }
    fn description(&self) -> &str { "Read file contents with optional line range" }
    fn parameters(&self) -> serde_json::Value { serde_json::json!({}) }

    async fn execute(&self, args: serde_json::Value) -> ToolResult {
        let path_str = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
        let offset = args.get("offset").and_then(|v| v.as_u64()).map(|v| v as usize);
        let limit = args.get("limit").and_then(|v| v.as_u64()).map(|v| v as usize);

        let path = match resolve_path(path_str, self.services.as_ref()) {
            Ok(p) => p,
            Err(e) => return e,
        };

        let content = match blocking_read_to_string(path.clone()).await {
            Ok(c) => c,
            Err(e) => return ToolResult::err(e),
        };

        let lines: Vec<&str> = content.lines().collect();
        let start = offset.unwrap_or(1).saturating_sub(1);
        let end = limit
            .map(|l| (start + l).min(lines.len()))
            .unwrap_or(lines.len());

        if start >= lines.len() {
            return ToolResult::ok(format!("File has {} lines, offset {} is past end.", lines.len(), start + 1));
        }

        let numbered: Vec<String> = lines[start..end]
            .iter()
            .enumerate()
            .map(|(i, line)| format!("{:>6}|{}", start + i + 1, line))
            .collect();

        ToolResult::ok(numbered.join("\n"))
    }
}

// ── write_file ──────────────────────────────────────────────────────────────

struct WriteFileSkill {
    services: Arc<dyn ServiceContainer>,
}

#[async_trait]
impl Skill for WriteFileSkill {
    fn name(&self) -> &str { "write_file" }
    fn description(&self) -> &str { "Write content to a file" }
    fn parameters(&self) -> serde_json::Value { serde_json::json!({}) }

    async fn execute(&self, args: serde_json::Value) -> ToolResult {
        let path_str = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
        let content = args.get("content").and_then(|v| v.as_str()).unwrap_or("").to_string();

        let path = match resolve_path(path_str, self.services.as_ref()) {
            Ok(p) => p,
            Err(e) => return e,
        };

        let content_len = content.len();
        let p = path.clone();
        let write_result = tokio::task::spawn_blocking(move || {
            if let Some(parent) = p.parent() {
                if !parent.exists() {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| format!("Cannot create directory {}: {e}", parent.display()))?;
                }
            }
            std::fs::write(&p, &content)
                .map_err(|e| format!("Cannot write {}: {e}", p.display()))
        })
        .await
        .unwrap_or_else(|e| Err(format!("Task join error: {e}")));

        match write_result {
            Ok(()) => ToolResult::ok(format!("Wrote {content_len} bytes to {}", path.display())),
            Err(e) => ToolResult::err(e),
        }
    }
}

// ── edit_file ───────────────────────────────────────────────────────────────

struct EditFileSkill {
    services: Arc<dyn ServiceContainer>,
}

#[async_trait]
impl Skill for EditFileSkill {
    fn name(&self) -> &str { "edit_file" }
    fn description(&self) -> &str { "Replace text in a file" }
    fn parameters(&self) -> serde_json::Value { serde_json::json!({}) }

    async fn execute(&self, args: serde_json::Value) -> ToolResult {
        let path_str = args.get("path").and_then(|v| v.as_str()).unwrap_or("");

        let path = match resolve_path(path_str, self.services.as_ref()) {
            Ok(p) => p,
            Err(e) => return e,
        };

        let content = match blocking_read_to_string(path.clone()).await {
            Ok(c) => c,
            Err(e) => return ToolResult::err(e),
        };

        // Build the list of edits: either from "edits" array or single old/new params
        let edits: Vec<(String, String, bool)> =
            if let Some(edits_arr) = args.get("edits").and_then(|v| v.as_array()) {
                let mut v = Vec::with_capacity(edits_arr.len());
                for (i, edit) in edits_arr.iter().enumerate() {
                    let old = match edit.get("old_string").and_then(|v| v.as_str()) {
                        Some(s) => s.to_string(),
                        None => return ToolResult::err(format!("edits[{i}]: missing old_string")),
                    };
                    let new = match edit.get("new_string").and_then(|v| v.as_str()) {
                        Some(s) => s.to_string(),
                        None => return ToolResult::err(format!("edits[{i}]: missing new_string")),
                    };
                    let all = edit.get("replace_all").and_then(|v| v.as_bool()).unwrap_or(false);
                    v.push((old, new, all));
                }
                v
            } else {
                let old = args.get("old_string").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let new = args.get("new_string").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let all = args.get("replace_all").and_then(|v| v.as_bool()).unwrap_or(false);
                if old.is_empty() {
                    return ToolResult::err("old_string is required (or provide edits array)");
                }
                vec![(old, new, all)]
            };

        if edits.is_empty() {
            return ToolResult::err("No edits provided");
        }

        // Apply edits sequentially to the content
        let mut result_content = content.clone();
        let mut total_replacements = 0usize;

        for (i, (old, new, replace_all)) in edits.iter().enumerate() {
            if !result_content.contains(old.as_str()) {
                return ToolResult::err(format!(
                    "edits[{i}]: old_string not found in {}. Read the file first.",
                    path.display()
                ));
            }
            if *replace_all {
                total_replacements += result_content.matches(old.as_str()).count();
                result_content = result_content.replace(old.as_str(), new);
            } else {
                total_replacements += 1;
                result_content = result_content.replacen(old.as_str(), new, 1);
            }
        }

        let display_path = path.display().to_string();
        match blocking_write(path, result_content).await {
            Ok(()) => {
                if edits.len() == 1 {
                    ToolResult::ok(format!(
                        "Replaced {total_replacements} occurrence(s) in {display_path}"
                    ))
                } else {
                    ToolResult::ok(format!(
                        "Applied {} edits ({total_replacements} replacement(s)) in {display_path}",
                        edits.len()
                    ))
                }
            }
            Err(e) => ToolResult::err(e),
        }
    }
}

// ── list_directory ──────────────────────────────────────────────────────────

struct ListDirectorySkill {
    services: Arc<dyn ServiceContainer>,
}

#[async_trait]
impl Skill for ListDirectorySkill {
    fn name(&self) -> &str { "list_directory" }
    fn description(&self) -> &str { "List directory contents" }
    fn parameters(&self) -> serde_json::Value { serde_json::json!({}) }

    async fn execute(&self, args: serde_json::Value) -> ToolResult {
        let path_str = args.get("path").and_then(|v| v.as_str()).unwrap_or(".");

        let path = match resolve_path(path_str, self.services.as_ref()) {
            Ok(p) => p,
            Err(e) => return e,
        };

        let result = tokio::task::spawn_blocking(move || {
            if !path.is_dir() {
                return Err(format!("{} is not a directory", path.display()));
            }
            match std::fs::read_dir(&path) {
                Ok(iter) => {
                    let mut items: Vec<_> = iter.filter_map(|e| e.ok()).collect();
                    items.sort_by_key(|e| e.file_name());
                    let entries: Vec<String> = items
                        .iter()
                        .map(|entry| {
                            let name = entry.file_name().to_string_lossy().to_string();
                            let suffix = if entry.file_type().ok().map(|f| f.is_dir()).unwrap_or(false) {
                                "/"
                            } else {
                                ""
                            };
                            format!("{name}{suffix}")
                        })
                        .collect();
                    Ok(entries.join("\n"))
                }
                Err(e) => Err(format!("Cannot list {}: {e}", path.display())),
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

// ── append_file ─────────────────────────────────────────────────────────────

struct AppendFileSkill {
    services: Arc<dyn ServiceContainer>,
}

#[async_trait]
impl Skill for AppendFileSkill {
    fn name(&self) -> &str { "append_file" }
    fn description(&self) -> &str { "Append content to a file" }
    fn parameters(&self) -> serde_json::Value { serde_json::json!({}) }

    async fn execute(&self, args: serde_json::Value) -> ToolResult {
        let path_str = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
        let content = args.get("content").and_then(|v| v.as_str()).unwrap_or("").to_string();

        let path = match resolve_path(path_str, self.services.as_ref()) {
            Ok(p) => p,
            Err(e) => return e,
        };

        let content_len = content.len();
        let p = path.clone();
        let result = tokio::task::spawn_blocking(move || {
            use std::io::Write;
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&p)
                .map_err(|e| format!("Cannot open {}: {e}", p.display()))?;
            file.write_all(content.as_bytes())
                .map_err(|e| format!("Cannot append to {}: {e}", p.display()))
        })
        .await
        .unwrap_or_else(|e| Err(format!("Task join error: {e}")));

        match result {
            Ok(()) => ToolResult::ok(format!("Appended {content_len} bytes to {}", path.display())),
            Err(e) => ToolResult::err(e),
        }
    }
}

// ── mkdir ───────────────────────────────────────────────────────────────────

struct MkdirSkill {
    services: Arc<dyn ServiceContainer>,
}

#[async_trait]
impl Skill for MkdirSkill {
    fn name(&self) -> &str { "mkdir" }
    fn description(&self) -> &str { "Create directory (and parents)" }
    fn parameters(&self) -> serde_json::Value { serde_json::json!({}) }

    async fn execute(&self, args: serde_json::Value) -> ToolResult {
        let path_str = args.get("path").and_then(|v| v.as_str()).unwrap_or("");

        let path = match resolve_path(path_str, self.services.as_ref()) {
            Ok(p) => p,
            Err(e) => return e,
        };

        let p = path.clone();
        let result = tokio::task::spawn_blocking(move || {
            std::fs::create_dir_all(&p)
                .map_err(|e| format!("Cannot create {}: {e}", p.display()))
        })
        .await
        .unwrap_or_else(|e| Err(format!("Task join error: {e}")));

        match result {
            Ok(()) => ToolResult::ok(format!("Created {}", path.display())),
            Err(e) => ToolResult::err(e),
        }
    }
}

// ── file_info ───────────────────────────────────────────────────────────────

struct FileInfoSkill {
    services: Arc<dyn ServiceContainer>,
}

#[async_trait]
impl Skill for FileInfoSkill {
    fn name(&self) -> &str { "file_info" }
    fn description(&self) -> &str { "Get file/directory metadata" }
    fn parameters(&self) -> serde_json::Value { serde_json::json!({}) }

    async fn execute(&self, args: serde_json::Value) -> ToolResult {
        let path_str = args.get("path").and_then(|v| v.as_str()).unwrap_or("");

        let path = match resolve_path(path_str, self.services.as_ref()) {
            Ok(p) => p,
            Err(e) => return e,
        };

        let result = tokio::task::spawn_blocking(move || {
            let metadata = std::fs::metadata(&path)
                .map_err(|e| format!("Cannot stat {}: {e}", path.display()))?;

            let file_type = if metadata.is_dir() {
                "directory"
            } else if metadata.is_file() {
                "file"
            } else if metadata.is_symlink() {
                "symlink"
            } else {
                "other"
            };

            let size = metadata.len();
            let modified = metadata
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| {
                    chrono::DateTime::from_timestamp(d.as_secs() as i64, 0)
                        .map(|dt| dt.format("%Y-%m-%d %H:%M:%S UTC").to_string())
                        .unwrap_or_else(|| "unknown".into())
                })
                .unwrap_or_else(|| "unknown".into());

            Ok(format!(
                "Path: {}\nType: {}\nSize: {} bytes\nModified: {}",
                path.display(), file_type, size, modified
            ))
        })
        .await
        .unwrap_or_else(|e| Err(format!("Task join error: {e}")));

        match result {
            Ok(info) => ToolResult::ok(info),
            Err(e) => ToolResult::err(e),
        }
    }
}

// ── edit_lines ─────────────────────────────────────────────────────────────

struct EditLinesSkill {
    services: Arc<dyn ServiceContainer>,
}

#[async_trait]
impl Skill for EditLinesSkill {
    fn name(&self) -> &str { "edit_lines" }
    fn description(&self) -> &str { "Replace lines by number" }
    fn parameters(&self) -> serde_json::Value { serde_json::json!({}) }

    async fn execute(&self, args: serde_json::Value) -> ToolResult {
        let path_str = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
        let start_line = args.get("start_line").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let end_line = args.get("end_line").and_then(|v| v.as_u64()).map(|v| v as usize);
        let new_content_str = args.get("new_content").and_then(|v| v.as_str()).unwrap_or("").to_string();

        if start_line == 0 {
            return ToolResult::err("start_line must be >= 1");
        }

        let path = match resolve_path(path_str, self.services.as_ref()) {
            Ok(p) => p,
            Err(e) => return e,
        };

        let content = match blocking_read_to_string(path.clone()).await {
            Ok(c) => c,
            Err(e) => return ToolResult::err(e),
        };

        let mut lines: Vec<String> = content.lines().map(String::from).collect();
        let end = end_line.unwrap_or(start_line);
        let start_idx = start_line - 1;
        let end_idx = end.min(lines.len());

        if start_idx >= lines.len() {
            return ToolResult::err(format!(
                "start_line {} exceeds file length ({} lines)",
                start_line,
                lines.len()
            ));
        }

        let new_lines: Vec<String> = new_content_str.lines().map(String::from).collect();
        let replaced_count = end_idx - start_idx;
        lines.splice(start_idx..end_idx, new_lines);

        let result = lines.join("\n");
        let trailing = if content.ends_with('\n') { "\n" } else { "" };
        let display_path = path.display().to_string();

        match blocking_write(path, format!("{result}{trailing}")).await {
            Ok(()) => ToolResult::ok(format!(
                "Replaced lines {start_line}-{end} ({replaced_count} lines) in {display_path}"
            )),
            Err(e) => ToolResult::err(e),
        }
    }
}

// ── tail ───────────────────────────────────────────────────────────────────

struct TailSkill {
    services: Arc<dyn ServiceContainer>,
}

#[async_trait]
impl Skill for TailSkill {
    fn name(&self) -> &str { "tail" }
    fn description(&self) -> &str { "Read last N lines of a file" }
    fn parameters(&self) -> serde_json::Value { serde_json::json!({}) }

    async fn execute(&self, args: serde_json::Value) -> ToolResult {
        let path_str = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
        let n = args.get("lines").and_then(|v| v.as_u64()).unwrap_or(10) as usize;

        let path = match resolve_path(path_str, self.services.as_ref()) {
            Ok(p) => p,
            Err(e) => return e,
        };

        let content = match blocking_read_to_string(path).await {
            Ok(c) => c,
            Err(e) => return ToolResult::err(e),
        };

        let lines: Vec<&str> = content.lines().collect();
        let start = lines.len().saturating_sub(n);
        let numbered: Vec<String> = lines[start..]
            .iter()
            .enumerate()
            .map(|(i, line)| format!("{:>6}|{}", start + i + 1, line))
            .collect();

        ToolResult::ok(numbered.join("\n"))
    }
}

// ── copy_file ──────────────────────────────────────────────────────────────

struct CopyFileSkill {
    services: Arc<dyn ServiceContainer>,
}

#[async_trait]
impl Skill for CopyFileSkill {
    fn name(&self) -> &str { "copy_file" }
    fn description(&self) -> &str { "Copy a file to a new location" }
    fn parameters(&self) -> serde_json::Value { serde_json::json!({}) }

    async fn execute(&self, args: serde_json::Value) -> ToolResult {
        let src_str = args.get("source").and_then(|v| v.as_str()).unwrap_or("");
        let dst_str = args.get("destination").and_then(|v| v.as_str()).unwrap_or("");
        let overwrite = args.get("overwrite").and_then(|v| v.as_bool()).unwrap_or(false);

        let src = match resolve_path(src_str, self.services.as_ref()) {
            Ok(p) => p,
            Err(e) => return e,
        };
        let dst = match resolve_path(dst_str, self.services.as_ref()) {
            Ok(p) => p,
            Err(e) => return e,
        };

        let result = tokio::task::spawn_blocking(move || {
            if !src.exists() {
                return Err(format!("Source does not exist: {}", src.display()));
            }
            if dst.exists() && !overwrite {
                return Err(format!(
                    "Destination exists: {}. Set overwrite=true to replace.",
                    dst.display()
                ));
            }
            if let Some(parent) = dst.parent() {
                if !parent.exists() {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| format!("Cannot create directory: {e}"))?;
                }
            }
            let bytes = std::fs::copy(&src, &dst)
                .map_err(|e| format!("Copy failed: {e}"))?;
            Ok(format!("Copied {} → {} ({bytes} bytes)", src.display(), dst.display()))
        })
        .await
        .unwrap_or_else(|e| Err(format!("Task join error: {e}")));

        match result {
            Ok(msg) => ToolResult::ok(msg),
            Err(e) => ToolResult::err(e),
        }
    }
}

// ── rename ─────────────────────────────────────────────────────────────────

struct RenameSkill {
    services: Arc<dyn ServiceContainer>,
}

#[async_trait]
impl Skill for RenameSkill {
    fn name(&self) -> &str { "rename" }
    fn description(&self) -> &str { "Rename or move a file/directory" }
    fn parameters(&self) -> serde_json::Value { serde_json::json!({}) }

    async fn execute(&self, args: serde_json::Value) -> ToolResult {
        let src_str = args.get("source").and_then(|v| v.as_str()).unwrap_or("");
        let dst_str = args.get("destination").and_then(|v| v.as_str()).unwrap_or("");
        let overwrite = args.get("overwrite").and_then(|v| v.as_bool()).unwrap_or(false);

        let src = match resolve_path(src_str, self.services.as_ref()) {
            Ok(p) => p,
            Err(e) => return e,
        };
        let dst = match resolve_path(dst_str, self.services.as_ref()) {
            Ok(p) => p,
            Err(e) => return e,
        };

        let result = tokio::task::spawn_blocking(move || {
            if !src.exists() {
                return Err(format!("Source does not exist: {}", src.display()));
            }
            if dst.exists() && !overwrite {
                return Err(format!(
                    "Destination exists: {}. Set overwrite=true to replace.",
                    dst.display()
                ));
            }
            if let Some(parent) = dst.parent() {
                if !parent.exists() {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| format!("Cannot create directory: {e}"))?;
                }
            }
            std::fs::rename(&src, &dst)
                .map_err(|e| format!("Rename failed: {e}"))?;
            Ok(format!("Renamed {} → {}", src.display(), dst.display()))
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

    fn make_services(cwd: &str) -> Arc<dyn ServiceContainer> {
        Arc::new(DefaultServiceContainer::new(
            cwd.into(),
            PermissionLevel::Yolo,
            30.0,
        ))
    }

    #[tokio::test]
    async fn test_read_file() {
        let svc = make_services("/tmp");
        let skill = ReadFileSkill { services: svc };
        // Read this file's Cargo.toml
        let result = skill
            .execute(serde_json::json!({"path": "/home/rob/NEXUS3/nexus3-rs/Cargo.toml"}))
            .await;
        assert!(result.success());
        assert!(result.output.contains("nexus3"));
    }

    #[tokio::test]
    async fn test_read_file_not_found() {
        let svc = make_services("/tmp");
        let skill = ReadFileSkill { services: svc };
        let result = skill
            .execute(serde_json::json!({"path": "/nonexistent/file.txt"}))
            .await;
        assert!(!result.success());
    }

    #[tokio::test]
    async fn test_list_directory() {
        let svc = make_services("/tmp");
        let skill = ListDirectorySkill { services: svc };
        let result = skill
            .execute(serde_json::json!({"path": "/tmp"}))
            .await;
        assert!(result.success());
    }

    #[tokio::test]
    async fn test_write_and_read() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("test.txt");
        let svc = make_services(&dir.path().to_string_lossy());

        let write_skill = WriteFileSkill { services: Arc::clone(&svc) };
        let result = write_skill
            .execute(serde_json::json!({
                "path": file_path.to_string_lossy(),
                "content": "hello world"
            }))
            .await;
        assert!(result.success());

        let read_skill = ReadFileSkill { services: svc };
        let result = read_skill
            .execute(serde_json::json!({"path": file_path.to_string_lossy()}))
            .await;
        assert!(result.success());
        assert!(result.output.contains("hello world"));
    }

    #[tokio::test]
    async fn test_edit_file() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("edit.txt");
        std::fs::write(&file_path, "Hello World").unwrap();
        let svc = make_services(&dir.path().to_string_lossy());

        let skill = EditFileSkill { services: svc };
        let result = skill
            .execute(serde_json::json!({
                "path": file_path.to_string_lossy(),
                "old_string": "World",
                "new_string": "Rust"
            }))
            .await;
        assert!(result.success());

        let content = std::fs::read_to_string(&file_path).unwrap();
        assert_eq!(content, "Hello Rust");
    }

    #[tokio::test]
    async fn test_edit_lines() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("lines.txt");
        std::fs::write(&file_path, "line1\nline2\nline3\nline4\n").unwrap();
        let svc = make_services(&dir.path().to_string_lossy());

        let skill = EditLinesSkill { services: svc };
        let result = skill
            .execute(serde_json::json!({
                "path": file_path.to_string_lossy(),
                "start_line": 2,
                "end_line": 3,
                "new_content": "replaced"
            }))
            .await;
        assert!(result.success());

        let content = std::fs::read_to_string(&file_path).unwrap();
        assert!(content.contains("line1\nreplaced\nline4\n"));
    }

    #[tokio::test]
    async fn test_tail() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("tail.txt");
        let content: String = (1..=20).map(|i| format!("line {i}\n")).collect();
        std::fs::write(&file_path, &content).unwrap();
        let svc = make_services(&dir.path().to_string_lossy());

        let skill = TailSkill { services: svc };
        let result = skill
            .execute(serde_json::json!({
                "path": file_path.to_string_lossy(),
                "lines": 5
            }))
            .await;
        assert!(result.success());
        assert!(result.output.contains("line 16"));
        assert!(result.output.contains("line 20"));
        assert!(!result.output.contains("line 10"));
    }

    #[tokio::test]
    async fn test_copy_file() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src.txt");
        let dst = dir.path().join("dst.txt");
        std::fs::write(&src, "copy me").unwrap();
        let svc = make_services(&dir.path().to_string_lossy());

        let skill = CopyFileSkill { services: svc };
        let result = skill
            .execute(serde_json::json!({
                "source": src.to_string_lossy(),
                "destination": dst.to_string_lossy()
            }))
            .await;
        assert!(result.success());
        assert_eq!(std::fs::read_to_string(&dst).unwrap(), "copy me");
        assert!(src.exists()); // source still exists
    }

    #[tokio::test]
    async fn test_rename() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("old.txt");
        let dst = dir.path().join("new.txt");
        std::fs::write(&src, "move me").unwrap();
        let svc = make_services(&dir.path().to_string_lossy());

        let skill = RenameSkill { services: svc };
        let result = skill
            .execute(serde_json::json!({
                "source": src.to_string_lossy(),
                "destination": dst.to_string_lossy()
            }))
            .await;
        assert!(result.success());
        assert_eq!(std::fs::read_to_string(&dst).unwrap(), "move me");
        assert!(!src.exists()); // source removed
    }
}
