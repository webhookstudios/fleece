//! Sound from a file or the microphone, as one channel of 16,000 samples a second.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use rodio::cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rodio::cpal::{self, SampleFormat};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, DecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

use crate::hear::RATE;

/// Sound and video files that can be opened.
pub const KINDS: &[&str] = &["mp3", "wav", "m4a", "mp4", "mov", "flac", "ogg", "aac", "mkv"];
/// Longer than this is more than most computers have the memory and patience for.
const MOST_HOURS: usize = 6;

/// Reads a file's sound, or a video's.
pub fn read(path: &Path, cancel: &AtomicBool) -> Result<Vec<f32>, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
    let file = std::fs::File::open(path).map_err(|_| format!("{name} can't be opened."))?;
    let mut hint = Hint::new();
    if let Some(e) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(e);
    }
    let cant = || format!("Fleece can't read the sound in {name}. MP3, WAV, M4A, FLAC and MP4 video work.");
    let probed = symphonia::default::get_probe().format(&hint, MediaSourceStream::new(Box::new(file), Default::default()), &FormatOptions::default(), &MetadataOptions::default()).map_err(|_| cant())?;
    let mut format = probed.format;
    let codecs = symphonia::default::get_codecs();
    let (track, mut decoder) = format.tracks().iter().filter(|t| t.codec_params.codec != CODEC_TYPE_NULL).find_map(|t| Some((t.id, codecs.make(&t.codec_params, &DecoderOptions::default()).ok()?))).ok_or_else(cant)?;
    let mut out = vec![];
    let mut mixer: Option<Resampler> = None;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(vec![]);
        }
        let packet = match format.next_packet() {
            Ok(p) => p,
            // The end, or a file that was cut off: what came before still counts.
            Err(_) => break,
        };
        if packet.track_id() != track {
            continue;
        }
        let sound = match decoder.decode(&packet) {
            Ok(s) => s,
            Err(Error::DecodeError(_)) => continue,
            Err(_) => break,
        };
        let spec = *sound.spec();
        let channels = spec.channels.count().max(1);
        let mut buf = SampleBuffer::<f32>::new(sound.capacity() as u64, spec);
        buf.copy_interleaved_ref(sound);
        let one: Vec<f32> = buf.samples().chunks(channels).map(|c| c.iter().sum::<f32>() / channels as f32).collect();
        mixer.get_or_insert_with(|| Resampler::new(spec.rate)).add(&one, &mut out);
        if out.len() > RATE as usize * 3600 * MOST_HOURS {
            return Err(format!("{name} is longer than {MOST_HOURS} hours. Cut it into parts first."));
        }
    }
    if let Some(m) = &mut mixer {
        m.finish(&mut out);
    }
    if out.is_empty() { Err(cant()) } else { Ok(out) }
}

/// Changes how many samples there are in a second, a piece at a time.
struct Resampler {
    /// Samples in for each one out.
    step: f64,
    /// Samples to look at on each side.
    reach: usize,
    cut: f64,
    held: Vec<f32>,
    at: f64,
}

impl Resampler {
    fn new(from: u32) -> Self {
        let step = from.max(1) as f64 / RATE as f64;
        // Pitches too high for the new rate would come back as noise.
        let cut = (1.0 / step).min(1.0) * 0.95;
        let reach = (12.0 / cut).ceil() as usize;
        Self { step, reach, cut, held: vec![0.0; reach], at: reach as f64 }
    }

    fn add(&mut self, sound: &[f32], out: &mut Vec<f32>) {
        self.held.extend(sound);
        while (self.at as usize) + self.reach < self.held.len() {
            let middle = self.at as usize;
            if self.step == 1.0 {
                out.push(self.held[middle]);
            } else {
                let mut sum = 0.0;
                for i in middle + 1 - self.reach..=middle + self.reach {
                    let x = i as f64 - self.at;
                    let a = std::f64::consts::PI * x * self.cut;
                    let wave = if a.abs() < 1e-9 { 1.0 } else { a.sin() / a };
                    let fade = 0.5 + 0.5 * (std::f64::consts::PI * x / self.reach as f64).cos();
                    sum += self.held[i] as f64 * wave * fade * self.cut;
                }
                out.push(sum as f32);
            }
            self.at += self.step;
        }
        let done = (self.at as usize).saturating_sub(self.reach).min(self.held.len());
        self.held.drain(..done);
        self.at -= done as f64;
    }

    fn finish(&mut self, out: &mut Vec<f32>) {
        self.add(&vec![0.0; self.reach], out);
    }
}

/// The microphone, open from `start` until this is dropped or stopped.
pub struct Recording {
    stream: cpal::Stream,
    held: Arc<Mutex<(Vec<f32>, Resampler)>>,
    level: Arc<AtomicU32>,
    lost: Arc<AtomicBool>,
    /// The most samples it takes in.
    most: usize,
}

