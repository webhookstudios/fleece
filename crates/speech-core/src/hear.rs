//! Turning speech into text, with OpenAI's Whisper models run on this computer. The sound is
//! only ever in memory.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use images_core::model::{Progress, fetch};
use rten::{Model, Value, ValueOrView};
use rten_tensor::prelude::*;
use rten_tensor::{NdTensor, Tensor};

/// Samples in one second, as the models want them.
pub const RATE: u32 = 16_000;
/// The models hear half a minute at a time.
const WINDOW: usize = RATE as usize * 30;
const HOP: usize = 160;
const FRAMES: usize = WINDOW / HOP;
const FFT: usize = 400;
const MELS: usize = 80;

const END: usize = 50257;
const START: usize = 50258;
const LANGUAGES: std::ops::Range<usize> = 50259..50358;
const TRANSCRIBE: i32 = 50359;
const NO_SPEECH: usize = 50362;
const TIMES: usize = 50364;
/// Marks for sounds and music, which people don't want in their text.
const NEVER: &[usize] = &[
    1, 2, 7, 8, 9, 10, 14, 25, 26, 27, 28, 29, 31, 58, 59, 60, 61, 62, 63, 90, 91, 92, 93, 359, 503, 522, 542, 873, 893, 902, 918, 922, 931, 1350, 1853, 1982, 2460, 2627, 3246, 3253, 3268, 3536, 3846, 3961, 4183, 4667, 6585, 6647, 7273, 9061, 9383,
    10428, 10929, 11938, 12033, 12331, 12562, 13793, 14157, 14635, 15265, 15618, 16553, 16604, 18362, 18956, 20075, 21675, 22520, 26130, 26161, 26435, 28279, 29464, 31650, 32302, 32470, 36865, 42863, 47425, 49870, 50254,
];

struct File {
    name: &'static str,
    path: &'static str,
    size: u64,
    sha256: &'static str,
}

pub struct Ear {
    pub id: &'static str,
    pub name: &'static str,
    pub note: &'static str,
    from: &'static str,
    layers: usize,
    heads: usize,
    files: [File; 3],
}

const VOCAB: File = File { name: "vocab.json", path: "vocab.json", size: 1_036_584, sha256: "50d6a919f0a0601d56a04eb583c780d18553aa388254ba3158eb6a00f13e2c1a" };

pub const EARS: &[Ear] = &[
    Ear {
        id: "base",
        name: "Quick",
        note: "Good for talking to Fleece and clear recordings",
        from: "https://huggingface.co/onnx-community/whisper-base/resolve/27a07b4b52b3a4c5886134bb4320e93e1a4bbc7c",
        layers: 6,
        heads: 8,
        files: [
            File { name: "encoder.onnx", path: "onnx/encoder_model_quantized.onnx", size: 23_201_314, sha256: "5862993336bf33acd23736071aae2b32261d3b1b2f37780194460d4ef974dd46" },
            File { name: "decoder.onnx", path: "onnx/decoder_model_merged_quantized.onnx", size: 53_693_315, sha256: "fa3ef9902734ce5ae6f9ef2bdb2ba9a6c4b5785b09f4f420ce036573dc9d090b" },
            VOCAB,
        ],
    },
    Ear {
        id: "small",
        name: "Careful",
        note: "Fewer mistakes, better with accents and other languages, slower",
        from: "https://huggingface.co/onnx-community/whisper-small/resolve/36050c46d777d46dc4b5f43f6d90574fc38f8732",
        layers: 12,
        heads: 12,
        files: [
            File { name: "encoder.onnx", path: "onnx/encoder_model_quantized.onnx", size: 92_326_160, sha256: "a43a83f3c5361cd591cfa7c36f14b43cf7cb22f47a415cc14a8d557be800fa92" },
            File { name: "decoder.onnx", path: "onnx/decoder_model_merged_quantized.onnx", size: 156_750_845, sha256: "ec07c3cbb64172c39791e26ee870a65ac22b458c36722bfe2776b3dbf741e0c9" },
            VOCAB,
        ],
    },
];

