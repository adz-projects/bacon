//! Provider profiles. Profile *metadata* lives in app config; secrets live
//! only in the OS secret store (Credential Manager / AndroidKeyStore) — never
//! on disk in plaintext, never in the webview.

mod connection;
pub mod endpoint;
mod keyring;
mod network;

pub use connection::{discover_models, test_connection, test_connection_with_key};
pub use keyring::{delete_secret, get_secret_async, get_secret_checked, set_secret_async};
pub use network::{is_hosted_endpoint, network_tier_for, NetworkTier};

use serde::{Deserialize, Serialize};

/// A named provider card. Mirrors Kitty's card shape minus the chat-client
/// specifics (personas, effort ladders, delegate roles).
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
    /// Exactly one model per card.
    pub models: Vec<String>,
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
    /// User declaration that this provider's model accepts image content
    /// (vision reading). The engine still decides at send time; this is the
    /// UI hint that gates the vision-read affordance.
    #[serde(default)]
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
}

/// The profile to make the default after `removed` is deleted: the next one
/// in list order after it, else the one before it.
pub fn next_default(providers: &[ProviderProfile], removed_index: usize) -> Option<String> {
    providers
        .iter()
        .skip(removed_index + 1)
        .chain(providers.iter().take(removed_index).rev())
        .map(|p| p.id.clone())
        .next()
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
    fn next_default_prefers_the_following_card() {
        let cards = vec![card("a"), card("b"), card("c")];
        assert_eq!(next_default(&cards, 0).as_deref(), Some("b"));
        assert_eq!(next_default(&cards, 2).as_deref(), Some("b"));
        assert_eq!(next_default(&cards, 1).as_deref(), Some("c"));
        assert_eq!(next_default(&[], 0), None);
    }

    #[test]
    fn key_requirement_follows_the_type() {
        let mut p = card("p");
        p.provider_type = "ollama".into();
        assert!(!p.requires_key());
        p.provider_type = "openrouter".into();
        assert!(p.requires_key());
    }
}
