//! Code mode's window: header, file tree, tabs and editor, Run output, the assistant and
//! the status bar.

use std::path::{Path, PathBuf};

use egui::{Align, Color32, CornerRadius, FontId, Layout, Margin, RichText, Sense, Stroke, Ui, Vec2};
use fleece_core::edits::DiffKind;
use fleece_core::short;
use sedge_kit::{self as kit, icons};

use crate::app::FleeceApp;
use crate::code::{After, CardState, Item, NameAsk, NameKind, Part};

pub fn window(app: &mut FleeceApp, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    {
        let ws = app.code();
        for t in std::mem::take(&mut ws.toasts) {
            app.toast(t);
        }
    }
    app.code().check_cards();

    egui::Panel::top("code-header")
        .exact_size(48.0)
        .frame(egui::Frame::new().fill(p.header_bg).inner_margin(Margin::symmetric(10, 6)).stroke(Stroke::new(1.0, p.line)))
        .show(ui, |ui| ui.horizontal_centered(|ui| header(app, ui)));
    crate::chat_view::banner(app, ui);
    egui::Panel::bottom("code-status")
        .exact_size(28.0)
        .frame(egui::Frame::new().fill(p.header_bg).inner_margin(Margin::symmetric(12, 3)).stroke(Stroke::new(1.0, p.line)))
        .show(ui, |ui| status(app, ui));

    if app.code().project.is_none() {
        egui::CentralPanel::default().frame(egui::Frame::new().fill(p.view_bg)).show(ui, |ui| welcome(app, ui));
        crate::chat_view::toast(app, ui);
        return;
    }
    if app.code().show_tree {
        egui::Panel::left("code-tree")
            .default_size(250.0)
            .size_range(160.0..=480.0)
            .resizable(true)
            .frame(egui::Frame::new().fill(p.sidebar_bg).inner_margin(Margin::symmetric(8, 8)).stroke(Stroke::new(1.0, p.line)))
            .show(ui, |ui| tree(app, ui));
    }
    if app.code().show_ai {
        egui::Panel::right("code-ai")
            .default_size(400.0)
            .size_range(300.0..=720.0)
            .resizable(true)
            .frame(egui::Frame::new().fill(p.window_bg).stroke(Stroke::new(1.0, p.line)))
            .show(ui, |ui| assistant(app, ui));
    }
    if app.code().show_output {
        egui::Panel::bottom("code-output")
            .default_size(260.0)
            .size_range(120.0..=700.0)
            .resizable(true)
            .frame(egui::Frame::new().fill(p.view_bg).stroke(Stroke::new(1.0, p.line)))
            .show(ui, |ui| output(app, ui));
    }
    egui::CentralPanel::default().frame(egui::Frame::new().fill(p.view_bg)).show(ui, |ui| editor_area(app, ui));
    crate::chat_view::toast(app, ui);
}

// ---- header --------------------------------------------------------------------------------------

fn header(app: &mut FleeceApp, ui: &mut Ui) {
    let ws = app.code();
    let tip = if ws.show_tree { "Hide files" } else { "Show files" };
    if kit::icon_button(ui, icons::SIDEBAR_SIMPLE, tip).clicked() {
        ws.show_tree = !ws.show_tree;
    }
    if kit::icon_button(ui, icons::FOLDER_OPEN, "Open a project folder (Ctrl+O)").clicked() {
        ws.choose_project();
    }
    let recent: Vec<String> = app.config.recent_projects.iter().filter(|p| Path::new(p).is_dir()).take(8).cloned().collect();
    let more = kit::icon_button_sized(ui, icons::CARET_DOWN, "Recent projects", 13.0, !recent.is_empty(), Some("Open a folder first"));
    let mut pick = None;
    egui::Popup::menu(&more).show(|ui| {
        for r in &recent {
            if ui.button(short(r)).clicked() {
                pick = Some(PathBuf::from(r));
                ui.close();
            }
        }
    });
    if let Some(p) = pick {
        app.code().ask_open_project(p);
    }
    crate::chat_view::header_end(app, ui, |app, ui| {
        let ws = app.code();
        let tip = if ws.show_ai { "Hide the assistant (Ctrl+L focuses it)" } else { "Show the assistant (Ctrl+L)" };
        if selected_icon(ui, icons::CHAT_CENTERED_TEXT, tip, ws.show_ai).clicked() {
            ws.show_ai = !ws.show_ai;
        }
        let tip = "Output: what Run prints, and a place to type commands (Ctrl+`)";
        if selected_icon(ui, icons::TERMINAL_WINDOW, tip, ws.show_output).clicked() {
            ws.show_output = !ws.show_output;
        }
        ui.add_space(6.0);
        run_button(app, ui);
    });
}

fn selected_icon(ui: &mut Ui, icon: &str, tip: &str, on: bool) -> egui::Response {
    let p = kit::palette(ui.ctx());
    let r = kit::icon_button(ui, icon, tip);
    if on {
        ui.painter().circle_stroke(r.rect.center(), r.rect.width() / 2.0 - 1.0, Stroke::new(1.5, kit::mix(p.accent, p.header_bg, 0.3)));
    }
    r
}

