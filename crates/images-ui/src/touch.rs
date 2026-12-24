//! Touching up a picture: painting over a spot to draw it again, and making a picture larger.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use egui::{Color32, ColorImage, Rect, RichText, Sense, Stroke as Line, TextureHandle, TextureOptions, Ui, pos2, vec2};
use images_core::engine::{Request, Step};
use images_core::store::Picture;
use images_core::touch::{self, Stroke};
use images_core::{model, random_u64, safety};
use sedge_kit::{self as kit, icons};

use crate::app::{App, Running};
use crate::view;
use crate::worker::{Command, Job, Touch, What};

#[derive(Clone, Copy, PartialEq)]
pub enum Way {
    /// Draw something else there.
    Change,
    /// Carry on what is around it.
    Remove,
    /// Draw the same thing better.
    Tidy,
}

/// The spot being painted, and what should go there.
pub struct Fixing {
    /// The picture it is for.
    pub id: u64,
    pub strokes: Vec<Stroke>,
    /// The brush, as a part of the picture's width.
    pub brush: f32,
    /// What should be there. Kept in memory only.
    pub words: String,
    pub way: Way,
    /// The painted spot as laid over the picture, and how many points it was made from.
    shown: Option<(usize, TextureHandle)>,
}

const TIDY: f32 = 0.45;
const CHANGE: f32 = 0.95;

impl App {
    /// Starts or stops painting on the picture being shown.
    pub fn toggle_fix(&mut self) {
        let Some(id) = self.current().map(|p| p.id) else { return };
        self.fixing = match self.fixing.take() {
            Some(f) if f.id == id => None,
            _ => Some(Fixing { id, strokes: vec![], brush: 0.08, words: String::new(), way: Way::Change, shown: None }),
        };
    }

    /// Whether the picture being shown is the one being painted on.
    pub fn is_fixing(&self) -> bool {
        self.fixing.as_ref().is_some_and(|f| self.current().is_some_and(|p| p.id == f.id))
    }

    pub fn open_own(&mut self) {
        if let Some(file) = rfd::FileDialog::new().add_filter("Picture", &["png", "jpg", "jpeg", "webp"]).pick_file() {
            self.open_picture(&file);
        }
    }

    /// Shows a picture of the user's own, to fix or enlarge. The file itself is never changed.
    pub fn open_picture(&mut self, file: &std::path::Path) {
        match touch::open(file) {
            Ok((png, width, height)) => {
                self.history.add(Picture {
                    id: random_u64(),
                    png: Arc::new(png),
                    saved: Some(file.to_path_buf()),
                    prompt: String::new(),
                    negative: String::new(),
                    width,
                    height,
                    steps: 0,
                    guidance: 0.0,
                    seed: random_u64() % 1_000_000_000,
                    added: true,
                });
                self.selected = 0;
                self.fixing = None;
                self.error = None;
            }
            Err(why) => self.error = Some(why),
        }
    }

    pub fn fix(&mut self) {
        let Some(picture) = self.current().cloned().filter(|_| self.is_fixing()) else { return };
        let Some(f) = &self.fixing else { return };
        if !self.can_fix() {
            return;
        }
        if f.way == Way::Remove {
            let what = What::Remove(f.strokes.clone());
            self.touch_up(picture, what);
            return;
        }
        let words = f.words.trim();
        let safe = self.config.safe_for_work || picture.added;
        if let Some(why) = safety::refuse(words, safe) {
            self.error = Some(if picture.added && !self.config.safe_for_work && safety::refuse(words, false).is_none() {
                "Sexual pictures can't be made from a picture you add.".into()
            } else {
                why.into()
            });
            return;
        }
        let prompt = match words {
            "" if picture.prompt.is_empty() => "clear natural detail",
            "" => picture.prompt.as_str(),
            _ => words,
        };
        let negative = if safe { safety::SAFE_NEGATIVE } else { "" };
        let how = self.image_settings();
        let req = Request {
            prompt: prompt.into(),
            negative: negative.into(),
            width: 1024,
            height: 1024,
            enlarge: None,
            steps: how.steps[self.config.quality],
            guidance: how.guidance.unwrap_or(self.config.guidance),
            seed: random_u64() % 1_000_000_000,
            start_from: None,
            only: None,
            sampler: how.sampler,
            scheduler: how.scheduler,
            matching: None,
            mend_faces: 0,
        };
        let what = What::Fix { strokes: f.strokes.clone(), req, change: if f.way == Way::Tidy { TIDY } else { CHANGE } };
        self.touch_up(picture, what);
    }

