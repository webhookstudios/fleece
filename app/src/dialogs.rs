//! Every dialog: Settings, Get models, Policies, About, the coding-model tip, and Code mode's
//! unsaved-changes, Run settings, Go to file, Go to line, name and trash questions.

use std::path::PathBuf;

use egui::{Align, Layout, RichText, Ui, Vec2};
use fleece_core::ollama::{CODING, RECOMMENDED, base_name};
use fleece_core::{human, short};
use sedge_kit::{self as kit, icons};

use crate::app::{FleeceApp, Mode};
use crate::code::{After, Confirm, NameKind};

fn window(title: &str) -> egui::Window<'_> {
    egui::Window::new(title).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
}

/// A modal question with buttons (right to left: the last one is the main one).
fn modal(ctx: &egui::Context, id: &str, heading: &str, body: &str, buttons: &[(&str, bool)]) -> Option<usize> {
    let mut out = None;
    let r = egui::Modal::new(egui::Id::unique(id)).show(ctx, |ui| {
        let w = if buttons.len() > 2 { 600.0 } else { 420.0 };
        ui.set_width(w);
        ui.with_layout(Layout::top_down(Align::Min), |ui| {
            ui.label(kit::display(heading, 20.0));
            ui.add_space(6.0);
            ui.add(egui::Label::new(body).wrap());
        });
        ui.add_space(14.0);
        ui.allocate_ui_with_layout(Vec2::new(w, 34.0), Layout::right_to_left(Align::Center), |ui| {
            for (i, (label, main)) in buttons.iter().enumerate().rev() {
                let clicked = if *main { kit::suggested_button(ui, label).clicked() } else { ui.button(*label).clicked() };
                if clicked {
                    out = Some(i);
                }
            }
        });
    });
    if r.should_close() && out.is_none() {
        // Esc or a click outside: the first button is always the "cancel" one.
        out = Some(0);
    }
    out
}

pub fn show(app: &mut FleeceApp, ctx: &egui::Context) {
    settings(app, ctx);
    models(app, ctx);
    policies(app, ctx);
    about(app, ctx);
    tip(app, ctx);
    remove_model(app, ctx);
    if app.mode == Mode::Code && app.code.is_some() {
        unsaved(app, ctx);
        run_settings(app, ctx);
        quick_open(app, ctx);
        name_ask(app, ctx);
        trash_ask(app, ctx);
        goto_line(app, ctx);
    }
}

// ---- settings ----------------------------------------------------------------------------------

fn settings(app: &mut FleeceApp, ctx: &egui::Context) {
    if !app.dialogs.settings {
        return;
    }
    let mut open = true;
    let mut save = false;
    let mut models = false;
    window("Settings").open(&mut open).show(ctx, |ui| {
        ui.set_width(520.0);
        let p = kit::palette(ui.ctx());
        ui.label(kit::display("Ollama", 17.0));
        ui.label(RichText::new("Where Fleece finds your models.").color(p.muted));
        ui.horizontal(|ui| {
            ui.label("Address");
            let r = ui.add(egui::TextEdit::singleline(&mut app.dialogs.host_edit).desired_width(300.0));
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (ui.add_enabled(app.dialogs.host_edit != app.config.host, egui::Button::new("Apply")).clicked()) || enter {
                app.host_changed();
            }
        });
        ui.add_space(12.0);
        ui.label(kit::display("Answers", 17.0));
        let c = &mut app.config;
        egui::Grid::new("answers").num_columns(2).spacing(Vec2::new(16.0, 10.0)).show(ui, |ui| {
            ui.vertical(|ui| {
                ui.label("Creativity");
                ui.label(RichText::new("Lower is more focused, higher is more varied").size(12.0).color(p.muted));
            });
            save |= ui.add(egui::Slider::new(&mut c.temperature, 0.0..=2.0).step_by(0.1).fixed_decimals(1)).changed();
            ui.end_row();
            ui.vertical(|ui| {
                ui.label("Memory length");
                ui.label(RichText::new("Tokens. Larger remembers more and uses more memory").size(12.0).color(p.muted));
            });
            save |= ui.add(egui::DragValue::new(&mut c.num_ctx).range(1024..=131072).speed(256.0)).changed();
            ui.end_row();
            ui.vertical(|ui| {
                ui.label("Let thinking models think");
                ui.label(RichText::new("Shows their reasoning above the answer").size(12.0).color(p.muted));
            });
            save |= ui.checkbox(&mut c.show_thinking, "").changed();
            ui.end_row();
        });
        ui.add_space(12.0);
        ui.label(kit::display("Instructions for every chat", 17.0));
        ui.label(RichText::new("Sent first in every conversation, for example \"Answer briefly\".").color(p.muted));
        save |= ui.add(egui::TextEdit::multiline(&mut c.system_prompt).desired_rows(4).desired_width(f32::INFINITY)).changed();
        ui.add_space(12.0);
        ui.label(kit::display("Models", 17.0));
        if ui.button(format!("{}  Get and manage models", icons::DOWNLOAD_SIMPLE)).on_hover_text("Recommended models, custom names, free up space").clicked() {
            models = true;
        }
    });
    if save {
        app.save_config();
    }
    if models {
        open = false;
        app.dialogs.models = Some(app.mode == Mode::Code);
    }
    app.dialogs.settings = open;
}

