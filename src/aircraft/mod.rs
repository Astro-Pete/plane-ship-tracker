//! Aircraft reception: Mode S / ADS-B on 1090 MHz.
use std::sync::Arc;

use crate::radio::{Gain, Tuning};
use crate::spectrum::{Monitor, Watched};

pub mod cpr;
pub mod demod;
pub mod message;
pub mod tracker;

pub const FREQUENCY_HZ: u32 = 1_090_000_000;
pub const SAMPLE_RATE_HZ: u32 = 2_400_000;

pub fn tuning(gain: Gain, ppm: i32) -> Tuning {
    Tuning { frequency_hz: FREQUENCY_HZ, sample_rate_hz: SAMPLE_RATE_HZ, gain, control: None, ppm }
}

/// Resolution of the signal display.
const FFT_SIZE: usize = 512;

pub fn monitor() -> Monitor {
    Monitor::new(FREQUENCY_HZ, SAMPLE_RATE_HZ, FFT_SIZE)
}

/// A decoder that also measures the signal.
pub fn receiver(monitor: Arc<Monitor>) -> Watched<demod::Demodulator> {
    Watched::new(demod::Demodulator::new(), monitor, SAMPLE_RATE_HZ, FFT_SIZE)
}
