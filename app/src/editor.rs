//! The code editor: line numbers, highlighting, a minimap, indenting that keeps your
//! spaces, and find and replace.

use std::time::Duration;

use egui::text::{CCursor, CCursorRange};
use egui::text_edit::TextEditState;
use egui::{Color32, CornerRadius, FontId, Margin, Rect, Sense, Ui, Vec2};
use sedge_kit as kit;

use crate::code::{Find, Tab};

pub const FONT: f32 = 13.5;
const MAP_W: f32 = 72.0;
const INDENT: &str = "    ";

pub fn char_to_byte(s: &str, ci: usize) -> usize {
    s.char_indices().nth(ci).map(|(b, _)| b).unwrap_or(s.len())
}

fn byte_to_char(s: &str, b: usize) -> usize {
    s[..b.min(s.len())].chars().count()
}

fn sorted(r: CCursorRange) -> (usize, usize) {
    let (a, b) = (r.primary.index, r.secondary.index);
    (a.min(b).0, a.max(b).0)
}

fn cursor_of(ctx: &egui::Context, tab: &Tab) -> (TextEditState, usize, usize) {
    let state = TextEditState::load(ctx, tab.id).unwrap_or_default();
    let n = tab.text.chars().count();
    let (a, b) = state.cursor.char_range().map(sorted).unwrap_or((n, n));
    (state, a.min(n), b.min(n))
}

fn set_cursor(ctx: &egui::Context, tab: &Tab, mut state: TextEditState, a: usize, b: usize) {
    state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(a), CCursor::new(b))));
    state.store(ctx, tab.id);
}

fn changed(tab: &mut Tab) {
    tab.modified = true;
    tab.version += 1;
}

/// Replaces the selection with `s` and puts the cursor after it.
fn insert(ctx: &egui::Context, tab: &mut Tab, s: &str) {
    let (state, a, b) = cursor_of(ctx, tab);
    let (ba, bb) = (char_to_byte(&tab.text, a), char_to_byte(&tab.text, b));
    tab.text.replace_range(ba..bb, s);
    let c = a + s.chars().count();
    set_cursor(ctx, tab, state, c, c);
    changed(tab);
}

/// Indents (or with `out`, un-indents) every line the selection touches.
fn indent_lines(ctx: &egui::Context, tab: &mut Tab, out: bool) {
    let (state, a, b) = cursor_of(ctx, tab);
    let (ba, bb) = (char_to_byte(&tab.text, a), char_to_byte(&tab.text, b));
    let start = tab.text[..ba].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let mut end = tab.text[bb..].find('\n').map(|i| bb + i).unwrap_or(tab.text.len());
    if bb > ba && tab.text[..bb].ends_with('\n') {
        end = bb - 1;
    }
    let block: Vec<String> = tab.text[start..end]
        .split('\n')
        .map(|l| {
            if out {
                let n = l.len() - l.trim_start_matches(' ').len();
                if l.starts_with('\t') { l[1..].to_string() } else { l[n.min(4)..].to_string() }
            } else if l.is_empty() {
                l.to_string()
            } else {
                format!("{INDENT}{l}")
            }
        })
        .collect();
    let new = block.join("\n");
    tab.text.replace_range(start..end, &new);
    let s = byte_to_char(&tab.text, start);
    let e = s + new.chars().count();
    if a == b {
        let delta = new.chars().count() as isize - (end - start) as isize;
        let c = (a as isize + if out { delta } else { 4 }).max(s as isize) as usize;
        set_cursor(ctx, tab, state, c, c);
    } else {
        set_cursor(ctx, tab, state, s, e);
    }
    changed(tab);
}

/// Enter: a new line with the same indentation, one level more after `:` `{` `[` `(`.
fn newline(ctx: &egui::Context, tab: &mut Tab) {
    let (_, a, _) = cursor_of(ctx, tab);
    let ba = char_to_byte(&tab.text, a);
    let line_start = tab.text[..ba].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line = &tab.text[line_start..ba];
    let mut indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
    if line.trim_end().ends_with([':', '{', '[', '(']) {
        indent.push_str(INDENT);
    }
    insert(ctx, tab, &format!("\n{indent}"));
}