fn run_button(app: &mut FleeceApp, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    let has_project = app.code().project.is_some();
    // Drawn right to left: the menu arrow, then Run.
    let arrow = ui.add_enabled(has_project, egui::Button::new(RichText::new(icons::CARET_DOWN).color(p.accent_fg)).fill(p.accent_bg).corner_radius(CornerRadius { nw: 0, sw: 0, ne: 10, se: 10 }).min_size(Vec2::new(26.0, 32.0)));
    let arrow = arrow.on_hover_text("More ways to run");
    ui.add_space(-ui.spacing().item_spacing.x + 1.0);
    let run = ui
        .add_enabled(has_project, egui::Button::new(RichText::new(format!("{}  Run", icons::PLAY)).color(p.accent_fg).strong()).fill(p.accent_bg).corner_radius(CornerRadius { nw: 10, sw: 10, ne: 0, se: 0 }).min_size(Vec2::new(70.0, 32.0)))
        .on_hover_text("Run (F5)")
        .on_disabled_hover_text("Run — open a project folder first");
    if run.clicked() {
        let config = app.config.clone();
        app.code().run(&config, 0);
    }
    let config = app.config.clone();
    let actions = app.code().actions(&config);
    let mut chosen = None;
    let mut settings = false;
    egui::Popup::menu(&arrow).show(|ui| {
        for (i, a) in actions.iter().enumerate() {
            if ui.button(&a.label).clicked() {
                chosen = Some(i);
                ui.close();
            }
        }
        if !actions.is_empty() {
            ui.separator();
        }
        if ui.button("Run settings…").clicked() {
            settings = true;
            ui.close();
        }
    });
    if let Some(i) = chosen {
        app.code().run(&config, i);
    }
    if settings {
        app.code().open_run_settings(&config);
    }
}

/// Code mode's entries in the main menu.
pub fn menu_items(app: &mut FleeceApp, ui: &mut Ui) {
    let config = app.config.clone();
    let ws = app.code();
    let has = ws.project.is_some();
    let tab = ws.tab().is_some();
    if ui.add_enabled(has, egui::Button::new(format!("{}  New file", icons::FILE_PLUS))).clicked() {
        ws.new_file();
        ui.close();
    }
    if ui.add_enabled(has, egui::Button::new(format!("{}  Go to file…", icons::MAGNIFYING_GLASS))).clicked() {
        ws.quick_open();
        ui.close();
    }
    if ui.add_enabled(tab, egui::Button::new(format!("{}  Save", icons::FLOPPY_DISK))).clicked() {
        let i = ws.current;
        ws.save_tab(i, false);
        ui.close();
    }
    if ui.add_enabled(tab, egui::Button::new(format!("{}  Save as…", icons::FLOPPY_DISK_BACK))).clicked() {
        let i = ws.current;
        ws.save_tab(i, true);
        ui.close();
    }
    if ui.add_enabled(tab, egui::Button::new(format!("{}  Save all", icons::FLOPPY_DISK))).clicked() {
        ws.save_all();
        ui.close();
    }
    ui.separator();
    if ui.add_enabled(tab, egui::Button::new(format!("{}  Find and replace", icons::SWAP))).clicked() {
        crate::code::open_find(ws, true);
        ui.close();
    }
    if ui.add_enabled(tab, egui::Button::new(format!("{}  Go to line…", icons::ARROW_DOWN))).clicked() {
        ws.goto = Some(String::new());
        ui.close();
    }
    if ui.add_enabled(has, egui::Button::new(format!("{}  Run settings…", icons::SLIDERS_HORIZONTAL))).clicked() {
        ws.open_run_settings(&config);
        ui.close();
    }
    if ui.add_enabled(has, egui::Button::new(format!("{}  Close project", icons::X))).clicked() {
        ws.with_saved(After::CloseProject);
        if ws.confirm.is_none() {
            app.after(After::CloseProject);
        }
        ui.close();
    }
    ui.separator();
}

// ---- welcome -------------------------------------------------------------------------------------

fn welcome(app: &mut FleeceApp, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() / 2.0 - 220.0).max(30.0));
        ui.label(RichText::new(icons::FOLDER_OPEN).size(56.0).color(p.muted));
        ui.add_space(6.0);
        ui.label(kit::display("Open a project", 28.0));
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new("Pick the folder you want to work in. Fleece shows its files, saves where you choose and runs your code from it.").color(p.muted)).wrap());
        ui.add_space(16.0);
        if kit::suggested_button(ui, "  Open folder…  ").clicked() {
            app.code().choose_project();
        }
        let recent: Vec<String> = app.config.recent_projects.iter().filter(|p| Path::new(p).is_dir()).take(8).cloned().collect();
        if !recent.is_empty() {
            ui.add_space(24.0);
            ui.set_max_width(440.0);
            ui.label(RichText::new("Recent projects").strong());
            ui.add_space(4.0);
            kit::card(ui).show(ui, |ui| {
                ui.set_width(440.0);
                for r in recent {
                    let name = Path::new(&r).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(440.0, 48.0), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(rect, CornerRadius::same(10), p.hover);
                    }
                    ui.painter().text(rect.left_center() + Vec2::new(16.0, 0.0), egui::Align2::LEFT_CENTER, icons::FOLDER, FontId::proportional(18.0), p.muted);
                    ui.painter().text(rect.left_top() + Vec2::new(44.0, 7.0), egui::Align2::LEFT_TOP, name, FontId::proportional(14.5), p.fg);
                    ui.painter().text(rect.left_bottom() + Vec2::new(44.0, -7.0), egui::Align2::LEFT_BOTTOM, short(&r), FontId::proportional(12.0), p.muted);
                    if resp.clicked() {
                        app.code().ask_open_project(PathBuf::from(&r));
                    }
                }
            });
        }
    });
}

