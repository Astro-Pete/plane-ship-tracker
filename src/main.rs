use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};
use plane_ship_tracker::access::{self, Access};
use plane_ship_tracker::aircraft::{self, cpr::LatLon, demod::Demodulator, tracker::SharedTracker};
use plane_ship_tracker::launcher;
use plane_ship_tracker::log::note;
use plane_ship_tracker::map::{self, Hub, SHIP_EXPIRY_S};
use plane_ship_tracker::radio::{Gain, Recorder, Source, list_keyed};
use plane_ship_tracker::receiver::{self, Updates};
use plane_ship_tracker::settings::{self, Settings};
use plane_ship_tracker::ships;
use plane_ship_tracker::station::{self, UsbDongles};
use plane_ship_tracker::ui::App;

/// Receive aircraft and ships with RTL-SDR dongles, and show them on a map.
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List connected RTL-SDR dongles
    Devices,
    /// Show live aircraft (ADS-B / Mode S, 1090 MHz)
    Aircraft(AircraftArgs),
    /// Listen for ships (AIS, 162 MHz), printing each message and then a summary
    Ships(ShipsArgs),
    /// Start in the background and open the map, as double-clicking does
    App {
        /// Do not open a browser window
        #[arg(long)]
        no_browser: bool,
    },
    /// Keep running, and let other devices on your home network open the map
    ///
    /// Anyone on the network can then see the map, including your saved location, and change
    /// what is received. Devices on the internet are refused.
    Share {
        /// Port for the map page
        #[arg(long, default_value_t = 8080)]
        port: u16,
    },
    /// Run without a display until the map page is closed (used by the launcher)
    #[command(hide = true)]
    Serve,
}

#[derive(Args)]
struct AircraftArgs {
    /// Dongle to use: serial number, or index from `devices` [default: the first]
    #[arg(short, long)]
    device: Option<String>,
    /// Tuner gain: max, auto, or a value in dB
    #[arg(short, long, default_value = "max")]
    gain: Gain,
    /// Frequency correction in parts per million
    #[arg(long, default_value_t = 0, allow_negative_numbers = true)]
    ppm: i32,
    /// Your latitude, for distances and for aircraft on the ground [default: the location set on the map]
    #[arg(long, requires = "lon", allow_negative_numbers = true)]
    lat: Option<f64>,
    /// Your longitude (west is negative)
    #[arg(long, requires = "lat", allow_negative_numbers = true)]
    lon: Option<f64>,
    /// Remove aircraft not heard for this many seconds
    #[arg(long, default_value_t = 120.0)]
    expire: f64,
    /// Also show a live map in your web browser
    #[arg(long)]
    map: bool,
    /// Port for the map page
    #[arg(long, default_value_t = 8080, requires = "map")]
    port: u16,
    /// Print one line per message instead of the live table
    #[arg(long)]
    plain: bool,
    /// Stop after this many seconds of signal
    #[arg(long)]
    duration: Option<f64>,
    /// Also save the raw samples to a new file (about 290 MB per minute)
    #[arg(long, conflicts_with = "file")]
    record: Option<PathBuf>,
    /// Replay a recording instead of using a dongle
    #[arg(long, conflicts_with = "device")]
    file: Option<PathBuf>,
}

#[derive(Args)]
struct ShipsArgs {
    /// Dongle to use: serial number, or index from `devices` [default: the first]
    #[arg(short, long)]
    device: Option<String>,
    /// Tuner gain: max, auto, or a value in dB
    #[arg(short, long, default_value = "max")]
    gain: Gain,
    /// Frequency correction in parts per million
    #[arg(long, default_value_t = 0, allow_negative_numbers = true)]
    ppm: i32,
    /// Stop after this many seconds of signal
    #[arg(long)]
    duration: Option<f64>,
    /// Also save the raw samples to a new file (about 185 MB per minute)
    #[arg(long, conflicts_with = "file")]
    record: Option<PathBuf>,
    /// Replay a recording instead of using a dongle
    #[arg(long, conflicts_with = "device")]
    file: Option<PathBuf>,
}

