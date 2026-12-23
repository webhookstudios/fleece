//! The thread that owns the image engine, so the window never waits on it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use images_core::engine::{Engine, Outcome, Request, Step};
use images_core::{faces, touch};
use images_core::store::{Picture, without_notes};

pub struct Job {
    pub model: PathBuf,
    /// Always use less graphics memory, rather than only when the card is crowded.
    pub lean: bool,
    pub requests: Vec<Request>,
    /// Changing a finished picture, in place of making new ones.
    pub touch: Option<Touch>,
    pub cancel: Arc<AtomicBool>,
    /// A batch carries on past a picture that fails.
    pub batch: bool,
    /// A local writing model to unload first, to make room.
    pub unload_ai: Option<String>,
}

pub struct Touch {
    pub picture: Picture,
    pub what: What,
}

pub enum What {
    Fix { strokes: Vec<touch::Stroke>, req: Request, change: f32 },
    /// Take away what was painted over.
    Remove(Vec<touch::Stroke>),
    /// Make it this many times as wide and high.
    Enlarge(u32),
}

impl Job {
    fn adapter(&self) -> Option<&'static str> {
        self.requests.first().and_then(|r| r.matching.as_ref()).map(|m| m.adapter)
    }
}

pub enum Command {
    Make(Job),
    /// Stop the engine, giving back the graphics memory.
    Unload,
}

pub enum Event {
    Starting,
    Step { picture: usize, step: Step },
    Made { picture: usize, made: Picture },
    /// One picture of a batch couldn't be made; the rest carry on.
    Failed { picture: usize, why: String },
    /// The job is over: an error, or nothing when it finished or was cancelled.
    Done(Option<String>),
}

pub fn spawn(ctx: egui::Context, data: PathBuf) -> (Sender<Command>, Receiver<Event>) {
    let (tx, commands) = channel::<Command>();
    let (events, rx) = channel::<Event>();
    std::thread::spawn(move || {
        let mut engine: Option<Engine> = None;
        // The smallest enlarged picture, in pixels, that didn't fit the graphics card.
        let mut too_big = u64::MAX;
        let send = |e: Event| {
            let _ = events.send(e);
            ctx.request_repaint();
        };
        while let Ok(command) = commands.recv() {
            match command {
                Command::Unload => engine = None,
                Command::Make(job) => {
                    let result = make(&mut engine, &mut too_big, &data, &job, &send);
                    if result.is_err() {
                        engine = None; // start afresh next time
                    }
                    let error = result.err().filter(|_| !job.cancel.load(Ordering::Relaxed));
                    send(Event::Done(error));
                }
            }
        }
    });
    (tx, rx)
}

fn start<'a>(engine: &'a mut Option<Engine>, data: &Path, job: &Job, lean: bool, send: &impl Fn(Event)) -> Result<&'a mut Engine, String> {
    if engine.as_mut().is_some_and(|e| !e.alive() || e.model != job.model || e.adapter != job.adapter() || lean && !e.lean) {
        *engine = None;
    }
    if engine.is_none() {
        send(Event::Starting);
        let folder = images_core::engine::find(data).ok_or("The image engine is missing. Installing Fleece again puts it back.")?;
        let mut new = Engine::start(&folder, data, &job.model, lean, &job.cancel)?;
        new.adapter = job.adapter();
        *engine = Some(new);
    }
    Ok(engine.as_mut().expect("just started"))
}

