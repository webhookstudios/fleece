//! The Batch tab: the request and settings on the left, the list in the middle, and a chat
//! line under it for changing the list.

use std::sync::atomic::Ordering;

use egui::{CornerRadius, Margin, RichText, Ui, Vec2, vec2};
use images_core::ai;
use images_core::batch::{MOST, Status, count_in};
use sedge_kit::{self as kit, icons};

use crate::app::App;
use crate::view::{SIDE, bar_frame, download_ring, error_line, examples, gb, go_button, heading, quality, better_faces, resolution, shapes, style_menu};

pub fn show(app: &mut App, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    egui::Panel::right("batch-side")
        .resizable(false)
        .exact_size(SIDE)
        .frame(egui::Frame::new().fill(p.sidebar_bg).inner_margin(Margin::same(16)))
        .show(ui, |ui| side(app, ui));
    egui::Panel::bottom("batch-bar").show_separator_line(false).frame(egui::Frame::new().fill(p.view_bg).inner_margin(Margin { left: 16, right: 16, top: 0, bottom: 14 })).show(ui, |ui| bar(app, ui));
    egui::CentralPanel::default().frame(egui::Frame::new().fill(p.view_bg).inner_margin(Margin::same(16))).show(ui, |ui| list(app, ui));
}

fn busy(app: &App) -> bool {
    app.batch.writing.is_some() || app.running.is_some()
}

fn side(app: &mut App, ui: &mut Ui) {
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        shapes(app, ui);
        resolution(app, ui);
        better_faces(app, ui);
        heading(ui, "Style");
        if style_menu(ui, "batch-style", &mut app.config.style) {
            app.save_config();
        }
        quality(app, ui);
        heading(ui, "How many");
        ui.add(egui::DragValue::new(&mut app.batch.count).range(1..=MOST).suffix(" pictures"));
        heading(ui, "Written by a model on this computer");
        writer(app, ui);
        ui.add_space(14.0);
        ui.separator();
        let arrow = if app.more { icons::CARET_DOWN } else { icons::CARET_RIGHT };
        if ui.add(egui::Button::new(format!("{arrow}  More options")).frame(false)).clicked() {
            app.more = !app.more;
        }
        if app.more {
            heading(ui, "Words added to every picture");
            ui.add(egui::TextEdit::multiline(&mut app.config.style).hint_text("No added style").desired_rows(4).desired_width(f32::INFINITY));
        }
    });
}

/// The request, the chat for changing the list, and the main buttons.
fn bar(app: &mut App, ui: &mut Ui) {
    error_line(ui, &mut app.batch.error);
    bar_frame(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if !app.batch.list.items.is_empty() {
            chat(app, ui);
            ui.separator();
        }
        let r = ui.add(egui::TextEdit::multiline(&mut app.batch.list.brief).hint_text("What do you want? 50 stock photos: food, office, nature and people").frame(egui::Frame::NONE).desired_rows(2).desired_width(f32::INFINITY));
        if r.changed()
            && let Some(n) = count_in(&app.batch.list.brief)
        {
            app.batch.count = n;
        }
        ui.horizontal(|ui| {
            if ui.add_enabled(!busy(app), egui::Button::new(format!("{}  Import a list", icons::FILE_ARROW_UP)).frame(false)).on_hover_text("A text or CSV file of descriptions").clicked() {
                app.import_list();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| go(app, ui));
        });
    });
}

/// The one main button: write the list, then make it; or pause.
fn go(app: &mut App, ui: &mut Ui) {
    if let Some(r) = app.running.as_ref().filter(|r| r.rows.is_some()) {
        let stopping = r.cancel.load(Ordering::Relaxed);
        if ui.add_enabled(!stopping, egui::Button::new(if stopping { "Pausing…".to_string() } else { format!("{}  Pause", icons::PAUSE) }).min_size(vec2(96.0, 32.0))).clicked() {
            app.cancel();
        }
        return;
    }
    let n = app.batch.list.items.len();
    let left = n - app.batch.list.count(|s| *s == Status::Done);
    let can_write = !busy(app) && !app.batch.list.brief.trim().is_empty();
    if n == 0 {
        if go_button(ui, format!("{}  Write list", icons::SPARKLE), can_write).on_disabled_hover_text("Say what you want first").clicked() {
            app.write_list();
        }
        return;
    }
    let text = match left {
        0 => format!("{}  All made", icons::CHECK),
        _ => format!("{}  {} {left}", icons::PLAY, if left < n { "Make the other" } else { "Make all" }),
    };
    if go_button(ui, text, left > 0 && !busy(app)).clicked() {
        app.make_batch();
    }
    if ui.add_enabled(can_write, egui::Button::new("Write a new list")).on_hover_text("Replaces the list above").clicked() {
        app.write_list();
    }
}

