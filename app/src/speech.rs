//! The Speech tab: words in, a natural voice out. What is typed and spoken is kept only while
//! Fleece is open, unless the person saves it.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use egui::{Align, Color32, CornerRadius, FontId, Layout, Margin, RichText, Sense, Stroke, Ui, Vec2};
use images_core::model::Progress;
use sedge_kit::{self as kit, icons};
use speech_core::play::{Player, Track};
use speech_core::speak::Speaker;
use speech_core::voices::{self, VOICES, Voice};

use crate::app::FleeceApp;

struct Say {
    text: String,
    voice: &'static Voice,
    speed: f32,
    track: Arc<Track>,
    cancel: Arc<AtomicBool>,
    token: u64,
}

enum Event {
    Along(u64, f32),
    Done(u64, Result<(), String>),
}

/// Speech being made.
struct Making {
    token: u64,
    along: f32,
    cancel: Arc<AtomicBool>,
    /// A voice's sample, not the person's text.
    sample: bool,
}

struct Download {
    progress: Arc<Progress>,
    done: Receiver<Result<(), String>>,
}

pub struct Speech {
    data: PathBuf,
    ready: bool,
    pub text: String,
    worker: Sender<Say>,
    events: Receiver<Event>,
    making: Option<Making>,
    token: u64,
    /// The person's speech, and what it was made from.
    track: Option<Arc<Track>>,
    made_from: (String, String, f32),
    sample: Option<Arc<Track>>,
    player: Player,
    download: Option<Download>,
    error: Option<String>,
    remove: bool,
}

impl Speech {
    pub fn new(ctx: egui::Context, data: PathBuf) -> Self {
        let (worker, jobs) = channel::<Say>();
        let (events_tx, events) = channel();
        let folder = data.clone();
        std::thread::spawn(move || work(ctx, folder, jobs, events_tx));
        Self {
            ready: voices::installed(&data),
            data,
            text: String::new(),
            worker,
            events,
            making: None,
            token: 0,
            track: None,
            made_from: Default::default(),
            sample: None,
            player: Player::default(),
            download: None,
            error: None,
            remove: false,
        }
    }

    pub fn busy(&self) -> bool {
        self.making.is_some() || self.download.is_some() || self.track.iter().chain(&self.sample).any(|t| t.playing())
    }

