//! The models on offer, their licenses, and downloading them from their authors on Hugging
//! Face. Fleece never ships or re-hosts them.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use sha2::{Digest, Sha256};

pub const LICENSE_NAME: &str = "CreativeML Open RAIL++-M";
pub const LICENSE_URL: &str = "https://huggingface.co/stabilityai/stable-diffusion-xl-base-1.0/blob/main/LICENSE.md";
/// The same text as a plain file; a copy is saved beside the model.
const LICENSE_RAW: &str = "https://huggingface.co/stabilityai/stable-diffusion-xl-base-1.0/resolve/main/LICENSE.md";

/// The license's use restrictions (its Attachment A), in plain words. Accepting them is part
/// of Fleece's terms, as the license requires.
pub const USE_RULES: &[&str] = &[
    "Break any law or regulation.",
    "Exploit or harm minors in any way.",
    "Make or spread false content meant to harm others.",
    "Make or spread personal information that can harm someone.",
    "Defame, disparage or harass anyone.",
    "Make automated decisions that affect someone's legal rights or create binding obligations.",
    "Discriminate against or harm people for their social behaviour or personal characteristics.",
    "Exploit the weaknesses of a group (age, social, physical or mental traits) to cause harm.",
    "Discriminate on legally protected characteristics.",
    "Give medical advice or interpret medical results.",
    "Inform law enforcement, justice, immigration or asylum decisions, such as predicting crime.",
];

/// A file of a pack: where it goes under the models folder, and what it must be.
pub struct Part {
    pub path: &'static str,
    pub size: u64,
    sha256: &'static str,
    /// A fixed revision, so the file always matches the size and checksum.
    url: &'static str,
}

/// How an image model likes to be run.
pub struct Image {
    /// Quick, standard, fine.
    pub steps: [u32; 3],
    /// Set for fast models, which only work near one value.
    pub guidance: Option<f32>,
    pub sampler: &'static str,
    pub scheduler: &'static str,
}

/// Something that can be downloaded: an image model, or an add-on.
pub struct Pack {
    pub id: &'static str,
    pub name: &'static str,
    /// Why you would want it.
    pub why: &'static str,
    pub page: &'static str,
    pub license: &'static str,
    /// Part of the quick start.
    pub recommended: bool,
    pub parts: &'static [Part],
    /// None for an add-on.
    pub image: Option<Image>,
}

impl Pack {
    pub fn size(&self) -> u64 {
        self.parts.iter().map(|p| p.size).sum()
    }

    pub fn installed(&self, data: &Path) -> bool {
        self.parts.iter().all(|p| std::fs::metadata(folder(data).join(p.path)).is_ok_and(|m| m.len() == p.size))
    }

