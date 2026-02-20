//! Base provider with retry logic, auth headers, and SSRF protection.
//!
//! BaseProvider handles:
//! - reqwest client lifecycle (lazy creation)
//! - Authentication header building (Bearer, api-key, x-api-key)
//! - Retry logic with exponential backoff + jitter
//! - SSRF URL validation
//! - SSL/TLS configuration

use std::env;
use std::sync::Arc;
use std::time::Duration;

use rand::Rng;
use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION, CONTENT_TYPE};
use tokio::sync::Mutex;

use crate::config::schema::{AuthMethod, ProviderConfig, ProviderType};
use crate::core::errors::NexusError;

/// Hosts considered safe for HTTP (non-HTTPS) connections.
const LOOPBACK_HOSTS: &[&str] = &["localhost", "127.0.0.1", "::1", "[::1]"];

/// Maximum error response body size to prevent memory exhaustion.
const MAX_ERROR_BODY_SIZE: usize = 10 * 1024;

/// Retryable HTTP status codes.
const RETRYABLE_STATUS_CODES: &[u16] = &[429, 500, 502, 503, 504];

/// Maximum delay between retries in seconds.
const MAX_RETRY_DELAY: f64 = 10.0;

/// Validate provider base URL for SSRF protection.
///
/// Rules:
/// - HTTPS URLs are always allowed
/// - HTTP only for loopback addresses (or if allow_insecure is true)
/// - Empty/missing scheme is rejected
/// - Non-HTTP(S) schemes are rejected
pub fn validate_base_url(url: &str, allow_insecure: bool) -> Result<(), NexusError> {
    if url.is_empty() {
        return Err(NexusError::Provider("Provider base_url cannot be empty".into()));
    }

    let parsed = url::Url::parse(url).map_err(|e| {
        NexusError::Provider(format!("Invalid provider base_url '{url}': {e}"))
    })?;

    let scheme = parsed.scheme();
    let host = parsed.host_str().unwrap_or("");

    if scheme == "https" {
        return Ok(());
    }

    if scheme == "http" {
        if allow_insecure {
            return Ok(());
        }
        if LOOPBACK_HOSTS.iter().any(|h| h.eq_ignore_ascii_case(host)) {
            return Ok(());
        }
        return Err(NexusError::Provider(format!(
            "HTTP base_url '{url}' is not allowed for security reasons. \
             Use HTTPS, or http://localhost for local development. \
             Set allow_insecure_http=true in provider config to override."
        )));
    }

    Err(NexusError::Provider(format!(
        "Provider base_url scheme '{scheme}' is not allowed. Use https:// or http://localhost."
    )))
}

/// Shared state for the lazily-created HTTP client.
pub struct BaseProvider {
    pub config: ProviderConfig,
    pub model_id: String,
    pub reasoning: bool,
    api_key: Option<String>,
    base_url: String,
    client: Arc<Mutex<Option<reqwest::Client>>>,
}

impl BaseProvider {
    /// Create a new BaseProvider from config.
    pub fn new(
        config: ProviderConfig,
        model_id: String,
        reasoning: bool,
    ) -> Result<Self, NexusError> {
        validate_base_url(&config.base_url, config.allow_insecure_http)?;

        let api_key = resolve_api_key(&config)?;
        let base_url = config.base_url.trim_end_matches('/').to_string();

        Ok(Self {
            config,
            model_id,
            reasoning,
            api_key,
            base_url,
            client: Arc::new(Mutex::new(None)),
        })
    }

    /// Get the trimmed base URL.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Get the model ID.
    pub fn model_id(&self) -> &str {
        &self.model_id
    }

    /// Ensure the HTTP client exists, creating it lazily.
    pub async fn ensure_client(&self) -> Result<reqwest::Client, NexusError> {
        let mut guard = self.client.lock().await;
        if let Some(ref client) = *guard {
            return Ok(client.clone());
        }

        let mut builder = reqwest::Client::builder()
            .timeout(Duration::from_secs_f64(self.config.request_timeout));

        if !self.config.verify_ssl {
            builder = builder.danger_accept_invalid_certs(true);
        }

        let client = builder.build().map_err(|e| {
            NexusError::Provider(format!("Failed to create HTTP client: {e}"))
        })?;

        *guard = Some(client.clone());
        Ok(client)
    }

