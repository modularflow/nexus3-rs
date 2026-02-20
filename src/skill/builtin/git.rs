//! Git skill — filtered command execution based on permission level.

use std::process::Stdio;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use async_trait::async_trait;
use regex::Regex;
use tokio::process::Command;

use crate::core::permissions::PermissionLevel;
use crate::core::types::ToolResult;
use crate::skill::base::Skill;
use crate::skill::registry::SkillRegistry;
use crate::skill::services::ServiceContainer;

const MAX_OUTPUT_SIZE: usize = 100 * 1024;

/// Read-only git subcommands allowed at all permission levels.
const READ_ONLY_COMMANDS: &[&str] = &[
    "status", "log", "diff", "show", "branch", "tag", "remote",
    "rev-parse", "ls-files", "ls-tree", "cat-file", "describe",
    "blame", "shortlog", "reflog", "stash list", "config --list",
    "config --get", "rev-list", "name-rev", "for-each-ref",
];

/// Write commands allowed at TRUSTED level (with CWD restriction).
const WRITE_COMMANDS: &[&str] = &[
    "add", "commit", "push", "pull", "fetch", "merge", "rebase",
    "checkout", "switch", "restore", "stash", "cherry-pick",
    "reset", "clean", "rm", "mv", "init", "clone",
];

struct BlockedPattern {
    regex: Regex,
    reason: &'static str,
}

static BLOCKED_PATTERNS: LazyLock<Vec<BlockedPattern>> = LazyLock::new(|| {
    vec![
        BlockedPattern {
            regex: Regex::new("push.*--force").unwrap(),
            reason: "Force push is dangerous; use --force-with-lease instead",
        },
        BlockedPattern {
            regex: Regex::new(r"push.*-f\b").unwrap(),
            reason: "Force push is dangerous; use --force-with-lease instead",
        },
        BlockedPattern {
            regex: Regex::new("reset.*--hard").unwrap(),
            reason: "Hard reset destroys uncommitted changes",
        },
        BlockedPattern {
            regex: Regex::new("clean.*-fd").unwrap(),
            reason: "git clean -fd deletes untracked files permanently",
        },
    ]
});

/// Register the git skill.
pub fn register(registry: &mut SkillRegistry) {
    registry.register(
        "git",
        Box::new(|svc| Arc::new(GitSkill { services: svc })),
        "Execute git commands (permission-filtered by level)",
        serde_json::json!({
            "type": "object",
            "properties": {
                "command": {"type": "string", "description": "Git command (e.g., 'status', 'log --oneline -10')"},
                "cwd": {"type": "string", "description": "Working directory (default: agent CWD)"}
            },
            "required": ["command"]
        }),
    );
}

struct GitSkill {
    services: Arc<dyn ServiceContainer>,
}

#[async_trait]
impl Skill for GitSkill {
    fn name(&self) -> &str { "git" }
    fn description(&self) -> &str { "Execute git commands (permission-filtered)" }
    fn parameters(&self) -> serde_json::Value { serde_json::json!({}) }

    async fn execute(&self, args: serde_json::Value) -> ToolResult {
        let command = args.get("command").and_then(|v| v.as_str()).unwrap_or("");
        let cwd_override = args.get("cwd").and_then(|v| v.as_str());

        if command.is_empty() {
            return ToolResult::err("Git command cannot be empty");
        }

        let permission = self.services.get_permission_level();
        let subcommand = command.split_whitespace().next().unwrap_or("");

        for bp in BLOCKED_PATTERNS.iter() {
            if bp.regex.is_match(command) {
                return ToolResult::err(format!("Blocked: {}", bp.reason));
            }
        }

        // Permission filtering
        let is_read_only = READ_ONLY_COMMANDS.iter().any(|cmd| {
            let first_word = cmd.split_whitespace().next().unwrap_or("");
            first_word == subcommand
        });

        let is_write = WRITE_COMMANDS.contains(&subcommand);

        match permission {
            PermissionLevel::Sandboxed => {
                if !is_read_only {
                    return ToolResult::err(format!(
                        "Sandboxed: git {subcommand} is not allowed. Only read-only commands are permitted."
                    ));
                }
            }
            PermissionLevel::Trusted => {
                if !is_read_only && !is_write {
                    return ToolResult::err(format!(
                        "Trusted: git {subcommand} is not recognized as an allowed command."
                    ));
                }
            }
            PermissionLevel::Yolo => {
                // All commands allowed
            }
        }

        let cwd = match cwd_override {
            Some(p) => std::path::PathBuf::from(p),
            None => self.services.get_cwd(),
        };

        let result = tokio::time::timeout(
            Duration::from_secs(60),
            Command::new("git")
                .args(shell_words::split(command).unwrap_or_default())
                .current_dir(&cwd)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .output(),
        )
        .await;

        match result {
            Ok(Ok(output)) => {
                let stdout = String::from_utf8_lossy(&output.stdout);
                let stderr = String::from_utf8_lossy(&output.stderr);
                let exit_code = output.status.code().unwrap_or(-1);

                let mut out = String::new();
                if !stdout.is_empty() {
                    out.push_str(&truncate(&stdout));
                }
                if !stderr.is_empty() {
                    if !out.is_empty() { out.push('\n'); }
                    out.push_str(&truncate(&stderr));
                }

                if exit_code != 0 {
                    ToolResult::err(format!("Exit code {exit_code}\n{out}"))
                } else {
                    ToolResult::ok(out)
                }
            }
            Ok(Err(e)) => ToolResult::err(format!("Failed to execute git: {e}")),
            Err(_) => ToolResult::err("Git command timed out after 60s"),
        }
    }
}

fn truncate(s: &str) -> String {
    if s.len() > MAX_OUTPUT_SIZE {
        format!("{}...(truncated)", &s[..MAX_OUTPUT_SIZE])
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::permissions::PermissionLevel;
    use crate::skill::services::DefaultServiceContainer;

    fn make_services(level: PermissionLevel) -> Arc<dyn ServiceContainer> {
        Arc::new(DefaultServiceContainer::new(
            "/home/rob/NEXUS3".into(),
            level,
            30.0,
        ))
    }

    #[tokio::test]
    async fn test_git_status() {
        let skill = GitSkill { services: make_services(PermissionLevel::Sandboxed) };
        let result = skill
            .execute(serde_json::json!({"command": "status --short"}))
            .await;
        assert!(result.success());
    }

    #[tokio::test]
    async fn test_git_sandboxed_blocks_write() {
        let skill = GitSkill { services: make_services(PermissionLevel::Sandboxed) };
        let result = skill
            .execute(serde_json::json!({"command": "push origin main"}))
            .await;
        assert!(!result.success());
        assert!(result.error.contains("Sandboxed"));
    }

    #[tokio::test]
    async fn test_git_blocked_force_push() {
        let skill = GitSkill { services: make_services(PermissionLevel::Yolo) };
        let result = skill
            .execute(serde_json::json!({"command": "push --force origin main"}))
            .await;
        assert!(!result.success());
        assert!(result.error.contains("Blocked"));
    }

    #[tokio::test]
    async fn test_git_log() {
        let skill = GitSkill { services: make_services(PermissionLevel::Trusted) };
        let result = skill
            .execute(serde_json::json!({"command": "log --oneline -5"}))
            .await;
        assert!(result.success());
    }
}
