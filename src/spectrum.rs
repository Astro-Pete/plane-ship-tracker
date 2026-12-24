//! Measures the spectrum of what is being received, for the page's signal display.

use std::collections::VecDeque;
use std::f32::consts::TAU;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::receiver::Demodulate;

/// Points across the display.
pub const BINS: usize = 512;
const ROWS_PER_S: u32 = 10;
const KEPT_ROWS: usize = 40;
/// Nothing is measured unless a page has asked this recently.
const WATCHED_FOR: Duration = Duration::from_secs(4);

/// A tenth of a second. Levels are in half decibels above -120 dBFS.
struct Row {
    average: Vec<u8>,
    peak: Vec<u8>,
    /// Typical level of the average, which is the noise.
    floor_db: f32,
    /// How far the strongest signal stood out.
    above_db: f32,
    /// Share of samples at the limit of the dongle's range.
    clipped: f32,
}

/// Passes measurements from the receiving thread to the page.
pub struct Monitor {
    centre_hz: u32,
    span_hz: u32,
    shared: Mutex<Shared>,
}

#[derive(Default)]
struct Shared {
    rows: VecDeque<Row>,
    /// How many rows there have ever been.
    count: u64,
    watched: Option<Instant>,
    measured: Option<Instant>,
}

impl Monitor {
    pub fn new(centre_hz: u32, sample_rate_hz: u32, fft_size: usize) -> Self {
        let span_hz = (sample_rate_hz as u64 * BINS as u64 / fft_size as u64) as u32;
        Self { centre_hz, span_hz, shared: Mutex::default() }
    }

    fn is_watched(&self) -> bool {
        self.shared.lock().unwrap().watched.is_some_and(|t| t.elapsed() < WATCHED_FOR)
    }

    fn add(&self, row: Row) {
        let mut s = self.shared.lock().unwrap();
        s.rows.push_back(row);
        if s.rows.len() > KEPT_ROWS {
            s.rows.pop_front();
        }
        s.count += 1;
        s.measured = Some(Instant::now());
    }

    /// The last second in brief, or null if nothing is being received.
    pub fn summary(&self) -> Value {
        let mut s = self.shared.lock().unwrap();
        s.watched = Some(Instant::now());
        if s.measured.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
            return Value::Null;
        }
        let recent = || s.rows.iter().rev().take(ROWS_PER_S as usize);
        let count = recent().count() as f32;
        json!({
            "floor_db": recent().map(|r| r.floor_db).sum::<f32>() / count,
            "above_db": recent().map(|r| r.above_db).fold(0.0, f32::max),
            "clipped": recent().map(|r| r.clipped).sum::<f32>() / count,
        })
    }

    /// Rows after the given one, oldest first, as hexadecimal.
    pub fn rows_after(&self, after: u64) -> Value {
        let summary = self.summary();
        let s = self.shared.lock().unwrap();
        // A higher number than there are comes from before the app restarted.
        let new = if after > s.count { s.count } else { s.count - after };
        let hex = |row: &[u8]| row.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let skip = s.rows.len().saturating_sub(new as usize);
        let rows: Vec<Value> = s.rows.iter().skip(skip).map(|r| json!([hex(&r.average), hex(&r.peak)])).collect();
        json!({ "count": s.count, "centre_hz": self.centre_hz, "span_hz": self.span_hz, "summary": summary, "rows": rows })
    }
}

/// A decoder whose samples are also measured.
pub struct Watched<D> {
    decoder: D,
    analyser: Analyser,
    monitor: Arc<Monitor>,
}

impl<D> Watched<D> {
    pub fn new(decoder: D, monitor: Arc<Monitor>, sample_rate_hz: u32, fft_size: usize) -> Self {
        Self { decoder, analyser: Analyser::new(sample_rate_hz, fft_size), monitor }
    }
}

impl<D: Demodulate> Demodulate for Watched<D> {
    type Frame = D::Frame;
    type Stats = D::Stats;

    fn process(&mut self, iq: &[u8]) -> Vec<D::Frame> {
        if self.monitor.is_watched() {
            self.analyser.process(iq, |row| self.monitor.add(row));
        }
        self.decoder.process(iq)
    }

    fn skip(&mut self, seconds: f64) {
        self.analyser.restart();
        self.decoder.skip(seconds);
    }

    fn now(&self) -> f64 {
        self.decoder.now()
    }

    fn stats(&self) -> D::Stats {
        self.decoder.stats()
    }
}

struct Analyser {
    window: Vec<f32>,
    /// Cosine and sine for each step round the circle.
    turns: Vec<(f32, f32)>,
    /// Converts summed power to a share of full scale.
    scale: f32,
    blocks_per_row: u32,
    blocks: u32,
    sum: Vec<f32>,
    peak: Vec<f32>,
    clipped: usize,
}

impl Analyser {
    fn new(sample_rate_hz: u32, size: usize) -> Self {
        assert!(size.is_power_of_two() && size >= BINS);
        let window: Vec<f32> = (0..size).map(|i| 0.5 - 0.5 * (TAU * i as f32 / size as f32).cos()).collect();
        let total: f32 = window.iter().sum();
        Self {
            turns: (0..size / 2).map(|i| (TAU * i as f32 / size as f32).sin_cos()).map(|(s, c)| (c, -s)).collect(),
            scale: 1.0 / (total * total),
            blocks_per_row: (sample_rate_hz / ROWS_PER_S / size as u32).max(1),
            blocks: 0,
            sum: vec![0.0; BINS],
            peak: vec![0.0; BINS],
            clipped: 0,
            window,
        }
    }

    fn restart(&mut self) {
        self.blocks = 0;
        self.clipped = 0;
        self.sum.fill(0.0);
        self.peak.fill(0.0);
    }

