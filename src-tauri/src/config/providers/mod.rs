//! Provider profiles. Profile *metadata* lives in app config; secrets live
//! only in the OS secret store (Credential Manager / AndroidKeyStore) — never
//! on disk in plaintext, never in the webview.

mod connection;
pub mod endpoint;
mod keyring;
mod network;

pub use connection::{discover_models, test_connection, test_connection_with_key};
pub use keyring::{
    delete_secret, delete_secret_async, get_secret_async, get_secret_checked, set_secret_async,
};
pub use network::{is_hosted_endpoint, network_tier_for, NetworkTier};

use serde::{Deserialize, Serialize};

/// A provider: one endpoint and key (OpenAI, Anthropic, OpenRouter, a local
/// server…) and the models it offers. Which model each AI use runs on is
/// chosen in `Config::ai_defaults`, never here.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ProviderProfile {
    pub id: String,
    pub name: String,
    /// `ollama` | `openrouter` | `anthropic` | `openai` | `fireworks` |
    /// `deepinfra` | `custom_openai`. A plain string: a new hosted
    /// OpenAI-compatible dialect needs no type change here.
    pub provider_type: String,
    pub base_url: String,
    /// Every model the provider listed when last fetched (Settings →
    /// Providers → Fetch models).
    pub models: Vec<String>,
    /// Models the user switched off: they appear nowhere else in Bacon. A
    /// model fetched later starts switched on.
    pub disabled_models: Vec<String>,
    /// Models the user marked as reading images, for models OpenRouter's
    /// catalog does not know (self-hosted). Catalog matches need no mark.
    pub vision_models: Vec<String>,
    pub is_trusted: bool,
    pub temperature: Option<f32>,
    pub top_p: Option<f32>,
    pub top_k: Option<i32>,
    pub min_p: Option<f32>,
    pub presence_penalty: Option<f32>,
    pub frequency_penalty: Option<f32>,
    pub max_tokens: Option<u32>,
    pub context_length: Option<u32>,
    pub parallel_slots: Option<u32>,
    /// User override for tool support; `None` = assume yes.
    pub supports_tools: Option<bool>,
    /// Before providers held many models: the one-model card's vision flag.
    /// Read once by the migration (`crate::models::migrate`).
    #[serde(skip_serializing)]
    pub supports_vision: bool,
    pub created_at: String,
}

impl Default for ProviderProfile {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            provider_type: "openai".to_string(),
            base_url: String::new(),
            models: Vec::new(),
            disabled_models: Vec::new(),
            vision_models: Vec::new(),
            is_trusted: false,
            temperature: None,
            top_p: None,
            top_k: None,
            min_p: None,
            presence_penalty: None,
            frequency_penalty: None,
            max_tokens: None,
            context_length: None,
            parallel_slots: None,
            supports_tools: None,
            supports_vision: false,
            created_at: String::new(),
        }
    }
}

impl ProviderProfile {
    pub fn network_tier(&self) -> NetworkTier {
        network_tier_for(&self.base_url)
    }

    /// Whether this provider cannot work without an API key.
    pub fn requires_key(&self) -> bool {
        !matches!(self.provider_type.as_str(), "ollama" | "custom_openai")
    }

    pub fn tools_supported(&self) -> bool {
        self.supports_tools.unwrap_or(true)
    }

    /// Whether `model` is listed and switched on.
    pub fn is_enabled(&self, model: &str) -> bool {
        self.models.iter().any(|m| m == model) && !self.disabled_models.iter().any(|m| m == model)
    }

    /// The listed models that are switched on, in listed order.
    pub fn enabled_models(&self) -> impl Iterator<Item = &String> {
        self.models
            .iter()
            .filter(|m| !self.disabled_models.contains(m))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(id: &str) -> ProviderProfile {
        ProviderProfile {
            id: id.to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn key_requirement_follows_the_type() {
        let mut p = card("p");
        p.provider_type = "ollama".into();
        assert!(!p.requires_key());
        p.provider_type = "openrouter".into();
        assert!(p.requires_key());
    }

    #[test]
    fn a_switched_off_model_is_not_enabled() {
        let mut p = card("p");
        p.models = vec!["a".into(), "b".into()];
        p.disabled_models = vec!["b".into(), "gone".into()];
        assert!(p.is_enabled("a"));
        assert!(!p.is_enabled("b"));
        assert!(!p.is_enabled("unlisted"));
        assert_eq!(p.enabled_models().collect::<Vec<_>>(), ["a"]);
    }
}
