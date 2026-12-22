//! The round progress button for downloads.

use crate::{icons, mix, palette};
use egui::{Ui, Vec2};

/// A circle that closes as a download goes on, with the button that stops it inside.
/// Without a known size, a short arc goes round instead. `hint` says what a click does.
pub fn progress_ring(ui: &mut Ui, frac: Option<f32>, hint: &str) -> egui::Response {
    use std::f32::consts::TAU;
    let p = palette(ui.ctx());
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(32.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, hint));
    if ui.is_rect_visible(rect) {
        let (center, radius) = (rect.center(), 13.0);
        let paint = ui.painter();
        if resp.hovered() || resp.has_focus() {
            paint.circle_filled(center, radius, mix(p.window_bg, p.fg, 0.12));
        }
        paint.circle_stroke(center, radius, egui::Stroke::new(3.0, mix(p.window_bg, p.fg, 0.16)));
        let (from, sweep) = match frac {
            Some(f) => (0.0, f.clamp(0.0, 1.0)),
            None => ((ui.input(|i| i.time) * 0.8).fract() as f32, 0.25),
        };
        // Starts at the top and goes clockwise.
        let steps = (sweep * 64.0).ceil().max(1.0) as usize;
        let points = (0..=steps).map(|i| center + radius * Vec2::angled((from + sweep * i as f32 / steps as f32 - 0.25) * TAU)).collect();
        if sweep > 0.0 {
            paint.add(egui::Shape::line(points, egui::Stroke::new(3.0, p.accent)));
        }
        paint.text(center, egui::Align2::CENTER_CENTER, icons::X, egui::FontId::proportional(12.0), if resp.hovered() { p.fg } else { p.muted });
        if frac.is_none() {
            ui.ctx().request_repaint();
        }
    }
    resp.on_hover_text(hint)
}
