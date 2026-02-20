//! Path normalization and validation utilities.
//!
//! Core path validation kernel used by permissions, skills, and resolver.
//! Cross-platform: handles Windows backslashes, tilde expansion, symlink resolution.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use crate::core::errors::NexusError;

/// Reason for a path access decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathDecisionReason {
    AllowedUnrestricted,
    AllowedWithinPath,
    DeniedBlocked,
    DeniedOutsideAllowed,
    DeniedNoAllowedPaths,
    DeniedResolutionFailed,
}

/// Result of a path access decision.
#[derive(Debug, Clone)]
pub struct PathDecision {
    pub allowed: bool,
    pub resolved_path: Option<PathBuf>,
    pub reason: PathDecisionReason,
    pub detail: String,
    pub original_path: String,
    pub matched_rule: Option<PathBuf>,
}

/// Shared kernel for path access decisions.
///
/// Single source of truth for path validation logic.
/// Both `validate_path()` and `PathResolver` use this.
pub fn decide_path(
    path: &str,
    allowed_paths: Option<&[PathBuf]>,
    blocked_paths: Option<&[PathBuf]>,
    cwd: Option<&Path>,
) -> PathDecision {
    let original = path.to_string();

    let path_str = if path.is_empty() { "." } else { path };

    // Normalize: Windows backslashes → forward slashes, expand tilde
    let normalized = path_str.replace('\\', "/");
    let expanded = expand_tilde(&normalized);
    let mut p = PathBuf::from(&expanded);

    // Resolve relative paths against cwd
    if let Some(cwd) = cwd {
        if !p.is_absolute() {
            p = cwd.join(&p);
        }
    }

    // Try to resolve (follows symlinks)
    let resolved = match dunce_canonicalize(&p) {
        Ok(r) => r,
        Err(e) => {
            // If file doesn't exist yet, resolve the parent
            if let Some(parent) = p.parent() {
                match dunce_canonicalize(parent) {
                    Ok(parent_resolved) => {
                        if let Some(file_name) = p.file_name() {
                            parent_resolved.join(file_name)
                        } else {
                            return PathDecision {
                                allowed: false,
                                resolved_path: None,
                                reason: PathDecisionReason::DeniedResolutionFailed,
                                detail: format!("Cannot resolve path: {e}"),
                                original_path: original,
                                matched_rule: None,
                            };
                        }
                    }
                    Err(e2) => {
                        return PathDecision {
                            allowed: false,
                            resolved_path: None,
                            reason: PathDecisionReason::DeniedResolutionFailed,
                            detail: format!("Cannot resolve path: {e2}"),
                            original_path: original,
                            matched_rule: None,
                        };
                    }
                }
            } else {
                return PathDecision {
                    allowed: false,
                    resolved_path: None,
                    reason: PathDecisionReason::DeniedResolutionFailed,
                    detail: format!("Cannot resolve path: {e}"),
                    original_path: original,
                    matched_rule: None,
                };
            }
        }
    };

    // Check blocked first (always enforced)
    if let Some(blocked) = blocked_paths {
        for blocked_path in blocked {
            if let Ok(blocked_resolved) = dunce_canonicalize(blocked_path) {
                if resolved.starts_with(&blocked_resolved) {
                    return PathDecision {
                        allowed: false,
                        resolved_path: None,
                        reason: PathDecisionReason::DeniedBlocked,
                        detail: format!("Path is blocked: {}", blocked_path.display()),
                        original_path: original,
                        matched_rule: Some(blocked_path.clone()),
                    };
                }
            }
        }
    }

    // Check allowed paths
    if let Some(allowed) = allowed_paths {
        if allowed.is_empty() {
            return PathDecision {
                allowed: false,
                resolved_path: None,
                reason: PathDecisionReason::DeniedNoAllowedPaths,
                detail: "No allowed paths configured".to_string(),
                original_path: original,
                matched_rule: None,
            };
        }

        for allowed_path in allowed {
            if let Ok(allowed_resolved) = dunce_canonicalize(allowed_path) {
                if resolved.starts_with(&allowed_resolved) {
                    return PathDecision {
                        allowed: true,
                        resolved_path: Some(resolved),
                        reason: PathDecisionReason::AllowedWithinPath,
                        detail: format!(
                            "Path within allowed directory: {}",
                            allowed_path.display()
                        ),
                        original_path: original,
                        matched_rule: Some(allowed_path.clone()),
                    };
                }
            }
        }

        let allowed_str: Vec<String> = allowed.iter().map(|p| p.display().to_string()).collect();
        return PathDecision {
            allowed: false,
            resolved_path: None,
            reason: PathDecisionReason::DeniedOutsideAllowed,
            detail: format!(
                "Path outside allowed directories. Allowed: [{}]",
                allowed_str.join(", ")
            ),
            original_path: original,
            matched_rule: None,
        };
    }

    // No allowed_paths restriction = unrestricted
    PathDecision {
        allowed: true,
        resolved_path: Some(resolved),
        reason: PathDecisionReason::AllowedUnrestricted,
        detail: "Access unrestricted (TRUSTED/YOLO mode)".to_string(),
        original_path: original,
        matched_rule: None,
    }
}

