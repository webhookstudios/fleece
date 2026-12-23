//! The Batch tab's state: writing the list with an AI, editing it, and making it.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;

use images_core::ai;
use images_core::batch::{self, Batch, Changes, Item, MOST, Status};
use images_core::engine::{Request, Step};
use images_core::{random_u64, safety};

use crate::app::{App, Running, SHAPES, enlarge};
use crate::worker::{Command, Job};

enum News {
    /// New pictures for the end of the list.
    Items(Vec<Item>),
    /// A new description for one row.
    Rewritten(usize, Item),
    Changes(Changes),
    Done(Result<(), String>),
}

pub struct Writing {
    pub what: String,
    pub stop: Arc<AtomicBool>,
    rx: Receiver<News>,
}

pub struct Pull {
    pub model: String,
    pub done: Arc<AtomicU64>,
    pub total: Arc<AtomicU64>,
    pub stop: Arc<AtomicBool>,
    rx: Receiver<Result<(), String>>,
}

#[derive(Default)]
pub struct State {
    pub list: Batch,
    pub count: usize,
    pub writing: Option<Writing>,
    /// (the user's words, or the AI's answer)
    pub talk: Vec<(bool, String)>,
    pub ask: String,
    pub error: Option<String>,
    /// The models Ollama has, or why it can't be asked.
    pub local: Option<Result<Vec<String>, String>>,
    local_rx: Option<Receiver<Result<Vec<String>, String>>>,
    pub pull: Option<Pull>,
    pub confirm_clear: bool,
    /// The finished picture showing large, if any.
    pub viewing: Option<Arc<Vec<u8>>>,
}

impl State {
    pub fn new() -> Self {
        Self { count: 10, ..Default::default() }
    }
}

