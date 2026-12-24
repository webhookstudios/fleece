//! Every dialog: Settings, Get models, Policies, About, the coding-model tip, and Code mode's
//! unsaved-changes, Run settings, Go to file, Go to line, name and trash questions.

use std::path::PathBuf;

use egui::{Align, Color32, Layout, RichText, Ui, Vec2};
use fleece_core::hub::{Choice, SUGGESTED, display_name};
use fleece_core::agent::{Suit, suit};
use fleece_core::assistant::billions;
use fleece_core::machine::Fit;
use fleece_core::updater;
use fleece_core::ollama::{Pick, RECOMMENDED, base_name};
use fleece_core::{human, short};
use sedge_kit::{self as kit, icons};

use crate::app::{AskUpdate, FleeceApp, Mode, ModelsTab};
use crate::code::{After, Confirm, NameKind};

fn window(title: &str) -> egui::Window<'_> {
    egui::Window::new(title).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
}

/// What's in a tall window: it scrolls when the main window is too low to show all of it.
fn tall(ui: &mut Ui, around: f32, add: impl FnOnce(&mut Ui)) {
    let height = (ui.ctx().content_rect().height() - around).max(160.0);
    egui::ScrollArea::vertical().max_height(height).min_scrolled_height(height).auto_shrink([false, true]).show(ui, |ui| {
        // Clear of the scroll bar.
        ui.set_max_width(ui.available_width() - 14.0);
        add(ui);
    });
}

/// A modal question with buttons (right to left: the last one is the main one).
pub fn modal(ctx: &egui::Context, id: &str, heading: &str, body: &str, buttons: &[(&str, bool)]) -> Option<usize> {
    let mut out = None;
    let r = kit::modal(ctx, id).show(ctx, |ui| {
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
    welcome(app, ctx);
    settings(app, ctx);
    instructions(app, ctx);
    models(app, ctx);
    policies(app, ctx);
    about(app, ctx);
    tip(app, ctx);
    remove_model(app, ctx);
    update_ollama(app, ctx);
    if app.mode == Mode::Code && app.code.is_some() {
        crate::agent::dialogs(app, ctx);
        agent_guide(app, ctx);
        unsaved(app, ctx);
        run_settings(app, ctx);
        quick_open(app, ctx);
        name_ask(app, ctx);
        trash_ask(app, ctx);
        goto_line(app, ctx);
    }
}

// ---- first launch --------------------------------------------------------------------------------

/// Shown once: what stays private, when Fleece goes online, and the terms in plain words.
fn welcome(app: &mut FleeceApp, ctx: &egui::Context) {
    if app.config.welcome_seen || app.dialogs.policies {
        return;
    }
    let mut policies = None;
    let mut done = false;
    let mut offline = app.config.offline;
    kit::modal(ctx, "welcome").show(ctx, |ui| {
        ui.set_width(540.0);
        let p = kit::palette(ui.ctx());
        tall(ui, 130.0, |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(6.0);
            ui.add(egui::Image::new(egui::include_image!("../assets/fleece-256.png")).fit_to_exact_size(Vec2::splat(64.0)));
            ui.label(kit::display("Welcome to Fleece", 28.0));
            ui.label(RichText::new("Chat, code, pictures and speech with AI that runs on your own computer.").size(15.0).color(p.muted));
        });
        ui.add_space(12.0);
        let point = |ui: &mut Ui, icon: &str, title: &str, text: &str| {
            ui.horizontal_top(|ui| {
                ui.add_space(4.0);
                ui.label(RichText::new(icon).size(24.0).color(p.accent));
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(RichText::new(title).size(15.0).family(crate::app::bold_family()));
                    ui.add(egui::Label::new(RichText::new(text).color(kit::mix(p.fg, p.muted, 0.5))).wrap());
                });
            });
            ui.add_space(10.0);
        };
        point(ui, icons::SHIELD_CHECK, "Nothing you do here is collected", "Your chats, files, pictures and speech stay on this computer. There are no accounts, tracking or usage reports, and nothing is sent to us, whether Fleece is online or offline.");
        point(ui, icons::DOWNLOAD_SIMPLE, "The internet is only for downloads", "Fleece goes online when you ask it to: to find or download a model, voices or an update to Ollama. After that, everything runs here, with or without a connection.");
        point(ui, icons::WARNING_CIRCLE, "Check what AI makes", "It can be wrong, even when it sounds sure. Don't rely on it for medical, legal, financial or safety decisions, and look over code before you run it.");
        point(ui, icons::SCALES, "Free software, and your work is yours", "Fleece is under the GPL 2.0 or later, with no warranty. We claim nothing you make. Each model has its own license from its makers, which can limit how you use it.");
        egui::Frame::new().fill(kit::mix(p.popover_bg, p.fg, 0.06)).corner_radius(egui::CornerRadius::same(10)).inner_margin(egui::Margin::symmetric(14, 10)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.set_width(420.0);
                    ui.label(RichText::new("Offline mode").family(crate::app::bold_family()));
                    ui.add(egui::Label::new(RichText::new("Blocks all of Fleece's internet connections, downloads too. Switch it any time at the top of the window.").color(p.muted)).wrap());
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| kit::shared::toggle(ui, &mut offline));
            });
        });
        });
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            for (label, tab) in [("Privacy", crate::policies::Tab::Privacy), ("Terms", crate::policies::Tab::Terms), ("Licenses", crate::policies::Tab::Credits)] {
                if ui.link(label).clicked() {
                    policies = Some(tab);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| done = kit::suggested_button(ui, "Get started").clicked());
        });
    });
    if offline != app.config.offline {
        app.set_offline(offline);
    }
    if let Some(tab) = policies {
        app.dialogs.policies_tab = tab;
        app.dialogs.policies = true;
    }
    if done {
        app.config.welcome_seen = true;
        app.save_config();
    }
}

