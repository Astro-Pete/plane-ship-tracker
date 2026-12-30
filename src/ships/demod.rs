//! Recovers AIS frames from 1.536 MS/s IQ samples centred on 162 MHz.
//!
//! AIS is 9600 baud GMSK. Each channel is shifted to zero, filtered and reduced to
//! 48 kS/s (five samples per symbol). Rather than tracking timing and frequency, every
//! combination of five sample timings and several frequency offsets is decoded in
//! parallel; the checksum picks out those that worked.

use std::collections::VecDeque;
use std::f32::consts::TAU;

use super::SAMPLE_RATE_HZ;
use crate::receiver::Demodulate;

const FIRST_DECIMATION: usize = 8;
const SECOND_DECIMATION: usize = 4;
const MIDDLE_RATE_HZ: usize = SAMPLE_RATE_HZ as usize / FIRST_DECIMATION;
const SAMPLES_PER_SYMBOL: usize = 5;
const SYMBOL_RATE_HZ: f32 = 9600.0;
const CHANNEL_OFFSET_HZ: f32 = 25_000.0;
/// Transmitters may be 500 Hz off, and the dongle adds a little.
const OFFSETS_HZ: [f32; 9] = [-600.0, -450.0, -300.0, -150.0, 0.0, 150.0, 300.0, 450.0, 600.0];
/// Five-slot messages are the longest allowed: 1008 data bits plus checksum.
const MAX_FRAME_BITS: usize = 1024;
const MIN_FRAME_BITS: usize = 72 + 16;
/// Identical frames this close together are one transmission decoded more than once.
const DUPLICATE_S: f64 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Complex {
    re: f32,
    im: f32,
}

impl Complex {
    fn turn(angle: f32) -> Self {
        let (im, re) = angle.sin_cos();
        Self { re, im }
    }

    fn times(self, o: Self) -> Self {
        Self { re: self.re * o.re - self.im * o.im, im: self.re * o.im + self.im * o.re }
    }

    fn power(self) -> f32 {
        self.re * self.re + self.im * self.im
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    /// 161.975 MHz
    A,
    /// 162.025 MHz
    B,
}

/// A frame whose checksum is correct.
#[derive(Debug, Clone)]
pub struct Frame {
    pub channel: Channel,
    pub bytes: Vec<u8>,
    /// Seconds since the start of the sample stream.
    pub time: f64,
    /// Signal strength relative to full scale.
    pub rssi_dbfs: f32,
}

/// Low-pass filter that keeps every `step`th output.
struct Decimator {
    taps: Vec<f32>,
    step: usize,
    pending: Vec<Complex>,
}

impl Decimator {
    fn new(length: usize, cutoff: f32, step: usize) -> Self {
        let middle = (length - 1) as f32 / 2.0;
        let mut taps: Vec<f32> = (0..length)
            .map(|i| {
                let x = i as f32 - middle;
                let sinc = if x == 0.0 { 2.0 * cutoff } else { (TAU * cutoff * x).sin() / (std::f32::consts::PI * x) };
                sinc * (0.54 - 0.46 * (TAU * i as f32 / (length - 1) as f32).cos())
            })
            .collect();
        let sum: f32 = taps.iter().sum();
        taps.iter_mut().for_each(|t| *t /= sum);
        Self { taps, step, pending: Vec::new() }
    }

    fn process(&mut self, input: impl Iterator<Item = Complex>) -> Vec<Complex> {
        self.pending.extend(input);
        let count = (self.pending.len() + self.step).saturating_sub(self.taps.len()) / self.step;
        let output = (0..count)
            .map(|k| {
                let window = &self.pending[k * self.step..][..self.taps.len()];
                window.iter().zip(&self.taps).fold(Complex::default(), |sum, (x, t)| Complex {
                    re: sum.re + x.re * t,
                    im: sum.im + x.im * t,
                })
            })
            .collect();
        self.pending.drain(..count * self.step);
        output
    }
}

/// Decodes one timing and frequency guess.
///
/// With its steady quarter-turn per symbol removed, GMSK looks like two-phase keying,
/// where the sign flips for one frequency and holds for the other. The carrier phase is
/// followed by averaging recent symbols with their signs taken out.
struct SymbolDecoder {
    angle: f32,
    turn: f32,
    carrier: Complex,
    sign: bool,
    held: bool,
    framer: Framer,
}

impl SymbolDecoder {
    fn new(offset_hz: f32) -> Self {
        Self {
            angle: 0.0,
            turn: TAU / 4.0 + TAU * offset_hz / SYMBOL_RATE_HZ,
            carrier: Complex::default(),
            sign: false,
            held: false,
            framer: Framer::default(),
        }
    }

