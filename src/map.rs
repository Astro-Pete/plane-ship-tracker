//! Serves the live map page and its data to a browser.

use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use anyhow::{Result, anyhow};
use serde_json::{Value, json};
use tiny_http::{Header, Method, Request, Response, Server};

use crate::access::Access;
use crate::aircraft::cpr::LatLon;
use crate::aircraft;
use crate::emergencies::Emergencies;
use crate::feed::{BEAST_PORT, FeedChoice, Feeds};
use crate::presence::Presence;
use crate::gain::GainControl;
use crate::history::{self, History, HistoryChoice};
use crate::lookup::{Lookups, is_callsign};
use crate::settings::{self, Jobs, Mode, Settings, Turns};
use crate::ships;
use crate::spectrum::Monitor;

const PAGE: &str = include_str!("../assets/map.html");
const ICON: &[u8] = include_bytes!("../assets/icon-256.png");
const JSON: &str = "application/json";
/// Lets the launcher recognise a tracker that is already running.
pub const IDENTITY: &str = "plane-ship-tracker";

/// Moored ships may report only every few minutes.
pub const SHIP_EXPIRY_S: f64 = 900.0;

/// Everything the page shows or changes.
pub struct Hub {
    pub aircraft: aircraft::tracker::SharedTracker,
    pub ships: ships::tracker::SharedTracker,
    mode: Mutex<Mode>,
    /// Whether the page chooses what to receive.
    switchable: bool,
    /// Which dongle should do what, when there are two.
    pub jobs: Mutex<Jobs>,
    /// The dongles in use now, by description. The same one twice if it is taking turns.
    pub receiving: Mutex<Jobs>,
    /// What a dongle that is taking turns is receiving at the moment.
    pub turn: Mutex<Option<Mode>>,
    /// How long a dongle doing both spends on each.
    pub turns: Mutex<Turns>,
    pub emergencies: Mutex<Emergencies>,
    /// Locked before the trackers, never while holding one.
    pub history: Mutex<History>,
    /// The signal on each band.
    pub aircraft_signal: Arc<Monitor>,
    pub ships_signal: Arc<Monitor>,
    /// For aircraft and for ships.
    pub gains: [Arc<GainControl>; 2],
    pub feeds: Arc<Feeds>,
    pub lookups: Lookups,
    pub settings: Settings,
    pub presence: Arc<Presence>,
}

impl Hub {
    /// If `switchable`, starts with what was viewed last; otherwise only aircraft are shown.
    pub fn new(location: Option<LatLon>, aircraft_expiry_s: f64, switchable: bool, settings: Settings) -> Self {
        Self {
            aircraft: Arc::new(Mutex::new(aircraft::tracker::Tracker::new(location, aircraft_expiry_s))),
            ships: Arc::new(Mutex::new(ships::tracker::Tracker::new(location, SHIP_EXPIRY_S))),
            mode: Mutex::new(if switchable { settings.load_mode() } else { Mode::Aircraft }),
            switchable,
            jobs: Mutex::new(settings.load_jobs()),
            receiving: Mutex::default(),
            turn: Mutex::default(),
            turns: Mutex::new(settings.load_turns()),
            emergencies: Mutex::new(Emergencies::new(settings.clone())),
            history: Mutex::new(History::new(settings.clone())),
            aircraft_signal: Arc::new(aircraft::monitor()),
            ships_signal: Arc::new(ships::monitor()),
            gains: settings.load_gains().map(|g| Arc::new(GainControl::new(g))),
            feeds: Arc::new(Feeds::new(settings.load_feed())),
            lookups: Lookups::new(settings.clone()),
            settings,
            presence: Arc::default(),
        }
    }

    /// What the user asked to see.
    pub fn chosen_mode(&self) -> Mode {
        *self.mode.lock().unwrap()
    }

    pub fn choose(&self, mode: Mode) -> Result<()> {
        *self.mode.lock().unwrap() = mode;
        self.settings.save_mode(mode)
    }

    fn two_dongles(&self) -> bool {
        let r = self.receiving.lock().unwrap();
        r.aircraft.is_some() && r.ships.is_some() && r.aircraft != r.ships
    }

    pub fn swap_dongles(&self) -> Result<()> {
        let mut jobs = self.jobs.lock().unwrap();
        *jobs = Jobs { aircraft: jobs.ships.take(), ships: jobs.aircraft.take() };
        self.settings.save_jobs(&jobs)
    }

