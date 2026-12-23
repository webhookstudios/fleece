//! Chats and settings, kept as plain JSON files in the user's folders.
//!
//! The files are the same as Fleece 1.x's, so chats and settings carry over:
//! - Linux: `~/.local/share/fleece/chats/<id>.json` and `~/.config/fleece/config.json`
//! - Windows: `%APPDATA%\Fleece\chats` and `%APPDATA%\Fleece\config.json`
//! - Mac: `~/Library/Application Support/Fleece/…`
//!
//! Keys this version doesn't know are kept when a file is saved again.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub struct Paths {
    pub data: PathBuf,
    pub config: PathBuf,
}

impl Paths {
    /// `FLEECE_DATA_DIR` and `FLEECE_CONFIG_DIR` override the folders (for testing).
    pub fn get() -> Self {
        let pick = |var: &str, linux: Option<PathBuf>, other: Option<PathBuf>| -> PathBuf {
            if let Some(v) = std::env::var_os(var) {
                return PathBuf::from(v);
            }
            let base = if cfg!(target_os = "linux") { linux } else { other };
            base.unwrap_or_else(|| PathBuf::from("."))
        };
        Self {
            data: pick("FLEECE_DATA_DIR", dirs::data_dir().map(|d| d.join("fleece")), dirs::data_dir().map(|d| d.join("Fleece"))),
            config: pick("FLEECE_CONFIG_DIR", dirs::config_dir().map(|d| d.join("fleece")), dirs::config_dir().map(|d| d.join("Fleece"))),
        }
    }

    pub fn chats(&self) -> PathBuf {
        self.data.join("chats")
    }
}

pub fn write_json(path: &Path, value: &impl Serialize) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(value).map_err(std::io::Error::other)?)?;
    std::fs::rename(&tmp, path)
}

#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
pub struct ProjectSettings {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub command: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cwd: String,
    /// How much the agent may do here without asking.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub agent: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Instructions with a name, to pick for a chat.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Instructions {
    pub id: String,
    pub name: String,
    pub text: String,
}

/// What a new Fleece starts with.
fn starters() -> Vec<Instructions> {
    [
        ("proofreader", "Proofreader", "Correct the spelling, grammar and punctuation of what I send. Keep my wording and tone. Give the corrected text first, then a short list of what you changed."),
        ("simply", "Explain simply", "Explain things in plain, everyday words, as if to someone new to the subject. Use short sentences and one good example. Explain any special term the first time you use it."),
        ("ideas", "Brainstorm", "Help me find ideas. Give several that are really different from each other, a sentence or two for each, and finish with one question that would help narrow them down."),
    ]
    .map(|(id, name, text)| Instructions { id: id.into(), name: name.into(), text: text.into() })
    .into()
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Config {
    pub host: String,
    pub model: String,
    pub system_prompt: String,
    pub instructions: Vec<Instructions>,
    pub temperature: f64,
    pub num_ctx: u32,
    pub show_thinking: bool,
    pub mode: String,
    pub code_model: String,
    pub last_project: String,
    pub recent_projects: Vec<String>,
    pub projects: BTreeMap<String, ProjectSettings>,
    pub code_tip_shown: Vec<String>,
    /// Code shows the agent rather than the assistant.
    pub agent_on: bool,
    /// The guide to models that can be an agent was read.
    pub agent_guide_seen: bool,
    /// What Hands-free means was read and agreed to.
    pub agent_free_ok: bool,
    /// Fleece makes no connections to the internet.
    pub offline: bool,
    /// Chats stay when Fleece closes.
    pub keep_chats: bool,
    /// Recent projects, and what was chosen for them, stay when Fleece closes.
    pub keep_code: bool,
    /// The first-launch window was read.
    pub welcome_seen: bool,
    pub speech_voice: String,
    pub speech_speed: f32,
    /// The listening model: quick or careful.
    pub listen_model: String,
    /// The look: a Sedge theme id, "system"/"light"/"dark", and an accent color ("" = theme's).
    pub theme: String,
    pub scheme: String,
    pub accent: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            host: crate::ollama::DEFAULT_HOST.into(),
            model: String::new(),
            system_prompt: String::new(),
            instructions: starters(),
            temperature: 0.7,
            num_ctx: 8192,
            show_thinking: true,
            mode: "chat".into(),
            code_model: String::new(),
            last_project: String::new(),
            recent_projects: vec![],
            projects: BTreeMap::new(),
            code_tip_shown: vec![],
            agent_on: false,
            agent_guide_seen: false,
            agent_free_ok: false,
            offline: false,
            keep_chats: true,
            keep_code: true,
            welcome_seen: false,
            speech_voice: "af_heart".into(),
            speech_speed: 1.0,
            listen_model: "base".into(),
            theme: String::new(),
            scheme: String::new(),
            accent: String::new(),
            extra: Map::new(),
        }
    }
}

