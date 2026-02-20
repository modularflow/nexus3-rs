//! Configuration schema (serde-based, equivalent to Python's Pydantic models).
//!
//! Config: root with providers, default_model, permissions, compaction, etc.
//! ProviderConfig: type, api_key_env, base_url, models, timeout, retries.
//! ModelConfig: id, context_window, reasoning, guidance.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

// ── Provider types ──────────────────────────────────────────────────────────

/// Provider type: openrouter, openai, azure, anthropic, ollama, vllm.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderType {
    #[default]
    Openrouter,
    Openai,
    Azure,
    Anthropic,
    Ollama,
    Vllm,
}

/// Authentication method for API requests.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AuthMethod {
    #[default]
    Bearer,
    ApiKey,
    XApiKey,
    None,
}

// ── Model config ────────────────────────────────────────────────────────────

/// Configuration for a model under a provider.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelConfig {
    pub id: String,
    #[serde(default = "default_context_window")]
    pub context_window: u32,
    #[serde(default)]
    pub reasoning: bool,
    #[serde(default)]
    pub guidance: Option<String>,
    /// Optional: route to a specific named provider (for top-level model aliases)
    #[serde(default)]
    pub provider: Option<String>,
}

fn default_context_window() -> u32 {
    131072
}

// ── Provider config ─────────────────────────────────────────────────────────

/// LLM provider configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderConfig {
    #[serde(default, rename = "type")]
    pub provider_type: ProviderType,
    #[serde(default = "default_api_key_env")]
    pub api_key_env: String,
    #[serde(default = "default_base_url")]
    pub base_url: String,
    #[serde(default)]
    pub auth_method: AuthMethod,
    #[serde(default)]
    pub extra_headers: HashMap<String, String>,
    #[serde(default)]
    pub api_version: Option<String>,
    #[serde(default)]
    pub deployment: Option<String>,
    #[serde(default)]
    pub models: HashMap<String, ModelConfig>,
    #[serde(default = "default_request_timeout")]
    pub request_timeout: f64,
    #[serde(default = "default_max_retries")]
    pub max_retries: u32,
    #[serde(default = "default_retry_backoff")]
    pub retry_backoff: f64,
    #[serde(default = "default_true")]
    pub prompt_caching: bool,
    #[serde(default)]
    pub allow_insecure_http: bool,
    #[serde(default = "default_true")]
    pub verify_ssl: bool,
    #[serde(default)]
    pub ssl_ca_cert: Option<PathBuf>,
}

fn default_api_key_env() -> String {
    "OPENROUTER_API_KEY".into()
}
fn default_base_url() -> String {
    "https://openrouter.ai/api/v1".into()
}
fn default_request_timeout() -> f64 {
    120.0
}
fn default_max_retries() -> u32 {
    3
}
fn default_retry_backoff() -> f64 {
    1.5
}
fn default_true() -> bool {
    true
}

// ── MCP config ──────────────────────────────────────────────────────────────

/// Configuration for an MCP server.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MCPServerConfig {
    pub name: String,
    #[serde(default)]
    pub command: Option<serde_json::Value>, // String or list of strings
    #[serde(default)]
    pub args: Option<Vec<String>>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub env: Option<HashMap<String, String>>,
    #[serde(default)]
    pub env_passthrough: Option<Vec<String>>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl MCPServerConfig {
    /// Get command as a list of strings, merging command + args if needed.
    pub fn get_command_list(&self) -> Vec<String> {
        match &self.command {
            Some(serde_json::Value::Array(arr)) => {
                arr.iter().filter_map(|v| v.as_str().map(String::from)).collect()
            }
            Some(serde_json::Value::String(s)) => {
                let mut cmd = vec![s.clone()];
                if let Some(ref args) = self.args {
                    cmd.extend(args.iter().cloned());
                }
                cmd
            }
            _ => Vec::new(),
        }
    }
}

// ── Permission config ───────────────────────────────────────────────────────

/// Per-tool permission configuration in config.json.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ToolPermissionConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub allowed_paths: Option<Vec<String>>,
    #[serde(default)]
    pub timeout: Option<f64>,
    #[serde(default)]
    pub requires_confirmation: Option<bool>,
}

/// Custom permission preset in config.json.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PermissionPresetConfig {
    #[serde(default)]
    pub extends: Option<String>,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub allowed_paths: Option<Vec<String>>,
    #[serde(default)]
    pub blocked_paths: Vec<String>,
    #[serde(default)]
    pub network_access: Option<bool>,
    #[serde(default)]
    pub tool_permissions: HashMap<String, ToolPermissionConfig>,
    #[serde(default)]
    pub default_tool_timeout: Option<f64>,
}