    fn set_gain(&self, kind: usize, auto: bool, db: Option<f32>) -> Result<()> {
        self.gains[kind].choose(auto, db);
        self.settings.save_gains([self.gains[0].choice(), self.gains[1].choice()])
    }

    /// Lets other programs have the messages, if chosen, now or later.
    pub fn start_feeds(&self, access: &Access) {
        self.feeds.start(access.listen_on(), BEAST_PORT);
    }

    fn set_feed(&self, choice: FeedChoice) -> Result<()> {
        self.settings.save_feed(&choice)?;
        self.feeds.choose(choice);
        Ok(())
    }

    fn set_turns(&self, turns: Turns) -> Result<()> {
        *self.turns.lock().unwrap() = turns;
        self.settings.save_turns(turns)
    }

    fn set_receiver(&self, receiver: Option<LatLon>) {
        self.aircraft.lock().unwrap().set_receiver(receiver);
        self.ships.lock().unwrap().receiver = receiver;
    }
}

/// Starts the server in the background and returns the page address on this computer.
pub fn serve(hub: Arc<Hub>, port: u16, access: Access) -> Result<String> {
    let server = Server::http((access.listen_on(), port))
        .map_err(|e| anyhow!("could not serve the map on port {port}: {e}\nTry another with --port"))?;
    thread::spawn(move || {
        for request in server.incoming_requests() {
            let (hub, access) = (hub.clone(), access.clone());
            // Separately, so that a device that stops responding holds up nobody else.
            let started = thread::Builder::new().spawn(move || answer(&hub, &access, request));
            if let Err(e) = started {
                eprintln!("could not answer a request: {e}");
            }
        }
    });
    Ok(format!("http://localhost:{port}"))
}

fn answer(hub: &Hub, access: &Access, mut request: Request) {
    let header = |name: &'static str| {
        let found = request.headers().iter().find(|h| h.field.equiv(name));
        found.map_or(String::new(), |h| h.value.to_string())
    };
    let (host, sent_type) = (header("Host"), header("Content-Type"));
    let allowed = access.allows(&host, request.remote_addr().map(|a| a.ip()));
    if allowed && request.url() == "/api/alive" {
        return hold_open(request, &hub.presence);
    }
    if allowed && *request.method() == Method::Get && request.url().split('?').next() == Some("/history.csv") {
        let (from, to) = period(request.url());
        let csv = hub.history.lock().unwrap().csv(from, to);
        let header = |k: &str, v: &str| Header::from_bytes(k, v).expect("static header");
        let headers = vec![header("Content-Type", "text/csv; charset=utf-8"), header("Cache-Control", "no-store")];
        // The length is not known until it has all been read.
        let _ = request.respond(Response::new(200.into(), headers, csv, None, None));
        return;
    }
    let (status, content_type, body) = if !allowed {
        (403, "text/plain", "Forbidden".into())
    } else if *request.method() == Method::Post {
        let mut body = String::new();
        // An unreadable body is left empty and rejected as invalid.
        let _ = request.as_reader().take(1024).read_to_string(&mut body);
        change(hub, request.url(), &sent_type, &body)
    } else if request.url() == "/api/identity" {
        hub.presence.expect_page();
        (200, "text/plain", IDENTITY.into())
    } else {
        respond(hub, request.url())
    };
    let body = if content_type == "image/png" { ICON.to_vec() } else { body.into_bytes() };
    let header = |k: &str, v: &str| Header::from_bytes(k, v).expect("static header");
    let response = Response::from_data(body)
        .with_status_code(status)
        .with_header(header("Content-Type", content_type))
        .with_header(header("Cache-Control", "no-store"));
    // The browser may have gone away; nothing to do about it.
    let _ = request.respond(response);
}

/// Keeps an event stream open for as long as the page is. Unlike the page's regular
/// requests, this is unaffected by browsers slowing down hidden tabs.
fn hold_open(request: Request, presence: &Presence) {
    let mut out = request.into_writer();
    let mut send = |text: &str| out.write_all(text.as_bytes()).and_then(|_| out.flush());
    presence.page_opened();
    let mut result = send(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
    );
    // Writing fails once the page has gone.
    while result.is_ok() {
        thread::sleep(Duration::from_secs(1));
        result = send(":\n\n");
    }
    presence.page_closed();
}

