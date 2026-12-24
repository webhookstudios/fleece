//! The window: the description on the left, the picture in the middle, earlier ones below.

use std::sync::atomic::Ordering;

use egui::{Color32, CornerRadius, Margin, Rect, RichText, Sense, Stroke, Ui, Vec2, vec2};
use images_core::model;
use images_core::store::STYLES;
use sedge_kit::{self as kit, icons};

use crate::app::{App, QUALITIES, RATIOS, SHAPES, SIZES, pixels, Tab, Use};

pub const SIDE: f32 = 236.0;

/// Everything under the header: the setup screen, or the Create or Batch tab.
pub fn body(app: &mut App, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    if !app.ready() {
        egui::CentralPanel::default().frame(egui::Frame::new().fill(p.view_bg)).show(ui, |ui| setup(app, ui));
        return;
    }
    if app.tab == Tab::Batch {
        crate::batch_view::show(app, ui);
        return;
    }
    egui::Panel::right("settings-side")
        .resizable(false)
        .exact_size(SIDE)
        .frame(egui::Frame::new().fill(p.sidebar_bg).inner_margin(Margin::same(16)))
        .show(ui, |ui| side(app, ui));
    egui::Panel::bottom("prompt-bar").show_separator_line(false).frame(egui::Frame::new().fill(p.view_bg).inner_margin(Margin { left: 16, right: 16, top: 0, bottom: 14 })).show(ui, |ui| prompt_bar(app, ui));
    if !app.history.items.is_empty() {
        egui::Panel::bottom("earlier").show_separator_line(false).frame(egui::Frame::new().fill(p.view_bg).inner_margin(Margin::symmetric(16, 8))).show(ui, |ui| earlier(app, ui));
    }
    egui::CentralPanel::default().frame(egui::Frame::new().fill(p.view_bg).inner_margin(Margin::same(16))).show(ui, |ui| stage(app, ui));
}

/// The Create and Batch switch, once set up.
pub fn tabs(app: &mut App, ui: &mut Ui) {
    if !app.ready() {
        return;
    }
    let p = kit::palette(ui.ctx());
    egui::Frame::new().fill(p.card_bg).corner_radius(CornerRadius::same(10)).inner_margin(Margin::same(3)).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        for (tab, name, tip) in [(Tab::Create, "Create", "One picture at a time"), (Tab::Batch, "Batch", "Many pictures from one request")] {
            if ui.add(egui::Button::new(name).selected(app.tab == tab).min_size(vec2(72.0, 26.0))).on_hover_text(tip).clicked() {
                app.tab = tab;
            }
        }
    });
}

/// The right end of a header, drawn right to left after the menu button: the model menu and
/// any short message.
pub fn header_extras(app: &mut App, ui: &mut Ui) {
    if app.ready() {
        model_menu(app, ui);
    }
    if let Some((text, _)) = &app.toast {
        ui.label(RichText::new(text).color(kit::palette(ui.ctx()).muted));
    }
}

/// Switches between the downloaded image models.
fn model_menu(app: &mut App, ui: &mut Ui) {
    let own = !app.config.model_path.is_empty();
    let using = model::current(&app.paths.data, &app.config.image_model).map(|p| p.id);
    let name = if own { "Your model file" } else { using.and_then(model::pack).map_or("No model", |p| p.name) };
    let mut pick = None;
    let free = app.running.is_none();
    ui.add_enabled_ui(free, |ui| {
        egui::ComboBox::from_id_salt("header-model").selected_text(format!("{}  {name}", icons::IMAGE)).show_ui(ui, |ui| {
            for pack in model::PACKS.iter().filter(|p| p.image.is_some() && p.installed(&app.paths.data)) {
                if ui.selectable_label(!own && using == Some(pack.id), pack.name).on_hover_text(pack.why).clicked() {
                    pick = Some(pack.id);
                }
            }
            ui.separator();
            if ui.button("Get more models…").clicked() {
                app.settings = true;
            }
        });
    });
    if let Some(id) = pick {
        app.use_model(id);
    }
}

pub(crate) fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(10.0);
    ui.label(RichText::new(text).size(12.5).color(kit::palette(ui.ctx()).muted));
}

