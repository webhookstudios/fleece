//! Markdown answers drawn as formatted text: paragraphs, headings, lists, quotes, tables and
//! highlighted code blocks with Copy and Open in Code mode buttons.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, RichText, Sense, Stroke, Ui, Vec2};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use sedge_kit::{self as kit, icons};

#[derive(Clone, Default, Debug)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strike: bool,
    pub link: Option<String>,
}

#[derive(Clone, Debug)]
pub enum Block {
    Para(Vec<Span>),
    Heading(u8, Vec<Span>),
    Code { lang: String, code: String },
    Quote(Vec<Block>),
    List { start: Option<u64>, items: Vec<Vec<Block>> },
    Table { head: Vec<Vec<Span>>, rows: Vec<Vec<Vec<Span>>> },
    Rule,
}

/// What a code block's buttons asked for.
pub enum Click {
    OpenInCode(String, String),
    Link(String),
}

#[derive(Default)]
pub struct Cache(HashMap<u64, Arc<Vec<Block>>>);

impl Cache {
    pub fn get(&mut self, text: &str) -> Arc<Vec<Block>> {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        text.hash(&mut h);
        let key = h.finish();
        if self.0.len() > 400 {
            self.0.clear();
        }
        self.0.entry(key).or_insert_with(|| Arc::new(parse(text))).clone()
    }
}

/// The words of an answer, to be read aloud. Code is left out.
pub fn spoken(blocks: &[Block]) -> String {
    fn line(spans: &[Span]) -> String {
        spans.iter().map(|s| s.text.as_str()).collect()
    }
    fn walk(blocks: &[Block], out: &mut Vec<String>) {
        for b in blocks {
            match b {
                Block::Para(s) | Block::Heading(_, s) => out.push(line(s)),
                Block::Quote(inner) => walk(inner, out),
                Block::List { items, .. } => items.iter().for_each(|i| walk(i, out)),
                Block::Table { head, rows } => {
                    for row in std::iter::once(head).chain(rows) {
                        out.push(row.iter().map(|c| line(c)).collect::<Vec<_>>().join(", ") + ".");
                    }
                }
                Block::Code { .. } | Block::Rule => {}
            }
        }
    }
    let mut out = vec![];
    walk(blocks, &mut out);
    out.join("\n\n")
}

// ---- parsing -----------------------------------------------------------------------------------

#[derive(Default)]
struct Style {
    bold: u32,
    italic: u32,
    strike: u32,
    link: Vec<String>,
}

enum Frame {
    Root(Vec<Block>),
    Quote(Vec<Block>),
    List { start: Option<u64>, items: Vec<Vec<Block>> },
    Item(Vec<Block>),
    Table { head: Vec<Vec<Span>>, rows: Vec<Vec<Vec<Span>>>, in_head: bool, row: Vec<Vec<Span>> },
}

/// "<br>", in any of its spellings.
fn is_break(html: &str) -> bool {
    let tag = html.trim().to_ascii_lowercase();
    tag.strip_prefix("<br").is_some_and(|rest| matches!(rest.trim(), ">" | "/>"))
}

/// Swaps hyphens and spaces the fonts don't have for the everyday ones, and drops marks that
/// are never seen. Only for prose: code is shown exactly as written.
fn plain(text: &str) -> String {
    text.chars()
        .filter(|c| !matches!(c, '\u{ad}' | '\u{200b}' | '\u{2060}' | '\u{feff}' | '\u{fe0e}' | '\u{fe0f}' | '\u{20e3}'))
        .map(|c| match c {
            '\u{2010}'..='\u{2012}' => '-',
            '\u{2015}' => '—',
            '✓' => '✔',
            '✗' | '✘' => '✖',
            '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}' => ' ',
            c => c,
        })
        .collect()
}

