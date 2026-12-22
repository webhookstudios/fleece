//! The thread that owns the image engine, so the window never waits on it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};

use images_core::engine::{Engine, Outcome, Request, Step};
use images_core::store::{Picture, without_notes};

pub struct Job {
    pub model: PathBuf,
    /// Always use less graphics memory, rather than only when the card is crowded.
    pub lean: bool,
    pub requests: Vec<Request>,
    pub cancel: Arc<AtomicBool>,
    /// A batch carries on past a picture that fails.
    pub batch: bool,
    /// A local writing model to unload first, to make room.
    pub unload_ai: Option<String>,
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
        let send = |e: Event| {
            let _ = events.send(e);
            ctx.request_repaint();
        };
        while let Ok(command) = commands.recv() {
            match command {
                Command::Unload => engine = None,
                Command::Make(job) => {
                    let result = make(&mut engine, &data, &job, &send);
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
    if engine.as_mut().is_some_and(|e| !e.alive() || e.model != job.model || e.adapter != job.adapter() || job.lean && !e.lean) {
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

fn make(engine: &mut Option<Engine>, data: &Path, job: &Job, send: &impl Fn(Event)) -> Result<(), String> {
    if let Some(model) = &job.unload_ai {
        images_core::ai::unload_local(model);
    }
    let mut failures = 0;
    // A new job tries the faster way again: whatever filled the card may be gone.
    if !job.lean && engine.as_ref().is_some_and(|e| e.lean) {
        *engine = None;
    }
    let mut lean = job.lean;
    for (picture, req) in job.requests.iter().enumerate() {
        if job.cancel.load(Ordering::Relaxed) {
            break;
        }
        let mut result = start(engine, data, job, lean, send)?.generate(req, &job.cancel, |step| send(Event::Step { picture, step }));
        if matches!(result, Ok(Outcome::Crowded)) {
            *engine = None;
            lean = true;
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
        let made = Picture {
            id: images_core::random_u64(),
            png: Arc::new(without_notes(&png)),
            saved: None,
            prompt: req.prompt.clone(),
            negative: req.negative.clone(),
            width: req.width,
            height: req.height,
            steps: req.steps,
            guidance: req.guidance,
            seed: req.seed,
        };
        send(Event::Made { picture, made });
    }
    Ok(())
}
