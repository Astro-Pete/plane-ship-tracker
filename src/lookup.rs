//! Looks up flights with services that need a key, or that browsers may not ask directly:
//! FlightAware's AeroAPI for the flights people click, up to a monthly limit, and one source of
//! routes that the user sets up. Both are off until set up. Keys stay on this computer.

use std::collections::HashMap;
use std::io::{ErrorKind, Read};
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Result, bail};
use serde_json::{Value, json};

use crate::access::is_nearby;
use crate::log::{note, utc};
use crate::settings::Settings;

/// Each costs $0.005. FlightAware gives $5 of use a month free, or $10 to those who feed it.
const DEFAULT_LIMIT: u64 = 1000;
const MAX_LIMIT: u64 = 2000;
const KEEP_FLIGHT: Duration = Duration::from_secs(3600);
const KEEP_NO_FLIGHT: Duration = Duration::from_secs(600);
const KEEP_ROUTE: Duration = Duration::from_secs(24 * 3600);
const MAX_KEPT: usize = 5000;
const MAX_ANSWER: u64 = 256 * 1024;

#[derive(Clone, PartialEq)]
pub struct FlightAware {
    key: String,
    limit: u64,
}

#[derive(Clone, PartialEq)]
pub struct Custom {
    name: String,
    /// With {callsign}, and perhaps {key}, to be filled in.
    url: String,
    /// The header that carries the key, if it is not in the address.
    header: String,
    key: String,
}

#[derive(Clone, Default, PartialEq)]
pub struct LookupChoice {
    flightaware: Option<FlightAware>,
    custom: Option<Custom>,
}

fn text(v: &Value, name: &str) -> String {
    v[name].as_str().unwrap_or_default().trim().to_string()
}

fn is_key(key: &str) -> bool {
    key.len() <= 200 && key.chars().all(|c| c.is_ascii_graphic())
}

impl FlightAware {
    /// Without a key, the saved one is kept.
    fn parse(v: &Value, saved: Option<&Self>) -> Result<Self> {
        let mut key = text(v, "key");
        if key.is_empty() {
            key = saved.map(|s| s.key.clone()).unwrap_or_default();
        }
        if key.is_empty() || !is_key(&key) {
            bail!("enter the key from your FlightAware AeroAPI page");
        }
        let limit = if v["limit"].is_null() { Some(DEFAULT_LIMIT) } else { v["limit"].as_u64() };
        match limit {
            Some(limit) if (1..=MAX_LIMIT).contains(&limit) => Ok(Self { key, limit }),
            _ => bail!("the monthly limit must be from 1 to {MAX_LIMIT}"),
        }
    }
}

impl Custom {
    /// Without a key, the saved one is kept, but only for the same address: nobody can have it
    /// sent somewhere else.
    fn parse(v: &Value, saved: Option<&Self>) -> Result<Self> {
        let mut c = Self { name: text(v, "name"), url: text(v, "url"), header: text(v, "header"), key: text(v, "key") };
        if c.name.is_empty() || c.name.chars().count() > 30 || c.name.chars().any(char::is_control) {
            bail!("enter a name of up to 30 letters");
        }
        let host = c.url.strip_prefix("https://").map(|rest| rest.split(['/', '?']).next().unwrap_or_default());
        if host.is_none_or(|h| h.is_empty() || h.contains(['{', '@'])) || c.url.len() > 300 || !c.url.chars().all(|c| c.is_ascii_graphic()) {
            bail!("the address must start with https://");
        }
        if !c.url.contains("{callsign}") {
            bail!("put {{callsign}} in the address where the callsign goes");
        }
        if c.header.len() > 40 || !c.header.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            bail!("the header name may only have letters, numbers and hyphens");
        }
        if let Some(s) = saved.filter(|s| c.key.is_empty() && s.url == c.url && s.header == c.header) {
            c.key = s.key.clone();
        }
        if !is_key(&c.key) {
            bail!("the key has characters that cannot be sent");
        }
        let placed = !c.header.is_empty() || c.url.contains("{key}");
        if placed == c.key.is_empty() {
            bail!("{}", if placed { "enter the key" } else { "say where the key goes: a header name, or {key} in the address" });
        }
        Ok(c)
    }
}

impl LookupChoice {
    /// As saved. Anything invalid is left out.
    pub fn from_saved(v: &Value) -> Self {
        Self {
            flightaware: FlightAware::parse(&v["flightaware"], None).ok(),
            custom: Custom::parse(&v["custom"], None).ok(),
        }
    }

