//! Aircraft reception: Mode S / ADS-B on 1090 MHz.
use crate::radio::{Gain, Tuning};

pub mod cpr;
pub mod demod;
pub mod message;
pub mod tracker;

pub const FREQUENCY_HZ: u32 = 1_090_000_000;
pub const SAMPLE_RATE_HZ: u32 = 2_400_000;

pub fn tuning(gain: Gain, ppm: i32) -> Tuning {
    Tuning { frequency_hz: FREQUENCY_HZ, sample_rate_hz: SAMPLE_RATE_HZ, gain, ppm }
}
