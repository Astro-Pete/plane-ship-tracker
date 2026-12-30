//! Sample sources: RTL-SDR dongles, or a recording made with `--record`.

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use rtl_sdr_rs::{AsyncReadEvent, AsyncReadHandle, DeviceDescriptor, RtlSdr, TunerGain};

use crate::gain::GainControl;
use crate::log::note;

const CHUNK_BYTES: usize = 128 * 1024;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Gain {
    Auto,
    Max,
    Db(f32),
}

impl std::str::FromStr for Gain {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s.to_ascii_lowercase().as_str() {
            "auto" => Ok(Gain::Auto),
            "max" => Ok(Gain::Max),
            s => s.parse().map(Gain::Db).map_err(|_| "use auto, max, or a value in dB".into()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Tuning {
    pub frequency_hz: u32,
    pub sample_rate_hz: u32,
    pub gain: Gain,
    /// Used in place of `gain` if present, and can change while receiving.
    pub control: Option<Arc<GainControl>>,
    pub ppm: i32,
}

pub fn list_devices() -> Result<Vec<DeviceDescriptor>> {
    RtlSdr::list_devices().map_err(|e| anyhow!("could not list USB devices: {e}"))
}

/// Dongles with a name for each: its serial number, plus a count if several share one.
pub fn list_keyed() -> Result<Vec<(String, DeviceDescriptor)>> {
    Ok(keyed(list_devices()?))
}

fn keyed(devices: Vec<DeviceDescriptor>) -> Vec<(String, DeviceDescriptor)> {
    let serials: Vec<String> = devices.iter().map(|d| d.serial.clone()).collect();
    let key = |(i, d): (usize, DeviceDescriptor)| {
        let name = if d.serial.is_empty() { "no serial number" } else { &d.serial };
        match serials[..i].iter().filter(|s| **s == d.serial).count() {
            0 => (name.to_string(), d),
            n => (format!("{name} #{}", n + 1), d),
        }
    };
    devices.into_iter().enumerate().map(key).collect()
}

/// Picks a dongle by its name or list index; the first one if unspecified.
fn find_device(wanted: Option<&str>) -> Result<(String, DeviceDescriptor)> {
    let devices = list_keyed()?;
    if devices.is_empty() {
        bail!("no RTL-SDR dongle found - check that it is plugged in");
    }
    let Some(wanted) = wanted else { return Ok(devices[0].clone()) };
    devices
        .iter()
        .find(|(key, _)| key == wanted)
        .or_else(|| wanted.parse().ok().and_then(|i: usize| devices.get(i)))
        .cloned()
        .with_context(|| format!("no dongle matches '{wanted}' - run the `devices` command to list them"))
}

pub enum Source {
    /// `reader` is empty while disconnected. Samples from before `generation` have an old tuning.
    Dongle { reader: Option<AsyncReadHandle>, generation: u64, label: String, key: String, tuning: Tuning, gains: Vec<i32>, applied: Option<i32>, lost: u64 },
    Recording { file: File, label: String, pace: Option<(Instant, u64, f64)>, tuning: Option<Tuning> },
}

impl Source {
    pub fn dongle(device: Option<&str>, tuning: &Tuning) -> Result<Self> {
        let (key, d) = find_device(device)?;
        let mut sdr = RtlSdr::open_with_index(d.index).map_err(|e| {
            anyhow!("could not open {} (serial {key}): {e}\nIs another program using it?", d.product)
        })?;
        let fail = |what: &'static str| move |e| anyhow!("could not set {what}: {e}");
        sdr.set_sample_rate(tuning.sample_rate_hz).map_err(fail("sample rate"))?;
        if tuning.ppm != 0 {
            sdr.set_freq_correction(tuning.ppm).map_err(fail("frequency correction"))?;
        }
        sdr.set_center_freq(tuning.frequency_hz).map_err(fail("frequency"))?;

        let gains = sdr.get_tuner_gains().map_err(fail("gain"))?;
        let controlled = tuning.control.as_ref().map(|c| c.begin(&gains));
        let (gain, gain_label) = match tuning.gain {
            _ if controlled.is_some() => (TunerGain::Manual(controlled.unwrap_or_default()), "adjustable gain".into()),
            Gain::Auto => (TunerGain::Auto, "auto gain".to_string()),
            Gain::Max | Gain::Db(_) => {
                let target = if let Gain::Db(db) = tuning.gain { (db * 10.0) as i32 } else { i32::MAX / 2 };
                let g = *gains.iter().min_by_key(|g| (**g - target).abs()).context("tuner reports no gains")?;
                (TunerGain::Manual(g), format!("gain {:.1} dB", g as f32 / 10.0))
            }
        };
        sdr.set_tuner_gain(gain).map_err(fail("gain"))?;
        sdr.reset_buffer().map_err(fail("buffer"))?;
        let label = format!("{} ({key}), {gain_label}", d.product);
        let reader = sdr
            .into_async_reader(0, CHUNK_BYTES)
            .map_err(|e| anyhow!("could not start streaming: {e}"))?;
        Ok(Source::Dongle { reader: Some(reader), generation: 0, label, key, tuning: tuning.clone(), gains, applied: controlled, lost: 0 })
    }

    /// The named dongle, or if it is not ready, a source that waits for it.
    pub fn dongle_when_ready(key: &str, tuning: &Tuning) -> Self {
        Self::dongle(Some(key), tuning).unwrap_or_else(|_| Source::Dongle {
            reader: None,
            generation: 0,
            label: "no dongle".into(),
            key: key.into(),
            tuning: tuning.clone(),
            gains: Vec::new(),
            applied: None,
            lost: 0,
        })
    }

    /// After a failure, tries to open the same dongle again. Recordings cannot be reopened.
    pub fn reconnect(&mut self) -> Result<()> {
        let Source::Dongle { reader, key, tuning, .. } = self else {
            bail!("a recording cannot be reopened");
        };
        *reader = None; // Release the device first.
        let fresh = Self::dongle(Some(key.as_str()), tuning)?;
        *self = fresh;
        Ok(())
    }

    /// Changes band without closing the dongle. If that fails, it is reopened by `reconnect`.
    /// Does nothing to a recording.
    pub fn retune(&mut self, new: &Tuning) {
        let Source::Dongle { reader, generation, tuning, gains, applied, .. } = self else { return };
        *tuning = new.clone();
        let Some(control) = reader.as_ref().map(|r| r.control_handle()) else { return };
        let changed = persist("change band", || {
            control.set_sample_rate(new.sample_rate_hz).and_then(|_| control.set_center_freq(new.frequency_hz))
        });
        match changed {
            Some(latest) => *generation = latest,
            None => *reader = None,
        }
        if let Some(control) = &tuning.control {
            let wanted = control.begin(gains);
            Self::apply_gain(reader, applied, wanted);
        }
    }

    /// Changes the gain while receiving, if it is different. Samples keep flowing, and all of
    /// them are used: skipping some would upset the timing of messages.
    fn apply_gain(reader: &mut Option<AsyncReadHandle>, applied: &mut Option<i32>, wanted: i32) {
        if *applied == Some(wanted) {
            return;
        }
        let Some(control) = reader.as_ref().map(|r| r.control_handle()) else { return };
        match persist("change gain", || control.set_tuner_gain(TunerGain::Manual(wanted))) {
            Some(_) => *applied = Some(wanted),
            None => *reader = None,
        }
    }

    /// Makes a recording respond to its gain control, as if it was made at maximum gain.
    pub fn with_pretend_gain(mut self, new: &Tuning, gains: &[i32]) -> Self {
        if let Source::Recording { tuning, .. } = &mut self {
            *tuning = Some(new.clone());
            if let Some(control) = &new.control {
                control.begin(gains);
            }
        }
        self
    }

    pub fn is_dongle(&self) -> bool {
        matches!(self, Source::Dongle { .. })
    }

    /// `realtime` replays at the original speed, given the sample rate.
    pub fn recording(path: &Path, realtime: Option<u32>) -> Result<Self> {
        let file = File::open(path).with_context(|| format!("could not open {}", path.display()))?;
        Ok(Source::Recording {
            file,
            label: format!("recording {}", path.display()),
            pace: realtime.map(|rate| (Instant::now(), 0, rate as f64 * 2.0)),
            tuning: None,
        })
    }

    pub fn label(&self) -> &str {
        match self {
            Source::Dongle { label, .. } | Source::Recording { label, .. } => label,
        }
    }

    pub fn dropped(&self) -> u64 {
        match self {
            Source::Dongle { reader, .. } => reader.as_ref().map_or(0, |r| r.dropped_chunks()),
            Source::Recording { .. } => 0,
        }
    }

    /// Seconds of signal that were lost before the latest block, because this computer was too busy.
    pub fn take_gap(&mut self) -> f64 {
        match self {
            Source::Dongle { lost, tuning, .. } => (std::mem::take(lost) / 2) as f64 / tuning.sample_rate_hz as f64,
            Source::Recording { .. } => 0.0,
        }
    }

    /// Next block of interleaved 8-bit IQ; `None` when the source ends.
    pub fn next_chunk(&mut self) -> Result<Option<Vec<u8>>> {
        match self {
            Source::Dongle { reader, generation, tuning, applied, lost, .. } => loop {
                match reader.as_ref().and_then(|r| r.recv()) {
                    Some(Ok(AsyncReadEvent::Samples { data, generation: g, lost: before })) if g >= *generation => {
                        *lost += before;
                        if let Some(control) = &tuning.control {
                            let wanted = control.measure(&data, tuning.sample_rate_hz);
                            Self::apply_gain(reader, applied, wanted);
                        }
                        return Ok(Some(data));
                    }
                    Some(Ok(_)) => {}
                    Some(Err(e)) => bail!("lost the dongle: {e}"),
                    None if reader.is_none() => bail!("dongle not connected"),
                    None => bail!("lost the dongle: it stopped sending"),
                }
            },
            Source::Recording { file, pace, tuning, .. } => {
                let mut data = Vec::with_capacity(CHUNK_BYTES);
                file.take(CHUNK_BYTES as u64).read_to_end(&mut data)?;
                if data.is_empty() {
                    return Ok(None);
                }
                if let Some((start, sent, bytes_per_s)) = pace {
                    *sent += data.len() as u64;
                    let due = Duration::from_secs_f64(*sent as f64 / *bytes_per_s);
                    std::thread::sleep(due.saturating_sub(start.elapsed()));
                }
                if let Some(Tuning { control: Some(control), sample_rate_hz, .. }) = tuning {
                    let scale = 10f32.powf((control.choice().db - 49.6) / 20.0);
                    data.iter_mut().for_each(|b| *b = ((*b as f32 - 127.5) * scale + 127.5).round() as u8);
                    control.measure(&data, *sample_rate_hz);
                }
                Ok(Some(data))
            }
        }
    }
}

/// Tries a change to a running dongle a few times, as some Windows PCs refuse one now and then.
/// Reopening the dongle instead would lose a second or more.
fn persist<T, E: std::fmt::Display>(what: &str, mut change: impl FnMut() -> Result<T, E>) -> Option<T> {
    const TRIES: u32 = 4;
    for attempt in 1..=TRIES {
        match change() {
            Ok(done) => {
                if attempt > 1 {
                    note(format_args!("It worked on try {attempt}"));
                }
                return Some(done);
            }
            Err(e) => note(format_args!("Could not {what} (try {attempt} of {TRIES}): {e}")),
        }
        if attempt < TRIES {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    None
}

/// Optionally saves raw samples for later replay.
pub struct Recorder(Option<(File, PathBuf)>);

impl Recorder {
    pub fn none() -> Self {
        Self(None)
    }

    pub fn new(path: Option<PathBuf>) -> Result<Self> {
        let open = |p: PathBuf| {
            // create_new: never overwrite an earlier recording.
            let f = File::create_new(&p).with_context(|| format!("could not create {}", p.display()))?;
            anyhow::Ok((f, p))
        };
        Ok(Self(path.map(open).transpose()?))
    }

    pub fn write(&mut self, data: &[u8]) -> Result<()> {
        if let Some((f, p)) = &mut self.0 {
            f.write_all(data).with_context(|| format!("could not write {}", p.display()))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_change_is_tried_again() {
        let mut tries = 0;
        let mut works_on = |n| {
            tries = 0;
            persist("test", || {
                tries += 1;
                if tries == n { Ok(tries) } else { Err("refused") }
            })
        };
        assert_eq!(works_on(1), Some(1));
        assert_eq!(works_on(3), Some(3));
        assert_eq!(works_on(9), None);
    }

    #[test]
    fn tells_dongles_with_the_same_serial_apart() {
        let device = |index, serial: &str| DeviceDescriptor {
            index,
            vendor_id: 0x0BDA,
            product_id: 0x2838,
            manufacturer: String::new(),
            product: String::new(),
            serial: serial.into(),
        };
        let list = keyed(vec![device(0, "1"), device(1, "7"), device(2, "1"), device(3, ""), device(4, "")]);
        let names: Vec<_> = list.iter().map(|(key, d)| (key.as_str(), d.index)).collect();
        let expected = [("1", 0), ("7", 1), ("1 #2", 2), ("no serial number", 3), ("no serial number #2", 4)];
        assert_eq!(names, expected);
    }
}
