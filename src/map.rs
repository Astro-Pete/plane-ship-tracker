//! Serves the live map page and its data to a browser on this computer.

use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use anyhow::{Result, anyhow};
use serde_json::{Value, json};
use tiny_http::{Header, Method, Request, Response, Server};

use crate::aircraft::cpr::LatLon;
use crate::aircraft;
use crate::presence::Presence;
use crate::settings::{self, Jobs, Mode, Settings};
use crate::ships;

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
    /// The dongles in use now, by description.
    pub receiving: Mutex<Jobs>,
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
            settings,
            presence: Arc::default(),
        }
    }

    /// What the user asked to see.
    pub fn chosen_mode(&self) -> Mode {
        *self.mode.lock().unwrap()
    }

    /// What can be shown: both kinds need a dongle each.
    fn mode(&self) -> Mode {
        match (self.chosen_mode(), &*self.receiving.lock().unwrap()) {
            (Mode::Both, Jobs { aircraft: None, ships: Some(_) }) => Mode::Ships,
            (Mode::Both, Jobs { ships: None, .. }) => Mode::Aircraft,
            (mode, _) => mode,
        }
    }

    fn two_dongles(&self) -> bool {
        let r = self.receiving.lock().unwrap();
        r.aircraft.is_some() && r.ships.is_some()
    }

    pub fn swap_dongles(&self) -> Result<()> {
        let mut jobs = self.jobs.lock().unwrap();
        *jobs = Jobs { aircraft: jobs.ships.take(), ships: jobs.aircraft.take() };
        self.settings.save_jobs(&jobs)
    }

    fn set_receiver(&self, receiver: Option<LatLon>) {
        self.aircraft.lock().unwrap().set_receiver(receiver);
        self.ships.lock().unwrap().receiver = receiver;
    }
}

/// Starts the server in the background and returns the page address.
pub fn serve(hub: Arc<Hub>, port: u16) -> Result<String> {
    let server = Server::http(("127.0.0.1", port))
        .map_err(|e| anyhow!("could not serve the map on port {port}: {e}\nTry another with --port"))?;
    thread::spawn(move || {
        for mut request in server.incoming_requests() {
            let header = |name: &'static str| {
                let found = request.headers().iter().find(|h| h.field.equiv(name));
                found.map_or(String::new(), |h| h.value.to_string())
            };
            let (host, sent_type) = (header("Host"), header("Content-Type"));
            let mut body = String::new();
            // An unreadable body is left empty and rejected as invalid below.
            let _ = request.as_reader().take(1024).read_to_string(&mut body);
            if is_local(&host) && request.url() == "/api/alive" {
                hold_open(request, hub.presence.clone());
                continue;
            }
            let (status, content_type, body) = if !is_local(&host) {
                (403, "text/plain", "Forbidden".into())
            } else if *request.method() == Method::Post {
                change(&hub, request.url(), &sent_type, &body)
            } else if request.url() == "/api/identity" {
                hub.presence.expect_page();
                (200, "text/plain", IDENTITY.into())
            } else {
                respond(&hub, request.url())
            };
            let header = |k: &str, v: &str| Header::from_bytes(k, v).expect("static header");
            let response = Response::from_data(if request.url() == "/icon.png" && status == 200 { ICON.to_vec() } else { body.into_bytes() })
                .with_status_code(status)
                .with_header(header("Content-Type", content_type))
                .with_header(header("Cache-Control", "no-store"));
            // The browser may have gone away; nothing to do about it.
            let _ = request.respond(response);
        }
    });
    Ok(format!("http://localhost:{port}"))
}

/// Keeps an event stream open for as long as the page is. Unlike the page's regular
/// requests, this is unaffected by browsers slowing down hidden tabs.
fn hold_open(request: Request, presence: Arc<Presence>) {
    thread::spawn(move || {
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
    });
}

type Reply = (u16, &'static str, String);

/// Stops other websites reading the data (including your location) via DNS rebinding.
fn is_local(host: &str) -> bool {
    let name = host.rsplit_once(':').map_or(host, |(name, _)| name);
    matches!(name, "localhost" | "127.0.0.1")
}

fn change(hub: &Hub, url: &str, content_type: &str, body: &str) -> Reply {
    // Browsers will not let another website send this type without our consent.
    if content_type != JSON {
        return (415, "text/plain", "Expected JSON".into());
    }
    let value = serde_json::from_str::<Value>(body);
    let saved = match (url, value) {
        // The location as {"lat", "lon"}, or null to forget it.
        ("/api/receiver", Ok(v)) if v.is_null() || settings::parse(&v).is_some() => {
            let receiver = settings::parse(&v);
            hub.settings.save(receiver).map(|_| hub.set_receiver(receiver))
        }
        ("/api/receiver", _) => return (400, "text/plain", "Invalid location".into()),
        ("/api/mode", Ok(v)) if hub.switchable => match v.as_str().and_then(Mode::from_name) {
            Some(Mode::Both) if !hub.two_dongles() => {
                return (409, "text/plain", "this needs two dongles".into());
            }
            Some(mode) => {
                *hub.mode.lock().unwrap() = mode;
                hub.settings.save_mode(mode)
            }
            None => return (400, "text/plain", "Unknown mode".into()),
        },
        ("/api/swap", Ok(_)) if hub.two_dongles() => hub.swap_dongles(),
        _ => return (404, "text/plain", "Not found".into()),
    };
    match saved {
        Ok(()) => (200, JSON, "true".into()),
        Err(e) => (500, "text/plain", format!("{e:#}")),
    }
}

fn respond(hub: &Hub, url: &str) -> Reply {
    match url.split('?').next().unwrap_or_default() {
        "/" => (200, "text/html; charset=utf-8", PAGE.into()),
        // Sent in place of the text body.
        "/icon.png" => (200, "image/png", String::new()),
        "/api/state" => (200, JSON, state(hub).to_string()),
        "/api/trails" => (200, JSON, trails(hub).to_string()),
        _ => (404, "text/plain", "Not found".into()),
    }
}

fn state(hub: &Hub) -> Value {
    let mode = hub.mode();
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
    let problem = match mode {
        Mode::Both => problems.iter().map(|(kind, p)| format!("{kind}: {p}")).collect::<Vec<_>>().join(". "),
        _ => problems.into_iter().map(|(_, p)| p).collect(),
    };
    let receiving = hub.receiving.lock().unwrap().clone();
    json!({
        "mode": mode.name(),
        "switchable": hub.switchable,
        // Set only when each kind has its own dongle.
        "dongles": hub.two_dongles().then(|| json!({ "aircraft": receiving.aircraft, "ships": receiving.ships })),
        "now": now,
        "problem": (!problem.is_empty()).then_some(problem),
        "receiver": receiver.map(|r| [r.lat, r.lon]),
        "items": items,
    })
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
    let mode = hub.mode();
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
    fn shows_both_only_with_two_dongles() {
        let h = hub("both");
        assert_eq!(change(&h, "/api/mode", JSON, "\"both\"").0, 409);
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

        // With one dongle left, show what it receives.
        h.receiving.lock().unwrap().aircraft = None;
        assert_eq!(get(&h, "/api/state")["mode"], "ships");
    }

    #[test]
    fn refuses_other_hosts_and_paths() {
        assert!(is_local("localhost:8080") && is_local("127.0.0.1:8080"));
        assert!(!is_local("evil.example:8080") && !is_local("localhost.evil.example"));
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
