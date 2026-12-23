//! Code mode's state: the project folder, open files, Run and its output, the live preview,
//! and the assistant with its suggested changes.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use fleece_core::assistant as rules;
use fleece_core::edits::{self, Segment};
use fleece_core::preview::PreviewServer;
use fleece_core::runner::{self, Action, Job, Kind};
use fleece_core::{Config, short};
use serde_json::{Value, json};

use crate::app::{FleeceApp, Mode, Target};

const MAX_BYTES: u64 = 8 * 1024 * 1024;

// ---- one open file -----------------------------------------------------------------------------

pub struct Tab {
    pub id: egui::Id,
    pub path: Option<PathBuf>,
    pub text: String,
    pub modified: bool,
    /// Bumped on every change, so cards and the minimap know to look again.
    pub version: u64,
    /// A highlighter key (file extension or language name).
    pub lang: String,
    /// Line and column of the cursor (1-based).
    pub cursor: (usize, usize),
    /// The selected text with its first and last line, when something is selected.
    pub selection: Option<(String, usize, usize)>,
    /// Char range of the selection (or the cursor), for find and replace.
    pub sel_chars: (usize, usize),
    pub scroll_to_line: Option<usize>,
    pub flash: Option<(usize, usize, Instant)>,
    pub set_cursor: Option<(usize, usize)>,
    pub scroll_y: f32,
    pub view_h: f32,
}

impl Tab {
    fn new(path: Option<PathBuf>, text: String, lang: String) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self {
            id: egui::Id::unique(("tab", NEXT.fetch_add(1, Ordering::Relaxed))),
            path,
            text,
            modified: false,
            version: 0,
            lang,
            cursor: (1, 1),
            selection: None,
            sel_chars: (0, 0),
            scroll_to_line: None,
            flash: None,
            set_cursor: None,
            scroll_y: 0.0,
            view_h: 400.0,
        }
    }

    pub fn open(path: &Path) -> Result<Self, String> {
        let meta = std::fs::metadata(path).map_err(|e| format!("Could not open it: {e}"))?;
        if meta.len() > MAX_BYTES {
            return Err("This file is too large to open (over 8 MB).".into());
        }
        let data = std::fs::read(path).map_err(|e| format!("Could not open it: {e}"))?;
        if data[..data.len().min(8192)].contains(&0) {
            return Err("This looks like a binary file, so it can't be edited here.".into());
        }
        let text = match String::from_utf8(data) {
            Ok(t) => t,
            Err(e) => e.into_bytes().iter().map(|&b| b as char).collect(),
        };
        Ok(Self::new(Some(path.to_path_buf()), text.replace("\r\n", "\n"), lang_for(path)))
    }

    pub fn title(&self) -> String {
        self.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Untitled".into())
    }

    pub fn language_name(&self) -> &'static str {
        language_name(&self.lang)
    }

    pub fn save(&mut self, path: Option<PathBuf>) -> std::io::Result<()> {
        if let Some(p) = path {
            self.lang = lang_for(&p);
            self.path = Some(p);
        }
        let path = self.path.clone().ok_or_else(|| std::io::Error::other("no path"))?;
        let tmp = path.with_file_name(format!(".{}.fleece-tmp", path.file_name().unwrap_or_default().to_string_lossy()));
        std::fs::write(&tmp, &self.text)?;
        if let Ok(meta) = std::fs::metadata(&path) {
            let _ = std::fs::set_permissions(&tmp, meta.permissions());
        }
        std::fs::rename(&tmp, &path)?;
        self.modified = false;
        Ok(())
    }

    /// Replaces the whole text as one step that Ctrl+Z undoes, then highlights `new` (byte range).
    pub fn replace_all_text(&mut self, ctx: &egui::Context, text: String, new: std::ops::Range<usize>) {
        use egui::text::{CCursor, CCursorRange};
        let mut state = egui::text_edit::TextEditState::load(ctx, self.id).unwrap_or_default();
        let mut undoer = state.undoer();
        let at = CCursorRange::one(CCursor::new(self.text[..].chars().count().min(self.sel_chars.0)));
        undoer.add_undo(&(at, self.text.clone()));
        state.set_undoer(undoer);
        state.store(ctx, self.id);
        let start = text[..new.start].chars().count();
        let end = start + text[new.clone()].chars().count();
        let line = text[..new.start].matches('\n').count() + 1;
        self.text = text;
        self.modified = true;
        self.version += 1;
        self.flash = Some((start, end, Instant::now()));
        self.set_cursor = Some((start, start));
        self.scroll_to_line = Some(line);
    }

    pub fn goto_line(&mut self, line: usize) {
        let line = line.max(1);
        let start: usize = self.text.split('\n').take(line - 1).map(|l| l.chars().count() + 1).sum();
        self.set_cursor = Some((start, start));
        self.scroll_to_line = Some(line);
    }
}