// ---- models ------------------------------------------------------------------------------------

fn download_row(app: &mut FleeceApp, ui: &mut Ui, name: &str, blurb: &str, size: &str, installed: bool) {
    let p = kit::palette(ui.ctx());
    ui.horizontal(|ui| {
        ui.set_min_height(50.0);
        ui.vertical(|ui| {
            ui.set_max_width(330.0);
            ui.label(RichText::new(name).strong());
            match app.downloads.get(name) {
                Some(d) => {
                    let text = match (d.done, d.total) {
                        (Some(a), Some(b)) if b > 0 => format!("{} of {}", human(a), human(b)),
                        _ => {
                            let mut s = d.status.clone();
                            if let Some(f) = s.get_mut(0..1) {
                                f.make_ascii_uppercase();
                            }
                            s
                        }
                    };
                    ui.label(RichText::new(text).size(12.5).color(p.muted));
                }
                None if !blurb.is_empty() => {
                    ui.add(egui::Label::new(RichText::new(format!("{blurb} · {size}")).size(12.5).color(p.muted)).wrap());
                }
                None => {}
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let Some(d) = app.downloads.get(name) {
                if kit::icon_button_sized(ui, icons::X, "Cancel", 15.0, true, None).clicked() {
                    d.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                let frac = match (d.done, d.total) {
                    (Some(a), Some(b)) if b > 0 => a as f32 / b as f32,
                    _ => 0.0,
                };
                ui.add(egui::ProgressBar::new(frac).desired_width(130.0).animate(d.total.is_none()));
            } else if installed {
                ui.add_enabled(false, egui::Button::new("Installed"));
            } else if kit::suggested_button(ui, "Download").clicked() {
                app.download(name);
            }
        });
    });
}

fn models(app: &mut FleeceApp, ctx: &egui::Context) {
    let Some(coding) = app.dialogs.models else { return };
    let mut open = true;
    window("Get models").open(&mut open).show(ctx, |ui| {
        ui.set_width(560.0);
        let p = kit::palette(ui.ctx());
        egui::ScrollArea::vertical().max_height(ctx.content_rect().height() * 0.72).show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new("Models run on this computer, so the first download takes a few minutes. Bigger models answer better but need more memory.").color(p.muted)).wrap());
            ui.add_space(10.0);
            ui.label(kit::display(if coding { "Recommended for Code mode" } else { "Recommended" }, 17.0));
            if coding {
                ui.label(RichText::new("Coding models are listed first. They read and change code far more reliably.").color(p.muted));
            }
            let installed: std::collections::HashSet<String> = app.models.iter().flat_map(|m| [m.clone(), base_name(m).to_string()]).collect();
            let mut list: Vec<_> = RECOMMENDED.to_vec();
            if coding {
                list.sort_by_key(|r| !CODING.contains(&r.0));
            }
            for (name, blurb, size) in list {
                download_row(app, ui, name, blurb, size, installed.contains(name));
            }
            // Models typed by hand, while they download.
            let extra: Vec<String> = app.downloads.keys().filter(|k| !RECOMMENDED.iter().any(|r| r.0 == k.as_str())).cloned().collect();
            for name in extra {
                download_row(app, ui, &name, "", "", false);
            }
            ui.add_space(12.0);
            ui.label(kit::display("Any other model", 17.0));
            ui.label(RichText::new("Type a name from ollama.com/library, such as phi3:mini.").color(p.muted));
            ui.horizontal(|ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut app.dialogs.custom_model).hint_text("Model name").desired_width(300.0));
                let go = ui.add_enabled(!app.dialogs.custom_model.trim().is_empty(), egui::Button::new("Download")).clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                if go {
                    let name = std::mem::take(&mut app.dialogs.custom_model);
                    app.download(&name);
                }
            });
            ui.add_space(12.0);
            ui.label(kit::display("On this computer", 17.0));
            if let Some(e) = &app.models_error {
                ui.label(RichText::new("Ollama is not running").strong());
                ui.label(RichText::new(e).color(p.muted));
            } else if app.models.is_empty() {
                ui.label(RichText::new("No models yet").strong());
                ui.label(RichText::new("Pick one above to get started.").color(p.muted));
            }
            let mut remove = None;
            for m in &app.models {
                ui.horizontal(|ui| {
                    ui.set_min_height(36.0);
                    ui.label(RichText::new(m).strong());
                    ui.label(RichText::new(human(app.sizes.get(m).copied().unwrap_or(0))).color(p.muted));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if kit::icon_button_sized(ui, icons::TRASH, "Remove from this computer", 16.0, true, None).clicked() {
                            remove = Some(m.clone());
                        }
                    });
                });
            }
            if let Some(m) = remove {
                app.dialogs.remove_model = Some(m);
            }
        });
    });
    if !open {
        app.dialogs.models = None;
    }
}