fn main() -> Result<()> {
    if launcher::no_command() {
        return launcher::launch(true);
    }
    match Cli::parse().command {
        Command::Devices => devices(),
        Command::Aircraft(args) => aircraft(args),
        Command::Ships(args) => ships(args),
        Command::App { no_browser } => launcher::launch(!no_browser),
        Command::Share { port } => share(port),
        Command::Serve => serve_until_closed(),
    }
}

fn devices() -> Result<()> {
    let list = list_keyed()?;
    if list.is_empty() {
        println!("No RTL-SDR dongles found.");
    }
    for (key, d) in list {
        println!("{}: {} {}, serial {}", d.index, d.manufacturer, d.product, key);
    }
    Ok(())
}

fn aircraft(args: AircraftArgs) -> Result<()> {
    let settings = Settings::in_settings_folder()?;
    let receiver = match args.lat.zip(args.lon) {
        Some((lat, lon)) => Some(LatLon { lat, lon }),
        None => settings.load()?,
    };
    if receiver.is_some_and(|r| !settings::valid(r)) {
        bail!("latitude must be within 90 degrees and longitude within 180");
    }
    let hub = Arc::new(Hub::new(receiver, args.expire, false, settings));
    let tracker = hub.aircraft.clone();
    let map_url = args.map.then(|| map::serve(hub.clone(), args.port, Access::ThisComputer)).transpose()?;
    let live_table = !args.plain && std::io::stdout().is_terminal();
    let source = match &args.file {
        Some(path) => Source::recording(path, live_table.then_some(aircraft::SAMPLE_RATE_HZ))?,
        None => Source::dongle(
            args.device.as_deref(),
            &aircraft::tuning(args.gain, args.ppm),
        )?,
    };
    let recorder = Recorder::new(args.record)?;
    let label = source.label().to_string();

    let (rx, worker) =
        receiver::start(source, Demodulator::new(), recorder, args.duration.unwrap_or(f64::INFINITY));
    let result = if live_table {
        ratatui::run(|terminal| App::new(tracker, label, map_url).run(terminal, rx))
    } else {
        if let Some(url) = map_url {
            eprintln!("Map: {url}");
        }
        print_messages(tracker, &label, rx)
    };
    // Let the worker shut the dongle down cleanly.
    let _ = worker.join();
    result
}

fn ships(args: ShipsArgs) -> Result<()> {
    let source = match &args.file {
        Some(path) => Source::recording(path, None)?,
        None => Source::dongle(
            args.device.as_deref(),
            &ships::tuning(args.gain, args.ppm),
        )?,
    };
    let recorder = Recorder::new(args.record)?;
    let mut tracker = ships::tracker::Tracker::new(Settings::in_settings_folder()?.load()?, SHIP_EXPIRY_S);
    eprintln!("Listening for ships on 162 MHz with {}", source.label());
    let mut messages = 0;
    let demod = ships::demod::Demodulator::new();
    let (updates, worker) = receiver::start(source, demod, recorder, args.duration.unwrap_or(f64::INFINITY));
    for update in &updates {
        let update = update?;
        if let Some(problem) = &update.problem {
            eprintln!("{problem}; reconnecting");
        }
        for frame in update.frames {
            if let Some((message, ship)) = tracker.update(&frame) {
                messages += 1;
                let name = ship.particulars.name.as_deref().unwrap_or("-");
                println!(
                    "{:8.2} {:?} {:09} {:6.1} dB {name:20} {message:?}",
                    frame.time, frame.channel, ship.mmsi, frame.rssi_dbfs
                );
            }
        }
        tracker.expire(update.now);
    }
    let _ = worker.join();

    let mut list: Vec<_> = tracker.ships().collect();
    list.sort_by_key(|s| std::cmp::Reverse(s.messages));
    println!("\n{:.0} s, {messages} messages, {} ships and stations", tracker.now, list.len());
    for s in list {
        let kind = match s.particulars.ship_type {
            Some(t) => ships::message::ship_type_name(t),
            None => ships::message::station(s.mmsi),
        };
        let or_dash = |v: Option<String>| v.unwrap_or_else(|| "-".into());
        println!(
            "{:09} {:20} {kind:17} {:>8} {:>9} {:>4} msgs {:6.1} dB  {}",
            s.mmsi,
            or_dash(s.particulars.name.clone()),
            or_dash(s.motion.speed_kt.map(|v| format!("{v:.1} kt"))),
            or_dash(tracker.distance_nm(s).map(|v| format!("{v:.1} nm"))),
            s.messages,
            s.rssi_dbfs,
            or_dash(s.particulars.destination.clone()),
        );
    }
    Ok(())
}

