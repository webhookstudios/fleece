//! The app's state and everything that changes it.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use egui::{ColorImage, TextureHandle, TextureOptions};
use images_core::engine::{Matching, Request, Step};
use images_core::model::{self, Progress};
use images_core::store::{Config, History, Paths, Picture};
use images_core::{random_u64, safety};

use crate::worker::{Command, Event, Job};

/// (name, width, height): the sizes the model was trained around.
pub const SHAPES: &[(&str, u32, u32)] =
    &[("Square", 1024, 1024), ("Landscape", 1216, 832), ("Portrait", 832, 1216), ("Wide", 1344, 768), ("Tall", 768, 1344)];
/// (name, times the shape's own width and height). Results are rounded up to 64, as the engine does.
pub const SIZES: &[(&str, f32)] = &[("Standard", 1.0), ("Large", 1.5), ("Extra large", 2.0)];

/// The width and height of a shape at one of the sizes.
pub fn pixels(shape: usize, size: usize) -> (u32, u32) {
    let (_, w, h) = SHAPES[shape];
    let by = |n: u32| ((n as f32 * SIZES[size].1) as u32).next_multiple_of(64);
    (by(w), by(h))
}

/// The size to redraw a picture at, for anything above standard.
pub fn enlarge(shape: usize, size: usize) -> Option<(u32, u32)> {
    (size > 0).then(|| pixels(shape, size))
}

/// The everyday name of each shape's proportions; the exact sizes are the ones the models know,
/// a touch off for the wider ones.
pub const RATIOS: &[&str] = &["1:1", "3:2", "2:3", "16:9", "9:16"];
/// The steps for each come from the image model in use.
pub const QUALITIES: &[&str] = &["Quick", "Standard", "Fine"];

/// What a picture added on the Create tab is used for.
#[derive(Clone, Copy, PartialEq)]
pub enum Use {
    Layout,
    Style,
    Face,
}

pub struct Running {
    pub cancel: Arc<AtomicBool>,
    pub started: Instant,
    pub count: usize,
    pub made: usize,
    pub step: Step,
    pub loading: bool,
    /// For a batch: which list row each request is for.
    pub rows: Option<Vec<usize>>,
}

#[derive(PartialEq)]
pub enum Tab {
    Create,
    Batch,
}

pub struct Download {
    pub progress: Arc<Progress>,
    pub total: u64,
    result: Receiver<Result<(), String>>,
}

type Loaded = (u64, bool, Option<ColorImage>);

pub struct App {
    pub tab: Tab,
    pub batch: crate::batch::State,
    pub ctx: egui::Context,
    pub paths: Paths,
    pub config: Config,
    /// A chat model the host app has loaded, unloaded to make room for a picture.
    pub host_model: Option<String>,
    /// Whether the image engine is on this computer.
    pub engine: bool,
    pub history: History,
    pub selected: usize,
    /// The seed box; empty means a new one each time.
    pub seed: String,
    /// Create tab: a picture to start from, and how much to change it.
    pub reference: Option<std::path::PathBuf>,
    pub similarity: f32,
    pub reference_use: Use,
    /// Create tab: whether the "leave out" box and the rarer settings are showing.
    pub leave_out: bool,
    pub more: bool,
    pub running: Option<Running>,
    /// Painting over a spot of the picture being shown.
    pub fixing: Option<crate::touch::Fixing>,
    pub error: Option<String>,
    pub download: Option<Download>,
    pub model: Option<PathBuf>,
    /// The "I agree" box on the setup screen.
    pub agreed: bool,
    pub settings: bool,
    pub toast: Option<(String, Instant)>,
    /// Asking before closing with unsaved pictures, and the answer.
    pub ask_close: bool,
    pub close_anyway: bool,
    pub(crate) worker: Sender<Command>,
    events: Receiver<Event>,
    textures: HashMap<(u64, bool), TextureHandle>,
    loading: HashSet<(u64, bool)>,
    load_tx: Sender<Loaded>,
    load_rx: Receiver<Loaded>,
}