/// A row of equal buttons, one of them on.
pub(crate) fn choice(ui: &mut Ui, names: &[(&str, String)], on: &mut usize) {
    let width = (ui.available_width() - 4.0 * (names.len() - 1) as f32) / names.len() as f32;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.spacing_mut().button_padding.x = 2.0;
        for (i, (name, tip)) in names.iter().enumerate() {
            let b = egui::Button::new(*name).selected(*on == i).min_size(vec2(width, 30.0));
            if ui.add(b).on_hover_text(tip).clicked() {
                *on = i;
            }
        }
    });
}

/// The settings changed often; the rest sit under "More options".
fn side(app: &mut App, ui: &mut Ui) {
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        shapes(app, ui);
        resolution(app, ui);
        better_faces(app, ui);
        heading(ui, "Style");
        style_menu(ui, "create-style", &mut app.config.create_style);
        quality(app, ui);
        heading(ui, "How many");
        let n: Vec<(&str, String)> = [("1", "One picture".to_string()), ("2", "Two".to_string()), ("3", "Three".to_string()), ("4", "Four".to_string())].into();
        let mut count = app.config.count as usize - 1;
        choice(ui, &n, &mut count);
        app.config.count = count as u32 + 1;
        ui.add_space(14.0);
        ui.separator();
        let arrow = if app.more { icons::CARET_DOWN } else { icons::CARET_RIGHT };
        if ui.add(egui::Button::new(format!("{arrow}  More options")).frame(false)).clicked() {
            app.more = !app.more;
        }
        if !app.more {
            return;
        }
        // Fast models only work near one value, so there is nothing to set.
        if app.image_settings().guidance.is_none() {
            heading(ui, "Stick to the words");
            ui.spacing_mut().slider_width = ui.available_width() - 56.0;
            kit::slider(ui, egui::Slider::new(&mut app.config.guidance, 1.0..=10.0).step_by(0.5).fixed_decimals(1))
                .on_hover_text("Higher follows the description more closely; lower is looser and more natural");
        }
        heading(ui, "Seed");
        ui.add(egui::TextEdit::singleline(&mut app.seed).hint_text("A new one each time").desired_width(f32::INFINITY))
            .on_hover_text("The same seed and words give the same picture");
    });
}

pub(crate) fn style_menu(ui: &mut Ui, id: &str, words: &mut String) -> bool {
    let name = STYLES.iter().find(|s| s.1 == words.as_str()).map_or("Your own", |s| s.0);
    let mut changed = false;
    egui::ComboBox::from_id_salt(id).width(ui.available_width()).height(420.0).selected_text(name).show_ui(ui, |ui| {
        for (name, style) in STYLES {
            if ui.selectable_label(words.as_str() == *style, *name).clicked() {
                *words = (*style).into();
                changed = true;
            }
        }
    });
    changed
}

/// Each shape drawn to its proportions.
pub(crate) fn shapes(app: &mut App, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    ui.label(RichText::new("Shape").size(12.5).color(p.muted));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let cell = (ui.available_width() - 16.0) / SHAPES.len() as f32;
        for (i, (name, w, h)) in SHAPES.iter().enumerate() {
            let (rect, resp) = ui.allocate_exact_size(vec2(cell, 54.0), Sense::click());
            let on = app.config.shape == i;
            let fill = if on { p.accent_bg.gamma_multiply(0.35) } else if resp.hovered() { p.hover } else { Color32::TRANSPARENT };
            ui.painter().rect_filled(rect, CornerRadius::same(7), fill);
            let scale = 26.0 / (*w.max(h) as f32);
            let shape = Rect::from_center_size(rect.center_top() + vec2(0.0, 19.0), vec2(*w as f32 * scale, *h as f32 * scale));
            let stroke = Stroke::new(if on { 2.0 } else { 1.5 }, if on { p.accent } else { p.muted });
            ui.painter().rect_stroke(shape, CornerRadius::same(3), stroke, egui::StrokeKind::Inside);
            ui.painter().text(rect.center_bottom() - vec2(0.0, 10.0), egui::Align2::CENTER_CENTER, RATIOS[i], egui::FontId::proportional(11.5), if on { p.fg } else { p.muted });
            if resp.on_hover_text(format!("{name} · {w} × {h}")).clicked() {
                app.config.shape = i;
            }
        }
    });
}

