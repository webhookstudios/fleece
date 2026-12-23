//! Settings and About.

use egui::RichText;
use images_core::model;
use sedge_kit::{self as kit, icons};

use crate::app::App;

pub fn show(app: &mut App, ctx: &egui::Context) {
    if app.ask_close {
        egui::Modal::new(egui::Id::unique("unsaved")).show(ctx, |ui| {
            let n = app.unsaved();
            ui.set_max_width(360.0);
            ui.label(sedge_kit::display(format!("Close without saving {n} picture{}?", if n == 1 { "" } else { "s" }), 18.0));
            ui.label("Pictures you haven't saved are not kept anywhere.");
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button("Go back").clicked() {
                    app.ask_close = false;
                }
                if ui.button("Close anyway").clicked() {
                    app.close_anyway = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
        });
    }
    if app.tab == crate::app::Tab::Batch {
        crate::batch_view::preview(app, ctx);
    }
    if app.settings {
        let r = egui::Modal::new(egui::Id::unique("settings")).show(ctx, |ui| {
            ui.set_width(480.0);
            ui.label(kit::display("Settings", 20.0));
            ui.add_space(6.0);
            let height = (ctx.content_rect().height() - 170.0).max(200.0);
            egui::ScrollArea::vertical().max_height(height).show(ui, |ui| {
            if crate::view::switch(ui, &mut app.config.safe_for_work, "Safe for work") {
                app.save_config();
            }
            ui.label(RichText::new("Refuses nude and sexual descriptions and steers pictures away from them. It can't promise every picture.").small());
            ui.add_space(8.0);
            if crate::view::switch(ui, &mut app.config.always_save_memory, "Always save graphics memory") {
                app.save_config();
            }
            ui.label(RichText::new("This happens by itself when other programs are filling the graphics card. On, it is used every time, which is slower on a free card.").small());
            ui.add_space(8.0);
            ui.label(RichText::new("Downloads").strong());
            ui.label(RichText::new("Nothing is downloaded unless you ask for it here or with Quick start.").small());
            models(app, ui);
            ui.hyperlink_to("Image engine: stable-diffusion.cpp by leejet and others (MIT)", "https://github.com/leejet/stable-diffusion.cpp");
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Use a model file of your own…").clicked() {
                    app.pick_model();
                }
                if !app.config.model_path.is_empty() && ui.button("Stop using it").clicked() {
                    app.config.model_path.clear();
                    app.save_config();
                    app.model = app.find_model();
                }
            });
            if !app.config.model_path.is_empty() {
                ui.add(egui::Label::new(RichText::new(&app.config.model_path).small()).wrap().selectable(true));
            }
            ui.add_space(8.0);
            if ui.add_enabled(app.running.is_none(), egui::Button::new("Free graphics memory")).on_hover_text("The model loads again for the next picture").clicked() {
                app.unload();
            }
            });
            ui.add_space(10.0);
            kit::suggested_button(ui, "Done").clicked()
        });
        if r.inner || r.should_close() {
            app.settings = false;
        }
    }
}

/// Every download on offer: what it's for, and a button to get, use or delete it.
fn models(app: &mut App, ui: &mut egui::Ui) {
    if app.download.is_some() {
        crate::view::progress(app, ui);
    } else if let Some(error) = &app.error {
        ui.label(RichText::new(error).small().color(kit::palette(ui.ctx()).accent));
    }
    let using = model::current(&app.paths.data, &app.config.image_model).filter(|_| app.config.model_path.is_empty()).map(|p| p.id);
    let free = app.download.is_none() && app.running.is_none();
    for pack in model::PACKS {
        kit::card(ui).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(pack.name).strong());
                if pack.recommended {
                    ui.label(RichText::new("Recommended").small().color(kit::palette(ui.ctx()).accent));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !pack.installed(&app.paths.data) {
                        let get = egui::Button::new(format!("{}  {}", icons::DOWNLOAD_SIMPLE, crate::view::gb(pack.size())));
                        let ok = free && app.agreed;
                        if ui.add_enabled(ok, get).on_hover_text("Download").on_disabled_hover_text(if app.agreed { "Wait for the current work to finish" } else { "Agree to the license first" }).clicked() {
                            app.start_download(vec![pack.id]);
                        }
                        return;
                    }
                    if kit::icon_button_sized(ui, icons::TRASH, "Delete the download", 16.0, free, None).clicked() {
                        app.remove_pack(pack);
                    }
                    if pack.image.is_none() {
                        ui.label(RichText::new("Installed").small());
                    } else if using == Some(pack.id) {
                        ui.label(RichText::new(format!("{}  In use", icons::CHECK)).small());
                    } else if ui.add_enabled(free, egui::Button::new("Use")).clicked() {
                        app.use_model(pack.id);
                    }
                });
            });
            ui.label(RichText::new(pack.why).small());
            ui.label(RichText::new(format!("License: {}", pack.license)).small().color(kit::palette(ui.ctx()).muted));
        });
    }
}
