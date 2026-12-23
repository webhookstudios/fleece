//! The chat window: the chats sidebar, the welcome page, the conversation and the composer.
//! Also the pieces both modes share: the Chat/Code switch, the main menu, the banner and toasts.

use egui::{Align, Color32, CornerRadius, FontId, Layout, Margin, RichText, Sense, Stroke, Ui, Vec2};
use fleece_core::files::{self, Attached};
use fleece_core::hub::display_name;
use sedge_kit::{self as kit, icons};

use crate::app::{FleeceApp, Mode};
use crate::markdown::Click;

const SIDEBAR_W: f32 = 268.0;
const SUGGESTIONS: &[&str] = &[
    "Explain how a neural network learns",
    "Write a Python script that renames files by date",
    "Give me ideas for a weekend project",
    "Help me plan a week of simple meals",
];

pub fn window(app: &mut FleeceApp, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    if app.sidebar {
        egui::Panel::left("chat-sidebar")
            .exact_size(SIDEBAR_W)
            .resizable(false)
            .frame(egui::Frame::new().fill(p.sidebar_bg).inner_margin(Margin::symmetric(10, 8)).stroke(Stroke::new(1.0, p.line)))
            .show(ui, |ui| sidebar(app, ui));
    }
    egui::Panel::top("chat-header")
        .exact_size(48.0)
        .frame(egui::Frame::new().fill(p.view_bg).inner_margin(Margin::symmetric(10, 6)))
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                let tip = if app.sidebar { "Hide the sidebar" } else { "Show the sidebar" };
                if kit::icon_button(ui, icons::SIDEBAR_SIMPLE, tip).clicked() {
                    app.sidebar = !app.sidebar;
                }
                header_end(app, ui, |_, _| {});
            });
        });
    banner(app, ui);
    egui::CentralPanel::default().frame(egui::Frame::new().fill(p.view_bg)).show(ui, |ui| {
        if app.is_welcome() {
            welcome(app, ui);
        } else {
            conversation(app, ui);
        }
    });
    toast(app, ui);
}

/// The middle of a header bar (the Chat/Code switch) and its right end (extra buttons, then
/// the main menu). `extra` draws right-to-left, before the menu.
pub fn header_end(app: &mut FleeceApp, ui: &mut Ui, extra: impl FnOnce(&mut FleeceApp, &mut Ui)) {
    let rect = ui.max_rect();
    // In the middle, or further left when the buttons at the end need the room.
    let end = match app.mode {
        Mode::Code => 275.0,
        Mode::Images => 255.0,
        _ => 80.0,
    } + if app.config.offline { 70.0 } else { 0.0 };
    let x = rect.center().x.min(rect.right() - end - 174.0);
    let center = egui::Rect::from_center_size(egui::pos2(x, rect.center().y), Vec2::new(348.0, 34.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(center), |ui| mode_switch(app, ui));
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let menu = kit::icon_button(ui, icons::LIST, "Main menu");
        main_menu(app, &menu);
        offline_switch(app, ui);
        extra(app, ui);
    });
}

/// On or off the internet, one click away in every tab.
fn offline_switch(app: &mut FleeceApp, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    let on = app.config.offline;
    let clicked = if on {
        let b = egui::Button::new(RichText::new(format!("{}  Offline", icons::WIFI_SLASH)).color(p.fg)).fill(kit::mix(p.view_bg, p.accent_bg, 0.45)).corner_radius(CornerRadius::same(9)).min_size(Vec2::new(0.0, 30.0));
        ui.add(b).on_hover_text("Offline mode is on: Fleece makes no internet connections. Click to turn it off.").clicked()
    } else {
        kit::icon_button(ui, icons::WIFI_HIGH, "Online, only for downloads and lookups you ask for.\nYour chats, files, pictures and speech are never sent.\nClick for Offline mode.").clicked()
    };
    if clicked {
        app.set_offline(!on);
    }
}

fn mode_switch(app: &mut FleeceApp, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, CornerRadius::same(10), kit::mix(p.view_bg, p.fg, if p.dark { 0.08 } else { 0.07 }));
    let part = rect.width() / 4.0;
    for (i, (mode, label, tip)) in [(Mode::Chat, "Chat", "Chat with a model"), (Mode::Code, "Code", "Edit and run code with the assistant beside you"), (Mode::Images, "Images", "Make pictures from words on this computer"), (Mode::Speech, "Speech", "Words into natural speech, and speech into words, on this computer")].into_iter().enumerate() {
        let r = egui::Rect::from_min_size(rect.min + Vec2::new(i as f32 * part, 0.0), Vec2::new(part, rect.height())).shrink(3.0);
        let resp = ui.interact(r, ui.scope_id().with(label), Sense::click()).on_hover_text(tip);
        let on = app.mode == mode;
        if on {
            ui.painter().rect_filled(r, CornerRadius::same(8), if p.dark { kit::mix(p.view_bg, p.fg, 0.2) } else { p.view_bg });
        } else if resp.hovered() {
            ui.painter().rect_filled(r, CornerRadius::same(8), kit::mix(p.view_bg, p.fg, 0.12));
        }
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, label, FontId::new(14.5, crate::app::bold_family()), if on { p.fg } else { p.muted });
        if resp.clicked() && !on {
            app.set_mode(mode);
        }
    }
}