    pub fn poll(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Along(token, along) => {
                    if let Some(m) = self.making.as_mut().filter(|m| m.token == token) {
                        m.along = along;
                    }
                }
                Event::Done(token, result) => {
                    if self.making.take_if(|m| m.token == token).is_some() {
                        self.error = result.err();
                        if self.track.as_ref().is_some_and(|t| t.length() == 0.0) {
                            self.track = None;
                        }
                    }
                }
            }
        }
        if let Some(d) = &self.download
            && let Ok(result) = d.done.try_recv()
        {
            self.download = None;
            self.error = result.err();
            self.ready = voices::installed(&self.data);
        }
        // Nothing playing: other programs may have the speakers.
        if !self.track.iter().chain(&self.sample).any(|t| t.playing()) && self.making.is_none() {
            self.player.close();
        }
    }

    fn start_download(&mut self, ctx: &egui::Context) {
        let progress = Arc::new(Progress::default());
        let (tx, done) = channel();
        let (data, p, ctx) = (self.data.clone(), progress.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(voices::download(&data, &p));
            ctx.request_repaint();
        });
        self.error = None;
        self.download = Some(Download { progress, done });
    }

    fn stop(&mut self) {
        if let Some(m) = self.making.take() {
            m.cancel.store(true, Ordering::Relaxed);
        }
        for t in self.track.iter().chain(&self.sample) {
            t.pause();
            t.finish();
        }
    }

    fn say(&mut self, text: String, voice: &'static Voice, speed: f32, sample: bool) {
        self.stop();
        self.error = None;
        let track = Arc::new(Track::default());
        if let Err(e) = self.player.play(&track) {
            // It can still be made and saved without speakers.
            self.error = Some(e);
        }
        if sample {
            self.sample = Some(track.clone());
        } else {
            self.sample = None;
            self.made_from = (text.clone(), voice.id.into(), speed);
            self.track = Some(track.clone());
        }
        self.token += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.making = Some(Making { token: self.token, along: 0.0, cancel: cancel.clone(), sample });
        let _ = self.worker.send(Say { text, voice, speed, track, cancel, token: self.token });
    }

    pub fn speak(&mut self, voice: &str, speed: f32) {
        if self.ready && !self.text.trim().is_empty() {
            self.say(self.text.clone(), voices::find(voice), speed, false);
        }
    }

    /// Reads an answer from Chat aloud, leaving the person's own speech as it is. False when the
    /// voices aren't here yet.
    pub fn read_aloud(&mut self, text: String, voice: &str, speed: f32) -> bool {
        if self.ready {
            self.say(text, voices::find(voice), speed, true);
        }
        self.ready
    }

    pub fn reading(&self) -> bool {
        self.making.as_ref().is_some_and(|m| m.sample) || self.sample.as_ref().is_some_and(|t| t.playing())
    }

    pub fn stop_reading(&mut self) {
        if self.reading() {
            self.stop();
        }
    }

    pub fn shutdown(&mut self) {
        self.stop();
        self.player.close();
        if let Some(d) = &self.download {
            d.progress.stop.store(true, Ordering::Relaxed);
        }
    }

    /// Saves the speech. Gives back what to say about it.
    fn save(&self, mp3: bool) -> Option<Result<String, String>> {
        let samples = self.track.as_ref()?.samples();
        let kind = if mp3 { "mp3" } else { "wav" };
        let mut dialog = rfd::FileDialog::new().add_filter(kind.to_uppercase(), &[kind]).set_file_name(format!("speech.{kind}"));
        if let Some(dir) = dirs::audio_dir().or_else(dirs::home_dir) {
            dialog = dialog.set_directory(dir);
        }
        let mut path = dialog.save_file()?;
        if path.extension().is_none() {
            path.set_extension(kind);
        }
        let bytes = if mp3 { speech_core::save::mp3(&samples) } else { Ok(speech_core::save::wav(&samples)) };
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
        Some(bytes.and_then(|b| std::fs::write(&path, b).map_err(|e| format!("Couldn't save it: {e}"))).map(|_| format!("Saved {name}")))
    }
}

/// The thread that speaks. The voices are let go after two quiet minutes: they take most of a
/// gigabyte of memory.
fn work(ctx: egui::Context, data: PathBuf, jobs: Receiver<Say>, events: Sender<Event>) {
    let mut speaker: Option<Speaker> = None;
    loop {
        let job = match jobs.recv_timeout(Duration::from_secs(120)) {
            Ok(job) => job,
            Err(RecvTimeoutError::Timeout) => {
                speaker = None;
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if job.cancel.load(Ordering::Relaxed) {
            continue;
        }
        let result = match &mut speaker {
            Some(_) => Ok(()),
            None => Speaker::load(&data).map(|s| speaker = Some(s)),
        };
        let result = result.and_then(|_| {
            speaker.as_mut().expect("loaded").say(&job.text, job.voice, job.speed, &job.cancel, |sound, along| {
                // What comes after Stop isn't wanted.
                if !job.cancel.load(Ordering::Relaxed) {
                    job.track.add(&sound);
                    let _ = events.send(Event::Along(job.token, along));
                    ctx.request_repaint();
                }
            })
        });
        job.track.finish();
        let _ = events.send(Event::Done(job.token, result));
        ctx.request_repaint();
    }
}

pub fn clock(seconds: f32) -> String {
    format!("{}:{:02}", seconds as u32 / 60, seconds as u32 % 60)
}

// ---- the screen ------------------------------------------------------------------------------

pub fn window(app: &mut FleeceApp, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    egui::Panel::top("speech-header")
        .exact_size(48.0)
        .frame(egui::Frame::new().fill(p.header_bg).inner_margin(Margin::symmetric(10, 6)).stroke(Stroke::new(1.0, p.line)))
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.add_space(4.0);
                for (on, label, tip) in [(false, "Read aloud", "Words into speech"), (true, "Write down", "Speech into words")] {
                    let look = RichText::new(label).family(crate::app::bold_family());
                    if ui.add(egui::Button::selectable(app.writing_down == on, look).min_size(Vec2::new(0.0, 30.0))).on_hover_text(tip).clicked() {
                        app.writing_down = on;
                    }
                }
                crate::chat_view::header_end(app, ui, |_, _| {});
            });
        });
    if app.writing_down {
        crate::listen::page(app, ui);
        crate::chat_view::toast(app, ui);
        return;
    }
    let Some(mut speech) = app.speech.take() else { return };
    if speech.ready {
        voice_panel(app, &mut speech, ui);
        player_bar(app, &mut speech, ui);
        writing(app, &mut speech, ui);
    } else {
        egui::CentralPanel::default().frame(egui::Frame::new().fill(p.view_bg)).show(ui, |ui| set_up(&mut speech, ui));
    }
    app.speech = Some(speech);
    crate::chat_view::toast(app, ui);
}

