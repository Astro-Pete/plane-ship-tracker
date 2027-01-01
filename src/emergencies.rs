//! Remembers emergencies across restarts: aircraft by their squawk, and distress beacons at sea. Ships in
//! difficulty, beacon tests and safety broadcasts are kept too, but are not alarms.

use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::log::{note, utc};
use crate::settings::Settings;
use crate::{aircraft, ships};

/// The oldest are forgotten after this many.
const MOST: usize = 1000;
/// Heard again within this many seconds, it is still the same emergency.
const SAME_S: u64 = 1800;
/// The same for what is not an alarm, as a ship can be aground, or a warning repeated, for hours.
const SAME_NOTICE_S: u64 = 12 * 3600;
/// How often an emergency under way is written to disk.
const SAVE_EVERY_S: u64 = 60;
/// Older news from a ship is already in the log, unless it has been cleared since.
const FRESH_S: f64 = 60.0;

/// What a code stands for: a squawk, or a word of ours for anything at sea.
pub fn meaning(code: &str) -> Option<&'static str> {
    Some(match code {
        "7700" => "Emergency",
        "7600" => "Radio failure",
        "7500" => "Unlawful interference",
        "mob" => "Man overboard beacon",
        "epirb" => "Ship's emergency beacon",
        "sart" => "Search and rescue beacon",
        "test" => "Beacon test",
        "nuc" => "Not under command",
        "aground" => "Aground",
        "safety" => "Safety message",
        _ => return None,
    })
}

/// Whether it raises the alarm.
fn serious(code: &str) -> bool {
    !matches!(code, "test" | "nuc" | "aground" | "safety")
}

/// Times are in seconds since 1970.
#[derive(Debug, Clone, PartialEq)]
struct Entry {
    /// ICAO address or MMSI.
    id: String,
    /// Callsign, or the name of a ship.
    name: String,
    code: String,
    /// What a safety broadcast said.
    text: String,
    first: u64,
    last: u64,
    altitude_ft: Option<i64>,
    position: Option<[f64; 2]>,
}

impl Entry {
    /// The names are from when there were only aircraft, so that earlier versions can still read those.
    fn to_json(&self) -> Value {
        json!({
            "id": self.id, "callsign": self.name, "squawk": self.code, "meaning": meaning(&self.code), "text": self.text,
            "serious": serious(&self.code),
            "first": self.first, "last": self.last, "altitude_ft": self.altitude_ft, "position": self.position,
        })
    }

