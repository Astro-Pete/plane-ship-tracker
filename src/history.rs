//! Keeps where everything was for the last day or more, to play back on the map or save as CSV.
//!
//! One text file an hour, each complete in itself. Losing power costs at most the last minute.
//! Lines are `A` (an aircraft), `S` (a ship) or `I` (details that rarely change, as JSON), then the
//! seconds into the hour and the identity.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write as _};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde_json::{Value, json};

use crate::log::{note, utc};
use crate::settings::Settings;
use crate::ships::message::{ship_type_name, station};
use crate::{aircraft, ships};

/// The least time between positions of one aircraft, and of one ship.
const AIRCRAFT_EVERY_S: f64 = 10.0;
const SHIP_EVERY_S: f64 = 30.0;
/// Written this seldom to go easy on memory cards.
const SAVE_EVERY_S: u64 = 60;
/// However long it is asked to go back, the oldest hours go once it is this large.
const MOST_BYTES: u64 = 500_000_000;
const HOUR_S: u64 = 3600;
const CSV_HEAD: &str = "time_utc,kind,id,callsign,name,squawk,altitude_ft,on_ground,speed_kt,course,heading,vertical_fpm,latitude,longitude,type,destination\r\n";

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HistoryChoice {
    pub on: bool,
    pub days: u64,
}

impl Default for HistoryChoice {
    fn default() -> Self {
        Self { on: true, days: 1 }
    }
}

impl HistoryChoice {
    pub fn parse(v: &Value) -> Option<Self> {
        Some(Self { on: v["on"].as_bool()?, days: v["days"].as_u64().filter(|d| (1..=7).contains(d))? })
    }

    pub fn to_json(self) -> Value {
        json!({ "on": self.on, "days": self.days })
    }
}

/// What was last written about something.
#[derive(Default)]
struct Written {
    /// When it was where it was, on the tracker's clock.
    fix: Option<f64>,
    hour: u64,
    details: String,
    seen: u64,
}

pub struct History {
    choice: HistoryChoice,
    settings: Settings,
    folder: PathBuf,
    /// The size of each hour's file.
    hours: BTreeMap<u64, u64>,
    /// When the oldest record was made, in seconds since 1970.
    first: Option<u64>,
    last: Option<u64>,
    waiting: BTreeMap<u64, String>,
    written: HashMap<String, Written>,
    saved: u64,
    problem: Option<String>,
}

fn unix_now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// A number, or nothing if it is not known.
fn field(v: Option<f64>) -> String {
    v.map_or(String::new(), |v| ((v * 10.0).round() / 10.0).to_string())
}

impl History {
    pub fn new(settings: Settings) -> Self {
        let folder = settings.history_folder();
        let hours = fs::read_dir(&folder).into_iter().flatten().flatten().filter_map(|file| {
            let hour = file.file_name().to_str()?.strip_prefix("hour-")?.strip_suffix(".txt")?.parse().ok()?;
            Some((hour, file.metadata().ok()?.len()))
        });
        let mut history = Self {
            choice: settings.load_history(),
            hours: hours.collect(),
            settings,
            folder,
            first: None,
            last: None,
            waiting: BTreeMap::new(),
            written: HashMap::new(),
            saved: 0,
            problem: None,
        };
        history.forget_old(unix_now() as u64);
        history.find_ends();
        history
    }

    fn path(&self, hour: u64) -> PathBuf {
        self.folder.join(format!("hour-{hour}.txt"))
    }

    fn times(&self, hour: u64) -> Option<(u64, u64)> {
        let text = read_hour(&self.path(hour));
        let times = || text.lines().filter_map(|l| l.split(',').nth(1)?.parse::<u64>().ok());
        Some((hour * HOUR_S + times().min()?, hour * HOUR_S + times().max()?))
    }

    fn find_ends(&mut self) {
        self.first = self.hours.keys().next().and_then(|&h| self.times(h)).map(|t| t.0);
        self.last = self.hours.keys().next_back().and_then(|&h| self.times(h)).map(|t| t.1);
    }

    pub fn choose(&mut self, choice: HistoryChoice) -> Result<()> {
        self.settings.save_history(choice)?;
        self.save(unix_now() as u64);
        self.choice = choice;
        self.problem = None;
        self.forget_old(unix_now() as u64);
        Ok(())
    }

