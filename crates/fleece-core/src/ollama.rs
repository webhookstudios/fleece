//! A small client for the Ollama HTTP API.
//!
//! Streams (chat answers and downloads) arrive as newline-delimited JSON. Each is read on the
//! caller's thread; setting the `cancel` flag ends it within a moment.

use std::io::{BufRead, BufReader};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

pub const DEFAULT_HOST: &str = "http://127.0.0.1:11434";

#[derive(Debug, Clone, PartialEq)]
pub struct OllamaError(pub String);

impl std::fmt::Display for OllamaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for OllamaError {}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ModelDetails {
    #[serde(default)]
    pub family: String,
    #[serde(default)]
    pub parameter_size: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModelInfo {
    pub name: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub details: ModelDetails,
    /// Set when the model runs on someone else's servers.
    #[serde(default)]
    remote_host: String,
    #[serde(default)]
    remote_model: String,
}

/// Does this name ask for a model that runs on Ollama's servers?
pub fn runs_elsewhere(name: &str) -> bool {
    name.trim().rsplit_once(':').is_some_and(|(_, tag)| tag.to_lowercase().ends_with("cloud"))
}

/// One piece of a streamed chat answer.
#[derive(Debug, Default, Clone)]
pub struct ChatChunk {
    pub content: String,
    pub thinking: String,
    /// Tools the model wants used, as Ollama sends them.
    pub tool_calls: Vec<Value>,
    pub done: bool,
    /// Tokens per second, on the last chunk.
    pub rate: Option<f64>,
}

#[derive(Clone)]
pub struct Client {
    pub host: String,
}

impl Client {
    pub fn new(host: &str) -> Self {
        let mut host = host.trim().to_string();
        if host.is_empty() {
            host = DEFAULT_HOST.into();
        }
        if !host.contains("://") {
            host = format!("http://{host}");
        }
        Self { host: host.trim_end_matches('/').to_string() }
    }