type Reply = (u16, &'static str, String);

fn change(hub: &Hub, url: &str, content_type: &str, body: &str) -> Reply {
    // Browsers will not let another website send this type without our consent.
    if content_type != JSON {
        return (415, "text/plain", "Expected JSON".into());
    }
    let value = serde_json::from_str::<Value>(body);
    // These ask other services, so only about aircraft that are being received.
    if let (true, "/api/flight" | "/api/route", Ok(v)) = (hub.switchable, url, &value) {
        return look_up(hub, url, v).map_or((400, "text/plain", "Not an aircraft being received".into()), |v| (200, JSON, v.to_string()));
    }
    let saved = match (url, value) {
        // The location as {"lat", "lon"}, or null to forget it.
        ("/api/receiver", Ok(v)) if v.is_null() || settings::parse(&v).is_some() => {
            let receiver = settings::parse(&v);
            hub.settings.save(receiver).map(|_| hub.set_receiver(receiver))
        }
        ("/api/receiver", _) => return (400, "text/plain", "Invalid location".into()),
        ("/api/mode", Ok(v)) if hub.switchable => match v.as_str().and_then(Mode::from_name) {
            Some(mode) => hub.choose(mode),
            None => return (400, "text/plain", "Unknown mode".into()),
        },
        // For example {"of": "ships", "auto": false, "db": 38.6}
        ("/api/gain", Ok(v)) if hub.switchable => {
            let kind = ["aircraft", "ships"].iter().position(|k| v["of"] == **k);
            let db = v["db"].as_f64().filter(|db| (0.0..=100.0).contains(db)).map(|db| db as f32);
            match (kind, v["auto"].as_bool()) {
                (Some(kind), Some(auto)) if auto || db.is_some() => hub.set_gain(kind, auto, db),
                _ => return (400, "text/plain", "Invalid gain".into()),
            }
        }
        // Seconds, for example {"aircraft": 10, "ships": 20}
        ("/api/turns", Ok(v)) if hub.switchable => match Turns::parse(&v) {
            Some(turns) => hub.set_turns(turns),
            None => return (400, "text/plain", "each must be a whole number of seconds from 5 to 300".into()),
        },
        // Forgets them all.
        ("/api/emergencies", Ok(Value::Null)) if hub.switchable => hub.emergencies.lock().unwrap().clear(),
        // For example {"on": true, "days": 1}, or null to delete it all.
        ("/api/history", Ok(Value::Null)) if hub.switchable => hub.history.lock().unwrap().clear(),
        ("/api/history", Ok(v)) if hub.switchable => match HistoryChoice::parse(&v) {
            Some(choice) => hub.history.lock().unwrap().choose(choice),
            None => return (400, "text/plain", "keep it for 1 to 7 days".into()),
        },
        // For example {"aircraft": true, "ships": ["host:port"]}
        ("/api/feed", Ok(v)) if hub.switchable => match FeedChoice::parse(&v) {
            Some(choice) => hub.set_feed(choice),
            None => return (400, "text/plain", "each address must look like data.example.com:1234, with up to 5 of them".into()),
        },
        // For example {"flightaware": {"key": "..", "limit": 1000}} or {"custom": null}
        ("/api/lookups", Ok(v)) if hub.switchable => match hub.lookups.choose(&v) {
            Ok(()) => Ok(()),
            Err(e) => return (400, "text/plain", format!("{e:#}")),
        },
        ("/api/swap", Ok(_)) if hub.two_dongles() => hub.swap_dongles(),
        _ => return (404, "text/plain", "Not found".into()),
    };
    match saved {
        Ok(()) => (200, JSON, "true".into()),
        Err(e) => (500, "text/plain", format!("{e:#}")),
    }
}

/// {"id", "registration"} for a flight, or {"callsign"} for the usual route from the user's own source.
fn look_up(hub: &Hub, url: &str, v: &Value) -> Option<Value> {
    let heard: Vec<(String, String)> = {
        let t = hub.aircraft.lock().unwrap();
        t.confirmed().filter_map(|a| Some((format!("{:06X}", a.icao), a.callsign.clone()?))).collect()
    };
    if url == "/api/route" {
        let (_, callsign) = heard.iter().find(|(_, callsign)| v["callsign"] == **callsign && is_callsign(callsign))?;
        return Some(hub.lookups.route(callsign));
    }
    let (id, callsign) = heard.iter().find(|(id, callsign)| v["id"] == **id && is_callsign(callsign))?;
    Some(hub.lookups.flight(id, callsign, v["registration"].as_str()))
}

fn respond(hub: &Hub, url: &str) -> Reply {
    match url.split('?').next().unwrap_or_default() {
        "/" => (200, "text/html; charset=utf-8", PAGE.into()),
        // Sent in place of the text body.
        "/icon.png" => (200, "image/png", String::new()),
        "/api/identity" => (200, "text/plain", IDENTITY.into()),
        "/api/state" => (200, JSON, state(hub).to_string()),
        "/api/spectrum" => (200, JSON, spectrum(hub, url).to_string()),
        "/api/emergencies" => (200, JSON, hub.emergencies.lock().unwrap().list().to_string()),
        "/emergencies.csv" => (200, "text/csv; charset=utf-8", hub.emergencies.lock().unwrap().csv()),
        "/api/history" => (200, JSON, past(hub, url).to_string()),
        "/api/trails" => (200, JSON, trails(hub).to_string()),
        _ => (404, "text/plain", "Not found".into()),
    }
}

fn gain(control: &GainControl) -> Value {
    let choice = control.choice();
    // Whole tenths, as f32 has no exact decimals.
    let tenths = |db: f32| (db as f64 * 10.0).round() / 10.0;
    let steps: Vec<f64> = control.steps().into_iter().map(tenths).collect();
    json!({ "auto": choice.auto, "db": tenths(choice.db), "steps": steps })
}

fn option<'a>(url: &'a str, name: &str) -> Option<&'a str> {
    let (_, query) = url.split_once('?')?;
    query.split('&').find_map(|part| part.strip_prefix(name)?.strip_prefix('='))
}

