//! The image engine: stable-diffusion.cpp's server, shipped with Fleece. It runs on this
//! computer only, keeps the model loaded between pictures, and takes a fresh key each start.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde_json::{Value, json};

const SERVER: &str = if cfg!(windows) { "sd-server.exe" } else { "sd-server" };

/// The folder holding the engine: `FLEECE_ENGINE_DIR`, beside the program, where the
/// installers put it, or in the data folder.
pub fn find(data: &Path) -> Option<PathBuf> {
    let mut places: Vec<PathBuf> = std::env::var_os("FLEECE_ENGINE_DIR").map(PathBuf::from).into_iter().collect();
    if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) {
        places.push(dir.join("engine"));
        places.push(dir.join("../lib/fleece/engine"));
        places.push(dir.join("../Resources/engine"));
    }
    places.push(data.join("engine"));
    places.into_iter().find(|d| d.join(SERVER).is_file())
}

/// The engine build for this computer, from its authors' releases, checked before use.
#[derive(Clone, Copy)]
pub struct Archive {
    file: &'static str,
    pub size: u64,
    sha256: &'static str,
}

const RELEASE: &str = "https://github.com/leejet/stable-diffusion.cpp/releases/download/master-1288-addada6";

pub const DOWNLOAD: Option<Archive> = if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    Some(Archive { file: "sd-master-addada6-bin-Linux-Ubuntu-24.04-x86_64-vulkan.zip", size: 48_734_206, sha256: "c2eec01e4a797e1c1d07d6cf14f020d012c68f7ecfa1211835f2eb4050bae503" })
} else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
    Some(Archive { file: "sd-master-addada6-bin-win-vulkan-x64.zip", size: 32_826_391, sha256: "0dcd9653125f842912ee925caa1b2f483f1494934fcc5aff9709dcedc55032a0" })
} else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    Some(Archive { file: "sd-master-addada6-bin-Darwin-macOS-26.7.3-arm64.zip", size: 48_825_507, sha256: "5c29133fd825abe38eb6056925bf39303934089e600e82925a3e6732915a03cf" })
} else {
    None
};

impl Archive {
    pub(crate) fn part(&self) -> (String, u64, &'static str) {
        (format!("{RELEASE}/{}", self.file), self.size, self.sha256)
    }
}