/// The makers' own page, with the license.
pub const PAGE: &str = "https://huggingface.co/openai/whisper-small";

impl Ear {
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }

    fn folder(&self, data: &Path) -> PathBuf {
        data.join("listening").join(self.id)
    }

    pub fn installed(&self, data: &Path) -> bool {
        self.files.iter().all(|f| std::fs::metadata(self.folder(data).join(f.name)).is_ok_and(|m| m.len() == f.size))
    }

    pub fn download(&self, data: &Path, progress: &Progress) -> Result<(), String> {
        let mut before = 0;
        for f in &self.files {
            fetch(&self.folder(data).join(f.name), &format!("{}/{}", self.from, f.path), f.size, f.sha256, before, progress)?;
            before += f.size;
            progress.done.store(before, Ordering::Relaxed);
        }
        Ok(())
    }

    /// Deletes the model. Only files Fleece put there.
    pub fn remove(&self, data: &Path) -> std::io::Result<()> {
        for f in &self.files {
            match std::fs::remove_file(self.folder(data).join(f.name)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        let _ = std::fs::remove_dir(self.folder(data)); // only when empty
        Ok(())
    }
}

/// The one to use: the one picked, or whichever is here.
pub fn pick(data: &Path, id: &str) -> Option<&'static Ear> {
    let here = |e: &&Ear| e.installed(data);
    EARS.iter().filter(here).find(|e| e.id == id).or_else(|| EARS.iter().find(here))
}

/// Something that was said, and when, in seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub from: f32,
    pub to: f32,
    pub text: String,
}

pub struct Listener {
    ear: &'static Ear,
    encoder: Model,
    decoder: Model,
    /// What each token spells, in bytes: a letter can be split over two.
    spelling: Vec<Vec<u8>>,
    mel: Mel,
}

impl Listener {
    pub fn load(data: &Path, ear: &'static Ear) -> Result<Self, String> {
        let dir = ear.folder(data);
        let err = |e: String| format!("The listening model couldn't be loaded: {e}");
        let open = |name: &str| Model::load_file(dir.join(name)).map_err(|e| err(e.to_string()));
        let vocab: HashMap<String, usize> = serde_json::from_slice(&std::fs::read(dir.join("vocab.json")).map_err(|e| err(e.to_string()))?).map_err(|e| err(e.to_string()))?;
        let bytes = letters();
        let mut spelling = vec![vec![]; END];
        for (word, id) in vocab {
            if let Some(slot) = spelling.get_mut(id) {
                *slot = word.chars().filter_map(|c| bytes.get(&c).copied()).collect();
            }
        }
        Ok(Self { ear, encoder: open("encoder.onnx")?, decoder: open("decoder.onnx")?, spelling, mel: Mel::new() })
    }