/// For example /api/spectrum?of=ships&after=120
fn spectrum(hub: &Hub, url: &str) -> Value {
    let monitor = if option(url, "of") == Some("ships") { &hub.ships_signal } else { &hub.aircraft_signal };
    monitor.rows_after(option(url, "after").and_then(|n| n.parse().ok()).unwrap_or(0))
}

/// For example /history.csv?from=1798761599&to=1798765199, either of which may be left out.
fn period(url: &str) -> (u64, u64) {
    let time = |name| option(url, name).and_then(|t| t.parse().ok());
    (time("from").unwrap_or(0), time("to").unwrap_or(u64::MAX))
}

/// The hour that includes a time, for example /api/history?at=1798761599
fn past(hub: &Hub, url: &str) -> Value {
    let time = option(url, "at").and_then(|t| t.parse().ok()).unwrap_or(0);
    let found = hub.history.lock().unwrap().hour(time);
    found.map_or(Value::Null, |(hour, path)| history::hour_json(hour, &path))
}

fn state(hub: &Hub) -> Value {
    let mode = hub.chosen_mode();
    let mut now = 0.0;
    let mut problems = Vec::new();
    let mut items = Vec::new();
    let mut receiver = None;
    if mode != Mode::Ships {
        let t = hub.aircraft.lock().unwrap();
        now = t.now();
        problems.extend(t.problem.iter().map(|p| ("Aircraft", p.clone())));
        receiver = t.receiver();
        items.extend(aircraft_list(&t));
    }
    if mode != Mode::Aircraft {
        let t = hub.ships.lock().unwrap();
        now = f64::max(now, t.now);
        problems.extend(t.problem.iter().map(|p| ("Ships", p.clone())));
        receiver = t.receiver;
        items.extend(ship_list(&t));
    }
    // One dongle doing both has the same problem with each.
    let differ = problems.windows(2).any(|p| p[0].1 != p[1].1) || problems.len() == 1;
    let problem = match mode {
        Mode::Both if differ => problems.iter().map(|(kind, p)| format!("{kind}: {p}")).collect::<Vec<_>>().join(". "),
        _ => problems.into_iter().next().map(|(_, p)| p).unwrap_or_default(),
    };
    let receiving = hub.receiving.lock().unwrap().clone();
    json!({
        "mode": mode.name(),
        "switchable": hub.switchable,
        "version": env!("CARGO_PKG_VERSION"),
        // Set only when each kind has its own dongle.
        "dongles": hub.two_dongles().then(|| json!({ "aircraft": receiving.aircraft, "ships": receiving.ships })),
        "receiving": { "aircraft": receiving.aircraft, "ships": receiving.ships },
        // What one dongle is receiving at the moment, if it is taking turns.
        "turn": hub.turn.lock().unwrap().map(Mode::name),
        "turns": hub.switchable.then(|| hub.turns.lock().unwrap().to_json()),
        // Whatever is being viewed.
        "alerts": ([alerts(&hub.aircraft.lock().unwrap()), ship_alerts(&hub.ships.lock().unwrap())].concat()),
        "emergencies": hub.emergencies.lock().unwrap().count(),
        "history": hub.switchable.then(|| hub.history.lock().unwrap().state()),
        "signal": { "aircraft": hub.aircraft_signal.summary(), "ships": hub.ships_signal.summary() },
        // The steps are empty until a dongle has been opened.
        "gain": { "aircraft": gain(&hub.gains[0]), "ships": gain(&hub.gains[1]) },
        "feed": hub.switchable.then(|| hub.feeds.state()),
        "lookups": hub.switchable.then(|| hub.lookups.state()),
        "now": now,
        "problem": (!problem.is_empty()).then_some(problem),
        "receiver": receiver.map(|r| [r.lat, r.lon]),
        "items": items,
    })
}