// ---- file tree -------------------------------------------------------------------------------------

enum TreeAct {
    Open(PathBuf),
    Toggle(PathBuf),
    Ask(NameAsk),
    Trash(PathBuf),
    RunFrom(PathBuf),
}

fn tree(app: &mut FleeceApp, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    let root = app.code().project.clone().unwrap();
    let mut acts = vec![];
    ui.horizontal(|ui| {
        let name = root.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        ui.label(RichText::new(name).strong().size(15.0));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if kit::icon_button_sized(ui, icons::FOLDER_PLUS, "New folder", 16.0, true, None).clicked() {
                acts.push(TreeAct::Ask(NameAsk { kind: NameKind::NewFolder(root.clone()), name: String::new() }));
            }
            if kit::icon_button_sized(ui, icons::FILE_PLUS, "New file", 16.0, true, None).clicked() {
                acts.push(TreeAct::Ask(NameAsk { kind: NameKind::NewFile(root.clone()), name: String::new() }));
            }
        });
    });
    ui.add(egui::Label::new(RichText::new(short(&root.to_string_lossy())).size(12.0).color(p.muted)).truncate()).on_hover_text(root.to_string_lossy());
    ui.add_space(4.0);
    let current = app.code().tab().and_then(|t| t.path.clone());
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        tree_dir(app, ui, &root, 0, current.as_deref(), &mut acts);
    });
    for a in acts {
        match a {
            TreeAct::Open(path) => {
                app.code().open_file(&path);
            }
            TreeAct::Toggle(path) => {
                let ex = &mut app.code().tree.expanded;
                if !ex.remove(&path) {
                    ex.insert(path);
                }
            }
            TreeAct::Ask(a) => app.code().name_ask = Some(a),
            TreeAct::Trash(p) => app.code().trash_ask = Some(p),
            TreeAct::RunFrom(p) => app.set_run_folder(&p),
        }
    }
}

fn tree_dir(app: &mut FleeceApp, ui: &mut Ui, dir: &Path, depth: usize, current: Option<&Path>, acts: &mut Vec<TreeAct>) {
    let p = kit::palette(ui.ctx());
    let entries = app.code().tree.list(dir);
    for (path, is_dir) in entries {
        let open = is_dir && app.code().tree.expanded.contains(&path);
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::click());
        let selected = current == Some(path.as_path());
        if selected {
            ui.painter().rect_filled(rect, CornerRadius::same(6), kit::mix(p.sidebar_bg, p.fg, 0.12));
        } else if resp.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(6), p.hover);
        }
        let x = rect.left() + 6.0 + depth as f32 * 16.0;
        if is_dir {
            ui.painter().text(egui::pos2(x + 6.0, rect.center().y), egui::Align2::CENTER_CENTER, if open { icons::CARET_DOWN } else { icons::CARET_RIGHT }, FontId::proportional(12.0), p.muted);
        }
        let icon = if is_dir { if open { icons::FOLDER_OPEN } else { icons::FOLDER } } else { icons::FILE_TEXT };
        ui.painter().text(egui::pos2(x + 24.0, rect.center().y), egui::Align2::CENTER_CENTER, icon, FontId::proportional(16.0), p.muted);
        let clip = ui.painter().with_clip_rect(rect.shrink2(Vec2::new(2.0, 0.0)));
        clip.text(egui::pos2(x + 38.0, rect.center().y), egui::Align2::LEFT_CENTER, &name, FontId::proportional(14.0), p.fg);
        if resp.clicked() {
            acts.push(if is_dir { TreeAct::Toggle(path.clone()) } else { TreeAct::Open(path.clone()) });
        }
        let folder = if is_dir { path.clone() } else { path.parent().map(Path::to_path_buf).unwrap_or_default() };
        resp.context_menu(|ui| {
            if ui.button(format!("{}  New file here", icons::FILE_PLUS)).clicked() {
                acts.push(TreeAct::Ask(NameAsk { kind: NameKind::NewFile(folder.clone()), name: String::new() }));
                ui.close();
            }
            if ui.button(format!("{}  New folder here", icons::FOLDER_PLUS)).clicked() {
                acts.push(TreeAct::Ask(NameAsk { kind: NameKind::NewFolder(folder.clone()), name: String::new() }));
                ui.close();
            }
            ui.separator();
            if ui.button(format!("{}  Rename…", icons::PENCIL_SIMPLE)).clicked() {
                acts.push(TreeAct::Ask(NameAsk { kind: NameKind::Rename(path.clone()), name: name.clone() }));
                ui.close();
            }
            if ui.button(format!("{}  Move to trash", icons::TRASH)).clicked() {
                acts.push(TreeAct::Trash(path.clone()));
                ui.close();
            }
            ui.separator();
            if ui.button(format!("{}  Copy path", icons::COPY)).clicked() {
                ui.ctx().copy_text(path.to_string_lossy().to_string());
                ui.close();
            }
            if ui.button(format!("{}  Show in files", icons::FOLDER_OPEN)).clicked() {
                let _ = open::that_detached(&folder);
                ui.close();
            }
            if is_dir && ui.button(format!("{}  Run commands from here", icons::TERMINAL_WINDOW)).clicked() {
                acts.push(TreeAct::RunFrom(path.clone()));
                ui.close();
            }
        });
        if open {
            tree_dir(app, ui, &path, depth + 1, current, acts);
        }
    }
}