    pub fn ear(&self) -> &'static Ear {
        self.ear
    }

    /// Writes down what is said. `each` gets the lines as they come, and how far along it is, 0 to 1.
    pub fn hear(&self, sound: &[f32], cancel: &AtomicBool, mut each: impl FnMut(Vec<Line>, f32)) -> Result<(), String> {
        let mut at = 0;
        let mut language = None;
        while at < sound.len() && !cancel.load(Ordering::Relaxed) {
            let piece = &sound[at..(at + WINDOW).min(sound.len())];
            // Shorter than anything that could be said, or silent.
            if piece.len() < RATE as usize / 10 {
                break;
            }
            let mut step = piece.len();
            let mut lines = vec![];
            if loud(piece) {
                let heard = self.encoder.run_one(NdTensor::from_data([1, MELS, FRAMES], self.mel.read(piece)).view().into(), None).map_err(stopped)?;
                let mut decoder = Decoding::new(self, heard);
                let language = match language {
                    Some(l) => l,
                    None => {
                        let l = decoder.language()?;
                        language = Some(l);
                        decoder = Decoding::new(self, decoder.heard);
                        l
                    }
                };
                let tokens = decoder.write(language, piece.len() as f32 / RATE as f32, cancel)?;
                let (found, seen) = self.lines(&tokens, at as f32 / RATE as f32, piece.len() as f32 / RATE as f32);
                lines = found;
                // The model sometimes stops early: if there is more to hear after its last line,
                // carry on from there.
                if let Some(seconds) = seen.filter(|s| (s + 1.0) * (RATE as f32) < piece.len() as f32 && loud(&piece[(s * RATE as f32) as usize..])) {
                    step = ((seconds * RATE as f32) as usize).clamp(RATE as usize, piece.len());
                }
            }
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            at += step;
            each(lines, (at as f32 / sound.len() as f32).min(1.0));
        }
        Ok(())
    }

    /// Tokens as lines of text, and where in the window the last whole line ended.
    fn lines(&self, tokens: &[usize], start: f32, length: f32) -> (Vec<Line>, Option<f32>) {
        let time = |t: usize| ((t - TIMES) as f32 * 0.02).min(length);
        let mut out: Vec<Line> = vec![];
        let (mut from, mut bytes) = (0.0, vec![]);
        let mut close = |from: f32, to: f32, bytes: &mut Vec<u8>| {
            let text = String::from_utf8_lossy(&std::mem::take(bytes)).trim().to_string();
            if text.chars().any(char::is_alphanumeric) {
                out.push(Line { from: start + from, to: start + to.max(from), text });
            }
        };
        let mut last = None;
        let mut whole = true;
        for &t in tokens {
            if t >= TIMES {
                if !bytes.is_empty() {
                    close(from, time(t), &mut bytes);
                    last = Some(time(t));
                    whole = true;
                } else {
                    whole = false; // another line begins
                }
                from = time(t);
            } else if let Some(b) = self.spelling.get(t) {
                bytes.extend(b);
                whole = false;
            }
        }
        match last {
            // It was still talking when the window ended: hear that part again, whole.
            Some(l) if !whole && length * RATE as f32 > WINDOW as f32 - 1.0 => (out, Some(l)),
            _ => {
                let rest = !bytes.is_empty();
                close(from, length, &mut bytes);
                (out, last.filter(|_| !rest))
            }
        }
    }
}

fn stopped(e: impl std::fmt::Display) -> String {
    format!("Listening stopped: {e}")
}

/// Anything above the hiss of a quiet room, for longer than a click.
fn loud(sound: &[f32]) -> bool {
    sound.chunks(RATE as usize / 10).filter(|c| c.iter().map(|s| s * s).sum::<f32>() / c.len() as f32 > 1e-6).count() > 1
}

/// One window being written down.
struct Decoding<'a> {
    by: &'a Listener,
    heard: Value,
    past: HashMap<String, Value>,
}

impl<'a> Decoding<'a> {
    fn new(by: &'a Listener, heard: Value) -> Self {
        Self { by, heard, past: HashMap::new() }
    }

    /// Scores for what comes after these tokens, for each of them.
    fn next(&mut self, tokens: &[i32]) -> Result<Vec<Vec<f32>>, String> {
        let first = self.past.is_empty();
        let ear = self.by.ear;
        let model = &self.by.decoder;
        let id = |name: &str| model.node_id(name).map_err(stopped);
        let ids = NdTensor::from_data([1, tokens.len()], tokens.to_vec());
        let cached = Tensor::from_data(&[1], vec![i32::from(!first)]);
        let none = Tensor::<f32>::zeros(&[1, ear.heads, 0, 64]);
        let mut inputs: Vec<(rten::NodeId, ValueOrView)> = vec![(id("input_ids")?, ids.view().into()), (id("encoder_hidden_states")?, ValueOrView::View(self.heard.as_view())), (id("use_cache_branch")?, cached.view().into())];
        let mut names = vec![];
        for layer in 0..ear.layers {
            for side in ["decoder", "encoder"] {
                for part in ["key", "value"] {
                    names.push(format!("{layer}.{side}.{part}"));
                }
            }
        }
        for n in &names {
            let value = self.past.get(n).map_or_else(|| none.view().into(), |v| ValueOrView::View(v.as_view()));
            inputs.push((id(&format!("past_key_values.{n}"))?, value));
        }
        // What was heard doesn't change, so its half of the memory is only made once.
        let fresh: Vec<&String> = names.iter().filter(|n| first || n.contains("decoder")).collect();
        let mut outputs = vec![id("logits")?];
        for n in &fresh {
            outputs.push(id(&format!("present.{n}"))?);
        }
        let mut out = model.run(inputs, &outputs, None).map_err(stopped)?.into_iter();
        let logits: NdTensor<f32, 3> = out.next().ok_or("Listening stopped.")?.try_into().map_err(|_| "Listening stopped.".to_string())?;
        let fresh: Vec<String> = fresh.into_iter().cloned().collect();
        self.past.extend(fresh.into_iter().zip(out));
        Ok((0..tokens.len()).map(|i| logits.slice((0, i)).to_vec()).collect())
    }