/// Aircraft with an emergency squawk now.
fn alerts(tracker: &aircraft::tracker::Tracker) -> Vec<Value> {
    let alert = |a: &aircraft::tracker::Aircraft| {
        Some(json!({ "id": format!("{:06X}", a.icao), "callsign": a.callsign, "squawk": a.alert()? }))
    };
    tracker.confirmed().filter_map(alert).collect()
}

/// Distress beacons that are active. They have their kind in place of a squawk.
fn ship_alerts(tracker: &ships::tracker::Tracker) -> Vec<Value> {
    let alert = |s: &ships::tracker::Ship| {
        Some(json!({ "id": format!("{:09}", s.mmsi), "callsign": s.particulars.name, "squawk": s.alert()? }))
    };
    tracker.ships().filter_map(alert).collect()
}

fn aircraft_list(tracker: &aircraft::tracker::Tracker) -> Vec<Value> {
    let now = tracker.now();
    tracker
        .confirmed()
        .map(|a| {
            json!({
                "what": "aircraft",
                "id": format!("{:06X}", a.icao),
                "callsign": a.callsign,
                "category": a.category,
                "squawk": a.squawk,
                "emergency": a.emergency,
                "alert": a.alert(),
                "altitude_ft": a.altitude_ft,
                "on_ground": a.on_ground,
                "speed_kt": a.speed_kt,
                "airspeed": a.airspeed,
                "heading": a.heading,
                "vertical_fpm": a.vertical_fpm,
                "position": a.fix.map(|f| [f.at.lat, f.at.lon]),
                "position_age": a.fix.map(|f| now - f.time),
                "distance_nm": tracker.distance_nm(a),
                "rssi_dbfs": a.rssi_dbfs,
                "messages": a.messages,
                "age": now - a.last_seen,
            })
        })
        .collect()
}

fn ship_list(tracker: &ships::tracker::Tracker) -> Vec<Value> {
    let now = tracker.now;
    tracker
        .ships()
        .map(|s| {
            let (m, p) = (&s.motion, &s.particulars);
            json!({
                "what": "ship",
                "id": format!("{:09}", s.mmsi),
                "name": p.name,
                "callsign": p.callsign,
                "imo": p.imo,
                "station": ships::message::station(s.mmsi),
                "type_code": p.ship_type,
                "type": p.ship_type.map(ships::message::ship_type_name),
                "status": m.status,
                "alert": s.alert(),
                "notice": s.notice(),
                "safety": s.safety.as_ref().map(|(text, _)| text),
                "speed_kt": m.speed_kt,
                "course": m.course,
                "heading": m.heading,
                "length_m": p.length_m,
                "width_m": p.width_m,
                "draught_m": p.draught_m,
                "destination": p.destination,
                "eta": p.eta,
                "position": m.position.map(|at| [at.lat, at.lon]),
                "position_age": s.position_time.map(|t| now - t),
                "distance_nm": tracker.distance_nm(s),
                "rssi_dbfs": s.rssi_dbfs,
                "messages": s.messages,
                "age": now - s.last_seen,
            })
        })
        .collect()
}

