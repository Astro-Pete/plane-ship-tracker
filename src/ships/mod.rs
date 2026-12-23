//! Ship reception: AIS on the two marine VHF channels around 162 MHz.
use crate::radio::{Gain, Tuning};

pub mod demod;
pub mod message;
pub mod tracker;

/// Midway between the channels, so one dongle hears both.
pub const FREQUENCY_HZ: u32 = 162_000_000;
pub const SAMPLE_RATE_HZ: u32 = 1_536_000;

pub fn tuning(gain: Gain, ppm: i32) -> Tuning {
    Tuning { frequency_hz: FREQUENCY_HZ, sample_rate_hz: SAMPLE_RATE_HZ, gain, ppm }
}