pub fn parse(text: &str) -> Vec<Block> {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    let mut stack: Vec<Frame> = vec![Frame::Root(vec![])];
    let mut spans: Vec<Span> = Vec::new();
    let mut style = Style::default();
    let mut heading: Option<u8> = None;
    let mut code: Option<(String, String)> = None;

    fn push_block(stack: &mut [Frame], b: Block) {
        match stack.last_mut().unwrap() {
            Frame::Root(v) | Frame::Quote(v) | Frame::Item(v) => v.push(b),
            Frame::List { items, .. } => items.push(vec![b]),
            Frame::Table { .. } => {}
        }
    }
    fn flush(stack: &mut [Frame], spans: &mut Vec<Span>) {
        if spans.is_empty() {
            return;
        }
        let s = std::mem::take(spans);
        if let Some(Frame::Table { row, .. }) = stack.last_mut() {
            row.push(s);
            return;
        }
        push_block(stack, Block::Para(s));
    }
    let add = |spans: &mut Vec<Span>, style: &Style, text: &str, code: bool| {
        spans.push(Span {
            text: text.to_string(),
            bold: style.bold > 0,
            italic: style.italic > 0,
            strike: style.strike > 0,
            code,
            link: style.link.last().cloned(),
        });
    };

    for event in Parser::new_ext(text, opts) {
        if let Some((_, body)) = &mut code {
            match event {
                Event::Text(t) => body.push_str(&t),
                Event::End(TagEnd::CodeBlock) => {
                    let (lang, body) = code.take().unwrap();
                    push_block(&mut stack, Block::Code { lang, code: body });
                }
                _ => {}
            }
            continue;
        }
        match event {
            Event::Start(tag) => match tag {
                Tag::Paragraph => flush(&mut stack, &mut spans),
                Tag::Heading { level, .. } => {
                    flush(&mut stack, &mut spans);
                    heading = Some(level as u8);
                }
                Tag::BlockQuote(_) => {
                    flush(&mut stack, &mut spans);
                    stack.push(Frame::Quote(vec![]));
                }
                Tag::CodeBlock(kind) => {
                    flush(&mut stack, &mut spans);
                    let lang = match kind {
                        pulldown_cmark::CodeBlockKind::Fenced(info) => info.split_whitespace().next().unwrap_or("").to_string(),
                        _ => String::new(),
                    };
                    code = Some((lang, String::new()));
                }
                Tag::List(start) => {
                    flush(&mut stack, &mut spans);
                    stack.push(Frame::List { start, items: vec![] });
                }
                Tag::Item => {
                    flush(&mut stack, &mut spans);
                    stack.push(Frame::Item(vec![]));
                }
                Tag::Table(_) => {
                    flush(&mut stack, &mut spans);
                    stack.push(Frame::Table { head: vec![], rows: vec![], in_head: false, row: vec![] });
                }
                Tag::TableHead => {
                    if let Some(Frame::Table { in_head, .. }) = stack.last_mut() {
                        *in_head = true;
                    }
                }
                Tag::TableRow | Tag::TableCell => {}
                Tag::Emphasis => style.italic += 1,
                Tag::Strong => style.bold += 1,
                Tag::Strikethrough => style.strike += 1,
                Tag::Link { dest_url, .. } => style.link.push(dest_url.to_string()),
                _ => {}
            },
            Event::End(end) => match end {
                TagEnd::Paragraph => flush(&mut stack, &mut spans),
                TagEnd::Heading(_) => {
                    let s = std::mem::take(&mut spans);
                    push_block(&mut stack, Block::Heading(heading.take().unwrap_or(2), s));
                }
                TagEnd::BlockQuote(_) => {
                    flush(&mut stack, &mut spans);
                    if let Some(Frame::Quote(v)) = stack.pop() {
                        push_block(&mut stack, Block::Quote(v));
                    }
                }
                TagEnd::Item => {
                    flush(&mut stack, &mut spans);
                    if let Some(Frame::Item(v)) = stack.pop() {
                        if let Some(Frame::List { items, .. }) = stack.last_mut() {
                            items.push(v);
                        }
                    }
                }
                TagEnd::List(_) => {
                    flush(&mut stack, &mut spans);
                    if let Some(Frame::List { start, items }) = stack.pop() {
                        push_block(&mut stack, Block::List { start, items });
                    }
                }
                TagEnd::TableCell => {
                    let s = std::mem::take(&mut spans);
                    if let Some(Frame::Table { row, .. }) = stack.last_mut() {
                        row.push(s);
                    }
                }
                TagEnd::TableHead => {
                    if let Some(Frame::Table { head, row, in_head, .. }) = stack.last_mut() {
                        *head = std::mem::take(row);
                        *in_head = false;
                    }
                }
                TagEnd::TableRow => {
                    if let Some(Frame::Table { rows, row, in_head, head }) = stack.last_mut() {
                        if *in_head {
                            *head = std::mem::take(row);
                        } else {
                            rows.push(std::mem::take(row));
                        }
                    }
                }
                TagEnd::Table => {
                    if let Some(Frame::Table { head, rows, .. }) = stack.pop() {
                        push_block(&mut stack, Block::Table { head, rows });
                    }
                }
                TagEnd::Emphasis => style.italic = style.italic.saturating_sub(1),
                TagEnd::Strong => style.bold = style.bold.saturating_sub(1),
                TagEnd::Strikethrough => style.strike = style.strike.saturating_sub(1),
                TagEnd::Link => {
                    style.link.pop();
                }
                _ => {}
            },
            Event::Text(t) => add(&mut spans, &style, &plain(&t), false),
            Event::Code(t) => add(&mut spans, &style, &t, true),
            Event::SoftBreak => add(&mut spans, &style, " ", false),
            Event::HardBreak => add(&mut spans, &style, "\n", false),
            // Models use these for a new line, mostly inside tables.
            Event::Html(t) | Event::InlineHtml(t) if is_break(&t) => add(&mut spans, &style, "\n", false),
            Event::Html(t) | Event::InlineHtml(t) => add(&mut spans, &style, &t, false),
            Event::Rule => {
                flush(&mut stack, &mut spans);
                push_block(&mut stack, Block::Rule);
            }
            Event::TaskListMarker(done) => add(&mut spans, &style, if done { "☑ " } else { "☐ " }, false),
            _ => {}
        }
    }
    if let Some((lang, body)) = code.take() {
        // Still streaming: show the unfinished block.
        push_block(&mut stack, Block::Code { lang, code: body });
    }
    flush(&mut stack, &mut spans);
    // Close anything left open (the answer may still be arriving).
    while stack.len() > 1 {
        let b = match stack.pop().unwrap() {
            Frame::Quote(v) => Block::Quote(v),
            Frame::List { start, items } => Block::List { start, items },
            Frame::Item(v) => {
                if let Some(Frame::List { items, .. }) = stack.last_mut() {
                    items.push(v);
                }
                continue;
            }
            Frame::Table { head, rows, .. } => Block::Table { head, rows },
            Frame::Root(v) => return v,
        };
        push_block(&mut stack, b);
    }
    match stack.pop() {
        Some(Frame::Root(v)) => v,
        _ => vec![],
    }
}