/// Trails are fetched only when the page loads or wakes up; it extends them itself.
fn trails(hub: &Hub) -> Value {
    let points = |trail: &[LatLon]| json!(trail.iter().map(|p| [p.lat, p.lon]).collect::<Vec<_>>());
    let mode = hub.chosen_mode();
    let mut all = serde_json::Map::new();
    if mode != Mode::Ships {
        let t = hub.aircraft.lock().unwrap();
        all.extend(t.confirmed().map(|a| (format!("{:06X}", a.icao), points(&a.trail))));
    }
    if mode != Mode::Aircraft {
        let t = hub.ships.lock().unwrap();
        all.extend(t.ships().map(|s| (format!("{:09}", s.mmsi), points(&s.trail))));
    }
    all.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aircraft::message::Frame;
    use crate::ships::demod::Channel;

    fn hub(name: &str) -> Hub {
        let receiver = Some(LatLon { lat: 52.0, lon: 4.0 });
        let mut planes = aircraft::tracker::Tracker::new(receiver, 60.0);
        let even = [0x8D, 0x40, 0x62, 0x1D, 0x58, 0xC3, 0x82, 0xD6, 0x90, 0xC8, 0xAC, 0x28, 0x63, 0xA7];
        let odd = [0x8D, 0x40, 0x62, 0x1D, 0x58, 0xC3, 0x86, 0x43, 0x5C, 0xC4, 0x12, 0x69, 0x2A, 0xD6];
        for (time, bytes) in [(0.0, odd), (1.0, even)] {
            planes.update(&Frame { icao: 0x40621D, bytes: bytes.to_vec(), time, rssi_dbfs: -20.0 });
        }
        planes.expire(3.0);
        let mut boats = ships::tracker::Tracker::new(receiver, 60.0);
        // MMSI 477553000, moored at 47.5828, -122.3458.
        let moored = vec![
            0x04, 0x71, 0xDB, 0x85, 0xA1, 0x40, 0x00, 0x05, 0xCF, 0xF1, 0xFA, 0x1B, 0x3A, 0x24, 0x41, 0xFE, 0x5A,
            0x9E, 0x02, 0x46, 0xD8,
        ];
        for time in [0.0, 1.0] {
            boats.update(&ships::demod::Frame { channel: Channel::A, bytes: moored.clone(), time, rssi_dbfs: -20.0 });
        }
        boats.expire(3.0);
        let folder = std::env::temp_dir().join(format!("tracker-test-{name}-{}", std::process::id()));
        Hub {
            aircraft: Arc::new(Mutex::new(planes)),
            ships: Arc::new(Mutex::new(boats)),
            ..Hub::new(receiver, 60.0, true, Settings::at(folder.join("receiver.json")))
        }
    }

    fn get(hub: &Hub, url: &str) -> Value {
        let (status, _, body) = respond(hub, url);
        assert_eq!(status, 200);
        serde_json::from_str(&body).unwrap()
    }

    #[test]
    fn gain_is_changed_and_saved() {
        let mut h = hub("gain");
        assert_eq!(get(&h, "/api/state")["gain"]["ships"]["auto"], true);
        h.gains[1].begin(&[0, 297, 386, 496]);
        let post = |h: &Hub, body| change(h, "/api/gain", JSON, body).0;
        assert_eq!(post(&h, r#"{"of":"ships","auto":false,"db":38}"#), 200);
        let v = get(&h, "/api/state");
        assert_eq!(v["gain"]["ships"], json!({ "auto": false, "db": 38.6, "steps": [0.0, 29.7, 38.6, 49.6] }));
        assert_eq!(v["gain"]["aircraft"]["auto"], true);
        let [aircraft, ships] = h.settings.load_gains();
        assert!(aircraft.auto && !ships.auto && ships.db == 38.6);
        for bad in [r#"{"of":"boats","auto":true}"#, r#"{"of":"ships","auto":false}"#, r#"{"of":"ships","auto":false,"db":-5}"#] {
            assert_eq!(post(&h, bad), 400, "{bad}");
        }
        h.switchable = false;
        assert_eq!(post(&h, r#"{"of":"ships","auto":true}"#), 404);
    }

    #[test]
    fn only_received_aircraft_can_be_looked_up() {
        let mut h = hub("lookups");
        assert_eq!(get(&h, "/api/state")["lookups"], json!({ "flightaware": null, "custom": null }));
        assert_eq!(change(&h, "/api/lookups", JSON, r#"{"flightaware":{"key":"secret","limit":5}}"#).0, 200);
        let v = get(&h, "/api/state");
        assert_eq!(v["lookups"]["flightaware"], json!({ "limit": 5, "used": 0 }));
        assert!(!v.to_string().contains("secret"));
        assert!(h.settings.load_lookups() != Default::default());
        // Not received, or without a callsign yet.
        for id in ["ABCDEF", "40621D"] {
            assert_eq!(change(&h, "/api/flight", JSON, &json!({ "id": id }).to_string()).0, 400);
        }
        assert_eq!(change(&h, "/api/route", JSON, r#"{"callsign":"BAW1"}"#).0, 400);
        assert_eq!(change(&h, "/api/lookups", JSON, r#"{"custom":{"name":"x","url":"http://a/{callsign}"}}"#).0, 400);
        h.switchable = false;
        assert_eq!(change(&h, "/api/flight", JSON, r#"{"id":"40621D"}"#).0, 404);
        assert_eq!(change(&h, "/api/lookups", JSON, "{}").0, 404);
        assert!(get(&h, "/api/state")["lookups"].is_null());
    }

    #[test]
    fn turns_are_changed_and_saved() {
        let mut h = hub("turns");
        assert_eq!(get(&h, "/api/state")["turns"], json!({ "aircraft": 10, "ships": 20 }));
        let post = |h: &Hub, body| change(h, "/api/turns", JSON, body).0;
        assert_eq!(post(&h, r#"{"aircraft":60,"ships":15}"#), 200);
        assert_eq!(h.settings.load_turns(), Turns { aircraft: 60, ships: 15 });
        for bad in [r#"{"aircraft":4,"ships":15}"#, r#"{"aircraft":10}"#, r#"{"aircraft":10,"ships":301}"#, "null"] {
            assert_eq!(post(&h, bad), 400, "{bad}");
        }
        assert_eq!(get(&h, "/api/state")["alerts"], json!([]));
        assert_eq!(get(&h, "/api/emergencies"), json!([]));
        assert!(respond(&h, "/emergencies.csv").2.starts_with("first_heard_utc,"));
        h.switchable = false;
        assert_eq!(post(&h, r#"{"aircraft":60,"ships":15}"#), 404);
        assert_eq!(change(&h, "/api/emergencies", JSON, "null").0, 404);
    }

    #[test]
    fn history_is_kept_until_switched_off() {
        let mut h = hub("history");
        let post = |h: &Hub, body| change(h, "/api/history", JSON, body).0;
        h.history.lock().unwrap().check(&h.aircraft, &h.ships);
        let v = get(&h, "/api/state");
        assert_eq!((&v["history"]["on"], &v["history"]["days"]), (&json!(true), &json!(1)));
        let at = v["history"]["first"].as_u64().unwrap();
        let hour = get(&h, &format!("/api/history?at={at}"));
        assert_eq!(hour["items"].as_object().unwrap().len(), 2, "{hour}");
        assert_eq!(hour["items"]["477553000"]["details"][0][1]["status"], "Moored");
        assert!(get(&h, "/api/history?at=5").is_null() && get(&h, "/api/history?at=x").is_null());
        assert_eq!(period("/history.csv?from=5&to=9"), (5, 9));
        assert_eq!(post(&h, r#"{"on":false,"days":3}"#), 200);
        assert_eq!(h.settings.load_history(), HistoryChoice { on: false, days: 3 });
        assert_eq!(post(&h, r#"{"on":true,"days":8}"#), 400);
        assert_eq!(post(&h, "null"), 200);
        assert!(get(&h, "/api/state")["history"]["first"].is_null());
        h.switchable = false;
        assert_eq!(post(&h, "null"), 404);
    }

    #[test]
    fn feed_is_off_until_chosen_and_saved() {
        let mut h = hub("feed");
        assert_eq!(get(&h, "/api/state")["feed"]["aircraft"], false);
        let post = |h: &Hub, body| change(h, "/api/feed", JSON, body).0;
        assert_eq!(post(&h, r#"{"aircraft":true,"ships":["example.com:5000"]}"#), 200);
        let v = get(&h, "/api/state");
        assert_eq!((&v["feed"]["aircraft"], &v["feed"]["ships"][0]["to"]), (&json!(true), &json!("example.com:5000")));
        assert_eq!(h.settings.load_feed(), h.feeds.choice());
        assert_eq!(post(&h, r#"{"aircraft":true,"ships":["nonsense"]}"#), 400);
        h.switchable = false;
        assert_eq!(post(&h, r#"{"aircraft":false,"ships":[]}"#), 404);
        assert!(get(&h, "/api/state")["feed"].is_null());
    }

    #[test]
    fn serves_whichever_kind_is_being_received() {
        let h = hub("modes");
        let v = get(&h, "/api/state");
        let a = &v["items"][0];
        assert_eq!((v["mode"].as_str(), a["id"].as_str()), (Some("aircraft"), Some("40621D")));
        assert_eq!((a["altitude_ft"].as_i64(), a["position_age"].as_f64()), (Some(38000), Some(2.0)));
        assert!((a["position"][0].as_f64().unwrap() - 52.2572).abs() < 1e-4);
        assert_eq!(get(&h, "/api/trails")["40621D"].as_array().unwrap().len(), 1);

        assert_eq!(change(&h, "/api/mode", JSON, "\"boats\"").0, 400);
        assert_eq!(change(&h, "/api/mode", JSON, "\"ships\"").0, 200);
        assert_eq!(h.settings.load_mode(), Mode::Ships);
        let v = get(&h, "/api/state");
        let s = &v["items"][0];
        assert_eq!((v["mode"].as_str(), s["id"].as_str()), (Some("ships"), Some("477553000")));
        assert_eq!((s["status"].as_str(), s["position_age"].as_f64()), (Some("Moored"), Some(2.0)));
        assert_eq!(get(&h, "/api/trails")["477553000"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn shows_both_with_one_dongle_or_two() {
        let h = hub("both");
        // One dongle, taking turns.
        *h.receiving.lock().unwrap() = Jobs { aircraft: Some("One".into()), ships: Some("One".into()) };
        *h.turn.lock().unwrap() = Some(Mode::Ships);
        assert_eq!(change(&h, "/api/mode", JSON, "\"both\"").0, 200);
        for problem in [&mut h.aircraft.lock().unwrap().problem, &mut h.ships.lock().unwrap().problem] {
            *problem = Some("lost".into());
        }
        let v = get(&h, "/api/state");
        assert_eq!((v["turn"].as_str(), v["problem"].as_str()), (Some("ships"), Some("lost")));
        assert_eq!(v["items"].as_array().unwrap().len(), 2);
        h.aircraft.lock().unwrap().problem = None;
        assert_eq!(change(&h, "/api/swap", JSON, "null").0, 404);
        assert!(get(&h, "/api/state")["dongles"].is_null());

        *h.receiving.lock().unwrap() = Jobs { aircraft: Some("One".into()), ships: Some("Two".into()) };
        assert_eq!(change(&h, "/api/mode", JSON, "\"both\"").0, 200);
        h.ships.lock().unwrap().problem = Some("lost".into());
        let v = get(&h, "/api/state");
        assert_eq!((v["mode"].as_str(), v["problem"].as_str()), (Some("both"), Some("Ships: lost")));
        assert_eq!(v["dongles"]["ships"], "Two");
        let kinds: Vec<_> = v["items"].as_array().unwrap().iter().map(|i| i["what"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["aircraft", "ship"]);
        assert_eq!(get(&h, "/api/trails").as_object().unwrap().len(), 2);
    }

    #[test]
    fn refuses_other_paths() {
        let mut h = hub("paths");
        assert_eq!(respond(&h, "/etc/passwd").0, 404);
        h.switchable = false;
        assert_eq!(change(&h, "/api/mode", JSON, "\"ships\"").0, 404);
    }

    #[test]
    fn sets_saves_and_forgets_the_receiver() {
        let h = hub("receiver");
        let post = |kind, body| change(&h, "/api/receiver", kind, body).0;
        let current = || (h.aircraft.lock().unwrap().receiver(), h.ships.lock().unwrap().receiver);

        assert_eq!(post("text/plain", "null"), 415);
        assert_eq!(post(JSON, r#"{"lat":95,"lon":0}"#), 400);
        assert_eq!(post(JSON, "nonsense"), 400);
        let before = Some(LatLon { lat: 52.0, lon: 4.0 });
        assert_eq!(current(), (before, before));

        assert_eq!(post(JSON, r#"{"lat":50.5,"lon":-1.25}"#), 200);
        let expected = Some(LatLon { lat: 50.5, lon: -1.25 });
        assert_eq!(current(), (expected, expected));
        assert_eq!(h.settings.load().unwrap(), expected);

        assert_eq!(post(JSON, "null"), 200);
        assert_eq!(current(), (None, None));
        assert_eq!(h.settings.load().unwrap(), None);
    }
}