// ---- settings ----------------------------------------------------------------------------------

/// A setting: its name and what it does on the left, the control on the right.
fn setting_row(ui: &mut Ui, title: &str, about: &str, control: impl FnOnce(&mut Ui)) {
    let p = kit::palette(ui.ctx());
    ui.horizontal(|ui| {
        ui.set_min_height(44.0);
        ui.vertical(|ui| {
            // A set width: left to itself, the text wraps to a few letters a line.
            ui.set_width((ui.available_width() - 170.0).max(320.0));
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(title);
            ui.add(egui::Label::new(RichText::new(about).size(12.5).color(p.muted)).wrap());
        });
        // Against the right edge, so the controls line up.
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.horizontal(control);
        });
    });
}

fn settings(app: &mut FleeceApp, ctx: &egui::Context) {
    if !app.dialogs.settings {
        return;
    }
    let mut open = true;
    let mut save = false;
    let mut models = false;
    window("Settings").open(&mut open).show(ctx, |ui| {
        ui.set_width(520.0);
        tall(ui, 110.0, |ui| {
        let p = kit::palette(ui.ctx());
        let mut offline = app.config.offline;
        setting_row(ui, "Offline mode", "Fleece makes no internet connections. Your chats and files are never sent, on or off", |ui| {
            kit::shared::toggle(ui, &mut offline);
        });
        if offline != app.config.offline {
            app.set_offline(offline);
        }
        let was = (app.config.keep_chats, app.config.keep_code);
        setting_row(ui, "Keep chats", "Chats are there the next time you open Fleece. Off, all of them are deleted when it closes, also the ones you have now", |ui| {
            kit::shared::toggle(ui, &mut app.config.keep_chats);
        });
        setting_row(ui, "Keep Code history", "Fleece remembers your recent projects and what you chose for them. Off, it forgets them when it closes. The projects' own files always stay", |ui| {
            kit::shared::toggle(ui, &mut app.config.keep_code);
        });
        if was != (app.config.keep_chats, app.config.keep_code) {
            app.save_config();
        }
        ui.add_space(12.0);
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
        setting_row(ui, "Creativity", "Lower is more focused, higher is more varied", |ui| {
            save |= kit::slider(ui, egui::Slider::new(&mut c.temperature, 0.0..=2.0).step_by(0.1).fixed_decimals(1)).changed();
        });
        setting_row(ui, "Memory length", "Tokens. Larger remembers more and uses more memory", |ui| {
            save |= ui.add(egui::DragValue::new(&mut c.num_ctx).range(1024..=131072).speed(256.0)).changed();
        });
        setting_row(ui, "Let thinking models think", "Shows their reasoning above the answer", |ui| {
            save |= kit::shared::toggle(ui, &mut c.show_thinking).changed();
        });
        ui.add_space(12.0);
        ui.label(kit::display("Instructions for every chat", 17.0));
        ui.label(RichText::new("Sent first in every conversation, for example \"Answer briefly\".").color(p.muted));
        save |= ui.add(egui::TextEdit::multiline(&mut c.system_prompt).desired_rows(4).desired_width(f32::INFINITY)).changed();
        if ui.button(format!("{}  Saved instructions", icons::LIST_BULLETS)).on_hover_text("Instructions you pick for one chat").clicked() {
            app.dialogs.instructions = Some(0);
        }
        ui.add_space(12.0);
        ui.label(kit::display("Models", 17.0));
        if ui.button(format!("{}  Get and manage models", icons::DOWNLOAD_SIMPLE)).on_hover_text("Recommended models, custom names, free up space").clicked() {
            models = true;
        }
        });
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

/// The saved instructions: names on the left, the one being changed on the right.
fn instructions(app: &mut FleeceApp, ctx: &egui::Context) {
    let Some(mut at) = app.dialogs.instructions else { return };
    let mut open = true;
    let mut save = false;
    window("Saved instructions").open(&mut open).show(ctx, |ui| {
        ui.set_width(620.0);
        let p = kit::palette(ui.ctx());
        ui.label(RichText::new("Tell the model how to answer, then pick it under the message box. Each chat uses the one you pick.").color(p.muted));
        ui.add_space(10.0);
        let list = &mut app.config.instructions;
        at = at.min(list.len().saturating_sub(1));
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(180.0);
                egui::ScrollArea::vertical().id_salt("names").max_height(250.0).show(ui, |ui| {
                    for (i, it) in list.iter().enumerate() {
                        let name = if it.name.trim().is_empty() { "No name" } else { &it.name };
                        if ui.add_sized(Vec2::new(172.0, 32.0), egui::Button::selectable(i == at, name).truncate()).clicked() {
                            at = i;
                        }
                    }
                });
                if ui.button(format!("{}  Add", icons::PLUS)).clicked() {
                    list.push(fleece_core::store::Instructions { id: fleece_core::new_id(), name: "New instructions".into(), text: String::new() });
                    at = list.len() - 1;
                    save = true;
                }
            });
            ui.add_space(10.0);
            ui.vertical(|ui| {
                let Some(it) = list.get_mut(at) else {
                    ui.label(RichText::new("None yet. Add one to start.").color(p.muted));
                    return;
                };
                ui.label("Name");
                save |= ui.add(egui::TextEdit::singleline(&mut it.name).desired_width(f32::INFINITY)).changed();
                ui.add_space(4.0);
                ui.label("Instructions");
                egui::ScrollArea::vertical().id_salt("text").max_height(200.0).show(ui, |ui| {
                    save |= ui.add(egui::TextEdit::multiline(&mut it.text).hint_text("For example: Answer in Spanish, and keep it short.").desired_rows(9).desired_width(f32::INFINITY)).changed();
                });
                if ui.button(format!("{}  Delete", icons::TRASH)).clicked() {
                    list.remove(at);
                    save = true;
                }
            });
        });
    });
    if save {
        app.save_config();
    }
    app.dialogs.instructions = open.then_some(at);
}

