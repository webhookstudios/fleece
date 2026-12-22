//! Finds models on Hugging Face that Ollama can download by name (`hf.co/owner/model:size`).
//! Fleece only searches; Ollama does the downloading.

use std::sync::OnceLock;
use std::time::Duration;

use regex::Regex;
use serde_json::Value;

const API: &str = "https://huggingface.co/api/models";

#[derive(Debug, Clone, PartialEq)]
pub struct Repo {
    /// "owner/model"
    pub id: String,
    pub downloads: u64,
    /// It only uses a part of itself for each word (a "mixture of experts").
    pub mixture: bool,
}

/// A model shown before anything is searched for.
#[derive(Debug, Clone, Copy)]
pub struct Suggestion {
    /// The name to give Ollama, with a size that suits most people.
    pub pull: &'static str,
    pub blurb: &'static str,
    /// The download, in bytes.
    pub size: u64,
    pub mixture: bool,
}

const fn suggest(pull: &'static str, tenths_of_gb: u64, mixture: bool, blurb: &'static str) -> Suggestion {
    Suggestion { pull, blurb, size: tenths_of_gb * 100_000_000, mixture }
}

/// Popular models Ollama can download from Hugging Face, smallest first. Built in, so showing
/// them sends nothing online. Each name was checked against Hugging Face in December 2026.
pub const SUGGESTED: &[Suggestion] = &[
    suggest("hf.co/unsloth/Qwen3.5-2B-GGUF:Q4_K_M", 19, false, "Very small and quick, for older computers."),
    suggest("hf.co/Qwen/Qwen3-VL-8B-Instruct-GGUF:Q4_K_M", 58, false, "Made for reading pictures, documents and screenshots."),
    suggest("hf.co/unsloth/gemma-4-E4B-it-GGUF:Q4_K_M", 60, false, "A light all-rounder with clear, friendly writing."),
    suggest("hf.co/ornith-ai/Ornith-1.5-9B-GGUF:Q4_K_M", 67, false, "A coding model that fits most graphics cards."),
    suggest("hf.co/unsloth/LFM2.5-24B-A2B-GGUF:UD-Q4_K_XL", 149, true, "Very quick for its size, even without a large graphics card."),
    suggest("hf.co/unsloth/gemma-4-31B-it-GGUF:Q4_K_M", 195, false, "The largest Gemma 4. Best with a large graphics card."),
    suggest("hf.co/ornith-ai/Ornith-1.5-35B-A3B-GGUF:Q4_K_M", 226, true, "A large coding model that stays quick."),
    suggest("hf.co/unsloth/Qwen3.6-35B-A3B-GGUF:Q4_K_M", 230, true, "A strong all-rounder that stays quick for its size."),
];

/// One size of a model.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    /// "Q4_K_M", or the file's name when it has no usual label.
    pub label: String,
    /// The name to give Ollama.
    pub pull: String,
    pub size: u64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Choices {
    pub list: Vec<Choice>,
    /// Some sizes are split into several files, which Ollama can't download.
    pub split: bool,
}

/// An agent for secure connections. `limit` is the longest a whole request may take.
pub(crate) fn agent(limit: Option<Duration>) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build();
    ureq::Agent::config_builder().tls_config(tls).https_only(true).timeout_connect(Some(Duration::from_secs(10))).timeout_global(limit).http_status_as_error(false).user_agent("Fleece").build().new_agent()
}

/// Reads a page as text; `site` names it in error messages.
pub(crate) fn get_text(url: &str, query: &[(&str, &str)], site: &str) -> Result<String, String> {
    let mut req = agent(Some(Duration::from_secs(20))).get(url);
    for (k, v) in query {
        req = req.query(k, v);
    }
    let resp = req.call().map_err(|_| format!("Can't reach {site}. Check your internet connection."))?;
    let status = resp.status().as_u16();
    if status == 429 || (status == 403 && site == "GitHub") {
        return Err(format!("{site} is busy. Try again in a few minutes."));
    }
    if status >= 400 {
        return Err(format!("{site} answered with an error ({status})."));
    }
    resp.into_body().into_with_config().limit(32 << 20).read_to_string().map_err(|_| format!("The connection to {site} was lost."))
}

pub(crate) fn get(url: &str, query: &[(&str, &str)], site: &str) -> Result<Value, String> {
    serde_json::from_str(&get_text(url, query, site)?).map_err(|_| format!("{site} sent an answer Fleece can't read."))
}

