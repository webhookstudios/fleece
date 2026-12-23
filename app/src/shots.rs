//! Test mode. `FLEECE_SHOT=<dir>` runs the steps in `FLEECE_STEPS` (comma-separated), then
//! quits. Steps:
//!   shot:<name>        save a screenshot as <dir>/<name>.png
//!   wait:<seconds>     wait
//!   chat | code        switch mode
//!   send:<text>        send a chat message and wait for the answer
//!   ask:<text>         ask the Code mode assistant and wait for the answer
//!   agent:<text>       give the agent a job and wait until it asks or is done
//!   agentyes[:always] | agentno  answer it, and wait again
//!   quick:<key>        a quick action (explain, fix, comment, improve, tests) and wait
//!   apply              apply the first change waiting to be applied
//!   open:<file>        open a file (relative to the project) in Code mode
//!   save | run         save the open file / press Run
//!   models | settings | policies | about | quickopen | find:<text> | close  dialogs
//!   checkollama | updateollama  look for a newer Ollama / update it and wait
//!   tab:<recommended|hub|installed>  a part of Get models
//!   hub:<text>         search Hugging Face and wait
//!   sizes:<owner/model>  show a found model's sizes and wait
//!   model:<name>       pick the chat's model
//!   startpull:<name> | stoppull  start a download without waiting / cancel them all
//!   pull:<name> | remove:<name>  download a model and wait / remove it
//!   theme:<id> | scheme:<light|dark>
//!   batchadd:<file>    a finished row in Images > Batch
//!   click:<x> <y> | key:<name>  a real click or key press, in points
//!   window:<w>x<h>     resize the window
//!   type:<words>       type, with + for a space
//!   shape:<n> | size:<n>  the picture's shape and size in Images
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
    /// Pretend input, one entry a frame.
    pub input: std::collections::VecDeque<Vec<egui::Event>>,
}

