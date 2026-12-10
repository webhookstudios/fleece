//! Test mode. `FLEECE_SHOT=<dir>` runs the steps in `FLEECE_STEPS` (comma-separated), then
//! quits. Steps:
//!   shot:<name>        save a screenshot as <dir>/<name>.png
//!   wait:<seconds>     wait
//!   chat | code        switch mode
//!   send:<text>        send a chat message and wait for the answer
//!   ask:<text>         ask the Code mode assistant and wait for the answer
//!   quick:<key>        a quick action (explain, fix, comment, improve, tests) and wait
//!   apply              apply the first change waiting to be applied
//!   open:<file>        open a file (relative to the project) in Code mode
//!   save | run         save the open file / press Run
//!   models | settings | policies | about | quickopen | find:<text> | close  dialogs
//!   theme:<id> | scheme:<light|dark>
//!   dump               print the open file and the chat to stdout

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::app::{FleeceApp, Mode};

pub struct Shots {
    dir: PathBuf,
    steps: Vec<String>,
    at: usize,
    since: Instant,
    started: bool,
    slot: Arc<Mutex<Option<Arc<egui::ColorImage>>>>,
    waiting_shot: Option<String>,
}

impl Shots {
    pub fn from_env() -> Option<Self> {
        let dir = std::env::var_os("FLEECE_SHOT")?;
        let steps = std::env::var("FLEECE_STEPS").unwrap_or_else(|_| "wait:2,shot:welcome".into());
        let _ = std::fs::create_dir_all(&dir);
        Some(Self { dir: dir.into(), steps: steps.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(), at: 0, since: Instant::now(), started: false, slot: Default::default(), waiting_shot: None })
    }

    fn next(&mut self) {
        self.at += 1;
        self.since = Instant::now();
        self.started = false;
    }

    pub fn tick(&mut self, ctx: &egui::Context, app: &mut FleeceApp) {
        ctx.request_repaint_after(Duration::from_millis(100));
        if let Some(name) = self.waiting_shot.clone() {
            let taken = self.slot.lock().unwrap().take();
            if let Some(img) = taken {
                let raw: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
                let path = self.dir.join(format!("{name}.png"));
                if let Err(e) = image::save_buffer(&path, &raw, img.width() as u32, img.height() as u32, image::ColorType::Rgba8) {
                    eprintln!("shot {name}: {e}");
                }
                println!("shot {}", path.display());
                self.waiting_shot = None;
                self.next();
            } else if self.since.elapsed() > Duration::from_secs(4) {
                // The request was lost (it happens when a window opens that frame): ask again.
                self.since = Instant::now() - Duration::from_millis(400);
                self.waiting_shot = None;
            }
            return;
        }
        if self.at >= self.steps.len() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            app.allow_close = true;
            return;
        }
        let step = self.steps[self.at].clone();
        let (cmd, arg) = step.split_once(':').unwrap_or((&step, ""));
        let el = self.since.elapsed();
        if el < Duration::from_millis(400) {
            return;
        }
        let first = !self.started;
        self.started = true;
        match cmd {
            "shot" => {
                if el > Duration::from_millis(900) {
                    let slot = self.slot.clone();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                        *slot.lock().unwrap() = Some(img);
                    })));
                    self.waiting_shot = Some(arg.to_string());
                    self.since = Instant::now();
                }
                return;
            }
            "wait" => {
                if el.as_secs_f32() >= arg.parse::<f32>().unwrap_or(1.0) {
                    self.next();
                }
                return;
            }
            "send" | "ask" | "quick" => {
                if first {
                    match cmd {
                        "send" => app.send_text(arg),
                        "ask" => app.ask(arg, "", None),
                        _ => app.quick(arg),
                    }
                    return;
                }
                let busy = app.live.is_some() || app.code.as_ref().is_some_and(|c| c.ai.streaming());
                if !busy || el > Duration::from_secs(300) {
                    self.next();
                }
                return;
            }
            "chat" => app.set_mode(Mode::Chat),
            "code" => app.set_mode(Mode::Code),
            "open" => {
                app.set_mode(Mode::Code);
                if let Some(root) = app.code().project.clone() {
                    app.code().open_file(&root.join(arg));
                }
            }
            "apply" => {
                let found = app.code.as_ref().and_then(|c| {
                    c.ai.items.iter().enumerate().find_map(|(i, it)| match it {
                        crate::code::Item::Reply(r) => r.cards.iter().position(|c| c.state == crate::code::CardState::Waiting && c.problem.is_none()).map(|n| (i, n)),
                        _ => None,
                    })
                });
                match found {
                    Some((i, n)) => app.apply_card(i, n),
                    None => println!("apply: no change waiting"),
                }
            }
            "save" => {
                let i = app.code().current;
                app.code().save_tab(i, false);
            }
            "run" => {
                let c = app.config.clone();
                app.code().run(&c, 0);
            }
            "models" => app.dialogs.models = Some(app.mode == Mode::Code),
            "settings" => app.open_settings(),
            "policies" => app.dialogs.policies = true,
            "about" => app.dialogs.about = true,
            "quickopen" => app.code().quick_open(),
            "find" => {
                crate::code::open_find(app.code(), false);
                app.code().find.query = arg.into();
            }
            "close" => {
                app.dialogs = crate::app::Dialogs::default();
                if let Some(c) = &mut app.code {
                    c.quick_open = None;
                    c.find.open = false;
                }
            }
            "theme" => {
                app.config.theme = arg.into();
            }
            "scheme" => {
                app.config.scheme = arg.into();
            }
            "dump" => {
                if let Some(t) = app.code.as_ref().and_then(|c| c.tab()) {
                    println!("--- file {:?} (modified {})\n{}\n---", t.path, t.modified, t.text);
                }
                if let Some(c) = &app.code {
                    for it in &c.ai.items {
                        if let crate::code::Item::Reply(r) = it {
                            println!("--- assistant ({} changes, error {:?})\n{}\n---", r.cards.len(), r.error, r.content);
                        }
                    }
                }
                for m in &app.chat.messages {
                    println!("--- {} {:?}\n{}\n---", m.role, m.stats, m.content);
                }
            }
            other => println!("unknown step {other}"),
        }
        self.next();
    }
}