/// The model on this computer that writes the list.
fn writer(app: &mut App, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    let model = app.ai_model();
    let label = ai::MODELS.iter().find(|m| m.0 == model).map_or(model.as_str(), |m| m.1);
    egui::ComboBox::from_id_salt("ai-model").width(ui.available_width()).selected_text(label).show_ui(ui, |ui| {
        for (id, name) in ai::MODELS {
            if ui.selectable_label(*id == model, *name).clicked() {
                app.config.ai_model = (*id).into();
                app.save_config();
            }
        }
        // Models this computer already has, such as ones downloaded in Fleece.
        let others: Vec<String> = match &app.batch.local {
            Some(Ok(have)) => have.iter().filter(|h| !ai::MODELS.iter().any(|m| m.0 == h.as_str())).cloned().collect(),
            _ => Vec::new(),
        };
        for id in others {
            if ui.selectable_label(id == model, id.as_str()).clicked() {
                app.config.ai_model = id;
                app.save_config();
            }
        }
    });
    if let Some(pull) = &app.batch.pull {
            let (done, total) = (pull.done.load(Ordering::Relaxed), pull.total.load(Ordering::Relaxed));
            let part = (total > 0).then(|| done as f32 / total as f32);
            let detail = if total > 0 { format!("{} of {}", gb(done), gb(total)) } else { String::new() };
            if download_ring(ui, part, &pull.model, &detail) {
                pull.stop.store(true, Ordering::Relaxed);
            }
            return;
        }
        match &app.batch.local {
            Some(Err(e)) => {
                ui.label(RichText::new(e.as_str()).small());
                ui.horizontal(|ui| {
                    ui.hyperlink_to("Get Ollama", "https://ollama.com/download");
                    if kit::icon_button(ui, icons::ARROWS_CLOCKWISE, "Look again").clicked() {
                        app.refresh_local();
                    }
                });
            }
            Some(Ok(have)) if !have.contains(&model) => {
                if ui.button(format!("{}  Download this model", icons::DOWNLOAD_SIMPLE)).clicked() {
                    app.pull_model();
                }
            }
            _ => {
                ui.label(RichText::new("Stays on this computer.").small().color(p.muted));
            }
    }
}

