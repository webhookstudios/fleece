//! Speech into text: the Write down page in Speech, and the microphone in Chat. Sound is only
//! ever in memory, and the text too, unless the person saves it or puts it in a chat.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use egui::{Align, Color32, CornerRadius, Layout, Margin, RichText, Sense, Ui, Vec2};
use fleece_core::files::Attached;
use images_core::model::Progress;
use sedge_kit::{self as kit, icons};
use speech_core::hear::{self, EARS, Ear, Line, Listener};
use speech_core::sound::{self, Recording};

use crate::app::{FleeceApp, Mode};

enum Source {
    File(PathBuf),
    Sound(Vec<f32>),
}

struct Job {
    source: Source,
    ear: String,
    cancel: Arc<AtomicBool>,
    token: u64,
}

enum Event {
    Lines(u64, Vec<Line>, f32),
    Done(u64, Result<(), String>),
}

#[derive(Clone, Copy, PartialEq)]
enum For {
    Page,
    Chat,
}

struct Working {
    token: u64,
    along: f32,
    cancel: Arc<AtomicBool>,
    whom: For,
}

struct Download {
    ear: &'static Ear,
    progress: Arc<Progress>,
    done: Receiver<Result<(), String>>,
}

pub struct Listen {
    data: PathBuf,
    ctx: egui::Context,
    worker: Sender<Job>,
    events: Receiver<Event>,
    working: Option<Working>,
    token: u64,
    recording: Option<(Recording, For)>,
    /// What the page shows, and the name of the file it came from.
    lines: Vec<Line>,
    name: String,
    /// What was said into the microphone for Chat.
    said: Vec<Line>,
    download: Option<Download>,
    /// The list of models, over the text.
    choose: bool,
    error: Option<String>,
}

impl Listen {
    pub fn new(ctx: egui::Context, data: PathBuf) -> Self {
        let (worker, jobs) = channel();
        let (tx, events) = channel();
        let (c, d) = (ctx.clone(), data.clone());
        std::thread::spawn(move || work(c, d, jobs, tx));
        Self { data, ctx, worker, events, working: None, token: 0, recording: None, lines: vec![], name: String::new(), said: vec![], download: None, choose: false, error: None }
    }

    pub fn busy(&self) -> bool {
        self.working.is_some() || self.recording.is_some() || self.download.is_some()
    }

    fn start(&mut self, source: Source, ear: &str, whom: For) {
        self.stop();
        self.error = None;
        match whom {
            For::Page => self.lines.clear(),
            For::Chat => self.said.clear(),
        }
        self.token += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.working = Some(Working { token: self.token, along: 0.0, cancel: cancel.clone(), whom });
        let _ = self.worker.send(Job { source, ear: ear.into(), cancel, token: self.token });
    }