pub fn lang_for(path: &Path) -> String {
    let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    if name == "makefile" {
        return "makefile".into();
    }
    if name == "dockerfile" {
        return "sh".into();
    }
    path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

pub fn folder_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "this folder".into())
}

pub fn language_name(key: &str) -> &'static str {
    match crate::markdown::syntax_key(key).as_str() {
        "py" => "Python",
        "js" => "JavaScript",
        "ts" => "TypeScript",
        "rs" => "Rust",
        "sh" => "Shell",
        "c" => "C",
        "cpp" => "C++",
        "cs" => "C#",
        "java" => "Java",
        "go" => "Go",
        "rb" => "Ruby",
        "php" => "PHP",
        "html" => "HTML",
        "css" => "CSS",
        "json" => "JSON",
        "yaml" => "YAML",
        "ini" => "Settings file",
        "sql" => "SQL",
        "md" => "Markdown",
        "lua" => "Lua",
        "makefile" => "Makefile",
        "diff" => "Diff",
        _ => "Plain text",
    }
}

// ---- the assistant ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CardState {
    Waiting,
    Applied,
    Rejected,
}

pub struct Card {
    pub search: String,
    pub replace: String,
    pub label: String,
    pub state: CardState,
    /// Why it can't be applied right now.
    pub problem: Option<String>,
    checked: Option<(Option<PathBuf>, u64)>,
}

pub struct Reply {
    pub path: Option<PathBuf>,
    pub content: String,
    pub thinking: String,
    targets: Vec<(String, String)>,
    pub done: bool,
    pub stats: Option<String>,
    pub error: Option<String>,
    /// Once finished: the text and changes in order (a change is an index into `cards`).
    pub parts: Vec<Part>,
    pub cards: Vec<Card>,
}

pub enum Part {
    Text(String),
    Card(usize),
}

pub enum Item {
    User { text: String, note: Option<String> },
    Reply(Reply),
}

pub struct Assistant {
    pub items: Vec<Item>,
    history: Vec<Value>,
    pub generation: u64,
    pub cancel: Option<Arc<AtomicBool>>,
    pub include_file: bool,
    pub input: String,
    pub focus: bool,
    pub models: Vec<String>,
    pub model: String,
}

impl Assistant {
    fn new() -> Self {
        Self { items: vec![], history: vec![], generation: 0, cancel: None, include_file: true, input: String::new(), focus: false, models: vec![], model: String::new() }
    }

    pub fn streaming(&self) -> bool {
        self.cancel.is_some()
    }

    pub fn models_changed(&mut self, models: &[String], config: &Config) {
        self.models = models.to_vec();
        if !self.models.contains(&self.model) {
            self.model = [&config.code_model, &config.model].into_iter().find(|m| models.contains(m)).cloned().or_else(|| models.first().cloned()).unwrap_or_default();
        }
    }

    pub fn reset(&mut self) {
        self.stop(false);
        self.items.clear();
        self.history.clear();
    }

    pub fn stop(&mut self, keep: bool) {
        if let Some(c) = &self.cancel {
            c.store(true, Ordering::Relaxed);
        }
        if !keep {
            self.generation += 1;
            self.cancel = None;
        }
    }

    pub fn chunk(&mut self, token: u64, content: &str, thinking: &str) {
        if token != self.generation {
            return;
        }
        if let Some(Item::Reply(r)) = self.items.last_mut() {
            r.content.push_str(content);
            r.thinking.push_str(thinking);
        }
    }

    pub fn done(&mut self, token: u64, stats: Option<String>, error: Option<String>) {
        if token != self.generation {
            return;
        }
        self.cancel = None;
        if let Some(Item::Reply(r)) = self.items.last_mut() {
            r.done = true;
            r.stats = stats;
            r.error = error;
            let segs = rules::rewrite_fallback(&r.content, edits::split(&r.content, true), &r.targets);
            for s in segs {
                match s {
                    Segment::Text(t) => r.parts.push(Part::Text(t)),
                    Segment::Change { search, replace, label } => {
                        r.cards.push(Card { search, replace, label: label.unwrap_or_else(|| "Suggested change".into()), state: CardState::Waiting, problem: None, checked: None });
                        r.parts.push(Part::Card(r.cards.len() - 1));
                    }
                    Segment::Pending => {}
                }
            }
            if !r.content.is_empty() {
                self.history.push(json!({ "role": "assistant", "content": r.content }));
            }
        }
    }
}