    /// Call often. Notes what has moved on, and saves it now and then.
    pub fn check(&mut self, planes: &aircraft::tracker::SharedTracker, boats: &ships::tracker::SharedTracker) {
        self.check_at(planes, boats, unix_now());
    }

    fn check_at(&mut self, planes: &aircraft::tracker::SharedTracker, boats: &ships::tracker::SharedTracker, now: f64) {
        if self.choice.on {
            self.add_aircraft(&planes.lock().unwrap(), now);
            self.add_ships(&boats.lock().unwrap(), now);
        }
        let now = now as u64;
        // Also if the clock was put back, as a Pi does its own only once it is online.
        if now.abs_diff(self.saved) >= SAVE_EVERY_S {
            self.save(now);
            self.written.retain(|_, w| now.abs_diff(w.seen) < HOUR_S);
            self.forget_old(now);
        }
    }

    fn add_aircraft(&mut self, tracker: &aircraft::tracker::Tracker, now: f64) {
        for a in tracker.confirmed() {
            let Some(fix) = a.fix else { continue };
            let details = || json!({ "callsign": a.callsign, "category": a.category });
            self.add(format!("{:06X}", a.icao), fix.time, tracker.now(), now, AIRCRAFT_EVERY_S, details, |line| {
                let altitude = if a.on_ground { "G".into() } else { a.altitude_ft.map_or(String::new(), |v| v.to_string()) };
                let climb = a.vertical_fpm.map_or(String::new(), |v| v.to_string());
                let (airspeed, emergency) = (if a.airspeed { "a" } else { "" }, if a.emergency { "e" } else { "" });
                let _ = write!(
                    line,
                    "{:.5},{:.5},{altitude},{},{},{climb},{},{airspeed}{emergency}",
                    fix.at.lat, fix.at.lon, field(a.speed_kt), field(a.heading), a.squawk.as_deref().unwrap_or(""),
                );
                "A"
            });
        }
    }

    fn add_ships(&mut self, tracker: &ships::tracker::Tracker, now: f64) {
        for s in tracker.ships() {
            let (m, p) = (&s.motion, &s.particulars);
            let Some((at, time)) = m.position.zip(s.position_time) else { continue };
            let details = || {
                json!({
                    "name": p.name, "callsign": p.callsign, "imo": p.imo, "station": station(s.mmsi),
                    "type_code": p.ship_type, "type": p.ship_type.map(ship_type_name), "status": m.status,
                    "length_m": p.length_m, "width_m": p.width_m, "draught_m": p.draught_m,
                    "destination": p.destination, "eta": p.eta,
                })
            };
            self.add(format!("{:09}", s.mmsi), time, tracker.now, now, SHIP_EVERY_S, details, |line| {
                let _ = write!(line, "{:.5},{:.5},{},{},{}", at.lat, at.lon, field(m.speed_kt), field(m.course), field(m.heading));
                "S"
            });
        }
    }

    /// `fix` and `clock` are on the tracker's clock; `now` is in seconds since 1970.
    #[allow(clippy::too_many_arguments)]
    fn add(
        &mut self,
        id: String,
        fix: f64,
        clock: f64,
        now: f64,
        every: f64,
        details: impl Fn() -> Value,
        rest: impl Fn(&mut String) -> &'static str,
    ) {
        let w = self.written.entry(id.clone()).or_default();
        w.seen = now as u64;
        if w.fix.is_some_and(|last| fix - last < every) {
            return;
        }
        w.fix = Some(fix);
        let time = (now - (clock - fix).max(0.0)).max(0.0) as u64;
        let (hour, second) = (time / HOUR_S, time % HOUR_S);
        let text = self.waiting.entry(hour).or_default();
        let details = details().to_string();
        if w.hour != hour || w.details != details {
            let _ = writeln!(text, "I,{second},{id},{details}");
            (w.hour, w.details) = (hour, details);
        }
        let mut values = String::new();
        let kind = rest(&mut values);
        let _ = writeln!(text, "{kind},{second},{id},{values}");
        self.first = Some(self.first.map_or(time, |t| t.min(time)));
        self.last = Some(self.last.map_or(time, |t| t.max(time)));
    }

