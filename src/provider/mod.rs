//! LLM provider implementations.
//!
//! AsyncProvider implementations for OpenAI, Anthropic, Ollama, etc.
//! Registry: lazy provider creation per model.

pub mod base;
pub mod openai_compat;
pub mod registry;

pub use base::create_provider;
pub use registry::ProviderRegistry;