    /// Stops writing down and closes the microphone. What was recorded is let go.
    fn stop(&mut self) {
        self.recording = None;
        if let Some(w) = self.working.take() {
            w.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn record(&mut self, whom: For) -> Result<(), String> {
        self.stop();
        self.recording = Some((Recording::start(if whom == For::Page { 120 } else { 10 })?, whom));
        Ok(())
    }

    fn recorded(&mut self, ear: &str) {
        if let Some((r, whom)) = self.recording.take() {
            if whom == For::Page {
                self.name = "Recording".into();
            }
            self.start(Source::Sound(r.stop()), ear, whom);
        }
    }

    /// Lets go of a microphone Chat opened, when the person goes elsewhere.
    pub fn leave_chat(&mut self) {
        if self.recording.as_ref().is_some_and(|r| r.1 == For::Chat) {
            self.recording = None;
        }
    }

    pub fn shutdown(&mut self) {
        self.stop();
        if let Some(d) = &self.download {
            d.progress.stop.store(true, Ordering::Relaxed);
        }
    }

    fn start_download(&mut self, ear: &'static Ear) {
        let progress = Arc::new(Progress::default());
        let (tx, done) = channel();
        let (data, p, ctx) = (self.data.clone(), progress.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(ear.download(&data, &p));
            ctx.request_repaint();
        });
        self.error = None;
        self.download = Some(Download { ear, progress, done });
    }
}

/// The thread that listens. The model is let go after two quiet minutes.
fn work(ctx: egui::Context, data: PathBuf, jobs: Receiver<Job>, events: Sender<Event>) {
    let mut listener: Option<Listener> = None;
    loop {
        let job = match jobs.recv_timeout(Duration::from_secs(120)) {
            Ok(job) => job,
            Err(RecvTimeoutError::Timeout) => {
                listener = None;
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let result = (|| {
            let sound = match job.source {
                Source::File(path) => sound::read(&path, &job.cancel)?,
                Source::Sound(s) => s,
            };
            if job.cancel.load(Ordering::Relaxed) {
                return Ok(());
            }
            let ear = hear::pick(&data, &job.ear).ok_or("Download a listening model first.")?;
            if listener.as_ref().is_none_or(|l| l.ear().id != ear.id) {
                listener = None; // the old one goes before the new one comes
                listener = Some(Listener::load(&data, ear)?);
            }
            listener.as_ref().expect("loaded").hear(&sound, &job.cancel, |lines, along| {
                let _ = events.send(Event::Lines(job.token, lines, along));
                ctx.request_repaint();
            })
        })();
        let _ = events.send(Event::Done(job.token, result));
        ctx.request_repaint();
    }
}

impl FleeceApp {
    pub fn listen(&mut self) -> &mut Listen {
        let (ctx, data) = (self.ctx.clone(), self.paths.data.clone());
        self.listen.get_or_insert_with(|| Box::new(Listen::new(ctx, data)))
    }

    pub fn poll_listen(&mut self) {
        let Some(l) = &mut self.listen else { return };
        let mut said = None;
        while let Ok(event) = l.events.try_recv() {
            match event {
                Event::Lines(token, lines, along) => {
                    if let Some(w) = l.working.as_mut().filter(|w| w.token == token) {
                        w.along = along;
                        if w.whom == For::Page { &mut l.lines } else { &mut l.said }.extend(lines);
                    }
                }
                Event::Done(token, result) => {
                    if let Some(w) = l.working.take_if(|w| w.token == token) {
                        let nothing = "No words were heard.";
                        match (w.whom, result) {
                            (For::Page, Ok(())) if l.lines.is_empty() => l.error = Some(nothing.into()),
                            (For::Page, r) => l.error = r.err(),
                            (For::Chat, Ok(())) if l.said.is_empty() => said = Some(Err(nothing.into())),
                            (For::Chat, r) => said = Some(r.map(|_| hear::text(&std::mem::take(&mut l.said)))),
                        }
                    }
                }
            }
        }
        if let Some(d) = &l.download
            && let Ok(result) = d.done.try_recv()
        {
            if result.is_ok() {
                self.config.listen_model = d.ear.id.into();
                l.choose = false;
            }
            l.error = result.err();
            l.download = None;
            let _ = self.config.save(&self.paths.config);
        }
        // At the limit, what was said is written down rather than left out without a word.
        if l.recording.as_ref().is_some_and(|r| r.0.full()) {
            l.recorded(&self.config.listen_model);
        }
        if let Some((_, whom)) = l.recording.take_if(|r| r.0.lost()) {
            let e = "The microphone was disconnected.".to_string();
            if whom == For::Page { l.error = Some(e) } else { said = Some(Err(e)) }
        }
        match said {
            Some(Ok(text)) => {
                if !self.composer.is_empty() && !self.composer.ends_with(char::is_whitespace) {
                    self.composer.push(' ');
                }
                self.composer += &text;
                self.focus_composer = true;
            }
            Some(Err(e)) => self.toast(e),
            None => {}
        }
    }

    /// Writes down a sound or video file, on the Write down page.
    pub fn write_down(&mut self, path: PathBuf) {
        self.set_mode(Mode::Speech);
        self.writing_down = true;
        let ear = self.config.listen_model.clone();
        let l = self.listen();
        if hear::pick(&l.data, &ear).is_none() {
            l.error = Some("Choose a listening model first, then open the recording again.".into());
            return;
        }
        l.name = path.file_name().unwrap_or_default().to_string_lossy().into();
        l.start(Source::File(path), &ear, For::Page);
    }
}

/// The microphone beside the message box.
pub fn mic(app: &mut FleeceApp, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    let ear = app.config.listen_model.clone();
    if let Some(l) = &mut app.listen {
        if let Some((r, For::Chat)) = &l.recording {
            let (level, seconds) = (r.level(), r.seconds());
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
            ui.painter().circle_filled(rect.center(), 11.0 + 6.0 * level.sqrt(), kit::mix(p.view_bg, p.accent, 0.35));
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icons::CHECK, egui::FontId::proportional(16.0), p.fg);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Done talking"));
            let clicked = resp.on_hover_text("Done talking").clicked();
            // Second, so that another click where the microphone was keeps the words.
            if kit::icon_button(ui, icons::X, "Stop without using it").clicked() {
                l.recording = None;
                return;
            }
            ui.label(RichText::new(format!("Listening {}", crate::speech::clock(seconds))).color(p.muted));
            if clicked {
                l.recorded(&ear);
            }
            return;
        }
        if l.working.as_ref().is_some_and(|w| w.whom == For::Chat) {
            ui.add(egui::Spinner::new().size(18.0).color(p.muted));
            ui.label(RichText::new("Writing it down…").color(p.muted));
            return;
        }
    }
    if kit::icon_button(ui, icons::MICROPHONE, "Talk instead of typing. The recording stays on this computer\nand is forgotten as soon as it is written down.").clicked() {
        if hear::pick(&app.paths.data, &ear).is_none() {
            app.set_mode(Mode::Speech);
            app.writing_down = true;
            app.toast("Talking needs a listening model. Choose one here first.");
        } else if app.listen().working.is_some() {
            app.toast("Fleece is still writing down a recording in Speech.");
        } else if let Err(e) = app.listen().record(For::Chat) {
            app.toast(e);
        }
    }
}

// ---- the page --------------------------------------------------------------------------------

pub fn page(app: &mut FleeceApp, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    app.listen();
    let mut l = app.listen.take().expect("made");
    let ready = hear::pick(&l.data, &app.config.listen_model);
    egui::CentralPanel::default().frame(egui::Frame::new().fill(p.view_bg).inner_margin(Margin::symmetric(24, 16))).show(ui, |ui| match ready {
        Some(ear) if !l.choose => transcript(app, &mut l, ear, ui),
        _ => models(app, &mut l, ready.is_some(), ui),
    });
    app.listen = Some(l);
}

fn problem(l: &Listen, ui: &mut Ui) {
    if let Some(e) = &l.error {
        let dark = kit::palette(ui.ctx()).dark;
        ui.add(egui::Label::new(RichText::new(e).color(if dark { Color32::from_rgb(0xf0, 0x8a, 0x7a) } else { Color32::from_rgb(0xb4, 0x3a, 0x2c) })).wrap());
    }
}

fn models(app: &mut FleeceApp, l: &mut Listen, back: bool, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    ui.add_space((ui.available_height() / 2.0 - 230.0).max(10.0));
    ui.vertical_centered(|ui| {
        ui.set_max_width(560.0);
        ui.label(RichText::new(icons::MICROPHONE).size(54.0).color(p.accent));
        ui.add_space(6.0);
        ui.label(kit::display("Turn speech into words", 28.0));
        ui.add_space(6.0);
        ui.label(RichText::new("Write down a recording or a video, or talk to Fleece in Chat instead of typing. It runs on this computer. Recordings are never sent anywhere, and Fleece doesn't keep them.").size(15.0).color(p.muted));
        ui.add_space(16.0);
        let offline = fleece_net::offline();
        for ear in EARS {
            egui::Frame::new().fill(kit::mix(p.view_bg, p.fg, 0.05)).corner_radius(CornerRadius::same(12)).inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| {
                ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 44.0), Layout::right_to_left(Align::Center), |ui| {
                    let size = ear.size() / 1_000_000;
                    if let Some(d) = l.download.as_ref().filter(|d| d.ear.id == ear.id) {
                        if ui.button("Stop").clicked() {
                            d.progress.stop.store(true, Ordering::Relaxed);
                        }
                        let done = d.progress.done.load(Ordering::Relaxed);
                        kit::progress_ring(ui, Some(done as f32 / ear.size() as f32), "Downloading");
                        ui.label(if d.progress.checking.load(Ordering::Relaxed) { "Checking…".to_string() } else { format!("{} of {size} MB", done / 1_000_000) });
                    } else if ear.installed(&l.data) {
                        if ui.button("Remove").on_hover_text(format!("Frees {size} MB. You can download it again.")).clicked() {
                            l.stop();
                            l.error = ear.remove(&l.data).err().map(|e| format!("Couldn't remove it: {e}"));
                        }
                        if kit::suggested_button(ui, "Use").clicked() {
                            app.config.listen_model = ear.id.into();
                            app.save_config();
                            l.choose = false;
                        }
                    } else {
                        ui.add_enabled_ui(!offline && l.download.is_none(), |ui| {
                            if kit::suggested_button(ui, &format!("Download ({size} MB)")).clicked() {
                                l.start_download(ear);
                            }
                        });
                    }
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        ui.label(RichText::new(ear.name).family(crate::app::bold_family()));
                        ui.add(egui::Label::new(RichText::new(ear.note).size(12.5).color(p.muted)).wrap());
                    });
                });
            });
            ui.add_space(4.0);
        }
        if offline {
            ui.label(RichText::new("Offline mode is on. Turn it off at the top to download them.").color(p.muted));
        }
        problem(l, ui);
        ui.add_space(8.0);
        if back && ui.button("Back").clicked() {
            l.choose = false;
        }
        ui.label(RichText::new("English and many other languages. The models are Whisper, under the Apache 2.0 license.").size(12.5).color(p.muted));
        ui.hyperlink_to(RichText::new("About the models").size(12.5).color(p.accent), hear::PAGE);
    });
}

