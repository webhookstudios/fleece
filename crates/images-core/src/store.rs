//! Where Fleece keeps things: settings, and pictures the user chooses to save.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug)]
pub struct Paths {
    pub config: PathBuf,
    pub data: PathBuf,
    pub pictures: PathBuf,
}

impl Paths {
    /// Inside Fleece's own folders; `FLEECE_DATA_DIR` and `FLEECE_CONFIG_DIR` move them (for tests).
    pub fn get() -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| ".".into());
        let name = if cfg!(target_os = "linux") { "fleece" } else { "Fleece" };
        let pick = |var: &str, usual: Option<PathBuf>| {
            std::env::var_os(var).map(PathBuf::from).unwrap_or_else(|| usual.unwrap_or_else(|| home.clone()).join(name))
        };
        Self {
            config: pick("FLEECE_CONFIG_DIR", dirs::config_dir()).join("images"),
            // Models are many gigabytes: the local folder, never a roaming one.
            data: pick("FLEECE_DATA_DIR", dirs::data_local_dir()).join("images"),
            pictures: dirs::picture_dir().unwrap_or_else(|| home.join("Pictures")).join("Fleece"),
        }
    }
}

/// Writes through a second file, so a crash can't leave half a file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// A model file the user picked; empty means a downloaded one.
    pub model_path: String,
    /// Which downloaded image model to use (a pack id).
    pub image_model: String,
    /// The model's license and use rules were accepted.
    pub accepted_license: bool,
    pub safe_for_work: bool,
    pub always_save_memory: bool,
    /// Save all also writes a catalog.csv, which holds the descriptions.
    pub save_catalog: bool,
    /// How many times small faces are drawn again, larger, and put back: 0, 1 or 2.
    pub mend_faces: u8,
    pub shape: usize,
    /// Which of the shape's sizes: standard, large or extra large.
    pub size: usize,
    pub quality: usize,
    pub count: u32,
    pub guidance: f32,
    /// Typed words stay in memory only, never in the settings file.
    #[serde(skip)]
    pub prompt: String,
    #[serde(skip)]
    pub negative: String,
    /// The local model that writes batch lists.
    pub ai_model: String,
    /// Added to every picture in a batch. Only a preset is written to disk.
    #[serde(serialize_with = "preset_only")]
    pub style: String,
    /// Added to pictures made on the Create tab.
    #[serde(serialize_with = "preset_only")]
    pub create_style: String,
}

pub const PHOTO_STYLE: &str = "photorealistic candid photograph, natural light, true colors, 50mm lens, sharp focus";

/// (name, words added to every picture in a batch). The first is the default; the model is
/// made for photographs, so the photo styles come out best.
pub const STYLES: &[(&str, &str)] = &[
    ("Photorealistic", PHOTO_STYLE),
    ("Studio product", "professional studio product photograph, seamless backdrop, soft even lighting, sharp detail"),
    ("Portrait", "portrait photograph, soft window light, shallow depth of field, 85mm lens, natural skin texture"),
    ("Cinematic", "cinematic film still, dramatic lighting, rich color grade, shallow depth of field, anamorphic look"),
    ("Golden hour", "photograph at golden hour, warm low sunlight, long soft shadows, gentle glow"),
    ("Black and white", "black and white photograph, strong contrast, fine film grain"),
    ("Vintage film", "vintage film photograph, faded warm colors, film grain, soft focus, 1970s snapshot"),
    ("Aerial", "aerial photograph from above, wide view, crisp detail, clear daylight"),
    ("Macro", "macro photograph, extreme close-up, very shallow depth of field, fine texture"),
    ("Anime", "anime illustration, clean line art, cel shading, vibrant colors, detailed background"),
    ("Cartoon", "cartoon illustration, bold outlines, bright flat colors, playful exaggerated shapes"),
    ("Comic book", "comic book art, bold ink outlines, halftone shading, dynamic colors"),
    ("Watercolor", "watercolor painting, soft washes, visible paper texture, gentle colors"),
    ("Oil painting", "oil painting, visible brush strokes, rich color, canvas texture"),
    ("Line drawing", "ink line drawing, clean linework, white paper, no color"),
    ("Flat illustration", "flat vector illustration, simple shapes, limited color palette, clean edges"),
    ("3D render", "3d render, smooth rounded forms, soft studio lighting, clay-like materials"),
    ("No style", ""),
];

/// Style words the user typed are theirs, so they are not written down.
fn preset_only<S: serde::Serializer>(words: &str, to: S) -> Result<S::Ok, S::Error> {
    to.serialize_str(if STYLES.iter().any(|s| s.1 == words) { words } else { PHOTO_STYLE })
}

