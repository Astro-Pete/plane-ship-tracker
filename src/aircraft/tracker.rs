//! Combines decoded messages into one record per aircraft.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use super::cpr::{self, LatLon, distance_nm};
use super::message::{CprPosition, Frame, Heading, Message, parse};

/// Even/odd messages further apart than this may not describe the same place.
const PAIR_WINDOW_S: f64 = 10.0;
/// How long a position may be reused to decode the next single message.
const REFERENCE_TTL_S: f64 = 60.0;
/// Beyond any plausible 1090 MHz reception range.
const MAX_RANGE_NM: f64 = 400.0;

/// Minimum movement before another trail point is kept.
const TRAIL_STEP_NM: f64 = 0.25;
const TRAIL_POINTS: usize = 2000;

/// Written by the display loop, read by the map server.
pub type SharedTracker = Arc<Mutex<Tracker>>;

#[derive(Debug, Clone, Copy)]
pub struct Fix {
    pub at: LatLon,
    pub time: f64,
}

#[derive(Debug, Clone, Default)]
pub struct Aircraft {
    pub icao: u32,
    pub callsign: Option<String>,
    pub category: Option<String>,
    pub squawk: Option<String>,
    pub emergency: bool,
    /// When the present squawk was first and last heard.
    squawk_since: f64,
    pub squawk_time: f64,
    pub altitude_ft: Option<i32>,
    pub on_ground: bool,
    pub speed_kt: Option<f64>,
    /// `speed_kt` is airspeed rather than ground speed.
    pub airspeed: bool,
    pub heading: Option<f64>,
    pub vertical_fpm: Option<i32>,
    pub fix: Option<Fix>,
    /// Past positions, oldest first.
    pub trail: Vec<LatLon>,
    pub rssi_dbfs: f32,
    pub messages: u64,
    pub first_seen: f64,
    pub last_seen: f64,
    /// Latest even and odd position messages: (position, time, on surface).
    cpr: [Option<(CprPosition, f64, bool)>; 2],
    rejected: u32,
}

pub struct Tracker {
    aircraft: HashMap<u32, Aircraft>,
    receiver: Option<LatLon>,
    expiry_s: f64,
    /// Added to the expiry while the dongle regularly spends this long on something else.
    pub away_s: f64,
    /// Stream time of the latest update.
    now: f64,
    /// Why no signal is arriving, if something is wrong.
    pub problem: Option<String>,
}

impl Tracker {
    pub fn new(receiver: Option<LatLon>, expiry_s: f64) -> Self {
        Self { aircraft: HashMap::new(), receiver, expiry_s, away_s: 0.0, now: 0.0, problem: None }
    }

    pub fn update(&mut self, frame: &Frame) -> (Message, &Aircraft) {
        let a = self.aircraft.entry(frame.icao).or_insert_with(|| Aircraft {
            icao: frame.icao,
            first_seen: frame.time,
            rssi_dbfs: frame.rssi_dbfs,
            ..Default::default()
        });
        a.messages += 1;
        a.last_seen = frame.time;
        a.rssi_dbfs += 0.2 * (frame.rssi_dbfs - a.rssi_dbfs);

        let message = parse(&frame.bytes);
        match &message {
            Message::Identity { callsign, category } => {
                if !callsign.is_empty() {
                    a.callsign = Some(callsign.clone());
                }
                a.category = Some(category.clone());
            }
            Message::AirbornePosition { altitude_ft, gnss_altitude, position } => {
                a.on_ground = false;
                // Barometric altitude is what everyone else uses; prefer it when we have it.
                if altitude_ft.is_some() && (!gnss_altitude || a.altitude_ft.is_none()) {
                    a.altitude_ft = *altitude_ft;
                }
                if let Some(p) = position {
                    a.locate(*p, false, frame.time, self.receiver);
                }
            }
            Message::SurfacePosition { speed_kt, track, position } => {
                a.on_ground = true;
                a.altitude_ft = None;
                a.vertical_fpm = None;
                a.airspeed = false;
                a.speed_kt = speed_kt.or(a.speed_kt);
                a.heading = track.or(a.heading);
                a.locate(*position, true, frame.time, self.receiver);
            }
            Message::Velocity { speed_kt, airspeed, heading, vertical_fpm } => {
                if speed_kt.is_some() {
                    a.speed_kt = *speed_kt;
                    a.airspeed = *airspeed;
                }
                if let Some(Heading::Track(h) | Heading::Nose(h)) = heading {
                    a.heading = Some(*h);
                }
                a.vertical_fpm = vertical_fpm.or(a.vertical_fpm);
            }
            Message::Status { squawk, emergency } => {
                a.set_squawk(squawk, frame.time);
                a.emergency |= *emergency != 0;
            }
            Message::Squawk { squawk } => a.set_squawk(squawk, frame.time),
            Message::Altitude { altitude_ft } => {
                if altitude_ft.is_some() && !a.on_ground {
                    a.altitude_ft = *altitude_ft;
                }
            }
            Message::Other => {}
        }
        (message, a)
    }

    pub fn expire(&mut self, now: f64) {
        self.now = now;
        let ttl = self.expiry_s + self.away_s;
        self.aircraft.retain(|_, a| now - a.last_seen < ttl);
    }