    /// Includes the keys, so only for saving.
    pub fn to_saved(&self) -> Value {
        json!({
            "flightaware": self.flightaware.as_ref().map(|f| json!({ "key": f.key, "limit": f.limit })),
            "custom": self.custom.as_ref().map(|c| json!({ "name": c.name, "url": c.url, "header": c.header, "key": c.key })),
        })
    }
}

/// Lookups used in one calendar month (UTC), such as "2026-12".
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Usage {
    pub month: String,
    pub used: u64,
}

/// Asks a web address, with a header if given. Gives the status and the answer.
type Fetch = Box<dyn Fn(&str, Option<(&str, &str)>) -> Result<(u16, Value)> + Send + Sync>;

pub struct Lookups {
    settings: Settings,
    choice: Mutex<LookupChoice>,
    usage: Mutex<Usage>,
    /// Held while asking FlightAware, so that two people clicking the same flight cost one lookup.
    asking: Mutex<()>,
    flights: Mutex<HashMap<String, (Instant, Value)>>,
    routes: Mutex<HashMap<String, (Instant, Value)>>,
    fetch: Fetch,
}

impl Lookups {
    pub fn new(settings: Settings) -> Self {
        Self::with(settings, Box::new(fetch))
    }

    fn with(settings: Settings, fetch: Fetch) -> Self {
        Self {
            choice: Mutex::new(settings.load_lookups()),
            usage: Mutex::new(settings.load_usage()),
            settings,
            asking: Mutex::default(),
            flights: Mutex::default(),
            routes: Mutex::default(),
            fetch,
        }
    }

    /// Everything but the keys.
    pub fn state(&self) -> Value {
        let choice = self.choice.lock().unwrap().clone();
        json!({
            "flightaware": choice.flightaware.map(|f| json!({ "limit": f.limit, "used": self.used_this_month() })),
            "custom": choice.custom.map(|c| json!({ "name": c.name, "url": c.url, "header": c.header, "has_key": !c.key.is_empty() })),
        })
    }

    /// Sets up or, with null, removes the services named: {"flightaware": {..}, "custom": null}.
    pub fn choose(&self, v: &Value) -> Result<()> {
        let mut choice = self.choice.lock().unwrap();
        let mut new = choice.clone();
        if let Some(v) = v.get("flightaware") {
            new.flightaware = if v.is_null() { None } else { Some(FlightAware::parse(v, choice.flightaware.as_ref())?) };
        }
        if let Some(v) = v.get("custom") {
            new.custom = if v.is_null() { None } else { Some(Custom::parse(v, choice.custom.as_ref())?) };
        }
        self.settings.save_lookups(&new)?;
        if new.custom != choice.custom {
            self.routes.lock().unwrap().clear();
        }
        *choice = new;
        Ok(())
    }

    fn used_this_month(&self) -> u64 {
        let usage = self.usage.lock().unwrap();
        if usage.month == month() { usage.used } else { 0 }
    }

    /// The flight an aircraft is making now. `callsign` is used if the registration is not known.
    pub fn flight(&self, id: &str, callsign: &str, registration: Option<&str>) -> Value {
        let _one_at_a_time = self.asking.lock().unwrap();
        let key = format!("{id} {callsign}");
        if let Some(known) = kept(&self.flights, &key) {
            return known;
        }
        let Some(service) = self.choice.lock().unwrap().flightaware.clone() else { return json!({ "state": "none" }) };
        // Counted before asking, whatever the answer, so that the count is never too low.
        {
            let mut usage = self.usage.lock().unwrap();
            let mut new = Usage { month: month(), used: 1 };
            if usage.month == new.month {
                new.used += usage.used;
            }
            if new.used > service.limit {
                return json!({ "state": "limit" });
            }
            if let Err(e) = self.settings.save_usage(&new) {
                return failed(format!("Could not count this lookup, so it was not made: {e:#}"));
            }
            *usage = new;
        }
        let (ident, kind) = match registration.filter(|r| is_registration(r)) {
            Some(r) => (r, "registration"),
            None => (callsign, "designator"),
        };
        let url = format!(
            "https://aeroapi.flightaware.com/aeroapi/flights/{ident}?ident_type={kind}&start={}&end={}&max_pages=1",
            iso(-30 * 3600),
            iso(2 * 3600),
        );
        let answer = match (self.fetch)(&url, Some(("x-apikey", &service.key))) {
            Ok((200, v)) => current_flight(&v).unwrap_or_else(|| json!({ "state": "none" })),
            Ok((400 | 404, _)) => json!({ "state": "none" }),
            Ok((401 | 403, _)) => failed("FlightAware did not accept the key. Check it on the Tools page.".into()),
            Ok((429, _)) => failed("FlightAware is refusing lookups for now: too many a minute, or its own limit is reached.".into()),
            Ok((status, _)) => failed(format!("FlightAware answered with error {status}.")),
            Err(e) => failed(format!("Could not reach FlightAware: {e}.")),
        };
        match answer["state"].as_str() {
            Some("found") => keep(&self.flights, key, &answer, KEEP_FLIGHT),
            Some("none") => keep(&self.flights, key, &answer, KEEP_NO_FLIGHT),
            _ => {}
        }
        answer
    }