/// The sizes the chosen shape comes in.
pub(crate) fn resolution(app: &mut App, ui: &mut Ui) {
    heading(ui, "Resolution");
    let shape = app.config.shape;
    let name = |size: usize| {
        let (w, h) = pixels(shape, size);
        format!("{w} × {h}")
    };
    egui::ComboBox::from_id_salt("resolution").width(ui.available_width()).selected_text(name(app.config.size)).show_ui(ui, |ui| {
        for (i, (label, _)) in SIZES.iter().enumerate() {
            ui.selectable_value(&mut app.config.size, i, format!("{} · {label}", name(i)));
        }
    });
    if app.config.size > 0 {
        ui.label(RichText::new("More detail, but each picture takes several times longer.").size(12.0).color(kit::palette(ui.ctx()).muted));
    }
}

/// An on/off switch with its name beside it. Clicking the name works too.
pub(crate) fn switch(ui: &mut Ui, on: &mut bool, text: &str) -> bool {
    ui.horizontal(|ui| {
        let changed = kit::shared::toggle(ui, on).changed();
        if ui.add(egui::Label::new(text).sense(egui::Sense::click())).clicked() {
            *on = !*on;
            return true;
        }
        changed
    })
    .inner
}

/// How often small faces are drawn again, larger.
pub(crate) fn better_faces(app: &mut App, ui: &mut Ui) {
    heading(ui, "Better faces");
    let options = [("Off", "Leave faces as they are".to_string()), ("On", "Draw small faces again up close".into()), ("Extra", "Then once more, closer, for finer eyes and mouths".into())];
    let mut pick = app.config.mend_faces.min(2) as usize;
    choice(ui, &options, &mut pick);
    app.config.mend_faces = pick as u8;
    let note = ["Faces stay as they were first drawn.", "Draws small faces again up close. Adds time for each face.", "Two passes for finer eyes and mouths. Takes twice as long for each face."][pick];
    ui.add(egui::Label::new(RichText::new(note).size(12.0).color(kit::palette(ui.ctx()).muted)).wrap());
}

pub(crate) fn quality(app: &mut App, ui: &mut Ui) {
    heading(ui, "Quality");
    let how = app.image_settings();
    let q: Vec<(&str, String)> = QUALITIES.iter().zip(how.steps).map(|(name, steps)| (*name, format!("{steps} steps"))).collect();
    choice(ui, &q, &mut app.config.quality);
}

/// The box at the foot of a tab that holds what you type.
pub(crate) fn bar_frame(ui: &Ui) -> egui::Frame {
    let p = kit::palette(ui.ctx());
    egui::Frame::new().fill(p.card_bg).stroke(Stroke::new(1.0, p.line)).corner_radius(CornerRadius::same(14)).inner_margin(Margin::symmetric(12, 10))
}

pub(crate) fn error_line(ui: &mut Ui, error: &mut Option<String>) {
    let Some(text) = error.clone() else { return };
    ui.horizontal_top(|ui| {
        if kit::icon_button(ui, icons::X, "Dismiss").clicked() {
            *error = None;
        }
        ui.add(egui::Label::new(RichText::new(text).size(12.5)).wrap().selectable(true));
    });
}

/// A main button in the accent color.
pub(crate) fn go_button(ui: &mut Ui, text: String, enabled: bool) -> egui::Response {
    let p = kit::palette(ui.ctx());
    let b = egui::Button::new(RichText::new(text).color(p.accent_fg).strong()).fill(p.accent_bg).min_size(vec2(96.0, 32.0));
    ui.add_enabled(enabled, b)
}