fn switchable_hub() -> Result<Arc<Hub>> {
    let settings = Settings::in_settings_folder()?;
    // A damaged file should not stop the app; the location can be set again on the map.
    let location = settings.load().unwrap_or_else(|e| {
        eprintln!("{e:#}");
        None
    });
    Ok(Arc::new(Hub::new(location, 120.0, true, settings)))
}

fn share(port: u16) -> Result<()> {
    if let Some(page) = launcher::running_page() {
        bail!(
            "Plane and Ship Tracker is already running and may be using the dongle.\n\
             Close its map page ({page}) in every browser and wait 10 seconds, or press Ctrl+C\n\
             in the window that is sharing it. Then try again."
        );
    }
    let hub = switchable_hub()?;
    let access = Access::network();
    map::serve(hub.clone(), port, access.clone())?;
    hub.start_feeds(&access);
    println!("On another device on your network, open:");
    for address in access::addresses(&access, port) {
        println!("  {address}");
    }
    println!("Anyone on your network can open it. Press Ctrl+C to stop.");
    station::run(&hub, Arc::new(UsbDongles), station::TIMING, || true);
    Ok(())
}

fn serve_until_closed() -> Result<()> {
    let hub = switchable_hub()?;
    launcher::PORTS
        .into_iter()
        .find_map(|port| map::serve(hub.clone(), port, Access::ThisComputer).ok())
        .context("ports 8080 to 8089 are all in use by other programs")?;
    hub.start_feeds(&Access::ThisComputer);
    station::run(&hub, Arc::new(UsbDongles), station::TIMING, || !hub.presence.abandoned());
    note("Map page closed; stopping.");
    Ok(())
}

fn print_messages(tracker: SharedTracker, label: &str, rx: Updates<Demodulator>) -> Result<()> {
    eprintln!("Listening on 1090 MHz with {label}");
    let mut out = std::io::stdout().lock();
    let mut last = None;
    for update in rx {
        let update = update?;
        let mut tracker = tracker.lock().unwrap();
        for f in &update.frames {
            let (message, a) = tracker.update(f);
            let hex: String = f.bytes.iter().map(|b| format!("{b:02X}")).collect();
            let place = a.fix.filter(|x| x.time == f.time).map_or(String::new(), |x| {
                format!(" at {:.4},{:.4}", x.at.lat, x.at.lon)
            });
            let line = writeln!(
                out,
                "{:9.3} {:06X} {:5.1} dB {hex:28} {message:?}{place}",
                f.time, f.icao, f.rssi_dbfs
            );
            if line.is_err() {
                return Ok(()); // Output pipe closed.
            }
        }
        tracker.expire(update.now);
        if let Some(problem) = &update.problem {
            eprintln!("{problem}; reconnecting");
        }
        last = Some(update);
    }
    if let Some(u) = last {
        eprintln!(
            "{:.1} s, {} messages ({} repaired), {} candidates, {} aircraft, {} blocks dropped",
            u.now,
            u.stats.frames,
            u.stats.repaired,
            u.stats.candidates,
            tracker.lock().unwrap().confirmed().count(),
            u.dropped
        );
    }
    Ok(())
}