    /// The usual route for a callsign, from the user's own source.
    pub fn route(&self, callsign: &str) -> Value {
        if let Some(known) = kept(&self.routes, callsign) {
            return known;
        }
        let Some(source) = self.choice.lock().unwrap().custom.clone() else { return json!({ "state": "none" }) };
        let url = source.url.replace("{callsign}", callsign).replace("{key}", &source.key);
        let header = (!source.header.is_empty()).then_some((source.header.as_str(), source.key.as_str()));
        let answer = match (self.fetch)(&url, header) {
            Ok((200, v)) => match find_stops(&v, 0) {
                Some(stops) => json!({ "state": "found", "stops": stops }),
                None => json!({ "state": "none", "problem": "It answered, but no origin and destination were found in the answer." }),
            },
            Ok((404, _)) => json!({ "state": "none" }),
            Ok((status, _)) => failed(format!("It answered with error {status}.")),
            Err(e) => failed(format!("Could not reach it: {e}.")),
        };
        // Unless it was changed meanwhile.
        if answer["state"] != "failed" && self.choice.lock().unwrap().custom.as_ref() == Some(&source) {
            keep(&self.routes, callsign.into(), &answer, KEEP_ROUTE);
        }
        answer
    }
}

fn failed(problem: String) -> Value {
    note(format!("Lookup failed. {problem}"));
    json!({ "state": "failed", "problem": problem })
}

fn kept(cache: &Mutex<HashMap<String, (Instant, Value)>>, key: &str) -> Option<Value> {
    let cache = cache.lock().unwrap();
    cache.get(key).filter(|(until, _)| Instant::now() < *until).map(|(_, v)| v.clone())
}

fn keep(cache: &Mutex<HashMap<String, (Instant, Value)>>, key: String, answer: &Value, time: Duration) {
    let mut cache = cache.lock().unwrap();
    if cache.len() >= MAX_KEPT {
        cache.clear();
    }
    cache.insert(key, (Instant::now() + time, answer.clone()));
}

pub fn is_callsign(text: &str) -> bool {
    (2..=8).contains(&text.len()) && text.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

fn is_registration(text: &str) -> bool {
    (2..=10).contains(&text.len()) && text.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '-')
}

fn seconds_from_now(offset: i64) -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    now.saturating_add_signed(offset)
}

fn month() -> String {
    utc(seconds_from_now(0))[..7].into()
}

/// For example 2026-12-31T19:59:59Z
fn iso(offset: i64) -> String {
    utc(seconds_from_now(offset))[..19].replace(' ', "T") + "Z"
}

/// Picks the flight that has taken off but not landed. The latest departures come first.
fn current_flight(v: &Value) -> Option<Value> {
    let flight = v["flights"].as_array()?.iter().find(|f| {
        f["actual_off"].is_string() && f["actual_on"].is_null() && f["actual_in"].is_null() && f["cancelled"] != true
    })?;
    Some(json!({
        "state": "found",
        "flight": flight["ident_iata"],
        "arrives": flight["estimated_on"],
        "stops": [airport(&flight["origin"])?, airport(&flight["destination"])?],
    }))
}