fn problem(speech: &Speech, ui: &mut Ui) {
    if let Some(e) = &speech.error {
        let dark = kit::palette(ui.ctx()).dark;
        ui.add(egui::Label::new(RichText::new(e).color(if dark { Color32::from_rgb(0xf0, 0x8a, 0x7a) } else { Color32::from_rgb(0xb4, 0x3a, 0x2c) })).wrap());
    }
}

/// Before the voices are here.
fn set_up(speech: &mut Speech, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    ui.add_space((ui.available_height() / 2.0 - 190.0).max(20.0));
    ui.vertical_centered(|ui| {
        ui.set_max_width(460.0);
        ui.label(RichText::new(icons::WAVEFORM).size(54.0).color(p.accent));
        ui.add_space(6.0);
        ui.label(kit::display("Turn words into speech", 28.0));
        ui.add_space(6.0);
        ui.label(RichText::new(format!("Type or open some text and hear it in one of {} natural voices, then save it as a sound file. It runs on this computer, and what you type is never sent anywhere.", VOICES.len())).size(15.0).color(p.muted));
        ui.add_space(18.0);
        if let Some(d) = &speech.download {
            let done = d.progress.done.load(Ordering::Relaxed);
            let checking = d.progress.checking.load(Ordering::Relaxed);
            ui.horizontal(|ui| {
                ui.add_space((ui.available_width() - 250.0) / 2.0);
                kit::progress_ring(ui, Some(done as f32 / voices::SIZE as f32), "Downloading the voices");
                ui.label(if checking { "Checking the files…".to_string() } else { format!("{} of {} MB", done / 1_000_000, voices::SIZE / 1_000_000) });
                if ui.button("Stop").clicked() {
                    d.progress.stop.store(true, Ordering::Relaxed);
                }
            });
        } else {
            let offline = fleece_net::offline();
            ui.add_enabled_ui(!offline, |ui| {
                if kit::suggested_button(ui, &format!("Download the voices ({} MB)", voices::SIZE / 1_000_000)).clicked() {
                    speech.start_download(ui.ctx());
                }
            });
            if offline {
                ui.add_space(4.0);
                ui.label(RichText::new("Offline mode is on. Turn it off at the top to download them.").color(p.muted));
            }
        }
        ui.add_space(10.0);
        problem(speech, ui);
        ui.add_space(10.0);
        ui.label(RichText::new("English, American and British. The voices are Kokoro's, under the Apache 2.0 license: the speech you make is yours to use, also in paid work.").size(12.5).color(p.muted));
        ui.hyperlink_to(RichText::new("About the voices").size(12.5).color(p.accent), voices::PAGE);
    });
}