fn main_menu(app: &mut FleeceApp, button: &egui::Response) {
    // A click on the themes header or switch keeps the menu open; the items close it themselves.
    egui::Popup::menu(button).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        let c = &mut app.config;
        if kit::shared::theme_section(ui, &mut app.follower, &mut c.theme, &mut c.scheme, &mut c.accent).changed {
            app.save_config();
        }
        ui.separator();
        if app.mode == Mode::Images {
            if ui.button(format!("{}  Image models and settings", icons::IMAGE)).clicked() {
                if let Some(images) = &mut app.images {
                    images.settings = true;
                }
                ui.close();
            }
        } else if app.mode == Mode::Chat {
            if ui.button(format!("{}  New chat", icons::PLUS)).clicked() {
                app.new_chat();
                ui.close();
            }
        } else if app.mode == Mode::Code {
            crate::code_view::menu_items(app, ui);
        }
        if ui.button(format!("{}  Get models…", icons::DOWNLOAD_SIMPLE)).clicked() {
            app.dialogs.models = Some(false);
            ui.close();
        }
        if ui.button(format!("{}  Settings", icons::GEAR)).clicked() {
            app.open_settings();
            ui.close();
        }
        if ui.button(format!("{}  About Fleece", icons::INFO)).clicked() {
            app.dialogs.about = true;
            ui.close();
        }
    });
}

/// "Can't reach Ollama" or "no models yet", under the header.
pub fn banner(app: &mut FleeceApp, ui: &mut Ui) {
    if !app.models_loaded || (app.models_error.is_none() && !app.models.is_empty()) {
        return;
    }
    let p = kit::palette(ui.ctx());
    let fill = kit::mix(p.accent_bg, p.view_bg, 0.75);
    egui::Panel::top(egui::Id::unique(("banner", app.mode == Mode::Code)))
        .frame(egui::Frame::new().fill(fill).inner_margin(Margin::symmetric(16, 8)))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (text, button) = match &app.models_error {
                    Some(e) => (format!("{e} Start Ollama, or install it from ollama.com/download."), "Try again"),
                    None => ("You have no models yet. Download one to start chatting.".to_string(), "Get a model"),
                };
                ui.add(egui::Label::new(RichText::new(text).color(p.fg)).wrap());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if kit::suggested_button(ui, button).clicked() {
                        if app.models_error.is_some() {
                            app.refresh_models();
                        } else {
                            app.dialogs.models = Some(app.mode == Mode::Code);
                        }
                    }
                });
            });
        });
}

// ---- sidebar ---------------------------------------------------------------------------------

