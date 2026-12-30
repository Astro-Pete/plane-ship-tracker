//! Finds and slices Mode S frames in 2.4 MS/s IQ samples.
//!
//! At this rate a 0.5 us pulse spans 1.2 samples, so everything is measured in
//! fifths of a sample: a pulse is 6 units, a bit is 12, and each candidate frame is
//! tried at five sub-sample alignments.

use std::collections::HashMap;

use super::message::{Frame, clear_address, crc_residual, downlink_format};
use super::SAMPLE_RATE_HZ;
use crate::receiver::Demodulate;

const PREAMBLE_UNITS: usize = 96;
const BIT_UNITS: usize = 12;
/// Samples needed from a frame's start to slice 112 bits at any alignment.
const FRAME_SAMPLES: usize = (PREAMBLE_UNITS + 112 * BIT_UNITS).div_ceil(5) + 4;
/// How long an address stays trusted after its last self-checking message.
const ADDRESS_TTL_S: f64 = 60.0;

/// Sample weights for (first half - second half) of a bit at each alignment.
const BIT_WEIGHTS: [[i32; 4]; 5] = {
    let mut w = [[0i32; 4]; 5];
    let mut phase = 0;
    while phase < 5 {
        let mut u = 0;
        while u < BIT_UNITS {
            w[phase][(phase + u) / 5] += if u < BIT_UNITS / 2 { 1 } else { -1 };
            u += 1;
        }
        phase += 1;
    }
    w
};

#[derive(Debug, Default, Clone, Copy)]
pub struct Stats {
    pub samples: u64,
    pub candidates: u64,
    pub frames: u64,
    pub repaired: u64,
}

pub struct Demodulator {
    /// Magnitude for each (I, Q) byte pair.
    lut: Vec<u16>,
    /// Unprocessed magnitudes carried between chunks.
    mag: Vec<u16>,
    /// Stream index of `mag[0]`.
    base: u64,
    /// Addresses seen in self-checking messages, with the time last seen.
    known: HashMap<u32, f64>,
    pub stats: Stats,
}

struct Sliced {
    bytes: [u8; 14],
    len: usize,
    icao: u32,
    repaired: bool,
    confidence: i64,
}

impl Default for Demodulator {
    fn default() -> Self {
        Self::new()
    }
}

impl Demodulator {
    pub fn new() -> Self {
        let lut = (0..=u16::MAX)
            .map(|iq| {
                let [i, q] = iq.to_le_bytes().map(|b| b as f32 - 127.5);
                (i.hypot(q) * 256.0) as u16
            })
            .collect();
        Self { lut, mag: Vec::new(), base: 0, known: HashMap::new(), stats: Stats::default() }
    }

}

impl Demodulate for Demodulator {
    type Frame = Frame;
    type Stats = Stats;

    fn skip(&mut self, seconds: f64) {
        let samples = (seconds * SAMPLE_RATE_HZ as f64).round() as u64;
        self.base += self.mag.len() as u64 + samples;
        self.stats.samples += samples;
        self.mag.clear();
    }

    fn now(&self) -> f64 {
        self.stats.samples as f64 / SAMPLE_RATE_HZ as f64
    }

    fn stats(&self) -> Stats {
        self.stats
    }

    /// Consumes interleaved 8-bit IQ and returns the valid frames in it.
    fn process(&mut self, iq: &[u8]) -> Vec<Frame> {
        let lut = &self.lut;
        self.mag.extend(iq.as_chunks::<2>().0.iter().map(|s| lut[u16::from_le_bytes(*s) as usize]));
        self.stats.samples += (iq.len() / 2) as u64;

        let mag = std::mem::take(&mut self.mag);
        let mut frames = Vec::new();
        let mut j = 0;
        while j + FRAME_SAMPLES <= mag.len() {
            let window = &mag[j..j + FRAME_SAMPLES];
            if !looks_like_preamble(window) {
                j += 1;
                continue;
            }
            self.stats.candidates += 1;
            let time = (self.base + j as u64) as f64 / SAMPLE_RATE_HZ as f64;
            let best = (0..5)
                .filter_map(|phase| self.slice(window, phase, time))
                .max_by_key(|s| (!s.repaired, s.confidence));
            let Some(s) = best else {
                j += 1;
                continue;
            };
            if matches!(downlink_format(&s.bytes), 11 | 17 | 18) {
                self.known.insert(s.icao, time);
            }
            self.stats.frames += 1;
            self.stats.repaired += s.repaired as u64;
            let samples = (PREAMBLE_UNITS + s.len * 8 * BIT_UNITS) / 5;
            frames.push(Frame {
                icao: s.icao,
                bytes: s.bytes[..s.len].to_vec(),
                time: ((self.base + j as u64) as f64 + start_of(window, &s.bytes[..s.len])) / SAMPLE_RATE_HZ as f64,
                rssi_dbfs: rssi(&window[19..samples]),
            });
            j += samples;
        }
        self.base += j as u64;
        self.mag = mag;
        self.mag.drain(..j);
        let now = self.base as f64 / SAMPLE_RATE_HZ as f64;
        self.known.retain(|_, seen| now - *seen < ADDRESS_TTL_S);
        frames
    }

}