fn voice_panel(app: &mut FleeceApp, speech: &mut Speech, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    egui::Panel::right("speech-voices")
        .exact_size(300.0)
        .resizable(false)
        .frame(egui::Frame::new().fill(p.sidebar_bg).inner_margin(Margin::symmetric(12, 12)).stroke(Stroke::new(1.0, p.line)))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(kit::display("Speed", 16.5));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(format!("{:.2}×", app.config.speech_speed)).color(p.muted));
                    if app.config.speech_speed != 1.0 && ui.small_button("Reset").clicked() {
                        app.config.speech_speed = 1.0;
                        app.save_config();
                    }
                });
            });
            ui.spacing_mut().slider_width = ui.available_width();
            let r = kit::slider(ui, egui::Slider::new(&mut app.config.speech_speed, 0.5..=2.0).step_by(0.05).show_value(false));
            if r.drag_stopped() || r.changed() && !r.dragged() {
                app.save_config();
            }
            ui.add_space(12.0);
            let avail = ui.available_height() - 26.0;
            egui::ScrollArea::vertical().max_height(avail).auto_shrink([false, false]).show(ui, |ui| {
                for (british, label) in [(false, "American"), (true, "British")] {
                    ui.label(kit::display(label, 16.5));
                    ui.add_space(4.0);
                    for v in VOICES.iter().filter(|v| v.british == british) {
                        voice_row(app, speech, ui, v);
                    }
                    ui.add_space(10.0);
                }
            });
            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                if ui.add(egui::Label::new(RichText::new(format!("Remove the voices ({} MB)", voices::SIZE / 1_000_000)).size(12.0).color(p.muted)).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    speech.remove = true;
                }
            });
        });
    if speech.remove {
        match crate::dialogs::modal(ui.ctx(), "remove-voices", "Remove the voices?", "They are deleted from this computer. You can download them again later. Sound files you saved stay.", &[("Cancel", false), ("Remove", true)]) {
            Some(1) => {
                speech.stop();
                speech.remove = false;
                speech.track = None;
                speech.error = voices::remove(&speech.data).err().map(|e| format!("Couldn't remove them: {e}"));
                speech.ready = voices::installed(&speech.data);
            }
            Some(_) => speech.remove = false,
            None => {}
        }
    }
}

fn voice_row(app: &mut FleeceApp, speech: &mut Speech, ui: &mut Ui, v: &'static Voice) {
    let p = kit::palette(ui.ctx());
    let on = voices::find(&app.config.speech_voice).id == v.id;
    let (rect, row) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 46.0), Sense::click());
    if on || row.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(10), if on { kit::mix(p.sidebar_bg, p.accent_bg, 0.45) } else { p.hover });
    }
    ui.painter().text(rect.left_top() + Vec2::new(12.0, 6.0), egui::Align2::LEFT_TOP, v.name, FontId::new(14.5, crate::app::bold_family()), p.fg);
    ui.painter().text(rect.left_bottom() + Vec2::new(12.0, -6.0), egui::Align2::LEFT_BOTTOM, v.note, FontId::proportional(12.5), if on { p.fg } else { p.muted });
    let b = egui::Rect::from_center_size(rect.right_center() - Vec2::new(24.0, 0.0), Vec2::splat(30.0));
    let hear = ui.interact(b, ui.scope_id().with(("hear", v.id)), Sense::click()).on_hover_text(format!("Hear {}", v.name));
    if hear.hovered() {
        ui.painter().circle_filled(b.center(), 15.0, kit::mix(p.sidebar_bg, p.fg, 0.18));
    }
    ui.painter().text(b.center(), egui::Align2::CENTER_CENTER, icons::SPEAKER_HIGH, FontId::proportional(16.0), if on { p.fg } else { p.muted });
    row.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, format!("{}, {}", v.name, v.note)));
    if hear.clicked() {
        speech.say(format!("Hello, I'm {}. This is how I sound.", v.name), v, app.config.speech_speed, true);
    } else if row.clicked() && !on {
        app.config.speech_voice = v.id.into();
        app.save_config();
    }
}