impl App {
    pub fn new(ctx: egui::Context) -> Self {
        let paths = Paths::get();
        let mut config = Config::load(&paths.config);
        config.shape = config.shape.min(SHAPES.len() - 1);
        config.size = config.size.min(SIZES.len() - 1);
        config.quality = config.quality.min(QUALITIES.len() - 1);
        config.count = config.count.clamp(1, 4);
        images_core::store::tidy(&paths.data);
        // Earlier builds could save keys for online services.
        for service in ["claude", "openai", "gemini", "kimi", "other"] {
            let _ = std::fs::remove_file(paths.config.join(format!("key-{service}")));
        }
        let history = History::default();
        let engine = images_core::engine::find(&paths.data).is_some();
        let (worker, events) = crate::worker::spawn(ctx.clone(), paths.data.clone());
        let (load_tx, load_rx) = channel();
        let model = model::find(&paths.data, &config.model_path, &config.image_model);
        let batch = crate::batch::State::new();
        let mut app = Self {
            tab: Tab::Create,
            batch,
            ctx,
            agreed: config.accepted_license,
            paths,
            config,
            host_model: None,
            engine,
            history,
            selected: 0,
            seed: String::new(),
            reference: None,
            similarity: 40.0,
            reference_use: Use::Layout,
            leave_out: false,
            more: false,
            running: None,
            fixing: None,
            error: None,
            download: None,
            model,
            settings: false,
            toast: None,
            ask_close: false,
            close_anyway: false,
            worker,
            events,
            textures: HashMap::new(),
            loading: HashSet::new(),
            load_tx,
            load_rx,
        };
        app.refresh_local();
        app
    }

    pub fn ready(&self) -> bool {
        self.engine && self.model.is_some() && self.config.accepted_license
    }

    pub fn save_config(&self) {
        let _ = self.config.save(&self.paths.config);
    }

