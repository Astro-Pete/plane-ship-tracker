//! Remembers aircraft that signalled an emergency by squawk, across restarts.

use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::aircraft::tracker::Tracker;
use crate::log::{note, utc};
use crate::settings::Settings;

/// The oldest are forgotten after this many.
const MOST: usize = 1000;
/// Heard again within this many seconds, it is still the same emergency.
const SAME_S: u64 = 1800;
/// How often an emergency under way is written to disk.
const SAVE_EVERY_S: u64 = 60;

pub fn meaning(squawk: &str) -> Option<&'static str> {
    match squawk {
        "7700" => Some("Emergency"),
        "7600" => Some("Radio failure"),
        "7500" => Some("Unlawful interference"),
        _ => None,
    }
}

/// Times are in seconds since 1970.
#[derive(Debug, Clone, PartialEq)]
struct Entry {
    icao: String,
    callsign: String,
    squawk: String,
    first: u64,
    last: u64,
    altitude_ft: Option<i64>,
    position: Option<[f64; 2]>,
}

impl Entry {
    fn to_json(&self) -> Value {
        json!({
            "id": self.icao, "callsign": self.callsign, "squawk": self.squawk, "meaning": meaning(&self.squawk),
            "first": self.first, "last": self.last, "altitude_ft": self.altitude_ft, "position": self.position,
        })
    }

    fn from_json(v: &Value) -> Option<Self> {
        let text = |name: &str| v[name].as_str().map(String::from);
        Some(Self {
            icao: text("id")?,
            callsign: text("callsign")?,
            squawk: text("squawk").filter(|s| meaning(s).is_some())?,
            first: v["first"].as_u64()?,
            last: v["last"].as_u64()?,
            altitude_ft: v["altitude_ft"].as_i64(),
            position: v["position"][0].as_f64().zip(v["position"][1].as_f64()).map(|(a, b)| [a, b]),
        })
    }
}

pub struct Emergencies {
    /// Oldest first.
    entries: Vec<Entry>,
    settings: Settings,
    saved: u64,
    unsaved: bool,
}

impl Emergencies {
    pub fn new(settings: Settings) -> Self {
        let saved = settings.load_emergencies();
        let entries = saved.as_array().map(|list| list.iter().filter_map(Entry::from_json).collect());
        Self { entries: entries.unwrap_or_default(), settings, saved: 0, unsaved: false }
    }