fn sidebar(app: &mut FleeceApp, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add_space((ui.available_width() - 90.0) / 2.0);
        ui.add(egui::Image::new(egui::include_image!("../assets/fleece-256.png")).fit_to_exact_size(Vec2::splat(22.0)));
        ui.label(kit::display("Fleece", 18.0));
    });
    ui.add_space(10.0);
    let new = egui::Button::new(RichText::new(format!("{}  New chat", icons::PLUS)).strong()).min_size(Vec2::new(ui.available_width(), 38.0)).corner_radius(CornerRadius::same(10));
    if ui.add(new).on_hover_text("Start a new chat (Ctrl+N)").clicked() {
        app.new_chat();
    }
    ui.add_space(4.0);
    ui.add(egui::TextEdit::singleline(&mut app.search).hint_text(format!("{}  Search chats", icons::MAGNIFYING_GLASS)).desired_width(f32::INFINITY).margin(Margin::symmetric(10, 7)));
    ui.add_space(6.0);

    let footer = 26.0;
    let avail = ui.available_height() - footer;
    egui::ScrollArea::vertical().max_height(avail).auto_shrink([false, false]).show(ui, |ui| {
        let q = app.search.trim().to_lowercase();
        let now = chrono::Local::now();
        let today = now.date_naive().and_hms_opt(0, 0, 0).and_then(|d| d.and_local_timezone(chrono::Local).single()).map(|d| d.timestamp() as f64).unwrap_or(0.0);
        let mut last_bucket = "";
        let mut open = None;
        let mut act = None;
        let mut renaming = app.renaming.take();
        for c in &app.chats {
            if !q.is_empty() && !c.title.to_lowercase().contains(&q) {
                continue;
            }
            let bucket = if c.pinned { "Pinned" } else { fleece_core::store::bucket(c.updated, 0.0, today) };
            if bucket != last_bucket {
                ui.add_space(if last_bucket.is_empty() { 2.0 } else { 10.0 });
                ui.label(RichText::new(bucket.to_uppercase()).size(11.5).strong().color(p.muted));
                last_bucket = bucket;
            }
            if let Some((_, name)) = renaming.as_mut().filter(|(id, _)| *id == c.id) {
                let r = ui.add(egui::TextEdit::singleline(name).id(egui::Id::unique("rename-chat")).desired_width(f32::INFINITY).margin(Margin::symmetric(10, 7)));
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    act = Some((c.id.clone(), Act::Keep));
                } else if r.lost_focus() {
                    act = Some((c.id.clone(), Act::Rename(name.trim().into())));
                } else {
                    r.request_focus();
                }
                continue;
            }
            let selected = c.id == app.chat.id;
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
            // Its menu keeps it lit while open.
            let menu = egui::Id::unique(("chat-menu", &c.id));
            let hovered = ui.rect_contains_pointer(rect) || egui::Popup::is_id_open(ui.ctx(), menu);
            if selected || hovered {
                ui.painter().rect_filled(rect, CornerRadius::same(8), if selected { kit::mix(p.sidebar_bg, p.fg, 0.12) } else { p.hover });
            }
            let title_w = rect.width() - if hovered { 44.0 } else { 16.0 };
            let galley = ui.painter().layout(c.title.clone(), FontId::proportional(14.0), p.fg, title_w);
            let mut job_title = c.title.clone();
            if galley.rows.len() > 1 {
                // Shorten to one line.
                let mut n = job_title.chars().count();
                while n > 1 && ui.painter().layout_no_wrap(format!("{}…", job_title.chars().take(n).collect::<String>()), FontId::proportional(14.0), p.fg).size().x > title_w {
                    n -= 1;
                }
                job_title = format!("{}…", job_title.chars().take(n).collect::<String>().trim_end());
            }
            ui.painter().text(rect.left_center() + Vec2::new(10.0, 0.0), egui::Align2::LEFT_CENTER, job_title, FontId::proportional(14.0), p.fg);
            if hovered {
                let at = egui::Rect::from_center_size(rect.right_center() - Vec2::new(18.0, 0.0), Vec2::splat(26.0));
                let more = ui.interact(at, ui.scope_id().with(("more", &c.id)), Sense::click()).on_hover_text("Rename, pin, save or delete");
                if more.hovered() {
                    ui.painter().circle_filled(at.center(), 13.0, kit::mix(p.sidebar_bg, p.fg, 0.18));
                }
                ui.painter().text(at.center(), egui::Align2::CENTER_CENTER, icons::DOTS_THREE, FontId::proportional(18.0), p.muted);
                egui::Popup::menu(&more).id(menu).show(|ui| chat_menu(ui, c, &mut act));
            }
            resp.context_menu(|ui| chat_menu(ui, c, &mut act));
            if resp.clicked() && !selected {
                open = Some(c.id.clone());
            }
        }
        if app.chats.is_empty() {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| ui.label(RichText::new("Your chats appear here.").color(p.muted)));
        }
        if act.is_some() {
            renaming = None;
        }
        app.renaming = renaming;
        if let Some((id, act)) = act {
            match act {
                Act::Delete => app.delete_chat(&id),
                Act::Pin(on) => app.change_chat(&id, |c| c.pinned = on),
                Act::Save(word) => app.save_chat_as(&id, word),
                Act::Ask(name) => app.renaming = Some((id, name)),
                Act::Rename(name) if !name.is_empty() => app.change_chat(&id, |c| c.title = name.clone()),
                Act::Rename(_) | Act::Keep => {}
            }
        } else if let Some(id) = open {
            app.open_chat(&id);
        }
    });
    policies_link(app, ui);
}

/// What a chat's menu asked for.
enum Act {
    Ask(String),
    Rename(String),
    Keep,
    Pin(bool),
    Save(bool),
    Delete,
}

fn chat_menu(ui: &mut Ui, c: &fleece_core::ChatSummary, act: &mut Option<(String, Act)>) {
    let mut item = |ui: &mut Ui, icon: &str, label: &str, a: Act| {
        if ui.button(format!("{icon}  {label}")).clicked() {
            *act = Some((c.id.clone(), a));
            ui.close();
        }
    };
    item(ui, icons::PENCIL_SIMPLE, "Rename", Act::Ask(c.title.clone()));
    item(ui, icons::PUSH_PIN, if c.pinned { "Unpin" } else { "Pin to the top" }, Act::Pin(!c.pinned));
    item(ui, icons::FILE_DOC, "Save as Word", Act::Save(true));
    item(ui, icons::FILE_TEXT, "Save as Markdown", Act::Save(false));
    ui.separator();
    item(ui, icons::TRASH, "Delete", Act::Delete);
}