/// Top-level permissions configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PermissionsConfig {
    #[serde(default = "default_sandboxed")]
    pub default_preset: String,
    #[serde(default)]
    pub presets: HashMap<String, PermissionPresetConfig>,
    #[serde(default = "default_destructive_tools")]
    pub destructive_tools: Vec<String>,
}

impl Default for PermissionsConfig {
    fn default() -> Self {
        Self {
            default_preset: default_sandboxed(),
            presets: HashMap::new(),
            destructive_tools: default_destructive_tools(),
        }
    }
}

fn default_sandboxed() -> String {
    "sandboxed".into()
}

fn default_destructive_tools() -> Vec<String> {
    vec![
        "write_file".into(),
        "edit_file".into(),
        "bash_safe".into(),
        "shell_UNSAFE".into(),
        "run_python".into(),
        "nexus_destroy".into(),
        "nexus_shutdown".into(),
    ]
}

// ── Compaction config ───────────────────────────────────────────────────────

/// Compaction configuration (context summarization).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompactionConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default = "default_summary_budget_ratio")]
    pub summary_budget_ratio: f64,
    #[serde(default = "default_recent_preserve_ratio")]
    pub recent_preserve_ratio: f64,
    #[serde(default = "default_trigger_threshold")]
    pub trigger_threshold: f64,
    #[serde(default = "default_true")]
    pub redact_secrets: bool,
}

impl Default for CompactionConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            model: None,
            summary_budget_ratio: default_summary_budget_ratio(),
            recent_preserve_ratio: default_recent_preserve_ratio(),
            trigger_threshold: default_trigger_threshold(),
            redact_secrets: true,
        }
    }
}

fn default_summary_budget_ratio() -> f64 {
    0.25
}
fn default_recent_preserve_ratio() -> f64 {
    0.25
}
fn default_trigger_threshold() -> f64 {
    0.9
}

// ── Clipboard config ────────────────────────────────────────────────────────

/// Clipboard configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClipboardConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub inject_into_context: bool,
    #[serde(default = "default_max_injected_entries")]
    pub max_injected_entries: u32,
    #[serde(default = "default_true")]
    pub show_source_in_injection: bool,
    #[serde(default = "default_max_entry_bytes")]
    pub max_entry_bytes: usize,
    #[serde(default = "default_warn_entry_bytes")]
    pub warn_entry_bytes: usize,
    #[serde(default)]
    pub default_ttl_seconds: Option<u64>,
}

impl Default for ClipboardConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            inject_into_context: true,
            max_injected_entries: default_max_injected_entries(),
            show_source_in_injection: true,
            max_entry_bytes: default_max_entry_bytes(),
            warn_entry_bytes: default_warn_entry_bytes(),
            default_ttl_seconds: None,
        }
    }
}

fn default_max_injected_entries() -> u32 {
    10
}
fn default_max_entry_bytes() -> usize {
    1024 * 1024
}
fn default_warn_entry_bytes() -> usize {
    100 * 1024
}

// ── Context config ──────────────────────────────────────────────────────────

/// Context loading configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextConfig {
    #[serde(default = "default_ancestor_depth")]
    pub ancestor_depth: u32,
    #[serde(default = "default_instruction_files")]
    pub instruction_files: Vec<String>,
}

impl Default for ContextConfig {
    fn default() -> Self {
        Self {
            ancestor_depth: default_ancestor_depth(),
            instruction_files: default_instruction_files(),
        }
    }
}

fn default_ancestor_depth() -> u32 {
    2
}

fn default_instruction_files() -> Vec<String> {
    vec![
        "NEXUS.md".into(),
        "AGENTS.md".into(),
        "CLAUDE.md".into(),
        "README.md".into(),
    ]
}

// ── Server config ───────────────────────────────────────────────────────────

/// Server configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerConfig {
    #[serde(default = "default_host")]
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default = "default_log_level")]
    pub log_level: String,
    /// Idle timeout in seconds (0 = disabled). Server shuts down after this
    /// period of no RPC activity. Default: 1800 (30 minutes).
    #[serde(default = "default_idle_timeout")]
    pub idle_timeout_secs: u64,
}

fn default_idle_timeout() -> u64 {
    1800
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            host: default_host(),
            port: default_port(),
            log_level: default_log_level(),
            idle_timeout_secs: default_idle_timeout(),
        }
    }
}

fn default_host() -> String {
    "127.0.0.1".into()
}
fn default_port() -> u16 {
    8765
}
fn default_log_level() -> String {
    "INFO".into()
}

// ── Root config ─────────────────────────────────────────────────────────────