    fn process(&mut self, iq: &[u8], mut finished: impl FnMut(Row)) {
        let size = self.window.len();
        let mut points = vec![(0.0f32, 0.0f32); size];
        // Every sample is used, as an aircraft's message lasts only a ten-thousandth of a second.
        for block in iq.chunks_exact(size * 2) {
            let bits = size.trailing_zeros();
            for (i, pair) in block.as_chunks::<2>().0.iter().enumerate() {
                let level = |b: u8| (b as f32 - 127.5) / 127.5 * self.window[i];
                points[i.reverse_bits() >> (usize::BITS - bits)] = (level(pair[0]), level(pair[1]));
                self.clipped += pair.iter().any(|b| matches!(b, 0 | 255)) as usize;
            }
            self.transform(&mut points);
            for bin in 0..BINS {
                // The middle of the band comes first in the transform, then wraps round.
                let (re, im) = points[(size + bin - BINS / 2) % size];
                let power = re * re + im * im;
                self.sum[bin] += power;
                self.peak[bin] = self.peak[bin].max(power);
            }
            self.blocks += 1;
            if self.blocks == self.blocks_per_row {
                finished(self.row());
                self.restart();
            }
        }
    }

    /// Fast Fourier transform of points already in bit-reversed order.
    fn transform(&self, points: &mut [(f32, f32)]) {
        let mut half = 1;
        while half < points.len() {
            let step = points.len() / 2 / half;
            for group in points.chunks_exact_mut(half * 2) {
                let (low, high) = group.split_at_mut(half);
                for (i, (a, b)) in low.iter_mut().zip(high).enumerate() {
                    let (c, s) = self.turns[i * step];
                    let t = (b.0 * c - b.1 * s, b.0 * s + b.1 * c);
                    *b = (a.0 - t.0, a.1 - t.1);
                    *a = (a.0 + t.0, a.1 + t.1);
                }
            }
            half *= 2;
        }
    }

    fn row(&self) -> Row {
        let db = |power: f32| 10.0 * (power * self.scale).max(1e-12).log10();
        let average: Vec<f32> = self.sum.iter().map(|p| db(p / self.blocks as f32)).collect();
        let peak: Vec<f32> = self.peak.iter().map(|p| db(*p)).collect();
        let median = |levels: &[f32]| {
            let mut sorted = levels.to_vec();
            sorted.sort_by(f32::total_cmp);
            sorted[sorted.len() / 2]
        };
        // Dongles often have a false signal exactly in the middle.
        let away = |(bin, level): (usize, &f32)| (bin.abs_diff(BINS / 2) > 2).then_some(*level);
        let strongest = peak.iter().enumerate().filter_map(away).fold(f32::MIN, f32::max);
        let bytes = |levels: &[f32]| levels.iter().map(|l| ((l + 120.0) * 2.0).round() as u8).collect();
        Row {
            floor_db: median(&average),
            above_db: strongest - median(&peak),
            clipped: self.clipped as f32 / (self.blocks as usize * self.window.len()) as f32,
            average: bytes(&average),
            peak: bytes(&peak),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 2_400_000;

    /// A steady tone, as the dongle would send it.
    fn tone(offset_hz: f32, amplitude: f32, samples: usize) -> Vec<u8> {
        let byte = |v: f32| (127.5 + 127.5 * amplitude * v).round() as u8;
        let angle = |i: usize| TAU * (offset_hz * i as f32 / RATE as f32).fract();
        (0..samples).flat_map(|i| [byte(angle(i).cos()), byte(angle(i).sin())]).collect()
    }

    #[test]
    fn finds_a_tone_at_the_right_place_and_level() {
        for size in [512, 2048] {
            let mut rows = Vec::new();
            // A quarter of the way up from the middle of what is shown.
            let offset = RATE as f32 / size as f32 * 128.0;
            Analyser::new(RATE, size).process(&tone(offset, 0.5, 250_000), |r| rows.push(r));
            assert_eq!(rows.len(), 1);
            let r = &rows[0];
            let strongest = (0..BINS).max_by_key(|&i| r.average[i]).unwrap();
            assert_eq!(strongest, BINS / 2 + 128);
            // Half amplitude is 6 dB below full scale.
            assert_eq!((r.average[strongest], r.peak[strongest]), (228, 228));
            assert!(r.above_db > 40.0 && r.clipped == 0.0, "{}", r.above_db);
        }
    }

    #[test]
    fn notices_overload() {
        let mut rows = Vec::new();
        Analyser::new(RATE, 512).process(&tone(100_000.0, 1.0, 250_000), |r| rows.push(r));
        assert!(rows[0].clipped > 0.02, "{}", rows[0].clipped);
    }

    #[test]
    fn hands_over_only_new_rows() {
        let monitor = Monitor::new(1_090_000_000, RATE, 512);
        assert!(monitor.summary().is_null() && monitor.is_watched());
        let mut analyser = Analyser::new(RATE, 512);
        analyser.process(&tone(100_000.0, 0.5, 750_000), |r| monitor.add(r));
        let sent = |after| {
            let v = monitor.rows_after(after);
            (v["count"].as_u64().unwrap(), v["rows"].as_array().unwrap().len())
        };
        assert_eq!((sent(0), sent(2), sent(3), sent(99)), ((3, 3), (3, 1), (3, 0), (3, 3)));
        let v = monitor.rows_after(2);
        assert_eq!((v["rows"][0][0].as_str().unwrap().len(), v["span_hz"].as_u64()), (BINS * 2, Some(2_400_000)));
        assert!(v["summary"]["above_db"].as_f64().unwrap() > 40.0);
    }
}