// ---- models ------------------------------------------------------------------------------------

/// "Runs well", with a dot: green, plain, amber or red.
fn fit_label(ui: &mut Ui, fit: Fit) {
    let p = kit::palette(ui.ctx());
    let base = match fit {
        Fit::Fast => egui::Color32::from_rgb(0x3f, 0xa3, 0x5c),
        Fit::Well => egui::Color32::from_rgb(0x6f, 0x9e, 0x3a),
        Fit::Slow => egui::Color32::from_rgb(0xc7, 0x8a, 0x1e),
        Fit::TooBig => egui::Color32::from_rgb(0xc4, 0x4f, 0x43),
    };
    let r = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), egui::Sense::hover());
        ui.painter().circle_filled(rect.center(), 4.0, base);
        ui.label(RichText::new(fit.label()).size(12.5).color(kit::mix(base, p.fg, 0.45)));
    });
    r.response.on_hover_text(fit.about());
}

struct Row<'a> {
    /// The name to give Ollama.
    name: &'a str,
    title: &'a str,
    blurb: &'a str,
    size: Option<u64>,
    fit: Option<Fit>,
    best: bool,
    installed: bool,
}

fn download_row(app: &mut FleeceApp, ui: &mut Ui, row: Row) {
    let p = kit::palette(ui.ctx());
    ui.horizontal(|ui| {
        ui.set_min_height(if row.blurb.is_empty() { 40.0 } else { 62.0 });
        ui.vertical(|ui| {
            ui.set_width(390.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.spacing_mut().interact_size.y = 18.0;
            ui.horizontal(|ui| {
                ui.add(egui::Label::new(RichText::new(row.title).strong()).truncate());
                if row.best {
                    kit::badge(ui, "Good match");
                }
            });
            if !row.blurb.is_empty() {
                ui.add(egui::Label::new(RichText::new(row.blurb).size(12.5).color(p.muted)).wrap());
            }
            if let Some(d) = app.downloads.get(row.name) {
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
            } else if row.size.is_some() || row.fit.is_some() {
                ui.horizontal(|ui| {
                    if let Some(size) = row.size {
                        ui.label(RichText::new(human(size)).size(12.5).color(p.muted));
                    }
                    if let Some(fit) = row.fit {
                        fit_label(ui, fit);
                    }
                });
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let Some(d) = app.downloads.get(row.name) {
                let frac = match (d.done, d.total) {
                    (Some(a), Some(b)) if b > 0 => Some(a as f32 / b as f32),
                    _ => None,
                };
                if kit::progress_ring(ui, frac, "Cancel the download").clicked() {
                    d.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                if let Some(f) = frac {
                    ui.label(RichText::new(format!("{:.0}%", (f * 100.0).floor())).size(12.5).color(p.muted));
                }
            } else if row.installed {
                ui.add_enabled(false, egui::Button::new("Installed"));
            } else if row.fit == Some(Fit::TooBig) {
                if ui.button("Download").on_hover_text("This is probably too big for this computer.").clicked() {
                    app.download(row.name);
                }
            } else if kit::suggested_button(ui, "Download").clicked() {
                app.download(row.name);
            }
        });
    });
}

/// Models worth downloading for the agent, by how well they did in tests.
const AGENT_PICKS: &[&str] = &["gpt-oss:20b", "qwen3-coder:30b", "nemotron-3-nano:30b", "qwen3-coder-next"];

/// Which models can be an agent: shown before the first job, and from the empty panel.
pub fn agent_guide(app: &mut FleeceApp, ctx: &egui::Context) {
    let Some(request) = app.code().agent.guide.clone() else { return };
    app.read_capabilities();
    let p = kit::palette(ctx);
    let here = app.ollama_is_here();
    let current = app.code().ai.model.clone();
    let caps = app.caps.lock().unwrap().clone();
    let mut installed: Vec<(String, Option<Suit>)> = app
        .models
        .iter()
        .map(|m| {
            let size = app.details.get(m).and_then(|d| billions(&d.parameter_size));
            (m.clone(), caps.get(m).map(|c| suit(m, c, size)))
        })
        .collect();
    installed.sort_by(|a, b| (a.1.unwrap_or(Suit::No), &a.0).cmp(&(b.1.unwrap_or(Suit::No), &b.0)));
    let (mut pick, mut close, mut start) = (None, false, false);
    let r = kit::modal(ctx, "agent-guide").show(ctx, |ui| {
        ui.set_width(560.0);
        ui.label(kit::display("Which models can be an agent?", 20.0));
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new("The agent plans, edits files, runs things and fixes mistakes, one step after another. That takes a model that can use tools, and a bigger one does far better. Everything runs on your computer.").color(p.muted)).wrap());
        ui.add_space(10.0);
        egui::ScrollArea::vertical().max_height((ctx.content_rect().height() - 300.0).max(160.0)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Your models").strong());
            for (m, suit) in &installed {
                ui.horizontal(|ui| {
                    ui.set_min_height(32.0);
                    ui.label(display_name(m)).on_hover_text(m);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if *m == current {
                            ui.add_enabled(false, egui::Button::new("In use"));
                        } else if ui.add_enabled(*suit != Some(Suit::No), egui::Button::new("Use this")).clicked() {
                            pick = Some(m.clone());
                        }
                        match suit {
                            Some(s) => {
                                let base = [Color32::from_rgb(0x3f, 0xa3, 0x5c), Color32::from_rgb(0xc7, 0x8a, 0x1e), Color32::from_rgb(0xc4, 0x4f, 0x43), p.muted][*s as usize];
                                ui.label(RichText::new(s.label()).size(12.5).color(kit::mix(base, p.fg, 0.35))).on_hover_text(s.about());
                            }
                            None => {
                                ui.label(RichText::new("Checking…").size(12.5).color(p.muted));
                            }
                        }
                    });
                });
            }
            if installed.is_empty() {
                ui.label(RichText::new("None yet.").color(p.muted));
            }
            ui.add_space(4.0);
            for s in [Suit::Good, Suit::Small, Suit::Weak, Suit::No] {
                if installed.iter().any(|i| i.1 == Some(s)) {
                    ui.add(egui::Label::new(RichText::new(format!("{}: {}", s.label(), s.about())).size(12.5).color(p.muted)).wrap());
                }
            }
            let picks: Vec<Pick> = AGENT_PICKS.iter().filter_map(|n| RECOMMENDED.iter().find(|r| r.name == *n)).filter(|r| !app.models.iter().any(|m| base_name(m) == r.name)).copied().collect();
            let fits = |app: &FleeceApp, r: &Pick| here.then(|| app.machine.fit(r.size, r.mixture)).flatten();
            let picks: Vec<Pick> = picks.into_iter().filter(|r| fits(app, r) != Some(Fit::TooBig)).collect();
            ui.add_space(10.0);
            if picks.is_empty() {
                if !installed.iter().any(|i| i.1 == Some(Suit::Good)) {
                    ui.add(egui::Label::new(RichText::new("The models that do this well are too big for this computer. Keep the jobs small, and check each result.").color(p.muted)).wrap());
                }
            } else {
                ui.label(RichText::new("Better ones for this computer").strong());
                for r in picks {
                    let fit = fits(app, &r);
                    download_row(app, ui, Row { name: r.name, title: r.name, blurb: r.blurb, size: Some(r.size), fit, best: false, installed: false });
                }
            }
        });
        ui.add_space(12.0);
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            if request.is_empty() {
                close = kit::suggested_button(ui, "Close").clicked();
            } else {
                let ready = installed.iter().any(|i| i.0 == current && i.1.is_some_and(|s| s != Suit::No));
                ui.add_enabled_ui(ready, |ui| start = kit::suggested_button(ui, &format!("Start with {}", display_name(&current))).clicked());
                close = ui.button("Not now").clicked();
            }
        });
    });
    if let Some(m) = pick {
        app.pick_code_model(&m);
    }
    if start {
        app.config.agent_guide_seen = true;
        app.save_config();
        app.code().agent.guide = None;
        app.agent_ask(&request);
    } else if close || r.should_close() {
        let ws = app.code();
        ws.agent.guide = None;
        // Nothing typed is lost.
        if ws.ai.input.is_empty() {
            ws.ai.input = request;
        }
    }
}