// ---- editor area ---------------------------------------------------------------------------------

fn editor_area(app: &mut FleeceApp, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    if app.code().tabs.is_empty() {
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() / 2.0 - 60.0).max(20.0));
            ui.label(RichText::new(icons::FILE_TEXT).size(44.0).color(p.muted));
            ui.label(kit::display("No file open", 22.0));
            ui.label(RichText::new("Pick a file on the left, or press Ctrl+P to find one by name.").color(p.muted));
        });
        return;
    }
    tab_bar(app, ui);
    if app.code().find.open {
        find_bar(app, ui);
    }
    let ws = app.code();
    let i = ws.current.min(ws.tabs.len() - 1);
    ws.current = i;
    let find = std::mem::take(&mut ws.find);
    let ask = crate::editor::show(ui, &mut ws.tabs[i], &find);
    ws.find = find;
    match ask {
        Some(crate::editor::EditorAsk::Assistant) => {
            ws.show_ai = true;
            ws.ai.focus = true;
        }
        Some(crate::editor::EditorAsk::Quick(k)) => app.quick(k),
        None => {}
    }
}

fn tab_bar(app: &mut FleeceApp, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    let ws = app.code();
    let mut close = None;
    let mut select = None;
    egui::Frame::new().fill(p.window_bg).inner_margin(Margin::symmetric(4, 0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        egui::ScrollArea::horizontal().id_salt("tabs").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (i, t) in ws.tabs.iter().enumerate() {
                    let on = i == ws.current;
                    let title = format!("{}{}", if t.modified { "● " } else { "" }, t.title());
                    let w = ui.painter().layout_no_wrap(title.clone(), FontId::proportional(13.5), p.fg).size().x + 52.0;
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w.max(100.0), 36.0), Sense::click());
                    let resp = resp.on_hover_text(t.path.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|| "Not saved yet".into()));
                    if on {
                        ui.painter().rect_filled(rect.shrink2(Vec2::new(0.0, 3.0)), CornerRadius::same(8), p.view_bg);
                    } else if resp.hovered() {
                        ui.painter().rect_filled(rect.shrink2(Vec2::new(0.0, 3.0)), CornerRadius::same(8), p.hover);
                    }
                    ui.painter().text(rect.left_center() + Vec2::new(14.0, 0.0), egui::Align2::LEFT_CENTER, title, FontId::proportional(13.5), if on { p.fg } else { p.muted });
                    let x = egui::Rect::from_center_size(rect.right_center() - Vec2::new(16.0, 0.0), Vec2::splat(22.0));
                    let xr = ui.interact(x, ui.scope_id().with(("close-tab", t.id)), Sense::click()).on_hover_text("Close (Ctrl+W)");
                    if xr.hovered() {
                        ui.painter().circle_filled(x.center(), 11.0, kit::mix(p.view_bg, p.fg, 0.12));
                    }
                    if on || resp.hovered() || xr.hovered() {
                        ui.painter().text(x.center(), egui::Align2::CENTER_CENTER, icons::X, FontId::proportional(13.0), p.muted);
                    }
                    if xr.clicked() || resp.middle_clicked() {
                        close = Some(i);
                    } else if resp.clicked() {
                        select = Some(i);
                    }
                }
            });
        });
    });
    if let Some(i) = select {
        ws.current = i;
    }
    if let Some(i) = close {
        ws.with_saved(After::CloseTab(i));
    }
}

fn find_bar(app: &mut FleeceApp, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    let ctx = ui.ctx().clone();
    let ws = app.code();
    let i = ws.current;
    let mut find = std::mem::take(&mut ws.find);
    let tab = &mut ws.tabs[i];
    egui::Frame::new().fill(p.window_bg).inner_margin(Margin::symmetric(10, 6)).stroke(Stroke::new(1.0, p.line)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut find.query).hint_text("Find").desired_width(260.0));
            if find.focus {
                r.request_focus();
                find.focus = false;
            }
            if r.changed() {
                find.message.clear();
                crate::editor::step(&ctx, tab, &mut find, true);
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                let back = ui.input(|i| i.modifiers.shift);
                crate::editor::step(&ctx, tab, &mut find, !back);
                r.request_focus();
            }
            ui.label(RichText::new(crate::editor::count_message(tab, &find)).size(12.5).color(p.muted));
            if ui.add(egui::Button::new("Aa").selected(find.case)).on_hover_text("Match case").clicked() {
                find.case = !find.case;
                find.message.clear();
            }
            if kit::icon_button_sized(ui, icons::ARROW_UP, "Previous (Shift+Enter)", 15.0, true, None).clicked() {
                crate::editor::step(&ctx, tab, &mut find, false);
            }
            if kit::icon_button_sized(ui, icons::ARROW_DOWN, "Next (Enter)", 15.0, true, None).clicked() {
                crate::editor::step(&ctx, tab, &mut find, true);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if kit::icon_button_sized(ui, icons::X, "Close (Esc)", 15.0, true, None).clicked() {
                    find.open = false;
                }
                if !find.replace_mode && ui.small_button("Replace…").clicked() {
                    find.replace_mode = true;
                }
            });
        });
        if find.replace_mode {
            ui.horizontal(|ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut find.replacement).hint_text("Replace with").desired_width(260.0));
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    crate::editor::replace_one(&ctx, tab, &mut find);
                }
                if ui.button("Replace").clicked() {
                    crate::editor::replace_one(&ctx, tab, &mut find);
                }
                if ui.button("Replace all").clicked() {
                    crate::editor::replace_all(tab, &mut find);
                }
            });
        }
    });
    ws.find = find;
}