    /// Build HTTP headers with auth and content type.
    pub fn build_headers(&self) -> Result<HeaderMap, NexusError> {
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));

        for (key, value) in &self.config.extra_headers {
            let header_name = reqwest::header::HeaderName::from_bytes(key.as_bytes())
                .map_err(|e| NexusError::Provider(format!("Invalid header name '{key}': {e}")))?;
            let header_value = HeaderValue::from_str(value)
                .map_err(|e| NexusError::Provider(format!("Invalid header value for '{key}': {e}")))?;
            headers.insert(header_name, header_value);
        }

        if let Some(ref api_key) = self.api_key {
            match self.config.auth_method {
                AuthMethod::Bearer => {
                    let val = HeaderValue::from_str(&format!("Bearer {api_key}")).map_err(|e| {
                        NexusError::Provider(format!("Invalid auth header value: {e}"))
                    })?;
                    headers.insert(AUTHORIZATION, val);
                }
                AuthMethod::ApiKey => {
                    let name =
                        reqwest::header::HeaderName::from_static("api-key");
                    let val = HeaderValue::from_str(api_key).map_err(|e| {
                        NexusError::Provider(format!("Invalid api-key header value: {e}"))
                    })?;
                    headers.insert(name, val);
                }
                AuthMethod::XApiKey => {
                    let name =
                        reqwest::header::HeaderName::from_static("x-api-key");
                    let val = HeaderValue::from_str(api_key).map_err(|e| {
                        NexusError::Provider(format!("Invalid x-api-key header value: {e}"))
                    })?;
                    headers.insert(name, val);
                }
                AuthMethod::None => {}
            }
        }

        Ok(headers)
    }

    /// Make a non-streaming HTTP POST with retries.
    pub async fn make_request(
        &self,
        url: &str,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value, NexusError> {
        let client = self.ensure_client().await?;
        let headers = self.build_headers()?;
        let max_retries = self.config.max_retries;
        let mut last_error: Option<NexusError> = None;

        for attempt in 0..=max_retries {
            let result = client
                .post(url)
                .headers(headers.clone())
                .json(body)
                .send()
                .await;

            match result {
                Ok(response) => {
                    let status = response.status().as_u16();

                    // Non-retryable client errors
                    if status == 401 {
                        return Err(NexusError::Provider(
                            "Authentication failed. Check your API key.".into(),
                        ));
                    }
                    if status == 403 {
                        return Err(NexusError::Provider(
                            "Access forbidden. Check your API permissions.".into(),
                        ));
                    }
                    if status == 404 {
                        return Err(NexusError::Provider(
                            "API endpoint not found. Check your configuration.".into(),
                        ));
                    }

                    // Retryable server errors
                    if RETRYABLE_STATUS_CODES.contains(&status) {
                        let body_bytes = response.bytes().await.unwrap_or_default();
                        let detail =
                            String::from_utf8_lossy(&body_bytes[..body_bytes.len().min(MAX_ERROR_BODY_SIZE)]);
                        last_error = Some(NexusError::Provider(format!(
                            "API request failed with status {status}: {detail}"
                        )));
                        if attempt < max_retries {
                            let delay = calculate_retry_delay(attempt, self.config.retry_backoff);
                            tokio::time::sleep(Duration::from_secs_f64(delay)).await;
                            continue;
                        }
                        return Err(last_error.unwrap());
                    }

                    // Other client errors
                    if status >= 400 {
                        let body_bytes = response.bytes().await.unwrap_or_default();
                        let detail =
                            String::from_utf8_lossy(&body_bytes[..body_bytes.len().min(MAX_ERROR_BODY_SIZE)]);
                        return Err(NexusError::Provider(format!(
                            "API request failed with status {status}: {detail}"
                        )));
                    }

                    // Success
                    let data: serde_json::Value = response.json().await.map_err(|e| {
                        NexusError::Provider(format!("Failed to parse API response: {e}"))
                    })?;
                    return Ok(data);
                }
                Err(e) => {
                    last_error = Some(if e.is_connect() {
                        NexusError::Provider(format!("Failed to connect to API: {e}"))
                    } else if e.is_timeout() {
                        NexusError::Provider(format!("API request timed out: {e}"))
                    } else {
                        NexusError::Provider(format!("HTTP error: {e}"))
                    });

                    if (e.is_connect() || e.is_timeout()) && attempt < max_retries {
                        let delay = calculate_retry_delay(attempt, self.config.retry_backoff);
                        tokio::time::sleep(Duration::from_secs_f64(delay)).await;
                        continue;
                    }

                    return Err(last_error.unwrap());
                }
            }
        }

        Err(last_error.unwrap_or_else(|| NexusError::Provider("Request failed unexpectedly".into())))
    }

    /// Make a streaming HTTP POST request with retries.
    /// Returns the response for caller to consume as a byte stream.
    pub async fn make_streaming_request(
        &self,
        url: &str,
        body: &serde_json::Value,
    ) -> Result<reqwest::Response, NexusError> {
        let client = self.ensure_client().await?;
        let headers = self.build_headers()?;
        let max_retries = self.config.max_retries;
        let mut last_error: Option<NexusError> = None;

        for attempt in 0..=max_retries {
            let result = client
                .post(url)
                .headers(headers.clone())
                .json(body)
                .send()
                .await;

            match result {
                Ok(response) => {
                    let status = response.status().as_u16();

                    if status == 401 {
                        return Err(NexusError::Provider(
                            "Authentication failed. Check your API key.".into(),
                        ));
                    }
                    if status == 403 {
                        return Err(NexusError::Provider(
                            "Access forbidden. Check your API permissions.".into(),
                        ));
                    }
                    if status == 404 {
                        return Err(NexusError::Provider(
                            "API endpoint not found. Check your configuration.".into(),
                        ));
                    }

                    if RETRYABLE_STATUS_CODES.contains(&status) {
                        let body_bytes = response.bytes().await.unwrap_or_default();
                        let detail = String::from_utf8_lossy(
                            &body_bytes[..body_bytes.len().min(MAX_ERROR_BODY_SIZE)],
                        );
                        last_error = Some(NexusError::Provider(format!(
                            "API request failed ({status}): {detail}"
                        )));
                        if attempt < max_retries {
                            let delay = calculate_retry_delay(attempt, self.config.retry_backoff);
                            tokio::time::sleep(Duration::from_secs_f64(delay)).await;
                            continue;
                        }
                        return Err(last_error.unwrap());
                    }

                    if status >= 400 {
                        let body_bytes = response.bytes().await.unwrap_or_default();
                        let detail = String::from_utf8_lossy(
                            &body_bytes[..body_bytes.len().min(MAX_ERROR_BODY_SIZE)],
                        );
                        return Err(NexusError::Provider(format!(
                            "API request failed ({status}): {detail}"
                        )));
                    }

                    return Ok(response);
                }
                Err(e) => {
                    last_error = Some(if e.is_connect() {
                        NexusError::Provider(format!("Failed to connect to API: {e}"))
                    } else if e.is_timeout() {
                        NexusError::Provider(format!("API request timed out: {e}"))
                    } else {
                        NexusError::Provider(format!("HTTP error: {e}"))
                    });

                    if (e.is_connect() || e.is_timeout()) && attempt < max_retries {
                        let delay = calculate_retry_delay(attempt, self.config.retry_backoff);
                        tokio::time::sleep(Duration::from_secs_f64(delay)).await;
                        continue;
                    }

                    return Err(last_error.unwrap());
                }
            }
        }

        Err(last_error.unwrap_or_else(|| NexusError::Provider("Request failed unexpectedly".into())))
    }
}