// ---- dialogs and confirmations -------------------------------------------------------------------

/// What happens after unsaved files are dealt with.
#[derive(Clone, Debug, PartialEq)]
pub enum After {
    CloseTab(usize),
    OpenProject(PathBuf),
    CloseProject,
    Quit,
}

pub enum Confirm {
    Unsaved(After),
}

pub struct RunSettings {
    pub command: String,
    pub cwd: String,
}

pub struct QuickOpen {
    pub query: String,
    pub files: Vec<String>,
    pub selected: usize,
}

/// New file, new folder or rename, from the file tree.
pub struct NameAsk {
    pub kind: NameKind,
    pub name: String,
}

#[derive(Clone, PartialEq, Debug)]
pub enum NameKind {
    NewFile(PathBuf),
    NewFolder(PathBuf),
    Rename(PathBuf),
}

pub struct Output {
    pub job: Option<Job>,
    pub text: Arc<Mutex<String>>,
    pub status: String,
    pub input: String,
    pub exit: Option<i32>,
}

#[derive(Default)]
pub struct Tree {
    pub expanded: HashSet<PathBuf>,
    cache: HashMap<PathBuf, (Instant, Vec<(PathBuf, bool)>)>,
}

impl Tree {
    /// A folder's entries (folders first), re-read every two seconds.
    pub fn list(&mut self, dir: &Path) -> Vec<(PathBuf, bool)> {
        if let Some((t, v)) = self.cache.get(dir) {
            if t.elapsed() < Duration::from_secs(2) {
                return v.clone();
            }
        }
        let mut v: Vec<(PathBuf, bool)> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| !fleece_core::HIDDEN.contains(&e.file_name().to_string_lossy().as_ref()))
            .map(|e| (e.path(), e.file_type().map(|t| t.is_dir()).unwrap_or(false)))
            .collect();
        v.sort_by_key(|(p, d)| (!d, p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default()));
        self.cache.insert(dir.to_path_buf(), (Instant::now(), v.clone()));
        v
    }

    pub fn refresh(&mut self) {
        self.cache.clear();
    }
}

#[derive(Default)]
pub struct Find {
    pub open: bool,
    pub replace_mode: bool,
    pub query: String,
    pub replacement: String,
    pub case: bool,
    pub focus: bool,
    pub message: String,
}

pub struct CodeWs {
    pub project: Option<PathBuf>,
    pub tabs: Vec<Tab>,
    pub current: usize,
    pub show_tree: bool,
    pub show_ai: bool,
    pub show_output: bool,
    pub tree: Tree,
    pub find: Find,
    pub output: Output,
    pub server: Option<PreviewServer>,
    pub preview_url: Option<String>,
    pub ai: Assistant,
    pub agent: crate::agent::Agent,
    pub confirm: Option<Confirm>,
    pub run_settings: Option<RunSettings>,
    pub quick_open: Option<QuickOpen>,
    pub name_ask: Option<NameAsk>,
    pub trash_ask: Option<PathBuf>,
    pub recent: Vec<String>,
    pub toasts: Vec<String>,
    pub goto: Option<String>,
}

impl CodeWs {
    pub fn new(config: &Config) -> Self {
        let mut ws = Self {
            project: None,
            tabs: vec![],
            current: 0,
            show_tree: true,
            show_ai: true,
            show_output: false,
            tree: Tree::default(),
            find: Find::default(),
            output: Output { job: None, text: Default::default(), status: String::new(), input: String::new(), exit: None },
            server: None,
            preview_url: None,
            ai: Assistant::new(),
            agent: crate::agent::Agent::new(config.agent_on),
            confirm: None,
            run_settings: None,
            quick_open: None,
            name_ask: None,
            trash_ask: None,
            recent: config.recent_projects.iter().filter(|p| Path::new(p).is_dir()).cloned().collect(),
            toasts: vec![],
            goto: None,
        };
        let last = Path::new(&config.last_project);
        if !config.last_project.is_empty() && last.is_dir() {
            ws.project = Some(last.to_path_buf());
        }
        ws
    }

