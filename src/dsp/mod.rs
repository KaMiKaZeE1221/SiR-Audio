pub mod disguise;
pub mod dynamics;
pub mod eq;
pub mod noise;
pub mod resample;
pub mod ring;
pub mod spatial;

pub const RATE: f32 = 48_000.0;

pub fn db(v: f32) -> f32 {
    20.0 * v.max(1e-7).log10()
}

pub fn from_db(v: f32) -> f32 {
    10f32.powf(v / 20.0)
}

/// One-pole smoothing coefficient for a time constant in milliseconds.
pub fn coef(ms: f32) -> f32 {
    1.0 - (-1.0 / (ms * 0.001 * RATE)).exp()
}