fn player_bar(app: &mut FleeceApp, speech: &mut Speech, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    egui::Panel::bottom("speech-player")
        .exact_size(74.0)
        .frame(egui::Frame::new().fill(p.view_bg).inner_margin(Margin::symmetric(18, 14)).stroke(Stroke::new(1.0, p.line)))
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                let making = speech.making.as_ref().is_some_and(|m| !m.sample);
                let current = (speech.text.clone(), voices::find(&app.config.speech_voice).id.to_string(), app.config.speech_speed);
                let fresh = speech.track.is_some() && speech.made_from == current;
                // Speak makes it; once made, the round button plays it.
                if making {
                    if ui.add_sized(Vec2::new(110.0, 40.0), egui::Button::new(format!("{}  Stop", icons::STOP))).clicked() {
                        speech.stop();
                    }
                } else if !fresh {
                    ui.add_enabled_ui(!speech.text.trim().is_empty(), |ui| {
                        if kit::suggested_button(ui, &format!("{}  Speak", icons::WAVEFORM)).on_hover_text("Ctrl+Enter").clicked() {
                            speech.speak(&current.1, current.2);
                        }
                    });
                }
                let Some(track) = speech.track.clone() else {
                    ui.label(RichText::new("Your speech appears here.").color(p.muted));
                    return;
                };
                let playing = track.playing();
                if kit::accent_button(ui, if playing { icons::PAUSE } else { icons::PLAY }, if playing { "Pause" } else { "Play" }, 40.0).clicked() {
                    if playing {
                        track.pause();
                    } else if let Err(e) = speech.player.play(&track) {
                        speech.error = Some(e);
                    }
                }
                ui.label(RichText::new(clock(track.position())).monospace());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_enabled_ui(track.whole() && track.length() > 0.0, |ui| {
                        let mut kind = None;
                        ui.menu_button(format!("{}  Save", icons::DOWNLOAD_SIMPLE), |ui| {
                            if ui.button("MP3, small and plays anywhere").clicked() {
                                kind = Some(true);
                                ui.close();
                            }
                            if ui.button("WAV, best quality for editing").clicked() {
                                kind = Some(false);
                                ui.close();
                            }
                        });
                        match kind.and_then(|mp3| speech.save(mp3)) {
                            Some(Ok(said)) => app.toast(said),
                            Some(Err(e)) => speech.error = Some(e),
                            None => {}
                        }
                    });
                    let length = match &speech.making {
                        Some(m) if !m.sample => format!("making it… {:.0}%", m.along * 100.0),
                        _ => clock(track.length()),
                    };
                    ui.label(RichText::new(length).monospace());
                    let mut at = track.position();
                    ui.spacing_mut().slider_width = (ui.available_width() - 12.0).max(40.0);
                    if kit::slider(ui, egui::Slider::new(&mut at, 0.0..=track.length().max(0.01)).show_value(false).trailing_fill(true)).changed() {
                        track.seek(at);
                    }
                });
            });
        });
}

fn writing(app: &mut FleeceApp, speech: &mut Speech, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    let id = egui::Id::unique("speech-text");
    if ui.ctx().memory(|m| m.has_focus(id)) && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter)) {
        speech.speak(&app.config.speech_voice.clone(), app.config.speech_speed);
    }
    egui::CentralPanel::default().frame(egui::Frame::new().fill(p.view_bg).inner_margin(Margin::symmetric(24, 16))).show(ui, |ui| {
        ui.horizontal(|ui| {
            if ui.button(format!("{}  Open a file", icons::FOLDER_OPEN)).on_hover_text("Text, PDF or Word").clicked()
                && let Some(path) = rfd::FileDialog::new().add_filter("Documents", fleece_core::files::DOCUMENTS).pick_file()
            {
                match fleece_core::files::read(&path) {
                    Ok(f) if !f.is_picture() => {
                        if f.cut {
                            app.toast("That file is long, so only its first part was opened.");
                        }
                        speech.text = f.text;
                    }
                    Ok(_) => speech.error = Some("That's a picture. Open a file with text in it.".into()),
                    Err(e) => speech.error = Some(e),
                }
            }
            if !speech.text.is_empty() && ui.button("Clear").clicked() {
                speech.text.clear();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let words = speech.text.split_whitespace().count();
                if words > 0 {
                    let seconds = words as f32 / 2.7 / app.config.speech_speed;
                    ui.label(RichText::new(format!("{words} {}, about {}", if words == 1 { "word" } else { "words" }, clock(seconds.max(1.0)))).color(p.muted));
                }
            });
        });
        problem(speech, ui);
        ui.add_space(8.0);
        let height = ui.available_height();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.add_sized(
                Vec2::new(ui.available_width(), height),
                egui::TextEdit::multiline(&mut speech.text).id(id).hint_text("Type or paste what you'd like to hear…").frame(egui::Frame::NONE).font(FontId::proportional(17.0)).desired_width(f32::INFINITY),
            );
        });
    });
}
