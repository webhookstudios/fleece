//! Turning text into speech: cut into sentences, each read as sounds and then spoken.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use misaki_rs::{G2P, Language};
use rten::{Model, NodeId, ValueOrView};
use rten_tensor::NdTensor;
use rten_tensor::prelude::*;

use crate::RATE;
use crate::voices::{self, Voice};
use crate::words::Unknown;

/// The most sounds the model takes at once.
const MOST: usize = 500;
/// Numbers that describe a voice, for each length of sentence.
const STYLE: usize = 256;

pub struct Speaker {
    data: PathBuf,
    model: Model,
    symbols: HashMap<char, i32>,
    american: Option<G2P>,
    british: Option<G2P>,
    styles: HashMap<&'static str, Vec<f32>>,
}

impl Speaker {
    pub fn load(data: &Path) -> Result<Self, String> {
        let model = Model::load_file(voices::model_file(data)).map_err(|e| format!("The voices couldn't be loaded: {e}"))?;
        let symbols: HashMap<String, i32> = serde_json::from_str(include_str!("../assets/symbols.json")).expect("symbols");
        let symbols = symbols.into_iter().filter_map(|(k, v)| Some((k.chars().next()?, v))).collect();
        Ok(Self { data: data.into(), model, symbols, american: None, british: None, styles: HashMap::new() })
    }

    /// The text as the model's sounds.
    pub fn sounds(&mut self, text: &str, british: bool) -> Result<String, String> {
        let (slot, language) = if british { (&mut self.british, Language::EnglishGB) } else { (&mut self.american, Language::EnglishUS) };
        let reader = slot.get_or_insert_with(|| {
            let mut g = G2P::with_fallback(language, Some(Box::new(Unknown { british })));
            g.unk = String::new();
            g
        });
        // Odd text must not end the thread that speaks.
        let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| reader.g2p(text)));
        match read {
            Ok(Ok((sounds, _))) => Ok(sounds.chars().filter(|c| self.symbols.contains_key(c)).collect()),
            _ => Err("Part of the text couldn't be read aloud.".into()),
        }
    }

    fn style(&mut self, voice: &'static Voice, sounds: usize) -> Result<Vec<f32>, String> {
        if !self.styles.contains_key(voice.id) {
            let raw = std::fs::read(voices::voice_file(&self.data, voice)).map_err(|_| format!("{}'s voice is missing. Download the voices again.", voice.name))?;
            let numbers: Vec<f32> = raw.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
            if numbers.len() < STYLE {
                return Err(format!("{}'s voice is damaged. Download the voices again.", voice.name));
            }
            self.styles.insert(voice.id, numbers);
        }
        let all = &self.styles[voice.id];
        let row = sounds.saturating_sub(1).min(all.len() / STYLE - 1);
        Ok(all[row * STYLE..(row + 1) * STYLE].to_vec())
    }

    fn speak(&mut self, sounds: &str, voice: &'static Voice, speed: f32) -> Result<Vec<f32>, String> {
        let mut ids = vec![0i32];
        ids.extend(sounds.chars().filter_map(|c| self.symbols.get(&c)));
        let count = ids.len() - 1;
        ids.push(0);
        let style = NdTensor::from_data([1, STYLE], self.style(voice, count)?);
        let ids = NdTensor::from_data([1, ids.len()], ids);
        let speed = NdTensor::from_data([1], vec![speed]);
        let err = |e: String| format!("The voice stopped: {e}");
        let node = |name: &str| self.model.node_id(name).map_err(|e| err(e.to_string()));
        let inputs: Vec<(NodeId, ValueOrView)> = vec![(node("input_ids")?, ids.view().into()), (node("style")?, style.view().into()), (node("speed")?, speed.view().into())];
        let out = self.model.run(inputs, &self.model.output_ids()[..1], None).map_err(|e| err(e.to_string()))?;
        let sound: NdTensor<f32, 2> = out.into_iter().next().ok_or_else(|| err("no sound came back".into()))?.try_into().map_err(|_| err("no sound came back".into()))?;
        let sound = sound.to_vec();
        if sound.iter().any(|s| !s.is_finite()) {
            return Err(err("the sound was damaged. This computer's processor may not suit it".into()));
        }
        Ok(sound)
    }

    /// Speaks the text piece by piece. `each` gets the sound and how far along it is, 0 to 1.
    pub fn say(&mut self, text: &str, voice: &'static Voice, speed: f32, cancel: &AtomicBool, mut each: impl FnMut(Vec<f32>, f32)) -> Result<(), String> {
        let pieces = pieces(text);
        let all = pieces.iter().map(|p| p.text.len()).sum::<usize>().max(1);
        let (mut done, mut said) = (0, false);
        for piece in &pieces {
            let sounds = self.sounds(&piece.text, voice.british)?;
            let parts = split_sounds(&sounds);
            for part in &parts {
                if cancel.load(Ordering::Relaxed) {
                    return Ok(());
                }
                let mut sound = self.speak(part, voice, speed)?;
                said = true;
                if piece.ends_paragraph {
                    sound.resize(sound.len() + RATE as usize * 3 / 10, 0.0);
                }
                each(sound, (done + piece.text.len() / parts.len()) as f32 / all as f32);
            }
            done += piece.text.len();
        }
        if said { Ok(()) } else { Err("There are no words to say in that. Fleece's voices speak English.".into()) }
    }
}