impl Shots {
    pub fn from_env() -> Option<Self> {
        let dir = std::env::var_os("FLEECE_SHOT")?;
        let steps = std::env::var("FLEECE_STEPS").unwrap_or_else(|_| "wait:2,shot:welcome".into());
        let _ = std::fs::create_dir_all(&dir);
        Some(Self { dir: dir.into(), steps: steps.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(), at: 0, since: Instant::now(), started: false, slot: Default::default(), waiting_shot: None, input: Default::default() })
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
            // Starts a job and stops it after two seconds.
            "agentstop" => {
                if first {
                    app.agent_ask(arg);
                    return;
                }
                if el > Duration::from_secs(2) {
                    app.code().agent.stop();
                    if !app.code().agent.working() {
                        println!("stopped after {} ms", el.as_millis() - 2000);
                        self.next();
                    }
                }
                return;
            }
            "agent" | "agentyes" | "agentno" => {
                // Until it asks for something, or is done.
                if first {
                    let waiting = app.code().agent.waiting();
                    match (cmd, waiting) {
                        ("agent", _) => app.agent_ask(arg),
                        (_, Some(id)) => app.code().agent.answer(id, cmd == "agentyes", arg == "always"),
                        _ => {}
                    }
                    return;
                }
                let a = &app.code().agent;
                if !a.working() || a.waiting().is_some() || el > Duration::from_secs(300) {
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
            "hub" | "sizes" | "pull" => {
                if first {
                    match cmd {
                        "hub" => {
                            app.hub.query = arg.into();
                            app.hub_search();
                        }
                        "sizes" => app.hub_toggle(arg),
                        _ => app.download(arg),
                    }
                    return;
                }
                let busy = match cmd {
                    "hub" => app.hub.busy,
                    "sizes" => app.hub.open.get(arg).is_some_and(|s| s.is_none()),
                    _ => app.downloads.contains_key(arg),
                };
                if busy {
                    return;
                }
                if let Some((t, _)) = &app.toast {
                    println!("{cmd}: {t}");
                }
            }
            "tab" => {
                app.dialogs.models_tab = match arg {
                    "hub" => crate::app::ModelsTab::Hub,
                    "installed" => crate::app::ModelsTab::Installed,
                    _ => crate::app::ModelsTab::Recommended,
                }
            }
            "checkollama" => {
                if first {
                    app.check_ollama();
                }
                if app.ollama.checking {
                    return;
                }
            }
            "updateollama" => {
                if first {
                    let ask = app.dialogs.update_ollama.take();
                    app.update_ollama(ask.and_then(|a| a.model));
                }
                if let Some(s) = &app.ollama.updating {
                    println!("update: {s}");
                    return;
                }
                println!("update ended: {:?}, downloads {:?}", app.toast.as_ref().map(|t| &t.0), app.downloads.keys());
            }
            "startpull" => app.download(arg),
            "stoppull" => {
                for d in app.downloads.values() {
                    d.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            }
            "remove" => app.remove_model(arg),
            "model" => app.pick_model(arg),
            "attach" => app.attach(arg.into()),
            "offline" => app.set_offline(arg != "off"),
            "speech" => app.set_mode(Mode::Speech),
            "say" => {
                let (voice, speed) = (app.config.speech_voice.clone(), app.config.speech_speed);
                if let Some(s) = &mut app.speech {
                    s.text = arg.replace('+', " ");
                    s.speak(&voice, speed);
                }
            }
            "chat" => app.set_mode(Mode::Chat),
            "listen" => {
                app.set_mode(Mode::Speech);
                app.writing_down = true;
            }
            "hear" => app.write_down(arg.into()),
            "code" => app.set_mode(Mode::Code),
            "images" => {
                app.set_mode(Mode::Images);
                if let Some(images) = &mut app.images {
                    images.settings = arg == "settings";
                    match arg {
                        "agree" => images.accept(),
                        "batch" => images.tab = images_ui::Tab::Batch,
                        "create" => images.tab = images_ui::Tab::Create,
                        // Start and stop the Quick start download and the list writer's model.
                        "quick" => images.start_download(images_ui::packs().iter().filter(|p| p.recommended).map(|p| p.id).collect()),
                        "pull" => images.pull_model(),
                        "stop" => {
                            if let Some(d) = &images.download {
                                d.progress.stop.store(true, std::sync::atomic::Ordering::Relaxed);
                            }
                            if let Some(p) = &images.batch.pull {
                                p.stop.store(true, std::sync::atomic::Ordering::Relaxed);
                            }
                        }
                        _ => {}
                    }
                }
            }
            // "picture:words" makes one and waits for it; "ref:", "use:" and "similar:" set up a
            // picture to start from; "savepic:path" saves the newest.
            "picture" => {
                let Some(images) = &mut app.images else { return };
                if first {
                    images.config.prompt = arg.into();
                    images.generate();
                    return;
                }
                if images.running.is_none() || el > Duration::from_secs(600) {
                    if let Some(why) = &images.error {
                        eprintln!("picture: {why}");
                    }
                    self.next();
                }
                return;
            }
            // "openpic:file" opens a picture; "paint:x y width words" fixes a spot; "larger:2".
            "openpic" => {
                if let Some(images) = &mut app.images {
                    images.open_picture(std::path::Path::new(arg));
                }
            }
            "paint" | "larger" => {
                let Some(images) = &mut app.images else { return };
                if first {
                    if cmd == "larger" {
                        images.enlarge(arg.parse().unwrap_or(2));
                    } else {
                        images.try_fix(arg);
                    }
                    return;
                }
                if images.running.is_none() || el > Duration::from_secs(600) {
                    if let Some(why) = &images.error {
                        eprintln!("{cmd}: {why}");
                    }
                    self.next();
                }
                return;
            }
            "ref" | "use" | "similar" | "savepic" | "shape" | "size" => {
                if let Some(images) = &mut app.images {
                    match cmd {
                        "shape" => images.config.shape = arg.parse().unwrap_or(0),
                        "size" => images.config.size = arg.parse().unwrap_or(0),
                        "ref" => images.reference = Some(arg.into()),
                        "similar" => images.similarity = arg.parse().unwrap_or(40.0),
                        "use" => {
                            images.reference_use = match arg {
                                "style" => images_ui::Use::Style,
                                "face" => images_ui::Use::Face,
                                _ => images_ui::Use::Layout,
                            }
                        }
                        _ => {
                            if let Some(p) = images.history.items.first() {
                                let _ = std::fs::write(arg, p.png.as_slice());
                            }
                        }
                    }
                }
            }
            "folder" => app.set_folder(Some(arg.into())),
            "batchadd" => {
                if let Some(images) = &mut app.images
                    && let Err(e) = images_ui::add_finished(images, std::path::Path::new(arg))
                {
                    eprintln!("batchadd: {e}");
                }
            }
            "click" => {
                if let Some((x, y)) = arg.split_once(' ').and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?))) {
                    let pos = egui::pos2(x, y);
                    let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
                    self.input.extend([vec![egui::Event::PointerMoved(pos)], vec![button(true)], vec![button(false)]]);
                }
            }
            "window" => {
                if let Some((w, h)) = arg.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(w, h)));
                }
            }
            "type" => self.input.push_back(vec![egui::Event::Text(arg.replace('+', " "))]),
            // "drag:x y x2 y2"
            "drag" => {
                if let [x, y, x2, y2] = arg.split(' ').filter_map(|v| v.parse::<f32>().ok()).collect::<Vec<_>>()[..] {
                    let at = |t: f32| egui::pos2(x + (x2 - x) * t, y + (y2 - y) * t);
                    let button = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
                    self.input.extend([vec![egui::Event::PointerMoved(at(0.0))], vec![button(at(0.0), true)]]);
                    self.input.extend((1..=10).map(|i| vec![egui::Event::PointerMoved(at(i as f32 / 10.0))]));
                    self.input.push_back(vec![button(at(1.0), false)]);
                }
            }
            "key" => {
                if let Some(key) = egui::Key::from_name(arg) {
                    let press = |pressed| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Default::default() };
                    self.input.extend([vec![press(true)], vec![press(false)]]);
                }
            }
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