// ---- output ----------------------------------------------------------------------------------------

fn output(app: &mut FleeceApp, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    let mut ask = false;
    let mut command = None;
    let config = app.config.clone();
    let run_folder = app.code().run_folder(&config);
    let ws = app.code.as_mut().unwrap();
    egui::Frame::new().inner_margin(Margin::symmetric(10, 4)).show(ui, |ui| {
        let w = ui.available_width();
        ui.allocate_ui_with_layout(Vec2::new(w, 30.0), Layout::right_to_left(Align::Center), |ui| {
            if kit::icon_button_sized(ui, icons::X, "Hide", 15.0, true, None).clicked() {
                ws.show_output = false;
            }
            if kit::icon_button_sized(ui, icons::BROOM, "Clear", 15.0, true, None).clicked() {
                ws.output.text.lock().unwrap().clear();
            }
            let running = ws.output.job.is_some();
            if kit::icon_button_sized(ui, icons::STOP, "Stop the running program", 15.0, running, Some("nothing is running")).clicked() {
                ws.stop_command();
            }
            if ui.button(format!("{}  Ask AI about this output", icons::SPARKLE)).clicked() {
                ask = true;
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.label(RichText::new("Output").strong());
                let status = match (&ws.output.job, ws.output.exit) {
                    (Some(_), _) => format!("Running: {}", ws.output.status),
                    (None, Some(0)) => format!("Finished: {}", ws.output.status),
                    (None, Some(c)) => format!("Stopped ({c}): {}", ws.output.status),
                    _ => "Run prints here. You can also type a command below.".into(),
                };
                ui.add(egui::Label::new(RichText::new(status).size(12.5).color(p.muted)).truncate());
            });
        });
    });
    // First, at its own height: guessing it made the whole panel grow a little every frame.
    egui::Panel::bottom("code-output-input").resizable(false).show_separator_line(false).frame(egui::Frame::new().inner_margin(Margin::symmetric(10, 4))).show(ui, |ui| {
        ui.horizontal(|ui| {
            let running = ws.output.job.is_some();
            ui.label(RichText::new(if running { icons::ARROW_RIGHT } else { "$" }).font(FontId::monospace(13.0)).color(p.muted));
            let hint = if running { "Type input for the program and press Enter" } else { "Type a command and press Enter" };
            let r = ui.add(egui::TextEdit::singleline(&mut ws.output.input).hint_text(hint).font(FontId::monospace(13.0)).desired_width(f32::INFINITY));
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                let line = std::mem::take(&mut ws.output.input);
                if let Some(job) = &mut ws.output.job {
                    ws.output.text.lock().unwrap().push_str(&format!("{line}\n"));
                    job.send(&line);
                } else if !line.trim().is_empty() {
                    command = Some(line.trim().to_string());
                }
                r.request_focus();
            }
        });
    });
    let text = ws.output.text.lock().unwrap().clone();
    egui::ScrollArea::both().id_salt("output").stick_to_bottom(true).auto_shrink([false, false]).max_height(ui.available_height()).show(ui, |ui| {
        egui::Frame::new().inner_margin(Margin::symmetric(12, 4)).show(ui, |ui| {
            ui.style_mut().interaction.selectable_labels = true;
            ui.add(egui::Label::new(RichText::new(text).font(FontId::monospace(13.0))).extend());
        });
    });
    if let Some(c) = command {
        app.code().start_command(&c, &run_folder);
    }
    if ask {
        app.ask_about_output();
    }
}

// ---- status bar ------------------------------------------------------------------------------------

fn status(app: &mut FleeceApp, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    let config = app.config.clone();
    let ws = app.code();
    let small = |t: String| RichText::new(t).size(12.5).color(p.muted);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if ws.project.is_some() {
            let where_ = ws.run_folder(&config);
            if ui.add(egui::Button::new(small(format!("Runs in {}", short(&where_)))).frame(false)).on_hover_text(format!("Run starts in {where_}. Click to change.")).clicked() {
                ws.open_run_settings(&config);
            }
        }
        if let Some(url) = ws.preview_url.clone() {
            if ui.add(egui::Button::new(small(format!("{}  Live preview", icons::GLOBE))).frame(false)).on_hover_text(format!("Open {url} again")).clicked() {
                let _ = open::that_detached(url);
            }
        }
        if let Some(t) = ws.tab().filter(|_| ws.project.is_some()) {
            ui.label(small(t.language_name().to_string()));
            ui.label(small(format!("Ln {}, Col {}", t.cursor.0, t.cursor.1)));
            if let Some(path) = t.path.clone() {
                if kit::icon_button_sized(ui, icons::COPY, "Copy full path", 13.0, true, None).clicked() {
                    ui.ctx().copy_text(path.to_string_lossy().to_string());
                    ws.toast("Path copied");
                }
            }
        }
        let tab = if ws.project.is_some() { ws.tab() } else { None };
        let (path, full) = match tab {
            Some(t) => match &t.path {
                Some(p) => (short(&p.to_string_lossy()), p.to_string_lossy().to_string()),
                None => ("Not saved yet. Ctrl+S picks where it goes.".into(), String::new()),
            },
            None => match &ws.project {
                Some(p) => (short(&p.to_string_lossy()), p.to_string_lossy().to_string()),
                None => ("No project open".into(), String::new()),
            },
        };
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            let r = ui.add(egui::Label::new(small(path)).truncate());
            if !full.is_empty() {
                r.on_hover_text(full);
            }
        });
    });
}

