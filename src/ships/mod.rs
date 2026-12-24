//! Ship reception: AIS on the two marine VHF channels around 162 MHz.
use std::sync::Arc;

use crate::radio::{Gain, Tuning};
use crate::spectrum::{Monitor, Watched};

pub mod demod;
pub mod message;
pub mod tracker;

/// Midway between the channels, so one dongle hears both.
pub const FREQUENCY_HZ: u32 = 162_000_000;
pub const SAMPLE_RATE_HZ: u32 = 1_536_000;

pub fn tuning(gain: Gain, ppm: i32) -> Tuning {
    Tuning { frequency_hz: FREQUENCY_HZ, sample_rate_hz: SAMPLE_RATE_HZ, gain, control: None, ppm }
}

/// Resolution of the signal display, which shows only the middle of the band.
const FFT_SIZE: usize = 2048;

pub fn monitor() -> Monitor {
    Monitor::new(FREQUENCY_HZ, SAMPLE_RATE_HZ, FFT_SIZE)
}

/// A decoder that also measures the signal.
pub fn receiver(monitor: Arc<Monitor>) -> Watched<demod::Demodulator> {
    Watched::new(demod::Demodulator::new(), monitor, SAMPLE_RATE_HZ, FFT_SIZE)
}