    pub fn toast(&mut self, t: impl Into<String>) {
        self.toasts.push(t.into());
    }

    pub fn busy(&self) -> bool {
        self.ai.streaming() || self.agent.working() || self.output.job.is_some() || self.tabs.iter().any(|t| t.flash.is_some())
    }

    pub fn poll(&mut self) {
        self.poll_agent();
        if let Some(job) = &mut self.output.job {
            if let Some(code) = job.poll() {
                self.output.exit = Some(code);
                self.output.job = None;
                // Let the last output arrive first.
                std::thread::sleep(Duration::from_millis(30));
                let note = if code == 0 { "\n[Finished]\n".to_string() } else { format!("\n[Stopped with exit code {code}]\n") };
                self.output.text.lock().unwrap().push_str(&note);
            }
        }
    }

    pub fn shutdown(&mut self) {
        if let Some(job) = &mut self.output.job {
            job.stop();
        }
        self.output.job = None;
        self.server = None;
        self.ai.stop(false);
        self.agent.shutdown();
    }

    pub fn tab(&self) -> Option<&Tab> {
        self.tabs.get(self.current)
    }

    pub fn tab_mut(&mut self) -> Option<&mut Tab> {
        self.tabs.get_mut(self.current)
    }

    pub fn find_tab(&self, path: Option<&Path>) -> Option<usize> {
        match path {
            None => self.tab().filter(|t| t.path.is_none()).map(|_| self.current),
            Some(p) => self.tabs.iter().position(|t| t.path.as_deref() == Some(p)),
        }
    }

    pub fn unsaved_count(&self) -> usize {
        self.tabs.iter().filter(|t| t.modified).count()
    }

    pub fn open_file(&mut self, path: &Path) -> Option<usize> {
        if let Some(i) = self.find_tab(Some(path)) {
            self.current = i;
            return Some(i);
        }
        match Tab::open(path) {
            Ok(tab) => {
                self.tabs.push(tab);
                self.current = self.tabs.len() - 1;
                Some(self.current)
            }
            Err(e) => {
                self.toast(e);
                None
            }
        }
    }

    pub fn open_snippet(&mut self, code: &str, lang: &str) {
        let mut tab = Tab::new(None, code.to_string(), crate::markdown::syntax_key(lang));
        tab.modified = true;
        self.tabs.push(tab);
        self.current = self.tabs.len() - 1;
    }

    pub fn new_file(&mut self) {
        if self.project.is_none() {
            self.choose_project();
            return;
        }
        self.tabs.push(Tab::new(None, String::new(), String::new()));
        self.current = self.tabs.len() - 1;
    }

    // ---- projects ----------------------------------------------------------------------------

    pub fn choose_project(&mut self) {
        let mut d = rfd::FileDialog::new().set_title("Open a project folder");
        if let Some(parent) = self.project.as_ref().and_then(|p| p.parent()) {
            d = d.set_directory(parent);
        }
        if let Some(folder) = d.pick_folder() {
            self.ask_open_project(folder);
        }
    }

    pub fn ask_open_project(&mut self, path: PathBuf) {
        if Some(&path) == self.project.as_ref() {
            return;
        }
        self.with_saved(After::OpenProject(path));
    }

    /// Runs `after` now, or once the unsaved files are saved or let go.
    pub fn with_saved(&mut self, after: After) {
        let dirty = match &after {
            After::CloseTab(i) => self.tabs.get(*i).is_some_and(|t| t.modified),
            _ => self.unsaved_count() > 0,
        };
        if dirty {
            self.confirm = Some(Confirm::Unsaved(after));
        } else {
            self.finish(after);
        }
    }

    /// What happens once unsaved work is dealt with.
    pub fn finish(&mut self, after: After) -> Option<After> {
        match after {
            After::CloseTab(i) => {
                if i < self.tabs.len() {
                    self.tabs.remove(i);
                    if self.current >= i && self.current > 0 {
                        self.current -= 1;
                    }
                }
                None
            }
            After::OpenProject(path) => {
                self.tabs.clear();
                self.current = 0;
                self.server = None;
                self.preview_url = None;
                self.tree = Tree::default();
                self.project = Some(path.clone());
                let p = path.to_string_lossy().to_string();
                self.recent.retain(|r| *r != p);
                self.recent.insert(0, p);
                self.recent.truncate(12);
                self.ai.reset();
                self.agent.reset();
                None
            }
            After::CloseProject => {
                self.tabs.clear();
                self.current = 0;
                self.project = None;
                self.agent.reset();
                self.server = None;
                self.preview_url = None;
                None
            }
            After::Quit => Some(After::Quit),
        }
    }