/// The small "Policies" link at the bottom left.
pub fn policies_link(app: &mut FleeceApp, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
        ui.add_space(2.0);
        let r = ui
            .add(egui::Label::new(RichText::new("Policies").size(12.0).color(p.muted)).sense(Sense::click()))
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Privacy, terms and credits");
        if r.hovered() {
            ui.painter().hline(r.rect.x_range(), r.rect.bottom() - 1.0, Stroke::new(1.0, p.muted));
        }
        if r.clicked() {
            app.dialogs.policies = true;
        }
    });
}

// ---- welcome and conversation ------------------------------------------------------------------

fn column(ui: &mut Ui, max: f32, add: impl FnOnce(&mut Ui)) {
    let w = ui.available_width();
    let inner = (w - 32.0).min(max);
    ui.horizontal_top(|ui| {
        ui.add_space(((w - inner) / 2.0).max(0.0));
        ui.vertical(|ui| {
            ui.set_width(inner);
            add(ui);
        });
    });
}

fn welcome(app: &mut FleeceApp, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    let h = ui.available_height();
    ui.add_space((h / 2.0 - 230.0).max(20.0));
    column(ui, 720.0, |ui| {
        ui.vertical_centered(|ui| {
            ui.add(egui::Image::new(egui::include_image!("../assets/fleece-256.png")).fit_to_exact_size(Vec2::splat(72.0)));
            ui.add_space(8.0);
            let hour = chrono::Timelike::hour(&chrono::Local::now());
            let part = if hour < 12 { "morning" } else if hour < 18 { "afternoon" } else { "evening" };
            ui.label(kit::display(format!("Good {part}"), 34.0));
            ui.add_space(2.0);
            ui.label(RichText::new("Your models run on this computer. What you type and add stays here.").size(15.0).color(p.muted));
        });
        ui.add_space(22.0);
        composer(app, ui, 3);
        ui.add_space(14.0);
        let mut send = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(10.0, 10.0);
            let total: f32 = SUGGESTIONS.iter().map(|s| ui.painter().layout_no_wrap(s.to_string(), FontId::new(14.0, crate::app::bold_family()), p.fg).size().x + 38.0).sum::<f32>() / 2.0;
            ui.add_space(((ui.available_width() - total) / 2.0).max(0.0));
            for (i, s) in SUGGESTIONS.iter().enumerate() {
                let b = egui::Button::new(RichText::new(*s).size(14.0).family(crate::app::bold_family())).corner_radius(CornerRadius::same(10)).min_size(Vec2::new(0.0, 36.0));
                if ui.add(b).clicked() {
                    send = Some(s.to_string());
                }
                if i == 1 {
                    ui.end_row();
                    ui.add_space(((ui.available_width() - total) / 2.0).max(0.0));
                }
            }
        });
        if let Some(s) = send {
            app.send_text(&s);
        }
    });
}

fn conversation(app: &mut FleeceApp, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    let files = !app.attached.is_empty() || app.attaching > 0;
    let dock_h = if files { 238.0 } else { 130.0 } + if app.folder.is_some() { 42.0 } else { 0.0 };
    let mut click = None;
    let mut regen = false;
    egui::ScrollArea::vertical()
        .id_salt(("chat", &app.chat.id))
        .stick_to_bottom(true)
        .auto_shrink([false, false])
        .max_height(ui.available_height() - dock_h)
        .show(ui, |ui| {
            ui.add_space(24.0);
            column(ui, 780.0, |ui| {
                let n = app.chat.messages.len();
                let last_assistant = app.chat.messages.iter().rposition(|m| m.role == "assistant");
                for i in 0..n {
                    let m = app.chat.messages[i].clone();
                    if m.role == "user" {
                        sent_files(app, ui, i, &m.files);
                        sent_message(app, ui, i, &m.content);
                    } else {
                        let live = app.live.is_some() && i == n - 1;
                        assistant(app, ui, i, &m, live, last_assistant == Some(i), &mut click, &mut regen);
                    }
                    ui.add_space(20.0);
                }
                ui.add_space(40.0);
            });
        });
    if regen {
        app.regenerate();
    }
    match click {
        Some(Click::OpenInCode(code, lang)) => app.open_in_code(&code, &lang),
        Some(Click::Link(url)) => {
            let _ = open::that_detached(url);
        }
        None => {}
    }
    ui.add_space(4.0);
    column(ui, 780.0, |ui| composer(app, ui, 1));
    let _ = p;
}

