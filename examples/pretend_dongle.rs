//! Tests reception with two dongles while having one, or none: a pretend dongle replays a
//! recording of whichever band it is given, over and over.
//!
//!     cargo run --release --example pretend_dongle -- aircraft.iq ships.iq [--no-real | --one]
//!
//! `--one` pretends to have a single dongle, to test taking turns.
//!
//! Then open http://localhost:8090. It stops when the page is closed. Settings are kept
//! apart from the app's own.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result};
use plane_ship_tracker::map::{self, Hub};
use plane_ship_tracker::radio::{Source, Tuning};
use plane_ship_tracker::settings::Settings;
use plane_ship_tracker::station::{self, Dongle, Dongles, UsbDongles};
use plane_ship_tracker::ships;

/// Some of the steps of a real tuner, in tenths of a decibel.
const GAINS: [i32; 12] = [0, 37, 87, 144, 197, 254, 297, 338, 386, 421, 445, 496];

struct Pretend {
    aircraft: PathBuf,
    ships: PathBuf,
    real: bool,
    count: usize,
}

impl Dongles for Pretend {
    fn connected(&self) -> Vec<Dongle> {
        let mut list = if self.real { UsbDongles.connected() } else { Vec::new() };
        for n in 1..=self.count {
            list.push(Dongle { key: format!("pretend{n}"), label: format!("Pretend dongle {n}") });
        }
        list
    }

    fn open(&self, key: &str, tuning: &Tuning) -> Source {
        if !key.starts_with("pretend") {
            return UsbDongles.open(key, tuning);
        }
        let file = if tuning.frequency_hz == ships::FREQUENCY_HZ { &self.ships } else { &self.aircraft };
        Source::recording(file, Some(tuning.sample_rate_hz)).expect("recording should be readable").with_pretend_gain(tuning, &GAINS)
    }

    fn retune(&self, source: Source, key: &str, tuning: &Tuning) -> Source {
        if key.starts_with("pretend") { self.open(key, tuning) } else { UsbDongles.retune(source, key, tuning) }
    }
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let mut file = || args.next().map(PathBuf::from).context("give an aircraft recording, then a ship recording");
    let (aircraft, ships) = (file()?, file()?);
    let option = args.next();
    let (real, count) = match option.as_deref() {
        Some("--no-real") => (false, 2),
        Some("--one") => (false, 1),
        _ => (true, 1),
    };
    // Fail now rather than on a background thread.
    std::fs::File::open(&aircraft).with_context(|| format!("could not open {}", aircraft.display()))?;
    std::fs::File::open(&ships).with_context(|| format!("could not open {}", ships.display()))?;

    let location = Settings::in_settings_folder()?.load()?;
    let folder = std::env::temp_dir().join("plane-ship-tracker-pretend");
    let hub = Arc::new(Hub::new(location, 120.0, true, Settings::at(folder.join("receiver.json"))));
    println!("{}", map::serve(hub.clone(), 8090, plane_ship_tracker::access::Access::ThisComputer)?);
    hub.start_feeds(&plane_ship_tracker::access::Access::ThisComputer);
    let page = hub.clone();
    station::run(&hub, Arc::new(Pretend { aircraft, ships, real, count }), station::TIMING, || !page.presence.abandoned());
    Ok(())
}