fn remove_model(app: &mut FleeceApp, ctx: &egui::Context) {
    let Some(name) = app.dialogs.remove_model.clone() else { return };
    let body = format!("{name} will be deleted from this computer, freeing {}. You can download it again later.", human(app.sizes.get(&name).copied().unwrap_or(0)));
    match modal(ctx, "remove-model", &format!("Remove {name}?"), &body, &[("Cancel", false), ("Remove", true)]) {
        Some(1) => {
            app.remove_model(&name);
            app.dialogs.remove_model = None;
        }
        Some(_) => app.dialogs.remove_model = None,
        None => {}
    }
}

// ---- small windows -------------------------------------------------------------------------------

fn policies(app: &mut FleeceApp, ctx: &egui::Context) {
    if !app.dialogs.policies {
        return;
    }
    let mut open = true;
    window("Policies").open(&mut open).show(ctx, |ui| {
        if let Some(url) = crate::policies::show(ui, &mut app.dialogs.policies_tab) {
            let _ = open::that_detached(url);
        }
    });
    app.dialogs.policies = open;
}

fn about(app: &mut FleeceApp, ctx: &egui::Context) {
    if !app.dialogs.about {
        return;
    }
    let mut open = true;
    window("About Fleece").open(&mut open).show(ctx, |ui| {
        ui.set_width(380.0);
        let p = kit::palette(ui.ctx());
        ui.vertical_centered(|ui| {
            ui.add(egui::Image::new(egui::include_image!("../assets/fleece-256.png")).fit_to_exact_size(Vec2::splat(96.0)));
            ui.label(kit::display("Fleece", 26.0));
            ui.label(RichText::new(format!("Version {}", crate::VERSION)).color(p.muted));
            ui.add_space(6.0);
            ui.label("A chat window for your local Ollama models.");
            ui.label(RichText::new("Part of the Sedge family of apps.").color(p.muted));
            ui.add_space(6.0);
            ui.label(RichText::new("© webhookstudios · GPL-2.0-or-later").size(12.5).color(p.muted));
            ui.horizontal(|ui| {
                ui.add_space((ui.available_width() - 210.0) / 2.0);
                if ui.link("Website").clicked() {
                    let _ = open::that_detached("https://webhookstudioapps.netlify.app");
                }
                if ui.link("Source code").clicked() {
                    let _ = open::that_detached("https://github.com/webhookstudios/fleece");
                }
                if ui.link("Policies").clicked() {
                    app.dialogs.policies = true;
                }
            });
        });
    });
    app.dialogs.about = open;
}

