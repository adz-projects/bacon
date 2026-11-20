//! The starting models, chosen when the first provider is added (Settings →
//! AI models is empty). Fallbacks are never filled in: those are the user's.
//!
//! * **Single-company providers** (Anthropic; OpenAI at api.openai.com):
//!   recent models (the last 12 months) are grouped into price tiers.
//!   Tagging and organizing gets the cheapest tier's best image-reading
//!   model; the other uses get the middle tier's best (Haiku / Sonnet / Opus
//!   → Sonnet; with two tiers, the upper).
//! * **Multi-vendor providers** (OpenRouter, Fireworks, DeepInfra, self-hosted):
//!   by OpenRouter's catalog. Tagging and organizing gets the most intelligent
//!   image-reading model released in the last 3 months under $1 per million
//!   output tokens; the other uses get the most intelligent under $5. When
//!   nothing qualifies, the window widens (6 months, a year, any time); then
//!   unpriced models are allowed; then the first switched-on model.

use super::{single_company, ModelInfo};
use crate::config::ModelRef;

const DAY: i64 = 24 * 60 * 60;
/// Single-company providers: models older than this are not candidates.
const RECENT_DAYS: i64 = 365;
/// Multi-vendor providers: the release windows tried in turn (`None` = any).
const WINDOWS: [Option<i64>; 4] = [Some(90), Some(180), Some(365), None];
/// $ per million output tokens.
const ORGANIZE_MAX_PRICE: f64 = 1.0;
const MAIN_MAX_PRICE: f64 = 5.0;

/// What the first provider's setup fills in.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Picked {
    /// Comments, writing partner, Ask everything.
    pub main: Option<ModelRef>,
    /// Tagging and organizing (always an image-reading model, or none).
    pub organize: Option<ModelRef>,
}

/// `models`: the new provider's models, described (`super::describe`).
pub fn pick(provider_type: &str, base_url: &str, models: &[ModelInfo], now: i64) -> Picked {
    let enabled: Vec<&ModelInfo> = models.iter().filter(|m| m.enabled).collect();
    let mut picked = if single_company(provider_type, base_url) {
        pick_single(&enabled, now)
    } else {
        pick_multi(&enabled, now)
    };
    if picked.main.is_none() {
        picked.main = enabled.first().map(|m| m.model_ref());
    }
    if picked.organize.is_none() {
        picked.organize = enabled.iter().find(|m| m.vision).map(|m| m.model_ref());
    }
    picked
}

/// Higher intelligence, then cheaper, then newer.
fn best<'a>(candidates: impl IntoIterator<Item = &'a ModelInfo>) -> Option<&'a ModelInfo> {
    let intelligence = |m: &ModelInfo| m.intelligence.unwrap_or(f64::MIN);
    let price = |m: &ModelInfo| m.price_out_per_m.unwrap_or(f64::MAX);
    candidates.into_iter().max_by(|a, b| {
        intelligence(a)
            .total_cmp(&intelligence(b))
            .then_with(|| price(b).total_cmp(&price(a)))
            .then_with(|| a.created.unwrap_or(0).cmp(&b.created.unwrap_or(0)))
    })
}

fn is_free_variant(m: &ModelInfo) -> bool {
    // OpenRouter's rate-limited free copies are no one's default.
    m.model.ends_with(":free") || m.price_out_per_m == Some(0.0)
}

fn pick_single(enabled: &[&ModelInfo], now: i64) -> Picked {
    let recent: Vec<&ModelInfo> = enabled
        .iter()
        .copied()
        .filter(|m| m.in_catalog && !is_free_variant(m))
        .filter(|m| m.price_out_per_m.is_some())
        .filter(|m| m.created.map_or(true, |c| now - c <= RECENT_DAYS * DAY))
        .collect();
    // Price tiers, cheapest first (prices to the cent).
    let mut tiers: Vec<i64> = recent
        .iter()
        .filter_map(|m| m.price_out_per_m)
        .map(|p| (p * 100.0).round() as i64)
        .collect();
    tiers.sort_unstable();
    tiers.dedup();
    let in_tier = |tier: i64| {
        recent
            .iter()
            .copied()
            .filter(move |m| m.price_out_per_m.map(|p| (p * 100.0).round() as i64) == Some(tier))
    };
    let organize = tiers
        .iter()
        .find_map(|t| best(in_tier(*t).filter(|m| m.vision)))
        .map(|m| m.model_ref());
    // The middle tier; with an even count, the upper of the two middles.
    let main = (!tiers.is_empty())
        .then(|| tiers[tiers.len() / 2])
        .and_then(|t| best(in_tier(t)))
        .map(|m| m.model_ref());
    Picked { main, organize }
}

fn pick_multi(enabled: &[&ModelInfo], now: i64) -> Picked {
    let rated: Vec<&ModelInfo> = enabled
        .iter()
        .copied()
        .filter(|m| m.intelligence.is_some() && !is_free_variant(m))
        .collect();
    let within = |m: &ModelInfo, days: Option<i64>| {
        days.map_or(true, |d| m.created.is_some_and(|c| now - c <= d * DAY))
    };
    let under = |m: &ModelInfo, max: f64| m.price_out_per_m.is_some_and(|p| p < max);
    let choose = |max: f64, vision: bool| -> Option<ModelRef> {
        WINDOWS
            .iter()
            .find_map(|days| {
                best(
                    rated
                        .iter()
                        .copied()
                        .filter(|m| within(m, *days) && under(m, max) && (!vision || m.vision)),
                )
            })
            // Nothing priced fits (a self-hosted server): price is no limit.
            .or_else(|| {
                best(
                    rated
                        .iter()
                        .copied()
                        .filter(|m| m.price_out_per_m.is_none() && (!vision || m.vision)),
                )
            })
            .map(|m| m.model_ref())
    };
    Picked {
        main: choose(MAIN_MAX_PRICE, false),
        organize: choose(ORGANIZE_MAX_PRICE, true),
    }
}