    pub fn toast(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), Instant::now() + Duration::from_secs(4)));
    }

    /// Call every frame, also while the host is showing something else (`shown` false).
    pub fn frame_start(&mut self, ctx: &egui::Context, shown: bool) {
        self.poll_worker();
        self.poll_download();
        self.poll_batch();
        if ctx.input(|i| i.viewport().close_requested()) && !self.close_anyway && self.unsaved() > 0 {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.ask_close = true;
        }
        while let Ok((id, thumb, image)) = self.load_rx.try_recv() {
            if let Some(image) = image {
                let t = ctx.load_texture(format!("picture-{id}-{thumb}"), image, TextureOptions::LINEAR);
                self.textures.insert((id, thumb), t);
            }
        }
        if shown && ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Enter)) {
            match self.tab {
                Tab::Create if self.is_fixing() => self.fix(),
                Tab::Create => self.generate(),
                Tab::Batch => self.chat(),
            }
        }
        if let Some((_, until)) = &self.toast {
            if Instant::now() > *until {
                self.toast = None;
            } else {
                ctx.request_repaint_after(until.saturating_duration_since(Instant::now()));
            }
        }
        if self.running.is_some() || self.download.is_some() || self.batch.writing.is_some() || self.batch.pull.is_some() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
    }

    /// The picture's texture, decoding it in the background the first time.
    pub fn texture(&mut self, id: u64, png: &Arc<Vec<u8>>, thumb: bool) -> Option<TextureHandle> {
        let key = (id, thumb);
        if let Some(t) = self.textures.get(&key) {
            return Some(t.clone());
        }
        if self.loading.insert(key) {
            // Full-size textures are big: keep only the few most recently wanted.
            if !thumb && self.textures.keys().filter(|k| !k.1).count() >= 6 {
                self.textures.retain(|k, _| k.1);
                self.loading.retain(|k| k.1 || k.0 == id);
            }
            let (png, tx, ctx) = (png.clone(), self.load_tx.clone(), self.ctx.clone());
            std::thread::spawn(move || {
                let _ = tx.send((id, thumb, load(&png, thumb)));
                ctx.request_repaint();
            });
        }
        None
    }

    // ---- saving ------------------------------------------------------------------------------

    pub fn unsaved(&self) -> usize {
        self.history.items.iter().filter(|p| p.saved.is_none()).count() + self.batch.list.unsaved()
    }

    /// Asks where to put one picture, then writes it.
    pub fn save_one(&mut self, name: &str, png: &[u8]) -> Option<PathBuf> {
        let _ = std::fs::create_dir_all(&self.paths.pictures);
        let path = rfd::FileDialog::new().add_filter("Picture", &["png"]).set_directory(&self.paths.pictures).set_file_name(name).save_file()?;
        match std::fs::write(&path, png) {
            Ok(()) => {
                self.toast("Saved");
                Some(path)
            }
            Err(e) => {
                let why = Some(format!("Couldn't save the picture: {e}"));
                if self.tab == Tab::Batch { self.batch.error = why } else { self.error = why }
                None
            }
        }
    }

    pub fn save_history(&mut self, index: usize) {
        let Some(p) = self.history.items.get(index).cloned() else { return };
        if let Some(path) = self.save_one(&p.file_name(), &p.png)
            && let Some(p) = self.history.items.get_mut(index)
        {
            p.saved = Some(path);
        }
    }

    // ---- making pictures -------------------------------------------------------------------

    pub fn generate(&mut self) {
        if self.running.is_some() || self.batch.writing.is_some() || !self.ready() {
            return;
        }
        let prompt = self.config.prompt.trim().to_string();
        if prompt.is_empty() {
            return;
        }
        // A picture to start from may show a real person, so nothing sexual is made from one.
        let safe = self.config.safe_for_work || self.reference.is_some();
        let style = self.config.create_style.as_str();
        let full = if style.is_empty() { prompt.clone() } else { format!("{prompt}, {style}") };
        self.error = safety::refuse(&full, safe).map(|why| {
            if self.reference.is_some() && !self.config.safe_for_work && safety::refuse(&full, false).is_none() {
                "Sexual pictures can't be made from a picture you add.".into()
            } else {
                why.into()
            }
        });
        if self.error.is_some() {
            return;
        }
        let Some(model) = self.find_model() else {
            self.model = None;
            return;
        };
        let typed = self.seed.trim();
        let seed = match typed.parse::<u64>() {
            Ok(n) => n,
            Err(_) if typed.is_empty() => random_u64() % 1_000_000_000,
            Err(_) => {
                self.error = Some("The seed is a whole number, or leave it empty.".into());
                return;
            }
        };
        let (_, width, height) = SHAPES[self.config.shape];
        let how = self.image_settings();
        let steps = how.steps[self.config.quality];
        let guidance = how.guidance.unwrap_or(self.config.guidance);
        let (mut start_from, mut matching) = (None, None);
        if let Some(path) = self.reference.clone() {
            let likeness = self.similarity / 100.0;
            let adapter = match self.reference_use {
                Use::Layout => None,
                Use::Style => Some(model::STYLE_ADAPTER),
                Use::Face => Some(model::FACE_ADAPTER),
            };
            if adapter.is_some() && !self.can_match() {
                self.error = Some("Download Face and style matching under Settings first.".into());
                return;
            }
            // A face or style picture is looked at as a square; a layout fills the new shape.
            let (w, h) = if adapter.is_some() { (1024, 1024) } else { (width, height) };
            let png = match reference_png(&path, w, h) {
                Ok(png) => png,
                Err(why) => {
                    self.error = Some(format!("Couldn't open the picture to start from: {why}"));
                    return;
                }
            };
            match adapter {
                Some(adapter) => matching = Some(Matching { picture: png, strength: 0.3 + 0.7 * likeness, adapter }),
                // How much the engine may change it: from 0.9 (0% alike) to 0.2 (100% alike).
                None => start_from = Some((png, 0.9 - 0.7 * likeness)),
            }
        }
        let mut negative = self.config.negative.trim().to_string();
        if safe {
            negative = [negative.as_str(), safety::SAFE_NEGATIVE].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(", ");
        }
        let requests: Vec<Request> = (0..self.config.count as u64)
            .map(|i| Request {
                prompt: full.clone(),
                negative: negative.clone(),
                width,
                height,
                enlarge: enlarge(self.config.shape, self.config.size),
                steps,
                guidance,
                seed: seed.wrapping_add(i),
                start_from: start_from.clone(),
                only: None,
                mend_faces: if matching.is_none() { self.config.mend_faces } else { 0 },
                matching: matching.clone(),
                sampler: how.sampler,
                scheduler: how.scheduler,
            })
            .collect();
        let cancel = Arc::new(AtomicBool::new(false));
        self.running = Some(Running { cancel: cancel.clone(), started: Instant::now(), count: requests.len(), made: 0, step: Step::default(), loading: false, rows: None });
        let _ = self.worker.send(Command::Make(Job { model, lean: self.config.always_save_memory, requests, touch: None, cancel, batch: false, unload_ai: self.host_model.clone() }));
        self.save_config();
    }

    pub fn cancel(&mut self) {
        if let Some(r) = &self.running {
            r.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub fn unload(&mut self) {
        if self.running.is_none() {
            let _ = self.worker.send(Command::Unload);
            self.toast("Graphics memory freed");
        }
    }

    fn poll_worker(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Starting => {
                    if let Some(r) = &mut self.running {
                        r.loading = true;
                    }
                }
                Event::Step { picture, step } => {
                    if let Some(r) = &mut self.running {
                        r.made = picture;
                        r.step = step;
                        r.loading = false;
                    }
                }
                Event::Failed { picture, why } => {
                    if let Some(row) = self.running.as_ref().and_then(|r| r.rows.as_ref()).and_then(|rows| rows.get(picture)).copied() {
                        self.batch_failed(row, why);
                    }
                }
                Event::Made { picture, made } => {
                    if let Some(row) = self.running.as_ref().and_then(|r| r.rows.as_ref()).and_then(|rows| rows.get(picture)).copied() {
                        self.batch_made(row, made.png.clone());
                    } else {
                        self.history.add(made);
                        self.fixing = None;
                        self.selected = 0;
                    }
                }
                Event::Done(error) => {
                    let batch = self.running.take().is_some_and(|r| r.rows.is_some());
                    if error.is_some() {
                        if batch {
                            self.batch.error = error;
                        } else {
                            self.error = error;
                        }
                    }
                }
            }
        }
    }

    // ---- a picture's buttons -----------------------------------------------------------------

    pub fn current(&self) -> Option<&Picture> {
        self.history.items.get(self.selected)
    }

    pub fn reuse(&mut self) {
        let Some(p) = self.current().cloned() else { return };
        // The style's words are added again when making.
        let added = format!(", {}", self.config.create_style);
        self.config.prompt = p.prompt.strip_suffix(&added).unwrap_or(&p.prompt).to_string();
        // The safe-for-work words are added again when making.
        self.config.negative = p.negative.trim_end_matches(safety::SAFE_NEGATIVE).trim_end_matches([',', ' ']).to_string();
        for shape in 0..SHAPES.len() {
            if let Some(size) = (0..SIZES.len()).find(|&size| pixels(shape, size) == (p.width, p.height)) {
                (self.config.shape, self.config.size) = (shape, size);
            }
        }
        if let Some(i) = self.image_settings().steps.iter().position(|q| *q == p.steps) {
            self.config.quality = i;
        }
        self.config.guidance = p.guidance;
        self.seed = p.seed.to_string();
        self.save_config();
    }

    pub fn copy_current(&mut self) {
        let Some(image) = self.current().and_then(|p| load(&p.png, false)) else { return };
        self.ctx.copy_image(image);
        self.toast("Picture copied");
    }

    /// Drops the shown picture from the app. A saved copy is left alone.
    pub fn discard_current(&mut self) {
        self.history.remove(self.selected);
        self.selected = self.selected.min(self.history.items.len().saturating_sub(1));
    }

    // ---- the model ---------------------------------------------------------------------------

    pub fn accept(&mut self) {
        self.config.accepted_license = true;
        self.save_config();
    }

    pub fn find_model(&self) -> Option<PathBuf> {
        model::find(&self.paths.data, &self.config.model_path, &self.config.image_model)
    }

    /// How the image model in use likes to be run; a file of your own gets the default's.
    pub fn image_settings(&self) -> &'static model::Image {
        let pack = if self.config.model_path.is_empty() { model::current(&self.paths.data, &self.config.image_model) } else { None };
        pack.unwrap_or(&model::PACKS[0]).image.as_ref().expect("an image model")
    }

    /// Whether a picture can set the face or style: needs the add-on and a downloaded model.
    pub fn can_match(&self) -> bool {
        self.config.model_path.is_empty() && model::pack(model::MATCHING).is_some_and(|p| p.installed(&self.paths.data))
    }

    pub fn use_model(&mut self, id: &str) {
        self.config.image_model = id.into();
        self.config.model_path.clear();
        self.save_config();
        self.model = self.find_model();
    }

    pub fn remove_pack(&mut self, pack: &model::Pack) {
        if self.running.is_some() {
            return;
        }
        let _ = self.worker.send(Command::Unload);
        if let Err(e) = pack.remove(&self.paths.data) {
            self.error = Some(format!("Couldn't delete it: {e}"));
        }
        self.model = self.find_model();
    }

    /// What downloading these packs takes, with the engine if it isn't here yet.
    pub fn download_size(&self, ids: &[&str]) -> u64 {
        let packs: u64 = ids.iter().filter_map(|id| model::pack(id)).map(model::Pack::size).sum();
        packs + if self.engine { 0 } else { images_core::engine::DOWNLOAD.map_or(0, |d| d.size) }
    }

    pub fn start_download(&mut self, ids: Vec<&'static str>) {
        if self.download.is_some() || ids.is_empty() && self.engine {
            return;
        }
        self.accept();
        self.error = None;
        let total = self.download_size(&ids);
        let progress = Arc::new(Progress::default());
        let (tx, result) = channel();
        let (data, p, ctx) = (self.paths.data.clone(), progress.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(model::download(&data, &ids, &p));
            ctx.request_repaint();
        });
        self.download = Some(Download { progress, total, result });
    }

    fn poll_download(&mut self) {
        let Some(d) = &self.download else { return };
        let Ok(result) = d.result.try_recv() else { return };
        self.download = None;
        self.model = self.find_model();
        self.engine = images_core::engine::find(&self.paths.data).is_some();
        match result {
            Ok(()) => self.toast("Downloaded"),
            Err(e) => self.error = Some(e),
        }
    }

    pub fn pick_model(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter("Model file", &["safetensors", "gguf"]).pick_file() else { return };
        self.accept();
        self.config.model_path = path.to_string_lossy().into();
        self.save_config();
        self.model = Some(path);
        self.error = None;
    }

    pub fn on_exit(&mut self) {
        self.cancel();
        if let Some(d) = &self.download {
            d.progress.stop.store(true, Ordering::Relaxed);
        }
        self.save_config();
        // The engine is stopped by its thread ending with the program; ask politely too.
        let _ = self.worker.send(Command::Unload);
        std::thread::sleep(Duration::from_millis(150));
        self.history.items.clear();
        images_core::store::tidy(&self.paths.data);
    }
}