    // ---- saving --------------------------------------------------------------------------------

    /// Saves a tab, asking where for a new file (or always, with `ask`). False if not saved.
    pub fn save_tab(&mut self, i: usize, ask: bool) -> bool {
        let Some(tab) = self.tabs.get(i) else { return false };
        let target = if tab.path.is_some() && !ask {
            None
        } else {
            let folder = tab.path.as_ref().and_then(|p| p.parent().map(Path::to_path_buf)).or_else(|| self.project.clone()).or_else(dirs::home_dir);
            let name = tab.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| default_name(&tab.lang));
            let mut d = rfd::FileDialog::new().set_title("Save file as").set_file_name(name);
            if let Some(f) = folder {
                d = d.set_directory(f);
            }
            match d.save_file() {
                Some(p) => Some(p),
                None => return false,
            }
        };
        let tab = &mut self.tabs[i];
        match tab.save(target) {
            Ok(()) => {
                let where_ = short(&tab.path.as_ref().unwrap().to_string_lossy());
                self.tree.refresh();
                if let Some(s) = &self.server {
                    s.bump();
                }
                self.toast(format!("Saved to {where_}"));
                true
            }
            Err(e) => {
                self.toast(format!("Could not save: {e}"));
                false
            }
        }
    }

    pub fn save_all(&mut self) -> bool {
        (0..self.tabs.len()).all(|i| !self.tabs[i].modified || self.save_tab(i, false))
    }

    // ---- running -------------------------------------------------------------------------------

    fn settings(&self, config: &Config) -> fleece_core::ProjectSettings {
        self.project.as_ref().map(|p| config.project(&p.to_string_lossy())).unwrap_or_default()
    }

    pub fn actions(&self, config: &Config) -> Vec<Action> {
        let Some(project) = &self.project else { return vec![] };
        let mut actions = runner::detect(project, self.tab().and_then(|t| t.path.as_deref()));
        let s = self.settings(config);
        if !s.command.is_empty() {
            let cwd = if s.cwd.is_empty() { project.clone() } else { PathBuf::from(&s.cwd) };
            actions.insert(0, Action::command(s.command.clone(), s.command.clone(), &cwd));
        } else if !s.cwd.is_empty() {
            for a in actions.iter_mut().filter(|a| a.kind == Kind::Command) {
                a.cwd = s.cwd.clone();
            }
        }
        actions
    }

    /// Where Run starts, for the status bar.
    pub fn run_folder(&self, config: &Config) -> String {
        let s = self.settings(config);
        if !s.cwd.is_empty() {
            return s.cwd;
        }
        self.actions(config).into_iter().find(|a| !a.cwd.is_empty()).map(|a| a.cwd).unwrap_or_else(|| self.project.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_default())
    }

    pub fn run(&mut self, config: &Config, index: usize) {
        let Some(project) = self.project.clone() else {
            self.toast("Open a project folder first.");
            return;
        };
        if self.tab().is_some_and(|t| t.modified && t.path.is_none()) && !self.save_tab(self.current, false) {
            return;
        }
        for i in 0..self.tabs.len() {
            if self.tabs[i].modified && self.tabs[i].path.is_some() {
                let _ = self.tabs[i].save(None);
            }
        }
        if let Some(s) = &self.server {
            s.bump();
        }
        let actions = self.actions(config);
        if actions.is_empty() {
            self.toast("Fleece doesn't know how to run this yet. Set a command in Run settings.");
            self.open_run_settings(config);
            return;
        }
        let action = actions[index.min(actions.len() - 1)].clone();
        match action.kind {
            Kind::Preview => self.preview(&project, &action.page),
            Kind::Command => {
                let cwd = if action.cwd.is_empty() { project.to_string_lossy().to_string() } else { action.cwd.clone() };
                self.start_command(&action.command, &cwd);
            }
        }
    }

    pub fn start_command(&mut self, command: &str, cwd: &str) {
        if let Some(job) = &mut self.output.job {
            job.stop();
        }
        self.output.job = None;
        self.show_output = true;
        self.output.exit = None;
        let project = self.project.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
        {
            let mut t = self.output.text.lock().unwrap();
            t.clear();
            t.push_str(&format!("$ {command}\n"));
        }
        self.output.status = format!("{command}  ·  in {}", short(cwd));
        match Job::start(command, cwd, &[("FLEECE_PROJECT", &project)], self.output.text.clone()) {
            Ok(job) => self.output.job = Some(job),
            Err(e) => {
                self.output.text.lock().unwrap().push_str(&format!("Could not start it: {e}\n"));
                self.output.exit = Some(-1);
            }
        }
    }

    pub fn stop_command(&mut self) {
        if let Some(job) = &mut self.output.job {
            job.stop();
        }
    }

    fn preview(&mut self, project: &Path, page: &str) {
        if self.server.is_none() {
            match PreviewServer::start(project) {
                Ok(s) => self.server = Some(s),
                Err(e) => {
                    self.toast(format!("The live preview could not start: {e}"));
                    return;
                }
            }
        }
        let url = self.server.as_ref().unwrap().url(page);
        self.preview_url = Some(url.clone());
        let _ = open::that_detached(&url);
        self.toast("Live preview opened in your browser. It reloads each time you save.");
    }

    pub fn open_run_settings(&mut self, config: &Config) {
        if self.project.is_none() {
            return;
        }
        let s = self.settings(config);
        self.run_settings = Some(RunSettings { command: s.command, cwd: s.cwd });
    }

    pub fn quick_open(&mut self) {
        if let Some(p) = &self.project {
            self.quick_open = Some(QuickOpen { query: String::new(), files: fleece_core::project_files(p), selected: 0 });
        }
    }

    /// Text sent with a question: the open file (or the part around the cursor when long) and
    /// the selection. Returns the text and a short note on what it covered.
    pub fn context(&self, num_ctx: u32) -> Option<(String, String)> {
        let tab = self.tab()?;
        let lang = if tab.lang.is_empty() { "text".to_string() } else { crate::markdown::syntax_key(&tab.lang) };
        let rel = match (&tab.path, &self.project) {
            (Some(p), Some(root)) => p.strip_prefix(root).unwrap_or(p).to_string_lossy().to_string(),
            _ => tab.title(),
        };
        let lines: Vec<&str> = tab.text.split('\n').collect();
        let budget = (num_ctx as usize * 3).saturating_sub(6000).max(4000);
        let mut head = format!("Open file: {rel} ({}, {} lines)", tab.language_name(), lines.len());
        let mut text = tab.text.clone();
        if text.len() > budget {
            let centre = tab.selection.as_ref().map(|s| s.1).unwrap_or(tab.cursor.0);
            let span = (budget / 120).max(40);
            let a = centre.saturating_sub(span).max(1);
            let b = (centre + span).min(lines.len());
            text = lines[a - 1..b].join("\n");
            head += &format!(". The file is long, so only lines {a}–{b} are shown");
        }
        let mut block = format!("\n\n---\n{head}:\n```{lang}\n{text}\n```");
        let mut note = tab.title();
        if let Some((sel, a, b)) = &tab.selection {
            block += &format!("\nThe user selected lines {a}–{b}:\n```{lang}\n{sel}\n```");
            note += &format!(" · lines {a}–{b}");
        }
        Some((block, note))
    }

    /// Re-checks whether each waiting card still fits the file it's for.
    pub fn check_cards(&mut self) {
        let versions: Vec<(Option<PathBuf>, u64, String)> = self.tabs.iter().map(|t| (t.path.clone(), t.version, t.text.clone())).collect();
        let current_untitled = self.tab().filter(|t| t.path.is_none()).map(|t| (t.version, t.text.clone()));
        for item in &mut self.ai.items {
            let Item::Reply(r) = item else { continue };
            for c in r.cards.iter_mut().filter(|c| c.state == CardState::Waiting) {
                let (version, text) = match &r.path {
                    None => match &current_untitled {
                        Some((v, t)) => (*v, Some(t.clone())),
                        None => (u64::MAX, None),
                    },
                    Some(p) => match versions.iter().find(|(tp, _, _)| tp.as_deref() == Some(p)) {
                        Some((_, v, t)) => (*v, Some(t.clone())),
                        None => (u64::MAX - 1, std::fs::read_to_string(p).ok()),
                    },
                };
                let key = (r.path.clone(), version);
                if c.checked.as_ref() == Some(&key) && version < u64::MAX - 1 {
                    continue;
                }
                c.checked = Some(key);
                c.problem = match text {
                    None => Some("That file isn't open any more.".into()),
                    Some(t) => edits::locate(&t, &c.search).err(),
                };
            }
        }
    }
}

