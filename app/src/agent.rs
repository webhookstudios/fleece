//! Agent mode in Code: the model works on the project by itself while the user watches,
//! answers its questions, and can stop it or undo what it did.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, FontId, Layout, Margin, RichText, Stroke, Ui, Vec2};
use egui::Align;
use fleece_core::agent::{self, Action, Answer, End, Event, Permission, Setup};
use fleece_core::edits::DiffKind;
use fleece_core::restore::{Change, Kind, RestorePoint};
use sedge_kit as kit;
use serde_json::Value;

use crate::app::FleeceApp;
use crate::code::{CodeWs, Tab};

#[derive(Clone, Copy, PartialEq)]
pub enum State {
    Working,
    Asking,
    Done,
    Failed,
}

pub enum Item {
    User(String),
    Text(String),
    Thinking(String),
    Step { id: usize, action: Action, state: State, why: String, result: String },
    Note(String),
}

enum Note {
    Point(RestorePoint),
    Event(Event),
    End(Result<End, String>, Vec<Value>),
}

struct Live {
    notes: Receiver<Note>,
    answers: Sender<Answer>,
    cancel: Arc<AtomicBool>,
    begun: Instant,
}

#[derive(Default)]
pub struct Agent {
    /// The panel shows the agent, not the assistant that only suggests.
    pub on: bool,
    pub items: Vec<Item>,
    messages: Vec<Value>,
    live: Option<Live>,
    permission: Arc<AtomicU8>,
    /// The project the permission was read for.
    read_for: Option<PathBuf>,
    memory: f32,
    point: Option<RestorePoint>,
    pub changes: Vec<Change>,
    /// The list of changes is being looked at, and this file is unfolded.
    show_changes: Option<Option<String>>,
    confirm_undo: bool,
    pub confirm_free: bool,
    /// Waits for the guide to be closed: the request that opened it.
    pub guide: Option<String>,
}

impl Agent {
    pub fn new(on: bool) -> Self {
        Self { on, ..Default::default() }
    }

    pub fn working(&self) -> bool {
        self.live.is_some()
    }

    /// The step that waits for an answer.
    pub fn waiting(&self) -> Option<usize> {
        self.items.iter().rev().find_map(|i| if let Item::Step { id, state: State::Asking, .. } = i { Some(*id) } else { None })
    }

