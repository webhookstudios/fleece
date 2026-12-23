//! Text to speech without a window. Words are turned into sounds and spoken by a small model
//! on this computer. Nothing typed or spoken is written to disk or sent anywhere.

pub mod play;
pub mod save;
pub mod speak;
pub mod voices;
pub mod words;

/// Samples in one second of speech.
pub const RATE: u32 = 24_000;
