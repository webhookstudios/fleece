//! The AI that writes batch lists: a model on this computer, through Ollama. Only this
//! computer's own address is ever contacted, so nothing typed leaves it. It is only asked
//! for text shaped as JSON.

use std::io::{BufRead, BufReader};
use std::time::Duration;

use serde_json::{Value, json};

pub const OLLAMA: &str = "http://127.0.0.1:11434";

/// (id, label); the first is the default. All run on this computer.
pub const MODELS: &[(&str, &str)] =
    &[("qwen3.5:4b", "Qwen 3.5 · 4B (8 GB)"), ("qwen3:8b", "Qwen 3 · 8B (16 GB)"), ("qwen3:14b", "Qwen 3 · 14B (32 GB)")];

fn agent(timeout: Option<u64>) -> ureq::Agent {
    ureq::Agent::config_builder()
        // Straight to this computer: no proxy and no redirects.
        .proxy(None)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(timeout.map(Duration::from_secs))
        .build()
        .into()
}

/// Asks for one answer shaped by `schema` and returns it as JSON.
pub fn ask(model: &str, system: &str, user: &str, schema: &Value) -> Result<Value, String> {
    let mut body = json!({
        "model": model,
        "stream": false,
        "think": false,
        "format": schema,
        "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}],
        "options": {"num_ctx": 16384, "num_predict": 6144, "temperature": 0.8},
        "keep_alive": "5m",
    });
    let send = |body: &Value| agent(Some(600)).post(format!("{OLLAMA}/api/chat")).send_json(body);
    let mut res = send(&body);
    // Models without a thinking switch refuse the field.
    if res.as_ref().is_ok_and(|r| r.status() == 400) {
        body.as_object_mut().expect("object").remove("think");
        res = send(&body);
    }
    let mut res = res.map_err(|_| "Couldn't reach the model on this computer. Make sure Ollama is running.")?;
    let status = res.status().as_u16();
    let v: Value = res.body_mut().read_json().map_err(|_| format!("Ollama sent an answer Fleece couldn't read (status {status})."))?;
    if status != 200 {
        return Err(v["error"].as_str().map_or_else(|| format!("The request failed ({status})."), str::to_string));
    }
    json_in(v["message"]["content"].as_str().unwrap_or("")).ok_or_else(|| "The model didn't answer in the expected form. Try again, or pick a larger model.".into())
}

/// The JSON object in a reply, allowing for code fences or words around it.
pub fn json_in(text: &str) -> Option<Value> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    serde_json::from_str(text.get(start..=end)?).ok()
}

/// The models Ollama has, or why it can't be asked.
pub fn local_models() -> Result<Vec<String>, String> {
    let mut res = agent(Some(4)).get(format!("{OLLAMA}/api/tags")).call().map_err(|_| "Ollama isn't running on this computer.".to_string())?;
    let v: Value = res.body_mut().read_json().map_err(|e| e.to_string())?;
    // Ollama can also list models that run on someone else's servers; those are left out, so
    // nothing typed here leaves the computer.
    Ok(v["models"].as_array().into_iter().flatten().filter(|m| on_this_computer(m)).filter_map(|m| m["name"].as_str().map(String::from)).collect())
}

/// Downloads a local model, reporting (bytes done, bytes in all).
pub fn pull(model: &str, mut progress: impl FnMut(u64, u64) -> bool) -> Result<(), String> {
    fleece_net::check()?;
    let mut res = agent(None).post(format!("{OLLAMA}/api/pull")).send_json(json!({"model": model})).map_err(|e| format!("Couldn't ask Ollama for the model: {e}"))?;
    for line in BufReader::new(res.body_mut().as_reader()).lines() {
        let v: Value = serde_json::from_str(&line.map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        if let Some(e) = v["error"].as_str() {
            return Err(e.to_string());
        }
        fleece_net::check()?;
        if !progress(v["completed"].as_u64().unwrap_or(0), v["total"].as_u64().unwrap_or(0)) {
            return Err("Stopped.".into());
        }
        if v["status"] == "success" {
            return Ok(());
        }
    }
    Err("The download ended early. Try again to carry on.".into())
}

/// Asks Ollama to give the graphics memory back, so the picture model has room.
pub fn unload_local(model: &str) {
    let _ = agent(Some(10)).post(format!("{OLLAMA}/api/generate")).send_json(json!({"model": model, "keep_alive": 0}));
}

fn on_this_computer(model: &Value) -> bool {
    let name = model["name"].as_str().unwrap_or("");
    let tag = name.rsplit(':').next().unwrap_or("");
    model["remote_host"].as_str().is_none_or(str::is_empty) && model["remote_model"].as_str().is_none_or(str::is_empty) && !tag.ends_with("cloud")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_json_and_stays_on_this_computer() {
        assert_eq!(json_in("Here:\n```json\n{\"a\":1}\n```").unwrap()["a"], 1);
        assert!(json_in("no").is_none());
        assert!(OLLAMA.starts_with("http://127.0.0.1:"));
    }

    #[test]
    fn leaves_out_models_that_run_elsewhere() {
        assert!(on_this_computer(&json!({"name": "qwen3:8b"})));
        assert!(!on_this_computer(&json!({"name": "qwen3-coder:480b-cloud"})));
        assert!(!on_this_computer(&json!({"name": "kimi:cloud"})));
        assert!(!on_this_computer(&json!({"name": "big:latest", "remote_host": "https://example.com"})));
    }
}