    pub fn stop(&mut self) {
        if let Some(l) = &self.live {
            l.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Stops it and gives the command it is running a moment to end.
    pub fn shutdown(&mut self) {
        self.stop();
        if let Some(l) = self.live.take() {
            let begun = Instant::now();
            while begun.elapsed() < Duration::from_millis(1500) {
                match l.notes.recv_timeout(Duration::from_millis(100)) {
                    Ok(Note::End(..)) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    _ => {}
                }
            }
        }
    }

    /// Forgets the conversation. The files stay as they are.
    pub fn reset(&mut self) {
        self.stop();
        *self = Self { on: self.on, permission: self.permission.clone(), read_for: self.read_for.clone(), ..Default::default() };
    }

    pub fn permission(&self) -> Permission {
        Permission::ALL[(self.permission.load(Ordering::Relaxed) as usize).min(2)]
    }

    pub fn set_permission(&mut self, p: Permission) {
        self.permission.store(p as u8, Ordering::Relaxed);
    }

    pub fn answer(&mut self, id: usize, allow: bool, always: bool) {
        if let Some(l) = &self.live {
            let _ = l.answers.send(Answer { id, allow, always });
        }
        if let Some(Item::Step { state, .. }) = self.items.iter_mut().find(|i| matches!(i, Item::Step { id: n, state: State::Asking, .. } if *n == id)) {
            *state = State::Working;
        }
    }

    fn event(&mut self, e: Event) -> Option<PathBuf> {
        match e {
            Event::Text(t) => match self.items.last_mut() {
                Some(Item::Text(s)) => s.push_str(&t),
                _ => self.items.push(Item::Text(t)),
            },
            Event::TextWas(t) => {
                if let Some(Item::Text(s)) = self.items.last_mut() {
                    *s = t;
                }
            }
            Event::Thinking(t) => match self.items.last_mut() {
                Some(Item::Thinking(s)) => s.push_str(&t),
                _ => self.items.push(Item::Thinking(t)),
            },
            Event::Step { id, action, ask } => {
                let state = if ask.is_some() { State::Asking } else { State::Working };
                self.items.push(Item::Step { id, action, state, why: ask.unwrap_or_default(), result: String::new() });
            }
            Event::StepDone { id, ok, result } => {
                // The newest one with this number: numbers begin again with every request.
                for item in self.items.iter_mut().rev() {
                    if let Item::Step { id: n, state, result: r, .. } = item
                        && *n == id
                    {
                        *state = if ok { State::Done } else { State::Failed };
                        *r = result;
                        break;
                    }
                }
            }
            Event::Changed(path) => return Some(path),
            Event::Memory(m) => self.memory = m,
        }
        None
    }
}

impl CodeWs {
    /// Takes in what the agent did since the last frame.
    pub fn poll_agent(&mut self) {
        let Some(live) = &self.agent.live else { return };
        let mut notes = Vec::new();
        while let Ok(n) = live.notes.try_recv() {
            notes.push(n);
        }
        for n in notes {
            match n {
                Note::Point(p) => self.agent.point = Some(p),
                Note::Event(e) => {
                    if let Some(path) = self.agent.event(e) {
                        self.file_changed(&path);
                    }
                }
                Note::End(end, messages) => {
                    let took = self.agent.live.take().map_or(0, |l| l.begun.elapsed().as_secs());
                    let took = if took < 60 { format!("{took} s") } else { format!("{} min {} s", took / 60, took % 60) };
                    self.agent.messages = messages;
                    self.agent.items.push(Item::Note(match end {
                        Ok(End::Finished) => format!("Finished in {took}"),
                        Ok(End::Stopped) => format!("Stopped after {took}"),
                        Ok(End::Paused(why)) => format!("Paused after {took}. {why} Send “continue” to let it carry on."),
                        Err(e) => e,
                    }));
                    self.look_again();
                }
            }
        }
    }

    /// Lists what is different from before the task, and rereads the open files: commands
    /// change files too.
    fn look_again(&mut self) {
        self.agent.changes = self.agent.point.as_ref().map(|p| p.changes()).unwrap_or_default();
        self.tree.refresh();
        for path in self.tabs.iter().filter_map(|t| t.path.clone()).collect::<Vec<_>>() {
            self.file_changed(&path);
        }
    }

    /// Shows a file's new content in its tab, unless there is typing in it that isn't saved.
    fn file_changed(&mut self, path: &Path) {
        self.tree.refresh();
        if let Some(s) = &self.server {
            s.bump();
        }
        let same = |t: &Tab| t.path.as_deref().is_some_and(|p| p == path || p.canonicalize().is_ok_and(|p| p == path));
        let Some(i) = self.tabs.iter().position(same) else { return };
        let title = self.tabs[i].title();
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let text = text.replace("\r\n", "\n");
                if text == self.tabs[i].text {
                    self.tabs[i].modified = false;
                } else if self.tabs[i].modified {
                    self.toast(format!("{title} changed on disk. Your unsaved version is still open here."));
                } else {
                    self.tabs[i].text = text;
                    self.tabs[i].version += 1;
                }
            }
            Err(_) if !path.exists() && !self.tabs[i].modified => {
                self.tabs.remove(i);
                if self.current >= i && self.current > 0 {
                    self.current -= 1;
                }
            }
            Err(_) => {}
        }
    }

    fn undo_all(&mut self) {
        let Some(point) = &self.agent.point else { return };
        let failed: Vec<String> = self.agent.changes.iter().filter(|c| point.undo(c).is_err()).map(|c| c.path.clone()).collect();
        let text = if failed.is_empty() { "Everything is back the way it was before this task.".to_string() } else { format!("These files couldn't be put back: {}.", failed.join(", ")) };
        self.agent.items.push(Item::Note(text));
        self.look_again();
        // What the model remembers about these files is no longer true.
        if !self.agent.messages.is_empty() {
            self.agent.messages.push(serde_json::json!({"role": "user", "content": "[The user undid all changes of the last task. Read files again before working on them.]"}));
        }
    }
}