/// Validate path against allowed/blocked lists. Raises NexusError::PathSecurity on denial.
pub fn validate_path(
    path: &str,
    allowed_paths: Option<&[PathBuf]>,
    blocked_paths: Option<&[PathBuf]>,
    cwd: Option<&Path>,
) -> Result<PathBuf, NexusError> {
    let decision = decide_path(path, allowed_paths, blocked_paths, cwd);
    if !decision.allowed {
        return Err(NexusError::PathSecurity(format!(
            "{}: {}",
            decision.original_path, decision.detail
        )));
    }
    Ok(decision.resolved_path.expect("allowed decision must have resolved_path"))
}

/// Normalize a path string: expand tilde, resolve, follow symlinks.
pub fn normalize_path(path: &str) -> Result<PathBuf, NexusError> {
    validate_path(path, None, None, None)
}

/// Format a path for display, keeping it concise.
///
/// Uses relative path if under cwd, otherwise ~ for home.
pub fn display_path(path: &Path) -> String {
    if let Ok(cwd) = std::env::current_dir() {
        if let Ok(relative) = path.strip_prefix(&cwd) {
            let s = relative.display().to_string();
            if s.is_empty() {
                return ".".to_string();
            }
            return s;
        }
    }

    if let Some(home) = dirs::home_dir() {
        if let Ok(relative) = path.strip_prefix(&home) {
            return format!("~/{}", relative.display());
        }
    }

    path.display().to_string()
}

/// Write content to a file atomically using temp file + rename.
pub fn atomic_write_text(path: &Path, content: &str) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or(Path::new("."));
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(content.as_bytes())?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

/// Write bytes to a file atomically using temp file + rename.
pub fn atomic_write_bytes(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or(Path::new("."));
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(data)?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

/// Detect the predominant line ending in content.
pub fn detect_line_ending(content: &str) -> &'static str {
    if content.contains("\r\n") {
        "\r\n"
    } else if content.contains('\r') {
        "\r"
    } else {
        "\n"
    }
}

/// Expand ~ to home directory. No-op if path doesn't start with ~.
fn expand_tilde(path: &str) -> String {
    if path == "~" {
        if let Some(home) = dirs::home_dir() {
            return home.display().to_string();
        }
    }
    if let Some(rest) = path.strip_prefix("~/") {
        if let Some(home) = dirs::home_dir() {
            return format!("{}/{rest}", home.display());
        }
    }
    path.to_string()
}

/// Canonicalize a path, falling back to fs::canonicalize.
/// On Windows, strips the \\?\ prefix that std::fs::canonicalize adds.
fn dunce_canonicalize(path: &Path) -> std::io::Result<PathBuf> {
    let canonical = fs::canonicalize(path)?;
    // On Windows, fs::canonicalize returns \\?\ paths. Strip the prefix.
    #[cfg(windows)]
    {
        let s = canonical.display().to_string();
        if let Some(stripped) = s.strip_prefix(r"\\?\") {
            return Ok(PathBuf::from(stripped));
        }
    }
    Ok(canonical)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_decide_path_unrestricted() {
        let decision = decide_path(".", None, None, None);
        assert!(decision.allowed);
        assert_eq!(decision.reason, PathDecisionReason::AllowedUnrestricted);
    }

    #[test]
    fn test_decide_path_empty_allowed() {
        let allowed: Vec<PathBuf> = vec![];
        let decision = decide_path("/tmp/test", Some(&allowed), None, None);
        assert!(!decision.allowed);
        assert_eq!(decision.reason, PathDecisionReason::DeniedNoAllowedPaths);
    }

    #[test]
    fn test_decide_path_within_allowed() {
        let cwd = std::env::current_dir().unwrap();
        let allowed = vec![cwd.clone()];
        let decision = decide_path(".", Some(&allowed), None, Some(&cwd));
        assert!(decision.allowed);
        assert_eq!(decision.reason, PathDecisionReason::AllowedWithinPath);
    }

    #[test]
    fn test_display_path_relative() {
        let cwd = std::env::current_dir().unwrap();
        let child = cwd.join("test.txt");
        assert_eq!(display_path(&child), "test.txt");
    }

    #[test]
    fn test_display_path_home() {
        if let Some(home) = dirs::home_dir() {
            let under_home = home.join("some_file.txt");
            assert_eq!(display_path(&under_home), "~/some_file.txt");
        }
    }

    #[test]
    fn test_expand_tilde() {
        if dirs::home_dir().is_some() {
            let expanded = expand_tilde("~/test");
            assert!(!expanded.starts_with('~'));
            assert!(expanded.ends_with("test"));
        }
    }

    #[test]
    fn test_detect_line_ending() {
        assert_eq!(detect_line_ending("foo\r\nbar"), "\r\n");
        assert_eq!(detect_line_ending("foo\nbar"), "\n");
        assert_eq!(detect_line_ending("foo\rbar"), "\r");
        assert_eq!(detect_line_ending("foobar"), "\n");
    }
}