// ---- highlighting ----------------------------------------------------------------------------

/// The file extension that names a fenced block's language for the highlighter.
pub fn syntax_key(lang: &str) -> String {
    let l = lang.trim().to_lowercase();
    match l.as_str() {
        "python" | "py" | "python3" => "py",
        "javascript" | "js" | "jsx" | "node" | "mjs" => "js",
        "typescript" | "ts" | "tsx" => "ts",
        "rust" | "rs" => "rs",
        "bash" | "sh" | "shell" | "zsh" | "console" => "sh",
        "c" | "h" => "c",
        "cpp" | "c++" | "cc" | "hpp" | "cxx" => "cpp",
        "csharp" | "c#" | "cs" => "cs",
        "java" => "java",
        "go" | "golang" => "go",
        "ruby" | "rb" => "rb",
        "php" => "php",
        "html" | "htm" | "xml" | "svg" => "html",
        "css" | "scss" => "css",
        "json" | "jsonc" => "json",
        "yaml" | "yml" => "yaml",
        "toml" | "ini" | "cfg" => "ini",
        "sql" => "sql",
        "markdown" | "md" => "md",
        "lua" => "lua",
        "perl" | "pl" => "pl",
        "r" => "r",
        "makefile" | "make" => "makefile",
        "diff" | "patch" => "diff",
        "kotlin" | "kt" => "java",
        "swift" => "swift",
        _ => return l,
    }
    .to_string()
}

