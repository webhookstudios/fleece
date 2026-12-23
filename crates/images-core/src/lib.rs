//! Everything Fleece does that isn't drawing: settings, the picture list, the model
//! download, the safety check and the image engine.

pub mod ai;
pub mod batch;
pub mod engine;
pub mod faces;
pub mod model;
pub mod safety;
pub mod store;
pub mod touch;

pub fn random_u64() -> u64 {
    let mut b = [0u8; 8];
    getrandom::fill(&mut b).expect("the system's random numbers");
    u64::from_le_bytes(b)
}
