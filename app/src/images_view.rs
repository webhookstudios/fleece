//! The Images tab: Ethereal's screens under Fleece's header.

use egui::{Margin, Stroke, Ui};
use sedge_kit as kit;

use crate::app::FleeceApp;

pub fn window(app: &mut FleeceApp, ui: &mut Ui) {
    let p = kit::palette(ui.ctx());
    egui::Panel::top("images-header")
        .exact_size(48.0)
        .frame(egui::Frame::new().fill(p.header_bg).inner_margin(Margin::symmetric(10, 6)).stroke(Stroke::new(1.0, p.line)))
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                if let Some(images) = &mut app.images {
                    images_ui::view::tabs(images, ui);
                }
                crate::chat_view::header_end(app, ui, |app, ui| {
                    if let Some(images) = &mut app.images {
                        images_ui::view::header_extras(images, ui);
                    }
                });
            });
        });
    if let Some(images) = &mut app.images {
        images_ui::view::body(images, ui);
    }
    crate::chat_view::toast(app, ui);
}