impl FleeceApp {
    /// Starts the agent on `request`, showing the guide to models first when it hasn't been.
    pub fn agent_ask(&mut self, request: &str) {
        let model = self.code().ai.model.clone();
        let Some(project) = self.code().project.clone() else {
            self.toast("Open a project folder first. The agent works inside it.");
            return;
        };
        self.read_permission();
        if model.is_empty() {
            self.toast("No model is available. Check that Ollama is running.");
            return;
        }
        if !self.config.agent_guide_seen {
            self.code().agent.guide = Some(request.into());
            return;
        }
        // The agent works with the files on disk.
        if !self.code().save_all() {
            self.toast("Save your open files first, so the agent sees them.");
            return;
        }
        let (client, caps, ctx) = (self.client(), self.caps.clone(), self.ctx.clone());
        let store = self.paths.data.join("restore");
        let num_ctx = self.config.num_ctx.max(agent::CONTEXT);
        let show_thinking = self.config.show_thinking;
        let ws = self.code();
        let a = &mut ws.agent;
        let (tx, notes) = channel();
        let (answers, answered) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        a.live = Some(Live { notes, answers, cancel: cancel.clone(), begun: Instant::now() });
        a.items.push(Item::User(request.into()));
        a.changes.clear();
        a.point = None;
        a.show_changes = None;
        a.confirm_undo = false;
        let (permission, request) = (a.permission.clone(), request.to_string());
        let mut messages = std::mem::take(&mut a.messages);
        std::thread::spawn(move || {
            let send = |n: Note| {
                let _ = tx.send(n);
                ctx.request_repaint();
            };
            let known = caps.lock().unwrap().get(&model).cloned().unwrap_or_else(|| client.capabilities(&model));
            let has = |c: &str| known.iter().any(|k| k == c);
            if !has("tools") {
                return send(Note::End(Err("This model can't use tools, so it can't work as an agent. Pick another one at the top.".into()), messages));
            }
            // Nothing is touched unless it can be put back.
            match RestorePoint::make(&store, &project) {
                Ok(p) => send(Note::Point(p)),
                Err(e) => return send(Note::End(Err(format!("Couldn't make a restore point, so nothing was started: {e}")), messages)),
            }
            let setup = Setup { client, model, project, num_ctx, thinking: has("thinking"), permission, cancel };
            let on_event = |e: Event| {
                if show_thinking || !matches!(e, Event::Thinking(_)) {
                    send(Note::Event(e));
                }
            };
            let end = agent::run(&setup, &mut messages, &request, &on_event, &answered);
            send(Note::End(end, messages));
        });
    }

    /// Each project has its own permission, so Hands-free in one doesn't carry over.
    fn read_permission(&mut self) {
        let project = self.code().project.clone();
        if self.code().agent.read_for != project {
            let key = project.as_ref().map(|p| self.config.project(&p.to_string_lossy()).agent).unwrap_or_default();
            let a = &mut self.code().agent;
            a.set_permission(if key.is_empty() { Permission::BigSteps } else { Permission::from_key(&key) });
            a.read_for = project;
        }
    }

    /// Switches how much the agent may do, for this project.
    pub fn pick_permission(&mut self, p: Permission) {
        if p == Permission::HandsFree && !self.config.agent_free_ok {
            self.code().agent.confirm_free = true;
            return;
        }
        self.code().agent.set_permission(p);
        if let Some(project) = self.code().project.clone() {
            self.config.projects.entry(project.to_string_lossy().to_string()).or_default().agent = p.key().into();
            self.save_config();
        }
    }
}

enum Act {
    Answer(usize, bool, bool),
    Open(String),
    Pick(Permission),
}

fn status_icon(ui: &mut Ui, state: State) {
    let p = kit::palette(ui.ctx());
    match state {
        State::Working => {
            ui.add(egui::Spinner::new().size(13.0).color(p.muted));
        }
        State::Asking => {
            ui.label(RichText::new("?").strong().color(p.accent));
        }
        State::Done => {
            ui.label(RichText::new("✔").size(12.0).color(green(ui)));
        }
        State::Failed => {
            ui.label(RichText::new("✖").size(12.0).color(red(ui)));
        }
    }
}

fn red(ui: &Ui) -> Color32 {
    if kit::palette(ui.ctx()).dark { Color32::from_rgb(0xf0, 0x7a, 0x6e) } else { Color32::from_rgb(0xb4, 0x23, 0x18) }
}

