//! Fleece's state: settings, chats, models, streaming answers, downloads and dialogs.
//! Work that waits on Ollama runs on threads and reports back through [`Msg`].

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use fleece_core::ollama::ModelDetails;
use fleece_core::store::NEW_CHAT;
use fleece_core::{Chat, ChatStore, ChatSummary, Client, Config, Message, ModelInfo, Paths};
use serde_json::{Value, json};

use crate::code::CodeWs;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Chat,
    Code,
}

/// Where a streamed answer goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    Chat,
    Code,
}

pub enum Msg {
    Models(Result<Vec<ModelInfo>, String>),
    Chunk { target: Target, token: u64, content: String, thinking: String },
    Done { target: Target, token: u64, stats: Option<String>, error: Option<String> },
    Pull { name: String, status: String, done: Option<u64>, total: Option<u64> },
    PullDone { name: String, error: Option<String>, cancelled: bool },
    Removed(Option<String>),
}

pub struct Download {
    pub status: String,
    pub done: Option<u64>,
    pub total: Option<u64>,
    pub cancel: Arc<AtomicBool>,
}

/// The answer being written in the chat.
pub struct Live {
    pub token: u64,
    pub started: Instant,
    pub think_secs: Option<u64>,
    pub cancel: Arc<AtomicBool>,
}

/// The one-time "this model may struggle with code" question.
pub struct Tip {
    pub model: String,
    pub text: String,
    pub better: Option<String>,
    pub question: String,
    pub extra: String,
    pub change: Option<bool>,
}

#[derive(Default)]
pub struct Dialogs {
    pub settings: bool,
    pub models: Option<bool>, // Some(coding)
    pub policies: bool,
    pub policies_tab: crate::policies::Tab,
    pub about: bool,
    pub tip: Option<Tip>,
    pub remove_model: Option<String>,
    pub host_edit: String,
    pub custom_model: String,
}

pub struct FleeceApp {
    pub ctx: egui::Context,
    pub paths: Paths,
    pub config: Config,
    /// Keeps Fleece in the shared Sedge look (webhookstudios/theme.json).
    pub follower: sedge_kit::shared::Follower,
    pub store: ChatStore,
    pub tx: Sender<Msg>,
    rx: Receiver<Msg>,

    pub mode: Mode,
    pub chats: Vec<ChatSummary>,
    pub chat: Chat,
    pub search: String,
    pub sidebar: bool,
    pub composer: String,
    pub focus_composer: bool,

    pub models: Vec<String>,
    pub details: HashMap<String, ModelDetails>,
    pub sizes: HashMap<String, u64>,
    pub models_error: Option<String>,
    pub models_loaded: bool,
    pub caps: Arc<Mutex<HashMap<String, Vec<String>>>>,

    pub live: Option<Live>,
    generation: u64,
    /// An error shown under the last answer (index into the chat's messages).
    pub answer_error: Option<(usize, String)>,
    first_prompt: Option<String>,

    pub downloads: HashMap<String, Download>,
    pub dialogs: Dialogs,
    pub toast: Option<(String, Instant)>,
    pub code: Option<CodeWs>,
    pub md: crate::markdown::Cache,
    /// When a copy button was pressed (for its check mark).
    pub copied: Option<(egui::Id, Instant)>,
    look: Option<(String, String, String, bool)>,
    pub allow_close: bool,
}