    /// Writes what is waiting. If that fails it is dropped, rather than filling the memory.
    pub fn save(&mut self, now: u64) {
        self.saved = now;
        let mut problem = None;
        for (hour, text) in std::mem::take(&mut self.waiting) {
            let path = self.path(hour);
            let result = fs::create_dir_all(&self.folder)
                .and_then(|_| OpenOptions::new().create(true).append(true).open(&path))
                .and_then(|mut file| file.write_all(text.as_bytes()));
            match result {
                Ok(()) => *self.hours.entry(hour).or_default() += text.len() as u64,
                Err(e) => {
                    // The details went with it, so write them again.
                    self.written.clear();
                    problem = Some(format!("could not write to {}: {e}", self.folder.display()));
                }
            }
        }
        if problem.is_some() && problem != self.problem {
            note(format_args!("History: {}", problem.as_deref().unwrap_or_default()));
        }
        self.problem = problem;
    }

    fn forget_old(&mut self, now: u64) {
        let oldest = (now / HOUR_S).saturating_sub(self.choice.days * 24);
        let mut forgot = false;
        while let Some((&hour, _)) = self.hours.first_key_value() {
            if hour >= oldest && self.bytes() <= MOST_BYTES {
                break;
            }
            // One that cannot be deleted is left for the next start.
            let _ = fs::remove_file(self.path(hour));
            self.hours.remove(&hour);
            forgot = true;
        }
        if forgot {
            self.find_ends();
        }
    }

    pub fn clear(&mut self) -> Result<()> {
        self.waiting.clear();
        self.written.clear();
        for hour in self.hours.keys().copied().collect::<Vec<_>>() {
            let path = self.path(hour);
            fs::remove_file(&path).with_context(|| format!("could not delete {}", path.display()))?;
            self.hours.remove(&hour);
        }
        (self.first, self.last) = (None, None);
        Ok(())
    }

    fn bytes(&self) -> u64 {
        self.hours.values().sum()
    }

    pub fn state(&self) -> Value {
        json!({
            "on": self.choice.on, "days": self.choice.days, "bytes": self.bytes(),
            "first": self.first, "last": self.last, "problem": self.problem,
        })
    }

    /// The files covering these times, including everything up to now.
    fn files(&mut self, from: u64, to: u64) -> Vec<(u64, PathBuf)> {
        self.save(unix_now() as u64);
        if from > to {
            return Vec::new();
        }
        self.hours.range(from / HOUR_S..=to / HOUR_S).map(|(&h, _)| (h, self.path(h))).collect()
    }

    /// Where to find one hour, which is read without holding up the recording.
    pub fn hour(&mut self, time: u64) -> Option<(u64, PathBuf)> {
        self.files(time, time).pop()
    }

    pub fn csv(&mut self, from: u64, to: u64) -> Csv {
        let mut files = self.files(from, to);
        files.reverse();
        Csv { files, from, to, ready: io::Cursor::new(CSV_HEAD.into()) }
    }
}

/// A line cut short by losing power is dropped when it is read.
fn read_hour(path: &std::path::Path) -> String {
    let bytes = fs::read(path).unwrap_or_default();
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The time, kind, identity and the rest of each good line.
fn records(text: &str) -> impl Iterator<Item = (u64, &str, &str, &str)> {
    text.lines().filter_map(|line| {
        let mut parts = line.splitn(4, ',');
        let (kind, second, id, rest) = (parts.next()?, parts.next()?.parse().ok()?, parts.next()?, parts.next()?);
        let commas = rest.bytes().filter(|&b| b == b',').count();
        let good = match kind {
            "A" => commas == 7,
            "S" => commas == 4,
            "I" => rest.ends_with('}'),
            _ => false,
        };
        (good && second < HOUR_S).then_some((second, kind, id, rest))
    })
}

/// One hour for the page: for each identity, its details and positions with their times.
pub fn hour_json(hour: u64, path: &std::path::Path) -> Value {
    let text = read_hour(path);
    let mut all: BTreeMap<&str, (Vec<Value>, Vec<Value>, bool)> = BTreeMap::new();
    for (second, kind, id, rest) in records(&text) {
        let time = hour * HOUR_S + second;
        let (details, points, ship) = all.entry(id).or_default();
        if kind == "I" {
            if let Ok(v) = serde_json::from_str::<Value>(rest) {
                details.push(json!([time, v]));
            }
            continue;
        }
        *ship = kind == "S";
        let values = rest.split(',').map(|v| match v.parse::<f64>() {
            // A squawk is text, as it may start with a zero; it is the only one with four digits here.
            Ok(n) if n.is_finite() => json!(n),
            _ if v.is_empty() => Value::Null,
            _ => json!(v),
        });
        let mut point = vec![json!(time)];
        point.extend(values);
        if kind == "A" {
            point[7] = rest.split(',').nth(6).filter(|s| !s.is_empty()).map_or(Value::Null, |s| json!(s));
        }
        points.push(point.into());
    }
    let list: serde_json::Map<String, Value> = all
        .into_iter()
        .map(|(id, (details, points, ship))| (id.into(), json!({ "ship": ship, "details": details, "points": points })))
        .collect();
    json!({ "hour": hour, "items": list })
}

/// The history as CSV, an hour at a time, as a week of it is large.
pub struct Csv {
    /// Latest first.
    files: Vec<(u64, PathBuf)>,
    from: u64,
    to: u64,
    ready: io::Cursor<Vec<u8>>,
}

impl Read for Csv {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        loop {
            let n = self.ready.read(out)?;
            let Some((hour, path)) = (if n == 0 && !out.is_empty() { self.files.pop() } else { return Ok(n) }) else {
                return Ok(0);
            };
            self.ready = io::Cursor::new(hour_csv(hour, &read_hour(&path), self.from, self.to).into_bytes());
        }
    }
}