impl Recording {
    /// Listens for `minutes` at most, in case someone forgets it is on.
    pub fn start(minutes: usize) -> Result<Self, String> {
        let most = RATE as usize * 60 * minutes;
        let none = || "Fleece found no microphone. Plug one in, or check that Fleece may use it in your computer's privacy settings.".to_string();
        let device = cpal::default_host().default_input_device().ok_or_else(none)?;
        let config = device.default_input_config().map_err(|_| none())?;
        let channels = config.channels().max(1) as usize;
        let held = Arc::new(Mutex::new((vec![], Resampler::new(config.sample_rate()))));
        let (level, lost) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicBool::new(false)));
        let take = {
            let (held, level) = (held.clone(), level.clone());
            move |sound: Vec<f32>| {
                let one: Vec<f32> = sound.chunks(channels).map(|c| c.iter().sum::<f32>() / c.len() as f32).collect();
                level.store(one.iter().fold(0f32, |a, s| a.max(s.abs())).to_bits(), Ordering::Relaxed);
                let mut h = held.lock().unwrap_or_else(|e| e.into_inner());
                let (out, mixer) = &mut *h;
                if out.len() < most {
                    mixer.add(&one, out);
                }
            }
        };
        let gone = {
            let lost = lost.clone();
            move |_| lost.store(true, Ordering::Relaxed)
        };
        let how = config.config();
        let stream = match config.sample_format() {
            SampleFormat::F32 => device.build_input_stream(how, move |d: &[f32], _: &_| take(d.to_vec()), gone, None),
            SampleFormat::I16 => device.build_input_stream(how, move |d: &[i16], _: &_| take(d.iter().map(|s| *s as f32 / 32768.0).collect()), gone, None),
            SampleFormat::I32 => device.build_input_stream(how, move |d: &[i32], _: &_| take(d.iter().map(|s| *s as f32 / 2147483648.0).collect()), gone, None),
            SampleFormat::U8 => device.build_input_stream(how, move |d: &[u8], _: &_| take(d.iter().map(|s| (*s as f32 - 128.0) / 128.0).collect()), gone, None),
            _ => return Err("Fleece can't read this microphone's sound.".into()),
        }
        .map_err(|_| none())?;
        stream.play().map_err(|_| none())?;
        Ok(Self { stream, held, level, lost, most })
    }

    /// How loud it is now, 0 to 1.
    pub fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Ordering::Relaxed)).min(1.0)
    }

    pub fn seconds(&self) -> f32 {
        self.held.lock().unwrap_or_else(|e| e.into_inner()).0.len() as f32 / RATE as f32
    }

    /// It has listened for as long as it may.
    pub fn full(&self) -> bool {
        self.held.lock().unwrap_or_else(|e| e.into_inner()).0.len() >= self.most
    }

    /// The microphone was unplugged.
    pub fn lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }

    /// Closes the microphone and gives back what it heard.
    pub fn stop(self) -> Vec<f32> {
        drop(self.stream);
        let mut h = self.held.lock().unwrap_or_else(|e| e.into_inner());
        let (out, mixer) = &mut *h;
        mixer.finish(out);
        std::mem::take(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_the_rate_without_changing_the_sound() {
        for from in [8_000u32, 16_000, 44_100, 48_000] {
            let wave = |rate: u32, i: usize| (i as f32 / rate as f32 * 440.0 * std::f32::consts::TAU).sin() * 0.5;
            let sound: Vec<f32> = (0..from as usize).map(|i| wave(from, i)).collect();
            let (mut r, mut out) = (Resampler::new(from), vec![]);
            sound.chunks(777).for_each(|c| r.add(c, &mut out));
            r.finish(&mut out);
            assert!(out.len().abs_diff(16_000) < 4, "{from}: {}", out.len());
            for i in 200..15_800 {
                assert!((out[i] - wave(16_000, i)).abs() < 0.02, "{from} at {i}: {} {}", out[i], wave(16_000, i));
            }
        }
    }

    #[test]
    fn reads_a_saved_file() {
        let tone: Vec<f32> = (0..24_000).map(|i| (i as f32 * 0.115).sin() * 0.4).collect();
        for (kind, bytes) in [("wav", crate::save::wav(&tone)), ("mp3", crate::save::mp3(&tone).unwrap())] {
            let path = std::env::temp_dir().join(format!("fleece-sound-{}.{kind}", std::process::id()));
            std::fs::write(&path, bytes).unwrap();
            let sound = read(&path, &AtomicBool::new(false));
            std::fs::remove_file(&path).unwrap();
            let sound = sound.unwrap();
            assert!((15_900..18_500).contains(&sound.len()), "{kind}: {}", sound.len());
            assert!(sound.iter().any(|s| *s > 0.35));
        }
        assert!(read(Path::new("/nope.mp3"), &AtomicBool::new(false)).is_err());
    }
}