/// Resolved model: provider name + model config.
#[derive(Debug, Clone)]
pub struct ResolvedModel {
    pub model_id: String,
    pub context_window: u32,
    pub reasoning: bool,
    pub alias: String,
    pub provider_name: String,
    pub guidance: Option<String>,
}

/// Root configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "default_default_model")]
    pub default_model: String,
    #[serde(default)]
    pub providers: HashMap<String, ProviderConfig>,
    /// Top-level model aliases (can reference specific providers via `provider` field)
    #[serde(default)]
    pub models: HashMap<String, ModelConfig>,
    #[serde(default = "default_true")]
    pub stream_output: bool,
    #[serde(default = "default_max_tool_iterations")]
    pub max_tool_iterations: u32,
    #[serde(default = "default_default_permission_level")]
    pub default_permission_level: String,
    #[serde(default = "default_skill_timeout")]
    pub skill_timeout: f64,
    #[serde(default = "default_max_concurrent_tools")]
    pub max_concurrent_tools: u32,
    #[serde(default)]
    pub permissions: PermissionsConfig,
    #[serde(default)]
    pub compaction: CompactionConfig,
    #[serde(default)]
    pub clipboard: ClipboardConfig,
    #[serde(default)]
    pub context: ContextConfig,
    #[serde(default)]
    pub mcp_servers: Vec<MCPServerConfig>,
    #[serde(default)]
    pub server: ServerConfig,
}

fn default_default_model() -> String {
    "sonnet".into()
}
fn default_max_tool_iterations() -> u32 {
    100
}
fn default_skill_timeout() -> f64 {
    120.0
}
fn default_default_permission_level() -> String {
    "trusted".into()
}
fn default_max_concurrent_tools() -> u32 {
    10
}

impl Default for Config {
    fn default() -> Self {
        Self {
            default_model: default_default_model(),
            providers: HashMap::new(),
            models: HashMap::new(),
            stream_output: true,
            max_tool_iterations: default_max_tool_iterations(),
            default_permission_level: default_default_permission_level(),
            skill_timeout: default_skill_timeout(),
            max_concurrent_tools: default_max_concurrent_tools(),
            permissions: PermissionsConfig::default(),
            compaction: CompactionConfig::default(),
            clipboard: ClipboardConfig::default(),
            context: ContextConfig::default(),
            mcp_servers: Vec::new(),
            server: ServerConfig::default(),
        }
    }
}

impl Config {
    /// Find which provider owns a model alias.
    ///
    /// Searches top-level `models` first (explicit provider routing),
    /// then searches each provider's `models` map.
    pub fn find_model(&self, alias: &str) -> Option<(String, ModelConfig)> {
        // Check top-level models (which may have explicit provider routing)
        if let Some(model) = self.models.get(alias) {
            if let Some(ref provider_name) = model.provider {
                return Some((provider_name.clone(), model.clone()));
            }
            // Top-level model without explicit provider: find first matching provider
            for (provider_name, provider_config) in &self.providers {
                if provider_config.models.contains_key(alias) {
                    return Some((
                        provider_name.clone(),
                        provider_config.models[alias].clone(),
                    ));
                }
            }
            // Top-level model with no matching provider: use first provider
            if let Some((provider_name, _)) = self.providers.iter().next() {
                return Some((provider_name.clone(), model.clone()));
            }
        }

        // Search each provider's models
        for (provider_name, provider_config) in &self.providers {
            if let Some(model) = provider_config.models.get(alias) {
                return Some((provider_name.clone(), model.clone()));
            }
        }

        None
    }

    /// Resolve a model alias to full model settings.
    ///
    /// Supports "alias" and "provider/alias" formats.
    /// If alias is None, uses default_model.
    pub fn resolve_model(&self, alias: Option<&str>) -> Result<ResolvedModel, String> {
        let alias = alias.unwrap_or(&self.default_model);

        // Check for explicit "provider/alias" format
        if let Some((provider_part, model_part)) = alias.split_once('/') {
            if let Some(provider_config) = self.providers.get(provider_part) {
                if let Some(model) = provider_config.models.get(model_part) {
                    return Ok(ResolvedModel {
                        model_id: model.id.clone(),
                        context_window: model.context_window,
                        reasoning: model.reasoning,
                        alias: model_part.to_string(),
                        provider_name: provider_part.to_string(),
                        guidance: model.guidance.clone(),
                    });
                }
            }
            // "provider/alias" format but provider not found — fall through to search
        }

        // Search for alias across all providers
        match self.find_model(alias) {
            Some((provider_name, model)) => Ok(ResolvedModel {
                model_id: model.id.clone(),
                context_window: model.context_window,
                reasoning: model.reasoning,
                alias: alias.to_string(),
                provider_name,
                guidance: model.guidance.clone(),
            }),
            None => Err(format!("Unknown model alias: {alias}")),
        }
    }