/// Unpacks a downloaded engine into the data folder, all of it or nothing.
pub(crate) fn unpack(zip: &Path, data: &Path) -> Result<(), String> {
    let err = |e: String| format!("Couldn't unpack the image engine: {e}");
    let fresh = data.join("engine.new");
    let _ = std::fs::remove_dir_all(&fresh);
    let file = std::fs::File::open(zip).map_err(|e| err(e.to_string()))?;
    zip::ZipArchive::new(file).and_then(|mut z| z.extract(&fresh)).map_err(|e| err(e.to_string()))?;
    let done = data.join("engine");
    let _ = std::fs::remove_dir_all(&done);
    std::fs::rename(&fresh, &done).map_err(|e| err(e.to_string()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(done.join(SERVER), std::fs::Permissions::from_mode(0o755));
    }
    Ok(())
}

pub struct Request {
    pub prompt: String,
    pub negative: String,
    pub width: u32,
    pub height: u32,
    /// Redraw the finished picture at this larger size, adding detail. The models only compose
    /// well near their own size; asked for more at once, they repeat things.
    pub enlarge: Option<(u32, u32)>,
    pub steps: u32,
    pub guidance: f32,
    pub seed: u64,
    /// A picture to start from (a base64 PNG of the same size) and how much to change it, 0 to 1.
    pub start_from: Option<(Arc<str>, f32)>,
    /// With `start_from`: only draw where this base64 PNG is white.
    pub only: Option<Arc<str>>,
    pub sampler: &'static str,
    pub scheduler: &'static str,
    /// A picture that sets the face or the style.
    pub matching: Option<Matching>,
    /// How many times small faces are drawn again once the picture is made.
    pub mend_faces: u8,
}

#[derive(Clone)]
pub struct Matching {
    /// A base64 PNG.
    pub picture: Arc<str>,
    pub strength: f32,
    /// `model::FACE_ADAPTER` or `model::STYLE_ADAPTER`.
    pub adapter: &'static str,
}

impl Request {
    /// The size of the picture that comes back.
    pub fn size(&self) -> (u32, u32) {
        self.enlarge.unwrap_or((self.width, self.height))
    }

    /// The engine only matches faces and styles from a script of its own language. Numbers and
    /// our own file names go into the script; the words and the picture are passed alongside,
    /// so nothing typed is ever read as code. The picture comes back without being written.
    fn script(&self, model: &Path, m: &Matching) -> Value {
        let model = model.file_name().unwrap_or_default().to_string_lossy();
        let Self { width, height, steps, guidance, sampler, scheduler, .. } = self;
        let (adapter, strength, seed) = (m.adapter, m.strength, self.seed % i64::MAX as u64);
        // A second pass over the enlarged picture, from part-way through a short set of steps.
        let second = self.enlarge.map_or(String::new(), |(w, h)| {
            let again = (steps / 3).clamp(4, 12);
            let (keep, twice) = (again + 1, again * 2);
            format!(
                r#"    drawn = vae_decode(vae, unet_to_vae_latents(vae, latent), tiling = tiling())
    enlarged = tensor::clamp(tensor::interpolate(image::to_f32(drawn), size = [{w}, {h}], mode = "bicubic"), 0, 1)
    large_base = vae_to_unet_latents(vae, vae_encode(vae, enlarged, rng = rng, posterior = "mode", tiling = tiling()))
    late = make_sigmas(guided, latent = large_base, scheduler = "{scheduler}", steps = {twice})[-{keep}:]
    restart = add_noise(guided, large_base, tensor::randn_like(large_base, rng = rng), sigma = late[0])
    large = sample(restart, late, predict = guided, method = "{sampler}", rng = rng)
"#
            )
        });
        // The script language doesn't let a name be used twice.
        let finished = if self.enlarge.is_some() { "large" } else { "latent" };
        let source = format!(
            r#"fn main(reference, prompt, negative) {{
    unet = load_unet("models/checkpoints/{model}")
    text = load_text_encoder("models/checkpoints/{model}")
    vae = load_vae("models/checkpoints/{model}", conv_scale = 0.03125)
    vision = load_vision_encoder("models/clip_vision/clip_vision_h.safetensors")
    adapter = ip_adapter::load("models/{adapter}", family = "sdxl")
    embedding = encode_vision(vision, image::decode(reference), pooled = false)
    for_prompt = ip_adapter::project(adapter, embedding)
    for_negative = ip_adapter::project(adapter, tensor::zeros_like(embedding))
    positive = ip_adapter::apply(encode_prompt(text, prompt, width = {width}, height = {height}), adapter, for_prompt, strength = {strength})
    opposed = ip_adapter::apply(encode_prompt(text, negative, width = {width}, height = {height}), adapter, for_negative, strength = {strength})
    guided = cfg(predictor(unet, positive, prediction = "eps"), predictor(unet, opposed, prediction = "eps"), scale = {guidance})
    base = tensor::zeros(latent_shape(vae, width = {width}, height = {height}))
    sigmas = make_sigmas(guided, latent = base, scheduler = "{scheduler}", steps = {steps})
    rng = make_rng("cuda", seed = {seed})
    start = add_noise(guided, base, tensor::randn_like(base, rng = rng), sigma = sigmas[0])
    latent = sample(start, sigmas, predict = guided, method = "{sampler}", rng = rng)
{second}    picture = vae_decode(vae, unet_to_vae_latents(vae, {finished}), tiling = tiling())
    return {{picture = image::encode(picture, format = "png")}}
}}
"#
        );
        let text = |v: &str| json!({"type": "string", "value": v});
        json!({"source": source, "inputs": {
            "reference": {"type": "bytes", "value": &*m.picture},
            "prompt": text(&self.prompt),
            "negative": text(&self.negative),
        }})
    }

    fn body(&self) -> Value {
        let mut body = json!({
            "prompt": self.prompt,
            "negative_prompt": self.negative,
            "width": self.width,
            "height": self.height,
            "seed": self.seed,
            "batch_count": 1,
            "output_format": "png",
            "sample_params": {
                "scheduler": self.scheduler,
                "sample_method": self.sampler,
                "sample_steps": self.steps,
                "guidance": { "txt_cfg": self.guidance }
            },
            "vae_tiling_params": { "enabled": true }
        });
        if let Some((w, h)) = self.enlarge {
            body["hires"] = json!({
                "enabled": true,
                "upscaler": "Lanczos",
                "target_width": w,
                "target_height": h,
                // All of these are run, however low the strength is.
                "steps": (self.steps / 3).clamp(4, 12),
                "denoising_strength": 0.35
            });
        }
        if let Some((picture, strength)) = &self.start_from {
            body["init_image"] = json!(&**picture);
            body["strength"] = json!(strength);
            if let Some(only) = &self.only {
                body["mask_image"] = json!(&**only);
            }
        }
        body
    }
}

/// What the engine is doing right now.
#[derive(Clone, Debug, Default)]
pub struct Step {
    pub stage: String,
    pub done: u64,
    pub total: u64,
}

/// How a picture ended.
pub enum Outcome {
    Made(Vec<u8>),
    Cancelled,
    /// The card is too full to go at a normal speed; start again saving memory.
    Crowded,
}