fn prompt_bar(app: &mut App, ui: &mut Ui) {
    if app.is_fixing() {
        crate::touch::bar(app, ui);
        return;
    }
    if let Some(file) = ui.input(|i| i.raw.dropped_files.iter().find_map(|f| Some(f.path().to_path_buf()).filter(|p| p.is_file()))) {
        app.reference = Some(file);
    }
    error_line(ui, &mut app.error);
    bar_frame(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if app.reference.is_some() {
            reference(app, ui);
            ui.separator();
        }
        ui.add(egui::TextEdit::multiline(&mut app.config.prompt).hint_text("Describe a picture").frame(egui::Frame::NONE).desired_rows(2).desired_width(f32::INFINITY));
        if app.leave_out || !app.config.negative.is_empty() {
            ui.separator();
            ui.add(egui::TextEdit::singleline(&mut app.config.negative).hint_text("Leave out: text, watermark, blurry").frame(egui::Frame::NONE).desired_width(f32::INFINITY));
        }
        ui.horizontal(|ui| {
            if ui.add(egui::Button::new(format!("{}  Add a picture", icons::IMAGE)).frame(false)).on_hover_text("Start from a picture of your own; you can also drop one here").clicked()
                && let Some(file) = rfd::FileDialog::new().add_filter("Picture", &["png", "jpg", "jpeg", "webp"]).pick_file()
            {
                app.reference = Some(file);
            }
            ui.add_space(8.0);
            if ui.add(egui::Button::new(format!("{}  Leave out", icons::PROHIBIT)).frame(false)).on_hover_text("Things you don't want in the picture").clicked() {
                app.leave_out = !app.leave_out;
                if !app.leave_out {
                    app.config.negative.clear();
                }
            }
            ui.add_space(8.0);
            let own = egui::Button::new(format!("{}  Fix a picture", icons::PAINT_BRUSH)).frame(false);
            if ui.add_enabled(app.running.is_none(), own).on_hover_text("Open one of your own to fix part of it or make it larger.\nYour file is never changed. Use pictures of people only with their agreement.").clicked() {
                app.open_own();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| match &app.running {
                None => {
                    let can = !app.config.prompt.trim().is_empty();
                    if go_button(ui, format!("{}  Make", icons::SPARKLE), can).on_hover_text("Ctrl+Enter").on_disabled_hover_text("Describe a picture first").clicked() {
                        app.generate();
                    }
                }
                Some(r) if r.rows.is_some() => {
                    if ui.button("A batch is running").on_hover_text("Open the Batch tab").clicked() {
                        app.tab = Tab::Batch;
                    }
                }
                Some(r) => {
                    let stopping = r.cancel.load(Ordering::Relaxed);
                    if ui.add_enabled(!stopping, egui::Button::new(if stopping { "Stopping…" } else { "Stop" }).min_size(vec2(96.0, 32.0))).clicked() {
                        app.cancel();
                    }
                }
            });
        });
    });
}

/// The added picture and what it's used for.
fn reference(app: &mut App, ui: &mut Ui) {
    let Some(path) = app.reference.clone() else { return };
    ui.horizontal(|ui| {
        if ui.button(icons::X).on_hover_text("Stop using this picture").clicked() {
            app.reference = None;
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        ui.scope(|ui| {
            ui.set_max_width(150.0);
            ui.add(egui::Label::new(name).truncate());
        });
        ui.add_space(8.0);
        let uses = [
            (Use::Layout, "Layout", "Keep its shapes and colors"),
            (Use::Style, "Style", "Make something new that looks like it was done the same way"),
            (Use::Face, "Face", "Keep the person's face in a new scene"),
        ];
        for (to, name, tip) in uses {
            if ui.add(egui::Button::new(name).selected(app.reference_use == to)).on_hover_text(tip).clicked() {
                app.reference_use = to;
            }
        }
        ui.add_space(8.0);
        ui.label(RichText::new("Similarity").size(12.5));
        ui.spacing_mut().slider_width = (ui.available_width() - 56.0).clamp(60.0, 180.0);
        kit::slider(ui, egui::Slider::new(&mut app.similarity, 0.0..=100.0).step_by(5.0).fixed_decimals(0).suffix("%")).on_hover_text("How closely to follow the picture");
    });
    if app.reference_use != Use::Layout && !app.can_match() {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Needs the Face and style matching download, and a downloaded model.").size(12.5));
            if ui.button(format!("{}  Open Settings", icons::GEAR)).clicked() {
                app.settings = true;
            }
        });
    } else if app.reference_use == Use::Face {
        ui.label(RichText::new("Use a close-up of the face, and only of someone who has agreed.").size(12.5));
    }
}