/// A small picture of an attached picture.
fn thumb(app: &mut FleeceApp, ui: &mut Ui, f: &Attached, most: Vec2) -> Option<egui::Response> {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    f.picture.hash(&mut h);
    let key = h.finish();
    if !app.pictures.contains_key(&key) {
        use base64::Engine as _;
        let bytes = base64::engine::general_purpose::STANDARD.decode(&f.picture).ok()?;
        let img = image::load_from_memory(&bytes).ok()?.thumbnail(640, 640).to_rgba8();
        let img = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], &img);
        app.pictures.insert(key, ui.ctx().load_texture("attached", img, egui::TextureOptions::LINEAR));
    }
    let t = &app.pictures[&key];
    let size = t.resolution_vec2();
    let size = size * (most.x / size.x).min(most.y / size.y).min(1.0);
    Some(ui.add(egui::Image::new((t.id(), size)).corner_radius(CornerRadius::same(12)).alt_text(&f.name)).on_hover_text(&f.name))
}

fn file_chip(ui: &mut Ui, name: &str, removable: bool) -> bool {
    let p = kit::palette(ui.ctx());
    let short: String = if name.chars().count() > 34 { name.chars().take(32).collect::<String>() + "…" } else { name.into() };
    let words = ui.painter().layout_no_wrap(short, egui::TextStyle::Button.resolve(ui.style()), p.fg);
    let size = Vec2::new(words.size().x + if removable { 64.0 } else { 44.0 }, 34.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.interact(rect, ui.scope_id().with(("file", rect.left() as i32, rect.top() as i32)), egui::Sense::hover()).on_hover_text(name);
    ui.painter().rect_filled(rect, CornerRadius::same(10), kit::mix(p.view_bg, p.fg, 0.08));
    ui.painter().text(rect.left_center() + Vec2::new(10.0, 0.0), egui::Align2::LEFT_CENTER, icons::FILE_TEXT, FontId::proportional(17.0), p.muted);
    ui.painter().galley(egui::pos2(rect.left() + 33.0, rect.center().y - words.size().y / 2.0), words, p.fg);
    if !removable {
        return false;
    }
    let at = egui::Rect::from_center_size(rect.right_center() - Vec2::new(17.0, 0.0), Vec2::splat(24.0));
    let x = ui.interact(at, ui.scope_id().with(("remove file", rect.left() as i32, rect.top() as i32)), Sense::click()).on_hover_text("Remove");
    ui.painter().text(at.center(), egui::Align2::CENTER_CENTER, icons::X, FontId::proportional(13.0), if x.hovered() { p.fg } else { p.muted });
    x.clicked()
}

/// The files that went with a message, above it.
fn sent_files(app: &mut FleeceApp, ui: &mut Ui, message: usize, files: &[Attached]) {
    if files.is_empty() {
        return;
    }
    ui.push_id(("files", message), |ui| {
        ui.with_layout(Layout::top_down(Align::Max), |ui| {
            for f in files {
                if f.is_picture() {
                    thumb(app, ui, f, Vec2::new(320.0, 240.0));
                } else {
                    let name = if f.is_gone() { format!("{} (not kept)", f.name) } else { f.name.clone() };
                    file_chip(ui, &name, false);
                }
            }
        });
    });
    ui.add_space(6.0);
}

/// The files waiting in the message box, and a way out when the model can't see pictures.
/// The folder this chat is about, and how far along reading it is.
fn folder_chip(app: &mut FleeceApp, ui: &mut Ui) {
    let Some(f) = app.folder.clone() else { return };
    let p = kit::palette(ui.ctx());
    let get = |n: &std::sync::atomic::AtomicUsize| n.load(std::sync::atomic::Ordering::Relaxed);
    let ready = f.ready.load(std::sync::atomic::Ordering::Relaxed);
    ui.horizontal(|ui| {
        ui.set_height(34.0);
        ui.label(RichText::new(icons::FOLDER_OPEN).size(17.0).color(p.accent));
        ui.scope(|ui| {
            ui.set_max_width(260.0);
            ui.add(egui::Label::new(f.name()).truncate()).on_hover_text(f.root.display().to_string());
        });
        let note = if !ready {
            ui.add(egui::Spinner::new().size(14.0).color(p.muted));
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
            match get(&f.total) {
                0 => "Looking inside…".to_string(),
                all => format!("Reading {} of {all}…", get(&f.done)),
            }
        } else {
            match get(&f.read) {
                0 => "No PDFs, Word documents or text files here".into(),
                1 => "1 document".into(),
                n => format!("{n} documents"),
            }
        };
        let more = if f.cut.load(std::sync::atomic::Ordering::Relaxed) { ", as much as fits" } else { "" };
        ui.label(RichText::new(format!("{note}{more}")).size(13.0).color(p.muted));
        if kit::icon_button_sized(ui, icons::X, "Stop asking about this folder", 13.0, app.live.is_none(), None).clicked() {
            app.set_folder(None);
        }
    });
    ui.add_space(4.0);
}

fn waiting_files(app: &mut FleeceApp, ui: &mut Ui) {
    folder_chip(app, ui);
    if app.attached.is_empty() && app.attaching == 0 {
        return;
    }
    let p = kit::palette(ui.ctx());
    let mut remove = None;
    ui.horizontal_wrapped(|ui| {
        for (i, f) in app.attached.clone().iter().enumerate() {
            if f.is_picture() {
                if let Some(r) = thumb(app, ui, f, Vec2::splat(64.0)) {
                    let at = egui::Rect::from_center_size(r.rect.right_top() + Vec2::new(-10.0, 10.0), Vec2::splat(20.0));
                    let x = ui.interact(at, ui.scope_id().with(("remove", i)), Sense::click()).on_hover_text("Remove");
                    ui.painter().circle_filled(at.center(), 10.0, if x.hovered() { Color32::BLACK } else { Color32::from_black_alpha(170) });
                    ui.painter().text(at.center(), egui::Align2::CENTER_CENTER, icons::X, FontId::proportional(11.0), Color32::WHITE);
                    if x.clicked() {
                        remove = Some(i);
                    }
                }
            } else if file_chip(ui, &f.name, true) {
                remove = Some(i);
            }
        }
        if app.attaching > 0 {
            ui.add(egui::Spinner::new().size(16.0).color(p.muted));
            ui.label(RichText::new("Reading…").color(p.muted));
        }
    });
    if let Some(i) = remove {
        app.attached.remove(i);
    }
    let model = app.current_model();
    if app.attached.iter().any(|f| f.is_picture()) && app.sees(&model) == Some(false) {
        let other = app.models.iter().find(|m| app.sees(m) == Some(true)).cloned();
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("{}  {} can't see pictures.", icons::EYE_SLASH, display_name(&model)));
            match other {
                Some(m) => {
                    if ui.button(format!("Use {}", display_name(&m))).clicked() {
                        app.pick_model(&m);
                    }
                }
                None => {
                    if ui.button("Get one that can").on_hover_text("Look for \"it can read images\" in the list").clicked() {
                        app.dialogs.models = Some(false);
                    }
                }
            }
        });
    }
    ui.add_space(6.0);
}