/// The most downloaded chat models that match, 20 at most.
pub fn search(text: &str) -> Result<Vec<Repo>, String> {
    // A pasted web address or Ollama name works too.
    let text = text.trim().trim_start_matches("https://").trim_start_matches("huggingface.co/").trim_start_matches("hf.co/");
    let v = get(
        API,
        &[("search", text), ("filter", "gguf"), ("sort", "downloads"), ("direction", "-1"), ("limit", "40"), ("expand[]", "downloads"), ("expand[]", "gated"), ("expand[]", "pipeline_tag"), ("expand[]", "gguf")],
        "Hugging Face",
    )?;
    Ok(parse_search(&v))
}

fn parse_search(v: &Value) -> Vec<Repo> {
    const CHAT: &[&str] = &["text-generation", "image-text-to-text", "any-to-any", "conversational", "audio-text-to-text", "video-text-to-text"];
    v.as_array()
        .into_iter()
        .flatten()
        .filter(|r| r.get("gated").is_none_or(|g| g == &Value::Bool(false)))
        .filter(|r| match r.get("pipeline_tag").and_then(Value::as_str) {
            Some(t) => CHAT.contains(&t),
            None => r.pointer("/gguf/chat_template").is_some(),
        })
        .filter_map(|r| {
            let id = r.get("id")?.as_str()?.to_string();
            let arch = r.pointer("/gguf/architecture").and_then(Value::as_str).unwrap_or("");
            Some(Repo { downloads: r.get("downloads").and_then(Value::as_u64).unwrap_or(0), mixture: is_mixture(&id, arch), id })
        })
        .take(20)
        .collect()
}

/// Names such as "30B-A3B" say how much of the model is used at a time.
fn is_mixture(id: &str, arch: &str) -> bool {
    static R: OnceLock<Regex> = OnceLock::new();
    let re = R.get_or_init(|| Regex::new(r"(?i)(-A\d+(\.\d+)?B|moe|gpt-oss|\d+x\d+B)").unwrap());
    arch.contains("moe") || arch == "gpt-oss" || re.is_match(id)
}

/// The sizes a model comes in, smallest first.
pub fn choices(id: &str) -> Result<Choices, String> {
    Ok(parse_files(id, &get(&format!("{API}/{id}/tree/main"), &[("recursive", "true")], "Hugging Face")?))
}

fn parse_files(id: &str, v: &Value) -> Choices {
    static LABEL: OnceLock<Regex> = OnceLock::new();
    static TAG: OnceLock<Regex> = OnceLock::new();
    static PART: OnceLock<Regex> = OnceLock::new();
    static HELPER: OnceLock<Regex> = OnceLock::new();
    let label_re = LABEL.get_or_init(|| Regex::new(r"(?i)[-._]((?:UD-)?I?Q\d[A-Z0-9_]*|BF16|F16|F32|MXFP\d[A-Z0-9_]*|NVFP4)$").unwrap());
    // The labels Hugging Face understands after the colon; for others the file's name works.
    let tag_re = TAG.get_or_init(|| Regex::new(r"^(UD-)?(Q[2-8]_(0|K|K_S|K_M|K_XL)|IQ\d_(XXS|XS|S|M))$").unwrap());
    let part_re = PART.get_or_init(|| Regex::new(r"-\d{5}-of-\d{5}$").unwrap());
    // Files that go with a model but are not one: picture readers and speed-up drafts.
    let helper_re = HELPER.get_or_init(|| Regex::new(r"(?i)(^|[-_./])(mmproj|mtp|dflash\d*|draft(er)?|eagle\d*|imatrix)[-_./]").unwrap());
    let mut out = Choices::default();
    for f in v.as_array().into_iter().flatten() {
        let (Some(path), Some(size)) = (f.get("path").and_then(Value::as_str), f.get("size").and_then(Value::as_u64)) else { continue };
        let Some(stem) = path.strip_suffix(".gguf") else { continue };
        if part_re.is_match(stem) {
            out.split = true;
            continue;
        }
        let model = id.rsplit('/').next().unwrap_or(id).trim_end_matches("-GGUF");
        // The model's own name may contain one of these words; what's around it counts.
        if path.contains('/') || helper_re.is_match(&stem.replacen(model, "", 1)) || size < 50_000_000 {
            continue;
        }
        let label = label_re.captures(stem).map(|c| c[1].to_string());
        let tag = match &label {
            Some(l) if tag_re.is_match(l) && l != "Q4_K" => l.clone(),
            _ => path.to_string(),
        };
        out.list.push(Choice { label: label.unwrap_or_else(|| stem.to_string()), pull: format!("hf.co/{id}:{tag}"), size });
    }
    // Two files with one label: the label would be a guess, so use the names.
    let labels: Vec<String> = out.list.iter().map(|c| c.label.clone()).collect();
    for (i, c) in out.list.iter_mut().enumerate() {
        if labels.iter().enumerate().any(|(j, l)| j != i && *l == c.label) && !c.pull.ends_with(".gguf") {
            c.pull.clear();
        }
    }
    out.list.retain(|c| !c.pull.is_empty());
    out.list.sort_by_key(|c| c.size);
    out
}