/// The strongest suggested model that runs well and leaves half the memory for other things.
fn best_pick(app: &FleeceApp, coding: bool) -> Option<&'static str> {
    if !app.ollama_is_here() {
        return None;
    }
    let m = &app.machine;
    let ok = |r: &&Pick| r.coding == coding && r.size <= m.ram / 2 && m.fit(r.size, r.mixture).is_some_and(|f| f <= Fit::Well);
    RECOMMENDED.iter().filter(ok).max_by_key(|r| r.size).map(|r| r.name)
}

/// The size to suggest: near four bits per weight if it fits, or the biggest that does.
fn best_choice(app: &FleeceApp, list: &[Choice], mixture: bool) -> Option<usize> {
    if !app.ollama_is_here() {
        return None;
    }
    let good = |c: &Choice| app.machine.fit(c.size, mixture).is_some_and(|f| f != Fit::TooBig);
    let four = ["Q4_K_M", "UD-Q4_K_XL", "UD-Q4_K_M", "Q4_K_S", "Q4_K", "Q4_0"];
    four.iter().find_map(|l| list.iter().position(|c| c.label == *l && good(c))).or_else(|| {
        let four_size = list.iter().find(|c| c.label.contains("Q4")).map_or(u64::MAX, |c| c.size);
        list.iter().rposition(|c| c.size <= four_size && good(c))
    })
}

