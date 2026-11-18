//! Bacon's addition to Kitty's detection: finding a self-hosted model on
//! HuggingFace by name when it is served under a local file path.
//!
//! Kitty reads a template from HuggingFace only when the model id already
//! looks like `owner/repo`. A llama.cpp server often names its model after
//! the file it loaded (`/models/Qwen3.8-27B-UD-Q5_K_XL.gguf`), so here the
//! file name is reduced to the model's own name (`Qwen3.8-27B`), HuggingFace
//! is searched for it, and the chat template of the original repo (not a
//! quantized copy, which usually has no tokenizer config) is read. Only the
//! model name is sent.

use serde_json::Value;

use super::detect::{caps_from_template, hf_chat_template};
use super::ladder::{EffortCaps, EffortSource};

/// The model's own name inside a local model id: the last path segment,
/// without `.gguf`, a `:tag`, a split-file part, or a quantization suffix.
/// None when nothing name-like is left.
pub fn model_name_from_path(model: &str) -> Option<String> {
    let last = model.trim().rsplit(['/', '\\']).next()?.trim();
    let last = last.split(':').next().unwrap_or(last);
    let mut name = last
        .strip_suffix(".gguf")
        .or_else(|| last.strip_suffix(".GGUF"))
        .unwrap_or(last)
        .to_string();
    // Split files: `-00001-of-00003`.
    if let Some(at) = name.find("-00") {
        if name[at..].contains("-of-") {
            name.truncate(at);
        }
    }
    // Quantization and precision tags, as the common GGUF uploaders name them.
    let quant = regex::Regex::new(
        r"(?i)([-_.](ud|imat|imatrix|i1))?[-_.](i?q\d[\w]*|f16|bf16|f32|fp16|fp8|mxfp4\w*|awq|gptq\w*|int[48])$",
    )
    .ok()?;
    loop {
        let next = quant.replace(&name, "").to_string();
        if next == name {
            break;
        }
        name = next;
    }
    let name = name.trim_end_matches(['-', '_', '.']).to_string();
    (name.len() >= 3 && name.chars().any(|c| c.is_ascii_alphabetic())).then_some(name)
}

/// The best HuggingFace repo for `name` from a search result: one named
/// exactly that (case aside), preferring an original over a GGUF copy, then
/// the most downloaded original whose name starts with it.
pub fn pick_repo(name: &str, results: &[Value]) -> Option<String> {
    let want = name.to_ascii_lowercase();
    let ids: Vec<&str> = results
        .iter()
        .filter_map(|r| r.get("id").and_then(|i| i.as_str()))
        .collect();
    let repo_name = |id: &str| id.rsplit('/').next().unwrap_or(id).to_ascii_lowercase();
    let is_copy = |id: &str| {
        let n = repo_name(id);
        n.ends_with("-gguf") || n.contains("-gguf-") || n.ends_with("-awq") || n.ends_with("-mlx")
    };
    ids.iter()
        .find(|id| repo_name(id) == want && !is_copy(id))
        .or_else(|| ids.iter().find(|id| repo_name(id) == want))
        .or_else(|| {
            ids.iter()
                .find(|id| repo_name(id).starts_with(&want) && !is_copy(id))
        })
        .map(|id| id.to_string())
}

/// Search HuggingFace for the model behind a local path and read its levels.
pub async fn detect_by_name(model: &str) -> Option<EffortCaps> {
    let name = model_name_from_path(model)?;
    let resp = crate::util::http_client()
        .get("https://huggingface.co/api/models")
        .query(&[
            ("search", name.as_str()),
            ("sort", "downloads"),
            ("direction", "-1"),
            ("limit", "20"),
        ])
        .timeout(std::time::Duration::from_secs(10))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let results: Vec<Value> = resp.json().await.ok()?;
    let repo = pick_repo(&name, &results)?;
    let template = hf_chat_template(&repo).await?;
    tracing::info!(
        model,
        repo,
        "read reasoning levels from HuggingFace by model name"
    );
    caps_from_template(&template, EffortSource::HuggingFace)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_local_file_name_becomes_the_model_name() {
        assert_eq!(
            model_name_from_path("/models/Qwen3.8-27B-UD-Q5_K_XL.gguf").as_deref(),
            Some("Qwen3.8-27B")
        );
        assert_eq!(
            model_name_from_path("C:\\llm\\Llama-4-Scout-17B-Q4_K_M-00001-of-00002.gguf")
                .as_deref(),
            Some("Llama-4-Scout-17B")
        );
        assert_eq!(
            model_name_from_path("gemma-4-12b-it-bf16").as_deref(),
            Some("gemma-4-12b-it")
        );
        assert_eq!(model_name_from_path("/models/q4.gguf"), None);
    }

    #[test]
    fn the_original_repo_wins_over_quantized_copies() {
        let results = vec![
            json!({"id": "unsloth/Qwen3.8-27B-GGUF"}),
            json!({"id": "Qwen/Qwen3.8-27B"}),
            json!({"id": "someone/Qwen3.8-27B-Instruct-abliterated"}),
        ];
        assert_eq!(
            pick_repo("Qwen3.8-27B", &results).as_deref(),
            Some("Qwen/Qwen3.8-27B")
        );
        let only_copies = vec![json!({"id": "unsloth/Qwen3.8-27B-GGUF"})];
        assert_eq!(pick_repo("Qwen3.8-27B", &only_copies), None);
    }
}
