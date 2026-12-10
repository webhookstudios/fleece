//! A small client for the Ollama HTTP API.
//!
//! Streams (chat answers and downloads) arrive as newline-delimited JSON. Each is read on the
//! caller's thread; setting the `cancel` flag ends it after the next line.

use std::io::{BufRead, BufReader};
use std::sync::atomic::{AtomicBool, Ordering};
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
}

/// One piece of a streamed chat answer.
#[derive(Debug, Default, Clone)]
pub struct ChatChunk {
    pub content: String,
    pub thinking: String,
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
        let resp = self.agent(wait).get(format!("{}{path}", self.host)).call().map_err(|_| self.unreachable())?;
        let text = self.check(resp)?.into_body().read_to_string().map_err(|_| self.unreachable())?;
        Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    fn post(&self, path: &str, payload: &Value, wait: u64) -> Result<ureq::http::Response<ureq::Body>, OllamaError> {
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
        let resp = self.post("/api/chat", payload, 600)?;
        self.read_lines(resp, cancel, |v| {
            let msg = v.get("message");
            let field = |k: &str| msg.and_then(|m| m.get(k)).and_then(Value::as_str).unwrap_or("").to_string();
            let done = v.get("done").and_then(Value::as_bool).unwrap_or(false);
            let rate = match (v.get("eval_count").and_then(Value::as_f64), v.get("eval_duration").and_then(Value::as_f64)) {
                (Some(n), Some(d)) if done && d > 0.0 => Some(n / (d / 1e9)),
                _ => None,
            };
            on_chunk(ChatChunk { content: field("content"), thinking: field("thinking"), done, rate });
        })
    }

    /// Downloads a model, calling `on_progress(status, completed, total)` as it goes.
    pub fn pull(&self, name: &str, cancel: &AtomicBool, mut on_progress: impl FnMut(&str, Option<u64>, Option<u64>)) -> Result<(), OllamaError> {
        let resp = self.post("/api/pull", &json!({ "model": name, "stream": true }), 600)?;
        self.read_lines(resp, cancel, |v| {
            let status = v.get("status").and_then(Value::as_str).unwrap_or("");
            on_progress(status, v.get("completed").and_then(Value::as_u64), v.get("total").and_then(Value::as_u64));
        })
    }

    pub fn delete(&self, name: &str) -> Result<(), OllamaError> {
        let resp = self
            .agent(30)
            .delete(format!("{}/api/delete", self.host))
            .force_send_body()
            .send_json(json!({ "model": name }))
            .map_err(|_| self.unreachable())?;
        self.check(resp).map(|_| ())
    }

    fn read_lines(&self, resp: ureq::http::Response<ureq::Body>, cancel: &AtomicBool, mut each: impl FnMut(&Value)) -> Result<(), OllamaError> {
        let reader = BufReader::new(resp.into_body().into_reader());
        for line in reader.lines() {
            if cancel.load(Ordering::Relaxed) {
                return Ok(());
            }
            let line = line.map_err(|_| OllamaError("The connection to Ollama was lost.".into()))?;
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

/// Recommended models: name, short description, approximate download size.
pub const RECOMMENDED: &[(&str, &str, &str)] = &[
    ("llama3.2:3b", "Small and quick. A good first model for everyday questions.", "2.0 GB"),
    ("gemma3:4b", "A capable all-rounder. Good writing, and it can read images.", "3.3 GB"),
    ("phi4-mini", "A compact model that is strong at reasoning for its size.", "2.5 GB"),
    ("qwen3:8b", "Thinks before it answers. Strong at maths, code and planning.", "5.2 GB"),
    ("llama3.1:8b", "A larger, more capable general model. Wants about 8 GB of RAM.", "4.9 GB"),
    ("qwen2.5-coder:7b", "Tuned for writing and explaining code. The best choice for Code mode.", "4.7 GB"),
    ("qwen2.5-coder:3b", "A small coding model. Quick, and good at following edit instructions.", "1.9 GB"),
    ("deepseek-r1:8b", "Shows its reasoning step by step on harder problems.", "5.2 GB"),
    ("mistral", "Fast and capable. A long-time favorite.", "4.1 GB"),
];

pub const CODING: &[&str] = &["qwen2.5-coder:7b", "qwen2.5-coder:3b"];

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
    fn unreachable_host() {
        let c = Client::new("http://127.0.0.1:9");
        assert_eq!(c.models().unwrap_err().0, "Can't reach Ollama at http://127.0.0.1:9.");
    }
}