    fn push(&mut self, sample: Complex) -> Option<(Vec<u8>, f32)> {
        self.angle = (self.angle + self.turn) % TAU;
        let s = sample.times(Complex::turn(-self.angle));
        let sign = s.re * self.carrier.re + s.im * self.carrier.im > 0.0;
        let unsigned = if sign { s } else { Complex { re: -s.re, im: -s.im } };
        const MEMORY: f32 = 0.88;
        self.carrier = Complex {
            re: self.carrier.re * MEMORY + unsigned.re,
            im: self.carrier.im * MEMORY + unsigned.im,
        };
        let held = sign == self.sign;
        // NRZI: a one keeps the frequency, a zero changes it.
        let bit = held == self.held;
        self.sign = sign;
        self.held = held;
        self.framer.push(bit, sample.power())
    }
}

/// HDLC framing: finds flags, removes stuffed bits and checks the checksum.
#[derive(Default)]
struct Framer {
    bits: Vec<bool>,
    ones: u32,
    in_frame: bool,
    power: f32,
}

impl Framer {
    /// Returns the frame's bytes and mean power when one completes.
    fn push(&mut self, bit: bool, power: f32) -> Option<(Vec<u8>, f32)> {
        if bit {
            self.ones += 1;
            if self.ones > 6 {
                self.in_frame = false;
            }
        } else {
            let ones = std::mem::take(&mut self.ones);
            if ones == 6 {
                // A flag. Its first seven bits have already been added to the frame.
                let frame = self.finish();
                self.bits.clear();
                self.power = 0.0;
                self.in_frame = true;
                return frame;
            }
            if ones == 5 {
                return None; // Stuffed bit.
            }
        }
        if self.in_frame {
            self.bits.push(bit);
            self.power += power;
            self.in_frame = self.bits.len() <= MAX_FRAME_BITS + 7;
        }
        None
    }

    fn finish(&self) -> Option<(Vec<u8>, f32)> {
        let length = self.bits.len().checked_sub(7)?;
        if !self.in_frame || length < MIN_FRAME_BITS || !length.is_multiple_of(8) {
            return None;
        }
        // Bytes are sent least significant bit first.
        let mut bytes: Vec<u8> = self.bits[..length]
            .chunks(8)
            .map(|b| b.iter().rev().fold(0, |v, &bit| v << 1 | bit as u8))
            .collect();
        if crc(&bytes) != 0xF0B8 {
            return None;
        }
        bytes.truncate(bytes.len() - 2);
        Some((bytes, self.power / self.bits.len() as f32))
    }
}

/// CRC-16/X.25 without the final inversion; a frame including its checksum gives 0xF0B8.
fn crc(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0xFFFF, |crc, &b| {
        (0..8).fold(crc ^ b as u16, |c, _| if c & 1 == 1 { c >> 1 ^ 0x8408 } else { c >> 1 })
    })
}

struct ChannelReceiver {
    channel: Channel,
    /// One full cycle of the frequency shift.
    shift: Vec<Complex>,
    shift_at: usize,
    filter: Decimator,
    decoders: Vec<[SymbolDecoder; OFFSETS_HZ.len()]>,
    timing: usize,
}

impl ChannelReceiver {
    fn new(channel: Channel) -> Self {
        let offset = if channel == Channel::A { -CHANNEL_OFFSET_HZ } else { CHANNEL_OFFSET_HZ };
        // 25 kHz repeats every 192 samples at 192 kS/s.
        let cycle = 192;
        let shift = (0..cycle)
            .map(|i| Complex::turn(-TAU * ((offset * i as f32 / MIDDLE_RATE_HZ as f32) % 1.0)))
            .collect();
        Self {
            channel,
            shift,
            shift_at: 0,
            filter: Decimator::new(97, 5500.0 / MIDDLE_RATE_HZ as f32, SECOND_DECIMATION),
            decoders: (0..SAMPLES_PER_SYMBOL).map(|_| OFFSETS_HZ.map(SymbolDecoder::new)).collect(),
            timing: 0,
        }
    }