/// What a right-click in the editor asked for.
pub enum EditorAsk {
    Assistant,
    Quick(&'static str),
}

pub fn show(ui: &mut Ui, tab: &mut Tab, find: &Find) -> Option<EditorAsk> {
    let ctx = ui.ctx().clone();
    let p = kit::palette(&ctx);
    let font = FontId::monospace(FONT);
    let row_h = ui.fonts_mut(|f| f.row_height(&font));
    let focused = ctx.memory(|m| m.has_focus(tab.id));
    let mut ask = None;

    if let Some((a, b)) = tab.set_cursor.take() {
        let (state, _, _) = cursor_of(&ctx, tab);
        set_cursor(&ctx, tab, state, a, b);
        ctx.memory_mut(|m| m.request_focus(tab.id));
    }
    if focused {
        use egui::{Key, Modifiers};
        if ui.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::Tab)) {
            indent_lines(&ctx, tab, true);
        } else if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Tab)) {
            let (_, a, b) = cursor_of(&ctx, tab);
            let multi = tab.text[char_to_byte(&tab.text, a)..char_to_byte(&tab.text, b)].contains('\n');
            if multi { indent_lines(&ctx, tab, false) } else { insert(&ctx, tab, INDENT) }
        } else if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
            newline(&ctx, tab);
        }
    }

    let full = ui.available_rect_before_wrap();
    let map_rect = Rect::from_min_max(egui::pos2(full.right() - MAP_W, full.top()), full.right_bottom());
    let edit_rect = Rect::from_min_max(full.min, egui::pos2(map_rect.left(), full.bottom()));
    ui.painter().rect_filled(full, 0.0, p.view_bg);

    let lines = tab.text.matches('\n').count() + 1;
    let mut scroll = egui::ScrollArea::both().id_salt(tab.id.with("scroll")).auto_shrink([false, false]);
    if let Some(line) = tab.scroll_to_line.take() {
        let y = ((line as f32 - 1.0) * row_h - tab.view_h * 0.3).max(0.0);
        scroll = scroll.vertical_scroll_offset(y);
    }
    let lang = tab.lang.clone();
    let mut ui_edit = ui.new_child(egui::UiBuilder::new().max_rect(edit_rect));
    let out = scroll.show(&mut ui_edit, |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            // Line numbers.
            let digits = lines.to_string().len().max(3);
            let nums: String = (1..=lines).map(|n| format!("{n:>digits$}\n")).collect();
            egui::Frame::new().inner_margin(Margin { left: 8, right: 14, top: 0, bottom: 0 }).show(ui, |ui| {
                ui.label(egui::RichText::new(nums.trim_end()).font(font.clone()).color(kit::mix(p.muted, p.view_bg, 0.25)));
            });
            let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, _w: f32| {
                let job = crate::markdown::highlight(ui, buf.as_str(), &lang, FONT);
                ui.fonts_mut(|f| f.layout_job(job))
            };
            let w = (ui.available_width()).max(200.0);
            let output = egui::TextEdit::multiline(&mut tab.text)
                .id(tab.id)
                .font(font.clone())
                .code_editor()
                .frame(egui::Frame::NONE)
                .margin(Margin { left: 0, right: 40, top: 8, bottom: 120 })
                .desired_width(w)
                .desired_rows(lines.max(1))
                .lock_focus(true)
                .layouter(&mut layouter)
                .show(ui);
            output
        })
        .inner
    });
    let scroll_state = out.state;
    tab.scroll_y = scroll_state.clamped_offset().y;
    tab.view_h = out.inner_rect.height();
    let output = out.inner;
    let resp = &output.response;
    if resp.changed() {
        changed(tab);
    }
    if let Some(range) = output.cursor_range {
        let (a, b) = sorted(range);
        tab.sel_chars = (a, b);
        let ba = char_to_byte(&tab.text, a);
        let line = tab.text[..ba].matches('\n').count() + 1;
        let col = a - byte_to_char(&tab.text, tab.text[..ba].rfind('\n').map(|i| i + 1).unwrap_or(0)) + 1;
        tab.cursor = (line, col);
        tab.selection = None;
        if b > a {
            let bb = char_to_byte(&tab.text, b);
            let sel = &tab.text[ba..bb];
            if !sel.trim().is_empty() {
                let mut last = tab.text[..bb].matches('\n').count() + 1;
                if sel.ends_with('\n') && last > line {
                    last -= 1;
                }
                tab.selection = Some((sel.to_string(), line, last));
            }
        }
    }

    // Highlight an applied change for a moment.
    if let Some((s, e, at)) = tab.flash {
        let t = at.elapsed().as_secs_f32();
        if t > 1.8 {
            tab.flash = None;
        } else {
            let alpha = ((1.8 - t) / 1.8 * 70.0) as u8;
            let color = Color32::from_rgba_unmultiplied(0xe0, 0xa5, 0x26, alpha);
            let g = &output.galley;
            let a = g.pos_from_cursor(CCursor::new(s));
            let b = g.pos_from_cursor(CCursor::new(e));
            let rect = Rect::from_min_max(egui::pos2(output.galley_pos.x - 4.0, output.galley_pos.y + a.top()), egui::pos2(edit_rect.right(), output.galley_pos.y + b.bottom()));
            ui.painter().with_clip_rect(output.text_clip_rect.intersect(edit_rect)).rect_filled(rect, 2.0, color);
            ctx.request_repaint_after(Duration::from_millis(30));
        }
    }
    // Find matches.
    if find.open && !find.query.is_empty() && tab.text.len() < 2_000_000 {
        let painter = ui.painter().with_clip_rect(edit_rect);
        for (s, e) in matches(&tab.text, &find.query, find.case).into_iter().take(2000) {
            let a = output.galley.pos_from_cursor(CCursor::new(s));
            let b = output.galley.pos_from_cursor(CCursor::new(e));
            if (a.top() - b.top()).abs() < 1.0 {
                let r = Rect::from_min_max(output.galley_pos + a.left_top().to_vec2(), output.galley_pos + egui::vec2(b.left(), a.bottom()));
                if r.intersects(edit_rect) {
                    painter.rect_stroke(r.expand(1.0), 2.0, egui::Stroke::new(1.0, Color32::from_rgb(0xe0, 0xa5, 0x26)), egui::StrokeKind::Outside);
                }
            }
        }
    }

    resp.context_menu(|ui| {
        let has_sel = tab.selection.is_some();
        if ui.add_enabled(has_sel, egui::Button::new("Copy")).clicked() {
            if let Some((s, _, _)) = &tab.selection {
                ui.ctx().copy_text(s.clone());
            }
            ui.close();
        }
        if ui.add_enabled(has_sel, egui::Button::new("Cut")).clicked() {
            if let Some((s, _, _)) = tab.selection.clone() {
                ui.ctx().copy_text(s);
                let (state, a, b) = cursor_of(ui.ctx(), tab);
                let (ba, bb) = (char_to_byte(&tab.text, a), char_to_byte(&tab.text, b));
                tab.text.replace_range(ba..bb, "");
                set_cursor(ui.ctx(), tab, state, a, a);
                changed(tab);
            }
            ui.close();
        }
        if ui.button("Select all").clicked() {
            let n = tab.text.chars().count();
            tab.set_cursor = Some((0, n));
            ui.close();
        }
        ui.separator();
        ui.label(egui::RichText::new("Assistant").small().color(p.muted));
        if ui.button("Ask the assistant about this").clicked() {
            ask = Some(EditorAsk::Assistant);
            ui.close();
        }
        for (key, label, _, _) in fleece_core::assistant::QUICK {
            if ui.button(*label).clicked() {
                ask = Some(EditorAsk::Quick(key));
                ui.close();
            }
        }
    });

    minimap(ui, tab, map_rect, row_h);
    ask
}