    fn from_json(v: &Value) -> Option<Self> {
        let text = |name: &str| v[name].as_str().map(String::from);
        Some(Self {
            id: text("id")?,
            name: text("callsign")?,
            code: text("squawk").filter(|s| meaning(s).is_some())?,
            text: text("text").unwrap_or_default(),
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

fn clock() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Emergencies {
    pub fn new(settings: Settings) -> Self {
        let saved = settings.load_emergencies();
        let entries = saved.as_array().map(|list| list.iter().filter_map(Entry::from_json).collect());
        Self { entries: entries.unwrap_or_default(), settings, saved: 0, unsaved: false }
    }

    /// Call after every update of the tracker.
    pub fn check(&mut self, tracker: &aircraft::tracker::Tracker) {
        self.check_at(tracker, clock());
    }

    /// The same for ships.
    pub fn check_ships(&mut self, tracker: &ships::tracker::Tracker) {
        self.check_ships_at(tracker, clock());
    }

    fn check_at(&mut self, tracker: &aircraft::tracker::Tracker, now: u64) {
        let heard = tracker.confirmed().filter_map(|a| {
            let time = now.saturating_sub((tracker.now() - a.squawk_time).max(0.0) as u64);
            Some(Entry {
                id: format!("{:06X}", a.icao),
                name: a.callsign.clone().unwrap_or_default(),
                code: a.alert()?.into(),
                text: String::new(),
                first: time,
                last: time,
                altitude_ft: a.altitude_ft.map(i64::from),
                position: a.fix.map(|f| [f.at.lat, f.at.lon]),
            })
        });
        self.take_in(heard.collect(), now);
    }

    fn check_ships_at(&mut self, tracker: &ships::tracker::Tracker, now: u64) {
        let mut heard = vec![];
        for s in tracker.ships() {
            let mut add = |code: &str, text: &str, time: f64| {
                let age = (tracker.now - time).max(0.0);
                if age > FRESH_S {
                    return;
                }
                let time = now.saturating_sub(age as u64);
                heard.push(Entry {
                    id: format!("{:09}", s.mmsi),
                    name: s.particulars.name.clone().unwrap_or_default(),
                    code: code.into(),
                    text: text.into(),
                    first: time,
                    last: time,
                    altitude_ft: None,
                    position: s.motion.position.map(|at| [at.lat, at.lon]),
                });
            };
            if let Some(code) = s.alert().or(s.notice()) {
                add(code, "", s.status_time);
            }
            // What a beacon says only repeats its status.
            if let Some((text, time)) = s.safety.as_ref().filter(|_| ships::message::beacon(s.mmsi).is_none()) {
                add("safety", text, *time);
            }
        }
        self.take_in(heard, now);
    }

    fn take_in(&mut self, heard: Vec<Entry>, now: u64) {
        let mut urgent = false;
        for new in heard {
            let apart = if serious(&new.code) { SAME_S } else { SAME_NOTICE_S };
            let same = |e: &&mut Entry| {
                e.id == new.id && e.code == new.code && e.text == new.text && new.last.saturating_sub(e.last) < apart
            };
            let Some(entry) = self.entries.iter_mut().rev().find(same) else {
                let (who, what) = (if new.name.is_empty() { "Unnamed" } else { &new.name }, meaning(&new.code).unwrap_or_default());
                note(format_args!("{what}: {who} ({}) {}", new.id, if new.text.is_empty() { &new.code } else { &new.text }));
                urgent = true;
                self.entries.push(new);
                continue;
            };
            let before = entry.clone();
            entry.last = entry.last.max(new.last);
            if !new.name.is_empty() {
                entry.name = new.name;
            }
            entry.altitude_ft = new.altitude_ft.or(entry.altitude_ft);
            entry.position = new.position.or(entry.position);
            self.unsaved |= *entry != before;
        }
        // Real emergencies are kept in preference to the rest.
        while self.entries.len() > MOST {
            let least = self.entries.iter().position(|e| !serious(&e.code)).unwrap_or(0);
            self.entries.remove(least);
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

    pub fn csv(&self) -> String {
        let mut out = String::from("first_heard_utc,last_heard_utc,code,meaning,name,id,altitude_ft,latitude,longitude,message\r\n");
        for e in &self.entries {
            let time = |t| utc(t).trim_end_matches(" UTC").to_string();
            let altitude = e.altitude_ft.map_or(String::new(), |a| a.to_string());
            let [lat, lon] = e.position.map_or(Default::default(), |p| p.map(|v| format!("{v:.5}")));
            let what = meaning(&e.code).unwrap_or_default();
            let (name, text) = (quoted(&e.name), quoted(&e.text));
            out += &format!("{},{},{},{what},{name},{},{altitude},{lat},{lon},{text}\r\n", time(e.first), time(e.last), e.code, e.id);
        }
        out
    }
}

/// Ships can send any punctuation. A spreadsheet would run text starting with some of it as a formula.
fn quoted(text: &str) -> String {
    let formula = text.starts_with(['=', '+', '-', '@']);
    if formula || text.contains([',', '"']) {
        format!("\"{}{}\"", if formula { "'" } else { "" }, text.replace('"', "\"\""))
    } else {
        text.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aircraft::message::Frame;
    use crate::aircraft::tracker::Tracker;
    use crate::ships::tracker::tests::{broadcast, report};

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

    #[test]
    fn logs_what_ships_and_beacons_say() {
        let folder = std::env::temp_dir().join(format!("tracker-test-marine-{}", std::process::id()));
        let settings = Settings::at(folder.join("receiver.json"));
        let mut log = Emergencies::new(settings.clone());
        let mut t = ships::tracker::Tracker::new(None, 900.0);
        let mut hear = |log: &mut Emergencies, frame: ships::demod::Frame| {
            t.accept(&frame);
            t.expire(frame.time);
            log.check_ships_at(&t, 1_000_000 + frame.time as u64);
        };
        let (mob, ship, coast) = (972_123_456, 235_000_001, 2_320_001);
        hear(&mut log, report(mob, 14, 0.0));
        assert_eq!(log.count(), 0);
        for time in [2.0, 60.0, 62.0] {
            hear(&mut log, report(mob, 14, time));
        }
        hear(&mut log, broadcast(mob, "MOB ACTIVE", 64.0));
        for time in [70.0, 80.0, 4000.0] {
            hear(&mut log, report(ship, 6, time));
        }
        for time in [4010.0, 4020.0] {
            hear(&mut log, broadcast(coast, "=GALE, \"WIGHT\"", time));
        }
        let list = log.list();
        assert_eq!(log.count(), 3, "{list}");
        assert_eq!((&list[0]["squawk"], &list[0]["last"], &list[0]["serious"]), (&json!("mob"), &json!(1_000_064), &json!(true)));
        // Still the same grounding an hour later.
        assert_eq!((&list[1]["squawk"], &list[1]["last"], &list[1]["serious"]), (&json!("aground"), &json!(1_004_000), &json!(false)));
        assert!(log.csv().lines().nth(3).unwrap().ends_with(",\"'=GALE, \"\"WIGHT\"\"\""), "{}", log.csv());
        assert_eq!(Emergencies::new(settings).list(), list);

        // A flood of messages does not push out an emergency.
        let note = |n: usize| Entry { id: n.to_string(), code: "safety".into(), ..log.entries[1].clone() };
        let flood = (0..MOST + 50).map(note).collect();
        log.take_in(flood, 1_004_100);
        assert_eq!((log.count(), log.entries[0].code.as_str()), (MOST, "mob"));
        let _ = std::fs::remove_dir_all(folder);
    }
}