/// Ships choose their own text, so stop a spreadsheet from taking it for a formula.
fn quoted(text: &str) -> String {
    let safe = if text.starts_with(['=', '+', '-', '@']) { "'" } else { "" };
    if text.contains(['"', ',', '\n', '\r']) || !safe.is_empty() {
        format!("\"{safe}{}\"", text.replace('"', "\"\""))
    } else {
        text.into()
    }
}

fn hour_csv(hour: u64, text: &str, from: u64, to: u64) -> String {
    let mut out = String::new();
    let mut details: HashMap<&str, Value> = HashMap::new();
    for (second, kind, id, rest) in records(text) {
        if kind == "I" {
            details.insert(id, serde_json::from_str(rest).unwrap_or_default());
            continue;
        }
        let time = hour * HOUR_S + second;
        if time < from || time > to {
            continue;
        }
        let about = details.get(id).unwrap_or(&Value::Null);
        let word = |name: &str| quoted(about[name].as_str().unwrap_or_default());
        let at = utc(time);
        let at = at.trim_end_matches(" UTC");
        let v: Vec<&str> = rest.split(',').collect();
        let _ = if kind == "A" {
            let (altitude, ground) = if v[2] == "G" { ("", "yes") } else { (v[2], "") };
            // An aircraft gives its track over the ground, or failing that its heading and airspeed.
            let (course, heading) = if v[7].contains('a') { ("", v[4]) } else { (v[4], "") };
            write!(
                out,
                "{at},aircraft,{id},{},,{},{altitude},{ground},{},{course},{heading},{},{},{},,\r\n",
                word("callsign"), v[6], v[3], v[5], v[0], v[1],
            )
        } else {
            write!(
                out,
                "{at},ship,{id},{},{},,,,{},{},{},,{},{},{},{}\r\n",
                word("callsign"), word("name"), v[2], v[3], v[4], v[0], v[1], word("type"), word("destination"),
            )
        };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aircraft::message::Frame;
    use std::sync::{Arc, Mutex};

    const START: f64 = 400_000.0 * 3600.0 + 3580.0;

    fn setup(name: &str) -> (History, Settings, PathBuf) {
        let folder = std::env::temp_dir().join(format!("tracker-test-history-{name}-{}", std::process::id()));
        let settings = Settings::at(folder.join("receiver.json"));
        (History::new(settings.clone()), settings, folder)
    }

    /// A tracker that hears one aircraft send its position at these times.
    fn planes(times: &[f64]) -> aircraft::tracker::SharedTracker {
        let mut t = aircraft::tracker::Tracker::new(None, 60.0);
        hear(&mut t, times);
        Arc::new(Mutex::new(t))
    }

    fn hear(t: &mut aircraft::tracker::Tracker, times: &[f64]) {
        let even = [0x8D, 0x40, 0x62, 0x1D, 0x58, 0xC3, 0x82, 0xD6, 0x90, 0xC8, 0xAC, 0x28, 0x63, 0xA7];
        let odd = [0x8D, 0x40, 0x62, 0x1D, 0x58, 0xC3, 0x86, 0x43, 0x5C, 0xC4, 0x12, 0x69, 0x2A, 0xD6];
        for &time in times {
            for (time, bytes) in [(time - 0.5, odd), (time, even)] {
                t.update(&Frame { icao: 0x40621D, bytes: bytes.to_vec(), time, rssi_dbfs: -20.0 });
            }
            t.expire(time);
        }
    }

    fn all(h: &mut History) -> String {
        let mut text = String::new();
        // `files` saves with the real time, which does not matter here.
        h.csv(0, u64::MAX / 2).read_to_string(&mut text).unwrap();
        text
    }

    #[test]
    fn records_across_hours_and_restarts() {
        let (mut h, settings, folder) = setup("record");
        let boats = Arc::new(Mutex::new(ships::tracker::Tracker::new(None, 60.0)));
        let p = planes(&[1.0]);
        for i in 0..40 {
            h.check_at(&p, &boats, START + i as f64);
            hear(&mut p.lock().unwrap(), &[2.0 + i as f64]);
        }
        let csv = all(&mut h);
        // Ten seconds apart, in two files that each have the details.
        assert_eq!(csv.lines().count(), 5, "{csv}");
        assert!(csv.lines().nth(1).unwrap().contains(",aircraft,40621D,,,,38000,,,,,,52.2572"), "{csv}");
        assert_eq!(h.hours.len(), 2);
        let (hour, path) = h.hour(START as u64 + 30).unwrap();
        let v = hour_json(hour, &path);
        let item = &v["items"]["40621D"];
        assert_eq!((item["ship"].as_bool(), item["details"].as_array().unwrap().len()), (Some(false), 1), "{v}");
        assert_eq!((&item["points"][0][3], &item["points"][0][7]), (&json!(38000.0), &Value::Null));

        // Losing power part way through a line harms only that line.
        OpenOptions::new().append(true).open(&path).unwrap().write_all(b"A,99,40621D,52.1").unwrap();
        assert_eq!(all(&mut h), csv);
        let mut choice = HistoryChoice { on: true, days: 7 };
        settings.save_history(choice).unwrap();
        // It is long ago, so a new start forgets it.
        assert_eq!(History::new(settings.clone()).hours.len(), 0);
        choice.on = false;
        let mut h = History::new(settings);
        h.choose(choice).unwrap();
        h.check_at(&p, &boats, unix_now());
        assert!(h.waiting.is_empty() && h.state()["on"] == false);
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn keeps_the_chosen_days_and_clears() {
        let (mut h, settings, folder) = setup("days");
        let now = unix_now() as u64 / HOUR_S;
        fs::create_dir_all(&h.folder).unwrap();
        for ago in [0, 23, 25, 100, 200] {
            fs::write(h.path(now - ago), "A,5,40621D,1.0,2.0,3000,,,,0021,e\n").unwrap();
        }
        fs::write(h.folder.join("notes.txt"), "mine").unwrap();
        let mut h2 = History::new(settings.clone());
        assert_eq!(h2.hours.keys().map(|h| now - h).collect::<Vec<_>>(), [23, 0]);
        assert_eq!(h2.state()["first"], json!((now - 23) * HOUR_S + 5));
        assert!(all(&mut h2).contains(",0021,3000,"));
        h2.clear().unwrap();
        assert_eq!((h2.hours.len(), h2.state()["first"].is_null()), (0, true));
        assert!(h.folder.join("notes.txt").exists());
        h.waiting.clear();
        let _ = fs::remove_dir_all(folder);
    }

    #[test]
    fn a_ship_cannot_put_a_formula_in_the_spreadsheet() {
        let text = "I,1,235000001,{\"name\":\"=1+1\",\"destination\":\"A, \\\"B\\\"\"}\nS,2,235000001,50.8,-0.2,0.1,,\n";
        let csv = hour_csv(1, text, 0, u64::MAX);
        assert_eq!(csv, "1970-01-01 01:00:02,ship,235000001,,\"'=1+1\",,,,0.1,,,,50.8,-0.2,,\"A, \"\"B\"\"\"\r\n");
    }
}