fn minimap(ui: &mut Ui, tab: &mut Tab, rect: Rect, row_h: f32) {
    let p = kit::palette(ui.ctx());
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 0.0, kit::mix(p.view_bg, p.fg, 0.02));
    let lines: Vec<&str> = tab.text.split('\n').collect();
    if lines.len() > 30000 {
        return;
    }
    let step = (rect.height() / lines.len().max(1) as f32).min(3.0);
    let ink = kit::mix(p.view_bg, p.fg, 0.35);
    for (i, l) in lines.iter().enumerate() {
        let lead = l.len() - l.trim_start().len();
        let len = l.trim().len();
        if len == 0 {
            continue;
        }
        let y = rect.top() + 6.0 + i as f32 * step;
        if y > rect.bottom() {
            break;
        }
        let x = rect.left() + 6.0 + (lead as f32 * 0.7).min(30.0);
        let w = (len as f32 * 0.7).min(rect.right() - 6.0 - x);
        painter.rect_filled(Rect::from_min_size(egui::pos2(x, y), Vec2::new(w.max(1.0), (step * 0.65).max(1.0))), 0.0, ink);
    }
    // The part in view.
    let top = rect.top() + 6.0 + tab.scroll_y / row_h * step;
    let h = (tab.view_h / row_h * step).max(8.0);
    painter.rect_filled(Rect::from_min_size(egui::pos2(rect.left(), top), Vec2::new(rect.width(), h)), CornerRadius::ZERO, kit::mix(p.view_bg, p.fg, 0.08).gamma_multiply(0.6));
    let resp = ui.interact(rect, tab.id.with("map"), Sense::click_and_drag());
    if (resp.clicked() || resp.dragged()) && step > 0.0 {
        if let Some(pos) = resp.interact_pointer_pos() {
            let line = ((pos.y - rect.top() - 6.0) / step).max(0.0) as usize + 1;
            let target = line.saturating_sub((tab.view_h / row_h * 0.2) as usize).max(1);
            tab.scroll_to_line = Some(target.min(lines.len()));
        }
    }
}

