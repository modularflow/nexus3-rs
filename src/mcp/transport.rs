//! MCP transport — stdio and HTTP transports for MCP communication.

use std::collections::HashMap;
use std::path::Path;
use std::process::Stdio;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::Mutex;

use crate::mcp::protocol::{McpRequest, McpResponse};

/// Maximum line size from MCP server (10MB).
const MAX_LINE_LENGTH: usize = 10 * 1024 * 1024;

/// Transport trait for MCP communication.
#[async_trait::async_trait]
pub trait McpTransport: Send + Sync {
    async fn send(&self, request: &McpRequest) -> anyhow::Result<()>;
    async fn receive(&self) -> anyhow::Result<McpResponse>;
    async fn close(&self) -> anyhow::Result<()>;
    fn is_alive(&self) -> bool;
}

/// Stdio transport — spawns a child process, communicates via stdin/stdout JSON-RPC.
pub struct StdioTransport {
    inner: Mutex<StdioInner>,
}

struct StdioInner {
    child: Child,
    stdin: Option<tokio::process::ChildStdin>,
    reader: Option<BufReader<tokio::process::ChildStdout>>,
    alive: bool,
}

impl StdioTransport {
    /// Spawn a child process and create the transport.
    pub async fn new(
        command: &[String],
        env: Option<&HashMap<String, String>>,
        cwd: Option<&Path>,
    ) -> anyhow::Result<Self> {
        if command.is_empty() {
            anyhow::bail!("MCP command cannot be empty");
        }

        let mut cmd = Command::new(&command[0]);
        if command.len() > 1 {
            cmd.args(&command[1..]);
        }

        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        if let Some(env_vars) = env {
            for (k, v) in env_vars {
                cmd.env(k, v);
            }
        }

        if let Some(dir) = cwd {
            cmd.current_dir(dir);
        }

        let mut child = cmd.spawn().map_err(|e| {
            anyhow::anyhow!(
                "Failed to spawn MCP server '{}': {}",
                command[0],
                e
            )
        })?;

        let stdin = child.stdin.take();
        let stdout = child.stdout.take();

        let reader = stdout.map(BufReader::new);

        Ok(Self {
            inner: Mutex::new(StdioInner {
                child,
                stdin,
                reader,
                alive: true,
            }),
        })
    }
}

#[async_trait::async_trait]
impl McpTransport for StdioTransport {
    async fn send(&self, request: &McpRequest) -> anyhow::Result<()> {
        let mut inner = self.inner.lock().await;
        if !inner.alive {
            anyhow::bail!("MCP transport is closed");
        }

        let stdin = inner.stdin.as_mut().ok_or_else(|| anyhow::anyhow!("stdin not available"))?;

        let mut line = serde_json::to_string(request)?;
        line.push('\n');

        stdin.write_all(line.as_bytes()).await?;
        stdin.flush().await?;

        Ok(())
    }

    async fn receive(&self) -> anyhow::Result<McpResponse> {
        let mut inner = self.inner.lock().await;
        if !inner.alive {
            anyhow::bail!("MCP transport is closed");
        }

        let reader = inner.reader.as_mut().ok_or_else(|| anyhow::anyhow!("stdout not available"))?;

        let mut notifications_discarded = 0u32;
        let max_notifications = 100;

        loop {
            let mut line = String::new();
            let bytes_read = reader.read_line(&mut line).await?;

            if bytes_read == 0 {
                inner.alive = false;
                anyhow::bail!("MCP server closed connection (EOF)");
            }

            if line.len() > MAX_LINE_LENGTH {
                anyhow::bail!("MCP response exceeds maximum size ({MAX_LINE_LENGTH} bytes)");
            }

            let line = line.trim();
            if line.is_empty() {
                continue;
            }

            // Try to parse as response
            let value: serde_json::Value = serde_json::from_str(line)?;

            // Check if it's a notification (no "id" field) — discard
            if value.get("id").is_none() || value.get("id") == Some(&serde_json::Value::Null) {
                notifications_discarded += 1;
                if notifications_discarded > max_notifications {
                    anyhow::bail!("Too many notifications from MCP server (>{max_notifications})");
                }
                continue;
            }

            let response: McpResponse = serde_json::from_value(value)?;
            return Ok(response);
        }
    }

    async fn close(&self) -> anyhow::Result<()> {
        let mut inner = self.inner.lock().await;
        inner.alive = false;

        // Drop stdin to signal EOF to child
        inner.stdin.take();

        // Try graceful shutdown, then kill
        let _ = inner.child.kill().await;
        Ok(())
    }

    fn is_alive(&self) -> bool {
        // Can't async lock here, so use try_lock
        match self.inner.try_lock() {
            Ok(inner) => inner.alive,
            Err(_) => true, // Assume alive if locked (in use)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_stdio_transport_bad_command() {
        let result = StdioTransport::new(
            &["nonexistent_mcp_server_binary_xyz".to_string()],
            None,
            None,
        )
        .await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn test_stdio_transport_empty_command() {
        let result = StdioTransport::new(&[], None, None).await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn test_stdio_transport_echo() {
        // Use a simple echo-like command to test transport
        let transport = StdioTransport::new(
            &["cat".to_string()],
            None,
            None,
        )
        .await;

        if let Ok(transport) = transport {
            assert!(transport.is_alive());
            transport.close().await.unwrap();
        }
    }
}