fn hub(app: &mut FleeceApp, ui: &mut Ui, installed: &std::collections::HashSet<String>) {
    let p = kit::palette(ui.ctx());
    ui.add(egui::Label::new(RichText::new("Search thousands of community models. Ollama downloads the one you pick.").color(p.muted)).wrap());
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let r = ui.add(egui::TextEdit::singleline(&mut app.hub.query).hint_text("Search, for example Muse Glimmer or Nemotron").desired_width(400.0));
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if ui.add_enabled(!app.hub.query.trim().is_empty() && !app.hub.busy, egui::Button::new("Search")).clicked() || enter {
            app.hub_search();
        }
        if app.hub.busy {
            ui.spinner();
        }
    });
    if app.hub.query.trim().is_empty() && !app.hub.busy {
        // An emptied search box brings the suggestions back.
        app.hub.result = None;
    }
    let repos = match &app.hub.result {
        None => {
            if !app.hub.busy {
                suggestions(app, ui, installed);
            }
            return;
        }
        Some(Err(e)) => {
            ui.label(RichText::new(e).color(p.muted));
            return;
        }
        Some(Ok(list)) if list.is_empty() => {
            ui.label(RichText::new("Nothing found that Ollama can run. Try fewer words.").color(p.muted));
            return;
        }
        Some(Ok(list)) => list.clone(),
    };
    ui.add_space(4.0);
    let here = app.ollama_is_here();
    for repo in repos {
        let (owner, model) = repo.id.split_once('/').unwrap_or(("", &repo.id));
        let sizes = app.hub.open.get(&repo.id).cloned();
        ui.horizontal(|ui| {
            ui.set_min_height(44.0);
            ui.vertical(|ui| {
                ui.set_width(400.0);
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add(egui::Label::new(RichText::new(model.trim_end_matches("-GGUF")).strong()).truncate());
                ui.label(RichText::new(format!("by {owner} · {} downloads", count(repo.downloads))).size(12.5).color(p.muted));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let icon = if sizes.is_some() { icons::CARET_UP } else { icons::CARET_DOWN };
                if ui.button(format!("Sizes  {icon}")).clicked() {
                    app.hub_toggle(&repo.id);
                }
                if kit::icon_button_sized(ui, icons::ARROW_SQUARE_OUT, "Open its page in your browser", 15.0, true, None).clicked() {
                    let _ = open::that_detached(format!("https://huggingface.co/{}", repo.id));
                }
            });
        });
        match sizes {
            None => {}
            Some(None) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new("Looking up sizes…").color(p.muted));
                });
            }
            Some(Some(Err(e))) => {
                ui.label(RichText::new(e).color(p.muted));
            }
            Some(Some(Ok(c))) => {
                kit::card(ui).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
                    if c.list.is_empty() {
                        let why = if c.split { "This model is split into several files, which Ollama can't download yet." } else { "This page has no model files Ollama can use." };
                        ui.add(egui::Label::new(RichText::new(why).color(p.muted)).wrap());
                        return;
                    }
                    ui.label(RichText::new("Bigger sizes answer a little better and need more memory.").size(12.5).color(p.muted));
                    let best = best_choice(app, &c.list, repo.mixture);
                    let mut order: Vec<usize> = (0..c.list.len()).collect();
                    // The suggested size first, then smallest to biggest.
                    order.sort_by_key(|i| Some(*i) != best);
                    for i in order {
                        let choice = &c.list[i];
                        let fit = here.then(|| app.machine.fit(choice.size, repo.mixture)).flatten();
                        let installed = installed.contains(&choice.pull.to_lowercase());
                        download_row(app, ui, Row { name: &choice.pull, title: &choice.label, blurb: "", size: Some(choice.size), fit, best: best == Some(i), installed });
                    }
                });
                ui.add_space(6.0);
            }
        }
    }
}