/// Char ranges of every match.
pub fn matches(text: &str, query: &str, case: bool) -> Vec<(usize, usize)> {
    if query.is_empty() {
        return vec![];
    }
    let (hay, needle) = if case { (text.to_string(), query.to_string()) } else { (text.to_lowercase(), query.to_lowercase()) };
    if hay.len() != text.len() {
        // Lowercasing changed lengths (rare letters); fall back to exact matching.
        return matches(text, query, true);
    }
    let qn = query.chars().count();
    let mut out = vec![];
    let mut chars_before = 0;
    let mut last = 0;
    for (b, _) in hay.match_indices(&needle) {
        chars_before += text[last..b].chars().count();
        last = b;
        out.push((chars_before, chars_before + qn));
    }
    out
}

/// Next (or previous) match from the cursor; selects it.
pub fn step(ctx: &egui::Context, tab: &mut Tab, find: &mut Find, forward: bool) {
    let all = matches(&tab.text, &find.query, find.case);
    if all.is_empty() {
        find.message = if find.query.is_empty() { String::new() } else { "No results".into() };
        return;
    }
    let (a, b) = tab.sel_chars;
    let pick = if forward { all.iter().find(|m| m.0 >= b && m.0 != a).or(all.first()) } else { all.iter().rev().find(|m| m.0 < a).or(all.last()) };
    let &(s, e) = pick.unwrap();
    let n = all.iter().position(|m| m.0 == s).unwrap_or(0) + 1;
    find.message = format!("{n} of {}", all.len());
    let (state, _, _) = cursor_of(ctx, tab);
    set_cursor(ctx, tab, state, s, e);
    tab.sel_chars = (s, e);
    let line = tab.text[..char_to_byte(&tab.text, s)].matches('\n').count() + 1;
    tab.scroll_to_line = Some(line);
}

pub fn replace_one(ctx: &egui::Context, tab: &mut Tab, find: &mut Find) {
    let (a, b) = tab.sel_chars;
    let (ba, bb) = (char_to_byte(&tab.text, a), char_to_byte(&tab.text, b));
    let sel = &tab.text[ba..bb];
    let hit = if find.case { sel == find.query } else { sel.to_lowercase() == find.query.to_lowercase() };
    if hit && !find.query.is_empty() {
        tab.text.replace_range(ba..bb, &find.replacement);
        let e = a + find.replacement.chars().count();
        tab.sel_chars = (e, e);
        let (state, _, _) = cursor_of(ctx, tab);
        set_cursor(ctx, tab, state, e, e);
        changed(tab);
    }
    step(ctx, tab, find, true);
}

pub fn replace_all(tab: &mut Tab, find: &mut Find) {
    let all = matches(&tab.text, &find.query, find.case);
    if all.is_empty() {
        find.message = "No results".into();
        return;
    }
    let mut out = String::with_capacity(tab.text.len());
    let mut last = 0;
    for (s, e) in &all {
        let (bs, be) = (char_to_byte(&tab.text, *s), char_to_byte(&tab.text, *e));
        out.push_str(&tab.text[last..bs]);
        out.push_str(&find.replacement);
        last = be;
    }
    out.push_str(&tab.text[last..]);
    tab.text = out;
    changed(tab);
    find.message = format!("Replaced {}", all.len());
}

pub fn count_message(tab: &Tab, find: &Find) -> String {
    if !find.message.is_empty() {
        return find.message.clone();
    }
    if find.query.is_empty() {
        return String::new();
    }
    let n = matches(&tab.text, &find.query, find.case).len();
    if n == 0 { "No results".into() } else { format!("{n} found") }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds() {
        assert_eq!(matches("aXa xa", "xa", false), vec![(1, 3), (4, 6)]);
        assert_eq!(matches("aXa xa", "xa", true), vec![(4, 6)]);
        assert_eq!(matches("é x é", "é", true), vec![(0, 1), (4, 5)]);
    }
}