/// Clickable starting points for an empty tab. Returns the one clicked.
pub(crate) fn examples(ui: &mut Ui, title: &str, ideas: &[&'static str]) -> Option<&'static str> {
    let p = kit::palette(ui.ctx());
    let mut picked = None;
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() / 2.0 - 40.0 - ideas.len() as f32 * 18.0).max(8.0));
        ui.label(kit::display(title, 22.0));
        ui.add_space(4.0);
        ui.label(RichText::new("Try one of these").size(12.5).color(p.muted));
        ui.add_space(6.0);
        for idea in ideas {
            let chip = egui::Button::new(*idea).fill(Color32::TRANSPARENT).stroke(Stroke::new(1.0, p.line)).corner_radius(CornerRadius::same(20)).min_size(vec2(0.0, 30.0));
            if ui.add(chip).clicked() {
                picked = Some(*idea);
            }
        }
    });
    picked
}

/// The big picture, or the progress of the one being made.
fn stage(app: &mut App, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    if let Some(r) = &app.running {
        let which = if r.count > 1 { format!("Picture {} of {} · ", (r.made + 1).min(r.count), r.count) } else { String::new() };
        let face = r.step.stage.starts_with("face");
        let larger = r.step.stage == "enlarging";
        let sampling = (r.step.stage == "sampling" || face || larger) && r.step.total > 0;
        let text = if r.loading {
            "Loading the model…".to_string()
        } else if face {
            format!("{which}Improving {}…", r.step.stage)
        } else if r.step.stage == "removing" {
            "Taking it away…".into()
        } else if larger {
            format!("Making it larger, part {} of {}…", r.step.done + 1, r.step.total)
        } else if sampling {
            format!("{which}Step {} of {}", r.step.done, r.step.total)
        } else if r.step.stage.contains("decod") {
            format!("{which}Finishing…")
        } else {
            format!("{which}Getting ready…")
        };
        let along = sampling.then(|| r.step.done as f32 / r.step.total as f32);
        let mut stop = false;
        ui.horizontal(|ui| {
            stop = kit::progress_ring(ui, along, "Stop").clicked();
            ui.label(text);
            ui.label(RichText::new(format!("{} s", r.started.elapsed().as_secs())).color(p.muted));
        });
        if stop {
            app.cancel();
        }
        ui.add_space(8.0);
    }
    let Some(picture) = app.current().cloned() else {
        if app.running.is_none()
            && let Some(idea) = examples(ui, "What would you like to see?", &["A lighthouse on a rocky shore at dawn", "A cozy reading corner with a warm lamp", "A red fox in a snowy forest"])
        {
            app.config.prompt = idea.into();
        }
        return;
    };
    egui::Panel::bottom("actions").show_separator_line(false).frame(egui::Frame::new().inner_margin(Margin { top: 8, ..Default::default() })).show(ui, |ui| {
        ui.horizontal(|ui| {
            if kit::icon_button(ui, icons::COPY, "Copy").clicked() {
                app.copy_current();
            }
            crate::touch::buttons(app, ui, &picture);
            if !picture.prompt.is_empty() && kit::icon_button(ui, icons::ARROW_COUNTER_CLOCKWISE, "Use these words and settings again").clicked() {
                app.reuse();
            }
            if kit::icon_button(ui, icons::TRASH, "Remove from the app").clicked() {
                app.discard_current();
            }
            let about = if picture.prompt.is_empty() { "your picture".into() } else { format!("seed {} · {}", picture.seed, picture.prompt) };
            ui.add(egui::Label::new(RichText::new(format!("{} × {} · {about}", picture.width, picture.height)).size(12.5).color(p.muted)).truncate());
        });
    });
    let area = ui.available_rect_before_wrap();
    match app.texture(picture.id, &picture.png, false) {
        Some(t) => {
            let s = t.resolution_vec2();
            let scale = (area.width() / s.x).min(area.height() / s.y).min(1.0);
            let rect = Rect::from_center_size(area.center(), s * scale);
            egui::Image::new(&t).corner_radius(CornerRadius::same(12)).paint_at(ui, rect);
            if app.is_fixing() {
                crate::touch::paint(app, ui, rect);
            } else if download_corner(ui, rect, 34.0, "main", picture.saved.is_some()) {
                app.save_history(app.selected);
            }
        }
        None => {
            ui.put(area, egui::Spinner::new());
        }
    }
}

