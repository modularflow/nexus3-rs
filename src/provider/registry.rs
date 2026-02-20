//! Provider registry — lazy provider creation per provider:model_id.
//!
//! ProviderRegistry caches providers and creates them on first access.
//! get(provider_name, model_id) — returns AsyncProvider.
//! get_for_model(alias) — resolve alias via config, return provider.

use std::collections::HashMap;
use std::sync::Arc;

use crate::config::schema::Config;
use crate::core::errors::NexusError;
use crate::core::interfaces::AsyncProvider;
use crate::provider::base::create_provider;

/// Manages multiple provider instances with lazy initialization.
pub struct ProviderRegistry {
    config: Config,
    cache: HashMap<String, Arc<dyn AsyncProvider>>,
}

impl ProviderRegistry {
    pub fn new(config: Config) -> Self {
        Self {
            config,
            cache: HashMap::new(),
        }
    }

    /// Get or create a provider for a specific provider name + model ID.
    pub fn get(
        &mut self,
        provider_name: &str,
        model_id: &str,
        reasoning: bool,
    ) -> Result<Arc<dyn AsyncProvider>, NexusError> {
        let cache_key = format!("{provider_name}:{model_id}");

        if let Some(provider) = self.cache.get(&cache_key) {
            return Ok(Arc::clone(provider));
        }

        let provider_config = self
            .config
            .providers
            .get(provider_name)
            .ok_or_else(|| NexusError::Config(format!("Unknown provider: {provider_name}")))?;

        let provider = create_provider(provider_config, model_id, reasoning)?;
        let arc: Arc<dyn AsyncProvider> = Arc::from(provider);
        self.cache.insert(cache_key, Arc::clone(&arc));
        Ok(arc)
    }

    /// Get provider for a model alias (resolves via config).
    pub fn get_for_model(
        &mut self,
        alias: Option<&str>,
    ) -> Result<Arc<dyn AsyncProvider>, NexusError> {
        let resolved = self
            .config
            .resolve_model(alias)
            .map_err(|e| NexusError::Config(e))?;
        self.get(&resolved.provider_name, &resolved.model_id, resolved.reasoning)
    }

    /// Clear the provider cache.
    pub fn clear_cache(&mut self) {
        self.cache.clear();
    }

    /// List cache keys of currently cached providers.
    pub fn cached_providers(&self) -> Vec<String> {
        self.cache.keys().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_registry_new() {
        let config = Config::default();
        let registry = ProviderRegistry::new(config);
        assert!(registry.cached_providers().is_empty());
    }

    #[test]
    fn test_registry_unknown_provider() {
        let config = Config::default();
        let mut registry = ProviderRegistry::new(config);
        let result = registry.get("nonexistent", "model-id", false);
        assert!(result.is_err());
    }
}