/// What is kept of the engine's messages.
#[derive(Default)]
struct Log {
    errors: VecDeque<String>,
    crowded: bool,
}

/// Reads the engine's messages as they come, keeping only what is needed.
fn listen(from: impl Read + Send + 'static, log: Arc<Mutex<Log>>) {
    std::thread::spawn(move || {
        let mut from = BufReader::new(from);
        let mut line = Vec::new();
        while from.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            let text = String::from_utf8_lossy(&line);
            let mut log = log.lock().unwrap_or_else(|e| e.into_inner());
            log.crowded |= text.contains("device memory precheck");
            if text.contains("ERROR") {
                log.errors.push_back(text.trim().to_string());
                if log.errors.len() > 3 {
                    log.errors.pop_front();
                }
            }
            line.clear();
        }
    });
}

pub struct Engine {
    child: Child,
    url: String,
    key: String,
    /// The engine's recent messages. They can quote what was asked for, so they are held here
    /// and never written to disk.
    log: Arc<Mutex<Log>>,
    pub model: PathBuf,
    pub lean: bool,
    /// The face or style add-on this engine was last used with.
    pub adapter: Option<&'static str>,
    key_file: PathBuf,
    agent: ureq::Agent,
}

impl Engine {
    /// Starts the server and waits until it answers. Call from a thread that lives as long as
    /// the engine: on Linux the server is stopped when that thread ends, even after a crash.
    pub fn start(folder: &Path, data: &Path, model: &Path, lean: bool, stop: &AtomicBool) -> Result<Self, String> {
        let port = TcpListener::bind(("127.0.0.1", 0))
            .and_then(|l| l.local_addr())
            .map_err(|e| format!("No free port for the image engine: {e}"))?
            .port();
        let key = format!("{:016x}{:016x}", crate::random_u64(), crate::random_u64());
        std::fs::create_dir_all(data).map_err(|e| e.to_string())?;
        let key_file = data.join("engine.key");
        write_private(&key_file, &key).map_err(|e| format!("Couldn't write the engine's key: {e}"))?;
        let models = crate::model::folder(data);
        let mut cmd = Command::new(folder.join(SERVER));
        cmd.arg("-m").arg(model)
            .args(["--listen-ip", "127.0.0.1", "--listen-port", &port.to_string()])
            .arg("--api-key-file").arg(&key_file)
            .arg("--model-dir").arg(&models)
            .arg("--output-dir").arg(data.join("engine-out"))
            .current_dir(data)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // For cards where the model barely fits. Without these a 12 GB card spills into the
        // computer's memory and runs many times slower.
        if lean {
            cmd.args(["--attn-type", "flash", "--conv-direct", "on", "--backend", "te=cpu", "--batched-cfg", "off"]);
        }
        #[cfg(target_os = "linux")]
        {
            cmd.env("LD_LIBRARY_PATH", folder);
            use std::os::unix::process::CommandExt;
            // SAFETY: prctl is async-signal-safe and touches only the new process.
            unsafe {
                cmd.pre_exec(|| {
                    libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                    Ok(())
                });
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // no console window
        }
        let mut child = cmd.spawn().map_err(|e| format!("Couldn't start the image engine: {e}"))?;
        let log = Arc::new(Mutex::new(Log::default()));
        if let Some(out) = child.stdout.take() {
            listen(out, log.clone());
        }
        if let Some(err) = child.stderr.take() {
            listen(err, log.clone());
        }
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .proxy(None)
            .timeout_global(Some(Duration::from_secs(60)))
            .build()
            .into();
        let mut engine = Self { child, url: format!("http://127.0.0.1:{port}"), key, log, model: model.to_path_buf(), lean, adapter: None, key_file, agent };
        let began = Instant::now();
        loop {
            if stop.load(Ordering::Relaxed) {
                return Err("Stopped.".into());
            }
            if !engine.alive() {
                return Err(format!("The image engine stopped while starting.\n{}", engine.last_error()));
            }
            if engine.get("/sdcpp/v1/capabilities").is_ok() {
                return Ok(engine);
            }
            if began.elapsed() > Duration::from_secs(180) {
                return Err("The image engine took too long to start.".into());
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// The engine's last few error lines.
    pub fn last_error(&self) -> String {
        let log = self.log.lock().unwrap_or_else(|e| e.into_inner());
        log.errors.iter().cloned().collect::<Vec<_>>().join("\n")
    }

    fn get(&self, path: &str) -> Result<Value, String> {
        let mut res = self.agent.get(format!("{}{path}", self.url)).header("X-Api-Key", &self.key).call().map_err(|e| e.to_string())?;
        res.body_mut().with_config().limit(1 << 28).read_json().map_err(|e| e.to_string())
    }

    fn post(&self, path: &str, body: Value) -> Result<Value, String> {
        let mut res = self.agent.post(format!("{}{path}", self.url)).header("X-Api-Key", &self.key).send_json(body).map_err(|e| e.to_string())?;
        res.body_mut().read_json().map_err(|e| e.to_string())
    }

    /// Whether the engine has warned that the work doesn't fit on the graphics card.
    fn crowded(&self) -> bool {
        self.log.lock().unwrap_or_else(|e| e.into_inner()).crowded
    }

    /// Makes one picture.
    pub fn generate(&mut self, req: &Request, cancel: &AtomicBool, step: impl FnMut(Step)) -> Result<Outcome, String> {
        let (path, body) = match &req.matching {
            Some(m) => ("/sdcpp/v1/dgl/jobs", req.script(&self.model, m)),
            None => ("/sdcpp/v1/img_gen", req.body()),
        };
        self.run(path, body, cancel, step)
    }

    /// Makes a base64 PNG four times as wide and high, with a model from the models folder.
    pub fn upscale(&mut self, with: &str, picture: &str, cancel: &AtomicBool) -> Result<Outcome, String> {
        let source = format!(
            r#"fn main(reference) {{
    large = upscale(load_upscaler("models/{with}"), image::decode(reference))
    return {{picture = image::encode(large, format = "png")}}
}}
"#
        );
        let body = json!({"source": source, "inputs": {"reference": {"type": "bytes", "value": picture}}});
        self.run("/sdcpp/v1/dgl/jobs", body, cancel, |_| {})
    }

    /// Hands the engine a job and waits for its picture.
    fn run(&mut self, path: &str, body: Value, cancel: &AtomicBool, mut step: impl FnMut(Step)) -> Result<Outcome, String> {
        let job = self.post(path, body).map_err(|e| format!("The image engine refused the request: {e}"))?;
        let id = job["id"].as_str().ok_or("The image engine sent no job.")?.to_string();
        let mut asked_to_stop = false;
        loop {
            std::thread::sleep(Duration::from_millis(250));
            if cancel.load(Ordering::Relaxed) && !asked_to_stop {
                let _ = self.post(&format!("/sdcpp/v1/jobs/{id}/cancel"), json!({}));
                asked_to_stop = true;
            }
            if !self.alive() {
                return Err(format!("The image engine stopped.\n{}", self.last_error()));
            }
            // While the model loads the server can be slow to answer; only a dead one is fatal.
            let Ok(job) = self.get(&format!("/sdcpp/v1/jobs/{id}")) else { continue };
            let p = &job["progress"];
            if !self.lean && p["stage"] == "sampling" && self.crowded() {
                return Ok(Outcome::Crowded);
            }
            step(Step { stage: p["stage"].as_str().unwrap_or("").into(), done: p["completed"].as_u64().unwrap_or(0), total: p["total"].as_u64().unwrap_or(0) });
            match job["status"].as_str() {
                Some("completed") => {
                    // Scripts answer with "media", ordinary requests with "images".
                    let list = if path.contains("/dgl/") { "media" } else { "images" };
                    let b64 = job["result"][list][0]["b64_json"].as_str().ok_or("The image engine sent no picture.")?;
                    let png = base64::engine::general_purpose::STANDARD.decode(b64).map_err(|e| e.to_string())?;
                    return Ok(Outcome::Made(png));
                }
                Some("cancelled") => return Ok(Outcome::Cancelled),
                Some("failed") => {
                    let why = job["error"]["message"].as_str().unwrap_or("unknown reason");
                    return Err(format!("The picture couldn't be made: {why}\n{}", self.last_error()));
                }
                _ => {}
            }
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.key_file);
    }
}

fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let _ = std::fs::remove_file(path);
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(path)?.write_all(text.as_bytes())
}

#[cfg(all(test, unix))]
mod tests {
    /// Point FLEECE_TEST_ZIP at an engine archive to check it unpacks and runs.
    #[test]
    fn unpacks_an_engine() {
        let Some(zip) = std::env::var_os("FLEECE_TEST_ZIP") else { return };
        let data = std::env::temp_dir().join(format!("fleece-unpack-{}", std::process::id()));
        std::fs::create_dir_all(&data).unwrap();
        super::unpack(std::path::Path::new(&zip), &data).unwrap();
        let folder = super::find(&data).expect("engine found");
        let out = std::process::Command::new(folder.join(super::SERVER)).arg("--help").env("LD_LIBRARY_PATH", &folder).output().unwrap();
        let _ = std::fs::remove_dir_all(&data);
        assert!(String::from_utf8_lossy(&out.stdout).contains("--listen-port"));
    }
}