/// Popular models, shown until something is searched for.
fn suggestions(app: &mut FleeceApp, ui: &mut Ui, installed: &std::collections::HashSet<String>) {
    ui.add_space(8.0);
    ui.label(kit::display("Popular on Hugging Face", 17.0));
    let here = app.ollama_is_here();
    let mut list: Vec<_> = SUGGESTED.iter().map(|s| (s, here.then(|| app.machine.fit(s.size, s.mixture)).flatten())).collect();
    list.sort_by_key(|(_, fit)| *fit == Some(Fit::TooBig));
    for (s, fit) in list {
        let path = s.pull.trim_start_matches("hf.co/");
        let (owner, model) = path.split_once('/').unwrap_or(("", path));
        let title = model.split(':').next().unwrap_or(model).trim_end_matches("-GGUF");
        let blurb = format!("{} By {owner}.", s.blurb);
        download_row(app, ui, Row { name: s.pull, title, blurb: &blurb, size: Some(s.size), fit, best: false, installed: installed.contains(&s.pull.to_lowercase()) });
    }
}

/// 3320324 → "3.3M".
fn count(n: u64) -> String {
    match n {
        1_000_000.. => format!("{:.1}M", n as f64 / 1e6),
        1_000.. => format!("{}K", n / 1000),
        _ => n.to_string(),
    }
}