    fn agent(&self, wait: u64) -> ureq::Agent {
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(5)))
            // The first reply can take a while: the model may still have to load.
            .timeout_recv_response(Some(Duration::from_secs(wait)))
            .build();
        ureq::Agent::new_with_config(config)
    }

    fn unreachable(&self) -> OllamaError {
        OllamaError(format!("Can't reach Ollama at {}.", self.host))
    }

    /// In Offline mode only an Ollama on this computer is asked.
    fn reachable(&self) -> Result<(), OllamaError> {
        if fleece_net::offline() && !fleece_net::is_here(&self.host) {
            return Err(OllamaError("Offline mode is on, and Settings points Fleece at Ollama on another computer.".into()));
        }
        Ok(())
    }

    fn check(&self, resp: ureq::http::Response<ureq::Body>) -> Result<ureq::http::Response<ureq::Body>, OllamaError> {
        let status = resp.status().as_u16();
        if status < 400 {
            return Ok(resp);
        }
        let text = resp.into_body().read_to_string().unwrap_or_default();
        let message = serde_json::from_str::<Value>(&text).ok().and_then(|v| v.get("error").and_then(Value::as_str).map(String::from));
        Err(OllamaError(message.unwrap_or_else(|| format!("Ollama answered with an error ({status}).").to_string())))
    }

    fn get_json(&self, path: &str, wait: u64) -> Result<Value, OllamaError> {
        self.reachable()?;
        let resp = self.agent(wait).get(format!("{}{path}", self.host)).call().map_err(|_| self.unreachable())?;
        let text = self.check(resp)?.into_body().read_to_string().map_err(|_| self.unreachable())?;
        Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    fn post(&self, path: &str, payload: &Value, wait: u64) -> Result<ureq::http::Response<ureq::Body>, OllamaError> {
        self.reachable()?;
        let resp = self.agent(wait).post(format!("{}{path}", self.host)).send_json(payload).map_err(|_| self.unreachable())?;
        self.check(resp)
    }

    pub fn version(&self) -> Result<String, OllamaError> {
        Ok(self.get_json("/api/version", 5)?.get("version").and_then(Value::as_str).unwrap_or("").to_string())
    }

    /// The models on this computer, sorted by name.
    pub fn models(&self) -> Result<Vec<ModelInfo>, OllamaError> {
        let v = self.get_json("/api/tags", 10)?;
        let mut models: Vec<ModelInfo> = serde_json::from_value(v.get("models").cloned().unwrap_or(Value::Array(vec![]))).unwrap_or_default();
        // Ollama can also list models that run on its makers' servers. Those are left out, so
        // nothing said to a model leaves this computer.
        models.retain(|m| m.remote_host.is_empty() && m.remote_model.is_empty() && !runs_elsewhere(&m.name));
        models.sort_by_key(|m| m.name.to_lowercase());
        Ok(models)
    }

    /// What a model can do ("completion", "thinking", "vision", …). Empty when unknown.
    pub fn capabilities(&self, model: &str) -> Vec<String> {
        let Ok(resp) = self.post("/api/show", &json!({ "model": model }), 15) else { return vec![] };
        let text = resp.into_body().read_to_string().unwrap_or_default();
        serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v.get("capabilities").cloned())
            .and_then(|c| serde_json::from_value(c).ok())
            .unwrap_or_default()
    }

    /// Streams a chat answer, calling `on_chunk` for every piece, until done or cancelled.
    pub fn chat(&self, payload: &Value, cancel: &AtomicBool, mut on_chunk: impl FnMut(ChatChunk)) -> Result<(), OllamaError> {
        self.read_lines("/api/chat", payload, cancel, |v| {
            let msg = v.get("message");
            let field = |k: &str| msg.and_then(|m| m.get(k)).and_then(Value::as_str).unwrap_or("").to_string();
            let done = v.get("done").and_then(Value::as_bool).unwrap_or(false);
            let rate = match (v.get("eval_count").and_then(Value::as_f64), v.get("eval_duration").and_then(Value::as_f64)) {
                (Some(n), Some(d)) if done && d > 0.0 => Some(n / (d / 1e9)),
                _ => None,
            };
            let tool_calls = msg.and_then(|m| m.get("tool_calls")).and_then(Value::as_array).cloned().unwrap_or_default();
            on_chunk(ChatChunk { content: field("content"), thinking: field("thinking"), tool_calls, done, rate });
        })
    }

    /// Downloads a model, calling `on_progress(status, completed, total)` as it goes.
    pub fn pull(&self, name: &str, cancel: &AtomicBool, mut on_progress: impl FnMut(&str, Option<u64>, Option<u64>)) -> Result<(), OllamaError> {
        // Ollama fetches it, but at Fleece's asking.
        fleece_net::check().map_err(OllamaError)?;
        if runs_elsewhere(name) {
            return Err(OllamaError("That model runs on Ollama's servers, not on this computer, so Fleece doesn't use it.".into()));
        }
        self.read_lines("/api/pull", &json!({ "model": name, "stream": true }), cancel, |v| {
            let status = v.get("status").and_then(Value::as_str).unwrap_or("");
            on_progress(status, v.get("completed").and_then(Value::as_u64), v.get("total").and_then(Value::as_u64));
        })
    }

    pub fn delete(&self, name: &str) -> Result<(), OllamaError> {
        self.reachable()?;
        let resp = self
            .agent(30)
            .delete(format!("{}/api/delete", self.host))
            .force_send_body()
            .send_json(json!({ "model": name }))
            .map_err(|_| self.unreachable())?;
        self.check(resp).map(|_| ())
    }

    /// Asks for something that is answered line by line. A model can be silent for a minute
    /// while it loads, so the reading waits in a thread of its own and Stop works at once.
    /// The thread hangs up at the next line, which makes Ollama stop too.
    fn read_lines(&self, path: &'static str, payload: &Value, cancel: &AtomicBool, mut each: impl FnMut(&Value)) -> Result<(), OllamaError> {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Result<String, OllamaError>>(64);
        let (client, payload) = (self.clone(), payload.clone());
        std::thread::spawn(move || {
            let resp = match client.post(path, &payload, 600) {
                Ok(r) => r,
                Err(e) => return drop(tx.send(Err(e))),
            };
            for line in BufReader::new(resp.into_body().into_reader()).lines() {
                let line = line.map_err(|_| OllamaError("The connection to Ollama was lost.".into()));
                let last = line.is_err();
                if tx.send(line).is_err() || last {
                    return;
                }
            }
        });
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Ok(());
            }
            let line = match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(line) => line?,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            };
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let v: Value = serde_json::from_str(line).map_err(|_| OllamaError("The connection to Ollama was lost.".into()))?;
            if let Some(e) = v.get("error").and_then(Value::as_str) {
                return Err(OllamaError(e.to_string()));
            }
            each(&v);
        }
        Ok(())
    }
}

/// A model Fleece suggests.
#[derive(Debug, Clone, Copy)]
pub struct Pick {
    /// The name to give Ollama.
    pub name: &'static str,
    pub blurb: &'static str,
    /// The download, in bytes.
    pub size: u64,
    /// It only uses a part of itself for each word, so it stays quick when it doesn't fit on
    /// the graphics card.
    pub mixture: bool,
    pub coding: bool,
}