impl FleeceApp {
    pub fn new(cc: &eframe::CreationContext, args: crate::Args) -> Self {
        let ctx = cc.egui_ctx.clone();
        egui_extras::install_image_loaders(&ctx);
        install_fonts(&ctx);
        let paths = Paths::get();
        let existed = Config::path(&paths.config).exists();
        let mut config = Config::load(&paths.config);
        // A look carried over from Fleece 1.x counts as the user's own too.
        let existed = existed || !sedge_kit::shared::Look::of(&config.theme, &config.scheme, &config.accent).is_default();
        let follower = sedge_kit::shared::Follower::new("io.github.webhookstudios.Fleece", "Fleece", &mut config.theme, &mut config.scheme, &mut config.accent, existed);
        if let Some(folder) = &args.code {
            config.last_project = folder.to_string_lossy().into();
            config.mode = "code".into();
        }
        let store = ChatStore::new(&paths);
        let (tx, rx) = channel();
        let dialogs = Dialogs { settings: args.settings, models: args.models.then_some(false), host_edit: config.host.clone(), ..Default::default() };
        let mut app = Self {
            ctx,
            chats: store.list(),
            chat: Chat::new(&config.model),
            paths,
            store,
            tx,
            rx,
            mode: Mode::Chat,
            search: String::new(),
            sidebar: true,
            composer: String::new(),
            focus_composer: true,
            models: vec![],
            details: HashMap::new(),
            sizes: HashMap::new(),
            models_error: None,
            models_loaded: false,
            caps: Default::default(),
            live: None,
            generation: 0,
            answer_error: None,
            first_prompt: args.send,
            downloads: HashMap::new(),
            dialogs,
            toast: None,
            code: None,
            md: Default::default(),
            copied: None,
            look: None,
            allow_close: false,
            config,
            follower,
        };
        app.refresh_models();
        if app.config.mode == "code" {
            app.set_mode(Mode::Code);
        }
        app.save_config();
        app
    }

    pub fn client(&self) -> Client {
        Client::new(&self.config.host)
    }

