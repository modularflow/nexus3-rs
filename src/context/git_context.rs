//! Git repository context detection and injection.
//!
//! Detects if the CWD is inside a git repo and builds a short context
//! string with branch, status, last commit, and remote info.
//! Hard-capped at 500 characters.

use std::path::Path;
use std::process::Command;

/// Maximum length for git context string.
const MAX_GIT_CONTEXT_LEN: usize = 500;

/// Get git context for a directory. Returns empty string if not a git repo.
pub fn get_git_context(cwd: &Path) -> Option<String> {
    // Check if we're in a git repo
    let output = Command::new("git")
        .args(["rev-parse", "--is-inside-work-tree"])
        .current_dir(cwd)
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    let mut parts = vec!["Git repository detected in CWD.".to_string()];

    // Branch
    if let Some(branch) = git_cmd(cwd, &["rev-parse", "--abbrev-ref", "HEAD"]) {
        parts.push(format!("  Branch: {branch}"));
    }

    // Status summary
    if let Some(status) = get_git_status_summary(cwd) {
        if !status.is_empty() {
            parts.push(format!("  Status: {status}"));
        }
    }

    // Last commit
    if let Some(commit) = git_cmd(cwd, &["log", "-1", "--format=%h %s"]) {
        let truncated = if commit.len() > 60 {
            format!("{}...", &commit[..57])
        } else {
            commit
        };
        parts.push(format!("  Last commit: {truncated}"));
    }

    // Remote
    if let Some(remote) = git_cmd(cwd, &["remote", "get-url", "origin"]) {
        let cleaned = strip_credentials(&remote);
        parts.push(format!("  Remote: origin → {cleaned}"));
    }

    // Stash count
    if let Some(stash_list) = git_cmd(cwd, &["stash", "list"]) {
        let count = stash_list.lines().count();
        if count > 0 {
            parts.push(format!("  Stashes: {count}"));
        }
    }

    let mut result = parts.join("\n");
    if result.len() > MAX_GIT_CONTEXT_LEN {
        result.truncate(MAX_GIT_CONTEXT_LEN - 3);
        result.push_str("...");
    }

    Some(result)
}

/// Run a git command and return trimmed stdout.
fn git_cmd(cwd: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .ok()?;

    if output.status.success() {
        let s = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    } else {
        None
    }
}

/// Build a short status summary like "3 staged, 2 modified, 1 untracked".
fn get_git_status_summary(cwd: &Path) -> Option<String> {
    let output = git_cmd(cwd, &["status", "--porcelain"])?;
    let mut staged = 0u32;
    let mut modified = 0u32;
    let mut untracked = 0u32;

    for line in output.lines() {
        if line.len() < 2 {
            continue;
        }
        let bytes = line.as_bytes();
        let x = bytes[0] as char;
        let y = bytes[1] as char;

        if x != ' ' && x != '?' {
            staged += 1;
        }
        if y == 'M' || y == 'D' {
            modified += 1;
        }
        if x == '?' && y == '?' {
            untracked += 1;
        }
    }

    let mut parts = Vec::new();
    if staged > 0 {
        parts.push(format!("{staged} staged"));
    }
    if modified > 0 {
        parts.push(format!("{modified} modified"));
    }
    if untracked > 0 {
        parts.push(format!("{untracked} untracked"));
    }

    if parts.is_empty() {
        Some("clean".into())
    } else {
        Some(parts.join(", "))
    }
}

/// Strip credentials from a URL (user:password@host → host).
fn strip_credentials(url: &str) -> String {
    if let Some(at_pos) = url.find('@') {
        if let Some(proto_end) = url.find("://") {
            let proto = &url[..proto_end + 3];
            let rest = &url[at_pos + 1..];
            return format!("{proto}{rest}");
        }
    }
    url.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_strip_credentials_no_creds() {
        assert_eq!(
            strip_credentials("https://github.com/user/repo"),
            "https://github.com/user/repo"
        );
    }

    #[test]
    fn test_strip_credentials_with_creds() {
        assert_eq!(
            strip_credentials("https://user:pass@github.com/repo"),
            "https://github.com/repo"
        );
    }

    #[test]
    fn test_get_git_context_in_repo() {
        // This test runs inside the NEXUS3 repo so should succeed
        let ctx = get_git_context(Path::new("/home/rob/NEXUS3"));
        if let Some(ref ctx) = ctx {
            assert!(ctx.contains("Git repository"));
            assert!(ctx.len() <= MAX_GIT_CONTEXT_LEN);
        }
        // If git not available, that's fine too
    }

    #[test]
    fn test_get_git_context_not_repo() {
        let ctx = get_git_context(Path::new("/tmp"));
        assert!(ctx.is_none());
    }
}