/// Reads an airport given as a code or as an object, by the names that services commonly use.
fn airport(v: &Value) -> Option<Value> {
    let first = |names: &[&str]| names.iter().map(|n| &v[*n]).find(|x| !x.is_null()).cloned().unwrap_or_default();
    let code = |v: &Value, size: usize| {
        let code = v.as_str()?.trim().to_ascii_uppercase();
        (code.len() == size && code.chars().all(|c| c.is_ascii_alphanumeric())).then_some(code)
    };
    let (icao, iata) = if v.is_string() {
        (code(v, 4), code(v, 3))
    } else {
        let any = first(&["code", "airport_code"]);
        (
            code(&first(&["icao", "icao_code", "code_icao", "icaoCode"]), 4).or_else(|| code(&any, 4)),
            code(&first(&["iata", "iata_code", "code_iata", "iataCode"]), 3).or_else(|| code(&any, 3)),
        )
    };
    if icao.is_none() && iata.is_none() {
        return None;
    }
    let words = |names: &[&str]| first(names).as_str().map(|s| s.chars().take(80).collect::<String>());
    let degrees = |names: &[&str], most: f64| {
        let v = first(names);
        v.as_f64().or_else(|| v.as_str()?.parse().ok()).filter(|d| d.abs() <= most)
    };
    Some(json!({
        "icao_code": icao,
        "iata_code": iata,
        "name": words(&["name", "airport_name"]),
        "municipality": words(&["city", "municipality", "location"]),
        "country_name": words(&["country_name", "country"]),
        "country_code": words(&["country_code", "countryiso2", "country_iso_name", "country_iso"]),
        "latitude": degrees(&["latitude", "lat"], 90.0),
        "longitude": degrees(&["longitude", "lon", "lng"], 180.0),
    }))
}

/// Finds a route anywhere in an answer: a list of airports, an origin and a destination, or
/// text such as "EGLL-LFPG".
fn find_stops(v: &Value, depth: usize) -> Option<Vec<Value>> {
    if depth > 8 {
        return None;
    }
    let several = |stops: Vec<Value>| (2..=12).contains(&stops.len()).then_some(stops);
    if let Some(list) = v.as_array() {
        return list.iter().find_map(|v| find_stops(v, depth + 1));
    }
    let object = v.as_object()?;
    let list = |v: &Value| several(v.as_array()?.iter().map(airport).collect::<Option<_>>()?);
    let pair = |(from, via, to): (&str, &str, &str)| {
        let (from, to) = (airport(object.get(from)?)?, airport(object.get(to)?)?);
        let via = object.get(via).and_then(airport);
        Some([Some(from), via, Some(to)].into_iter().flatten().collect::<Vec<_>>())
    };
    const LISTS: [&str; 4] = ["airports", "_airports", "stops", "route"];
    const PAIRS: [(&str, &str, &str); 9] = [
        ("origin", "midpoint", "destination"),
        ("departure", "via", "arrival"),
        ("from", "via", "to"),
        ("origin_icao", "", "destination_icao"),
        ("origin_iata", "", "destination_iata"),
        ("departure_icao", "", "arrival_icao"),
        ("departure_iata", "", "arrival_iata"),
        ("dep_icao", "", "arr_icao"),
        ("dep_iata", "", "arr_iata"),
    ];
    const TEXTS: [&str; 5] = ["route", "airport_codes", "airports", "route_icao", "route_iata"];
    let codes = |v: &Value| several(v.as_str()?.split('-').map(|c| airport(&c.into())).collect::<Option<_>>()?);
    LISTS.iter().find_map(|n| list(object.get(*n)?))
        .or_else(|| PAIRS.into_iter().find_map(pair))
        .or_else(|| TEXTS.iter().find_map(|n| codes(object.get(*n)?)))
        .or_else(|| object.values().find_map(|v| find_stops(v, depth + 1)))
}

/// Whether an address is on the internet, so not this computer or a device at home.
fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => !(is_nearby(ip) || v4.is_multicast() || v4.is_broadcast() || v4.octets()[0] == 0),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => is_public(v4.into()),
            // Ordinary internet addresses all start with 2 or 3.
            None => v6.segments()[0] & 0xE000 == 0x2000,
        },
    }
}

fn public_addresses(host: &str) -> std::io::Result<Vec<SocketAddr>> {
    let found: Vec<_> = host.to_socket_addrs()?.filter(|a| is_public(a.ip())).collect();
    if found.is_empty() {
        return Err(std::io::Error::new(ErrorKind::PermissionDenied, "not an internet address"));
    }
    Ok(found)
}