fn models(app: &mut FleeceApp, ctx: &egui::Context) {
    let Some(coding) = app.dialogs.models else { return };
    let mut open = true;
    window("Get models").open(&mut open).show(ctx, |ui| {
        ui.set_width(600.0);
        let p = kit::palette(ui.ctx());
        let tab = app.dialogs.models_tab;
        ui.horizontal(|ui| {
            let n = app.models.len();
            let on_pc = if n > 0 { format!("On this computer ({n})") } else { "On this computer".to_string() };
            for (t, label) in [(ModelsTab::Recommended, "Recommended".to_string()), (ModelsTab::Hub, "Hugging Face".into()), (ModelsTab::Installed, on_pc)] {
                if ui.add(egui::Button::new(label).selected(tab == t).min_size(Vec2::new(120.0, 30.0))).clicked() {
                    app.dialogs.models_tab = t;
                }
            }
        });
        ui.add_space(6.0);
        let height = (ctx.content_rect().height() - 190.0).clamp(220.0, 640.0);
        egui::ScrollArea::vertical().id_salt(("models", tab as u8)).max_height(height).min_scrolled_height(height).auto_shrink([false, false]).show(ui, |ui| {
            ui.set_max_width(ui.available_width() - 14.0);
            let installed: std::collections::HashSet<String> = app.models.iter().flat_map(|m| [m.to_lowercase(), base_name(m).to_lowercase()]).collect();
            let here = app.ollama_is_here();
            if app.ollama.updating.is_some() && tab != ModelsTab::Installed {
                ollama_row(app, ui);
            }
            // Downloads in progress stay at the top, wherever they were started.
            let mut running: Vec<String> = app.downloads.keys().filter(|k| !RECOMMENDED.iter().any(|r| r.name == k.as_str())).cloned().collect();
            running.sort();
            if tab == ModelsTab::Hub && app.hub.result.is_none() {
                running.retain(|k| !SUGGESTED.iter().any(|s| s.pull == k));
            }
            if !running.is_empty() {
                ui.add_space(10.0);
                ui.label(kit::display("Downloading", 17.0));
                for name in running {
                    download_row(app, ui, Row { name: &name, title: &display_name(&name), blurb: "", size: None, fit: None, best: false, installed: false });
                }
            }
            let mut remove = None;
            match tab {
                ModelsTab::Recommended => {
                    let mut intro = "Models run on this computer, so the first download takes a few minutes. Bigger models answer better but need more memory.".to_string();
                    if here && app.machine.ram > 0 {
                        intro += &format!(" This computer has {}.", app.machine.describe());
                    }
                    ui.add(egui::Label::new(RichText::new(intro).color(p.muted)).wrap());
                    ui.add_space(10.0);
                    ui.label(kit::display(if coding { "Recommended for Code mode" } else { "Recommended" }, 17.0));
                    if coding {
                        ui.label(RichText::new("Coding models are listed first. They read and change code far more reliably.").color(p.muted));
                    }
                    let best = best_pick(app, coding);
                    let fit = |app: &FleeceApp, r: &Pick| here.then(|| app.machine.fit(r.size, r.mixture)).flatten();
                    let mut list: Vec<Pick> = RECOMMENDED.to_vec();
                    list.sort_by_key(|r| (Some(r.name) != best, fit(app, r) == Some(Fit::TooBig), r.coding != coding));
                    for r in list {
                        let fit = fit(app, &r);
                        download_row(app, ui, Row { name: r.name, title: r.name, blurb: r.blurb, size: Some(r.size), fit, best: best == Some(r.name), installed: installed.contains(r.name) });
                    }
                    ui.add_space(12.0);
                    ui.label(kit::display("Any other model", 17.0));
                    ui.label(RichText::new("Type a name from ollama.com/library, such as phi4-mini.").color(p.muted));
                    ui.horizontal(|ui| {
                        let r = ui.add(egui::TextEdit::singleline(&mut app.dialogs.custom_model).hint_text("Model name").desired_width(400.0));
                        let go = ui.add_enabled(!app.dialogs.custom_model.trim().is_empty(), egui::Button::new("Download")).clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                        if go {
                            let name = std::mem::take(&mut app.dialogs.custom_model);
                            app.download(&name);
                        }
                    });
                }
                ModelsTab::Hub => hub(app, ui, &installed),
                ModelsTab::Installed => {
                    ollama_row(app, ui);
                    if let Some(e) = &app.models_error {
                        ui.label(RichText::new("Ollama is not running").strong());
                        ui.label(RichText::new(e).color(p.muted));
                    } else if app.models.is_empty() {
                        ui.label(RichText::new("No models yet").strong());
                        ui.label(RichText::new("Pick one under Recommended to get started.").color(p.muted));
                    }
                    for m in &app.models {
                        ui.horizontal(|ui| {
                            ui.set_min_height(36.0);
                            ui.label(RichText::new(display_name(m)).strong()).on_hover_text(m);
                            ui.label(RichText::new(human(app.sizes.get(m).copied().unwrap_or(0))).color(p.muted));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if kit::icon_button_sized(ui, icons::TRASH, "Remove from this computer", 16.0, true, None).clicked() {
                                    remove = Some(m.clone());
                                }
                            });
                        });
                    }
                }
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

/// Ollama's version, and updating it.
fn ollama_row(app: &mut FleeceApp, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    if app.ollama.version.is_none() && app.ollama.updating.is_none() {
        return;
    }
    let here = app.ollama_is_here();
    kit::card(ui).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.set_min_height(32.0);
            if let Some(status) = app.ollama.updating.clone() {
                ui.spinner();
                ui.label(RichText::new("Updating Ollama").strong());
                ui.label(RichText::new(status).color(p.muted));
                if updater::way() == updater::Way::Installer {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Cancel").clicked() {
                            app.ollama.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                        }
                    });
                }
                return;
            }
            let version = app.ollama.version.clone().unwrap_or_default();
            ui.label(RichText::new(format!("Ollama {version}")).strong());
            let newer = match &app.ollama.latest {
                Some(Ok(l)) if updater::older(&version, l) => Some(l.clone()),
                _ => None,
            };
            let note = match &app.ollama.latest {
                Some(Ok(l)) if newer.is_some() => format!("{l} is available"),
                Some(Ok(_)) => "Up to date".into(),
                Some(Err(e)) => e.clone(),
                None if !here => "On another computer. Update it there.".into(),
                None => "Newer models may need a newer version.".into(),
            };
            ui.label(RichText::new(note).size(12.5).color(p.muted));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if app.ollama.checking {
                    ui.spinner();
                } else if newer.is_some() && here {
                    if kit::suggested_button(ui, "Update").clicked() {
                        app.dialogs.update_ollama = Some(AskUpdate { model: None, text: format!("You have {version}. The newest is {}.", newer.unwrap()) });
                    }
                } else if here && ui.button("Check for updates").clicked() {
                    app.check_ollama();
                }
            });
        });
    });
    ui.add_space(8.0);
}