    /// Deletes its files, to give the disk space back.
    pub fn remove(&self, data: &Path) -> std::io::Result<()> {
        for p in self.parts {
            match std::fs::remove_file(folder(data).join(p.path)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        Ok(())
    }
}

/// The add-on that lets a picture set the face or the style.
pub const MATCHING: &str = "matching";
pub const CLIP_VISION: &str = "clip_vision/clip_vision_h.safetensors";
pub const STYLE_ADAPTER: &str = "ipadapter/ip-adapter-plus_sdxl_vit-h.safetensors";
pub const FACE_ADAPTER: &str = "ipadapter/ip-adapter-plus-face_sdxl_vit-h.safetensors";

/// The add-on that makes finished pictures larger.
pub const SHARPER: &str = "sharper";
pub const ENLARGER: &str = "upscale_models/RealESRGAN_x4plus.pth";

/// The add-on that takes things out of pictures.
pub const REMOVER: &str = "remover";
pub const REMOVER_FILE: &str = "remove/lama_fp32.onnx";

/// Everything on offer; the first is the default image model.
pub const PACKS: &[Pack] = &[
    Pack {
        id: "realvis",
        name: "RealVisXL V5.0",
        why: "The best all-round photos.",
        page: "https://huggingface.co/SG161222/RealVisXL_V5.0",
        license: LICENSE_NAME,
        recommended: true,
        parts: &[Part { path: "checkpoints/RealVisXL_V5.0_fp16.safetensors", size: 6938065488, sha256: "6a35a7855770ae9820a3c931d4964c3817b6d9e3c6f9c4dabb5b3a94e5643b80", url: "https://huggingface.co/SG161222/RealVisXL_V5.0/resolve/ac93e0dda1f6d448cae19bbfab8c5e720a5e48bc/RealVisXL_V5.0_fp16.safetensors" }],
        image: Some(Image { steps: [20, 30, 40], guidance: None, sampler: "dpm++2m", scheduler: "karras" }),
    },
    Pack {
        id: MATCHING,
        name: "Face and style matching",
        why: "Use a picture of your own to keep a face in a new scene, or to paint something new in its style.",
        page: "https://huggingface.co/h94/IP-Adapter",
        license: "Apache 2.0",
        recommended: true,
        parts: &[
            Part { path: "clip_vision/clip_vision_h.safetensors", size: 2528373448, sha256: "6ca9667da1ca9e0b0f75e46bb030f7e011f44f86cbfb8d5a36590fcd7507b030", url: "https://huggingface.co/h94/IP-Adapter/resolve/018e402774aeeddd60609b4ecdb7e298259dc729/models/image_encoder/model.safetensors" },
            Part { path: "ipadapter/ip-adapter-plus_sdxl_vit-h.safetensors", size: 847517512, sha256: "3f5062b8400c94b7159665b21ba5c62acdcd7682262743d7f2aefedef00e6581", url: "https://huggingface.co/h94/IP-Adapter/resolve/018e402774aeeddd60609b4ecdb7e298259dc729/sdxl_models/ip-adapter-plus_sdxl_vit-h.safetensors" },
            Part { path: "ipadapter/ip-adapter-plus-face_sdxl_vit-h.safetensors", size: 847517512, sha256: "677ad8860204f7d0bfba12d29e6c31ded9beefdf3e4bbd102518357d31a292c1", url: "https://huggingface.co/h94/IP-Adapter/resolve/018e402774aeeddd60609b4ecdb7e298259dc729/sdxl_models/ip-adapter-plus-face_sdxl_vit-h.safetensors" },
        ],
        image: None,
    },
    Pack {
        id: SHARPER,
        name: "Real-ESRGAN x4plus",
        why: "Makes a finished picture, or one of yours, two or four times larger and sharper.",
        page: "https://github.com/xinntao/Real-ESRGAN",
        license: "BSD 3-Clause",
        recommended: false,
        parts: &[Part { path: ENLARGER, size: 67040989, sha256: "4fa0d38905f75ac06eb49a7951b426670021be3018265fd191d2125df9d682f1", url: "https://github.com/xinntao/Real-ESRGAN/releases/download/v0.1.0/RealESRGAN_x4plus.pth" }],
        image: None,
    },
    Pack {
        id: REMOVER,
        name: "LaMa",
        why: "Takes things out of a picture and fills in what was behind them.",
        page: "https://huggingface.co/Carve/LaMa-ONNX",
        license: "Apache 2.0",
        recommended: false,
        parts: &[Part { path: REMOVER_FILE, size: 208044816, sha256: "1faef5301d78db7dda502fe59966957ec4b79dd64e16f03ed96913c7a4eb68d6", url: "https://huggingface.co/Carve/LaMa-ONNX/resolve/c3c0c9e468934d62e79c329e35d82dd09ff8c444/lama_fp32.onnx" }],
        image: None,
    },
    Pack {
        id: "lightning",
        name: "RealVisXL Lightning",
        why: "Faster photos: several times quicker, with a little less detail.",
        page: "https://huggingface.co/SG161222/RealVisXL_V5.0_Lightning",
        license: LICENSE_NAME,
        recommended: false,
        parts: &[Part { path: "checkpoints/RealVisXL_V5.0_Lightning_fp16.safetensors", size: 6938065512, sha256: "fabcadd9330dcc4f9702063428d40b9d4d07168d8acefc819b8d1d9db466b3ec", url: "https://huggingface.co/SG161222/RealVisXL_V5.0_Lightning/resolve/f4454158cedaab9f0688c199561d6c92525f3a85/RealVisXL_V5.0_Lightning_fp16.safetensors" }],
        image: Some(Image { steps: [5, 6, 8], guidance: Some(1.8), sampler: "dpm++2m_sde", scheduler: "karras" }),
    },
    Pack {
        id: "animagine",
        name: "Animagine XL 4.0",
        why: "Anime and manga drawing.",
        page: "https://huggingface.co/cagliostrolab/animagine-xl-4.0",
        license: LICENSE_NAME,
        recommended: false,
        parts: &[Part { path: "checkpoints/animagine-xl-4.0-opt.safetensors", size: 6938350040, sha256: "6327eca98bfb6538dd7a4edce22484a1bbc57a8cff6b11d075d40da1afb847ac", url: "https://huggingface.co/cagliostrolab/animagine-xl-4.0/resolve/2b7c1b397761bf5bd3cc42e5b39ec99314a75a96/animagine-xl-4.0-opt.safetensors" }],
        image: Some(Image { steps: [22, 28, 36], guidance: None, sampler: "euler_a", scheduler: "discrete" }),
    },
    Pack {
        id: "dreamshaper",
        name: "DreamShaper XL Turbo",
        why: "Painterly and fantasy art, quickly.",
        page: "https://huggingface.co/Lykon/dreamshaper-xl-v2-turbo",
        license: LICENSE_NAME,
        recommended: false,
        parts: &[Part { path: "checkpoints/DreamShaperXL_Turbo_v2_1.safetensors", size: 6939220250, sha256: "4496b36d48bfd7cfe4e5dbce3485db567bcefa2bef7238d290dbd45612125083", url: "https://huggingface.co/Lykon/dreamshaper-xl-v2-turbo/resolve/f70ad5bce436c640d23fc02cd0a6ccc787280b6e/DreamShaperXL_Turbo_v2_1.safetensors" }],
        image: Some(Image { steps: [6, 8, 10], guidance: Some(2.0), sampler: "dpm++2m_sde", scheduler: "karras" }),
    },
    Pack {
        id: "sdxl",
        name: "SDXL Base",
        why: "The general-purpose original: photos and art, less polished.",
        page: "https://huggingface.co/stabilityai/stable-diffusion-xl-base-1.0",
        license: LICENSE_NAME,
        recommended: false,
        parts: &[Part { path: "checkpoints/sd_xl_base_1.0.safetensors", size: 6938078334, sha256: "31e35c80fc4829d14f90153f4c74cd59c90b779f6afe05a74cd6120b893f7e5b", url: "https://huggingface.co/stabilityai/stable-diffusion-xl-base-1.0/resolve/462165984030d82259a11f4367a4eed129e94a7b/sd_xl_base_1.0.safetensors" }],
        image: Some(Image { steps: [25, 30, 40], guidance: None, sampler: "dpm++2m", scheduler: "karras" }),
    },
];

pub fn pack(id: &str) -> Option<&'static Pack> {
    PACKS.iter().find(|p| p.id == id)
}

pub fn folder(data: &Path) -> PathBuf {
    data.join("models")
}

/// The image model to use: the chosen one if it's here, otherwise any that is.
pub fn current(data: &Path, chosen: &str) -> Option<&'static Pack> {
    let have = |p: &&Pack| p.image.is_some() && p.installed(data);
    pack(chosen).filter(have).or_else(|| PACKS.iter().find(have))
}