impl App {
    pub fn refresh_local(&mut self) {
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(ai::local_models());
            ctx.request_repaint();
        });
        self.batch.local_rx = Some(rx);
    }

    /// The local model that will be asked.
    pub fn ai_model(&self) -> String {
        let saved = self.config.ai_model.as_str();
        let installed = matches!(&self.batch.local, Some(Ok(have)) if have.iter().any(|h| h == saved));
        if installed || ai::MODELS.iter().any(|m| m.0 == saved) {
            return saved.to_string();
        }
        // Prefer one that is already downloaded.
        let have = match &self.batch.local {
            Some(Ok(have)) => have.as_slice(),
            _ => &[],
        };
        ai::MODELS.iter().find(|m| have.iter().any(|h| h == m.0)).unwrap_or(&ai::MODELS[0]).0.to_string()
    }

    fn ready_model(&mut self) -> Option<String> {
        let model = self.ai_model();
        let problem = match &self.batch.local {
            Some(Err(e)) => Some(e.clone()),
            Some(Ok(have)) if !have.contains(&model) => Some("Download the writing model first.".to_string()),
            _ => None,
        };
        if problem.is_some() {
            self.batch.error = problem;
            return None;
        }
        Some(model)
    }

    /// Runs `work` with the writing model on its own thread.
    fn with_ai(&mut self, what: &str, work: impl FnOnce(&str, &Sender<News>, &AtomicBool, &egui::Context) -> Result<(), String> + Send + 'static) {
        if self.batch.writing.is_some() || self.running.is_some() {
            return;
        }
        self.batch.error = None;
        let Some(model) = self.ready_model() else { return };
        // The writing model needs the room the picture model is using.
        let _ = self.worker.send(Command::Unload);
        let (tx, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        self.batch.writing = Some(Writing { what: what.into(), stop: stop.clone(), rx });
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let result = work(&model, &tx, &stop, &ctx);
            let _ = tx.send(News::Done(result));
            ctx.request_repaint();
        });
    }

    /// Writes a new list from the request.
    pub fn write_list(&mut self) {
        let brief = self.batch.list.brief.trim().to_string();
        if brief.is_empty() {
            return;
        }
        if let Some(why) = safety::refuse(&brief, self.config.safe_for_work) {
            self.batch.error = Some(why.into());
            return;
        }
        // A new list replaces the old one, pictures and all.
        if self.batch.list.unsaved() > 0 {
            self.batch.error = Some("Save your pictures or clear the list before writing a new one.".into());
            return;
        }
        let count = self.batch.count.clamp(1, MOST);
        self.with_ai("Writing the list…", move |model, tx, stop, ctx| {
            let mut first = true;
            batch::write(model, &brief, count, vec![], |items| {
                // The old list is kept until the first new lot arrives.
                if first {
                    let _ = tx.send(News::Changes(Changes { remove: (0..MOST).collect(), ..Default::default() }));
                    first = false;
                }
                let _ = tx.send(News::Items(items));
                ctx.request_repaint();
                !stop.load(Ordering::Relaxed)
            })
        });
    }

    pub fn reroll(&mut self, index: usize) {
        let brief = self.batch.list.brief.clone();
        let brief = if brief.trim().is_empty() { self.batch.list.items[index].prompt.clone() } else { brief };
        let have: Vec<String> = self.batch.list.items.iter().map(|i| i.title.clone()).collect();
        self.with_ai("Writing another…", move |model, tx, _, _| {
            batch::write(model, &brief, 1, have, |mut items| {
                if let Some(item) = items.pop() {
                    let _ = tx.send(News::Rewritten(index, item));
                }
                false
            })
        });
    }

    pub fn chat(&mut self) {
        let message = self.batch.ask.trim().to_string();
        if message.is_empty() {
            return;
        }
        if let Some(why) = safety::refuse(&message, self.config.safe_for_work) {
            self.batch.error = Some(why.into());
            return;
        }
        let list = self.batch.list.clone();
        let was_free = self.batch.writing.is_none();
        self.with_ai("Changing the list…", {
            let message = message.clone();
            move |model, tx, stop, ctx| {
                let changes = batch::chat(model, &list, &message)?;
                let (add, about) = (changes.add, changes.add_about.clone());
                let _ = tx.send(News::Changes(changes));
                ctx.request_repaint();
                if add == 0 {
                    return Ok(());
                }
                let brief = format!("{}. Now write ones showing: {about}", list.brief);
                let have = list.items.iter().map(|i| i.title.clone()).collect();
                batch::write(model, &brief, add, have, |items| {
                    let _ = tx.send(News::Items(items));
                    ctx.request_repaint();
                    !stop.load(Ordering::Relaxed)
                })
            }
        });
        if was_free && self.batch.writing.is_some() {
            self.batch.talk.push((true, message));
            self.batch.ask.clear();
        }
    }

    pub fn import_list(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter("List", &["txt", "csv"]).pick_file() else { return };
        self.import_from(path);
    }

    pub fn import_from(&mut self, path: PathBuf) {
        let csv = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("csv"));
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                let items = batch::import(&text, csv);
                if items.is_empty() {
                    self.batch.error = Some("No descriptions in that file. Use one per line, or a CSV with a \"prompt\" column.".into());
                    return;
                }
                self.batch.error = None;
                let room = MOST.saturating_sub(self.batch.list.items.len());
                self.toast(format!("Added {}", items.len().min(room)));
                self.batch.list.items.extend(items.into_iter().take(room));
                    }
            Err(e) => self.batch.error = Some(format!("Couldn't read that file: {e}")),
        }
    }

    pub fn clear_list(&mut self) {
        let brief = std::mem::take(&mut self.batch.list.brief);
        self.batch.list = Batch { brief, ..Default::default() };
        self.batch.talk.clear();
    }

    pub fn pull_model(&mut self) {
        let model = self.ai_model();
        let (done, total, stop) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
        let (tx, rx) = channel();
        let (m, d, t, s, ctx) = (model.clone(), done.clone(), total.clone(), stop.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let result = ai::pull(&m, |done, total| {
                d.store(done, Ordering::Relaxed);
                t.store(total, Ordering::Relaxed);
                !s.load(Ordering::Relaxed)
            });
            let _ = tx.send(result);
            ctx.request_repaint();
        });
        self.batch.pull = Some(Pull { model, done, total, stop, rx });
    }

    pub fn poll_batch(&mut self) {
        if let Some(Ok(have)) = self.batch.local_rx.as_ref().map(|r| r.try_recv()) {
            self.batch.local = Some(have);
            self.batch.local_rx = None;
        }
        if let Some(Ok(result)) = self.batch.pull.as_ref().map(|p| p.rx.try_recv()) {
            self.batch.pull = None;
            if let Err(e) = result {
                self.batch.error = Some(e);
            }
            self.refresh_local();
        }
        let mut news = vec![];
        if let Some(w) = &self.batch.writing {
            news.extend(w.rx.try_iter());
        }
        if news.is_empty() {
            return;
        }
        for n in news {
            match n {
                News::Items(items) => {
                    let room = MOST.saturating_sub(self.batch.list.items.len());
                    self.batch.list.items.extend(items.into_iter().take(room));
                }
                News::Rewritten(i, item) => {
                    if let Some(old) = self.batch.list.items.get_mut(i) {
                        *old = Item { picture: old.picture.take(), saved: old.saved.take(), ..item };
                    }
                }
                News::Changes(c) if c.remove.len() == MOST => {
                    self.batch.list.items.clear();
                    self.batch.talk.clear();
                }
                News::Changes(c) => {
                    c.apply(&mut self.batch.list);
                    if !c.reply.is_empty() {
                        self.batch.talk.push((false, c.reply.clone()));
                    }
                }
                News::Done(result) => {
                    self.batch.writing = None;
                    if let Err(e) = result {
                        self.batch.error = Some(e);
                    }
                }
            }
        }
    }

    // ---- making the list -------------------------------------------------------------------

    pub fn make_batch(&mut self) {
        if self.running.is_some() || self.batch.writing.is_some() || !self.ready() {
            return;
        }
        let Some(model) = self.find_model() else {
            self.model = None;
            return;
        };
        self.batch.error = None;
        let style = self.config.style.trim().to_string();
        let (_, width, height) = SHAPES[self.config.shape];
        let how = self.image_settings();
        let steps = how.steps[self.config.quality];
        let guidance = how.guidance.unwrap_or(self.config.guidance);
        let mut negative = self.config.negative.trim().to_string();
        if self.config.safe_for_work {
            negative = [negative.as_str(), safety::SAFE_NEGATIVE].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(", ");
        }
        let (mut requests, mut rows) = (vec![], vec![]);
        for (i, item) in self.batch.list.items.iter_mut().enumerate() {
            if item.status == Status::Done {
                continue;
            }
            let prompt = [item.prompt.trim(), style.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(", ");
            if let Some(why) = safety::refuse(&prompt, self.config.safe_for_work) {
                item.status = Status::Failed(why.into());
                continue;
            }
            item.status = Status::Waiting;
            item.seed = random_u64() % 1_000_000_000;
            requests.push(Request { only: None, prompt, negative: negative.clone(), width, height, enlarge: enlarge(self.config.shape, self.config.size), steps, guidance, seed: item.seed, start_from: None, matching: None, mend_faces: self.config.mend_faces, sampler: how.sampler, scheduler: how.scheduler });
            rows.push(i);
        }
        self.save_config();
        if requests.is_empty() {
            return;
        }
        let unload_ai = Some(self.ai_model());
        let cancel = Arc::new(AtomicBool::new(false));
        self.running = Some(Running { cancel: cancel.clone(), started: Instant::now(), count: requests.len(), made: 0, step: Step::default(), loading: false, rows: Some(rows) });
        let _ = self.worker.send(Command::Make(Job { model, lean: self.config.always_save_memory, requests, touch: None, cancel, batch: true, unload_ai }));
    }

    pub fn batch_made(&mut self, row: usize, png: Arc<Vec<u8>>) {
        if let Some(item) = self.batch.list.items.get_mut(row) {
            item.status = Status::Done;
            item.picture = Some(png);
            item.saved = None;
        }
    }

    pub fn save_row(&mut self, row: usize) {
        let Some(item) = self.batch.list.items.get(row) else { return };
        let Some(png) = item.picture.clone() else { return };
        let name = batch::file_name(row + 1, &item.title);
        if let Some(path) = self.save_one(&name, &png)
            && let Some(item) = self.batch.list.items.get_mut(row)
        {
            item.saved = Some(path);
        }
    }

    /// Saves every made picture into a folder the user picks.
    pub fn save_all(&mut self) {
        let _ = std::fs::create_dir_all(&self.paths.pictures);
        let Some(folder) = rfd::FileDialog::new().set_directory(&self.paths.pictures).pick_folder() else { return };
        self.save_all_to(folder);
    }

    pub fn save_all_to(&mut self, folder: PathBuf) {
        match self.batch.list.save_all(&folder, self.config.style.trim(), self.config.save_catalog) {
            Ok(n) => self.toast(format!("Saved {n}")),
            Err(e) => self.batch.error = Some(format!("Couldn't save the pictures: {e}")),
        }
    }

    pub fn batch_failed(&mut self, row: usize, why: String) {
        if let Some(item) = self.batch.list.items.get_mut(row) {
            item.status = Status::Failed(why);
        }
    }
}