    /// List all available model aliases.
    pub fn list_models(&self) -> Vec<String> {
        let mut aliases: Vec<String> = self.models.keys().cloned().collect();
        for provider_config in self.providers.values() {
            for alias in provider_config.models.keys() {
                if !aliases.contains(alias) {
                    aliases.push(alias.clone());
                }
            }
        }
        aliases
    }

    /// List all available provider names.
    pub fn list_providers(&self) -> Vec<String> {
        self.providers.keys().cloned().collect()
    }

    /// Get model aliases with context and guidance for prompt injection.
    pub fn get_model_guidance_table(&self) -> Vec<(String, u32, String)> {
        let mut models: Vec<(String, u32, String)> = Vec::new();
        for provider_config in self.providers.values() {
            for (alias, model) in &provider_config.models {
                if let Some(ref guidance) = model.guidance {
                    models.push((alias.clone(), model.context_window, guidance.clone()));
                }
            }
        }
        models.sort_by(|a, b| b.1.cmp(&a.1));
        models
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_config() {
        let config = Config::default();
        assert_eq!(config.default_model, "sonnet");
        assert!(config.stream_output);
        assert_eq!(config.max_tool_iterations, 100);
        assert_eq!(config.server.port, 8765);
        assert_eq!(config.context.ancestor_depth, 2);
    }

    #[test]
    fn test_parse_default_config_json() {
        let json = crate::defaults::DEFAULT_CONFIG_JSON;
        let config: Config = serde_json::from_str(json).unwrap();
        assert_eq!(config.default_model, "sonnet");
        assert!(config.providers.contains_key("openrouter"));
    }

    #[test]
    fn test_resolve_model() {
        let json = crate::defaults::DEFAULT_CONFIG_JSON;
        let config: Config = serde_json::from_str(json).unwrap();
        let resolved = config.resolve_model(Some("sonnet")).unwrap();
        assert_eq!(resolved.alias, "sonnet");
        assert_eq!(resolved.provider_name, "openrouter");
        assert_eq!(resolved.model_id, "anthropic/claude-sonnet-4");
    }

    #[test]
    fn test_resolve_model_explicit_provider() {
        let json = crate::defaults::DEFAULT_CONFIG_JSON;
        let config: Config = serde_json::from_str(json).unwrap();
        let resolved = config.resolve_model(Some("openrouter/haiku")).unwrap();
        assert_eq!(resolved.alias, "haiku");
        assert_eq!(resolved.provider_name, "openrouter");
    }

    #[test]
    fn test_resolve_model_default() {
        let json = crate::defaults::DEFAULT_CONFIG_JSON;
        let config: Config = serde_json::from_str(json).unwrap();
        let resolved = config.resolve_model(None).unwrap();
        assert_eq!(resolved.alias, "sonnet");
    }

    #[test]
    fn test_resolve_model_unknown() {
        let config = Config::default();
        assert!(config.resolve_model(Some("nonexistent")).is_err());
    }

    #[test]
    fn test_list_models() {
        let json = crate::defaults::DEFAULT_CONFIG_JSON;
        let config: Config = serde_json::from_str(json).unwrap();
        let models = config.list_models();
        assert!(models.contains(&"sonnet".to_string()));
        assert!(models.contains(&"haiku".to_string()));
    }

    #[test]
    fn test_mcp_server_command_list() {
        let config: MCPServerConfig = serde_json::from_str(
            r#"{"name": "test", "command": ["python3", "-m", "my_server"]}"#,
        )
        .unwrap();
        assert_eq!(
            config.get_command_list(),
            vec!["python3", "-m", "my_server"]
        );
    }

    #[test]
    fn test_mcp_server_command_string_with_args() {
        let config: MCPServerConfig = serde_json::from_str(
            r#"{"name": "test", "command": "npx", "args": ["-y", "@mcp/server"]}"#,
        )
        .unwrap();
        assert_eq!(
            config.get_command_list(),
            vec!["npx", "-y", "@mcp/server"]
        );
    }

    #[test]
    fn test_provider_config_defaults() {
        let json = r#"{"type": "openrouter"}"#;
        let config: ProviderConfig = serde_json::from_str(json).unwrap();
        assert_eq!(config.provider_type, ProviderType::Openrouter);
        assert_eq!(config.request_timeout, 120.0);
        assert_eq!(config.max_retries, 3);
        assert!(config.verify_ssl);
        assert!(config.prompt_caching);
    }
}