/// The model file to use, if there is one: the user's own pick, or a downloaded one.
pub fn find(data: &Path, picked: &str, chosen: &str) -> Option<PathBuf> {
    if picked.is_empty() {
        current(data, chosen).map(|p| folder(data).join(p.parts[0].path))
    } else {
        Some(PathBuf::from(picked)).filter(|p| p.is_file())
    }
}

/// Shared with the window while a download runs.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub checking: AtomicBool,
    pub stop: AtomicBool,
}

/// Downloads packs one file after another, carrying on from parts already there, and checks
/// each arrived whole. `progress.done` counts across all of them.
pub fn download(data: &Path, ids: &[&str], progress: &Progress) -> Result<(), String> {
    let mut before = 0;
    if let Some(engine) = crate::engine::DOWNLOAD.filter(|_| crate::engine::find(data).is_none()) {
        let (url, size, sum) = engine.part();
        let zip = data.join("engine.zip");
        fetch(&zip, &url, size, sum, 0, progress)?;
        crate::engine::unpack(&zip, data)?;
        let _ = std::fs::remove_file(&zip);
        before = size;
    }
    for part in ids.iter().filter_map(|id| pack(id)).flat_map(|p| p.parts) {
        download_part(data, part, before, progress)?;
        before += part.size;
        progress.done.store(before, Ordering::Relaxed);
    }
    if ids.iter().filter_map(|id| pack(id)).any(|p| p.image.is_some()) {
        save_license(data);
    }
    Ok(())
}