impl Demodulator {
    fn slice(&self, window: &[u16], phase: usize, time: f64) -> Option<Sliced> {
        let mut bytes = [0u8; 14];
        let mut confidence = 0i64;
        let mut len = 14;
        let mut byte = 0;
        while byte < len {
            for bit in 0..8 {
                let units = PREAMBLE_UNITS + phase + (byte * 8 + bit) * BIT_UNITS;
                let (at, weights) = (units / 5, &BIT_WEIGHTS[units % 5]);
                let d: i32 = (0..4).map(|k| window[at + k] as i32 * weights[k]).sum();
                bytes[byte] = bytes[byte] << 1 | (d > 0) as u8;
                confidence += d.unsigned_abs() as i64;
            }
            if byte == 0 {
                len = match downlink_format(&bytes) {
                    0 | 4 | 5 | 11 => 7,
                    16 | 17 | 18 | 20 | 21 => 14,
                    _ => return None,
                };
            }
            byte += 1;
        }
        let known = |icao: u32| self.known.get(&icao).is_some_and(|t| time - t < ADDRESS_TTL_S);
        let residual = crc_residual(&bytes[..len]);
        let mut repaired = false;
        let icao = match downlink_format(&bytes) {
            // The low bits of an all-call reply's parity may carry an interrogator code.
            11 if residual == 0 || (residual < 0x80 && known(clear_address(&bytes))) => {
                clear_address(&bytes)
            }
            11 => return None,
            df @ (17 | 18) => {
                // DF18 control fields 2-5 are ground-station relays, not direct aircraft reports.
                if df == 18 && !matches!(bytes[0] & 7, 0 | 1 | 6) {
                    return None;
                }
                if residual != 0 {
                    // Repairing weakens the checksum, so only do it for aircraft we already hear.
                    let bit = single_bit_error(residual)?;
                    bytes[bit / 8] ^= 0x80 >> (bit % 8);
                    if downlink_format(&bytes) != df || !known(clear_address(&bytes)) {
                        return None;
                    }
                    repaired = true;
                }
                clear_address(&bytes)
            }
            // Other replies hide the address in the parity: accept only known aircraft.
            _ if known(residual) => residual,
            _ => return None,
        };
        (icao != 0).then_some(Sliced { bytes, len, icao, repaired, confidence })
    }
}

/// Where a decoded frame really starts in its window, in samples. Other stations' times are compared
/// with this one's to locate aircraft, so it is found by matching every bit, not just the nearest alignment.
fn start_of(window: &[u16], bytes: &[u8]) -> f64 {
    // At `shift` fifths of a sample from the window's start.
    let score = |shift: i32| -> i64 {
        let start = (PREAMBLE_UNITS as i32 + shift) as usize;
        (0..bytes.len() * 8)
            .map(|bit| {
                let units = start + bit * BIT_UNITS;
                let (at, weights) = (units / 5, &BIT_WEIGHTS[units % 5]);
                let d: i64 = (0..4).map(|k| (window[at + k] as i32 * weights[k]) as i64).sum();
                if bytes[bit / 8] << (bit % 8) & 0x80 != 0 { d } else { -d }
            })
            .sum()
    };
    let best = (-4..=8).max_by_key(|&s| score(s)).unwrap_or(0);
    let [before, peak, after] = [best - 1, best, best + 1].map(|s| score(s) as f64);
    let bend = before - 2.0 * peak + after;
    let between = if bend < 0.0 { (0.5 * (before - after) / bend).clamp(-0.5, 0.5) } else { 0.0 };
    (best as f64 + between) / 5.0
}

/// Cheap test: the four preamble pulses must stand out from the gaps.
#[inline]
fn looks_like_preamble(m: &[u16]) -> bool {
    let sum = |idx: [usize; 8]| idx.iter().map(|&i| m[i] as u32).sum::<u32>();
    let pulses = sum([0, 1, 2, 3, 8, 9, 10, 11]);
    let gaps = sum([5, 6, 7, 13, 14, 15, 16, 17]);
    pulses * 2 > gaps * 3
}

/// Position of the flipped bit in a 112-bit frame, if one explains the residual.
fn single_bit_error(residual: u32) -> Option<usize> {
    use std::sync::LazyLock;
    static SYNDROMES: LazyLock<HashMap<u32, usize>> = LazyLock::new(|| {
        (0..112)
            .map(|bit| {
                let mut e = [0u8; 14];
                e[bit / 8] = 0x80 >> (bit % 8);
                (crc_residual(&e), bit)
            })
            .collect()
    });
    SYNDROMES.get(&residual).copied()
}