fn attach_button(app: &mut FleeceApp, ui: &mut Ui) {
    if kit::icon_button(ui, icons::PAPERCLIP, "Add files or pictures. They stay on this computer.\nPictures are forgotten when Fleece closes.").clicked() {
        let all: Vec<&str> = files::PICTURES.iter().chain(files::DOCUMENTS).copied().collect();
        let picked = rfd::FileDialog::new().add_filter("Pictures and documents", &all).add_filter("All files", &["*"]).pick_files();
        for path in picked.into_iter().flatten() {
            app.attach(path);
        }
    }
}

fn folder_button(app: &mut FleeceApp, ui: &mut Ui) {
    if kit::icon_button_sized(ui, icons::FOLDER_OPEN, "Ask about a whole folder of documents.\nThey are read on this computer and never changed.", 18.0, app.live.is_none(), None).clicked()
        && let Some(path) = rfd::FileDialog::new().pick_folder()
    {
        app.set_folder(Some(path));
    }
}

/// A message the person sent, which can be changed and sent again.
fn sent_message(app: &mut FleeceApp, ui: &mut Ui, i: usize, text: &str) {
    let p = kit::palette(ui.ctx());
    if app.editing.as_ref().is_some_and(|(at, _)| *at == i) {
        let mut done = None;
        let later = app.chat.messages.len() > i + 2;
        egui::Frame::new().fill(kit::mix(p.view_bg, p.fg, 0.08)).corner_radius(CornerRadius::same(18)).inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| {
            let (_, words) = app.editing.as_mut().unwrap();
            egui::ScrollArea::vertical().id_salt("edit-message").max_height(260.0).show(ui, |ui| {
                ui.add(egui::TextEdit::multiline(words).frame(egui::Frame::NONE).desired_rows(2).desired_width(f32::INFINITY).font(FontId::proportional(15.0)));
            });
            ui.add_space(6.0);
            ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 34.0), Layout::right_to_left(Align::Center), |ui| {
                if kit::suggested_button(ui, "Send again").clicked() {
                    done = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    done = Some(false);
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.label(RichText::new(if later { "Everything after this message is replaced." } else { "The answer is replaced." }).size(12.5).color(p.muted));
                });
            });
        });
        match done {
            Some(true) => app.send_edited(),
            Some(false) => app.editing = None,
            None => {}
        }
        return;
    }
    user_bubble(ui, text, 0.75);
    if app.live.is_none() {
        ui.with_layout(Layout::top_down(Align::Max), |ui| {
            if kit::icon_button_sized(ui, icons::PENCIL_SIMPLE, "Change and send again", 14.0, true, None).clicked() {
                app.editing = Some((i, text.into()));
            }
        });
    }
}

