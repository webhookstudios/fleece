//! Fleece's state: settings, chats, models, streaming answers, downloads and dialogs.
//! Work that waits on Ollama runs on threads and reports back through [`Msg`].

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use fleece_core::folder::Folder;
use fleece_core::files::{self, Attached};
use fleece_core::hub::{self, Choices, Repo, display_name};
use fleece_core::machine::Machine;
use fleece_core::ollama::ModelDetails;
use fleece_core::store::NEW_CHAT;
use fleece_core::{Chat, ChatStore, ChatSummary, Client, Config, Message, ModelInfo, Paths};
use fleece_core::updater;
use serde_json::{Value, json};

use crate::code::CodeWs;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Chat,
    Code,
    Images,
    Speech,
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
    Version(Option<String>),
    Latest(Result<String, String>),
    /// A line about the running Ollama update.
    Updating(String),
    Updated(Result<(), String>),
    /// What a Hugging Face search found.
    Found { token: u64, result: Result<Vec<Repo>, String> },
    /// The sizes one of those models comes in.
    Sizes { id: String, result: Result<Choices, String> },
    /// The files of the chat's folder an answer was given parts of.
    Sources { token: u64, files: Vec<String> },
    /// A file picked for the chat was read.
    Attached(Result<Attached, String>),
}

/// The parts of the Get models window.
#[derive(Default, Clone, Copy, PartialEq)]
pub enum ModelsTab {
    #[default]
    Recommended,
    Hub,
    Installed,
}

/// Ollama itself: its version, and updating it.
#[derive(Default)]
pub struct OllamaState {
    pub version: Option<String>,
    pub latest: Option<Result<String, String>>,
    pub checking: bool,
    /// What the update is doing, while it runs.
    pub updating: Option<String>,
    pub cancel: Arc<AtomicBool>,
    /// The download that needed the update: it starts again afterwards.
    retry: Option<String>,
}

/// "This model needs a newer Ollama."
pub struct AskUpdate {
    pub model: Option<String>,
    pub text: String,
}

/// The Hugging Face search in Get models.
#[derive(Default)]
pub struct HubSearch {
    pub query: String,
    pub busy: bool,
    pub result: Option<Result<Vec<Repo>, String>>,
    /// Models whose sizes are showing: None while they load.
    pub open: HashMap<String, Option<Result<Choices, String>>>,
    token: u64,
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
    /// The saved instructions being edited, by place in the list.
    pub instructions: Option<usize>,
    pub custom_model: String,
    pub models_tab: ModelsTab,
    pub update_ollama: Option<AskUpdate>,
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
    /// Files and pictures waiting to be sent, and how many are still being read.
    pub attached: Vec<Attached>,
    /// The files of the other chats, by chat and message. In memory only.
    held: HashMap<String, Vec<Vec<Attached>>>,
    pub attaching: usize,
    /// The folder this chat is about, held in memory.
    pub folder: Option<Arc<Folder>>,
    pub pictures: HashMap<u64, egui::TextureHandle>,
    pub focus_composer: bool,
    /// A sent message being changed, and its new words.
    pub editing: Option<(usize, String)>,
    /// A chat being renamed in the sidebar.
    pub renaming: Option<(String, String)>,
    /// The answer being read aloud: its chat and place.
    pub reading: Option<(String, usize)>,

    pub models: Vec<String>,
    pub details: HashMap<String, ModelDetails>,
    pub sizes: HashMap<String, u64>,
    pub models_error: Option<String>,
    pub models_loaded: bool,
    pub caps: Arc<Mutex<HashMap<String, Vec<String>>>>,
    reading_caps: bool,

    pub live: Option<Live>,
    generation: u64,
    /// An error shown under the last answer (index into the chat's messages).
    pub answer_error: Option<(usize, String)>,
    first_prompt: Option<String>,