impl Config {
    pub fn path(dir: &Path) -> PathBuf {
        dir.join("config.json")
    }

    pub fn load(dir: &Path) -> Self {
        let mut c: Config = std::fs::read(Self::path(dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        if c.theme.is_empty() {
            // Fleece 1.x kept its look in a file of its own.
            let old = dirs::config_dir().map(|d| d.join("io.github.webhookstudios.Fleece").join("theme.json"));
            let v: Value = old.and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
            let get = |k: &str, d: &str| v.get(k).and_then(Value::as_str).unwrap_or(d).to_string();
            c.theme = get("theme", "sedge");
            c.scheme = get("scheme", "system");
            c.accent = get("accent", "");
        }
        if c.scheme.is_empty() {
            c.scheme = "system".into();
        }
        c.num_ctx = c.num_ctx.clamp(1024, 131072);
        c.temperature = c.temperature.clamp(0.0, 2.0);
        c.speech_speed = c.speech_speed.clamp(0.5, 2.0);
        c
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        write_json(&Self::path(dir), self)
    }

    /// Forgets which projects were opened, and what was chosen for them.
    pub fn clear_projects(&mut self) {
        self.last_project.clear();
        self.recent_projects.clear();
        self.projects.clear();
    }

    pub fn project(&self, path: &str) -> ProjectSettings {
        self.projects.get(path).cloned().unwrap_or_default()
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Message {
    pub role: String,
    #[serde(default)]
    pub content: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub thinking: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats: Option<String>,
    /// Files and pictures sent along. Of pictures, the saved chat holds only the name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<crate::files::Attached>,
    /// For an answer: the files of the chat's folder it was given parts of.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Message {
    pub fn new(role: &str, content: &str) -> Self {
        Self { role: role.into(), content: content.into(), ..Default::default() }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Chat {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub created: f64,
    #[serde(default)]
    pub updated: f64,
    #[serde(default)]
    pub messages: Vec<Message>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// The id of the saved instructions this chat uses.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub instructions: String,
    /// The folder whose documents this chat is about.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub folder: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

pub const NEW_CHAT: &str = "New chat";

impl Chat {
    pub fn new(model: &str) -> Self {
        let now = crate::now();
        Self { id: crate::new_id(), title: NEW_CHAT.into(), folder: String::new(), model: model.into(), created: now, updated: now, messages: vec![], pinned: false, instructions: String::new(), extra: Map::new() }
    }

    pub fn has_user_message(&self) -> bool {
        self.messages.iter().any(|m| m.role == "user")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChatSummary {
    pub id: String,
    pub title: String,
    pub model: String,
    pub updated: f64,
    pub pinned: bool,
}

pub struct ChatStore {
    pub dir: PathBuf,
}

impl ChatStore {
    pub fn new(paths: &Paths) -> Self {
        Self { dir: paths.chats() }
    }

    fn file(&self, id: &str) -> PathBuf {
        // Ids are hex; anything else can't name a file outside the folder.
        let safe: String = id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
        self.dir.join(format!("{safe}.json"))
    }

    /// Every saved chat: pinned ones, then the rest, newest first.
    pub fn list(&self) -> Vec<ChatSummary> {
        #[derive(Deserialize)]
        struct Head {
            id: String,
            #[serde(default)]
            title: String,
            #[serde(default)]
            model: String,
            #[serde(default)]
            updated: f64,
            #[serde(default)]
            pinned: bool,
        }
        let mut out: Vec<ChatSummary> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".json"))
            .filter_map(|e| std::fs::read(e.path()).ok())
            .filter_map(|b| serde_json::from_slice::<Head>(&b).ok())
            .map(|h| ChatSummary { id: h.id, title: h.title, model: h.model, updated: h.updated, pinned: h.pinned })
            .collect();
        out.sort_by(|a, b| b.pinned.cmp(&a.pinned).then(b.updated.total_cmp(&a.updated)));
        out
    }

    pub fn load(&self, id: &str) -> Option<Chat> {
        serde_json::from_slice(&std::fs::read(self.file(id)).ok()?).ok()
    }

    pub fn save(&self, chat: &mut Chat) -> std::io::Result<()> {
        chat.updated = crate::now();
        write_json(&self.file(&chat.id), chat)
    }

    /// Changes a saved chat without making it the newest: its name, or whether it is pinned.
    pub fn change(&self, id: &str, change: impl FnOnce(&mut Chat)) {
        if let Some(mut chat) = self.load(id) {
            change(&mut chat);
            let _ = write_json(&self.file(id), &chat);
        }
    }

    pub fn delete(&self, id: &str) {
        let _ = std::fs::remove_file(self.file(id));
    }

    /// Deletes every chat. Only the files chats are kept in are touched.
    pub fn clear(&self) {
        for f in std::fs::read_dir(&self.dir).into_iter().flatten().flatten().map(|e| e.path()) {
            if f.extension().is_some_and(|e| e == "json" || e == "tmp") {
                let _ = std::fs::remove_file(f);
            }
        }
    }
}

/// The sidebar's day groups.
pub fn bucket(updated: f64, now: f64, today_start: f64) -> &'static str {
    let _ = now;
    let day = 86400.0;
    if updated >= today_start {
        "Today"
    } else if updated >= today_start - day {
        "Yesterday"
    } else if updated >= today_start - 7.0 * day {
        "Previous 7 days"
    } else {
        "Older"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_python_files_and_keeps_unknown_keys() {
        let dir = std::env::temp_dir().join(format!("fleece-test-{}", crate::new_id()));
        std::fs::create_dir_all(dir.join("chats")).unwrap();
        std::fs::write(
            dir.join("config.json"),
            r#"{"host": "http://127.0.0.1:11434", "model": "gemma3:4b", "num_ctx": 4096, "projects": {"/p": {"cwd": "/p/src"}}, "future": 3}"#,
        )
        .unwrap();
        let c = Config::load(&dir);
        assert_eq!(c.model, "gemma3:4b");
        assert_eq!(c.num_ctx, 4096);
        assert_eq!(c.project("/p").cwd, "/p/src");
        c.save(&dir).unwrap();
        let back: Value = serde_json::from_slice(&std::fs::read(dir.join("config.json")).unwrap()).unwrap();
        assert_eq!(back["future"], 3);

        std::fs::write(
            dir.join("chats/abc.json"),
            r#"{"id": "abc", "title": "Hi", "model": "m", "created": 1.0, "updated": 2.0, "messages": [{"role": "user", "content": "x"}, {"role": "assistant", "content": "y", "stats": "m · 9 tokens/s"}]}"#,
        )
        .unwrap();
        let store = ChatStore { dir: dir.join("chats") };
        assert_eq!(store.list()[0].title, "Hi");
        let mut chat = store.load("abc").unwrap();
        assert_eq!(chat.messages[1].stats.as_deref(), Some("m · 9 tokens/s"));
        store.save(&mut chat).unwrap();
        let text = std::fs::read_to_string(dir.join("chats/abc.json")).unwrap();
        assert!(!text.contains("thinking"));
        assert!(store.load("../config").is_none());
        store.save(&mut Chat::new("m")).unwrap();
        assert_ne!(store.list()[0].id, "abc");
        let updated = chat.updated;
        store.change("abc", |c| c.pinned = true);
        assert_eq!((store.list()[0].id.as_str(), store.list()[0].updated), ("abc", updated));
        let _ = std::fs::remove_dir_all(dir);
    }
}