    fn language(&mut self) -> Result<i32, String> {
        let scores = self.next(&[START as i32])?.remove(0);
        Ok(best(&scores[LANGUAGES], 0).map_or(50259, |b| (b.0 + LANGUAGES.start) as i32))
    }

    fn write(&mut self, language: i32, length: f32, cancel: &AtomicBool) -> Result<Vec<usize>, String> {
        let scores = self.next(&[START as i32, language, TRANSCRIBE])?;
        let silence = chances(&scores[0])[NO_SPEECH];
        let mut scores = scores.into_iter().next_back().unwrap_or_default();
        let mut out: Vec<usize> = vec![];
        let (mut sure, mut count) = (0.0, 0);
        let end = TIMES + (length / 0.02).ceil() as usize;
        while out.len() < 220 && !cancel.load(Ordering::Relaxed) {
            rules(&mut scores, &out, end);
            let Some((token, chance)) = best(&chances(&scores), 0) else { break };
            sure += chance.ln();
            count += 1;
            if token == END {
                break;
            }
            out.push(token);
            if let Some(keep) = looping(&out) {
                out.truncate(keep);
                break;
            }
            scores = self.next(&[token as i32])?.remove(0);
        }
        // Whisper likes to make up a polite phrase for silence.
        if silence > 0.6 && sure / (count.max(1) as f32) < -1.0 {
            out.clear();
        }
        Ok(out)
    }
}

/// What may come next: times come in pairs, never go back, and win when they are likelier than
/// any word.
fn rules(scores: &mut [f32], out: &[usize], end: usize) {
    const NO: f32 = f32::NEG_INFINITY;
    NEVER.iter().for_each(|&i| scores[i] = NO);
    scores[START..TIMES].fill(NO);
    if end < scores.len() {
        scores[end + 1..].fill(NO);
    }
    let Some(&last) = out.last() else {
        scores[..TIMES].fill(NO);
        // The first words start within a second.
        scores[TIMES + 51..].fill(NO);
        return;
    };
    let before = out.len() < 2 || out[out.len() - 2] >= TIMES;
    if last >= TIMES {
        if before {
            scores[TIMES..].fill(NO);
        } else {
            scores[..END].fill(NO);
        }
    }
    if out.len() == 1 {
        scores[END] = NO;
        scores[220] = NO;
    }
    if let Some(&t) = out.iter().rfind(|&&t| t >= TIMES) {
        let from = if last >= TIMES && !before { t } else { t + 1 };
        scores[TIMES..from.clamp(TIMES, TIMES + 1501)].fill(NO);
    }
    let chance = chances(scores);
    if chance[TIMES..].iter().sum::<f32>() > chance[..TIMES].iter().copied().fold(0.0, f32::max) {
        scores[..TIMES].fill(NO);
    }
}

fn chances(scores: &[f32]) -> Vec<f32> {
    let top = scores.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let up: Vec<f32> = scores.iter().map(|s| (s - top).exp()).collect();
    let all: f32 = up.iter().sum();
    up.into_iter().map(|u| u / all).collect()
}