    /// Test mode: "x y width words" paints one dab and fixes it.
    pub fn try_fix(&mut self, how: &str) {
        let mut parts = how.splitn(4, ' ');
        let mut n = || parts.next().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.1);
        let stroke = Stroke { points: vec![(n(), n())], width: n() };
        let words = parts.next().unwrap_or_default().to_string();
        self.fixing = None;
        self.toggle_fix();
        if let Some(f) = &mut self.fixing {
            f.way = if words.is_empty() { Way::Remove } else { Way::Change };
            (f.strokes, f.words) = (vec![stroke], words);
        }
        self.fix();
    }

    /// Whether an add-on is here.
    fn have(&self, id: &str) -> bool {
        model::pack(id).is_some_and(|p| p.installed(&self.paths.data))
    }

    /// Whether there is enough to go on: a painted spot, and what to do with it.
    fn can_fix(&self) -> bool {
        self.fixing.as_ref().is_some_and(|f| {
            !f.strokes.is_empty()
                && match f.way {
                    Way::Change => !f.words.trim().is_empty(),
                    Way::Remove => self.have(model::REMOVER),
                    Way::Tidy => true,
                }
        })
    }

    pub fn enlarge(&mut self, times: u32) {
        if let Some(picture) = self.current().cloned() {
            self.touch_up(picture, What::Enlarge(times));
        }
    }

    fn touch_up(&mut self, picture: Picture, what: What) {
        if self.running.is_some() || self.batch.writing.is_some() {
            return;
        }
        let Some(model) = self.find_model() else {
            self.model = None;
            return;
        };
        self.error = None;
        let cancel = Arc::new(AtomicBool::new(false));
        self.running = Some(Running { cancel: cancel.clone(), started: Instant::now(), count: 1, made: 0, step: Step::default(), loading: false, rows: None });
        let job = Job {
            model,
            lean: self.config.always_save_memory,
            requests: vec![],
            touch: Some(Touch { picture, what }),
            cancel,
            batch: false,
            unload_ai: self.host_model.clone(),
        };
        let _ = self.worker.send(Command::Make(job));
    }
}

/// The two buttons under a picture.
pub fn buttons(app: &mut App, ui: &mut Ui, picture: &Picture) {
    let free = app.running.is_none();
    let button = |icon, name| egui::Button::new(format!("{icon}  {name}")).frame(false);
    if ui.add_enabled(free, button(icons::PAINT_BRUSH, "Fix part")).on_hover_text("Paint over a spot to change it or take it away").clicked() {
        app.toggle_fix();
    }
    ui.add_space(8.0);
    let larger = ui.add_enabled(free, button(icons::ARROWS_OUT, "Enlarge")).on_hover_text("Make it larger and sharper");
    egui::Popup::menu(&larger).show(|ui| {
        ui.set_min_width(210.0);
        if !app.have(model::SHARPER) {
            let size = model::pack(model::SHARPER).map_or(0, model::Pack::size);
            if app.download.is_some() {
                view::progress(app, ui);
                return;
            }
            ui.label("This needs a small add-on.");
            if ui.button(format!("{}  Download it ({})", icons::DOWNLOAD_SIMPLE, view::gb(size))).clicked() {
                app.start_download(vec![model::SHARPER]);
            }
            return;
        }
        for times in [2, 4] {
            let label = format!("{times} times · {} × {}", picture.width * times, picture.height * times);
            let fits = touch::room(picture.width, picture.height, times);
            if ui.add_enabled(fits, egui::Button::new(label)).on_disabled_hover_text("Too large a picture for this").clicked() {
                app.enlarge(times);
            }
        }
    });
    ui.add_space(8.0);
}