fn load(png: &[u8], thumb: bool) -> Option<ColorImage> {
    let mut image = image::load_from_memory(png).ok()?;
    if thumb {
        image = image.thumbnail(160, 160);
    }
    let rgba = image.to_rgba8();
    Some(ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], &rgba))
}

/// The picture to start from, turned upright and cropped to the size being made.
fn reference_png(path: &std::path::Path, width: u32, height: u32) -> Result<Arc<str>, String> {
    use base64::Engine as _;
    use image::ImageDecoder as _;
    let err = |e: image::ImageError| e.to_string();
    let mut decoder = image::ImageReader::open(path).and_then(|r| r.with_guessed_format()).map_err(|e| e.to_string())?.into_decoder().map_err(err)?;
    let turn = decoder.orientation().map_err(err)?;
    let mut picture = image::DynamicImage::from_decoder(decoder).map_err(err)?;
    picture.apply_orientation(turn);
    let picture = picture.resize_to_fill(width, height, image::imageops::FilterType::Lanczos3).to_rgb8();
    let mut png = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut png, image::ImageFormat::Png).map_err(err)?;
    Ok(base64::engine::general_purpose::STANDARD.encode(png.into_inner()).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_suit_the_models() {
        let mut seen = HashSet::new();
        for shape in 0..SHAPES.len() {
            for size in 0..SIZES.len() {
                let (w, h) = pixels(shape, size);
                assert!(w % 64 == 0 && h % 64 == 0, "{w}x{h}");
                assert!(seen.insert((w, h)), "{w}x{h} twice");
            }
        }
        assert_eq!(pixels(3, 1), (2048, 1152));
        assert_eq!(enlarge(3, 0), None);
    }
}