impl Default for Config {
    fn default() -> Self {
        Self {
            model_path: String::new(),
            image_model: "realvis".into(),
            accepted_license: false,
            safe_for_work: true,
            always_save_memory: false,
            save_catalog: false,
            mend_faces: 1,
            shape: 0,
            size: 0,
            quality: 1,
            count: 1,
            guidance: 5.0,
            prompt: String::new(),
            negative: String::new(),
            ai_model: String::new(),
            style: PHOTO_STYLE.into(),
            create_style: String::new(),
        }
    }
}

impl Config {
    pub fn path(dir: &Path) -> PathBuf {
        dir.join("config.json")
    }

    pub fn load(dir: &Path) -> Self {
        std::fs::read(Self::path(dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        write_atomic(&Self::path(dir), &serde_json::to_vec_pretty(self)?)
    }
}

/// One made picture and what made it. Held in memory until the user saves it.
#[derive(Clone, Debug)]
pub struct Picture {
    pub id: u64,
    /// PNG bytes, already without text notes.
    pub png: std::sync::Arc<Vec<u8>>,
    /// Where it was saved, if it was.
    pub saved: Option<PathBuf>,
    pub prompt: String,
    pub negative: String,
    pub width: u32,
    pub height: u32,
    pub steps: u32,
    pub guidance: f32,
    pub seed: u64,
    /// One the user opened, or made from one. It may show a real person.
    pub added: bool,
}

impl Picture {
    /// The file name offered when saving: the time and seed, not the words.
    pub fn file_name(&self) -> String {
        format!("{} {}.png", chrono::Local::now().format("%Y-%m-%d %H.%M.%S"), self.seed)
    }
}

/// The pictures made since the app was opened, newest first. Never written to disk.
#[derive(Default)]
pub struct History {
    pub items: Vec<Picture>,
}

impl History {
    pub fn add(&mut self, picture: Picture) {
        self.items.insert(0, picture);
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.items.len() {
            self.items.remove(index);
        }
    }
}

/// Now, in a form that sorts and is allowed in file names.
pub fn stamp() -> String {
    chrono::Local::now().format("%Y-%m-%d %H.%M").to_string()
}

/// Writes a new file in `folder` without replacing one already there.
pub fn save_new(folder: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    let mut path = folder.join(name);
    let mut n = 2;
    while path.exists() {
        path = folder.join(format!("{stem} ({n}).{ext}"));
        n += 1;
    }
    std::fs::write(&path, bytes)?;
    Ok(path)
}

/// Deletes working files, and records earlier builds wrote. Run at start and at exit.
pub fn tidy(data: &Path) {
    for name in ["history.json", "batch.json", "engine.log", "engine.key"] {
        let _ = std::fs::remove_file(data.join(name));
    }
}

/// A PNG without its text notes. The engine writes the description, the settings and the
/// model's location (which has your user name in it) into every picture.
pub fn without_notes(png: &[u8]) -> Vec<u8> {
    if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return png.to_vec();
    }
    let mut out = png[..8].to_vec();
    let mut at = 8;
    while at + 12 <= png.len() {
        let size = u32::from_be_bytes([png[at], png[at + 1], png[at + 2], png[at + 3]]) as usize;
        let Some(end) = at.checked_add(12 + size).filter(|e| *e <= png.len()) else { break };
        if !matches!(&png[at + 4..at + 8], b"tEXt" | b"zTXt" | b"iTXt" | b"eXIf" | b"tIME") {
            out.extend_from_slice(&png[at..end]);
        }
        at = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_carry_no_notes_and_nothing_typed_is_saved() {
        let chunk = |kind: &[u8], data: &[u8]| [&(data.len() as u32).to_be_bytes()[..], kind, data, &[0; 4]].concat();
        let head = b"\x89PNG\r\n\x1a\n".to_vec();
        let clean = [head.clone(), chunk(b"IHDR", b"x"), chunk(b"IEND", b"")].concat();
        let noted = [head, chunk(b"IHDR", b"x"), chunk(b"tEXt", b"prompt\0secret"), chunk(b"IEND", b"")].concat();
        assert_eq!(without_notes(&noted), clean);
        let config = Config { prompt: "secret".into(), negative: "secret".into(), ..Config::default() };
        assert!(!serde_json::to_string(&config).unwrap().contains("secret"));
        let dir = std::env::temp_dir().join(format!("fleece-store-{}", crate::random_u64()));
        assert_ne!(save_new(&dir, "a.png", b"a").unwrap(), save_new(&dir, "a.png", b"b").unwrap());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