/// Fixes a spot of a finished picture, or makes it larger. The old one stays as it was.
fn touch_up(engine: &mut Option<Engine>, data: &Path, job: &Job, t: &Touch, send: &impl Fn(Event)) -> Result<(), String> {
    let step = |step| send(Event::Step { picture: 0, step });
    let mut lean = job.lean;
    let png = loop {
        if let What::Remove(strokes) = &t.what {
            step(Step { stage: "removing".into(), done: 0, total: 0 });
            let png = touch::remove(data, &t.picture.png, strokes)?;
            if job.cancel.load(Ordering::Relaxed) {
                return Ok(());
            }
            break png;
        }
        let e = start(engine, data, job, lean, send)?;
        let result = match &t.what {
            What::Fix { strokes, req, change } => touch::fix(e, &t.picture.png, strokes, req, *change, &job.cancel, step),
            What::Remove(_) => unreachable!("done above"),
            What::Enlarge(times) => touch::enlarge(e, &t.picture.png, *times, &job.cancel, step),
        };
        match result? {
            Outcome::Made(png) => break png,
            Outcome::Crowded if !lean => {
                *engine = None;
                lean = true;
            }
            _ => return Ok(()),
        }
    };
    let mut made = Picture { id: images_core::random_u64(), png: Arc::new(without_notes(&png)), saved: None, ..t.picture.clone() };
    match &t.what {
        What::Enlarge(times) => (made.width, made.height) = (made.width * times, made.height * times),
        What::Fix { req, .. } => made.seed = req.seed,
        What::Remove(_) => made.seed = images_core::random_u64() % 1_000_000_000,
    }
    send(Event::Made { picture: 0, made });
    Ok(())
}

fn make(engine: &mut Option<Engine>, too_big: &mut u64, data: &Path, job: &Job, send: &impl Fn(Event)) -> Result<(), String> {
    if let Some(model) = &job.unload_ai {
        images_core::ai::unload_local(model);
    }
    if let Some(touch) = &job.touch {
        return touch_up(engine, data, job, touch, send);
    }
    let mut failures = 0;
    // A new job tries the faster way again: whatever filled the card may be gone. Large sizes
    // that didn't fit before won't now, and finding out again costs minutes.
    let enlarged = |r: &Request| r.enlarge.map(|(w, h)| w as u64 * h as u64);
    let mut lean = job.lean || job.requests.iter().filter_map(enlarged).any(|n| n >= *too_big);
    if !lean && engine.as_ref().is_some_and(|e| e.lean) {
        *engine = None;
    }
    for (picture, req) in job.requests.iter().enumerate() {
        if job.cancel.load(Ordering::Relaxed) {
            break;
        }
        let mut result = start(engine, data, job, lean, send)?.generate(req, &job.cancel, |step| send(Event::Step { picture, step }));
        if matches!(result, Ok(Outcome::Crowded)) {
            *engine = None;
            lean = true;
            *too_big = enlarged(req).unwrap_or(u64::MAX).min(*too_big);
            result = start(engine, data, job, lean, send)?.generate(req, &job.cancel, |step| send(Event::Step { picture, step }));
        }
        let png = match result {
            Ok(Outcome::Made(png)) => png,
            Ok(Outcome::Cancelled | Outcome::Crowded) => break,
            Err(why) => {
                *engine = None;
                failures += 1;
                // One bad picture shouldn't stop a long run, but a broken engine should.
                if !job.batch || failures == 3 {
                    return Err(why);
                }
                send(Event::Failed { picture, why });
                continue;
            }
        };
        failures = 0;
        // If this fails or is stopped, the picture is kept as it was made.
        let png = match engine.as_mut().filter(|_| req.mend_faces > 0) {
            Some(e) => faces::mend(e, &png, req, &job.cancel, |n, of, step| {
                let stage = if step.total > 0 { format!("face {} of {of}", n + 1) } else { "face".into() };
                send(Event::Step { picture, step: Step { stage, ..step } });
            })
            .unwrap_or(png),
            None => png,
        };
        let made = Picture {
            id: images_core::random_u64(),
            png: Arc::new(without_notes(&png)),
            saved: None,
            prompt: req.prompt.clone(),
            negative: req.negative.clone(),
            width: req.size().0,
            height: req.size().1,
            steps: req.steps,
            guidance: req.guidance,
            seed: req.seed,
            added: req.start_from.is_some() || req.matching.is_some(),
        };
        send(Event::Made { picture, made });
    }
    Ok(())
}