fn green(ui: &Ui) -> Color32 {
    if kit::palette(ui.ctx()).dark { Color32::from_rgb(0x6f, 0xcf, 0x97) } else { Color32::from_rgb(0x1a, 0x7f, 0x37) }
}

fn diff(ui: &mut Ui, salt: impl std::hash::Hash + std::fmt::Debug, before: &str, after: &str) {
    let p = kit::palette(ui.ctx());
    let mut job = egui::text::LayoutJob::default();
    let lines = fleece_core::edits::diff(before, after);
    for (kind, line) in lines.iter().take(600) {
        let (mark, color, fill) = match kind {
            DiffKind::Same => ("  ", p.muted, Color32::TRANSPARENT),
            DiffKind::Removed => ("- ", red(ui), red(ui).gamma_multiply(0.12)),
            DiffKind::Added => ("+ ", green(ui), green(ui).gamma_multiply(0.12)),
        };
        job.append(&format!("{mark}{line}\n"), 0.0, egui::TextFormat { font_id: FontId::monospace(12.5), color, background: fill, ..Default::default() });
    }
    if lines.len() > 600 {
        job.append(&format!("… and {} more lines", lines.len() - 600), 0.0, egui::TextFormat { font_id: FontId::monospace(12.5), color: p.muted, ..Default::default() });
    }
    egui::ScrollArea::both().id_salt(salt).max_height(300.0).auto_shrink([false, true]).show(ui, |ui| ui.add(egui::Label::new(job).extend().selectable(true)));
}

fn code(ui: &mut Ui, salt: impl std::hash::Hash + std::fmt::Debug, text: &str) {
    egui::ScrollArea::both().id_salt(salt).max_height(220.0).auto_shrink([false, true]).show(ui, |ui| {
        ui.add(egui::Label::new(RichText::new(text).font(FontId::monospace(12.5))).extend().selectable(true));
    });
}

fn step(ui: &mut Ui, n: usize, item: &Item, acts: &mut Vec<Act>) {
    let Item::Step { id, action, state, why, result } = item else { return };
    let p = kit::palette(ui.ctx());
    let title = match action {
        Action::Look(t) => t.clone(),
        Action::Write { path, before, .. } => format!("{} {path}", if before.is_empty() { "Create" } else { "Change" }),
        Action::Delete(path) => format!("Delete {path}"),
        Action::Run(c) => format!("Run  {}", c.lines().next().unwrap_or("")),
    };
    // A long path or command would push the panel wider.
    let room = ((ui.available_width() - 60.0) / 7.2).max(12.0) as usize;
    let title = if title.chars().count() > room { title.chars().take(room - 1).chain(['…']).collect() } else { title };
    let body = |ui: &mut Ui| {
        match action {
            Action::Write { before, after, .. } => diff(ui, ("agent-diff", n), before, after),
            Action::Run(c) => code(ui, ("agent-cmd", n), &format!("$ {c}")),
            _ => {}
        }
        if !result.is_empty() && !(matches!(action, Action::Write { .. }) && *state == State::Done) {
            code(ui, ("agent-out", n), result);
        }
    };
    if *state != State::Asking {
        ui.horizontal(|ui| {
            status_icon(ui, *state);
            ui.vertical(|ui| {
                egui::CollapsingHeader::new(RichText::new(title).size(13.5).color(p.muted)).id_salt(("agent-step", n)).show(ui, body);
            });
        });
        return;
    }
    kit::card(ui).inner_margin(Margin::symmetric(12, 10)).stroke(Stroke::new(1.0, kit::mix(p.accent, p.window_bg, 0.4))).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(title).strong()).wrap());
        if !why.is_empty() {
            ui.add(egui::Label::new(RichText::new(why).size(13.0).color(p.muted)).wrap());
        }
        ui.add_space(4.0);
        body(ui);
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if kit::suggested_button(ui, "Allow").clicked() {
                acts.push(Act::Answer(*id, true, false));
            }
            if matches!(action, Action::Run(_)) && ui.button("Allow for this task").on_hover_text("Don't ask again about this exact command until the task is done").clicked() {
                acts.push(Act::Answer(*id, true, true));
            }
            if ui.button("Don't allow").clicked() {
                acts.push(Act::Answer(*id, false, false));
            }
        });
    });
}