/// Exactly half the data portion is pulse, so peak power is about twice the mean.
fn rssi(mag: &[u16]) -> f32 {
    let power = mag.iter().map(|&m| (m as f64 / 32640.0).powi(2)).sum::<f64>() / mag.len() as f64;
    (10.0 * (2.0 * power).max(1e-9).log10()) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    const KLM: [u8; 14] =
        [0x8D, 0x48, 0x40, 0xD6, 0x20, 0x2C, 0xC3, 0x71, 0xC3, 0x2C, 0xE0, 0x57, 0x60, 0x98];

    /// Synthesises IQ for `frame` starting `offset` samples in, with pseudo-random noise.
    fn modulate(frame: &[u8], offset: f64, amplitude: f64, noise: f64) -> Vec<u8> {
        let on = |us: f64| {
            if us < 0.0 {
                return false;
            }
            if us < 8.0 {
                return [0.0, 1.0, 3.5, 4.5].iter().any(|&p| us >= p && us < p + 0.5);
            }
            let bit = (us - 8.0) as usize;
            bit < frame.len() * 8
                && (frame[bit / 8] >> (7 - bit % 8) & 1 == 1) == ((us - 8.0).fract() < 0.5)
        };
        let mut seed = 12345u32;
        let mut rand = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as f64 / u32::MAX as f64 * 2.0 - 1.0
        };
        (0..600)
            .flat_map(|n| {
                let level = (0..20)
                    .filter(|k| on((n as f64 + *k as f64 / 20.0 - offset) / 2.4))
                    .count() as f64
                    / 20.0
                    * amplitude;
                let angle = n as f64 * 0.7;
                [angle.cos(), angle.sin()]
                    .map(|c| (127.5 + level * c + noise * rand()).round().clamp(0.0, 255.0) as u8)
            })
            .collect()
    }

    #[test]
    fn decodes_at_every_alignment() {
        for step in 0..20 {
            let iq = modulate(&KLM, 50.0 + step as f64 / 20.0, 40.0, 4.0);
            let frames = Demodulator::new().process(&iq);
            assert_eq!(frames.len(), 1, "step {step}");
            assert_eq!(frames[0].bytes, KLM);
            assert_eq!(frames[0].icao, 0x4840D6);
        }
    }

    #[test]
    fn decodes_across_chunk_boundaries() {
        let iq = modulate(&KLM, 50.3, 40.0, 4.0);
        for split in (2..iq.len()).step_by(62) {
            let mut d = Demodulator::new();
            let mut n = d.process(&iq[..split & !1]).len();
            n += d.process(&iq[split & !1..]).len();
            assert_eq!(n, 1, "split {split}");
        }
    }

    #[test]
    fn skipping_a_gap_advances_time() {
        let iq = modulate(&KLM, 50.3, 40.0, 4.0);
        let mut d = Demodulator::new();
        let first = d.process(&iq)[0].time;
        d.skip(5.0);
        let gap = d.process(&iq)[0].time - first;
        assert!((gap - 5.0).abs() < 0.001, "{gap}");
    }

    /// MLAT compares arrival times between stations, and its server expects errors of about 500 ns
    /// from dongles. A steady offset does no harm.
    #[test]
    fn times_messages_to_a_fraction_of_a_sample() {
        for (amplitude, noise) in [(60.0, 2.0), (30.0, 6.0)] {
            let errors: Vec<f64> = (0..200)
                .filter_map(|k| {
                    let offset = 50.0 + k as f64 * 0.137;
                    let frames = Demodulator::new().process(&modulate(&KLM, offset, amplitude, noise));
                    Some((frames.first()?.time - offset / SAMPLE_RATE_HZ as f64) * 1e9)
                })
                .collect();
            let mean = errors.iter().sum::<f64>() / errors.len() as f64;
            let spread = (errors.iter().map(|e| (e - mean).powi(2)).sum::<f64>() / errors.len() as f64).sqrt();
            let worst = errors.iter().map(|e| (e - mean).abs()).fold(0.0, f64::max);
            println!("noise {noise}: {} decoded, typical error {spread:.0} ns, worst {worst:.0} ns", errors.len());
            assert!(errors.len() > 150 && spread < 60.0 && worst < 250.0, "typical {spread} ns, worst {worst} ns");
        }
    }

    #[test]
    fn repairs_one_bit_only_for_known_aircraft() {
        let mut bad = KLM;
        bad[6] ^= 0x10;
        let iq = modulate(&bad, 50.0, 40.0, 2.0);
        let mut d = Demodulator::new();
        assert!(d.process(&iq).is_empty());
        d.process(&modulate(&KLM, 50.0, 40.0, 2.0));
        let frames = d.process(&iq);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].bytes, KLM);
    }

    #[test]
    fn noise_yields_nothing() {
        let noise = modulate(&[], 1e9, 0.0, 30.0);
        let mut d = Demodulator::new();
        assert!((0..500).all(|_| d.process(&noise).is_empty()));
    }
}