    pub fn save_config(&self) {
        let _ = self.config.save(&self.paths.config);
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), Instant::now() + Duration::from_secs(4)));
    }

    // ---- each frame ----------------------------------------------------------------------

    pub fn frame_start(&mut self, ctx: &egui::Context) {
        let c = &mut self.config;
        if self.follower.poll(ctx, &mut c.theme, &mut c.scheme, &mut c.accent) {
            self.save_config();
        }
        let system_dark = ctx.system_theme().map(|t| t == egui::Theme::Dark).unwrap_or(true);
        let look = (self.config.theme.clone(), self.config.scheme.clone(), self.config.accent.clone(), system_dark);
        if self.look.as_ref() != Some(&look) {
            let p = sedge_kit::Palette::resolve(&look.0, &look.1, &look.2, look.3);
            sedge_kit::apply(ctx, &p);
            crisp_text(ctx);
            let mut style = (*ctx.global_style()).clone();
            style.text_styles.insert(egui::TextStyle::Monospace, egui::FontId::monospace(13.5));
            ctx.set_global_style(style);
            self.look = Some(look);
        }
        while let Ok(msg) = self.rx.try_recv() {
            self.handle(msg);
        }
        if self.toast.as_ref().is_some_and(|t| Instant::now() > t.1) {
            self.toast = None;
        }
        if let Some(code) = &mut self.code {
            code.poll();
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close {
            if self.code.as_ref().is_some_and(|c| c.unsaved_count() > 0) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.set_mode(Mode::Code);
                if let Some(code) = &mut self.code {
                    code.confirm = Some(crate::code::Confirm::Unsaved(crate::code::After::Quit));
                }
            }
        }
        self.shortcuts(ctx);
    }

    pub fn frame_end(&mut self, ctx: &egui::Context) {
        if self.live.is_some() || !self.downloads.is_empty() || self.code.as_ref().is_some_and(|c| c.busy()) {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if let Some((_, until)) = &self.toast {
            ctx.request_repaint_after(until.saturating_duration_since(Instant::now()));
        }
    }

    pub fn on_exit(&mut self) {
        if let Some(code) = &mut self.code {
            code.shutdown();
        }
        self.cancel_for_switch();
        self.save_config();
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        use egui::{Key, KeyboardShortcut, Modifiers};
        let hit = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(m, k)));
        if hit(Modifiers::COMMAND, Key::Q) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if hit(Modifiers::COMMAND, Key::Comma) {
            self.open_settings();
        }
        if self.mode == Mode::Chat && hit(Modifiers::COMMAND, Key::N) {
            self.new_chat();
        }
        if self.mode == Mode::Code {
            crate::code::shortcuts(self, ctx);
        }
    }

    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Models(result) => self.models_loaded(result),
            Msg::Chunk { target: Target::Chat, token, content, thinking } => {
                if self.live.as_ref().is_some_and(|l| l.token == token) {
                    let has_content = !content.is_empty();
                    if let Some(m) = self.chat.messages.last_mut() {
                        m.content.push_str(&content);
                        m.thinking.push_str(&thinking);
                        let live = self.live.as_mut().unwrap();
                        if has_content && !m.thinking.is_empty() && live.think_secs.is_none() {
                            live.think_secs = Some(live.started.elapsed().as_secs().max(1));
                        }
                    }
                }
            }
            Msg::Done { target: Target::Chat, token, stats, error } => self.answer_done(token, stats, error),
            Msg::Chunk { target: Target::Code, token, content, thinking } => {
                if let Some(code) = &mut self.code {
                    code.ai.chunk(token, &content, &thinking);
                }
            }
            Msg::Done { target: Target::Code, token, stats, error } => {
                if let Some(code) = &mut self.code {
                    code.ai.done(token, stats, error);
                }
            }
            Msg::Pull { name, status, done, total } => {
                if let Some(d) = self.downloads.get_mut(&name) {
                    d.status = status;
                    d.done = done;
                    d.total = total;
                }
            }
            Msg::PullDone { name, error, cancelled } => {
                self.downloads.remove(&name);
                match error {
                    Some(e) if !cancelled => self.toast(e),
                    None if !cancelled => {
                        self.toast(format!("{name} is ready"));
                        if self.config.model.is_empty() {
                            self.config.model = name.clone();
                            self.save_config();
                        }
                    }
                    _ => {}
                }
                self.refresh_models();
            }
            Msg::Removed(error) => {
                if let Some(e) = error {
                    self.toast(e);
                }
                self.refresh_models();
            }
        }
    }

    // ---- models --------------------------------------------------------------------------

    pub fn refresh_models(&mut self) {
        let (client, tx, ctx) = (self.client(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Models(client.models().map_err(|e| e.0)));
            ctx.request_repaint();
        });
    }

    fn models_loaded(&mut self, result: Result<Vec<ModelInfo>, String>) {
        self.models_loaded = true;
        let (list, error) = match result {
            Ok(l) => (l, None),
            Err(e) => (vec![], Some(e)),
        };
        self.models = list.iter().map(|m| m.name.clone()).collect();
        self.details = list.iter().map(|m| (m.name.clone(), m.details.clone())).collect();
        self.sizes = list.iter().map(|m| (m.name.clone(), m.size)).collect();
        self.models_error = error;
        if let Some(code) = &mut self.code {
            code.ai.models_changed(&self.models, &self.config);
        }
        if self.models.iter().any(|_| true) {
            if let Some(text) = self.first_prompt.take() {
                let text: String = text;
                self.send_text(&text);
            }
        }
    }

    /// The model the chat uses: the chat's own, else the last one picked, else the first.
    pub fn current_model(&self) -> String {
        for want in [&self.chat.model, &self.config.model] {
            if self.models.contains(want) {
                return want.clone();
            }
        }
        self.models.first().cloned().unwrap_or_default()
    }

    pub fn pick_model(&mut self, name: &str) {
        self.config.model = name.into();
        self.chat.model = name.into();
        self.save_config();
    }

    pub fn download(&mut self, name: &str) {
        let name = name.trim().to_string();
        if name.is_empty() || self.downloads.contains_key(&name) {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.downloads.insert(name.clone(), Download { status: "Starting…".into(), done: None, total: None, cancel: cancel.clone() });
        let (client, tx, ctx) = (self.client(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let mut last = Instant::now() - Duration::from_secs(1);
            let result = client.pull(&name, &cancel, |status, done, total| {
                if last.elapsed() > Duration::from_millis(120) {
                    last = Instant::now();
                    let _ = tx.send(Msg::Pull { name: name.clone(), status: status.into(), done, total });
                    ctx.request_repaint();
                }
            });
            let cancelled = cancel.load(Ordering::Relaxed);
            let _ = tx.send(Msg::PullDone { name, error: result.err().map(|e| e.0), cancelled });
            ctx.request_repaint();
        });
    }

    pub fn remove_model(&mut self, name: &str) {
        let (client, tx, ctx, name) = (self.client(), self.tx.clone(), self.ctx.clone(), name.to_string());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Removed(client.delete(&name).err().map(|e| e.0)));
            ctx.request_repaint();
        });
    }

    pub fn open_settings(&mut self) {
        self.dialogs.host_edit = self.config.host.clone();
        self.dialogs.settings = true;
    }

    pub fn host_changed(&mut self) {
        let host = self.dialogs.host_edit.trim();
        self.config.host = if host.is_empty() { fleece_core::ollama::DEFAULT_HOST.into() } else { host.into() };
        self.dialogs.host_edit = self.config.host.clone();
        self.save_config();
        self.caps.lock().unwrap().clear();
        self.refresh_models();
    }

    // ---- chats ---------------------------------------------------------------------------

    pub fn reload_list(&mut self) {
        self.chats = self.store.list();
    }

    /// Stops a running answer before another chat is shown, keeping what was written so far.
    fn cancel_for_switch(&mut self) {
        let Some(live) = self.live.take() else { return };
        live.cancel.store(true, Ordering::Relaxed);
        self.generation += 1;
        if self.chat.messages.last().is_some_and(|m| m.role == "assistant" && m.content.is_empty()) {
            self.chat.messages.pop();
        }
        if self.chat.has_user_message() {
            let _ = self.store.save(&mut self.chat);
        }
        self.reload_list();
    }

    pub fn new_chat(&mut self) {
        self.cancel_for_switch();
        self.chat = Chat::new(&self.current_model());
        self.answer_error = None;
        self.focus_composer = true;
        if self.mode != Mode::Chat {
            self.set_mode(Mode::Chat);
        }
    }

    pub fn open_chat(&mut self, id: &str) {
        let Some(chat) = self.store.load(id) else {
            self.toast("That chat could not be opened.");
            return;
        };
        self.cancel_for_switch();
        self.chat = chat;
        self.answer_error = None;
        self.focus_composer = true;
    }

    pub fn delete_chat(&mut self, id: &str) {
        self.store.delete(id);
        if self.chat.id == id {
            self.new_chat();
        }
        self.reload_list();
    }

    pub fn is_welcome(&self) -> bool {
        self.chat.messages.is_empty()
    }

    // ---- sending -------------------------------------------------------------------------

    pub fn send_clicked(&mut self) {
        if let Some(live) = &self.live {
            live.cancel.store(true, Ordering::Relaxed);
            return;
        }
        let text = self.composer.trim().to_string();
        if !text.is_empty() {
            self.composer.clear();
            self.send_text(&text);
        }
    }

    pub fn send_text(&mut self, text: &str) {
        if self.live.is_some() {
            return;
        }
        let model = self.current_model();
        if model.is_empty() {
            self.toast("No model is available. Check that Ollama is running.");
            return;
        }
        self.chat.messages.push(Message::new("user", text));
        if self.chat.title == NEW_CHAT {
            self.chat.title = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(48).collect();
        }
        self.chat.model = model;
        self.generate();
    }

    pub fn regenerate(&mut self) {
        if self.live.is_some() || !self.chat.messages.last().is_some_and(|m| m.role == "assistant") {
            return;
        }
        self.chat.messages.pop();
        self.generate();
    }

    fn generate(&mut self) {
        self.answer_error = None;
        let mut history: Vec<Value> = self.chat.messages.iter().map(|m| json!({ "role": m.role, "content": m.content })).collect();
        let system = self.config.system_prompt.trim();
        if !system.is_empty() {
            history.insert(0, json!({ "role": "system", "content": system }));
        }
        self.chat.messages.push(Message::new("assistant", ""));
        self.generation += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.live = Some(Live { token: self.generation, started: Instant::now(), think_secs: None, cancel: cancel.clone() });
        let model = self.current_model();
        self.stream(Target::Chat, self.generation, model, history, self.config.temperature, cancel);
    }

    /// Streams an answer on a thread; chunks and the end arrive as [`Msg`]s.
    pub fn stream(&self, target: Target, token: u64, model: String, messages: Vec<Value>, temperature: f64, cancel: Arc<AtomicBool>) {
        let (client, tx, ctx, caps) = (self.client(), self.tx.clone(), self.ctx.clone(), self.caps.clone());
        let (num_ctx, think) = (self.config.num_ctx, self.config.show_thinking);
        std::thread::spawn(move || {
            let known = caps.lock().unwrap().get(&model).cloned();
            let model_caps = known.unwrap_or_else(|| {
                let c = client.capabilities(&model);
                caps.lock().unwrap().insert(model.clone(), c.clone());
                c
            });
            let mut payload = json!({
                "model": model, "messages": messages, "stream": true,
                "options": { "temperature": temperature, "num_ctx": num_ctx },
            });
            if model_caps.iter().any(|c| c == "thinking") {
                payload["think"] = json!(think);
            }
            let mut stats = None;
            let mut pending = (String::new(), String::new());
            let mut last = Instant::now();
            let result = client.chat(&payload, &cancel, |chunk| {
                pending.0.push_str(&chunk.content);
                pending.1.push_str(&chunk.thinking);
                if let Some(rate) = chunk.rate {
                    stats = Some(format!("{model} · {rate:.0} tokens/s"));
                }
                if last.elapsed() > Duration::from_millis(40) || chunk.done {
                    last = Instant::now();
                    let (content, thinking) = std::mem::take(&mut pending);
                    let _ = tx.send(Msg::Chunk { target, token, content, thinking });
                    ctx.request_repaint();
                }
            });
            if !pending.0.is_empty() || !pending.1.is_empty() {
                let _ = tx.send(Msg::Chunk { target, token, content: pending.0, thinking: pending.1 });
            }
            let _ = tx.send(Msg::Done { target, token, stats, error: result.err().map(|e| e.0) });
            ctx.request_repaint();
        });
    }

    fn answer_done(&mut self, token: u64, stats: Option<String>, error: Option<String>) {
        if !self.live.as_ref().is_some_and(|l| l.token == token) {
            return;
        }
        self.live = None;
        let empty = self.chat.messages.last().is_none_or(|m| m.content.is_empty());
        if empty {
            // Keep the history clean: a failed or stopped answer is not part of the conversation.
            self.chat.messages.pop();
            if let Some(e) = error {
                self.toast(e);
            }
        } else if let Some(m) = self.chat.messages.last_mut() {
            m.stats = stats;
            if let Some(e) = error {
                self.answer_error = Some((self.chat.messages.len() - 1, e));
            }
        }
        if self.chat.has_user_message() {
            let _ = self.store.save(&mut self.chat);
            self.reload_list();
        }
        self.focus_composer = true;
    }

    // ---- modes ---------------------------------------------------------------------------

    pub fn set_mode(&mut self, mode: Mode) {
        if mode == Mode::Code && self.code.is_none() {
            let mut ws = CodeWs::new(&self.config);
            ws.ai.models_changed(&self.models, &self.config);
            self.code = Some(ws);
        }
        self.mode = mode;
        let name = if mode == Mode::Code { "code" } else { "chat" };
        if self.config.mode != name {
            self.config.mode = name.into();
            self.save_config();
        }
    }

    /// "Open in Code mode" on a chat code block.
    pub fn open_in_code(&mut self, code: &str, lang: &str) {
        self.set_mode(Mode::Code);
        let ws = self.code.as_mut().unwrap();
        let had_project = ws.project.is_some();
        ws.open_snippet(code, lang);
        if !had_project {
            self.toast("Open a project folder first, so Fleece knows where to save it.");
        }
    }
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = sedge_kit::font_definitions();
    fonts.font_data.insert("public-sans-bold".into(), Arc::new(egui::FontData::from_static(sedge_kit::PUBLIC_SANS_BOLD)));
    let mut bold = vec!["public-sans-bold".to_string()];
    bold.extend(fonts.families[&egui::FontFamily::Proportional].iter().skip(1).cloned());
    fonts.families.insert(egui::FontFamily::Name("bold".into()), bold);
    ctx.set_fonts(fonts);
}

pub fn bold_family() -> egui::FontFamily {
    egui::FontFamily::Name("bold".into())
}

/// Sharp glyphs on every theme: egui's dark visuals thicken text and blur it with subpixel
/// placement, which looks smudged at these sizes.
fn crisp_text(ctx: &egui::Context) {
    let mut style = (*ctx.global_style()).clone();
    let o = &mut style.visuals.text_options;
    o.color_transfer_function = egui::epaint::FontColorTransferFunction::Off;
    o.subpixel_binning = false;
    o.font_hinting = true;
    ctx.set_global_style(style);
}