fn update_ollama(app: &mut FleeceApp, ctx: &egui::Context) {
    let Some(ask) = &app.dialogs.update_ollama else { return };
    let how = match updater::way() {
        updater::Way::Script => "Fleece can update it with Ollama's own installer. Your system will ask for your password, and the download is about 2 GB.",
        updater::Way::Installer => "Fleece can download Ollama's own installer and open it for you. The download can be up to about 2 GB.",
        updater::Way::Page => "Ollama wasn't installed with its own installer here, so update it the way you installed it, or see its download page.",
    };
    // Ollama's message already says where to get it by hand; here there's a button for that.
    let text = ask.text.replace(" Update Ollama from ollama.com/download, then try again.", "");
    let after = if ask.model.is_some() && updater::way() != updater::Way::Page { " The model starts downloading afterwards." } else { "" };
    let body = format!("{text}\n\n{how}{after} Your models and chats stay as they are.");
    let main = if updater::way() == updater::Way::Page { "Open the page" } else { "Update Ollama" };
    match modal(ctx, "update-ollama", "Update Ollama?", &body, &[("Not now", false), (main, true)]) {
        Some(1) => {
            let ask = app.dialogs.update_ollama.take().unwrap();
            app.update_ollama(ask.model);
        }
        Some(_) => app.dialogs.update_ollama = None,
        None => {}
    }
}

fn remove_model(app: &mut FleeceApp, ctx: &egui::Context) {
    let Some(name) = app.dialogs.remove_model.clone() else { return };
    let shown = display_name(&name);
    let body = format!("{shown} will be deleted from this computer, freeing {}. You can download it again later.", human(app.sizes.get(&name).copied().unwrap_or(0)));
    match modal(ctx, "remove-model", &format!("Remove {shown}?"), &body, &[("Cancel", false), ("Remove", true)]) {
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
            ui.label("Chat, code, pictures and speech with AI on your own computer.");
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
    kit::modal(ctx, "name-ask").show(ctx, |ui| {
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