fn fetch(url: &str, header: Option<(&str, &str)>) -> Result<(u16, Value)> {
    // Redirects are not followed, as they could take the key elsewhere.
    let agent = ureq::AgentBuilder::new()
        .https_only(true)
        .redirects(0)
        .timeout(Duration::from_secs(12))
        .user_agent("aircraft-tracker")
        .resolver(public_addresses)
        .build();
    let mut request = agent.get(url).set("Accept", "application/json");
    if let Some((name, value)) = header {
        request = request.set(name, value);
    }
    let response = match request.call() {
        Ok(r) | Err(ureq::Error::Status(_, r)) => r,
        // Only the kind of error: the full text includes the address, which may hold a key.
        Err(e) => bail!("{}", e.kind().to_string().to_lowercase()),
    };
    let status = response.status();
    let mut body = Vec::new();
    if response.into_reader().take(MAX_ANSWER).read_to_end(&mut body).is_err() {
        bail!("the answer was cut short");
    }
    Ok((status, serde_json::from_slice(&body).unwrap_or_default()))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    type Asked = Arc<Mutex<Vec<(String, String)>>>;

    /// Lookups that get the same pretend answer every time, and what they asked.
    fn lookups(name: &str, status: u16, answer: Value) -> (Lookups, Asked) {
        let folder = std::env::temp_dir().join(format!("tracker-lookup-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let asked = Asked::default();
        let log = asked.clone();
        let fetch = move |url: &str, header: Option<(&str, &str)>| {
            let header = header.map_or(String::new(), |(k, v)| format!("{k}: {v}"));
            log.lock().unwrap().push((url.into(), header));
            Ok((status, answer.clone()))
        };
        (Lookups::with(Settings::at(folder.join("receiver.json")), Box::new(fetch)), asked)
    }

    fn flights() -> Value {
        let port = |icao: &str, iata: &str, city: &str| json!({ "code": icao, "code_icao": icao, "code_iata": iata, "city": city, "name": city });
        let (lgw, gva, ams) = (port("EGKK", "LGW", "London"), port("LSGG", "GVA", "Geneva"), port("EHAM", "AMS", "Amsterdam"));
        json!({ "flights": [
            { "ident_iata": "U23", "origin": lgw, "destination": ams, "actual_off": null, "actual_on": null, "cancelled": false },
            { "ident_iata": "U22", "origin": gva, "destination": lgw, "actual_off": "2026-12-26T10:00:00Z", "actual_on": null, "estimated_on": "2026-12-26T11:30:00Z", "cancelled": false },
            { "ident_iata": "U21", "origin": lgw, "destination": gva, "actual_off": "2026-12-26T07:00:00Z", "actual_on": "2026-12-26T08:30:00Z", "cancelled": false },
        ]})
    }

    #[test]
    fn a_click_finds_the_flight_in_the_air_once() {
        let (l, asked) = lookups("click", 200, flights());
        assert_eq!(l.flight("4010EE", "EZY8457", Some("G-EZBZ"))["state"], "none"); // Not set up.
        assert!(asked.lock().unwrap().is_empty());
        l.choose(&json!({ "flightaware": { "key": "secret" } })).unwrap();
        let v = l.flight("4010EE", "EZY8457", Some("G-EZBZ"));
        assert_eq!((v["flight"].as_str(), v["stops"][0]["icao_code"].as_str(), v["stops"][1]["iata_code"].as_str()), (Some("U22"), Some("LSGG"), Some("LGW")));
        assert_eq!(l.flight("4010EE", "EZY8457", Some("G-EZBZ")), v);
        let asked = asked.lock().unwrap();
        assert_eq!(asked.len(), 1);
        assert!(asked[0].0.contains("/flights/G-EZBZ?ident_type=registration&start=20"), "{}", asked[0].0);
        assert_eq!(asked[0].1, "x-apikey: secret");
        assert_eq!(l.state()["flightaware"], json!({ "limit": 1000, "used": 1 }));
        assert!(!l.state().to_string().contains("secret"));
    }

    #[test]
    fn the_monthly_limit_holds_even_after_restarting() {
        let (l, asked) = lookups("limit", 500, Value::Null);
        l.choose(&json!({ "flightaware": { "key": "k", "limit": 2 } })).unwrap();
        for state in ["failed", "failed", "limit", "limit"] {
            assert_eq!(l.flight("4010EE", "EZY1", Some("../x"))["state"], state);
        }
        assert_eq!(asked.lock().unwrap().len(), 2);
        assert!(asked.lock().unwrap()[0].0.contains("/flights/EZY1?ident_type=designator"));
        let again = Lookups::with(l.settings.clone(), Box::new(|_, _| panic!("asked again")));
        assert_eq!(again.flight("4010EE", "EZY1", None)["state"], "limit");
        // A new month starts again from nothing.
        again.usage.lock().unwrap().month = "2020-01".into();
        assert_eq!(again.state()["flightaware"]["used"], 0);
        for limit in [json!(0), json!(2001), json!("9")] {
            assert!(l.choose(&json!({ "flightaware": { "limit": limit } })).is_err());
        }
    }

    #[test]
    fn a_source_of_the_users_own() {
        let (l, asked) = lookups("custom", 200, json!({ "route": "EGLL-WSSS-YSSY" }));
        let source = |url: &str, header: &str, key: &str| json!({ "custom": { "name": "Mine", "url": url, "header": header, "key": key } });
        for bad in [
            source("http://example.com/{callsign}", "", ""),
            source("https://example.com/", "", ""),
            source("https://{callsign}.example.com/", "", ""),
            source("https://example.com/{callsign}", "X-Key", ""),
            source("https://example.com/{callsign}", "", "k"),
            source("https://example.com/{callsign}", "X Key", "k"),
        ] {
            assert!(l.choose(&bad).is_err(), "{bad}");
        }
        l.choose(&source("https://example.com/{callsign}", "X-Key", "secret")).unwrap();
        let v = l.route("QFA2");
        assert_eq!((v["stops"].as_array().unwrap().len(), v["stops"][2]["icao_code"].as_str()), (3, Some("YSSY")));
        l.route("QFA2");
        assert_eq!(*asked.lock().unwrap(), [("https://example.com/QFA2".to_string(), "X-Key: secret".to_string())]);
        // The key is kept for the same address only.
        l.choose(&source("https://example.com/{callsign}", "X-Key", "")).unwrap();
        assert!(l.choose(&source("https://evil.example/{callsign}", "X-Key", "")).is_err());
        assert!(!l.state().to_string().contains("secret"));
        l.choose(&json!({ "custom": null })).unwrap();
        assert_eq!(l.route("QFA2")["state"], "none");
    }

    #[test]
    fn routes_are_found_in_common_kinds_of_answer() {
        let codes = |v: Value| {
            let stops = find_stops(&v, 0)?;
            Some(stops.iter().map(|s| s["icao_code"].as_str().or(s["iata_code"].as_str()).unwrap().to_string()).collect::<Vec<_>>().join("-"))
        };
        let expect = |v: Value, route: &str| assert_eq!(codes(v.clone()).as_deref(), Some(route), "{v}");
        expect(json!({ "flight": "X", "route": "LFPG-EGLL" }), "LFPG-EGLL");
        expect(json!({ "origin": { "icao": "LFPG" }, "destination": { "icao": "EGLL" } }), "LFPG-EGLL");
        expect(json!({ "response": { "flightroute": { "origin": { "icao_code": "EGLL" }, "midpoint": { "icao_code": "WSSS" }, "destination": { "icao_code": "YSSY" } } } }), "EGLL-WSSS-YSSY");
        expect(json!([{ "dep_iata": "LHR", "arr_iata": "JFK" }]), "LHR-JFK");
        expect(json!({ "data": [{ "departure": { "iata": "LHR", "icao": "EGLL" }, "arrival": { "iata": "JFK", "icao": null } }] }), "EGLL-JFK");
        for v in [json!({ "error": "no route" }), json!({ "route": "unknown" }), json!("EGLL-LFPG"), Value::Null] {
            assert_eq!(codes(v), None);
        }
    }

    #[test]
    fn only_internet_addresses_are_asked() {
        for ip in ["127.0.0.1", "192.168.1.1", "10.0.0.1", "169.254.169.254", "0.0.0.0", "::1", "fe80::1", "fd00::1", "::ffff:192.168.1.1"] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
        assert!(is_public("8.8.8.8".parse().unwrap()) && is_public("2606:4700::1111".parse().unwrap()));
        assert!(public_addresses("localhost:443").is_err());
    }

    /// Needs the internet, so only runs when asked: cargo test -- --ignored
    #[test]
    #[ignore]
    fn real_services_answer() {
        let (status, v) = fetch("https://api.adsbdb.com/v0/callsign/BAW303", None).unwrap();
        assert_eq!((status, find_stops(&v, 0).map(|s| s.len())), (200, Some(2)));
        // A made-up key is refused, which shows that the address and header are right.
        let folder = std::env::temp_dir().join(format!("tracker-lookup-live-{}", std::process::id()));
        let l = Lookups::new(Settings::at(folder.join("receiver.json")));
        l.choose(&json!({ "flightaware": { "key": "not-a-real-key" } })).unwrap();
        let v = l.flight("4010EE", "BAW303", None);
        assert!(v["problem"].as_str().unwrap().contains("did not accept the key"), "{v}");
        assert!(fetch("https://localhost/", None).is_err());
    }
}