pub fn code_theme(ui: &Ui, size: f32) -> egui_extras::syntax_highlighting::CodeTheme {
    let p = kit::palette(ui.ctx());
    if p.dark { egui_extras::syntax_highlighting::CodeTheme::dark(size) } else { egui_extras::syntax_highlighting::CodeTheme::light(size) }
}

/// A highlighted, unwrapped layout of some code.
pub fn highlight(ui: &Ui, code: &str, lang: &str, size: f32) -> LayoutJob {
    let key = syntax_key(lang);
    let theme = code_theme(ui, size);
    let mut job = if code.len() > 200_000 || key.is_empty() {
        LayoutJob::simple(code.to_string(), FontId::monospace(size), kit::palette(ui.ctx()).fg, f32::INFINITY)
    } else {
        egui_extras::syntax_highlighting::highlight(ui.ctx(), ui.style(), &theme, code, &key)
    };
    job.wrap.max_width = f32::INFINITY;
    let p = kit::palette(ui.ctx());
    for s in &mut job.sections {
        s.format.font_id = FontId::monospace(size);
        // Plain text follows the theme's own text color.
        if s.format.color == Color32::LIGHT_GRAY || s.format.color == Color32::DARK_GRAY {
            s.format.color = p.fg;
        }
    }
    job
}

// ---- drawing ---------------------------------------------------------------------------------

const BODY: f32 = 15.0;

fn inline_job(ui: &Ui, spans: &[Span], size: f32, bold_all: bool, links: &mut Vec<(std::ops::Range<usize>, String)>) -> LayoutJob {
    let p = kit::palette(ui.ctx());
    let mut job = LayoutJob::default();
    let mut chars = 0usize;
    for s in spans {
        let family = if s.code {
            FontFamily::Monospace
        } else if s.bold || bold_all {
            crate::app::bold_family()
        } else {
            FontFamily::Proportional
        };
        let mut f = TextFormat {
            font_id: FontId::new(if s.code { size - 1.5 } else { size }, family),
            color: p.fg,
            italics: s.italic,
            line_height: Some(size * 1.5),
            ..Default::default()
        };
        if s.code {
            f.background = kit::mix(p.view_bg, p.fg, if p.dark { 0.12 } else { 0.08 });
        }
        if s.strike {
            f.strikethrough = Stroke::new(1.0, p.fg);
        }
        let text = if s.code { format!("\u{2009}{}\u{2009}", s.text) } else { s.text.clone() };
        let n = text.chars().count();
        if let Some(url) = &s.link {
            f.color = p.accent;
            f.underline = Stroke::new(1.0, p.accent);
            links.push((chars..chars + n, url.clone()));
        }
        chars += n;
        job.append(&text, 0.0, f);
    }
    job.wrap.max_width = ui.available_width();
    job
}

fn text(ui: &mut Ui, spans: &[Span], size: f32, bold_all: bool, family_display: bool, out: &mut Option<Click>) {
    let mut links = Vec::new();
    let mut job = inline_job(ui, spans, size, bold_all, &mut links);
    if family_display {
        for s in &mut job.sections {
            if s.format.font_id.family != FontFamily::Monospace {
                s.format.font_id.family = kit::display_family();
            }
        }
    }
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let sense = if links.is_empty() { Sense::hover() } else { Sense::click() };
    let resp = ui.add(egui::Label::new(galley.clone()).sense(sense).selectable(true));
    if links.is_empty() {
        return;
    }
    if let Some(pos) = resp.hover_pos() {
        let at = galley.cursor_from_pos(pos - resp.rect.min).index.0;
        if let Some((_, url)) = links.iter().find(|(r, _)| r.contains(&at)) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            if resp.clicked() {
                *out = Some(Click::Link(url.clone()));
            }
        }
    }
}