/// Shown once per model: why it may struggle with code, and where to get a better one.
fn tip(app: &mut FleeceApp, ctx: &egui::Context) {
    let Some(t) = &app.dialogs.tip else { return };
    let mut body = t.text.clone();
    let mut buttons: Vec<(String, bool)> = vec![(format!("Use {} anyway", t.model), false)];
    match &t.better {
        Some(b) => {
            body += &format!("\n\nYou already have {b}. Pick it from the menu at the top of the assistant.");
            buttons.push(("Get a coding model".into(), false));
            buttons.push((format!("Switch to {b}"), true));
        }
        None => buttons.push(("Get a coding model".into(), true)),
    }
    let refs: Vec<(&str, bool)> = buttons.iter().map(|(s, m)| (s.as_str(), *m)).collect();
    let Some(choice) = modal(ctx, "code-tip", "This model may struggle with code", &body, &refs) else { return };
    let t = app.dialogs.tip.take().unwrap();
    app.config.code_tip_shown.push(t.model.clone());
    app.save_config();
    match choice {
        0 => app.ask(&t.question, &t.extra, t.change),
        2 => {
            let b = t.better.clone().unwrap();
            app.pick_code_model(&b);
            app.ask(&t.question, &t.extra, t.change);
        }
        _ => {
            app.code().ai.input = t.question.clone();
            app.dialogs.models = Some(true);
        }
    }
}

// ---- code mode -----------------------------------------------------------------------------------

fn unsaved(app: &mut FleeceApp, ctx: &egui::Context) {
    let Some(Confirm::Unsaved(after)) = &app.code().confirm else { return };
    let after = after.clone();
    let ws = app.code();
    let (heading, body, save_label) = match &after {
        After::CloseTab(i) => {
            let t = ws.tabs.get(*i).map(|t| t.title()).unwrap_or_default();
            (format!("Save changes to {t}?"), "Your changes will be lost if you close without saving.".to_string(), "Save")
        }
        _ => {
            let dirty: Vec<String> = ws.tabs.iter().filter(|t| t.modified).map(|t| t.title()).collect();
            let mut names = dirty.iter().take(4).cloned().collect::<Vec<_>>().join(", ");
            if dirty.len() > 4 {
                names += "…";
            }
            ("Save your changes?".to_string(), format!("Unsaved: {names}"), "Save all")
        }
    };
    let Some(choice) = modal(ctx, "unsaved", &heading, &body, &[("Cancel", false), ("Don't save", false), (save_label, true)]) else { return };
    let ws = app.code();
    ws.confirm = None;
    let go = match choice {
        1 => true,
        2 => match &after {
            After::CloseTab(i) => ws.save_tab(*i, false),
            _ => ws.save_all(),
        },
        _ => false,
    };
    if go {
        if !matches!(after, After::CloseTab(_)) {
            for t in &mut ws.tabs {
                t.modified = false;
            }
        }
        app.after(after);
    }
}