pub fn user_bubble(ui: &mut Ui, text: &str, max: f32) {
    let p = kit::palette(ui.ctx());
    ui.with_layout(Layout::top_down(Align::Max), |ui| {
        let w = ui.available_width() * max;
        egui::Frame::new()
            .fill(if p.dark { kit::mix(p.view_bg, p.fg, 0.1) } else { kit::mix(p.view_bg, p.fg, 0.07) })
            .corner_radius(CornerRadius::same(18))
            .inner_margin(Margin::symmetric(16, 10))
            .show(ui, |ui| {
                // As wide as its words, up to the limit.
                let text_w = ui.painter().layout(text.to_string(), FontId::proportional(15.0), p.fg, w).size().x;
                ui.set_max_width((text_w + 2.0).min(w));
                ui.style_mut().interaction.selectable_labels = true;
                ui.with_layout(Layout::top_down(Align::Min), |ui| ui.add(egui::Label::new(RichText::new(text).size(15.0)).wrap()));
            });
    });
}

#[allow(clippy::too_many_arguments)]
fn assistant(app: &mut FleeceApp, ui: &mut Ui, i: usize, m: &fleece_core::Message, live: bool, last: bool, click: &mut Option<Click>, regen: &mut bool) {
    let p = kit::palette(ui.ctx());
    if live && m.content.is_empty() && m.thinking.is_empty() {
        ui.add(egui::Spinner::new().size(18.0).color(p.muted));
    }
    if !m.thinking.is_empty() {
        let think_secs = app.live.as_ref().filter(|_| live).and_then(|l| l.think_secs);
        let label = match (live, think_secs) {
            (true, None) => "Thinking…".to_string(),
            (true, Some(s)) => format!("Thought for {s} s"),
            _ => "Thinking".to_string(),
        };
        let id = ui.make_persistent_id(("think", &app.chat.id, i));
        let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false);
        // Open while the model thinks, closed once the answer starts.
        if live {
            state.set_open(m.content.is_empty());
        }
        let header = state.show_header(ui, |ui| ui.label(RichText::new(label).color(p.muted)));
        header.body(|ui| {
            egui::Frame::new().inner_margin(Margin { left: 10, right: 0, top: 2, bottom: 4 }).show(ui, |ui| {
                ui.style_mut().interaction.selectable_labels = true;
                ui.add(egui::Label::new(RichText::new(m.thinking.trim()).size(14.0).color(p.muted)).wrap());
            });
        });
    }
    if !m.content.is_empty() {
        let blocks = app.md.get(&m.content);
        let salt = egui::Id::unique(("md", &app.chat.id, i));
        if let Some(c) = crate::markdown::show(ui, &blocks, salt, &mut app.copied) {
            *click = Some(c);
        }
    }
    if let Some((at, e)) = &app.answer_error {
        if *at == i {
            ui.label(RichText::new(e).color(Color32::from_rgb(0xd0, 0x4a, 0x3a)));
        }
    }
    if !live && !m.content.is_empty() && !m.sources.is_empty() {
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(RichText::new("Looked in").size(13.0).color(p.muted)).on_hover_text("The files whose words were given to the model for this answer.");
            for name in &m.sources {
                let b = egui::Button::new(RichText::new(format!("{}  {name}", icons::FILE_TEXT)).size(13.0)).min_size(Vec2::new(0.0, 26.0));
                if ui.add(b).on_hover_text("Open it").clicked() {
                    app.open_source(name);
                }
            }
        });
        ui.add_space(4.0);
    }
    if !live && !m.content.is_empty() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let id = egui::Id::unique(("copy-msg", &app.chat.id, i));
            let fresh = app.copied.as_ref().is_some_and(|(cid, t)| *cid == id && t.elapsed().as_millis() < 1200);
            if kit::icon_button_sized(ui, if fresh { icons::CHECK } else { icons::COPY }, "Copy", 15.0, true, None).clicked() {
                ui.ctx().copy_text(m.content.clone());
                app.copied = Some((id, std::time::Instant::now()));
            }
            let reading = app.reading.as_ref().is_some_and(|(chat, at)| *chat == app.chat.id && *at == i);
            if kit::icon_button_sized(ui, if reading { icons::STOP } else { icons::SPEAKER_HIGH }, if reading { "Stop reading" } else { "Read aloud" }, 15.0, true, None).clicked() {
                app.read_aloud(i);
            }
            if last && app.live.is_none() && kit::icon_button_sized(ui, icons::ARROW_CLOCKWISE, "Try again", 15.0, true, None).clicked() {
                *regen = true;
            }
            if let Some(s) = &m.stats {
                ui.add_space(8.0);
                ui.label(RichText::new(s).size(12.0).color(p.muted));
            }
        });
    }
}

