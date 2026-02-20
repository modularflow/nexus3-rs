//! Execution skills: bash_safe, shell_UNSAFE, run_python.

use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use tokio::io::AsyncReadExt;
use tokio::process::Command;

use crate::core::process::terminate_process_tree;
use crate::core::types::ToolResult;
use crate::skill::base::Skill;
use crate::skill::registry::SkillRegistry;
use crate::skill::services::ServiceContainer;

/// Max output size to prevent memory exhaustion.
const MAX_OUTPUT_SIZE: usize = 100 * 1024;

/// Register execution skills.
pub fn register(registry: &mut SkillRegistry) {
    registry.register(
        "bash_safe",
        Box::new(|svc| Arc::new(BashSafeSkill { services: svc })),
        "Execute shell commands (shlex-split, no shell operators)",
        serde_json::json!({
            "type": "object",
            "properties": {
                "command": {"type": "string", "description": "Command to execute"},
                "timeout": {"type": "integer", "description": "Timeout in seconds (default 30)"}
            },
            "required": ["command"]
        }),
    );

    registry.register(
        "shell_UNSAFE",
        Box::new(|svc| Arc::new(ShellUnsafeSkill { services: svc })),
        "Execute shell=True commands (pipes work, injection-vulnerable)",
        serde_json::json!({
            "type": "object",
            "properties": {
                "command": {"type": "string", "description": "Shell command to execute"},
                "timeout": {"type": "integer", "description": "Timeout in seconds (default 30)"}
            },
            "required": ["command"]
        }),
    );

    registry.register(
        "run_python",
        Box::new(|svc| Arc::new(RunPythonSkill { services: svc })),
        "Execute Python code",
        serde_json::json!({
            "type": "object",
            "properties": {
                "code": {"type": "string", "description": "Python code to execute"},
                "timeout": {"type": "integer", "description": "Timeout in seconds (default 30)"}
            },
            "required": ["code"]
        }),
    );
}

fn truncate_output(output: &str) -> String {
    if output.len() > MAX_OUTPUT_SIZE {
        let truncated = &output[..MAX_OUTPUT_SIZE];
        format!("{truncated}\n... (output truncated at {MAX_OUTPUT_SIZE} bytes)")
    } else {
        output.to_string()
    }
}

/// Format combined stdout/stderr into a ToolResult.
fn format_command_output(stdout: &[u8], stderr: &[u8], exit_code: i32) -> ToolResult {
    let stdout_str = String::from_utf8_lossy(stdout);
    let stderr_str = String::from_utf8_lossy(stderr);

    let mut out = String::new();
    if !stdout_str.is_empty() {
        out.push_str(&truncate_output(&stdout_str));
    }
    if !stderr_str.is_empty() {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str("STDERR:\n");
        out.push_str(&truncate_output(&stderr_str));
    }

    if exit_code != 0 {
        ToolResult::err(format!("Exit code {exit_code}\n{out}"))
    } else {
        ToolResult::ok(out)
    }
}

/// Read all bytes from an optional pipe (up to MAX_OUTPUT_SIZE).
async fn drain_pipe(pipe: Option<tokio::process::ChildStdout>) -> Vec<u8> {
    let Some(mut pipe) = pipe else { return Vec::new() };
    let mut buf = Vec::with_capacity(8192);
    let _ = pipe.read_to_end(&mut buf).await;
    buf.truncate(MAX_OUTPUT_SIZE);
    buf
}

/// Read all bytes from an optional stderr pipe (up to MAX_OUTPUT_SIZE).
async fn drain_stderr(pipe: Option<tokio::process::ChildStderr>) -> Vec<u8> {
    let Some(mut pipe) = pipe else { return Vec::new() };
    let mut buf = Vec::with_capacity(8192);
    let _ = pipe.read_to_end(&mut buf).await;
    buf.truncate(MAX_OUTPUT_SIZE);
    buf
}

/// Spawn a command in its own process group, enforce a timeout, and
/// terminate the entire process tree if the timeout fires.
async fn run_with_process_group(
    mut cmd: Command,
    timeout: Duration,
    timeout_msg: &str,
) -> ToolResult {
    #[cfg(unix)]
    cmd.process_group(0);

    cmd.stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return ToolResult::err(format!("Failed to execute: {e}")),
    };

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();

    let stdout_task = tokio::spawn(drain_pipe(stdout_pipe));
    let stderr_task = tokio::spawn(drain_stderr(stderr_pipe));

    match tokio::time::timeout(timeout, child.wait()).await {
        Ok(Ok(status)) => {
            let stdout = stdout_task.await.unwrap_or_default();
            let stderr = stderr_task.await.unwrap_or_default();
            format_command_output(&stdout, &stderr, status.code().unwrap_or(-1))
        }
        Ok(Err(e)) => {
            stdout_task.abort();
            stderr_task.abort();
            ToolResult::err(format!("Failed to execute: {e}"))
        }
        Err(_) => {
            terminate_process_tree(&mut child, None).await;

            // Collect partial output (pipes close after kill)
            let stdout = tokio::time::timeout(Duration::from_millis(500), stdout_task)
                .await
                .ok()
                .and_then(|r| r.ok())
                .unwrap_or_default();
            let stderr = tokio::time::timeout(Duration::from_millis(500), stderr_task)
                .await
                .ok()
                .and_then(|r| r.ok())
                .unwrap_or_default();

            let stdout_str = String::from_utf8_lossy(&stdout);
            let stderr_str = String::from_utf8_lossy(&stderr);
            let mut msg = timeout_msg.to_string();
            if !stdout_str.is_empty() || !stderr_str.is_empty() {
                msg.push_str("\n\nPartial output:\n");
                if !stdout_str.is_empty() {
                    msg.push_str(&truncate_output(&stdout_str));
                }
                if !stderr_str.is_empty() {
                    if !stdout_str.is_empty() {
                        msg.push('\n');
                    }
                    msg.push_str("STDERR:\n");
                    msg.push_str(&truncate_output(&stderr_str));
                }
            }
            ToolResult::err(msg)
        }
    }
}