/// The conversation and the steps.
pub fn body(app: &mut FleeceApp, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    let mut acts = vec![];
    let ws = app.code.as_mut().unwrap();
    if ws.agent.items.is_empty() {
        ui.vertical_centered(|ui| {
            ui.add_space(30.0);
            ui.add(egui::Image::new(egui::include_image!("../assets/fleece-256.png")).fit_to_exact_size(Vec2::splat(48.0)));
            ui.add_space(6.0);
            let text = match &ws.project {
                Some(f) => format!("Describe what to build or change. The agent works in {} by itself: it reads and writes files, runs things and fixes what goes wrong. You can undo the changes it makes to your files.", crate::code::folder_name(f)),
                None => "Open a project folder, or make an empty one, and the agent can build in it.".into(),
            };
            ui.add(egui::Label::new(RichText::new(text).color(p.muted)).wrap());
            ui.add_space(10.0);
            if ws.project.is_none() && ui.button("Open a folder").clicked() {
                ws.choose_project();
            }
            if ui.link("Which models can do this?").clicked() {
                ws.agent.guide = Some(String::new());
            }
        });
    }
    let last = ws.agent.items.len().saturating_sub(1);
    let working = ws.agent.working();
    for (i, item) in ws.agent.items.iter().enumerate() {
        match item {
            Item::User(t) => crate::chat_view::user_bubble(ui, t, 0.85),
            Item::Text(t) if t.trim().is_empty() => continue,
            Item::Text(t) => {
                let blocks = app.md.get(t);
                ui.vertical(|ui| match crate::markdown::show(ui, &blocks, egui::Id::unique(("agent-md", i)), &mut app.copied) {
                    Some(crate::markdown::Click::OpenInCode(code, _)) => ui.ctx().copy_text(code),
                    // Nothing opens by itself: the model wrote this link.
                    Some(crate::markdown::Click::Link(u)) => ui.ctx().copy_text(u),
                    None => {}
                });
            }
            Item::Thinking(t) => {
                let now = working && i == last;
                egui::CollapsingHeader::new(RichText::new(if now { "Thinking…" } else { "Thinking" }).size(13.5).color(p.muted)).id_salt(("agent-think", i)).show(ui, |ui| {
                    ui.add(egui::Label::new(RichText::new(t.trim()).size(13.0).color(p.muted)).wrap());
                });
            }
            Item::Step { .. } => step(ui, i, item, &mut acts),
            Item::Note(t) => {
                ui.add(egui::Label::new(RichText::new(t).size(13.0).color(p.muted)).wrap());
            }
        }
        ui.add_space(8.0);
    }
    if working && !matches!(ws.agent.items.last(), Some(Item::Step { .. } | Item::Thinking(_))) {
        ui.add(egui::Spinner::new().size(16.0).color(p.muted));
    }
    if !working && !ws.agent.changes.is_empty() {
        changes(ws, ui, &mut acts);
    }
    for a in acts {
        match a {
            Act::Answer(id, allow, always) => app.code().agent.answer(id, allow, always),
            Act::Open(path) => {
                let ws = app.code();
                if let Some(root) = ws.project.clone() {
                    ws.open_file(&root.join(path));
                }
            }
            Act::Pick(p) => app.pick_permission(p),
        }
    }
}

