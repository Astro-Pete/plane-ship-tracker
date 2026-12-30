//! Remembers between runs where the receiver is, what was viewed and which dongle does what.

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::PathBuf;

use anyhow::{Context, Result};
use serde_json::{Value, json};

use crate::aircraft::cpr::LatLon;
use crate::feed::FeedChoice;
use crate::history::HistoryChoice;
use crate::lookup::{LookupChoice, Usage};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Aircraft,
    Ships,
    /// Both at once with two dongles, or in turn with one.
    Both,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Aircraft => "aircraft",
            Mode::Ships => "ships",
            Mode::Both => "both",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Mode::Aircraft, Mode::Ships, Mode::Both].into_iter().find(|m| m.name() == name)
    }
}

/// Something for each kind of reception, such as the dongle that does it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Jobs {
    pub aircraft: Option<String>,
    pub ships: Option<String>,
}

impl Jobs {
    pub fn get(&self, kind: Mode) -> Option<&String> {
        match kind {
            Mode::Aircraft => self.aircraft.as_ref(),
            Mode::Ships => self.ships.as_ref(),
            Mode::Both => None,
        }
    }

    pub fn set(&mut self, kind: Mode, value: Option<String>) {
        match kind {
            Mode::Aircraft => self.aircraft = value,
            Mode::Ships => self.ships = value,
            Mode::Both => {}
        }
    }

    pub fn job_of(&self, value: &str) -> Option<Mode> {
        [Mode::Aircraft, Mode::Ships].into_iter().find(|&k| self.get(k).is_some_and(|v| v == value))
    }
}

/// How to set the gain. If automatic, `db` is the present value or where to start.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GainChoice {
    pub auto: bool,
    pub db: f32,
}

/// Seconds that one dongle spends on each kind when doing both. Aircraft send their position twice
/// a second, so a short visit finds them all; ships send theirs every few seconds to minutes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Turns {
    pub aircraft: u64,
    pub ships: u64,
}

impl Default for Turns {
    fn default() -> Self {
        Self { aircraft: 10, ships: 20 }
    }
}

impl Turns {
    pub fn parse(v: &Value) -> Option<Self> {
        let seconds = |name: &str| v[name].as_u64().filter(|s| (5..=300).contains(s));
        Some(Self { aircraft: seconds("aircraft")?, ships: seconds("ships")? })
    }

    pub fn to_json(self) -> Value {
        json!({ "aircraft": self.aircraft, "ships": self.ships })
    }
}

#[derive(Clone)]
pub struct Settings(PathBuf);

impl Settings {
    /// In the user's settings folder, e.g. ~/Library/Application Support on a Mac.
    pub fn in_settings_folder() -> Result<Self> {
        let folder = dirs::config_dir().context("no settings folder on this system")?;
        Ok(Self(folder.join("plane-ship-tracker").join("receiver.json")))
    }

    pub fn at(path: PathBuf) -> Self {
        Self(path)
    }

