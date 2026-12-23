//! The voices Fleece offers and the files they need.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use images_core::model::{Progress, fetch};

pub struct Voice {
    pub id: &'static str,
    pub name: &'static str,
    pub note: &'static str,
    pub british: bool,
    sha256: &'static str,
}

const fn voice(id: &'static str, name: &'static str, note: &'static str, british: bool, sha256: &'static str) -> Voice {
    Voice { id, name, note, british, sha256 }
}

/// Kokoro's better voices, as its makers grade them.
pub const VOICES: &[Voice] = &[
    voice("af_heart", "Heart", "Warm and clear", false, "d583ccff3cdca2f7fae535cb998ac07e9fcb90f09737b9a41fa2734ec44a8f0b"),
    voice("af_bella", "Bella", "Lively and expressive", false, "f69d836209b78eb8c66e75e3cda491e26ea838a3674257e9d4e5703cbaf55c8b"),
    voice("af_nicole", "Nicole", "Soft, close to a whisper", false, "cd2191ab31b914ed7b318416b0e4440fdf392ddad9106a060819aa600a64f59a"),
    voice("af_sarah", "Sarah", "Even and friendly", false, "4409fbc125afabacc615d94db5398d847006a737b0247d6892b7a9a0007a2f0a"),
    voice("af_aoede", "Aoede", "Light and relaxed", false, "4a004c33430762e2461eedb2013fad808ef4ab3121f5300f554476caf58d8361"),
    voice("af_kore", "Kore", "Steady and direct", false, "9be5221b6a941c04b561959b8ff0b06e809444dcc4ab7e75a7b23606f691819e"),
    voice("am_michael", "Michael", "Calm narrator", false, "1d1f21dd8da39c30705cd4c75d039d265e9bc4a2a93ed09bc9e1b1225eb95ba1"),
    voice("am_fenrir", "Fenrir", "Deep and firm", false, "c27989f741f7ee34d273a39d8a595cc0837d35f5ced9a29b7cc162614616df43"),
    voice("am_puck", "Puck", "Upbeat", false, "fcf73c989033e9233e0b98713eca600c8c74dcc1614b37009d5450ff4a2274a0"),
    voice("bf_emma", "Emma", "Clear and composed", true, "669fe0647f9dd04fcab92f1439a40eeb4c8b4ab1f82e4996fe3d918ce4a63b73"),
    voice("bf_isabella", "Isabella", "Gentle", true, "3754352c4aaa46d17f27654ab7518d65b62ad6163a0f55a5f4330c2da2c4e94f"),
    voice("bm_george", "George", "Measured", true, "c4b235a4c1f2cd3b939fed08b899ce9385638b763f7b73a59616c4fc9bd6c9bc"),
    voice("bm_fable", "Fable", "Storyteller", true, "f889083196807b4adb15e9204252165f503b8d33d3982e681c52443c49d798f1"),
];

const VOICE_SIZE: u64 = 522_240;
const MODEL: &str = "model_fp16.onnx";
const MODEL_SIZE: u64 = 163_234_740;
const MODEL_SUM: &str = "ba4527a874b42b21e35f468c10d326fdff3c7fc8cac1f85e9eb6c0dfc35c334a";
const FROM: &str = "https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX/resolve/1939ad2a8e416c0acfeecc08a694d14ef25f2231";
/// The makers' own page, with the license.
pub const PAGE: &str = "https://huggingface.co/hexgrad/Kokoro-82M";

/// What there is to download, in bytes.
pub const SIZE: u64 = MODEL_SIZE + VOICE_SIZE * VOICES.len() as u64;

pub fn find(id: &str) -> &'static Voice {
    VOICES.iter().find(|v| v.id == id).unwrap_or(&VOICES[0])
}

pub fn folder(data: &Path) -> PathBuf {
    data.join("speech")
}

pub fn model_file(data: &Path) -> PathBuf {
    folder(data).join(MODEL)
}

pub fn voice_file(data: &Path, v: &Voice) -> PathBuf {
    folder(data).join(format!("{}.bin", v.id))
}

pub fn installed(data: &Path) -> bool {
    let is = |p: PathBuf, size: u64| std::fs::metadata(p).is_ok_and(|m| m.len() == size);
    is(model_file(data), MODEL_SIZE) && VOICES.iter().all(|v| is(voice_file(data, v), VOICE_SIZE))
}

/// Downloads the model and every voice, checking each arrived whole.
pub fn download(data: &Path, progress: &Progress) -> Result<(), String> {
    let mut before = 0;
    fetch(&model_file(data), &format!("{FROM}/onnx/{MODEL}"), MODEL_SIZE, MODEL_SUM, before, progress)?;
    before += MODEL_SIZE;
    for v in VOICES {
        fetch(&voice_file(data, v), &format!("{FROM}/voices/{}.bin", v.id), VOICE_SIZE, v.sha256, before, progress)?;
        before += VOICE_SIZE;
        progress.done.store(before, Ordering::Relaxed);
    }
    Ok(())
}

/// Deletes the model and voices. Only files Fleece put there.
pub fn remove(data: &Path) -> std::io::Result<()> {
    for file in std::iter::once(model_file(data)).chain(VOICES.iter().map(|v| voice_file(data, v))) {
        match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    let _ = std::fs::remove_dir(folder(data)); // only when empty
    Ok(())
}