/// What the last task changed, with Undo.
fn changes(ws: &mut CodeWs, ui: &mut Ui, acts: &mut Vec<Act>) {
    let p = kit::palette(ui.ctx());
    let mut undo = false;
    let a = &mut ws.agent;
    let root = ws.project.clone().unwrap_or_default();
    kit::card(ui).inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let n = a.changes.len();
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{n} file{} changed", if n == 1 { "" } else { "s" })).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !a.confirm_undo && ui.button("Undo all").on_hover_text("Put every file back the way it was before this task").clicked() {
                    a.confirm_undo = true;
                }
                let open = a.show_changes.is_some();
                if ui.button(if open { "Hide" } else { "Review" }).clicked() {
                    a.show_changes = if open { None } else { Some(None) };
                }
            });
        });
        if a.confirm_undo {
            let new = a.changes.iter().filter(|c| c.kind == Kind::New).count();
            let mut text = String::from("This puts the files below back, including anything you changed in them since the task began.");
            if new > 0 {
                text += &format!(" {new} new file{} will be deleted.", if new == 1 { "" } else { "s" });
            }
            ui.add(egui::Label::new(RichText::new(text).size(13.0)).wrap());
            ui.horizontal(|ui| {
                undo = ui.button("Undo all changes").clicked();
                if undo || ui.button("Keep them").clicked() {
                    a.confirm_undo = false;
                }
            });
        }
        if a.show_changes.is_some() || a.confirm_undo {
            let mut open = a.show_changes.clone().flatten();
            for c in &a.changes {
                let word = match c.kind {
                    Kind::New => "new",
                    Kind::Edited => "changed",
                    Kind::Deleted => "deleted",
                };
                ui.horizontal(|ui| {
                    let on = open.as_ref() == Some(&c.path);
                    if ui.selectable_label(on, RichText::new(&c.path).size(13.0)).on_hover_text("Show what changed").clicked() {
                        open = if on { None } else { Some(c.path.clone()) };
                        a.show_changes = Some(open.clone());
                    }
                    ui.label(RichText::new(word).size(12.0).color(p.muted));
                    if c.kind != Kind::Deleted && ui.link(RichText::new("Open").size(12.0)).clicked() {
                        acts.push(Act::Open(c.path.clone()));
                    }
                });
                if open.as_ref() == Some(&c.path) {
                    let before = a.point.as_ref().and_then(|p| p.before(&c.path)).unwrap_or_default();
                    let after = std::fs::read_to_string(root.join(&c.path)).unwrap_or_default();
                    diff(ui, ("agent-change", &c.path), &before, &after);
                }
            }
        }
        if let Some(n) = a.point.as_ref().map(|p| p.skipped.len()).filter(|n| *n > 0) {
            ui.add(egui::Label::new(RichText::new(format!("{n} large or linked files aren't covered by Undo.")).size(12.0).color(p.muted)).wrap());
        }
    });
    if undo {
        ws.undo_all();
    }
}

/// Under the conversation: the permission switch, and how full the model's memory is.
pub fn controls(app: &mut FleeceApp, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    app.read_permission();
    let a = &app.code().agent;
    let (now, memory, working) = (a.permission(), a.memory, a.working());
    let mut acts = vec![];
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("agent-permission")
            .height(360.0)
            .selected_text(RichText::new(now.label()).size(13.0))
            .show_ui(ui, |ui| {
                ui.set_max_width(270.0);
                for one in Permission::ALL {
                    if ui.selectable_label(one == now, RichText::new(one.label()).strong()).clicked() {
                        acts.push(Act::Pick(one));
                    }
                    ui.add(egui::Label::new(RichText::new(one.about()).size(12.5).color(p.muted)).wrap());
                    ui.add_space(4.0);
                }
            })
            .response
            .on_hover_text(now.about());
        if working && memory > 0.6 {
            ui.label(RichText::new(format!("Memory {:.0}% full", (memory * 100.0).min(100.0))).size(12.0).color(p.muted)).on_hover_text("When it is full, the oldest file contents are left out, and the model reads files again when it needs them.");
        }
    });
    for a in acts {
        if let Act::Pick(one) = a {
            app.pick_permission(one);
        }
    }
    if working {
        ui.ctx().request_repaint_after(Duration::from_millis(100));
    }
}

/// The question before Hands-free is switched on for the first time.
pub fn dialogs(app: &mut FleeceApp, ctx: &egui::Context) {
    if app.code().agent.confirm_free {
        let body = "The agent will change files and run commands without asking you, as you. Commands can reach outside this project, use the internet and delete things, and a model can make mistakes or be misled by text in a file.\n\nUndo covers the files in this project, but not what a command does elsewhere. Use it for projects you could afford to lose.";
        if let Some(choice) = crate::dialogs::modal(ctx, "agent-free", "Work hands-free?", body, &[("Keep asking me", true), ("Turn on Hands-free", false)]) {
            app.code().agent.confirm_free = false;
            if choice == 1 {
                app.config.agent_free_ok = true;
                app.pick_permission(Permission::HandsFree);
            }
        }
    }
}