fn list(app: &mut App, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    if !app.batch.list.items.is_empty() {
    ui.horizontal(|ui| {
        let n = app.batch.list.items.len();
        let done = app.batch.list.count(|s| *s == Status::Done);
        ui.label(kit::display(format!("{n} picture{}", if n == 1 { "" } else { "s" }), 18.0));
        if done > 0 {
            ui.label(RichText::new(format!("{done} made")).color(p.muted));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let free = !busy(app);
            if app.batch.confirm_clear {
                if ui.button("Keep it").clicked() {
                    app.batch.confirm_clear = false;
                }
                if ui.button("Clear the list").on_hover_text("Unsaved pictures are lost").clicked() {
                    app.batch.confirm_clear = false;
                    app.clear_list();
                }
            } else if kit::icon_button_sized(ui, icons::TRASH, "Clear the list", 18.0, free && n > 0, None).clicked() {
                app.batch.confirm_clear = true;
            }
            let made = app.batch.list.items.iter().any(|i| i.picture.is_some());
            let all = egui::Button::new(format!("{}  Save all", icons::DOWNLOAD_SIMPLE));
            if ui.add_enabled(made, all).on_hover_text(if app.config.save_catalog { "Save every picture and a catalog.csv to a folder" } else { "Save every picture to a folder" }).on_disabled_hover_text("Nothing made yet").clicked() {
                app.save_all();
            }
            if made {
                let tip = "Also save a spreadsheet of the titles, descriptions, style and seeds. Off, your descriptions aren't written to disk.";
                ui.add_space(8.0);
                if kit::shared::toggle(ui, &mut app.config.save_catalog).on_hover_text(tip).changed() {
                    app.save_config();
                }
                ui.label("Add catalog.csv").on_hover_text(tip);
            }
        });
    });
    }
    if let Some(w) = &app.batch.writing {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(w.what.as_str());
            if ui.button("Stop").on_hover_text("Stops after the descriptions on their way").clicked() {
                w.stop.store(true, Ordering::Relaxed);
            }
        });
    }
    if let Some(r) = app.running.as_ref().filter(|r| r.rows.is_some()) {
        let within = if r.step.stage == "sampling" && r.step.total > 0 { r.step.done as f32 / r.step.total as f32 } else { 0.0 };
        let text = if r.loading { "Loading the model…".to_string() } else { format!("Picture {} of {}", (r.made + 1).min(r.count), r.count) };
        let along = (!r.loading).then_some((r.made as f32 + within) / r.count as f32);
        let mut stop = false;
        ui.horizontal(|ui| {
            stop = kit::progress_ring(ui, along, "Stop").clicked();
            ui.label(text);
            ui.label(RichText::new(format!("{} s", r.started.elapsed().as_secs())).color(p.muted));
        });
        if stop {
            app.cancel();
        }
    }
    ui.add_space(6.0);
    if app.batch.list.items.is_empty() {
        if app.batch.writing.is_none()
            && let Some(idea) = examples(ui, "Make a whole set at once", &["20 stock photos of food and nature", "10 cozy home interiors", "12 animals in different seasons"])
        {
            app.batch.list.brief = idea.into();
            app.batch.count = count_in(idea).unwrap_or(10);
        }
        return;
    }
    let free = !busy(app);
    let making = app.running.as_ref().and_then(|r| r.rows.as_ref().and_then(|rows| rows.get(r.made).copied()));
    let mut remove = None;
    let mut reroll = None;
    let mut save = None;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        for i in 0..app.batch.list.items.len() {
            let picture = app.batch.list.items[i].picture.clone();
            // The bytes' address is a steady key for as long as this picture is held.
            let thumb = picture.as_ref().and_then(|png| app.texture(std::sync::Arc::as_ptr(png) as u64, png, true));
            let saved = app.batch.list.items[i].saved.is_some();
            let item = &mut app.batch.list.items[i];
            kit::card(ui).inner_margin(Margin::same(8)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(56.0);
                        ui.label(RichText::new(format!("{}", i + 1)).color(p.muted));
                        match (&item.status, &thumb) {
                            (_, Some(t)) => {
                                let r = ui.add(egui::Image::new(t).fit_to_exact_size(Vec2::splat(52.0)).corner_radius(CornerRadius::same(6)).sense(egui::Sense::click()));
                                let r = r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("See it larger");
                                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("See picture {} larger", i + 1)));
                                if r.hovered() || r.has_focus() {
                                    ui.painter().rect_stroke(r.rect, CornerRadius::same(6), egui::Stroke::new(2.0, p.accent), egui::StrokeKind::Outside);
                                }
                                if r.clicked() {
                                    app.batch.viewing = picture.clone();
                                }
                            }
                            (Status::Failed(why), _) => {
                                ui.label(RichText::new(icons::WARNING).size(20.0)).on_hover_text(why.as_str());
                            }
                            _ if making == Some(i) => {
                                ui.spinner();
                            }
                            _ => {}
                        }
                    });
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width() - 40.0);
                        ui.add_enabled(free, egui::TextEdit::singleline(&mut item.title).desired_width(f32::INFINITY));
                        let prompt = ui.add_enabled(free, egui::TextEdit::multiline(&mut item.prompt).desired_rows(2).desired_width(f32::INFINITY));
                        // A changed description is made again.
                        if prompt.changed() {
                            item.status = Status::Waiting;
                        }
                    });
                    ui.vertical(|ui| {
                        let (icon, tip) = if saved { (icons::CHECK, "Saved; save another copy") } else { (icons::DOWNLOAD_SIMPLE, "Save this picture") };
                        if picture.is_some() && kit::icon_button_sized(ui, icon, tip, 16.0, true, None).clicked() {
                            save = Some(i);
                        }
                        if kit::icon_button_sized(ui, icons::ARROWS_CLOCKWISE, "Write a different one", 16.0, free, None).clicked() {
                            reroll = Some(i);
                        }
                        if kit::icon_button_sized(ui, icons::X, "Remove from the list", 16.0, free, None).clicked() {
                            remove = Some(i);
                        }
                    });
                });
            });
        }
    });
    if let Some(i) = remove {
        app.batch.list.items.remove(i);
    }
    if let Some(i) = save {
        app.save_row(i);
    }
    if let Some(i) = reroll {
        app.reroll(i);
    }
}

