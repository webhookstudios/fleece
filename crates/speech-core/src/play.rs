//! Playing speech, also while the rest of it is still being made.

use std::num::NonZero;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use crate::RATE;

/// Speech that grows as it is made, and where in it the player is.
#[derive(Default)]
pub struct Track {
    samples: RwLock<Vec<f32>>,
    at: AtomicUsize,
    playing: AtomicBool,
    /// Nothing more will be added.
    whole: AtomicBool,
}

impl Track {
    pub fn add(&self, more: &[f32]) {
        self.samples.write().unwrap_or_else(|e| e.into_inner()).extend_from_slice(more);
    }

    pub fn finish(&self) {
        self.whole.store(true, Ordering::Relaxed);
    }

    pub fn whole(&self) -> bool {
        self.whole.load(Ordering::Relaxed)
    }

    pub fn samples(&self) -> Vec<f32> {
        self.samples.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn len(&self) -> usize {
        self.samples.read().unwrap_or_else(|e| e.into_inner()).len()
    }

    /// Seconds made so far.
    pub fn length(&self) -> f32 {
        self.len() as f32 / RATE as f32
    }

    pub fn position(&self) -> f32 {
        self.at.load(Ordering::Relaxed).min(self.len()) as f32 / RATE as f32
    }

    pub fn seek(&self, seconds: f32) {
        self.at.store(((seconds.max(0.0) * RATE as f32) as usize).min(self.len()), Ordering::Relaxed);
    }

    pub fn playing(&self) -> bool {
        self.playing.load(Ordering::Relaxed)
    }

    pub fn pause(&self) {
        self.playing.store(false, Ordering::Relaxed);
    }

    /// Carries on, or starts again from the beginning after the end.
    fn start(&self) {
        if self.whole() && self.at.load(Ordering::Relaxed) >= self.len() {
            self.at.store(0, Ordering::Relaxed);
        }
        self.playing.store(true, Ordering::Relaxed);
    }
}

/// Feeds a track to the speakers a little at a time; silence while there is nothing to say.
struct Feed {
    track: Arc<Track>,
    ready: Vec<f32>,
    next: usize,
}

impl Iterator for Feed {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.next >= self.ready.len() {
            self.ready.clear();
            self.next = 0;
            const PIECE: usize = 240; // a hundredth of a second
            if self.track.playing() {
                let whole = self.track.whole(); // asked first, so the last words aren't missed
                let from = self.track.at.load(Ordering::Relaxed);
                {
                    let s = self.track.samples.read().unwrap_or_else(|e| e.into_inner());
                    self.ready.extend(s.iter().skip(from).take(PIECE));
                }
                // A jump made meanwhile wins.
                let _ = self.track.at.compare_exchange(from, from + self.ready.len(), Ordering::Relaxed, Ordering::Relaxed);
                if self.ready.is_empty() && whole {
                    self.track.pause();
                }
            }
            if self.ready.is_empty() {
                self.ready.resize(PIECE, 0.0);
            }
        }
        self.next += 1;
        Some(self.ready[self.next - 1])
    }
}

impl rodio::Source for Feed {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> NonZero<u16> {
        NonZero::<u16>::MIN
    }
    fn sample_rate(&self) -> NonZero<u32> {
        NonZero::new(RATE).expect("not zero")
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

/// The speakers, opened when there is something to play.
#[derive(Default)]
pub struct Player {
    open: Option<(rodio::MixerDeviceSink, Arc<Track>)>,
}

impl Player {
    pub fn play(&mut self, track: &Arc<Track>) -> Result<(), String> {
        if !self.open.as_ref().is_some_and(|(_, t)| Arc::ptr_eq(t, track)) {
            self.close();
            let mut sink = rodio::DeviceSinkBuilder::open_default_sink().map_err(|_| "Fleece couldn't open the speakers.".to_string())?;
            sink.log_on_drop(false);
            sink.mixer().add(Feed { track: track.clone(), ready: vec![], next: 0 });
            self.open = Some((sink, track.clone()));
        }
        track.start();
        Ok(())
    }

    /// Lets go of the speakers.
    pub fn close(&mut self) {
        if let Some((_, track)) = self.open.take() {
            track.pause();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plays_what_is_there_and_stops_at_the_end() {
        let track = Arc::new(Track::default());
        track.add(&vec![0.5; 300]);
        track.start();
        let mut feed = Feed { track: track.clone(), ready: vec![], next: 0 };
        assert_eq!(feed.by_ref().take(300).filter(|s| *s == 0.5).count(), 300);
        // More is still being made: wait in silence, then carry on.
        assert!(feed.by_ref().take(240).all(|s| s == 0.0));
        assert!(track.playing());
        track.add(&[0.25; 240]);
        track.finish();
        assert_eq!(feed.by_ref().take(480).filter(|s| *s == 0.25).count(), 240);
        assert!(!track.playing());
        track.start();
        assert_eq!(track.position(), 0.0);
        track.seek(99.0);
        assert_eq!(track.position(), track.length());
    }
}