fn download_part(data: &Path, what: &Part, before: u64, progress: &Progress) -> Result<(), String> {
    fetch(&folder(data).join(what.path), what.url, what.size, what.sha256, before, progress)
}

/// Downloads one file to `target`, resuming a part and checking it arrived whole.
pub fn fetch(target: &Path, url: &str, size: u64, expected: &str, before: u64, progress: &Progress) -> Result<(), String> {
    if std::fs::metadata(target).is_ok_and(|m| m.len() == size) {
        return Ok(());
    }
    let dir = target.parent().expect("model folder");
    std::fs::create_dir_all(dir).map_err(|e| format!("Couldn't make the models folder: {e}"))?;
    let part = target.with_extension("part");
    let mut have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if have > size {
        have = 0;
    }
    progress.done.store(before + have, Ordering::Relaxed);
    if have < size {
        let mut req = fleece_net::agent(None)?.get(url);
        if have > 0 {
            req = req.header("Range", format!("bytes={have}-"));
        }
        let mut res = req.call().map_err(|e| format!("Couldn't reach Hugging Face: {e}"))?;
        if res.status().as_u16() >= 400 {
            return Err(format!("The download site answered with an error ({}). Try again later.", res.status().as_u16()));
        }
        let resumed = res.status().as_u16() == 206;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(resumed)
            .truncate(!resumed)
            .open(&part)
            .map_err(|e| format!("Couldn't write the model: {e}"))?;
        if !resumed {
            have = 0;
        }
        let mut body = res.body_mut().as_reader();
        let mut buf = vec![0u8; 1 << 18];
        loop {
            if progress.stop.load(Ordering::Relaxed) {
                return Err("Stopped. It carries on from here next time.".into());
            }
            fleece_net::check()?;
            let n = body.read(&mut buf).map_err(|e| format!("The download broke off: {e}. Try again to carry on."))?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).map_err(|e| format!("Couldn't write the model (is the disk full?): {e}"))?;
            have += n as u64;
            progress.done.store(before + have, Ordering::Relaxed);
        }
        if have < size {
            return Err("The download ended early. Try again to carry on.".into());
        }
    }
    progress.checking.store(true, Ordering::Relaxed);
    let sum = sha256(&part, progress);
    progress.checking.store(false, Ordering::Relaxed);
    if sum? != expected {
        let _ = std::fs::remove_file(&part);
        return Err("A file didn't arrive intact, so it was removed. Try again.".into());
    }
    std::fs::rename(&part, target).map_err(|e| format!("Couldn't save the model: {e}"))
}

/// Keeps a copy of the license with the model. Not fatal if it can't be fetched.
pub fn save_license(data: &Path) {
    if let Ok(agent) = fleece_net::agent(None)
        && let Ok(mut res) = agent.get(LICENSE_RAW).call()
        && res.status().is_success()
        && let Ok(text) = res.body_mut().read_to_string() {
            let _ = crate::store::write_atomic(&data.join("models").join("LICENSE-openrail++.md"), text.as_bytes());
        }
}

fn sha256(path: &Path, progress: &Progress) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if progress.stop.load(Ordering::Relaxed) {
            return Err("Stopped while checking the file.".into());
        }
        let n = file.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}