/// "hf.co/owner/Model-GGUF:Q4_K_M" → "Model (Q4_K_M)". Other names stay as they are.
pub fn display_name(name: &str) -> String {
    let Some(rest) = name.strip_prefix("hf.co/").or_else(|| name.strip_prefix("huggingface.co/")) else { return name.to_string() };
    let model = rest.split_once('/').map_or(rest, |(_, m)| m);
    let (model, tag) = model.split_once(':').unwrap_or((model, ""));
    let short = model.strip_suffix("-GGUF").or_else(|| model.strip_suffix("-gguf")).unwrap_or(model);
    match tag.strip_suffix(".gguf").unwrap_or(tag) {
        "" | "latest" => short.to_string(),
        t => format!("{short} ({})", t.strip_prefix(short).map_or(t, |t| t.trim_start_matches(['-', '.', '_']))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn repos() {
        let v = json!([
            {"id": "a/Qwen3.6-35B-A3B-GGUF", "downloads": 5, "gated": false, "pipeline_tag": "image-text-to-text", "gguf": {"architecture": "qwen35moe"}},
            {"id": "a/Embed-GGUF", "downloads": 4, "gated": false, "pipeline_tag": "feature-extraction"},
            {"id": "a/Locked-GGUF", "downloads": 3, "gated": "manual", "pipeline_tag": "text-generation"},
            {"id": "a/Plain-7B-GGUF", "downloads": 2, "gated": false, "gguf": {"architecture": "llama", "chat_template": "x"}},
        ]);
        let r = parse_search(&v);
        assert_eq!(r.iter().map(|r| (r.id.as_str(), r.mixture)).collect::<Vec<_>>(), [("a/Qwen3.6-35B-A3B-GGUF", true), ("a/Plain-7B-GGUF", false)]);
    }

    #[test]
    fn files() {
        let f = |p: &str, s: f64| json!({"type": "file", "path": p, "size": (s * 1e9) as u64});
        let v = json!([
            f("README.md", 0.1),
            f("X-30B-Q8_0.gguf", 29.6),
            f("X-30B-UD-Q4_K_XL.gguf", 15.7),
            f("X-30B-INT4-Q4_K.gguf", 15.6),
            f("X-30B-UD-Q5_K_L.gguf", 19.8),
            f("mmproj-BF16.gguf", 1.9),
            f("dflash-X-30B-Q4_K_M.gguf", 1.9),
            f("MTP/mtp-X-Q8_0.gguf", 4.1),
            f("BF16/X-30B-BF16-00001-of-00002.gguf", 49.9),
        ]);
        let c = parse_files("o/X-30B-GGUF", &v);
        assert!(c.split);
        assert_eq!(
            c.list.iter().map(|c| c.pull.as_str()).collect::<Vec<_>>(),
            ["hf.co/o/X-30B-GGUF:X-30B-INT4-Q4_K.gguf", "hf.co/o/X-30B-GGUF:UD-Q4_K_XL", "hf.co/o/X-30B-GGUF:X-30B-UD-Q5_K_L.gguf", "hf.co/o/X-30B-GGUF:Q8_0"]
        );
        // "MTP" in the model's own name is fine.
        assert_eq!(parse_files("o/Y-MTP-GGUF", &json!([f("Y-MTP-Q4_K_M.gguf", 4.0)])).list.len(), 1);
    }

    #[test]
    fn suggestions() {
        for s in SUGGESTED {
            assert!(s.pull.starts_with("hf.co/") && s.pull.contains("-GGUF:"), "{}", s.pull);
            assert_eq!(s.mixture, is_mixture(s.pull, ""), "{}", s.pull);
        }
        assert!(SUGGESTED.is_sorted_by_key(|s| s.size));
    }

    #[test]
    fn names() {
        assert_eq!(display_name("qwen3:8b"), "qwen3:8b");
        assert_eq!(display_name("hf.co/unsloth/X-30B-GGUF:UD-Q4_K_XL"), "X-30B (UD-Q4_K_XL)");
        assert_eq!(display_name("hf.co/meta/X-30B-GGUF:X-30B-INT4-Q4_K.gguf"), "X-30B (INT4-Q4_K)");
        assert_eq!(display_name("hf.co/a/B:latest"), "B");
    }
}