fn transcript(app: &mut FleeceApp, l: &mut Listen, ear: &'static Ear, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    let recording = matches!(l.recording, Some((_, For::Page)));
    let working = l.working.as_ref().filter(|w| w.whom == For::Page).map(|w| w.along);
    ui.horizontal(|ui| {
        if recording {
            if kit::suggested_button(ui, &format!("{}  Finish", icons::STOP)).clicked() {
                l.recorded(ear.id);
            } else if ui.button("Cancel").clicked() {
                l.recording = None;
            }
        } else if working.is_some() {
            if ui.button(format!("{}  Stop", icons::STOP)).clicked() {
                l.stop();
            }
        } else {
            if kit::suggested_button(ui, &format!("{}  Open a recording", icons::FOLDER_OPEN)).on_hover_text("Sound or video. You can also drop a file on the window.").clicked()
                && let Some(path) = rfd::FileDialog::new().add_filter("Sound and video", sound::KINDS).pick_file()
            {
                l.name = path.file_name().unwrap_or_default().to_string_lossy().into();
                l.start(Source::File(path), ear.id, For::Page);
            }
            if ui.button(format!("{}  Record", icons::MICROPHONE)).on_hover_text("Use the microphone, up to 10 minutes").clicked()
                && let Err(e) = l.record(For::Page)
            {
                l.error = Some(e);
            }
        }
        if ui.add_enabled(!l.busy(), egui::Button::new(format!("{}  {}", ear.name, icons::CARET_DOWN))).on_hover_text("Choose the listening model").clicked() {
            l.choose = true;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if l.lines.is_empty() || working.is_some() {
                return;
            }
            let mut save = None;
            ui.menu_button(format!("{}  Save", icons::DOWNLOAD_SIMPLE), |ui| {
                for (label, kind) in [("Text", "txt"), ("Subtitles for a video", "srt")] {
                    if ui.button(label).clicked() {
                        save = Some(kind);
                        ui.close();
                    }
                }
            });
            if let Some(kind) = save {
                match save_as(l, kind) {
                    Some(Ok(said)) => app.toast(said),
                    Some(Err(e)) => l.error = Some(e),
                    None => {}
                }
            }
            if ui.button(format!("{}  Copy", icons::COPY)).clicked() {
                ui.ctx().copy_text(hear::text(&l.lines));
                app.toast("Copied");
            }
            if ui.button(format!("{}  Ask about it", icons::CHAT_CIRCLE)).on_hover_text("Adds the text to a message in Chat").clicked() {
                let text = hear::text(&l.lines);
                let cut = text.len() > fleece_core::files::MOST_TEXT;
                let text = if cut { text.chars().take(fleece_core::files::MOST_TEXT).collect() } else { text };
                app.attached.push(Attached { name: format!("{}.txt", stem(&l.name)), text, cut, ..Default::default() });
                app.set_mode(Mode::Chat);
                app.focus_composer = true;
            }
        });
    });
    ui.add_space(6.0);
    problem(l, ui);
    if let Some((r, For::Page)) = &l.recording {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(220.0, 8.0), Sense::hover());
            ui.painter().rect_filled(rect, CornerRadius::same(4), kit::mix(p.view_bg, p.fg, 0.1));
            let full = egui::Rect::from_min_size(rect.min, Vec2::new(rect.width() * r.level().sqrt(), 8.0));
            ui.painter().rect_filled(full, CornerRadius::same(4), p.accent);
            ui.label(RichText::new(format!("Listening {}", crate::speech::clock(r.seconds()))).color(p.muted));
        });
    }
    if let Some(along) = working {
        ui.horizontal(|ui| {
            kit::progress_ring(ui, Some(along), "Writing it down");
            ui.label(RichText::new(format!("Writing down {}", l.name)).color(p.muted));
        });
    }
    ui.add_space(6.0);
    if l.lines.is_empty() && !l.busy() {
        ui.add_space((ui.available_height() / 2.0 - 60.0).max(0.0));
        ui.vertical_centered(|ui| {
            ui.label(RichText::new(icons::FILE_AUDIO).size(44.0).color(p.muted));
            ui.label(RichText::new("Open a recording or a video, or drop one here, and read what was said.").size(15.0).color(p.muted));
        });
        return;
    }
    egui::ScrollArea::vertical().auto_shrink([false, false]).stick_to_bottom(working.is_some()).show(ui, |ui| {
        ui.style_mut().interaction.selectable_labels = true;
        for line in &l.lines {
            ui.horizontal_top(|ui| {
                ui.add_sized(Vec2::new(58.0, 22.0), egui::Label::new(RichText::new(crate::speech::clock(line.from)).monospace().color(p.muted)).selectable(false));
                ui.add(egui::Label::new(RichText::new(&line.text).size(16.0)).wrap());
            });
            ui.add_space(4.0);
        }
    });
}

fn stem(name: &str) -> String {
    std::path::Path::new(name).file_stem().map_or("Recording".into(), |s| s.to_string_lossy().into())
}

/// Saves the text or subtitles. Gives back what to say about it.
fn save_as(l: &Listen, kind: &str) -> Option<Result<String, String>> {
    let mut path = rfd::FileDialog::new().add_filter(if kind == "srt" { "Subtitles" } else { "Text" }, &[kind]).set_file_name(format!("{}.{kind}", stem(&l.name))).save_file()?;
    if path.extension().is_none() {
        path.set_extension(kind);
    }
    let text = if kind == "srt" { hear::subtitles(&l.lines) } else { hear::text(&l.lines) };
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
    Some(std::fs::write(&path, text).map(|_| format!("Saved {name}")).map_err(|e| format!("Couldn't save it: {e}")))
}