    pub fn load(&self) -> Result<Option<LatLon>> {
        let text = match fs::read_to_string(&self.0) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            other => other.with_context(|| format!("could not read {}", self.0.display()))?,
        };
        let value = serde_json::from_str(&text).ok();
        value
            .as_ref()
            .and_then(parse)
            .map(Some)
            .with_context(|| format!("{} is not a valid location; delete it to continue", self.0.display()))
    }

    fn mode_path(&self) -> PathBuf {
        self.0.with_file_name("mode.txt")
    }

    pub fn load_mode(&self) -> Mode {
        let text = fs::read_to_string(self.mode_path()).unwrap_or_default();
        Mode::from_name(text.trim()).unwrap_or(Mode::Aircraft)
    }

    pub fn save_mode(&self, mode: Mode) -> Result<()> {
        let path = self.mode_path();
        fs::create_dir_all(path.parent().unwrap_or(&path))
            .and_then(|_| fs::write(&path, mode.name()))
            .with_context(|| format!("could not update {}", path.display()))
    }

    fn jobs_path(&self) -> PathBuf {
        self.0.with_file_name("dongles.json")
    }

    pub fn load_jobs(&self) -> Jobs {
        let text = fs::read_to_string(self.jobs_path()).unwrap_or_default();
        let value: Value = serde_json::from_str(&text).unwrap_or_default();
        let key = |name: &str| value[name].as_str().map(String::from);
        Jobs { aircraft: key("aircraft"), ships: key("ships") }
    }

    pub fn save_jobs(&self, jobs: &Jobs) -> Result<()> {
        let path = self.jobs_path();
        let text = json!({ "aircraft": jobs.aircraft, "ships": jobs.ships }).to_string();
        fs::create_dir_all(path.parent().unwrap_or(&path))
            .and_then(|_| fs::write(&path, text))
            .with_context(|| format!("could not update {}", path.display()))
    }

    fn gain_path(&self) -> PathBuf {
        self.0.with_file_name("gain.json")
    }

    /// For aircraft and for ships. Automatic, starting from the maximum, unless saved otherwise.
    pub fn load_gains(&self) -> [GainChoice; 2] {
        let text = fs::read_to_string(self.gain_path()).unwrap_or_default();
        let value: Value = serde_json::from_str(&text).unwrap_or_default();
        ["aircraft", "ships"].map(|kind| {
            let v = &value[kind];
            let db = v["db"].as_f64().filter(|db| (0.0..=100.0).contains(db)).unwrap_or(100.0);
            GainChoice { auto: v["auto"].as_bool().unwrap_or(true), db: db as f32 }
        })
    }

    pub fn save_gains(&self, [aircraft, ships]: [GainChoice; 2]) -> Result<()> {
        let path = self.gain_path();
        // An automatic gain is found afresh each time.
        let entry = |g: GainChoice| if g.auto { json!({ "auto": true }) } else { json!({ "auto": false, "db": g.db }) };
        let text = json!({ "aircraft": entry(aircraft), "ships": entry(ships) }).to_string();
        fs::create_dir_all(path.parent().unwrap_or(&path))
            .and_then(|_| fs::write(&path, text))
            .with_context(|| format!("could not update {}", path.display()))
    }

    fn turns_path(&self) -> PathBuf {
        self.0.with_file_name("turns.json")
    }

    pub fn load_turns(&self) -> Turns {
        let text = fs::read_to_string(self.turns_path()).unwrap_or_default();
        serde_json::from_str(&text).ok().as_ref().and_then(Turns::parse).unwrap_or_default()
    }

    pub fn save_turns(&self, turns: Turns) -> Result<()> {
        let path = self.turns_path();
        fs::create_dir_all(path.parent().unwrap_or(&path))
            .and_then(|_| fs::write(&path, turns.to_json().to_string()))
            .with_context(|| format!("could not update {}", path.display()))
    }

    pub fn history_folder(&self) -> PathBuf {
        self.0.with_file_name("history")
    }

    fn history_path(&self) -> PathBuf {
        self.0.with_file_name("history.json")
    }

    pub fn load_history(&self) -> HistoryChoice {
        let text = fs::read_to_string(self.history_path()).unwrap_or_default();
        serde_json::from_str(&text).ok().as_ref().and_then(HistoryChoice::parse).unwrap_or_default()
    }

    pub fn save_history(&self, choice: HistoryChoice) -> Result<()> {
        let path = self.history_path();
        fs::create_dir_all(path.parent().unwrap_or(&path))
            .and_then(|_| fs::write(&path, choice.to_json().to_string()))
            .with_context(|| format!("could not update {}", path.display()))
    }

    fn emergencies_path(&self) -> PathBuf {
        self.0.with_file_name("emergencies.json")
    }

    pub fn load_emergencies(&self) -> Value {
        let text = fs::read_to_string(self.emergencies_path()).unwrap_or_default();
        serde_json::from_str(&text).unwrap_or_default()
    }

    /// Replaces the file in one step, so that losing power cannot damage it.
    pub fn save_emergencies(&self, list: &Value) -> Result<()> {
        let path = self.emergencies_path();
        let new = path.with_extension("new");
        fs::create_dir_all(path.parent().unwrap_or(&path))
            .and_then(|_| fs::write(&new, list.to_string()))
            .and_then(|_| fs::rename(&new, &path))
            .with_context(|| format!("could not update {}", path.display()))
    }

    fn feed_path(&self) -> PathBuf {
        self.0.with_file_name("feed.json")
    }

    /// Nothing is passed on unless it was chosen and saved.
    pub fn load_feed(&self) -> FeedChoice {
        let text = fs::read_to_string(self.feed_path()).unwrap_or_default();
        serde_json::from_str(&text).ok().as_ref().and_then(FeedChoice::parse).unwrap_or_default()
    }

    pub fn save_feed(&self, choice: &FeedChoice) -> Result<()> {
        let path = self.feed_path();
        fs::create_dir_all(path.parent().unwrap_or(&path))
            .and_then(|_| fs::write(&path, choice.to_json().to_string()))
            .with_context(|| format!("could not update {}", path.display()))
    }

    fn lookups_path(&self) -> PathBuf {
        self.0.with_file_name("lookups.json")
    }

    pub fn load_lookups(&self) -> LookupChoice {
        let text = fs::read_to_string(self.lookups_path()).unwrap_or_default();
        LookupChoice::from_saved(&serde_json::from_str(&text).unwrap_or_default())
    }

    /// Holds keys, so other users of this computer may not read it.
    pub fn save_lookups(&self, choice: &LookupChoice) -> Result<()> {
        let path = self.lookups_path();
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        fs::create_dir_all(path.parent().unwrap_or(&path))
            .and_then(|_| options.open(&path)?.write_all(choice.to_saved().to_string().as_bytes()))
            .with_context(|| format!("could not update {}", path.display()))
    }

    fn usage_path(&self) -> PathBuf {
        self.0.with_file_name("lookups-used.json")
    }

    pub fn load_usage(&self) -> Usage {
        let text = fs::read_to_string(self.usage_path()).unwrap_or_default();
        let v: Value = serde_json::from_str(&text).unwrap_or_default();
        Usage { month: v["month"].as_str().unwrap_or_default().into(), used: v["used"].as_u64().unwrap_or(0) }
    }

    pub fn save_usage(&self, usage: &Usage) -> Result<()> {
        let path = self.usage_path();
        let text = json!({ "month": usage.month, "used": usage.used }).to_string();
        fs::create_dir_all(path.parent().unwrap_or(&path))
            .and_then(|_| fs::write(&path, text))
            .with_context(|| format!("could not update {}", path.display()))
    }

    /// Saves a location, or forgets it.
    pub fn save(&self, location: Option<LatLon>) -> Result<()> {
        let result = match location {
            Some(l) => fs::create_dir_all(self.0.parent().unwrap_or(&self.0))
                .and_then(|_| fs::write(&self.0, json!({ "lat": l.lat, "lon": l.lon }).to_string())),
            None => match fs::remove_file(&self.0) {
                Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
                other => other,
            },
        };
        result.with_context(|| format!("could not update {}", self.0.display()))
    }
}

/// Reads `{"lat": .., "lon": ..}`, rejecting impossible coordinates.
pub fn parse(value: &Value) -> Option<LatLon> {
    let l = LatLon { lat: value["lat"].as_f64()?, lon: value["lon"].as_f64()? };
    valid(l).then_some(l)
}

pub fn valid(l: LatLon) -> bool {
    l.lat.abs() <= 90.0 && l.lon.abs() <= 180.0
}