/// Draws an answer. Returns what was clicked, if anything.
pub fn show(ui: &mut Ui, blocks: &[Block], salt: egui::Id, copied: &mut Option<(egui::Id, Instant)>) -> Option<Click> {
    let mut out = None;
    ui.style_mut().interaction.selectable_labels = true;
    ui.spacing_mut().item_spacing.y = 10.0;
    for (i, b) in blocks.iter().enumerate() {
        block(ui, b, salt.with(i), copied, &mut out);
    }
    out
}

fn block(ui: &mut Ui, b: &Block, id: egui::Id, copied: &mut Option<(egui::Id, Instant)>, out: &mut Option<Click>) {
    let p = kit::palette(ui.ctx());
    match b {
        Block::Para(s) => text(ui, s, BODY, false, false, out),
        Block::Heading(level, s) => {
            ui.add_space(4.0);
            match level {
                1 => text(ui, s, 22.0, false, true, out),
                2 => text(ui, s, 19.0, false, true, out),
                _ => text(ui, s, 16.0, true, false, out),
            }
        }
        Block::Code { lang, code } => {
            if let Some(c) = code_block(ui, lang, code, id, copied) {
                *out = Some(c);
            }
        }
        Block::Rule => {
            ui.add_space(2.0);
            ui.separator();
        }
        Block::Quote(inner) => {
            let r = egui::Frame::new().inner_margin(Margin { left: 14, right: 0, top: 0, bottom: 0 }).show(ui, |ui| {
                ui.vertical(|ui| {
                    for (i, b) in inner.iter().enumerate() {
                        block(ui, b, id.with(i), copied, out);
                    }
                });
            });
            let rect = r.response.rect;
            ui.painter().vline(rect.left() + 2.0, rect.y_range(), Stroke::new(3.0, kit::mix(p.line, p.accent, 0.4)));
        }
        Block::List { start, items } => {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                for (n, item) in items.iter().enumerate() {
                    ui.horizontal_top(|ui| {
                        let marker = match start {
                            Some(s) => format!("{}.", s + n as u64),
                            None => "•".into(),
                        };
                        let (rect, _) = ui.allocate_exact_size(Vec2::new(22.0, BODY * 1.5), Sense::hover());
                        ui.painter().text(rect.right_center() - Vec2::new(4.0, 0.0), egui::Align2::RIGHT_CENTER, marker, FontId::proportional(BODY), p.muted);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 6.0;
                            for (i, b) in item.iter().enumerate() {
                                block(ui, b, id.with((n, i)), copied, out);
                            }
                        });
                    });
                }
            });
        }
        Block::Table { head, rows } => {
            egui::ScrollArea::horizontal().id_salt(id).auto_shrink([false, true]).show(ui, |ui| table(ui, head, rows, out));
        }
    }
}

const CELL: f32 = 14.0;
const PAD: Vec2 = Vec2::new(10.0, 7.0);

/// Widths for columns whose text needs (longest word, whole line), to fill at most `room`.
/// Short columns get all they need and long ones share the rest. When even the longest words
/// don't fit, the columns keep those and the table scrolls sideways.
fn column_widths(needs: &[(f32, f32)], room: f32) -> Vec<f32> {
    let full: f32 = needs.iter().map(|n| n.1).sum();
    let least: f32 = needs.iter().map(|n| n.0).sum();
    if full <= room {
        return needs.iter().map(|n| n.1).collect();
    }
    if least >= room {
        return needs.iter().map(|n| n.0).collect();
    }
    // Raise one shared limit until the room is used up.
    let (mut low, mut high) = (0.0, room);
    for _ in 0..24 {
        let limit = (low + high) / 2.0;
        let used: f32 = needs.iter().map(|n| n.1.min(limit).max(n.0)).sum();
        if used > room { high = limit } else { low = limit }
    }
    needs.iter().map(|n| n.1.min(low).max(n.0)).collect()
}