    /// Calls `found` with each frame and its position in 48 kS/s samples.
    fn process(&mut self, input: &[Complex], mut found: impl FnMut(Channel, usize, Vec<u8>, f32)) {
        let (shift, at) = (&self.shift, self.shift_at);
        let shifted = input.iter().enumerate().map(|(i, s)| s.times(shift[(at + i) % shift.len()]));
        let samples = self.filter.process(shifted);
        self.shift_at = (at + input.len()) % self.shift.len();
        for (i, s) in samples.into_iter().enumerate() {
            for decoder in &mut self.decoders[self.timing] {
                if let Some((bytes, power)) = decoder.push(s) {
                    found(self.channel, i, bytes, power);
                }
            }
            self.timing = (self.timing + 1) % SAMPLES_PER_SYMBOL;
        }
    }
}

pub struct Demodulator {
    first: Decimator,
    channels: [ChannelReceiver; 2],
    recent: VecDeque<(f64, Vec<u8>)>,
    samples: u64,
}

impl Default for Demodulator {
    fn default() -> Self {
        Self::new()
    }
}

impl Demodulator {
    pub fn new() -> Self {
        Self {
            first: Decimator::new(49, 80_000.0 / SAMPLE_RATE_HZ as f32, FIRST_DECIMATION),
            channels: [Channel::A, Channel::B].map(ChannelReceiver::new),
            recent: VecDeque::new(),
            samples: 0,
        }
    }

}

impl Demodulate for Demodulator {
    type Frame = Frame;
    type Stats = ();

    fn now(&self) -> f64 {
        self.samples as f64 / SAMPLE_RATE_HZ as f64
    }

    fn skip(&mut self, seconds: f64) {
        self.samples += (seconds * SAMPLE_RATE_HZ as f64).round() as u64;
    }

    fn stats(&self) {}