fn earlier(app: &mut App, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    egui::ScrollArea::horizontal().auto_shrink([false, true]).show_viewport(ui, |ui, view| {
        const SIDE: f32 = 56.0;
        const STEP: f32 = SIDE + 8.0;
        let count = app.history.items.len();
        let (row, _) = ui.allocate_exact_size(vec2(count as f32 * STEP, SIDE + 6.0), Sense::hover());
        let first = (view.min.x / STEP).floor().max(0.0) as usize;
        let last = ((view.max.x / STEP).ceil() as usize).min(count);
        for i in first..last {
            let rect = Rect::from_min_size(row.min + vec2(i as f32 * STEP + 2.0, 2.0), Vec2::splat(SIDE));
            let resp = ui.interact(rect, ui.scope_id().with(("earlier", i)), Sense::click()).on_hover_text(&app.history.items[i].prompt);
            let picture = app.history.items[i].clone();
            ui.painter().rect_filled(rect, CornerRadius::same(8), p.card_bg);
            if let Some(t) = app.texture(picture.id, &picture.png, true) {
                // Cut to a square from the middle.
                let s = t.resolution_vec2();
                let cut = s.min_elem();
                let uv = Rect::from_center_size(egui::pos2(0.5, 0.5), vec2(cut / s.x, cut / s.y));
                egui::Image::new(&t).uv(uv).corner_radius(CornerRadius::same(8)).paint_at(ui, rect);
            }
            if i == app.selected || resp.hovered() {
                let stroke = if i == app.selected { Stroke::new(2.5, p.accent) } else { Stroke::new(1.5, p.muted) };
                ui.painter().rect_stroke(rect, CornerRadius::same(8), stroke, egui::StrokeKind::Outside);
            }
            if resp.clicked() {
                app.selected = i;
            }
            if download_corner(ui, rect, 24.0, i, picture.saved.is_some()) {
                app.save_history(i);
            }
        }
    });
}

/// A save button laid over the top right corner of a picture.
fn download_corner(ui: &mut Ui, picture: Rect, side: f32, id: impl std::hash::Hash + std::fmt::Debug, saved: bool) -> bool {
    let p = kit::palette(ui.ctx());
    let inset = if side > 30.0 { 10.0 } else { 3.0 };
    let rect = Rect::from_min_size(egui::pos2(picture.right() - side - inset, picture.top() + inset), Vec2::splat(side));
    let resp = ui.interact(rect, ui.scope_id().with(("download", id)), Sense::click());
    let resp = resp.on_hover_text(if saved { "Saved; save another copy" } else { "Save this picture" });
    // Dark on any picture, so it can always be seen.
    let fill = if resp.hovered() { p.accent_bg } else { Color32::from_black_alpha(170) };
    ui.painter().rect_filled(rect, CornerRadius::same(7), fill);
    let icon = if saved { icons::CHECK } else { icons::DOWNLOAD_SIMPLE };
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon, egui::FontId::proportional(side * 0.58), Color32::WHITE);
    resp.clicked()
}

/// First run: the model's license and rules, then download it or point at a copy.
fn setup(app: &mut App, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        let width = ui.available_width().min(640.0);
        let side = (ui.available_width() - width) / 2.0;
        ui.horizontal(|ui| {
            ui.add_space(side);
            ui.vertical(|ui| {
                ui.set_width(width);
                ui.add_space(24.0);
                kit::card(ui).inner_margin(Margin::same(24)).show(ui, |ui| setup_card(app, ui, p.muted));
                ui.add_space(24.0);
            });
        });
    });
}