/// Painting on the picture, shown at `rect`.
pub fn paint(app: &mut App, ui: &mut Ui, rect: Rect) {
    let busy = app.running.is_some();
    let Some(f) = &mut app.fixing else { return };
    let resp = ui.interact(rect, ui.scope_id().with("paint"), if busy { Sense::hover() } else { Sense::click_and_drag() });
    let place = |at: egui::Pos2| ((at.x - rect.left()) / rect.width(), (at.y - rect.top()) / rect.width());
    if !busy && let Some(at) = resp.interact_pointer_pos() {
        let pressed = ui.input(|i| i.pointer.primary_pressed());
        if pressed || f.strokes.is_empty() && resp.dragged() {
            f.strokes.push(Stroke { points: vec![place(at)], width: f.brush });
        } else if resp.dragged()
            && let Some(s) = f.strokes.last_mut()
            && s.points.last() != Some(&place(at))
        {
            s.points.push(place(at));
        }
    }
    let count = f.strokes.iter().map(|s| s.points.len()).sum::<usize>();
    let accent = kit::palette(ui.ctx()).accent_bg;
    if count > 0 && f.shown.as_ref().is_none_or(|s| s.0 != count) {
        let width = 512;
        let mask = touch::mask(&f.strokes, width, ((width as f32 * rect.height() / rect.width()) as u32).max(1));
        let over = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 150);
        let dots = mask.pixels().map(|p| if p.0[0] > 0 { over } else { Color32::TRANSPARENT }).collect();
        let image = ColorImage::new([mask.width() as usize, mask.height() as usize], dots);
        f.shown = Some((count, ui.ctx().load_texture("painted", image, TextureOptions::LINEAR)));
    }
    if count > 0 && let Some((_, t)) = &f.shown {
        ui.painter().image(t.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }
    if !busy && let Some(at) = resp.hover_pos() {
        let r = f.brush * rect.width() / 2.0;
        let painter = ui.painter().with_clip_rect(rect);
        painter.circle_stroke(at, r, Line::new(3.0, Color32::from_black_alpha(120)));
        painter.circle_stroke(at, r, Line::new(1.5, Color32::WHITE));
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
    }
}

/// Takes the place of the description box while painting.
pub fn bar(app: &mut App, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    if app.running.is_none() && !app.settings && !egui::Popup::is_any_open(ui.ctx()) && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.fixing = None;
        return;
    }
    view::error_line(ui, &mut app.error);
    view::bar_frame(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let (ready, remover) = (app.can_fix(), app.have(model::REMOVER));
        let Some(f) = &mut app.fixing else { return };
        ui.horizontal(|ui| {
            for (way, name, tip) in [
                (Way::Change, "Change it", "Draw something else there"),
                (Way::Remove, "Take it away", "Fill in what was behind it"),
                (Way::Tidy, "Tidy it up", "Keep what is there and draw it better"),
            ] {
                if ui.add(egui::Button::new(name).selected(f.way == way)).on_hover_text(tip).clicked() {
                    f.way = way;
                }
            }
            ui.add_space(8.0);
            ui.label(RichText::new("Brush").size(12.5));
            ui.spacing_mut().slider_width = 110.0;
            kit::slider(ui, egui::Slider::new(&mut f.brush, 0.02..=0.3).show_value(false));
            if ui.add_enabled(!f.strokes.is_empty(), egui::Button::new("Undo")).on_hover_text("Take back the last line").clicked() {
                f.strokes.pop();
                f.shown = None;
            }
            ui.label(RichText::new(if f.strokes.is_empty() { "Paint over the part to fix." } else { "Everything you don't paint stays exactly as it is." }).size(12.5).color(p.muted));
        });
        ui.separator();
        let mut get = false;
        if f.way == Way::Remove {
            ui.horizontal(|ui| {
                if remover {
                    ui.label(RichText::new("Paint over all of it, its edge and its shadow too. Smaller things come out best.").color(p.muted));
                } else if app.download.is_none() {
                    let size = model::pack(model::REMOVER).map_or(0, model::Pack::size);
                    ui.label("This needs a small add-on.");
                    get = ui.button(format!("{}  Download it ({})", icons::DOWNLOAD_SIMPLE, view::gb(size))).clicked();
                }
            });
            if !remover && app.download.is_some() {
                view::progress(app, ui);
            }
        } else {
            let hint = if f.way == Way::Change { "What should be there?" } else { "What is it? You can leave this empty" };
            ui.add(egui::TextEdit::singleline(&mut f.words).hint_text(hint).frame(egui::Frame::NONE).desired_width(f32::INFINITY));
        }
        if get {
            app.start_download(vec![model::REMOVER]);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| match &app.running {
            Some(r) => {
                let stopping = r.cancel.load(Ordering::Relaxed);
                if ui.add_enabled(!stopping, egui::Button::new(if stopping { "Stopping…" } else { "Stop" }).min_size(vec2(96.0, 32.0))).clicked() {
                    app.cancel();
                }
            }
            None => {
                if view::go_button(ui, format!("{}  Fix it", icons::PAINT_BRUSH), ready).on_hover_text("Ctrl+Enter").on_disabled_hover_text("Paint over the part to fix, and say what should be there").clicked() {
                    app.fix();
                }
                if ui.add(egui::Button::new("Cancel").min_size(vec2(80.0, 32.0))).clicked() {
                    app.fixing = None;
                }
            }
        });
    });
}
