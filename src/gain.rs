//! The dongle's gain for one kind of reception: set by hand, or adjusted to suit the signal.

use std::sync::Mutex;

use crate::settings::GainChoice;

/// Share of samples at the limit of the dongle's range that calls for less gain.
const OVERLOADED: f32 = 0.005;
/// Below this the signal is clean enough to consider more gain.
const CLEAN: f32 = 0.0005;
/// Gain is only raised if the signal would stay below this, in dB of full scale. Steady noise
/// at this level is never cut off, yet is far above the dongle's own rounding errors.
const COMFORTABLE_DB: f32 = -10.0;
/// Seconds of clean signal before raising the gain: just after overloading, and otherwise.
const CAUTIOUS: u32 = 60;
const KEEN: u32 = 1;

/// Shared by the page and the receiving thread. Gains are in tenths of a decibel.
#[derive(Debug)]
pub struct GainControl(Mutex<State>);

#[derive(Debug)]
struct State {
    auto: bool,
    wanted: i32,
    /// What the tuner offers, lowest first. Empty until a dongle has been opened.
    steps: Vec<i32>,
    samples: u32,
    clipped: u32,
    power: f64,
    clean_s: u32,
    patience_s: u32,
}

impl State {
    fn restart(&mut self) {
        (self.samples, self.clipped, self.power) = (0, 0, 0.0);
    }

    fn nearest(&self, gain: i32) -> usize {
        (0..self.steps.len()).min_by_key(|&i| (self.steps[i] - gain).abs()).unwrap_or(0)
    }

    fn settle(&mut self) {
        if !self.steps.is_empty() {
            self.wanted = self.steps[self.nearest(self.wanted)];
        }
    }

    /// Considers a second's worth of signal.
    fn adjust(&mut self, clipped: f32, level_db: f32) {
        let at = self.nearest(self.wanted);
        if clipped > OVERLOADED {
            self.wanted = self.steps[at.saturating_sub(if clipped > 0.05 { 3 } else { 1 })];
            (self.clean_s, self.patience_s) = (0, CAUTIOUS);
            return;
        }
        self.clean_s = if clipped < CLEAN { self.clean_s + 1 } else { 0 };
        let Some(next) = self.steps.get(at + 1).copied() else { return };
        let raised_db = level_db + (next - self.steps[at]) as f32 / 10.0;
        if self.clean_s >= self.patience_s && raised_db < COMFORTABLE_DB {
            self.wanted = next;
            (self.clean_s, self.patience_s) = (0, KEEN);
        }
    }
}

impl GainControl {
    pub fn new(choice: GainChoice) -> Self {
        let wanted = (choice.db * 10.0).round() as i32;
        Self(Mutex::new(State {
            auto: choice.auto,
            wanted,
            steps: Vec::new(),
            samples: 0,
            clipped: 0,
            power: 0.0,
            clean_s: 0,
            patience_s: KEEN,
        }))
    }

    /// Automatic adjustment carries on from the present gain.
    pub fn choose(&self, auto: bool, db: Option<f32>) {
        let mut s = self.0.lock().unwrap();
        s.auto = auto;
        if let Some(db) = db {
            s.wanted = (db * 10.0).round() as i32;
            s.settle();
        }
        (s.clean_s, s.patience_s) = (0, KEEN);
        s.restart();
    }

    pub fn choice(&self) -> GainChoice {
        let s = self.0.lock().unwrap();
        GainChoice { auto: s.auto, db: s.wanted as f32 / 10.0 }
    }

    /// In decibels.
    pub fn steps(&self) -> Vec<f32> {
        self.0.lock().unwrap().steps.iter().map(|g| *g as f32 / 10.0).collect()
    }

    /// Called when a dongle is opened or changes band. Returns the gain to use.
    pub fn begin(&self, steps: &[i32]) -> i32 {
        let mut s = self.0.lock().unwrap();
        s.steps = steps.to_vec();
        s.steps.sort_unstable();
        s.settle();
        s.restart();
        s.wanted
    }

    /// Takes account of some samples received at the wanted gain. Returns the gain to use next.
    pub fn measure(&self, iq: &[u8], sample_rate_hz: u32) -> i32 {
        let mut s = self.0.lock().unwrap();
        if !s.auto || s.steps.is_empty() {
            return s.wanted;
        }
        let (mut clipped, mut power) = (0, 0u64);
        for [i, q] in iq.as_chunks::<2>().0 {
            clipped += (matches!(i, 0 | 255) | matches!(q, 0 | 255)) as u32;
            // Twice the distance from the middle, which is 127.5.
            let square = |b: u8| (2 * b as i32 - 255).pow(2) as u64;
            power += square(*i) + square(*q);
        }
        s.samples += (iq.len() / 2) as u32;
        s.clipped += clipped;
        s.power += power as f64 / 255f64.powi(2);
        if s.samples >= sample_rate_hz {
            let count = s.samples as f64;
            let level_db = 10.0 * (s.power / count).max(1e-12).log10();
            let share = s.clipped as f64 / count;
            s.adjust(share as f32, level_db as f32);
            s.restart();
        }
        s.wanted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEPS: [i32; 29] = [
        0, 9, 14, 27, 37, 77, 87, 125, 144, 157, 166, 197, 207, 229, 254, 280, 297, 328, 338, 364, 372, 386, 402, 421,
        434, 439, 445, 480, 496,
    ];
    const RATE: u32 = 50_000;

    /// A second of noise that has the given level at maximum gain, received at the present gain.
    fn listen(control: &GainControl, level_at_max_db: f32, seed: &mut u32) -> f32 {
        let gain = control.choice().db;
        let size = 10f32.powf((level_at_max_db + gain - 49.6) / 20.0) / 2f32.sqrt() * 127.5;
        let mut random = || {
            *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (*seed >> 8) as f32 / (1 << 24) as f32 - 0.5
        };
        // Twelve even random numbers add up to nearly normal noise.
        let iq: Vec<u8> =
            (0..RATE * 2).map(|_| ((0..12).map(|_| random()).sum::<f32>() * size + 127.5).round() as u8).collect();
        control.measure(&iq, RATE);
        gain
    }

    fn settled(control: &GainControl, level_at_max_db: f32) -> f32 {
        let mut seed = 1;
        for _ in 0..200 {
            listen(control, level_at_max_db, &mut seed);
        }
        let last: Vec<f32> = (0..150).map(|_| listen(control, level_at_max_db, &mut seed)).collect();
        assert!(last.iter().all(|g| *g == last[0]), "still changing: {last:?}");
        last[0]
    }

    #[test]
    fn automatic_gain_settles_below_overload() {
        let control = GainControl::new(GainChoice { auto: true, db: 49.6 });
        assert_eq!(control.begin(&STEPS), 496);
        // As noisy as the ship band was at maximum gain.
        let gain = settled(&control, -4.6);
        assert!((38.0..48.1).contains(&gain), "{gain}");
        // Far too strong, then quiet again.
        let low = settled(&control, 12.0);
        assert!(low < gain - 10.0, "{low}");
        assert_eq!(settled(&control, -30.0), 49.6);
    }

    #[test]
    fn manual_gain_stays_put() {
        let control = GainControl::new(GainChoice { auto: false, db: 30.0 });
        assert_eq!(control.begin(&STEPS), 297);
        assert_eq!(settled(&control, 12.0), 29.7);
        control.choose(false, Some(41.0));
        assert_eq!(control.choice(), GainChoice { auto: false, db: 40.2 });
        control.choose(true, None);
        assert_eq!(control.choice().db, 40.2);
        assert_eq!(settled(&control, -30.0), 49.6);
    }
}