const fn pick(name: &'static str, tenths_of_gb: u64, mixture: bool, coding: bool, blurb: &'static str) -> Pick {
    Pick { name, blurb, size: tenths_of_gb * 100_000_000, mixture, coding }
}

/// Recommended models, smallest first. Sizes are from Ollama's library, December 2026.
pub const RECOMMENDED: &[Pick] = &[
    pick("qwen2.5-coder:3b", 19, false, true, "A small coding model. Quick, and good at following edit instructions."),
    pick("llama3.2", 20, false, false, "Small and quick. A good first model for everyday questions."),
    pick("qwen3.5:4b", 33, false, false, "A capable all-rounder for its size. It can read images."),
    pick("qwen2.5-coder:7b", 47, false, true, "Tuned for writing and explaining code. The best small choice for Code mode."),
    pick("qwen3.5:9b", 66, false, false, "Better answers than the small models, and it fits most graphics cards."),
    pick("gemma4:12b", 80, false, false, "Good writing, and it can read images."),
    pick("gpt-oss:20b", 138, true, false, "Thinks before it answers. Strong at reasoning, and quick for its size."),
    pick("devstral-small-2:24b", 152, false, true, "Made for changing code across a project."),
    pick("qwen3.8:27b", 177, false, false, "Careful, detailed answers. Best with a large graphics card."),
    pick("qwen3-coder:30b", 186, true, true, "A big step up for Code mode, and quick for its size."),
    pick("gemma4:26b", 187, true, false, "Strong writing and image reading, and quick for its size."),
    pick("muse-glimmer-1.5:30b", 192, false, false, "Strong at coding and multi-step work, and it can read images. Best with a large graphics card."),
    pick("nemotron-3-nano:30b", 243, true, false, "Good at reasoning, planning and long documents."),
    pick("qwen4:35b-a3b", 370, true, false, "One of the strongest models a home computer can run."),
    pick("qwen3-coder-next", 517, true, true, "The largest coding model here, for computers with 64 GB of memory."),
    pick("gpt-oss:120b", 654, true, false, "A very large reasoning model, for computers with 96 GB of memory or more."),
];

/// Did this model fail to start because it is newer than this Ollama?
pub fn too_new(error: &str) -> bool {
    ["unknown pre-tokenizer type", "unknown model architecture", "unsupported model architecture"].iter().any(|s| error.contains(s))
}

/// Why a download failed, in plain words where Ollama's own are not.
pub fn plain_pull_error(e: &str) -> String {
    if let Some(rest) = e.split("requires ollama version ").nth(1).or_else(|| e.split("requires Ollama version ").nth(1)) {
        let need = rest.split_whitespace().next().unwrap_or("").trim_start_matches('v');
        let have = rest.split("current version is ").nth(1).map(|v| v.trim_start_matches('v').trim_end_matches([')', '.']));
        let have = have.map(|h| format!(" You have {h}.")).unwrap_or_default();
        return format!("This model needs Ollama {need} or newer.{have} Update Ollama from ollama.com/download, then try again.");
    }
    if e.contains("sharded GGUF") {
        return "This model is split into several files, which Ollama can't download yet. Try another size or another page.".into();
    }
    if e.contains("file does not exist") {
        return "Ollama has no model with that name.".into();
    }
    if e.contains("no space left") {
        return "There isn't enough free space on this disk for that model.".into();
    }
    e.to_string()
}

/// "name:latest" → "name".
pub fn base_name(name: &str) -> &str {
    name.strip_suffix(":latest").unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts() {
        assert_eq!(Client::new("").host, DEFAULT_HOST);
        assert_eq!(Client::new("localhost:11434/").host, "http://localhost:11434");
        assert_eq!(base_name("mistral:latest"), "mistral");
    }

    #[test]
    fn pull_errors() {
        assert_eq!(
            plain_pull_error("model requires ollama version v0.40.21 or newer (current version is v0.40.15)"),
            "This model needs Ollama 0.40.21 or newer. You have 0.40.15. Update Ollama from ollama.com/download, then try again."
        );
        assert!(plain_pull_error("400: only contains sharded GGUF files.").starts_with("This model is split"));
        assert_eq!(plain_pull_error("other"), "other");
        assert!(too_new("error loading model vocabulary: unknown pre-tokenizer type: 'inkling2'"));
        assert!(!too_new("out of memory"));
    }

    #[test]
    fn unreachable_host() {
        let c = Client::new("http://127.0.0.1:9");
        assert_eq!(c.models().unwrap_err().0, "Can't reach Ollama at http://127.0.0.1:9.");
    }
}