fn run_settings(app: &mut FleeceApp, ctx: &egui::Context) {
    if app.code().run_settings.is_none() {
        return;
    }
    let mut open = true;
    let detected = {
        let mut c = app.config.clone();
        if let Some(p) = &app.code().project {
            c.projects.remove(&p.to_string_lossy().to_string());
        }
        app.code().actions(&c).into_iter().next().map(|a| a.label)
    };
    let project = app.code().project.clone().unwrap_or_default();
    let mut done = false;
    window("Run settings").open(&mut open).show(ctx, |ui| {
        ui.set_width(520.0);
        let p = kit::palette(ui.ctx());
        let rs = app.code.as_mut().unwrap().run_settings.as_mut().unwrap();
        ui.label(kit::display("This project", 17.0));
        ui.label(RichText::new("New files are saved where you choose in the save window, starting in the project folder.").color(p.muted));
        ui.horizontal(|ui| {
            ui.label("Project folder");
            ui.style_mut().interaction.selectable_labels = true;
            ui.label(RichText::new(project.to_string_lossy()).color(p.muted));
        });
        ui.add_space(10.0);
        ui.label(kit::display("Run button", 17.0));
        ui.label(RichText::new("Leave the command empty to let Fleece pick one for the open file.").color(p.muted));
        ui.add(egui::TextEdit::singleline(&mut rs.command).hint_text("Command, for example npm start or python3 main.py").desired_width(f32::INFINITY));
        if rs.command.trim().is_empty() {
            if let Some(d) = &detected {
                ui.label(RichText::new(format!("Right now Run does: {d}")).color(p.muted));
            }
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("Run from folder");
            ui.label(RichText::new(if rs.cwd.is_empty() { "The file's own folder (automatic)".to_string() } else { short(&rs.cwd) }).color(p.muted));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Choose…").clicked() {
                    let start = if rs.cwd.is_empty() { project.clone() } else { PathBuf::from(&rs.cwd) };
                    if let Some(f) = rfd::FileDialog::new().set_title("Run commands from this folder").set_directory(start).pick_folder() {
                        rs.cwd = f.to_string_lossy().into();
                    }
                }
                if !rs.cwd.is_empty() && kit::icon_button_sized(ui, icons::ARROW_COUNTER_CLOCKWISE, "Reset to automatic", 15.0, true, None).clicked() {
                    rs.cwd.clear();
                }
            });
        });
        ui.add_space(12.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if kit::suggested_button(ui, "Done").clicked() {
                done = true;
            }
        });
    });
    if done || !open {
        app.save_run_settings();
    }
}

fn quick_open(app: &mut FleeceApp, ctx: &egui::Context) {
    if app.code().quick_open.is_none() {
        return;
    }
    let mut open = true;
    let mut pick = None;
    window("Go to file").open(&mut open).anchor(egui::Align2::CENTER_TOP, Vec2::new(0.0, 80.0)).show(ctx, |ui| {
        ui.set_width(560.0);
        let p = kit::palette(ui.ctx());
        let q = app.code.as_mut().unwrap().quick_open.as_mut().unwrap();
        let r = ui.add(egui::TextEdit::singleline(&mut q.query).hint_text("Type part of a file name").desired_width(f32::INFINITY));
        r.request_focus();
        if r.changed() {
            q.selected = 0;
        }
        let found = fleece_core::fuzzy(&q.files, &q.query);
        ui.input(|i| {
            if i.key_pressed(egui::Key::ArrowDown) {
                q.selected = (q.selected + 1).min(found.len().saturating_sub(1));
            }
            if i.key_pressed(egui::Key::ArrowUp) {
                q.selected = q.selected.saturating_sub(1);
            }
            if i.key_pressed(egui::Key::Enter) {
                pick = found.get(q.selected).cloned();
            }
        });
        egui::ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
            for (i, f) in found.iter().enumerate() {
                let path = std::path::Path::new(f);
                let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let dir = path.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_default();
                let r = ui.add(egui::Button::selectable(i == q.selected, RichText::new(format!("{name}   ")).strong()).right_text(RichText::new(dir).color(p.muted)).min_size(Vec2::new(ui.available_width(), 30.0)));
                if i == q.selected {
                    r.scroll_to_me(None);
                }
                if r.clicked() {
                    pick = Some(f.clone());
                }
            }
            if found.is_empty() {
                ui.label(RichText::new("No files match.").color(p.muted));
            }
        });
    });
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        open = false;
    }
    let ws = app.code();
    if let Some(f) = pick {
        ws.quick_open = None;
        if let Some(root) = ws.project.clone() {
            ws.open_file(&root.join(f));
        }
    } else if !open {
        ws.quick_open = None;
    }
}