struct Piece {
    text: String,
    ends_paragraph: bool,
}

/// Cuts the text where a speaker would breathe. The first piece is short so sound starts
/// soon; later ones are longer, which sounds more natural.
fn pieces(text: &str) -> Vec<Piece> {
    let mut out: Vec<Piece> = vec![];
    for paragraph in text.lines() {
        // Marks from formatted text, which would be read out or trip the reader.
        let clean: String = paragraph.trim_start_matches(['#', '>', ' ', '\t', '•']).chars().filter(|c| !matches!(c, '*' | '`' | '_' | '|' | '[' | ']')).collect();
        let clean = clean.split_whitespace().map(address).collect::<Vec<_>>().join(" ");
        if !clean.chars().any(char::is_alphanumeric) {
            continue;
        }
        let mut now = String::new();
        for sentence in sentences(&clean) {
            let room = if out.is_empty() { 60 } else { 260 };
            if !now.is_empty() && now.len() + sentence.len() > room {
                out.push(Piece { text: std::mem::take(&mut now), ends_paragraph: false });
            }
            if !now.is_empty() {
                now.push(' ');
            }
            now.push_str(sentence);
        }
        out.push(Piece { text: now, ends_paragraph: true });
    }
    out
}

/// "https://example.com/page" is said "example dot com".
fn address(word: &str) -> String {
    let bare = word.trim_start_matches(['(', '<', '"']);
    let Some(rest) = ["https://", "http://", "www."].iter().find_map(|s| bare.strip_prefix(s)) else { return word.into() };
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let site = rest.split(['/', '?', '#', ')', '>', '"', ',']).next().unwrap_or("");
    let end = if word.ends_with(['.', ',', '!', '?']) { &word[word.len() - 1..] } else { "" };
    site.trim_end_matches('.').replace('.', " dot ") + end
}

fn sentences(text: &str) -> Vec<&str> {
    const SHORT: [&str; 14] = ["mr", "mrs", "ms", "dr", "st", "vs", "etc", "e.g", "i.e", "no", "prof", "jr", "sr", "approx"];
    let mut out = vec![];
    let mut from = 0;
    let marks: Vec<(usize, char)> = text.char_indices().collect();
    for (n, (i, c)) in marks.iter().enumerate() {
        if !matches!(c, '.' | '!' | '?' | '…' | '。') {
            continue;
        }
        // Closing quotes belong to the sentence.
        let mut end = n + 1;
        while marks.get(end).is_some_and(|m| matches!(m.1, '"' | '”' | '’' | ')' | '.' | '!' | '?')) {
            end += 1;
        }
        if marks.get(end).is_some_and(|m| m.1 != ' ') {
            continue;
        }
        let word = text[from..*i].rsplit(' ').next().unwrap_or("").to_lowercase();
        if *c == '.' && (SHORT.contains(&word.as_str()) || word.len() == 1) {
            continue;
        }
        let stop = marks.get(end).map_or(text.len(), |m| m.0);
        if stop > from {
            out.push(text[from..stop].trim());
            from = stop;
        }
    }
    if !text[from..].trim().is_empty() {
        out.push(text[from..].trim());
    }
    out
}

/// A sentence too long for the model, cut at a comma or a space.
fn split_sounds(sounds: &str) -> Vec<String> {
    let mut left: Vec<char> = sounds.trim().chars().collect();
    let mut out = vec![];
    while left.len() > MOST {
        let near = &left[..MOST];
        let cut = near.iter().rposition(|c| matches!(c, ',' | ';' | ':' | '—')).filter(|i| *i > MOST / 3).or_else(|| near.iter().rposition(|c| *c == ' ')).map_or(MOST, |i| i + 1);
        out.push(left.drain(..cut).collect::<String>().trim().to_string());
    }
    out.push(left.into_iter().collect::<String>().trim().to_string());
    out.retain(|s| s.chars().any(char::is_alphabetic));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_like_a_reader() {
        assert_eq!(sentences("Dr. Hale paid $3.50. \"Really?\" Yes! No end"), ["Dr. Hale paid $3.50.", "\"Really?\"", "Yes!", "No end"]);
        let p = pieces("# Title\n\nOne two. Three.\n---\n* **Bold** point");
        assert_eq!(p.iter().map(|p| p.text.as_str()).collect::<Vec<_>>(), ["Title", "One two. Three.", "Bold point"]);
        assert_eq!(address("https://www.example.com/a?b=1."), "example dot com.");
        assert_eq!(address("3.5"), "3.5");
        let long = "ab ".repeat(400);
        assert!(split_sounds(&long).iter().all(|s| s.chars().count() <= MOST));
        assert_eq!(split_sounds(&"x".repeat(1200)).len(), 3);
        assert!(split_sounds(" , ").is_empty());
    }
}