// ---- assistant ------------------------------------------------------------------------------------

enum AiAct {
    Apply(usize, usize),
    Reject(usize, usize),
    ApplyAll(usize),
    Retry,
    Quick(&'static str),
    Link(String),
}

fn assistant(app: &mut FleeceApp, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    let mut acts = vec![];
    egui::Frame::new().inner_margin(Margin::symmetric(14, 8)).show(ui, |ui| {
        ui.horizontal(|ui| {
            let on = app.code().agent.on;
            let waiting = !on && app.code().agent.waiting().is_some();
            for (label, agent, tip) in [("Ask", false, "Answers questions and suggests changes to the open file"), ("Agent", true, "Works on the project by itself: files, commands and fixes")] {
                let r = ui.selectable_label(on == agent, RichText::new(label).strong());
                if agent && waiting {
                    ui.painter().circle_filled(r.rect.right_top() + Vec2::new(-4.0, 5.0), 4.0, p.accent);
                }
                if r.on_hover_text(if agent && waiting { "The agent is waiting for your answer" } else { tip }).clicked() && on != agent {
                    app.code().agent.on = agent;
                    app.config.agent_on = agent;
                    app.save_config();
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if kit::icon_button_sized(ui, icons::BROOM, "Start a new conversation", 16.0, true, None).clicked() {
                    if app.code().agent.on {
                        app.code().agent.reset();
                    } else {
                        app.code().ai.reset();
                    }
                }
                let working = app.code().agent.working();
                let ai = &app.code().ai;
                let current = ai.model.clone();
                let models = ai.models.clone();
                let mut pick = None;
                ui.add_enabled_ui(!models.is_empty() && !ai.streaming() && !working, |ui| {
                    egui::ComboBox::from_id_salt("code-model")
                        .selected_text(RichText::new(if current.is_empty() { "No models".into() } else { fleece_core::hub::display_name(&current) }).strong())
                        .height(320.0)
                        .show_ui(ui, |ui| {
                            for m in &models {
                                if ui.selectable_label(*m == current, fleece_core::hub::display_name(m)).clicked() {
                                    pick = Some(m.clone());
                                }
                            }
                        })
                        .response
                        .on_hover_text("Model for coding help");
                });
                if let Some(m) = pick {
                    app.pick_code_model(&m);
                }
            });
        });
    });
    ui.painter().hline(ui.max_rect().x_range(), ui.min_rect().bottom(), Stroke::new(1.0, p.line));

    let bottom_h = 150.0;
    egui::ScrollArea::vertical().id_salt("ai-scroll").stick_to_bottom(true).auto_shrink([false, false]).max_height(ui.available_height() - bottom_h).show(ui, |ui| {
        egui::Frame::new().inner_margin(Margin { left: 14, right: 14, top: 14, bottom: 30 }).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if app.code().agent.on {
                crate::agent::body(app, ui);
                return;
            }
            let ws = app.code.as_mut().unwrap();
            if ws.ai.items.is_empty() {
                ui.vertical_centered(|ui| {
                    ui.add_space(30.0);
                    ui.add(egui::Image::new(egui::include_image!("../assets/fleece-256.png")).fit_to_exact_size(Vec2::splat(48.0)));
                    ui.add_space(6.0);
                    ui.add(egui::Label::new(RichText::new("Ask about the open file, or select code and right-click for quick actions. Suggested changes wait for you to apply them.").color(p.muted)).wrap());
                    ui.add_space(10.0);
                    for (key, label) in [("explain", "Explain this file"), ("fix", "Find and fix bugs"), ("comment", "Add comments")] {
                        if ui.add(egui::Button::new(label).corner_radius(CornerRadius::same(10)).min_size(Vec2::new(0.0, 32.0))).clicked() {
                            acts.push(AiAct::Quick(key));
                        }
                        ui.add_space(2.0);
                    }
                });
            }
            let streaming = ws.ai.streaming();
            let n = ws.ai.items.len();
            for (i, item) in ws.ai.items.iter().enumerate() {
                match item {
                    Item::User { text, note } => {
                        crate::chat_view::user_bubble(ui, text, 0.85);
                        if let Some(n) = note {
                            ui.with_layout(Layout::top_down(Align::Max), |ui| ui.label(RichText::new(n).size(12.0).color(p.muted)));
                        }
                    }
                    Item::Reply(r) => {
                        let live = streaming && i == n - 1;
                        if live && r.content.is_empty() && r.thinking.is_empty() {
                            ui.add(egui::Spinner::new().size(18.0).color(p.muted));
                        }
                        if !r.thinking.is_empty() {
                            egui::CollapsingHeader::new(RichText::new(if live && r.content.is_empty() { "Thinking…" } else { "Thinking" }).color(p.muted)).id_salt(("ai-think", i)).show(ui, |ui| {
                                ui.add(egui::Label::new(RichText::new(r.thinking.trim()).size(13.5).color(p.muted)).wrap());
                            });
                        }
                        if !r.done {
                            for seg in fleece_core::edits::split(&r.content, false) {
                                match seg {
                                    fleece_core::edits::Segment::Text(t) => md(ui, &mut app.md, &mut app.copied, &t, i, 0, &mut acts),
                                    _ => {
                                        ui.horizontal(|ui| {
                                            ui.add(egui::Spinner::new().size(14.0));
                                            ui.label(RichText::new("Writing a change… It's shown when the answer finishes.").color(p.muted));
                                        });
                                    }
                                }
                            }
                        } else {
                            for (k, part) in r.parts.iter().enumerate() {
                                match part {
                                    Part::Text(t) => md(ui, &mut app.md, &mut app.copied, t, i, k, &mut acts),
                                    Part::Card(c) => card(ui, r.path.as_deref(), &r.cards[*c], i, *c, &mut acts),
                                }
                            }
                            let waiting = r.cards.iter().filter(|c| c.state == CardState::Waiting && c.problem.is_none()).count();
                            if waiting > 1 && kit::suggested_button(ui, "Apply all changes").clicked() {
                                acts.push(AiAct::ApplyAll(i));
                            }
                            if let Some(e) = &r.error {
                                ui.label(RichText::new(e).color(Color32::from_rgb(0xd0, 0x4a, 0x3a)));
                            }
                            if let Some(s) = &r.stats {
                                ui.label(RichText::new(s).size(12.0).color(p.muted));
                            }
                        }
                    }
                }
                ui.add_space(16.0);
            }
        });
    });

    // The context chip and the message box.
    egui::Frame::new().inner_margin(Margin { left: 10, right: 10, top: 4, bottom: 10 }).show(ui, |ui| {
        let agent = app.code().agent.on;
        if agent {
            crate::agent::controls(app, ui);
        }
        let ws = app.code.as_mut().unwrap();
        let chip = match ws.tab() {
            None => None,
            Some(t) if !ws.ai.include_file => Some(format!("{}  Include {}", icons::PLUS, t.title())),
            Some(t) => Some(match &t.selection {
                Some((_, a, b)) if a == b => format!("{} · line {a}  {}", t.title(), icons::X),
                Some((_, a, b)) => format!("{} · lines {a}–{b}  {}", t.title(), icons::X),
                None => format!("{}  {}", t.title(), icons::X),
            }),
        };
        if !agent {
            let text = chip.clone().unwrap_or_else(|| "No file open".into());
            let r = ui.add_enabled(chip.is_some(), egui::Button::new(RichText::new(text).size(12.5)).corner_radius(CornerRadius::same(12)));
            if r.on_hover_text("What the assistant can see. Click to include or leave out the file.").clicked() {
                ws.ai.include_file = !ws.ai.include_file;
            }
        }
        ui.add_space(4.0);
        let id = egui::Id::unique("ai-input");
        let focused = ui.ctx().memory(|m| m.has_focus(id));
        let mut send = focused && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        egui::Frame::new()
            .fill(if p.dark { kit::mix(p.window_bg, p.fg, 0.05) } else { kit::mix(p.window_bg, Color32::WHITE, 0.6) })
            .corner_radius(CornerRadius::same(16))
            .stroke(Stroke::new(1.0, if focused { kit::mix(p.accent, p.window_bg, 0.3) } else { p.line }))
            .inner_margin(Margin { left: 14, right: 8, top: 10, bottom: 8 })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let r = egui::ScrollArea::vertical()
                    .id_salt("ai-input-scroll")
                    .max_height(140.0)
                    .show(ui, |ui| ui.add(egui::TextEdit::multiline(&mut ws.ai.input).id(id).hint_text(if agent { "What should it build or change?" } else { "Ask about this code…" }).frame(egui::Frame::NONE).desired_rows(2).desired_width(f32::INFINITY).margin(Margin::ZERO)))
                    .inner;
                if ws.ai.focus {
                    r.request_focus();
                    ws.ai.focus = false;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (icon, tip) = if ws.ai.streaming() || ws.agent.working() { (icons::STOP, "Stop") } else { (icons::ARROW_UP, "Send") };
                    if kit::accent_button(ui, icon, tip, 32.0).clicked() {
                        send = true;
                    }
                });
            });
        if send {
            if ws.agent.working() {
                ws.agent.stop();
            } else if ws.ai.streaming() {
                ws.ai.stop(true);
            } else {
                let q = ws.ai.input.trim().to_string();
                if !q.is_empty() {
                    ws.ai.input.clear();
                    if agent {
                        app.agent_ask(&q);
                    } else {
                        app.ask(&q, "", None);
                    }
                }
            }
        }
    });

    for a in acts {
        match a {
            AiAct::Apply(i, c) => app.apply_card(i, c),
            AiAct::Reject(i, c) => {
                if let Some(Item::Reply(r)) = app.code().ai.items.get_mut(i) {
                    r.cards[c].state = CardState::Rejected;
                }
            }
            AiAct::ApplyAll(i) => {
                let n = match app.code().ai.items.get(i) {
                    Some(Item::Reply(r)) => r.cards.len(),
                    _ => 0,
                };
                for c in 0..n {
                    app.code().check_cards();
                    let ok = matches!(app.code().ai.items.get(i), Some(Item::Reply(r)) if r.cards[c].state == CardState::Waiting && r.cards[c].problem.is_none());
                    if ok {
                        app.apply_card(i, c);
                    }
                }
            }
            AiAct::Retry => app.ask(fleece_core::assistant::RETRY, "", Some(true)),
            AiAct::Quick(k) => app.quick(k),
            AiAct::Link(url) => {
                let _ = open::that_detached(url);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn md(ui: &mut Ui, cache: &mut crate::markdown::Cache, copied: &mut Option<(egui::Id, std::time::Instant)>, text: &str, i: usize, k: usize, acts: &mut Vec<AiAct>) {
    let blocks = cache.get(text);
    ui.vertical(|ui| {
        match crate::markdown::show(ui, &blocks, egui::Id::unique(("ai-md", i, k)), copied) {
            Some(crate::markdown::Click::Link(u)) => acts.push(AiAct::Link(u)),
            // Already in Code mode: copy instead.
            Some(crate::markdown::Click::OpenInCode(code, _)) => {
                ui.ctx().copy_text(code);
            }
            None => {}
        }
    });
}

fn card(ui: &mut Ui, path: Option<&Path>, c: &crate::code::Card, i: usize, n: usize, acts: &mut Vec<AiAct>) {
    let p = kit::palette(ui.ctx());
    let name = path.and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Untitled".into());
    let (status, tip) = match (c.state, &c.problem) {
        (CardState::Applied, _) => ("Applied · Ctrl+Z to undo".to_string(), None),
        (CardState::Rejected, _) => ("Rejected".to_string(), None),
        (CardState::Waiting, Some(e)) => ("Can't apply cleanly".to_string(), Some(e.clone())),
        (CardState::Waiting, None) => (c.label.clone(), None),
    };
    let faded = c.state != CardState::Waiting;
    kit::card(ui).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if faded {
            ui.set_opacity(0.7);
        }
        egui::Frame::new().inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(icons::PENCIL_SIMPLE_LINE).color(p.muted));
                ui.label(RichText::new(name).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let r = ui.label(RichText::new(status).size(12.0).color(p.muted));
                    if let Some(t) = &tip {
                        r.on_hover_text(t);
                    }
                });
            });
        });
        let bg = if p.dark { kit::mix(p.card_bg, Color32::BLACK, 0.25) } else { kit::mix(p.card_bg, p.fg, 0.03) };
        let (red, green) = if p.dark { (Color32::from_rgb(0xf0, 0x7a, 0x6e), Color32::from_rgb(0x6f, 0xcf, 0x97)) } else { (Color32::from_rgb(0xb4, 0x23, 0x18), Color32::from_rgb(0x1a, 0x7f, 0x37)) };
        egui::Frame::new().fill(bg).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::both().id_salt(("diff", i, n)).max_height(340.0).auto_shrink([false, true]).show(ui, |ui| {
                let mut job = egui::text::LayoutJob::default();
                for (kind, line) in fleece_core::edits::diff(&c.search, &c.replace) {
                    let (mark, color, fill) = match kind {
                        DiffKind::Same => ("  ", p.muted, Color32::TRANSPARENT),
                        DiffKind::Removed => ("- ", red, red.gamma_multiply(0.12)),
                        DiffKind::Added => ("+ ", green, green.gamma_multiply(0.12)),
                    };
                    job.append(&format!("{mark}{line}\n"), 0.0, egui::TextFormat { font_id: FontId::monospace(12.5), color, background: fill, ..Default::default() });
                }
                ui.add(egui::Label::new(job).extend().selectable(true));
            });
        });
        if c.state == CardState::Waiting {
            egui::Frame::new().inner_margin(Margin::symmetric(10, 8)).show(ui, |ui| {
                let w = ui.available_width();
                ui.allocate_ui_with_layout(Vec2::new(w, 34.0), Layout::right_to_left(Align::Center), |ui| {
                    let ok = c.problem.is_none();
                    let apply = ui.add_enabled(ok, egui::Button::new(RichText::new("Apply").strong().color(p.accent_fg)).fill(p.accent_bg).corner_radius(CornerRadius::same(10)).min_size(Vec2::new(74.0, 32.0)));
                    if apply.on_hover_text("Change the file. Ctrl+Z in the editor undoes it.").on_disabled_hover_text(c.problem.clone().unwrap_or_default()).clicked() {
                        acts.push(AiAct::Apply(i, n));
                    }
                    if ui.add(egui::Button::new("Reject").frame(false)).clicked() {
                        acts.push(AiAct::Reject(i, n));
                    }
                    if !ok && ui.button("Ask again").on_hover_text("Ask the model to write the change again against the file as it is now").clicked() {
                        acts.push(AiAct::Retry);
                    }
                });
            });
        }
    });
}