fn best(scores: &[f32], from: usize) -> Option<(usize, f32)> {
    scores.iter().copied().enumerate().skip(from).filter(|s| s.1.is_finite()).max_by(|a, b| a.1.total_cmp(&b.1))
}

/// Stuck saying the same thing over and over: how much to keep.
fn looping(out: &[usize]) -> Option<usize> {
    let words: Vec<(usize, usize)> = out.iter().copied().enumerate().filter(|t| t.1 < END).collect();
    (1..=24).find_map(|n| {
        let times = if n < 4 { 8 } else { 4 };
        let tail = words.len().checked_sub(n * times)?;
        let same = words[tail..].iter().zip(&words[tail + n..]).all(|(a, b)| a.1 == b.1);
        same.then(|| words[tail + n - 1].0 + 1)
    })
}

/// How the vocabulary writes bytes as letters.
fn letters() -> HashMap<char, u8> {
    let mut extra = 256;
    (0..=255u8)
        .map(|b| match b {
            b'!'..=b'~' | 0xa1..=0xac | 0xae..=0xff => (b as char, b),
            _ => {
                extra += 1;
                (char::from_u32(extra - 1).unwrap_or(' '), b)
            }
        })
        .collect()
}

/// Sound as the picture of pitches the models look at.
struct Mel {
    window: Vec<f32>,
    cos: Vec<f32>,
    sin: Vec<f32>,
    /// For each band, its first pitch and the weights from there.
    bands: Vec<(usize, Vec<f32>)>,
}

impl Mel {
    fn new() -> Self {
        use std::f64::consts::TAU;
        let turn = |i: usize| TAU * i as f64 / FFT as f64;
        // Even steps below 1000 Hz, growing ones above.
        let to_mel = |hz: f64| if hz < 1000.0 { hz * 3.0 / 200.0 } else { 15.0 + (hz / 1000.0).ln() * 27.0 / 6.4f64.ln() };
        let to_hz = |mel: f64| if mel < 15.0 { mel * 200.0 / 3.0 } else { 1000.0 * ((mel - 15.0) * 6.4f64.ln() / 27.0).exp() };
        let edges: Vec<f64> = (0..MELS + 2).map(|i| to_hz(to_mel(8000.0) * i as f64 / (MELS + 1) as f64)).collect();
        let bands = edges
            .windows(3)
            .map(|e| {
                let weights: Vec<f32> = (0..=FFT / 2)
                    .map(|k| {
                        let hz = k as f64 * RATE as f64 / FFT as f64;
                        (((hz - e[0]) / (e[1] - e[0])).min((e[2] - hz) / (e[2] - e[1])).max(0.0) * 2.0 / (e[2] - e[0])) as f32
                    })
                    .collect();
                let first = weights.iter().position(|w| *w > 0.0).unwrap_or(0);
                let end = weights.iter().rposition(|w| *w > 0.0).map_or(first, |l| l + 1);
                (first, weights[first..end].to_vec())
            })
            .collect();
        Self {
            window: (0..FFT).map(|i| (0.5 - 0.5 * turn(i).cos()) as f32).collect(),
            cos: (0..FFT).map(|i| turn(i).cos() as f32).collect(),
            sin: (0..FFT).map(|i| turn(i).sin() as f32).collect(),
            bands,
        }
    }

    fn read(&self, sound: &[f32]) -> Vec<f32> {
        let half = FFT / 2;
        // Mirrored at the start, silent after the end.
        let mut s: Vec<f32> = (0..half).map(|i| sound.get(half - i).copied().unwrap_or(0.0)).collect();
        s.extend(sound);
        s.resize(WINDOW + FFT, 0.0);
        let mut out = vec![0f32; MELS * FRAMES];
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
        let each = FRAMES.div_ceil(threads);
        let parts: Vec<(usize, Vec<f32>)> = std::thread::scope(|scope| {
            let jobs: Vec<_> = (0..FRAMES).step_by(each).map(|from| (from, scope.spawn({ let s = &s; move || (from..(from + each).min(FRAMES)).flat_map(|f| self.frame(&s[f * HOP..f * HOP + FFT])).collect() }))).collect();
            jobs.into_iter().map(|(from, j)| (from, j.join().unwrap_or_default())).collect()
        });
        for (from, part) in parts {
            for (f, bands) in part.chunks(MELS).enumerate() {
                for (b, v) in bands.iter().enumerate() {
                    out[b * FRAMES + from + f] = *v;
                }
            }
        }
        let top = out.iter().copied().fold(f32::MIN, f32::max);
        out.iter_mut().for_each(|v| *v = (v.max(top - 8.0) + 4.0) / 4.0);
        out
    }