/// One finished picture, as large as the window allows, with the others a step away.
pub(crate) fn preview(app: &mut App, ctx: &egui::Context) {
    let Some(png) = app.batch.viewing.clone() else { return };
    let made: Vec<usize> = (0..app.batch.list.items.len()).filter(|&i| app.batch.list.items[i].picture.is_some()).collect();
    // Gone from the list, or made again: nothing left to show.
    let Some(at) = made.iter().position(|&i| app.batch.list.items[i].picture.as_ref().is_some_and(|q| std::sync::Arc::ptr_eq(q, &png))) else {
        app.batch.viewing = None;
        return;
    };
    let row = made[at];
    let (title, prompt, saved) = {
        let item = &app.batch.list.items[row];
        (item.title.clone(), item.prompt.clone(), item.saved.is_some())
    };
    let id = std::sync::Arc::as_ptr(&png) as u64;
    // The small one stands in while the full size loads.
    let small = app.texture(id, &png, true);
    let image = app.texture(id, &png, false).map(|t| (t.resolution_vec2(), t)).or(small.map(|t| (t.resolution_vec2() * 100.0, t)));
    let room = ctx.content_rect().size() - vec2(80.0, 190.0);
    let (mut step, mut save, mut close) = (0isize, false, false);
    let r = kit::modal(ctx, "batch-preview").show(ctx, |ui| {
        let p = kit::palette(ui.ctx());
        // Never larger than the picture itself, and wide enough for the buttons.
        let most = vec2(room.x.min(1024.0), room.y.min(1024.0)).max(vec2(320.0, 160.0));
        let size = image.as_ref().map_or(Vec2::splat(most.min_elem()), |(s, _)| *s * (most.x / s.x).min(most.y / s.y).min(1.0));
        ui.set_width(size.x.max(320.0));
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close = kit::icon_button(ui, icons::X, "Close").clicked();
                let (icon, tip) = if saved { (icons::CHECK, "Saved; save another copy") } else { (icons::DOWNLOAD_SIMPLE, "Save this picture") };
                save = kit::icon_button(ui, icon, tip).clicked();
                if made.len() > 1 {
                    if kit::icon_button_sized(ui, icons::CARET_RIGHT, "Next picture", 18.0, at + 1 < made.len(), None).clicked() {
                        step = 1;
                    }
                    ui.label(RichText::new(format!("{} of {}", at + 1, made.len())).color(p.muted));
                    if kit::icon_button_sized(ui, icons::CARET_LEFT, "Previous picture", 18.0, at > 0, None).clicked() {
                        step = -1;
                    }
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(kit::display(title, 18.0)).truncate());
                });
            });
        });
        ui.add_space(6.0);
        ui.vertical_centered(|ui| match &image {
            Some((_, t)) => {
                ui.add(egui::Image::new((t.id(), size)).fit_to_exact_size(size).corner_radius(CornerRadius::same(10)));
            }
            None => {
                ui.add_sized(size, egui::Spinner::new());
            }
        });
        ui.add_space(6.0);
        egui::ScrollArea::vertical().max_height(54.0).show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(prompt).size(13.0).color(p.muted)).wrap());
        });
    });
    ctx.input(|i| {
        if i.key_pressed(egui::Key::ArrowRight) {
            step = 1;
        } else if i.key_pressed(egui::Key::ArrowLeft) {
            step = -1;
        }
    });
    if save {
        app.save_row(row);
    }
    if close || r.should_close() {
        app.batch.viewing = None;
    } else if let Some(&next) = at.checked_add_signed(step).and_then(|n| made.get(n)) {
        app.batch.viewing = app.batch.list.items[next].picture.clone();
    }
}

fn chat(app: &mut App, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    if !app.batch.talk.is_empty() {
        egui::ScrollArea::vertical().max_height(84.0).stick_to_bottom(true).auto_shrink([false, true]).show(ui, |ui| {
            for (mine, text) in &app.batch.talk {
                let text = RichText::new(text).size(13.0);
                ui.add(egui::Label::new(if *mine { text.color(p.muted) } else { text }).wrap());
            }
        });
    }
    ui.horizontal(|ui| {
        let free = !busy(app);
        let r = ui.add_enabled(free, egui::TextEdit::singleline(&mut app.batch.ask).hint_text("Ask for changes: more outdoor shots, fewer people").desired_width(ui.available_width() - 44.0));
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.command);
        let send = kit::icon_button_sized(ui, icons::PAPER_PLANE_RIGHT, "Send", 18.0, free && !app.batch.ask.trim().is_empty(), None).clicked();
        if enter || send {
            app.chat();
        }
    });
}
