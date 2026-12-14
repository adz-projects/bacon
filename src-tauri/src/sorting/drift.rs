//! Content-based drift detection for already-sorted items.
//!
//! Uses word-count delta and normalized top-term overlap so re-sorting only
//! runs after substantial content rewrites or growth — never because the user
//! fixed a typo or changed the AI model in Settings.

use std::collections::{BTreeMap, HashSet};

use sha2::{Digest, Sha256};

const STOPWORDS: &[&str] = &[
    "the", "and", "for", "that", "this", "with", "from", "have", "are", "was", "were", "will",
    "been", "they", "their", "them", "what", "when", "where", "which", "who", "how", "not", "but",
    "you", "your", "our", "out", "about", "into", "than", "then", "there", "these", "those", "has",
    "had", "can", "could", "should", "would", "all", "any", "also", "more", "most", "some", "such",
    "only", "other", "over", "after", "before", "between", "through", "during", "each",
];

pub fn top_terms(title: &str, text: &str, limit: usize) -> Vec<String> {
    let mut freq: BTreeMap<String, usize> = BTreeMap::new();
    for raw in title
        .split(|c: char| !c.is_alphanumeric())
        .chain(text.split(|c: char| !c.is_alphanumeric()))
    {
        let lower = raw.to_ascii_lowercase();
        if lower.chars().count() < 3 || STOPWORDS.contains(&lower.as_str()) {
            continue;
        }
        *freq.entry(lower).or_insert(0) += 1;
    }
    let mut terms: Vec<(String, usize)> = freq.into_iter().collect();
    terms.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    terms.truncate(limit);
    terms.into_iter().map(|(t, _)| t).collect()
}

/// Format: `<word_count>:<sha256_prefix_16>:<comma_separated_top_terms>`
pub fn fingerprint(title: &str, text: &str) -> String {
    let wc = super::count_words(&format!("{title} {text}"));
    let terms = top_terms(title, text, 24);
    let mut hasher = Sha256::new();
    for t in &terms {
        hasher.update(t.as_bytes());
        hasher.update(b";");
    }
    let hex = format!("{:x}", hasher.finalize());
    format!("{wc}:{}:{}", &hex[..16], terms.join(","))
}

fn jaccard(a: &[String], b: &[String]) -> f32 {
    let set_a: HashSet<&str> = a.iter().map(String::as_str).collect();
    let set_b: HashSet<&str> = b.iter().map(String::as_str).collect();
    if set_a.is_empty() && set_b.is_empty() {
        return 1.0;
    }
    let inter = set_a.intersection(&set_b).count();
    let union = set_a.union(&set_b).count().max(1);
    inter as f32 / union as f32
}

/// Returns true only when an already-sorted item has drifted substantially in
/// size or core vocabulary.
pub fn has_drifted(
    old_word_count: i64,
    old_fingerprint: &str,
    new_title: &str,
    new_text: &str,
) -> bool {
    let clean_fp = old_fingerprint.trim();
    if clean_fp.is_empty() {
        return false;
    }
    let new_fp = fingerprint(new_title, new_text);
    if new_fp == clean_fp {
        return false;
    }

    let new_wc = super::count_words(&format!("{new_title} {new_text}"));
    let delta = (new_wc - old_word_count).abs();
    let rel = delta as f32 / (old_word_count.max(1) as f32);

    // Parse `<wc>:<hash>:<terms...>` if present.
    let mut parts = clean_fp.splitn(3, ':');
    let _wc_part = parts.next();
    let _hash_part = parts.next();
    let old_terms: Vec<String> = parts
        .next()
        .map(|csv| {
            csv.split(',')
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();

    if rel >= 0.40 && delta >= 50 {
        return true;
    }
    if !old_terms.is_empty() {
        let new_terms = top_terms(new_title, new_text, 24);
        let overlap = jaccard(&old_terms, &new_terms);
        if overlap < 0.45 && delta >= 35 {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minor_edits_and_typos_never_trigger_drift() {
        let title = "Thermodynamics Notes";
        let body = "Entropy conservation statistical mechanics equilibrium Carnot cycle \
                    heat engine reversible processes free energy Gibbs Helmholtz laws "
            .repeat(6);
        let wc = super::super::count_words(&format!("{title} {body}"));
        let fp = fingerprint(title, &body);

        let tweaked_body = format!("{body} Added one short sentence about pressure.");
        assert!(!has_drifted(
            wc,
            &fp,
            "Thermodynamics Review Notes",
            &tweaked_body
        ));
    }

    #[test]
    fn substantial_rewrite_or_large_expansion_triggers_drift() {
        let title = "Garden Plan";
        let orig = "tomatoes basil soil compost raised beds watering sunlight seeds ".repeat(8);
        let wc = super::super::count_words(&format!("{title} {orig}"));
        let fp = fingerprint(title, &orig);

        let rewritten =
            "distributed consensus raft paxos quorum leader election log replication ".repeat(14);
        assert!(has_drifted(wc, &fp, "Consensus Protocols", &rewritten));
    }
}