/// Resolve API key from environment.
fn resolve_api_key(config: &ProviderConfig) -> Result<Option<String>, NexusError> {
    if config.auth_method == AuthMethod::None {
        return Ok(None);
    }

    match env::var(&config.api_key_env) {
        Ok(key) if !key.is_empty() => Ok(Some(key)),
        _ => Err(NexusError::Provider(format!(
            "API key not found. Set the {} environment variable.",
            config.api_key_env
        ))),
    }
}

/// Calculate retry delay with exponential backoff + jitter.
fn calculate_retry_delay(attempt: u32, backoff_multiplier: f64) -> f64 {
    let mut rng = rand::thread_rng();
    let jitter: f64 = rng.gen_range(0.0..1.0);
    let delay = backoff_multiplier.powi(attempt as i32) + jitter;
    delay.min(MAX_RETRY_DELAY)
}

/// Create a provider for a given config. Returns the appropriate provider type.
pub fn create_provider(
    config: &ProviderConfig,
    model_id: &str,
    reasoning: bool,
) -> Result<Box<dyn crate::core::interfaces::AsyncProvider>, NexusError> {
    match config.provider_type {
        ProviderType::Openrouter
        | ProviderType::Openai
        | ProviderType::Ollama
        | ProviderType::Vllm => {
            let provider =
                crate::provider::openai_compat::OpenAICompatProvider::new(config.clone(), model_id.to_string(), reasoning)?;
            Ok(Box::new(provider))
        }
        ProviderType::Anthropic => {
            // Anthropic native API deferred — use OpenAI-compat via OpenRouter for now
            let provider =
                crate::provider::openai_compat::OpenAICompatProvider::new(config.clone(), model_id.to_string(), reasoning)?;
            Ok(Box::new(provider))
        }
        ProviderType::Azure => {
            // Azure uses OpenAI-compat with different endpoint pattern
            let provider =
                crate::provider::openai_compat::OpenAICompatProvider::new(config.clone(), model_id.to_string(), reasoning)?;
            Ok(Box::new(provider))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_base_url_https() {
        assert!(validate_base_url("https://api.openai.com/v1", false).is_ok());
    }

    #[test]
    fn test_validate_base_url_http_localhost() {
        assert!(validate_base_url("http://localhost:11434/v1", false).is_ok());
        assert!(validate_base_url("http://127.0.0.1:8080", false).is_ok());
    }

    #[test]
    fn test_validate_base_url_http_remote_blocked() {
        assert!(validate_base_url("http://evil.com/api", false).is_err());
    }

    #[test]
    fn test_validate_base_url_http_remote_insecure_allowed() {
        assert!(validate_base_url("http://evil.com/api", true).is_ok());
    }

    #[test]
    fn test_validate_base_url_ftp_blocked() {
        assert!(validate_base_url("ftp://files.example.com", false).is_err());
    }

    #[test]
    fn test_validate_base_url_empty() {
        assert!(validate_base_url("", false).is_err());
    }

    #[test]
    fn test_calculate_retry_delay() {
        let delay = calculate_retry_delay(0, 1.5);
        assert!(delay >= 1.0 && delay <= 2.0); // 1.5^0 + jitter(0..1)
        let delay = calculate_retry_delay(2, 1.5);
        assert!(delay >= 2.25 && delay <= 3.25); // 1.5^2=2.25 + jitter
    }
}