fn default_name(lang: &str) -> String {
    let ext = crate::markdown::syntax_key(lang);
    if ext.is_empty() || ext == "text" { "untitled.txt".into() } else { format!("untitled.{ext}") }
}

// ---- app-level actions (they need the settings or the model list) ---------------------------------

impl FleeceApp {
    pub fn code(&mut self) -> &mut CodeWs {
        self.code.as_mut().expect("code mode")
    }

    /// Opens a project and remembers it.
    pub fn after(&mut self, after: After) {
        let quit = self.code().finish(after.clone());
        match after {
            After::OpenProject(p) => {
                let p = p.to_string_lossy().to_string();
                self.config.recent_projects.retain(|r| *r != p);
                self.config.recent_projects.insert(0, p.clone());
                self.config.recent_projects.truncate(12);
                self.config.last_project = p;
                self.save_config();
            }
            After::CloseProject => {
                self.config.last_project.clear();
                self.save_config();
            }
            _ => {}
        }
        if quit == Some(After::Quit) {
            self.allow_close = true;
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    pub fn save_run_settings(&mut self) {
        let ws = self.code.as_mut().unwrap();
        let (Some(rs), Some(project)) = (ws.run_settings.take(), ws.project.clone()) else { return };
        let key = project.to_string_lossy().to_string();
        let mut s = self.config.project(&key);
        s.command = rs.command.trim().to_string();
        s.cwd = rs.cwd;
        self.config.projects.insert(key, s);
        self.save_config();
    }

    pub fn set_run_folder(&mut self, path: &Path) {
        let Some(project) = self.code().project.clone() else { return };
        let key = project.to_string_lossy().to_string();
        let mut s = self.config.project(&key);
        s.cwd = path.to_string_lossy().into();
        self.config.projects.insert(key, s);
        self.save_config();
        self.toast(format!("Commands now run from {}", short(&path.to_string_lossy())));
    }

    pub fn pick_code_model(&mut self, m: &str) {
        self.code().ai.model = m.into();
        self.config.code_model = m.into();
        self.save_config();
    }

    /// The first installed model that should handle code well.
    pub fn coding_installed(&self) -> Option<String> {
        self.models.iter().find(|m| rules::coding_tip(m, &self.details.get(*m).cloned().unwrap_or_default()).is_none()).cloned()
    }

    pub fn quick(&mut self, key: &str) {
        if let Some((_, _, q, change)) = rules::QUICK.iter().find(|q| q.0 == key) {
            self.code().show_ai = true;
            self.ask(q, "", Some(*change));
        }
    }

    pub fn ask(&mut self, question: &str, extra: &str, change: Option<bool>) {
        if self.code().ai.streaming() {
            return;
        }
        let model = self.code().ai.model.clone();
        if model.is_empty() {
            self.toast("No model is available. Check that Ollama is running.");
            return;
        }
        if !self.config.code_tip_shown.contains(&model) {
            if let Some(tip) = rules::coding_tip(&model, &self.details.get(&model).cloned().unwrap_or_default()) {
                let better = self.coding_installed();
                self.dialogs.tip = Some(crate::app::Tip { model, text: tip, better, question: question.into(), extra: extra.into(), change });
                return;
            }
        }
        let num_ctx = self.config.num_ctx;
        let temperature = self.config.temperature.min(0.4);
        let ws = self.code.as_mut().unwrap();
        let include = ws.ai.include_file && ws.tab().is_some();
        let (context, note) = if include { ws.context(num_ctx).map(|(c, n)| (c, Some(n))).unwrap_or_default() } else { (String::new(), None) };
        let wants = change.unwrap_or_else(|| rules::wants_change(question));
        let mut targets = vec![];
        let path = ws.tab().and_then(|t| t.path.clone());
        if include && wants {
            let tab = ws.tab().unwrap();
            targets.push((tab.text.clone(), "Replace whole file".to_string()));
            if let Some((sel, a, b)) = &tab.selection {
                let where_ = if a == b { format!("line {a}") } else { format!("lines {a}–{b}") };
                targets.insert(0, (sel.clone(), format!("Replace {where_}")));
            }
        }
        let ai = &mut ws.ai;
        ai.items.push(Item::User { text: question.into(), note });
        let mut messages = vec![json!({ "role": "system", "content": rules::RULES })];
        let start = ai.history.len().saturating_sub(12);
        messages.extend(ai.history[start..].iter().cloned());
        messages.push(json!({ "role": "user", "content": format!("{question}{extra}{context}") }));
        ai.history.push(json!({ "role": "user", "content": format!("{question}{extra}") }));
        ai.items.push(Item::Reply(Reply { path, content: String::new(), thinking: String::new(), targets, done: false, stats: None, error: None, parts: vec![], cards: vec![] }));
        ai.generation += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        ai.cancel = Some(cancel.clone());
        let token = ai.generation;
        self.stream(Target::Code, token, model, messages, temperature, cancel);
    }

    pub fn apply_card(&mut self, item: usize, card: usize) {
        let ctx = self.ctx.clone();
        let ws = self.code.as_mut().unwrap();
        let Some(Item::Reply(r)) = ws.ai.items.get(item) else { return };
        let path = r.path.clone();
        let (search, replace) = (r.cards[card].search.clone(), r.cards[card].replace.clone());
        let idx = match &path {
            Some(p) => ws.find_tab(Some(p)).or_else(|| ws.open_file(p)),
            None => ws.find_tab(None),
        };
        let Some(idx) = idx else { return };
        ws.current = idx;
        let tab = &mut ws.tabs[idx];
        match edits::apply(&tab.text, &search, &replace) {
            Ok((text, range)) => {
                tab.replace_all_text(&ctx, text, range);
                let title = tab.title();
                if let Some(Item::Reply(r)) = ws.ai.items.get_mut(item) {
                    r.cards[card].state = CardState::Applied;
                }
                ws.toast(format!("Change applied to {title}. It is not saved yet."));
            }
            Err(e) => {
                if let Some(Item::Reply(r)) = ws.ai.items.get_mut(item) {
                    r.cards[card].problem = Some(e);
                }
            }
        }
    }

    pub fn ask_about_output(&mut self) {
        let text = self.code().output.text.lock().unwrap().clone();
        let lines: Vec<&str> = text.trim_end().lines().collect();
        let tail = lines[lines.len().saturating_sub(120)..].join("\n");
        if tail.trim().is_empty() {
            self.toast("The output is empty.");
            return;
        }
        self.code().show_ai = true;
        self.ask(rules::ABOUT_OUTPUT, &format!("\n\nTerminal output:\n```\n{tail}\n```"), Some(false));
    }
}

/// Code mode's keyboard shortcuts (Ctrl on Linux and Windows, Cmd on Mac).
pub fn shortcuts(app: &mut FleeceApp, ctx: &egui::Context) {
    use egui::{Key, KeyboardShortcut, Modifiers};
    let hit = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_shortcut(&KeyboardShortcut::new(m, k)));
    let cmd = Modifiers::COMMAND;
    if app.code.is_none() || app.mode != Mode::Code {
        return;
    }
    if hit(cmd | Modifiers::SHIFT, Key::S) {
        let i = app.code().current;
        app.code().save_tab(i, true);
    } else if hit(cmd, Key::S) {
        let i = app.code().current;
        app.code().save_tab(i, false);
    }
    if hit(cmd, Key::O) {
        app.code().choose_project();
    }
    if hit(cmd, Key::P) {
        app.code().quick_open();
    }
    if hit(cmd, Key::F) {
        open_find(app.code(), false);
    }
    if hit(cmd, Key::H) {
        open_find(app.code(), true);
    }
    if hit(cmd, Key::G) {
        app.code().goto = Some(String::new());
    }
    if hit(cmd, Key::W) {
        let i = app.code().current;
        if i < app.code().tabs.len() {
            app.code().with_saved(After::CloseTab(i));
        }
    }
    if hit(Modifiers::NONE, Key::F5) || hit(cmd, Key::R) {
        let config = app.config.clone();
        app.code().run(&config, 0);
    }
    if hit(cmd, Key::Backtick) {
        let ws = app.code();
        ws.show_output = !ws.show_output;
    }
    if hit(cmd, Key::L) {
        let ws = app.code();
        ws.show_ai = true;
        ws.ai.focus = true;
    }
    if hit(cmd, Key::N) || hit(cmd, Key::T) {
        app.code().new_file();
    }
    if ctx.input(|i| i.key_pressed(Key::Escape)) && app.code().find.open {
        app.code().find.open = false;
    }
}

pub fn open_find(ws: &mut CodeWs, replace: bool) {
    if let Some(tab) = ws.tab() {
        if let Some((sel, _, _)) = &tab.selection {
            if !sel.contains('\n') {
                ws.find.query = sel.clone();
            }
        }
    }
    ws.find.open = true;
    ws.find.replace_mode = replace;
    ws.find.focus = true;
}
