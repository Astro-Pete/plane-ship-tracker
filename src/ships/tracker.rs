//! Combines AIS messages into one record per ship.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use super::demod::Frame;
use super::message::{Message, Motion, Particulars, parse};
use crate::aircraft::cpr::{LatLon, distance_nm};

/// Minimum movement before another trail point is kept; more than a moored ship's GPS wanders.
const TRAIL_STEP_NM: f64 = 0.03;
const TRAIL_POINTS: usize = 2000;
/// Noise occasionally passes the checksum, so one message alone is believed only if it
/// gives a position within this range.
const LIKELY_RANGE_NM: f64 = 200.0;

pub type SharedTracker = Arc<Mutex<Tracker>>;

#[derive(Debug, Clone, Default)]
pub struct Ship {
    pub mmsi: u32,
    pub motion: Motion,
    pub particulars: Particulars,
    pub position_time: Option<f64>,
    /// Past positions, oldest first.
    pub trail: Vec<LatLon>,
    pub rssi_dbfs: f32,
    pub messages: u64,
    pub last_seen: f64,
}

pub struct Tracker {
    ships: HashMap<u32, Ship>,
    pub receiver: Option<LatLon>,
    expiry_s: f64,
    /// Stream time of the latest update.
    pub now: f64,
    /// Why no signal is arriving, if something is wrong.
    pub problem: Option<String>,
}

impl Tracker {
    pub fn new(receiver: Option<LatLon>, expiry_s: f64) -> Self {
        Self { ships: HashMap::new(), receiver, expiry_s, now: 0.0, problem: None }
    }

    pub fn update(&mut self, frame: &Frame) -> Option<(Message, &Ship)> {
        let (mmsi, message) = parse(&frame.bytes)?;
        let s = self
            .ships
            .entry(mmsi)
            .or_insert_with(|| Ship { mmsi, rssi_dbfs: frame.rssi_dbfs, ..Default::default() });
        s.messages += 1;
        s.last_seen = frame.time;
        s.rssi_dbfs += 0.3 * (frame.rssi_dbfs - s.rssi_dbfs);
        let (motion, particulars) = match &message {
            Message::Position(m) => (Some(m), None),
            Message::Particulars(p) => (None, Some(p)),
            Message::Both(m, p) => (Some(m), Some(p)),
            Message::Other => (None, None),
        };
        if let Some(m) = motion {
            if let Some(at) = m.position {
                s.position_time = Some(frame.time);
                if s.trail.last().is_none_or(|&l| distance_nm(l, at) >= TRAIL_STEP_NM) {
                    if s.trail.len() == TRAIL_POINTS {
                        s.trail.remove(0);
                    }
                    s.trail.push(at);
                }
            }
            s.motion = Motion { position: m.position.or(s.motion.position), ..m.clone() };
        }
        if let Some(p) = particulars {
            // Class B sends its details in two halves, so keep what the other half gave.
            let old = std::mem::take(&mut s.particulars);
            let p = p.clone();
            s.particulars = Particulars {
                name: p.name.or(old.name),
                callsign: p.callsign.or(old.callsign),
                imo: p.imo.or(old.imo),
                ship_type: p.ship_type.or(old.ship_type),
                length_m: p.length_m.or(old.length_m),
                width_m: p.width_m.or(old.width_m),
                draught_m: p.draught_m.or(old.draught_m),
                destination: p.destination.or(old.destination),
                eta: p.eta.or(old.eta),
            };
        }
        Some((message, s))
    }

    pub fn expire(&mut self, now: f64) {
        self.now = now;
        let ttl = self.expiry_s;
        self.ships.retain(|_, s| now - s.last_seen < ttl);
    }

    pub fn ships(&self) -> impl Iterator<Item = &Ship> {
        self.ships.values().filter(|s| self.is_believed(s))
    }

    /// Takes in a frame. Returns whether it is worth passing on, rather than likely noise.
    pub fn accept(&mut self, frame: &Frame) -> bool {
        let Some(mmsi) = self.update(frame).map(|(_, s)| s.mmsi) else { return false };
        self.is_believed(&self.ships[&mmsi])
    }

    fn is_believed(&self, s: &Ship) -> bool {
        s.messages >= 2 || self.distance_nm(s).is_some_and(|d| d < LIKELY_RANGE_NM)
    }

    pub fn distance_nm(&self, s: &Ship) -> Option<f64> {
        Some(distance_nm(self.receiver?, s.motion.position?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ships::demod::Channel;

    /// Class B static report (type 24): part 0 holds the name, part 1 the callsign.
    fn static_report(part: u8, text_at: usize, text: &str) -> Frame {
        let mut bits = [false; 168];
        let mut put = |at: usize, len: usize, v: u32| (0..len).for_each(|i| bits[at + i] = v >> (len - 1 - i) & 1 == 1);
        put(0, 6, 24);
        put(8, 30, 235000001);
        put(38, 2, part as u32);
        text.bytes().enumerate().for_each(|(i, c)| put(text_at + i * 6, 6, (c & 63) as u32));
        let bytes = bits.chunks(8).map(|b| b.iter().fold(0, |v, &bit| v << 1 | bit as u8)).collect();
        Frame { channel: Channel::A, bytes, time: part as f64, rssi_dbfs: -20.0 }
    }

    #[test]
    fn joins_the_two_halves_of_class_b_details() {
        let mut t = Tracker::new(None, 60.0);
        t.update(&static_report(0, 40, "SEA BREEZE")).unwrap();
        let (_, s) = t.update(&static_report(1, 90, "MABC1")).unwrap();
        assert_eq!(s.particulars.name.as_deref(), Some("SEA BREEZE"));
        assert_eq!(s.particulars.callsign.as_deref(), Some("MABC1"));
        t.expire(62.0);
        assert_eq!(t.ships().count(), 0);
    }

    #[test]
    fn noise_is_not_passed_on() {
        let mut t = Tracker::new(Some(LatLon { lat: 50.83, lon: -0.23 }), 60.0);
        let frame = |bytes: &[u8]| Frame { channel: Channel::B, bytes: bytes.to_vec(), time: 0.0, rssi_dbfs: -20.0 };
        // Received from noise: says it is a search and rescue aircraft, but is too short for one.
        assert!(!t.accept(&frame(&[0x24, 0x94, 0xBB, 0x5D, 0xE9, 0x24, 0xE0, 0x44, 0xA9, 0x5D, 0x73, 0x4D])));
        assert_eq!(t.ships.len(), 0);
        // One message without a position could be noise. A second makes it a ship.
        assert!(!t.accept(&static_report(0, 40, "SEA BREEZE")));
        assert!(t.accept(&static_report(1, 90, "MABC1")));
    }
}