    fn frame(&self, sound: &[f32]) -> Vec<f32> {
        // Folded in half: the cosines are even and the sines odd.
        let half = FFT / 2;
        let w: Vec<f32> = sound.iter().zip(&self.window).map(|(s, w)| s * w).collect();
        let even: Vec<f32> = (1..half).map(|i| w[i] + w[FFT - i]).collect();
        let odd: Vec<f32> = (1..half).map(|i| w[i] - w[FFT - i]).collect();
        let power: Vec<f32> = (0..=half)
            .map(|k| {
                let (mut re, mut im, mut at) = (w[0] + if k % 2 == 0 { w[half] } else { -w[half] }, 0.0, 0);
                for (e, o) in even.iter().zip(&odd) {
                    at += k;
                    if at >= FFT {
                        at -= FFT;
                    }
                    re += e * self.cos[at];
                    im += o * self.sin[at];
                }
                re * re + im * im
            })
            .collect();
        self.bands.iter().map(|(first, weights)| weights.iter().zip(&power[*first..]).map(|(w, p)| w * p).sum::<f32>().max(1e-10).log10()).collect()
    }
}

/// "1:02:03,400", or with a dot: how subtitles write times.
fn stamp(seconds: f32, dot: char) -> String {
    let ms = (seconds.max(0.0) as f64 * 1000.0).round() as u64;
    format!("{:02}:{:02}:{:02}{dot}{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

pub fn subtitles(lines: &[Line]) -> String {
    lines.iter().enumerate().map(|(i, l)| format!("{}\n{} --> {}\n{}\n\n", i + 1, stamp(l.from, ','), stamp(l.to, ','), l.text)).collect()
}

/// The lines as text, with a new paragraph after a long pause.
pub fn text(lines: &[Line]) -> String {
    let mut out = String::new();
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            out += if l.from - lines[i - 1].to > 1.5 { "\n\n" } else { " " };
        }
        out += &l.text;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hears_pitches() {
        let tone: Vec<f32> = (0..RATE).map(|i| (i as f32 / RATE as f32 * 1000.0 * std::f32::consts::TAU).sin() * 0.5).collect();
        let mel = Mel::new().read(&tone);
        let at = |f: usize| (0..MELS).max_by(|a, b| mel[a * FRAMES + f].total_cmp(&mel[b * FRAMES + f])).unwrap();
        // 1000 Hz is a third of the way up.
        assert!((26..=28).contains(&at(50)), "{}", at(50));
        assert!(!loud(&vec![0.0; 16_000]) && loud(&tone));
    }

    #[test]
    fn writes_subtitles_and_paragraphs() {
        let lines = [Line { from: 0.0, to: 1.5, text: "Hello.".into() }, Line { from: 1.6, to: 3.0, text: "Hi.".into() }, Line { from: 3661.25, to: 3662.0, text: "Later.".into() }];
        assert!(subtitles(&lines).ends_with("3\n01:01:01,250 --> 01:01:02,000\nLater.\n\n"));
        assert_eq!(text(&lines), "Hello. Hi.\n\nLater.");
    }

    #[test]
    fn notices_a_loop() {
        assert_eq!(looping(&[5, 6, 7, 8, 9, 6, 7, 8, 9, 6, 7, 8, 9, 6, 7, 8, 9]), Some(5));
        assert_eq!(looping(&[1, 2, 3, 4, 5, 6, 7, 8, 9]), None);
    }
}