fn goto_line(app: &mut FleeceApp, ctx: &egui::Context) {
    let ws = app.code();
    let Some(text) = &mut ws.goto else { return };
    let mut open = true;
    let mut go = None;
    window("Go to line").open(&mut open).anchor(egui::Align2::CENTER_TOP, Vec2::new(0.0, 80.0)).show(ctx, |ui| {
        ui.set_width(260.0);
        let r = ui.add(egui::TextEdit::singleline(text).hint_text("Line number").desired_width(f32::INFINITY));
        r.request_focus();
        if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            go = text.trim().parse::<usize>().ok();
        }
    });
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        open = false;
    }
    if let Some(n) = go {
        if let Some(t) = ws.tab_mut() {
            t.goto_line(n);
        }
        open = false;
    }
    if !open {
        ws.goto = None;
    }
}

fn name_ask(app: &mut FleeceApp, ctx: &egui::Context) {
    let ws = app.code();
    let Some(ask) = &mut ws.name_ask else { return };
    let title = match &ask.kind {
        NameKind::NewFile(_) => "New file",
        NameKind::NewFolder(_) => "New folder",
        NameKind::Rename(_) => "Rename",
    };
    let mut done = false;
    let mut cancel = false;
    egui::Modal::new(egui::Id::unique("name-ask")).show(ctx, |ui| {
        ui.set_width(380.0);
        ui.label(kit::display(title, 20.0));
        ui.add_space(6.0);
        let r = ui.add(egui::TextEdit::singleline(&mut ask.name).hint_text("Name").desired_width(f32::INFINITY));
        r.request_focus();
        if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            done = true;
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            cancel = true;
        }
        ui.add_space(10.0);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if kit::suggested_button(ui, if matches!(ask.kind, NameKind::Rename(_)) { "Rename" } else { "Create" }).clicked() {
                done = true;
            }
            if ui.button("Cancel").clicked() {
                cancel = true;
            }
        });
    });
    if cancel {
        ws.name_ask = None;
        return;
    }
    if !done {
        return;
    }
    let ask = ws.name_ask.take().unwrap();
    let name = ask.name.trim().to_string();
    if name.is_empty() || name.contains(['/', '\\']) || name == "." || name == ".." {
        ws.toast("That name can't be used.");
        return;
    }
    let result = match &ask.kind {
        NameKind::NewFile(dir) => {
            let path = dir.join(&name);
            if path.exists() {
                Err("Something with that name is already there.".to_string())
            } else {
                std::fs::write(&path, "").map(|_| Some(path)).map_err(|e| e.to_string())
            }
        }
        NameKind::NewFolder(dir) => {
            let path = dir.join(&name);
            ws.tree.expanded.insert(dir.clone());
            std::fs::create_dir(&path).map(|_| None).map_err(|e| e.to_string())
        }
        NameKind::Rename(old) => {
            let new = old.with_file_name(&name);
            if new.exists() {
                Err("Something with that name is already there.".to_string())
            } else {
                std::fs::rename(old, &new).map_err(|e| e.to_string()).map(|_| {
                    for t in &mut ws.tabs {
                        if let Some(p) = &t.path {
                            if let Ok(rest) = p.strip_prefix(old) {
                                t.path = Some(if rest.as_os_str().is_empty() { new.clone() } else { new.join(rest) });
                            }
                        }
                    }
                    None
                })
            }
        }
    };
    ws.tree.refresh();
    match result {
        Ok(Some(file)) => {
            if let Some(dir) = file.parent() {
                ws.tree.expanded.insert(dir.to_path_buf());
            }
            ws.open_file(&file);
        }
        Ok(None) => {}
        Err(e) => ws.toast(format!("Could not do that: {e}")),
    }
}

fn trash_ask(app: &mut FleeceApp, ctx: &egui::Context) {
    let ws = app.code();
    let Some(path) = ws.trash_ask.clone() else { return };
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let Some(choice) = modal(ctx, "trash", &format!("Move {name} to the trash?"), "You can get it back from the trash.", &[("Cancel", false), ("Move to trash", true)]) else { return };
    ws.trash_ask = None;
    if choice == 1 {
        match trash::delete(&path) {
            Ok(()) => {
                for t in &mut ws.tabs {
                    if t.path.as_ref().is_some_and(|p| p.starts_with(&path)) {
                        t.path = None;
                        t.modified = true;
                    }
                }
                ws.tree.refresh();
            }
            Err(e) => ws.toast(format!("Could not move it to the trash: {e}")),
        }
    }
}