    /// Consumes interleaved 8-bit IQ and returns the valid frames in it.
    fn process(&mut self, iq: &[u8]) -> Vec<Frame> {
        let start = self.now();
        let level = |b: u8| (b as f32 - 127.5) / 127.5;
        let input = iq.as_chunks::<2>().0.iter().map(|&[i, q]| Complex { re: level(i), im: level(q) });
        let middle = self.first.process(input);
        self.samples += (iq.len() / 2) as u64;

        let mut frames = Vec::new();
        let recent = &mut self.recent;
        for channel in &mut self.channels {
            channel.process(&middle, |channel, at, bytes, power| {
                let time = start + at as f64 / (SYMBOL_RATE_HZ as f64 * SAMPLES_PER_SYMBOL as f64);
                if recent.iter().any(|(t, b)| (time - t).abs() < DUPLICATE_S && *b == bytes) {
                    return;
                }
                recent.push_back((time, bytes.clone()));
                let rssi_dbfs = 10.0 * power.max(1e-12).log10();
                frames.push(Frame { channel, bytes, time, rssi_dbfs });
            });
        }
        let now = self.now();
        self.recent.retain(|(t, _)| now - t < 2.0 * DUPLICATE_S);
        frames.sort_by(|a, b| a.time.total_cmp(&b.time));
        frames
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MESSAGE: [u8; 21] = [
        0x04, 0x71, 0xDB, 0x86, 0x85, 0x00, 0x00, 0x15, 0xCF, 0xF1, 0x5E, 0x81, 0xBC, 0x18, 0x91, 0x01, 0xFE, 0x5A,
        0x9E, 0x02, 0x46,
    ];

    /// Bits as transmitted: training, flag, stuffed data and checksum, flag.
    fn line_bits(message: &[u8]) -> Vec<bool> {
        let mut data = message.to_vec();
        data.extend((!crc(message)).to_le_bytes());
        let flag = [false, true, true, true, true, true, true, false];
        let mut bits: Vec<bool> = (0..24).map(|i| i % 2 == 1).collect();
        bits.extend(flag);
        let mut ones = 0;
        for bit in data.iter().flat_map(|b| (0..8).map(move |i| b >> i & 1 == 1)) {
            bits.push(bit);
            ones = if bit { ones + 1 } else { 0 };
            if ones == 5 {
                bits.push(false);
                ones = 0;
            }
        }
        bits.extend(flag);
        bits.extend([false; 8]);
        bits
    }

    /// GMSK (BT 0.4) at `carrier` Hz from the centre, with noise either side and throughout.
    fn transmit(message: &[u8], carrier: f32, amplitude: f32, noise: f32, delay: usize, seed: u32) -> Vec<u8> {
        let per_symbol = SAMPLE_RATE_HZ as usize / 9600;
        let mut level = 1.0f32;
        let mut frequency: Vec<f32> = vec![];
        for bit in line_bits(message) {
            level = if bit { level } else { -level };
            frequency.extend(std::iter::repeat_n(level, per_symbol));
        }
        let sigma = (2f32.ln()).sqrt() / (TAU * 0.4) * per_symbol as f32;
        let gauss: Vec<f32> =
            (-(per_symbol as i32)..=per_symbol as i32).map(|x| (-(x as f32 / sigma).powi(2) / 2.0).exp()).collect();
        let sum: f32 = gauss.iter().sum();
        let smooth: Vec<f32> =
            frequency.windows(gauss.len()).map(|w| w.iter().zip(&gauss).map(|(a, b)| a * b).sum::<f32>() / sum).collect();

        let mut state = seed;
        let mut uniform = move || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state as f32 / u32::MAX as f32).max(1e-9)
        };
        let mut phase = 0.0f32;
        let tail = 20_000;
        (0..delay + smooth.len() + tail)
            .flat_map(|n| {
                let on = n.checked_sub(delay).and_then(|i| smooth.get(i));
                phase = (phase + TAU * (carrier + on.unwrap_or(&0.0) * 2400.0) / SAMPLE_RATE_HZ as f32) % TAU;
                let a = if on.is_some() { amplitude } else { 0.0 };
                let r = noise * (-2.0 * uniform().ln()).sqrt();
                let t = TAU * uniform();
                [a * phase.cos() + r * t.cos(), a * phase.sin() + r * t.sin()]
                    .map(|v| (127.5 + v).round().clamp(0.0, 255.0) as u8)
            })
            .collect()
    }

    #[test]
    fn decodes_both_channels_at_any_timing_and_offset() {
        for (n, offset) in [-600.0, -370.0, -75.0, 0.0, 220.0, 525.0].into_iter().enumerate() {
            for (channel, centre) in [(Channel::A, -25_000.0), (Channel::B, 25_000.0)] {
                let iq = transmit(&MESSAGE, centre + offset, 20.0, 10.0, 5000 + n * 37, 7 + n as u32);
                let frames = Demodulator::new().process(&iq);
                assert_eq!(frames.len(), 1, "{channel:?} {offset}");
                assert_eq!((frames[0].channel, &frames[0].bytes[..]), (channel, &MESSAGE[..]));
            }
        }
    }

    #[test]
    fn decodes_across_chunk_boundaries() {
        let iq = transmit(&MESSAGE, 25_000.0, 30.0, 5.0, 3000, 3);
        for size in [2, 510, 4096, 30_002] {
            let mut d = Demodulator::new();
            let frames: Vec<Frame> = iq.chunks(size).flat_map(|c| d.process(c)).collect();
            assert_eq!(frames.len(), 1, "chunks of {size}");
        }
    }

    /// Guards sensitivity: about 11 dB signal to noise in the 9.6 kHz symbol bandwidth.
    #[test]
    fn decodes_most_weak_signals() {
        let (amplitude, noise) = (6.0f32, 15.0f32);
        let snr = 10.0 * (amplitude.powi(2) / (2.0 * noise.powi(2)) * SAMPLE_RATE_HZ as f32 / 9600.0).log10();
        let good = (0..40)
            .filter(|&n| {
                let iq = transmit(&MESSAGE, 25_100.0, amplitude, noise, 4000 + n as usize * 13, 100 + n);
                Demodulator::new().process(&iq).len() == 1
            })
            .count();
        println!("{good}/40 at {snr:.1} dB");
        assert!(good >= 34, "{good}/40 at {snr:.1} dB");
    }

    #[test]
    fn checksum_matches_the_standard_example() {
        assert_eq!(!crc(b"123456789"), 0x906E);
    }
}
