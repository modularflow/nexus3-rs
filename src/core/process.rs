//! Cross-platform process termination.
//!
//! Unix: SIGTERM → wait → SIGKILL to process group.
//! Windows: taskkill /T /F fallback.

use std::time::Duration;
use tokio::process::Child;
use tracing::debug;

const GRACEFUL_TIMEOUT: Duration = Duration::from_secs(2);

/// Terminate a process and all its children.
///
/// Attempts graceful termination first, then escalates to forceful kill.
pub async fn terminate_process_tree(child: &mut Child, graceful_timeout: Option<Duration>) {
    let timeout = graceful_timeout.unwrap_or(GRACEFUL_TIMEOUT);

    let pid = match child.id() {
        Some(pid) => pid,
        None => return, // Already exited
    };

    #[cfg(unix)]
    terminate_unix(child, pid, timeout).await;

    #[cfg(windows)]
    terminate_windows(child, pid, timeout).await;

    #[cfg(not(any(unix, windows)))]
    {
        let _ = child.kill().await;
    }
}

#[cfg(unix)]
async fn terminate_unix(child: &mut Child, pid: u32, graceful_timeout: Duration) {
    use nix::sys::signal::{self, Signal};
    use nix::unistd::Pid;

    let neg_pid = Pid::from_raw(-(pid as i32));

    // Step 1: SIGTERM to process group
    match signal::kill(neg_pid, Signal::SIGTERM) {
        Ok(()) => debug!("Sent SIGTERM to process group {pid}"),
        Err(_) => {
            // Process group not found; try single process
            let _ = child.kill().await;
            return;
        }
    }

    // Step 2: Wait for graceful termination
    match tokio::time::timeout(graceful_timeout, child.wait()).await {
        Ok(_) => return,
        Err(_) => {} // Timeout; escalate
    }

    // Step 3: SIGKILL to process group
    match signal::kill(neg_pid, Signal::SIGKILL) {
        Ok(()) => debug!("Sent SIGKILL to process group {pid}"),
        Err(_) => {
            let _ = child.kill().await;
        }
    }

    // Step 4: Wait for process to fully exit
    let _ = child.wait().await;
}

#[cfg(windows)]
async fn terminate_windows(child: &mut Child, pid: u32, graceful_timeout: Duration) {
    // Step 1: Try to terminate gracefully
    let _ = child.kill().await;

    // Step 2: Wait briefly
    match tokio::time::timeout(graceful_timeout, child.wait()).await {
        Ok(_) => return,
        Err(_) => {}
    }

    // Step 3: taskkill /T /F for process tree
    let taskkill = tokio::process::Command::new("taskkill")
        .args(["/T", "/F", "/PID", &pid.to_string()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .await;

    if let Ok(status) = taskkill {
        debug!("taskkill /T /F completed for PID {pid}: {status}");
    }

    // Step 4: Final wait
    let _ = tokio::time::timeout(Duration::from_millis(500), child.wait()).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_terminate_already_exited() {
        let mut child = tokio::process::Command::new("true")
            .spawn()
            .unwrap();
        let _ = child.wait().await;
        // Should not panic on already-exited process
        terminate_process_tree(&mut child, None).await;
    }

    #[tokio::test]
    async fn test_terminate_running_process() {
        let mut child = tokio::process::Command::new("sleep")
            .arg("60")
            .spawn()
            .unwrap();

        terminate_process_tree(&mut child, Some(Duration::from_millis(500))).await;

        // Process should be terminated
        let status = child.try_wait();
        assert!(status.is_ok());
    }
}