    pub machine: Machine,
    pub hub: HubSearch,
    pub ollama: OllamaState,
    pub downloads: HashMap<String, Download>,
    pub dialogs: Dialogs,
    pub toast: Option<(String, Instant)>,
    /// The Images tab, made the first time it is opened.
    pub images: Option<Box<images_ui::App>>,
    pub speech: Option<Box<crate::speech::Speech>>,
    pub listen: Option<Box<crate::listen::Listen>>,
    /// Speech shows Write down rather than Read aloud.
    pub writing_down: bool,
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
        fleece_core::restore::sweep(&paths.data.join("restore"));
        // The computer may have been shut down before Fleece could do this itself.
        if !config.keep_chats {
            ChatStore::new(&paths).clear();
        }
        if !config.keep_code {
            config.clear_projects();
        }
        // A look carried over from Fleece 1.x counts as the user's own too.
        let existed = existed || !sedge_kit::shared::Look::of(&config.theme, &config.scheme, &config.accent).is_default();
        let follower = sedge_kit::shared::Follower::new("io.github.webhookstudios.Fleece", "Fleece", &mut config.theme, &mut config.scheme, &mut config.accent, existed);
        if let Some(folder) = &args.code {
            config.last_project = folder.to_string_lossy().into();
            config.mode = "code".into();
        }
        fleece_net::set_offline(config.offline);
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
            attached: vec![],
            held: Default::default(),
            attaching: 0,
            folder: None,
            pictures: HashMap::new(),
            focus_composer: true,
            editing: None,
            renaming: None,
            reading: None,
            models: vec![],
            details: HashMap::new(),
            sizes: HashMap::new(),
            models_error: None,
            models_loaded: false,
            caps: Default::default(),
            reading_caps: false,
            live: None,
            generation: 0,
            answer_error: None,
            first_prompt: args.send,
            machine: Machine::detect(cc.gl.as_deref().and_then(graphics_memory)),
            hub: HubSearch::default(),
            ollama: OllamaState::default(),
            downloads: HashMap::new(),
            dialogs,
            toast: None,
            images: None,
            speech: None,
            listen: None,
            writing_down: false,
            code: None,
            md: Default::default(),
            copied: None,
            look: None,
            allow_close: false,
            config,
            follower,
        };
        app.refresh_models();
        match app.config.mode.as_str() {
            "code" => app.set_mode(Mode::Code),
            "images" => app.set_mode(Mode::Images),
            "speech" => app.set_mode(Mode::Speech),
            _ => {}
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
        if let Some(images) = &mut self.images {
            // The chat model is unloaded when a picture needs the graphics card.
            let local = self.config.host.contains("127.0.0.1") || self.config.host.contains("localhost");
            images.host_model = Some(self.config.model.clone()).filter(|m| local && !m.is_empty() && self.live.is_none());
            images.frame_start(ctx, self.mode == Mode::Images);
        }
        if let Some(speech) = &mut self.speech {
            speech.poll();
            if !speech.reading() {
                self.reading = None;
            }
        }
        self.poll_listen();
        if self.mode == Mode::Chat || self.mode == Mode::Speech {
            let dropped: Vec<_> = ctx.input(|i| i.raw.dropped_files.iter().filter_map(|f| Some(f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty())).collect());
            for path in dropped {
                if self.mode == Mode::Speech {
                    self.write_down(path);
                } else {
                    self.attach(path);
                }
            }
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
        if self.live.is_some() || self.listen.as_ref().is_some_and(|l| l.busy()) || self.speech.as_ref().is_some_and(|s| s.busy()) || self.ollama.updating.is_some() || !self.downloads.is_empty() || self.code.as_ref().is_some_and(|c| c.busy()) {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if let Some((_, until)) = &self.toast {
            ctx.request_repaint_after(until.saturating_duration_since(Instant::now()));
        }
    }

    pub fn on_exit(&mut self) {
        if let Some(images) = &mut self.images {
            images.on_exit();
        }
        if let Some(speech) = &mut self.speech {
            speech.shutdown();
        }
        if let Some(listen) = &mut self.listen {
            listen.shutdown();
        }
        if let Some(code) = &mut self.code {
            code.shutdown();
        }
        self.cancel_for_switch();
        fleece_core::restore::forget();
        if !self.config.keep_chats {
            self.store.clear();
        }
        if !self.config.keep_code {
            self.config.clear_projects();
        }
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
                let error = self.explain(error);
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
                    Some(e) if !cancelled && updater::needed(&e).is_some() && self.ollama_is_here() => {
                        self.dialogs.update_ollama = Some(AskUpdate { model: Some(name.clone()), text: fleece_core::ollama::plain_pull_error(&e) });
                    }
                    Some(e) if !cancelled => {
                        self.toast(fleece_core::ollama::plain_pull_error(&e));
                        // Longer than usual: it says what to do.
                        self.toast.as_mut().unwrap().1 = Instant::now() + Duration::from_secs(9);
                    }
                    None if !cancelled => {
                        self.toast(format!("{} is ready", display_name(&name)));
                        if self.config.model.is_empty() {
                            self.config.model = name.clone();
                            self.save_config();
                        }
                    }
                    _ => {}
                }
                self.refresh_models();
            }
            Msg::Found { token, result } => {
                if token == self.hub.token {
                    self.hub.busy = false;
                    self.hub.result = Some(result);
                }
            }
            Msg::Sizes { id, result } => {
                if let Some(slot) = self.hub.open.get_mut(&id) {
                    *slot = Some(result);
                }
            }
            Msg::Sources { token, files } => {
                if self.live.as_ref().is_some_and(|l| l.token == token)
                    && let Some(m) = self.chat.messages.last_mut()
                {
                    m.sources = files;
                }
            }
            Msg::Attached(result) => {
                self.attaching = self.attaching.saturating_sub(1);
                match result {
                    Ok(f) => {
                        let letters: usize = self.attached.iter().chain([&f]).map(|f| f.text.len()).sum();
                        if letters > files::MOST_TEXT * 5 / 4 {
                            self.toast(format!("{} is too much together with the other files. Ask about them one at a time.", f.name));
                            return;
                        }
                        if f.cut {
                            self.toast(format!("{} is long, so only its first part is read.", f.name));
                        }
                        if f.is_picture() {
                            self.read_capabilities();
                        }
                        self.attached.push(f);
                        self.focus_composer = true;
                    }
                    Err(e) => self.toast(e),
                }
            }
            Msg::Version(v) => self.ollama.version = v,
            Msg::Latest(r) => {
                self.ollama.checking = false;
                self.ollama.latest = Some(r);
            }
            Msg::Updating(s) => {
                if let Some(u) = &mut self.ollama.updating {
                    *u = s;
                }
            }
            Msg::Updated(result) => {
                self.ollama.updating = None;
                let retry = self.ollama.retry.take();
                match result {
                    Ok(()) => {
                        self.toast("Ollama is up to date");
                        if let Some(name) = retry {
                            self.download(&name);
                        }
                    }
                    Err(e) => {
                        self.toast(e);
                        self.toast.as_mut().unwrap().1 = Instant::now() + Duration::from_secs(9);
                    }
                }
                self.caps.lock().unwrap().clear();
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
            let _ = tx.send(Msg::Version(client.version().ok().filter(|v| !v.is_empty())));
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
        self.reading_caps = false; // there may be new ones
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

    /// Asks Ollama what each installed model can do, once.
    pub fn read_capabilities(&mut self) {
        if self.reading_caps {
            return;
        }
        self.reading_caps = true;
        let (client, caps, ctx, models) = (self.client(), self.caps.clone(), self.ctx.clone(), self.models.clone());
        std::thread::spawn(move || {
            for m in models {
                if !caps.lock().unwrap().contains_key(&m) {
                    let c = client.capabilities(&m);
                    // Empty means Ollama didn't answer.
                    if !c.is_empty() {
                        caps.lock().unwrap().insert(m, c);
                    }
                    ctx.request_repaint();
                }
            }
        });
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
        if self.ollama.updating.is_some() {
            self.toast("Ollama is updating. Try again when it's done.");
            return;
        }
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

    /// Is Ollama on this computer? Only then do the "runs well" labels mean anything.
    pub fn ollama_is_here(&self) -> bool {
        let host = self.client().host;
        let host = host.split("://").nth(1).unwrap_or("");
        ["127.", "localhost", "[::1]", "0.0.0.0"].iter().any(|h| host.starts_with(h))
    }

    /// Looks up the newest Ollama. Only when asked: Fleece doesn't go online by itself.
    pub fn check_ollama(&mut self) {
        self.ollama.checking = true;
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Latest(updater::latest()));
            ctx.request_repaint();
        });
    }

    /// Why Ollama can't be updated this moment, if it can't.
    pub fn update_blocked(&self) -> Option<&'static str> {
        if !self.downloads.is_empty() {
            return Some("Wait for the model downloads to finish first.");
        }
        let answering = self.live.is_some() || self.code.as_ref().is_some_and(|c| c.ai.streaming());
        answering.then_some("Wait for the answer to finish first.")
    }

    /// Updates Ollama, then starts the download that needed it.
    pub fn update_ollama(&mut self, retry: Option<String>) {
        if self.ollama.updating.is_some() {
            return;
        }
        if updater::way() == updater::Way::Page {
            let _ = open::that_detached(updater::PAGE);
            return;
        }
        if let Some(why) = self.update_blocked() {
            self.toast(why);
            return;
        }
        self.ollama.updating = Some("Starting…".into());
        self.ollama.retry = retry;
        self.ollama.cancel = Default::default();
        let before = self.ollama.version.clone().unwrap_or_default();
        let (client, cancel, tx, ctx) = (self.client(), self.ollama.cancel.clone(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let say = |s: &str| {
                let _ = tx.send(Msg::Updating(s.to_string()));
                ctx.request_repaint();
            };
            let mut result = updater::update(&cancel, say);
            if result.is_ok() {
                // On Windows and Mac the person still clicks through the installer.
                let by_hand = updater::way() == updater::Way::Installer;
                say(if by_hand { "Finish the steps in Ollama's installer…" } else { "Starting Ollama…" });
                let until = Instant::now() + Duration::from_secs(if by_hand { 900 } else { 60 });
                loop {
                    // The script may install the version that was already there: running is enough.
                    match client.version() {
                        Ok(v) if !v.is_empty() && (!by_hand || updater::older(&before, &v)) => break,
                        _ if cancel.load(Ordering::Relaxed) => {
                            result = Err("Fleece stopped waiting for the update.".into());
                            break;
                        }
                        _ if Instant::now() > until => {
                            result = Err("Ollama hasn't started again yet. Start it, then try the model again.".into());
                            break;
                        }
                        _ => std::thread::sleep(Duration::from_secs(1)),
                    }
                }
            }
            let _ = tx.send(Msg::Updated(result));
            ctx.request_repaint();
        });
    }

    pub fn hub_search(&mut self) {
        let query = self.hub.query.trim().to_string();
        if query.is_empty() {
            return;
        }
        self.hub.token += 1;
        self.hub.busy = true;
        self.hub.open.clear();
        let (token, tx, ctx) = (self.hub.token, self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Found { token, result: hub::search(&query) });
            ctx.request_repaint();
        });
    }

    /// Shows or hides the sizes of a model that was found.
    pub fn hub_toggle(&mut self, id: &str) {
        if self.hub.open.remove(id).is_some() {
            return;
        }
        self.hub.open.insert(id.to_string(), None);
        let (id, tx, ctx) = (id.to_string(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let result = hub::choices(&id);
            let _ = tx.send(Msg::Sizes { id, result });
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
        self.hold_files();
        self.chat = Chat::new(&self.current_model());
        self.set_folder(None);
        self.editing = None;
        self.pictures.clear();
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
        self.hold_files();
        let folder = chat.folder.clone();
        self.chat = chat;
        self.set_folder(Some(folder).filter(|f| !f.is_empty()).map(Into::into));
        self.editing = None;
        for (m, files) in self.chat.messages.iter_mut().zip(self.held.remove(id).unwrap_or_default()) {
            if !files.is_empty() {
                m.files = files;
            }
        }
        self.pictures.clear();
        self.answer_error = None;
        self.focus_composer = true;
    }

    pub fn delete_chat(&mut self, id: &str) {
        self.store.delete(id);
        if self.chat.id == id {
            self.new_chat();
        }
        self.held.remove(id);
        self.reload_list();
    }

    /// Pictures are never saved, so those of the chat being left wait in memory until Fleece closes.
    fn hold_files(&mut self) {
        if self.chat.messages.iter().any(|m| !m.files.is_empty()) {
            self.held.insert(self.chat.id.clone(), self.chat.messages.iter().map(|m| m.files.clone()).collect());
        }
    }

    /// Changes a chat's name or marks, on disk and on screen.
    pub fn change_chat(&mut self, id: &str, change: impl Fn(&mut Chat)) {
        if self.chat.id == id {
            change(&mut self.chat);
        }
        self.store.change(id, change);
        self.reload_list();
    }

    /// Saves a chat as a document, where the person says.
    pub fn save_chat_as(&mut self, id: &str, word: bool) {
        let chat = if self.chat.id == id { Some(self.chat.clone()) } else { self.store.load(id) };
        let Some(chat) = chat else { return };
        if let Some(said) = crate::save_chat::ask(&chat, word) {
            self.toast(said.unwrap_or_else(|e| e));
        }
    }

    /// Reads an answer aloud, or stops.
    pub fn read_aloud(&mut self, message: usize) {
        let this = Some((self.chat.id.clone(), message));
        if self.reading.take() == this {
            if let Some(s) = &mut self.speech {
                s.stop_reading();
            }
            return;
        }
        let Some(m) = self.chat.messages.get(message) else { return };
        let text = crate::markdown::spoken(&self.md.get(&m.content));
        if text.trim().is_empty() {
            self.toast("There are no words to read in this answer, only code.");
            return;
        }
        let (ctx, data) = (self.ctx.clone(), self.paths.data.clone());
        let speech = self.speech.get_or_insert_with(|| Box::new(crate::speech::Speech::new(ctx, data)));
        if speech.read_aloud(text, &self.config.speech_voice, self.config.speech_speed) {
            self.reading = this;
        } else {
            self.set_mode(Mode::Speech);
            self.toast("Reading aloud needs the voices. Download them here first.");
        }
    }

    pub fn is_welcome(&self) -> bool {
        self.chat.messages.is_empty()
    }

    // ---- offline ---------------------------------------------------------------------------

    /// Offline mode: no connections to the internet, and any download under way stops.
    pub fn set_offline(&mut self, on: bool) {
        if on && self.ollama.updating.is_some() {
            self.toast("Ollama is updating. Turn Offline mode on when it's done.");
            return;
        }
        fleece_net::set_offline(on);
        self.config.offline = on;
        self.save_config();
        if on {
            for d in self.downloads.values() {
                d.cancel.store(true, Ordering::Relaxed);
            }
        }
        self.toast(if on { "Offline mode is on. Fleece makes no internet connections." } else { "Offline mode is off. Fleece goes online only for downloads and lookups you ask for." });
    }

    // ---- files and pictures ----------------------------------------------------------------

    /// Reads a file to send with the next message, on a thread: a long PDF takes a moment.
    pub fn attach(&mut self, path: std::path::PathBuf) {
        if path.is_dir() {
            self.set_folder(Some(path));
            return;
        }
        let kind = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        if speech_core::sound::KINDS.contains(&kind.as_str()) {
            self.write_down(path);
            self.toast("Fleece writes recordings down here. Then choose Ask about it.");
            return;
        }
        if self.attached.len() + self.attaching >= 8 {
            self.toast("Up to 8 files fit in one message.");
            return;
        }
        self.attaching += 1;
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Attached(files::read(&path)));
            ctx.request_repaint();
        });
    }

    /// Points this chat at a folder of documents, or at none, and starts reading it.
    pub fn set_folder(&mut self, path: Option<std::path::PathBuf>) {
        if let Some(old) = self.folder.take() {
            old.stop.store(true, Ordering::Relaxed);
        }
        self.chat.folder = path.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
        let Some(path) = path else { return };
        let folder = Folder::new(path);
        self.folder = Some(folder.clone());
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            if let Err(why) = folder.refresh(&AtomicBool::new(false)) {
                let _ = tx.send(Msg::Attached(Err(why)));
            }
            ctx.request_repaint();
        });
    }

    /// Opens a file an answer came from, or the folder it is in if opening could run it.
    pub fn open_source(&mut self, name: &str) {
        let path = std::path::Path::new(&self.chat.folder).join(name);
        let kind = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        let safe = ["pdf", "docx", "txt", "md", "csv", "log"].contains(&kind.as_str());
        let to = if safe { Some(path.as_path()) } else { path.parent() };
        if !path.exists() {
            self.toast(format!("{name} isn't there any more."));
        } else if let Some(to) = to {
            let _ = open::that_detached(to);
        }
    }

    /// Can this model see pictures? None while that isn't known.
    pub fn sees(&self, model: &str) -> Option<bool> {
        self.caps.lock().unwrap().get(model).filter(|c| !c.is_empty()).map(|c| c.iter().any(|c| c == "vision"))
    }

    // ---- sending -------------------------------------------------------------------------

    pub fn send_clicked(&mut self) {
        if let Some(live) = &self.live {
            live.cancel.store(true, Ordering::Relaxed);
            return;
        }
        let mut text = self.composer.trim().to_string();
        if self.attaching > 0 {
            self.toast("Still reading the file. Try again in a moment.");
            return;
        }
        let pictures = self.attached.iter().any(|f| f.is_picture());
        if pictures && self.sees(&self.current_model()) == Some(false) {
            return; // the message box says why, and what to do
        }
        if text.is_empty() && !self.attached.is_empty() {
            text = if self.attached.iter().all(|f| f.is_picture()) { "What is in this picture?" } else { "What does this say, in short?" }.into();
        }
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
        self.chat.messages.push(Message { files: std::mem::take(&mut self.attached), ..Message::new("user", text) });
        if self.chat.title == NEW_CHAT {
            self.chat.title = title_from(text);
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

    /// Sends a changed message again. What came after it goes.
    pub fn send_edited(&mut self) {
        let Some((at, text)) = self.editing.take() else { return };
        if self.live.is_some() || text.trim().is_empty() || self.current_model().is_empty() {
            self.editing = Some((at, text));
            return;
        }
        let Some(m) = self.chat.messages.get_mut(at) else { return };
        m.content = text.trim().into();
        self.chat.messages.truncate(at + 1);
        self.chat.model = self.current_model();
        self.generate();
    }

    /// What is sent first: the instructions for every chat, and the ones picked for this one.
    fn system_prompt(&self) -> String {
        let picked = self.config.instructions.iter().find(|i| i.id == self.chat.instructions);
        [self.config.system_prompt.trim(), picked.map_or("", |i| i.text.trim())].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n")
    }

    fn generate(&mut self) {
        self.answer_error = None;
        let mut history: Vec<Value> = self
            .chat
            .messages
            .iter()
            .map(|m| {
                let mut v = json!({ "role": m.role, "content": files::with_files(&m.content, &m.files) });
                let pictures: Vec<&str> = m.files.iter().filter(|f| f.is_picture()).map(|f| f.picture.as_str()).collect();
                if !pictures.is_empty() {
                    v["images"] = json!(pictures);
                }
                v
            })
            .collect();
        let system = self.system_prompt();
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
    pub fn stream(&self, target: Target, token: u64, model: String, mut messages: Vec<Value>, temperature: f64, cancel: Arc<AtomicBool>) {
        let (client, tx, ctx, caps) = (self.client(), self.tx.clone(), self.ctx.clone(), self.caps.clone());
        let folder = self.folder.clone().filter(|_| target == Target::Chat);
        let asked: Vec<String> = self.chat.messages.iter().rev().filter(|m| m.role == "user").take(2).map(|m| m.content.clone()).collect();
        let think = self.config.show_thinking;
        // Files need more room than Settings gives; without them, what Settings says goes.
        let mut num_ctx = self.config.num_ctx;
        if target == Target::Chat && (folder.is_some() || self.chat.messages.iter().any(|m| !m.files.is_empty())) {
            let letters = messages.iter().map(|m| m["content"].as_str().unwrap_or("").len()).sum::<usize>() + if folder.is_some() { fleece_core::folder::SENT + 3000 } else { 0 };
            let pictures = messages.iter().map(|m| m["images"].as_array().map_or(0, Vec::len)).sum();
            num_ctx = files::room(letters, pictures, num_ctx);
        }
        std::thread::spawn(move || {
            if let Some(folder) = folder {
                // Files changed since the last question are read again first.
                let read = folder.refresh(&cancel);
                if !matches!(read, Ok(true)) {
                    let _ = tx.send(Msg::Done { target, token, stats: None, error: read.err() });
                    ctx.request_repaint();
                    return;
                }
                let question = asked.first().map_or("", String::as_str);
                if let Some(found) = folder.find(question, asked.get(1).map_or("", String::as_str), &cancel).filter(|f| !f.files.is_empty())
                    && let Some(m) = messages.last_mut()
                {
                    m["content"] = json!(found.text + m["content"].as_str().unwrap_or(""));
                    let _ = tx.send(Msg::Sources { token, files: found.files });
                }
            }
            let known = caps.lock().unwrap().get(&model).cloned();
            let model_caps = known.unwrap_or_else(|| {
                let c = client.capabilities(&model);
                caps.lock().unwrap().insert(model.clone(), c.clone());
                c
            });
            // The chat may have moved to a model that can't see.
            if !model_caps.is_empty() && !model_caps.iter().any(|c| c == "vision") {
                for m in &mut messages {
                    if m.as_object_mut().is_some_and(|m| m.remove("images").is_some()) {
                        m["content"] = json!(format!("{}\n\n(A picture was sent with this message, but you can't see pictures.)", m["content"].as_str().unwrap_or("")));
                    }
                }
            }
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

    /// A model that is newer than this Ollama: offer the update. Gives back the error to show.
    fn explain(&mut self, error: Option<String>) -> Option<String> {
        let e = error?;
        if !fleece_core::ollama::too_new(&e) {
            return Some(e);
        }
        let have = self.ollama.version.clone().unwrap_or_default();
        let newest = matches!(&self.ollama.latest, Some(Ok(l)) if !updater::older(&have, l));
        if newest {
            return Some("Ollama can't run this model yet, even in its newest version. Try another model.".into());
        }
        let text = format!("This model is probably newer than your Ollama ({have}), which couldn't start it.");
        if self.ollama_is_here() {
            self.dialogs.update_ollama = Some(AskUpdate { model: None, text: text.clone() });
        }
        Some(text)
    }

    fn answer_done(&mut self, token: u64, stats: Option<String>, error: Option<String>) {
        if !self.live.as_ref().is_some_and(|l| l.token == token) {
            return;
        }
        self.live = None;
        let error = self.explain(error);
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
        if mode == Mode::Images && self.images.is_none() {
            self.images = Some(Box::new(images_ui::App::new(self.ctx.clone())));
        }
        if mode == Mode::Speech && self.speech.is_none() {
            self.speech = Some(Box::new(crate::speech::Speech::new(self.ctx.clone(), self.paths.data.clone())));
        }
        if mode != Mode::Chat && let Some(l) = &mut self.listen {
            l.leave_chat();
        }
        self.mode = mode;
        let name = match mode {
            Mode::Chat => "chat",
            Mode::Code => "code",
            Mode::Images => "images",
            Mode::Speech => "speech",
        };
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
    // Answers can hold any character. The code font knows arrows, math and more alphabets, so it
    // stands in for what the text fonts lack.
    let code = fonts.families[&egui::FontFamily::Monospace].first().cloned();
    for family in [egui::FontFamily::Proportional, sedge_kit::display_family()] {
        let list = fonts.families.get_mut(&family).unwrap();
        list.extend(code.clone().filter(|c| !list.contains(c)));
    }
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

/// The graphics card's memory, when its OpenGL driver says (NVIDIA everywhere, all on Linux).
fn graphics_memory(gl: &eframe::glow::Context) -> Option<u64> {
    use eframe::glow::HasContext;
    const DEDICATED_KB: u32 = 0x9047;
    if !gl.supported_extensions().contains("GL_NVX_gpu_memory_info") {
        return None;
    }
    let kb = unsafe { gl.get_parameter_i32(DEDICATED_KB) };
    (kb > 0).then_some(kb as u64 * 1024)
}

/// A chat's title from its first message: up to 48 letters, ending on a whole word.
fn title_from(text: &str) -> String {
    let mut out = String::new();
    for word in text.split_whitespace() {
        if out.chars().count() + word.chars().count() >= 48 {
            if out.is_empty() {
                out = word.chars().take(47).collect();
            }
            return out.trim_end_matches([',', ';', ':', '-']).to_string() + "…";
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::title_from;

    #[test]
    fn titles_end_on_a_whole_word() {
        assert_eq!(title_from("  What makes\nbread rise? "), "What makes bread rise?");
        assert_eq!(title_from("What is the reset code and how often is it serviced?"), "What is the reset code and how often is it…");
        assert_eq!(title_from(&"x".repeat(90)).chars().count(), 48);
    }
}