fn table(ui: &mut Ui, head: &[Vec<Span>], rows: &[Vec<Vec<Span>>], out: &mut Option<Click>) {
    let p = kit::palette(ui.ctx());
    let columns = rows.iter().map(Vec::len).chain([head.len()]).max().unwrap_or(0);
    if columns == 0 {
        return;
    }
    let measure = |ui: &Ui, cell: &[Span], bold: bool, width: f32| {
        let mut job = inline_job(ui, cell, CELL, bold, &mut Vec::new());
        job.wrap.max_width = width;
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let all = || std::iter::once((head, true)).chain(rows.iter().map(|r| (r.as_slice(), false)));
    let mut needs = vec![(24.0f32, 24.0f32); columns];
    for (row, bold) in all() {
        for (cell, need) in row.iter().zip(&mut needs) {
            let galley = measure(ui, cell, bold, f32::INFINITY);
            let mut word = 0.0f32;
            for line in &galley.rows {
                let mut from = None;
                for g in &line.row.glyphs {
                    if g.chr.is_whitespace() {
                        from = None;
                    } else {
                        word = word.max(g.pos.x + g.advance_width - *from.get_or_insert(g.pos.x));
                    }
                }
            }
            // A very long word, such as a web address, may be broken.
            need.0 = need.0.max(word.min(220.0).ceil() + 1.0);
            need.1 = need.1.max(galley.size().x.ceil() + 1.0).max(need.0);
        }
    }
    let widths = column_widths(&needs, ui.available_width() - columns as f32 * PAD.x * 2.0 - 2.0);
    let total = widths.iter().sum::<f32>() + columns as f32 * PAD.x * 2.0;
    egui::Frame::new().stroke(Stroke::new(1.0, p.line)).corner_radius(CornerRadius::same(8)).show(ui, |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ui.vertical(|ui| {
            for (n, (row, bold)) in all().enumerate() {
                let height = row.iter().zip(&widths).map(|(cell, w)| measure(ui, cell, bold, *w).size().y).fold(CELL * 1.5, f32::max);
                let (rect, _) = ui.allocate_exact_size(Vec2::new(total, height + PAD.y * 2.0), Sense::hover());
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                if n > 0 {
                    ui.painter().hline(rect.x_range(), rect.top(), Stroke::new(1.0, kit::mix(p.line, p.view_bg, if n == 1 { 0.0 } else { 0.5 })));
                }
                let mut x = rect.left();
                for (cell, w) in row.iter().zip(&widths) {
                    let inner = egui::Rect::from_min_size(egui::pos2(x + PAD.x, rect.top() + PAD.y), Vec2::new(*w, height));
                    // Not a scope: that would move the next row up to the end of this cell.
                    let mut child = ui.new_child(egui::UiBuilder::new().id_salt((n, x as i32)).max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)));
                    text(&mut child, cell, CELL, bold, false, out);
                    x += w + PAD.x * 2.0;
                }
            }
        });
    });
}