    /// Aircraft heard at least twice; a lone message can be noise that passed the checksum.
    pub fn confirmed(&self) -> impl Iterator<Item = &Aircraft> {
        self.aircraft.values().filter(|a| a.messages >= 2)
    }

    pub fn receiver(&self) -> Option<LatLon> {
        self.receiver
    }

    pub fn set_receiver(&mut self, receiver: Option<LatLon>) {
        self.receiver = receiver;
    }

    pub fn now(&self) -> f64 {
        self.now
    }

    pub fn distance_nm(&self, a: &Aircraft) -> Option<f64> {
        Some(distance_nm(self.receiver?, a.fix?.at))
    }
}

impl Aircraft {
    /// An emergency squawk that has lasted at least a second. Briefer ones are usually a pilot
    /// passing through on the way to another code.
    pub fn alert(&self) -> Option<&str> {
        let lasted = self.squawk_time - self.squawk_since >= 1.0;
        self.squawk.as_deref().filter(|s| lasted && matches!(*s, "7500" | "7600" | "7700"))
    }

    fn set_squawk(&mut self, squawk: &str, time: f64) {
        if self.squawk.as_deref() != Some(squawk) {
            self.squawk_since = time;
        }
        self.squawk_time = time;
        self.emergency = matches!(squawk, "7500" | "7600" | "7700");
        self.squawk = Some(squawk.to_string());
    }

    fn locate(&mut self, p: CprPosition, surface: bool, now: f64, receiver: Option<LatLon>) {
        self.cpr[p.odd as usize] = Some((p, now, surface));
        let recent = self.fix.filter(|f| now - f.time < REFERENCE_TTL_S);
        let reference = recent.map(|f| f.at).or(receiver);

        let pair = match self.cpr {
            [Some((even, te, se)), Some((odd, to, so))]
                if (te - to).abs() < PAIR_WINDOW_S && se == surface && so == surface =>
            {
                cpr::global(even, odd, p.odd, surface, reference)
            }
            _ => None,
        };
        let position = match (pair, recent) {
            (Some(at), _) => Some(at),
            (None, Some(f)) => cpr::local(p, surface, f.at),
            (None, None) => None,
        };
        let Some(at) = position else { return };

        let in_range = receiver.is_none_or(|r| distance_nm(r, at) < MAX_RANGE_NM);
        // Allow 1200 kt plus slack for timing and quantisation.
        let reachable = recent
            .is_none_or(|f| distance_nm(f.at, at) < 1.0 + (now - f.time) * 1200.0 / 3600.0);
        if in_range && reachable {
            self.fix = Some(Fix { at, time: now });
            if self.trail.last().is_none_or(|&l| distance_nm(l, at) >= TRAIL_STEP_NM) {
                if self.trail.len() == TRAIL_POINTS {
                    self.trail.remove(0);
                }
                self.trail.push(at);
            }
            self.rejected = 0;
        } else {
            self.rejected += 1;
            // Repeated disagreement means the stored position is the wrong one.
            if self.rejected >= 5 {
                self.fix = None;
                self.trail.clear();
                self.cpr = [None, None];
                self.rejected = 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(hex: &str, time: f64) -> Frame {
        let bytes: Vec<u8> =
            (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        let icao = super::super::message::clear_address(&bytes);
        Frame { icao, bytes, time, rssi_dbfs: -10.0 }
    }

    #[test]
    fn airborne_pair_gives_position_and_altitude() {
        let mut t = Tracker::new(None, 60.0);
        t.update(&frame("8D40621D58C386435CC412692AD6", 0.0));
        assert_eq!(t.confirmed().count(), 0);
        t.update(&frame("8D40621D58C382D690C8AC2863A7", 1.0));
        let a = t.confirmed().next().unwrap();
        let at = a.fix.unwrap().at;
        assert!((at.lat - 52.2572).abs() < 1e-4 && (at.lon - 3.91937).abs() < 1e-4);
        assert_eq!(a.altitude_ft, Some(38000));
    }

    #[test]
    fn stale_pair_is_ignored() {
        let mut t = Tracker::new(None, 60.0);
        t.update(&frame("8D40621D58C386435CC412692AD6", 0.0));
        let (_, a) = t.update(&frame("8D40621D58C382D690C8AC2863A7", 11.0));
        assert!(a.fix.is_none());
    }

    #[test]
    fn surface_pair_needs_a_receiver_location() {
        let run = |receiver| {
            let mut t = Tracker::new(receiver, 60.0);
            t.update(&frame("8C4841753AAB238733C8CD4020B1", 0.0));
            let (_, a) = t.update(&frame("8C4841753A8A35323FAEBDAC702D", 1.0));
            assert!(a.on_ground);
            a.fix
        };
        assert!(run(None).is_none());
        let at = run(Some(LatLon { lat: 51.990, lon: 4.375 })).unwrap().at;
        assert!((at.lat - 52.3206).abs() < 1e-3 && (at.lon - 4.7347).abs() < 1e-3, "{at:?}");
    }

    #[test]
    fn aircraft_expire() {
        let mut t = Tracker::new(None, 60.0);
        for i in 0..2 {
            t.update(&frame("8D4840D6202CC371C32CE0576098", i as f64));
        }
        t.expire(30.0);
        assert_eq!(t.confirmed().count(), 1);
        t.expire(62.0);
        assert_eq!(t.confirmed().count(), 0);
    }
}