/// The message box: text, the model picker and the send/stop button.
fn composer(app: &mut FleeceApp, ui: &mut Ui, rows: usize) {
    let p = kit::palette(ui.ctx());
    let id = egui::Id::unique("composer");
    let focused = ui.ctx().memory(|m| m.has_focus(id));
    let mut send = false;
    if focused && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
        send = true;
    }
    egui::Frame::new()
        .fill(if p.dark { kit::mix(p.view_bg, p.fg, 0.05) } else { kit::mix(p.view_bg, Color32::WHITE, 0.6) })
        .corner_radius(CornerRadius::same(20))
        .stroke(Stroke::new(1.0, if focused { kit::mix(p.accent, p.view_bg, 0.3) } else { p.line }))
        .inner_margin(Margin { left: 18, right: 12, top: 12, bottom: 10 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            waiting_files(app, ui);
            let edit = egui::TextEdit::multiline(&mut app.composer)
                .id(id)
                .hint_text("Message Fleece…")
                .frame(egui::Frame::NONE)
                .desired_rows(rows)
                .desired_width(f32::INFINITY)
                .font(FontId::proportional(15.0))
                .margin(Margin::ZERO);
            let r = egui::ScrollArea::vertical().id_salt("composer-scroll").max_height(220.0).show(ui, |ui| ui.add(edit)).inner;
            if app.focus_composer {
                r.request_focus();
                app.focus_composer = false;
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                attach_button(app, ui);
                folder_button(app, ui);
                crate::listen::mic(app, ui);
                model_picker(app, ui);
                instructions_picker(app, ui);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (icon, tip) = if app.live.is_some() { (icons::STOP, "Stop") } else { (icons::ARROW_UP, "Send") };
                    if kit::accent_button(ui, icon, tip, 36.0).clicked() {
                        send = true;
                    }
                });
            });
        });
    if send {
        app.send_clicked();
    }
}

fn model_picker(app: &mut FleeceApp, ui: &mut Ui) {
    let current = app.current_model();
    let enabled = app.live.is_none() && !app.models.is_empty();
    let label = if current.is_empty() { "No models".to_string() } else { display_name(&current) };
    ui.add_enabled_ui(enabled, |ui| {
        let r = egui::ComboBox::from_id_salt("model-pick")
            .selected_text(RichText::new(label).strong())
            .height(320.0)
            .show_ui(ui, |ui| {
                let mut pick = None;
                for m in &app.models {
                    if ui.selectable_label(*m == current, display_name(m)).clicked() {
                        pick = Some(m.clone());
                    }
                }
                ui.separator();
                if ui.button(format!("{}  Get models…", icons::DOWNLOAD_SIMPLE)).clicked() {
                    app.dialogs.models = Some(false);
                }
                pick
            });
        if let Some(Some(m)) = r.inner.flatten().map(Some::<String>) {
            app.pick_model(&m);
        }
        r.response.on_hover_text("Choose a model");
    });
}

/// Saved instructions for this chat.
fn instructions_picker(app: &mut FleeceApp, ui: &mut Ui) {
    let current = app.config.instructions.iter().find(|i| i.id == app.chat.instructions).map(|i| i.name.clone());
    let mut pick = None;
    ui.add_enabled_ui(app.live.is_none(), |ui| {
        let r = egui::ComboBox::from_id_salt("instructions-pick").selected_text(current.as_deref().unwrap_or("No instructions")).height(320.0).show_ui(ui, |ui| {
            if ui.selectable_label(current.is_none(), "No instructions").clicked() {
                pick = Some(String::new());
            }
            for i in &app.config.instructions {
                if ui.selectable_label(i.id == app.chat.instructions, &i.name).clicked() {
                    pick = Some(i.id.clone());
                }
            }
            ui.separator();
            if ui.button(format!("{}  Add or change…", icons::PENCIL_SIMPLE)).clicked() {
                app.dialogs.instructions = Some(0);
            }
        });
        r.response.on_hover_text("How the model should answer in this chat");
    });
    if let Some(id) = pick {
        let chat = app.chat.id.clone();
        app.change_chat(&chat, |c| c.instructions = id.clone());
    }
}

pub fn toast(app: &FleeceApp, ui: &mut Ui) {
    let Some((text, _)) = &app.toast else { return };
    let p = kit::palette(ui.ctx());
    egui::Area::new(egui::Id::unique("toast"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_TOP, Vec2::new(0.0, 60.0))
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(if p.dark { kit::mix(p.popover_bg, p.fg, 0.1) } else { kit::mix(p.fg, p.window_bg, 0.1) })
                .corner_radius(CornerRadius::same(20))
                .inner_margin(Margin::symmetric(18, 10))
                .show(ui, |ui| {
                    ui.label(RichText::new(text).strong().color(if p.dark { p.fg } else { p.window_bg }));
                });
        });
}