/// A code block: a header with the language, Open in Code mode and Copy, then the code.
pub fn code_block(ui: &mut Ui, lang: &str, code: &str, id: egui::Id, copied: &mut Option<(egui::Id, Instant)>) -> Option<Click> {
    let p = kit::palette(ui.ctx());
    let code = code.trim_end_matches('\n');
    let mut out = None;
    let bg = if p.dark { kit::mix(p.view_bg, Color32::BLACK, 0.25) } else { kit::mix(p.view_bg, p.fg, 0.035) };
    egui::Frame::new().fill(bg).corner_radius(CornerRadius::same(10)).stroke(Stroke::new(1.0, kit::mix(p.line, bg, 0.3))).show(ui, |ui| {
        ui.set_width(ui.available_width());
        egui::Frame::new().inner_margin(Margin { left: 12, right: 4, top: 2, bottom: 0 }).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(if lang.is_empty() { "code" } else { lang }).size(12.5).color(p.muted));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let fresh = copied.as_ref().is_some_and(|(cid, t)| *cid == id && t.elapsed() < Duration::from_millis(1200));
                    if kit::icon_button_sized(ui, if fresh { icons::CHECK } else { icons::COPY }, "Copy code", 15.0, true, None).clicked() {
                        ui.ctx().copy_text(code.to_string());
                        *copied = Some((id, Instant::now()));
                        ui.ctx().request_repaint_after(Duration::from_millis(1300));
                    }
                    if kit::icon_button_sized(ui, icons::PENCIL_SIMPLE_LINE, "Open in Code mode", 15.0, true, None).clicked() {
                        out = Some(Click::OpenInCode(code.to_string(), lang.to_string()));
                    }
                });
            });
        });
        ui.painter().hline(ui.min_rect().x_range(), ui.min_rect().bottom(), Stroke::new(1.0, kit::mix(p.line, bg, 0.5)));
        egui::ScrollArea::horizontal().id_salt(id).auto_shrink([false, true]).show(ui, |ui| {
            egui::Frame::new().inner_margin(Margin { left: 14, right: 14, top: 10, bottom: 12 }).show(ui, |ui| {
                let job = highlight(ui, code, lang, 13.5);
                ui.add(egui::Label::new(job).selectable(true).extend());
            });
        });
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses() {
        let b = parse("# Title\n\nSome **bold** and `code`.\n\n- one\n- two\n\n```py\nprint(1)\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n");
        assert!(matches!(&b[0], Block::Heading(1, _)));
        assert!(matches!(&b[1], Block::Para(s) if s.iter().any(|x| x.bold) && s.iter().any(|x| x.code)));
        assert!(matches!(&b[2], Block::List { items, .. } if items.len() == 2));
        assert!(matches!(&b[3], Block::Code { lang, code } if lang == "py" && code == "print(1)\n"));
        assert!(matches!(&b[4], Block::Table { head, rows } if head.len() == 2 && rows.len() == 1));
        // Unfinished, while streaming.
        let b = parse("Here:\n```rust\nfn main() {");
        assert!(matches!(&b[1], Block::Code { code, .. } if code.starts_with("fn main")));
    }

    #[test]
    fn breaks_and_odd_characters() {
        let b = parse("| a | b |\n|---|---|\n| K\u{2011}12 | one<br>two<BR />three |\n\n`a\u{2011}b` 5\u{202f}min\u{200b}");
        let words = |spans: &[Span]| spans.iter().map(|s| s.text.as_str()).collect::<String>();
        assert!(matches!(&b[0], Block::Table { rows, .. } if words(&rows[0][0]) == "K-12" && words(&rows[0][1]) == "one\ntwo\nthree"));
        // Code keeps every character.
        assert!(matches!(&b[1], Block::Para(s) if words(s) == "a\u{2011}b 5 min"));
    }

    #[test]
    fn widths_fill_the_room() {
        assert_eq!(column_widths(&[(20.0, 50.0), (30.0, 60.0)], 500.0), [50.0, 60.0]);
        let w = column_widths(&[(40.0, 60.0), (60.0, 900.0), (50.0, 700.0)], 600.0);
        assert!((w.iter().sum::<f32>() - 600.0).abs() < 1.0, "{w:?}");
        assert!((w[0] - 60.0).abs() < 1.0 && w[1] > 200.0 && w[2] > 200.0, "{w:?}");
        // Too many columns: the longest words still fit, and the table scrolls.
        assert_eq!(column_widths(&[(90.0, 300.0); 8], 400.0), [90.0; 8]);
    }
}