    /// Call after every update of the tracker.
    pub fn check(&mut self, tracker: &Tracker) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        self.check_at(tracker, now);
    }

    fn check_at(&mut self, tracker: &Tracker, now: u64) {
        let mut urgent = false;
        for (a, squawk) in tracker.confirmed().filter_map(|a| Some((a, a.alert()?))) {
            let icao = format!("{:06X}", a.icao);
            let heard = now.saturating_sub((tracker.now() - a.squawk_time).max(0.0) as u64);
            let same = |e: &&mut Entry| e.icao == icao && e.squawk == squawk && heard.saturating_sub(e.last) < SAME_S;
            let entry = match self.entries.iter_mut().rev().find(same) {
                Some(entry) => entry,
                None => {
                    note(format_args!("{} ({icao}) is squawking {squawk}", a.callsign.as_deref().unwrap_or("Aircraft")));
                    urgent = true;
                    self.entries.push(Entry {
                        icao,
                        callsign: String::new(),
                        squawk: squawk.into(),
                        first: heard,
                        last: heard,
                        altitude_ft: None,
                        position: None,
                    });
                    self.entries.last_mut().expect("just added")
                }
            };
            let before = entry.clone();
            entry.last = entry.last.max(heard);
            if let Some(callsign) = &a.callsign {
                entry.callsign.clone_from(callsign);
            }
            entry.altitude_ft = a.altitude_ft.map(i64::from).or(entry.altitude_ft);
            entry.position = a.fix.map(|f| [f.at.lat, f.at.lon]).or(entry.position);
            self.unsaved |= *entry != before;
        }
        if self.entries.len() > MOST {
            self.entries.drain(..self.entries.len() - MOST);
        }
        if urgent || self.unsaved && now.saturating_sub(self.saved) >= SAVE_EVERY_S {
            self.saved = now;
            self.save_or_note();
        }
    }

    fn save_or_note(&mut self) {
        self.unsaved = false;
        if let Err(e) = self.settings.save_emergencies(&self.list()) {
            note(format_args!("{e:#}"));
        }
    }

    pub fn clear(&mut self) -> anyhow::Result<()> {
        self.entries.clear();
        self.unsaved = false;
        self.settings.save_emergencies(&self.list())
    }

    pub fn count(&self) -> usize {
        self.entries.len()
    }

    pub fn list(&self) -> Value {
        self.entries.iter().map(Entry::to_json).collect()
    }

    /// Callsigns and squawks hold only letters, digits and spaces, so nothing needs quoting.
    pub fn csv(&self) -> String {
        let mut out = String::from("first_heard_utc,last_heard_utc,squawk,meaning,callsign,icao,altitude_ft,latitude,longitude\r\n");
        for e in &self.entries {
            let time = |t| utc(t).trim_end_matches(" UTC").to_string();
            let altitude = e.altitude_ft.map_or(String::new(), |a| a.to_string());
            let [lat, lon] = e.position.map_or(Default::default(), |p| p.map(|v| format!("{v:.5}")));
            let what = meaning(&e.squawk).unwrap_or_default();
            out += &format!("{},{},{},{what},{},{},{altitude},{lat},{lon}\r\n", time(e.first), time(e.last), e.squawk, e.callsign, e.icao);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aircraft::message::Frame;

    /// An aircraft status message from ADS-B, with the given squawk.
    fn squawking(squawk: &str, time: f64) -> Frame {
        let digit = |i: usize| (squawk.as_bytes()[i] - b'0') as u16;
        let (a, b, c, d) = (digit(0), digit(1), digit(2), digit(3));
        let bit = |v: u16, n: u16| v >> n & 1;
        // C1 A1 C2 A2 C4 A4 X B1 D1 B2 D2 B4 D4
        let bits = [bit(c, 0), bit(a, 0), bit(c, 1), bit(a, 1), bit(c, 2), bit(a, 2), 0, bit(b, 0), bit(d, 0), bit(b, 1), bit(d, 1), bit(b, 2), bit(d, 2)];
        let id = bits.iter().fold(0u16, |v, b| v << 1 | b);
        let bytes = vec![0x8D, 0x40, 0x62, 0x1D, 28 << 3 | 1, (id >> 8) as u8, id as u8, 0, 0, 0, 0, 0, 0, 0];
        Frame { icao: 0x40621D, bytes, time, rssi_dbfs: -20.0 }
    }

    #[test]
    fn logs_an_emergency_once_and_keeps_it() {
        let folder = std::env::temp_dir().join(format!("tracker-test-emergencies-{}", std::process::id()));
        let settings = Settings::at(folder.join("receiver.json"));
        let mut log = Emergencies::new(settings.clone());
        let mut t = Tracker::new(None, 60.0);
        let mut hear = |log: &mut Emergencies, squawk: &str, time: f64| {
            t.update(&squawking(squawk, time));
            t.expire(time);
            log.check_at(&t, 1_000_000 + time as u64);
        };
        // Passing through 7700 while dialling another code is not an emergency.
        for (squawk, time) in [("1234", 0.0), ("7700", 5.0), ("7700", 5.4), ("4321", 6.0), ("4321", 9.0)] {
            hear(&mut log, squawk, time);
        }
        assert_eq!(log.count(), 0);
        for time in [20.0, 22.0, 40.0] {
            hear(&mut log, "7700", time);
        }
        hear(&mut log, "7600", 50.0);
        hear(&mut log, "7600", 52.0);
        let list = log.list();
        assert_eq!(log.count(), 2, "{list}");
        assert_eq!((&list[0]["squawk"], &list[0]["first"], &list[0]["last"]), (&json!("7700"), &json!(1_000_022), &json!(1_000_040)));
        assert!(log.csv().lines().nth(2).unwrap().contains(",7600,Radio failure,,40621D,"));
        // A long time later it is a new one.
        hear(&mut log, "7700", 5000.0);
        hear(&mut log, "7700", 5002.0);
        assert_eq!(log.count(), 3);
        assert_eq!(Emergencies::new(settings.clone()).count(), 3);
        log.clear().unwrap();
        assert_eq!(Emergencies::new(settings).count(), 0);
        let _ = std::fs::remove_dir_all(folder);
    }
}