// ── bash_safe ───────────────────────────────────────────────────────────────

struct BashSafeSkill {
    services: Arc<dyn ServiceContainer>,
}

#[async_trait]
impl Skill for BashSafeSkill {
    fn name(&self) -> &str { "bash_safe" }
    fn description(&self) -> &str { "Execute shell commands (no shell operators)" }
    fn parameters(&self) -> serde_json::Value { serde_json::json!({}) }

    async fn execute(&self, args: serde_json::Value) -> ToolResult {
        let command = args.get("command").and_then(|v| v.as_str()).unwrap_or("");
        let timeout_secs = args.get("timeout").and_then(|v| v.as_u64()).unwrap_or(30);

        if command.is_empty() {
            return ToolResult::err("Command cannot be empty");
        }

        let parts = match shell_words::split(command) {
            Ok(p) if p.is_empty() => return ToolResult::err("Command cannot be empty"),
            Ok(p) => p,
            Err(e) => return ToolResult::err(format!("Invalid command syntax: {e}")),
        };

        let cwd = self.services.get_cwd();
        let mut cmd = Command::new(&parts[0]);
        cmd.args(&parts[1..]).current_dir(&cwd);

        run_with_process_group(
            cmd,
            Duration::from_secs(timeout_secs),
            &format!("Command timed out after {timeout_secs}s"),
        )
        .await
    }
}

// ── shell_UNSAFE ────────────────────────────────────────────────────────────

struct ShellUnsafeSkill {
    services: Arc<dyn ServiceContainer>,
}

#[async_trait]
impl Skill for ShellUnsafeSkill {
    fn name(&self) -> &str { "shell_UNSAFE" }
    fn description(&self) -> &str { "Execute shell commands (pipes work)" }
    fn parameters(&self) -> serde_json::Value { serde_json::json!({}) }

    async fn execute(&self, args: serde_json::Value) -> ToolResult {
        let command = args.get("command").and_then(|v| v.as_str()).unwrap_or("");
        let timeout_secs = args.get("timeout").and_then(|v| v.as_u64()).unwrap_or(30);

        if command.is_empty() {
            return ToolResult::err("Command cannot be empty");
        }

        let cwd = self.services.get_cwd();
        let mut cmd = Command::new("sh");
        cmd.args(["-c", command]).current_dir(&cwd);

        run_with_process_group(
            cmd,
            Duration::from_secs(timeout_secs),
            &format!("Command timed out after {timeout_secs}s"),
        )
        .await
    }
}

// ── run_python ──────────────────────────────────────────────────────────────

struct RunPythonSkill {
    services: Arc<dyn ServiceContainer>,
}

#[async_trait]
impl Skill for RunPythonSkill {
    fn name(&self) -> &str { "run_python" }
    fn description(&self) -> &str { "Execute Python code" }
    fn parameters(&self) -> serde_json::Value { serde_json::json!({}) }

    async fn execute(&self, args: serde_json::Value) -> ToolResult {
        let code = args.get("code").and_then(|v| v.as_str()).unwrap_or("");
        let timeout_secs = args.get("timeout").and_then(|v| v.as_u64()).unwrap_or(30);

        if code.is_empty() {
            return ToolResult::err("Code cannot be empty");
        }

        let cwd = self.services.get_cwd();
        let mut cmd = Command::new("python3");
        cmd.args(["-c", code]).current_dir(&cwd);

        run_with_process_group(
            cmd,
            Duration::from_secs(timeout_secs),
            &format!("Python timed out after {timeout_secs}s"),
        )
        .await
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
            PermissionLevel::Yolo,
            30.0,
        ))
    }

    #[tokio::test]
    async fn test_bash_safe_echo() {
        let skill = BashSafeSkill { services: make_services() };
        let result = skill
            .execute(serde_json::json!({"command": "echo hello"}))
            .await;
        assert!(result.success());
        assert!(result.output.contains("hello"));
    }

    #[tokio::test]
    async fn test_bash_safe_empty() {
        let skill = BashSafeSkill { services: make_services() };
        let result = skill
            .execute(serde_json::json!({"command": ""}))
            .await;
        assert!(!result.success());
    }

    #[tokio::test]
    async fn test_shell_unsafe_pipe() {
        let skill = ShellUnsafeSkill { services: make_services() };
        let result = skill
            .execute(serde_json::json!({"command": "echo hello | tr 'h' 'H'"}))
            .await;
        assert!(result.success());
        assert!(result.output.contains("Hello"));
    }
}