#[cfg(test)]
mod tests {
    use super::super::provider_models;
    use super::super::tests::{entry, provider, MONTH, NOW};
    use super::*;

    fn picked(
        p: &crate::config::providers::ProviderProfile,
        catalog: &[crate::openrouter::catalog::OpenRouterCatalogEntry],
    ) -> (Option<String>, Option<String>) {
        let models = provider_models(p, catalog, NOW);
        let picked = pick(&p.provider_type, &p.base_url, &models, NOW);
        (
            picked.main.map(|m| m.model),
            picked.organize.map(|m| m.model),
        )
    }

    #[test]
    fn anthropic_gets_haiku_for_organizing_and_sonnet_for_the_rest() {
        let catalog = vec![
            entry(
                "anthropic/claude-haiku-5",
                "Anthropic: Claude Haiku 5",
                3,
                5.0,
                Some(50.0),
                true,
            ),
            entry(
                "anthropic/claude-sonnet-5",
                "Anthropic: Claude Sonnet 5",
                2,
                15.0,
                Some(65.0),
                true,
            ),
            entry(
                "anthropic/claude-opus-5",
                "Anthropic: Claude Opus 5",
                2,
                25.0,
                Some(72.0),
                true,
            ),
            // Last generation, and too old.
            entry(
                "anthropic/claude-3-haiku",
                "Anthropic: Claude 3 Haiku",
                30,
                1.25,
                Some(20.0),
                true,
            ),
        ];
        let p = provider(
            "a",
            "anthropic",
            "https://api.anthropic.com",
            &[
                "claude-3-haiku-20240307",
                "claude-haiku-5-20260601",
                "claude-opus-5-20260801",
                "claude-sonnet-5-20260801",
            ],
        );
        assert_eq!(
            picked(&p, &catalog),
            (
                Some("claude-sonnet-5-20260801".into()),
                Some("claude-haiku-5-20260601".into())
            )
        );
    }

    #[test]
    fn with_two_tiers_the_upper_is_the_main_model() {
        let catalog = vec![
            entry(
                "openai/gpt-9-mini",
                "OpenAI: GPT-9 mini",
                1,
                2.0,
                Some(55.0),
                true,
            ),
            entry("openai/gpt-9", "OpenAI: GPT-9", 1, 10.0, Some(70.0), true),
        ];
        let p = provider(
            "o",
            "openai",
            "https://api.openai.com/v1",
            &["gpt-9", "gpt-9-mini", "whisper-1", "tts-1"],
        );
        assert_eq!(
            picked(&p, &catalog),
            (Some("gpt-9".into()), Some("gpt-9-mini".into()))
        );
    }

    #[test]
    fn openrouter_picks_by_intelligence_under_the_price_caps() {
        let catalog = vec![
            // Too expensive for anything.
            entry("x/frontier", "X: Frontier", 1, 30.0, Some(80.0), true),
            // Best under $5, but no images.
            entry("y/strong", "Y: Strong", 1, 4.0, Some(68.0), false),
            // Under $1 and reads images.
            entry(
                "z/small-vision",
                "Z: Small Vision",
                2,
                0.8,
                Some(50.0),
                true,
            ),
            // Under $1, smarter, but blind.
            entry("z/small-text", "Z: Small Text", 2, 0.6, Some(55.0), false),
            // Smart and cheap, but six months old.
            entry("w/old-cheap", "W: Old Cheap", 6, 0.5, Some(66.0), true),
            // Free copy of the frontier model.
            entry(
                "x/frontier:free",
                "X: Frontier (free)",
                1,
                0.0,
                Some(80.0),
                true,
            ),
        ];
        let ids: Vec<&str> = catalog.iter().map(|e| e.id.as_str()).collect();
        let p = provider("r", "openrouter", "https://openrouter.ai/api/v1", &ids);
        assert_eq!(
            picked(&p, &catalog),
            (Some("y/strong".into()), Some("z/small-vision".into()))
        );
    }

    #[test]
    fn the_window_widens_when_nothing_recent_qualifies() {
        let catalog = vec![
            entry("a/old", "A: Old", 8, 2.0, Some(60.0), true),
            entry("b/older", "B: Older", 20, 0.5, Some(40.0), true),
        ];
        let p = provider("r", "openrouter", "x", &["a/old", "b/older"]);
        // a/old is in the one-year window; b/older only once dates stop counting.
        assert_eq!(
            picked(&p, &catalog),
            (Some("a/old".into()), Some("b/older".into()))
        );
    }

    #[test]
    fn switched_off_models_are_never_picked() {
        let catalog = vec![
            entry("y/strong", "Y: Strong", 1, 4.0, Some(68.0), true),
            entry("y/weaker", "Y: Weaker", 1, 0.5, Some(50.0), true),
        ];
        let mut p = provider("r", "openrouter", "x", &["y/strong", "y/weaker"]);
        p.disabled_models = vec!["y/strong".into()];
        assert_eq!(
            picked(&p, &catalog),
            (Some("y/weaker".into()), Some("y/weaker".into()))
        );
    }

    #[test]
    fn a_self_hosted_server_falls_back_to_its_first_model() {
        let p = provider(
            "l",
            "custom_openai",
            "http://box:8080",
            &["local-a", "local-b"],
        );
        assert_eq!(picked(&p, &[]), (Some("local-a".into()), None));
        let mut p = p;
        p.vision_models = vec!["local-b".into()];
        assert_eq!(
            picked(&p, &[]),
            (Some("local-a".into()), Some("local-b".into()))
        );
        let _ = MONTH;
    }
}