fn setup_card(app: &mut App, ui: &mut Ui, muted: Color32) {
    let have = app.model.is_some();
    let engine = images_core::engine::DOWNLOAD.filter(|_| !app.engine);
    ui.label(kit::display(if have { "Before your first picture" } else { "Get started" }, 22.0));
    ui.add_space(4.0);
    if let Some(e) = engine {
        ui.label(format!("The image engine ({:.0} MB) is downloaded first, from stable-diffusion.cpp's releases on GitHub.", e.size as f64 / 1e6));
        ui.add_space(6.0);
    } else if !app.engine {
        ui.label("There is no image engine for this kind of computer yet.");
    }
    if have {
        ui.label("A model is ready on this computer. Its makers set rules for how it may be used.");
    } else {
        ui.label("Pictures are made on your computer, and your words never leave it. The models aren't part of the app: download the ones you want from their authors on Hugging Face.");
        ui.add_space(8.0);
        ui.label(RichText::new("Quick start (recommended)").strong());
        for pack in model::PACKS.iter().filter(|p| p.recommended) {
            ui.label(format!("•  {} ({}): {}", pack.name, gb(pack.size()), pack.why));
        }
    }
    ui.add_space(8.0);
    ui.label(RichText::new(format!("The image models are under the {} license. You agree not to use them to:", model::LICENSE_NAME)).strong());
    for rule in model::USE_RULES {
        ui.label(format!("•  {rule}"));
    }
    ui.add_space(4.0);
    ui.label(RichText::new("You are responsible for the pictures you make and how you use them. Use pictures of real people only with their agreement.").color(muted));
    ui.hyperlink_to("Read the license", model::LICENSE_URL);
    ui.add_space(8.0);
    if app.download.is_some() {
        progress(app, ui);
        return;
    }
    if let Some(error) = &app.error {
        ui.colored_label(kit::palette(ui.ctx()).accent, error);
    }
    switch(ui, &mut app.agreed, "I agree to these rules and the license");
    ui.add_space(8.0);
    ui.add_enabled_ui(app.agreed, |ui| {
        if have {
            if let Some(e) = engine {
                if kit::suggested_button(ui, &format!("Download the engine ({:.0} MB)", e.size as f64 / 1e6)).clicked() {
                    app.start_download(Vec::new());
                }
            } else if app.engine && kit::suggested_button(ui, "Start").clicked() {
                app.accept();
            }
            return;
        }
        let quick: Vec<&'static str> = model::PACKS.iter().filter(|p| p.recommended).map(|p| p.id).collect();
        let size = app.download_size(&quick);
        ui.horizontal(|ui| {
            if kit::suggested_button(ui, &format!("Quick start ({})", gb(size))).clicked() {
                app.start_download(quick);
            }
            if ui.button("Choose what to download…").clicked() {
                app.settings = true;
            }
            if ui.button("I already have a model file…").clicked() {
                app.pick_model();
            }
        });
    });
}

pub(crate) fn gb(bytes: u64) -> String {
    if bytes < 950_000_000 { format!("{:.0} MB", bytes as f64 / 1e6) } else { format!("{:.1} GB", bytes as f64 / 1e9) }
}

/// The running download, with a way to stop it.
pub(crate) fn progress(app: &mut App, ui: &mut Ui) {
    let Some(d) = &app.download else { return };
    let done = d.progress.done.load(Ordering::Relaxed);
    let checking = d.progress.checking.load(Ordering::Relaxed);
    let frac = if checking || d.total == 0 { None } else { Some(done as f32 / d.total as f32) };
    let (title, detail) = if checking { ("Checking the file…", String::new()) } else { ("Downloading…", format!("{} of {}", gb(done), gb(d.total))) };
    if download_ring(ui, frac, title, &detail) {
        d.progress.stop.store(true, Ordering::Relaxed);
    }
}

/// A download's ring, with what it is and how far along beside it. True when it was stopped.
pub(crate) fn download_ring(ui: &mut Ui, frac: Option<f32>, title: &str, detail: &str) -> bool {
    let muted = kit::palette(ui.ctx()).muted;
    ui.horizontal(|ui| {
        let stop = kit::progress_ring(ui, frac, "Stop the download").clicked();
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.add(egui::Label::new(title).truncate());
            let percent = frac.map(|f| format!("{:.0}%", (f.clamp(0.0, 1.0) * 100.0).floor()));
            let line = [percent.as_deref().unwrap_or(""), detail].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · ");
            if !line.is_empty() {
                ui.add(egui::Label::new(RichText::new(line).size(12.5).color(muted)).truncate());
            }
        });
        stop
    })
    .inner
}
