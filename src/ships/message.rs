//! AIS message parsing.

use crate::aircraft::cpr::LatLon;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Motion {
    pub position: Option<LatLon>,
    pub speed_kt: Option<f64>,
    /// Direction of travel, degrees true.
    pub course: Option<f64>,
    /// Direction the bow points, degrees true.
    pub heading: Option<f64>,
    pub status: Option<&'static str>,
}

/// Details that change rarely. Absent fields were not sent or were left blank.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Particulars {
    pub name: Option<String>,
    pub callsign: Option<String>,
    pub imo: Option<u32>,
    pub ship_type: Option<u8>,
    pub length_m: Option<u32>,
    pub width_m: Option<u32>,
    pub draught_m: Option<f64>,
    pub destination: Option<String>,
    pub eta: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    Position(Motion),
    Particulars(Particulars),
    /// Extended class B report and navigation marks carry both.
    Both(Motion, Particulars),
    /// Text broadcast about safety.
    Safety(String),
    /// Valid, but carries nothing we display.
    Other,
}

struct Bits<'a>(&'a [u8]);

impl Bits<'_> {
    fn len(&self) -> usize {
        self.0.len() * 8
    }

    /// Bits past the end read as zero, which every field here treats as blank.
    fn unsigned(&self, start: usize, len: usize) -> u32 {
        (start..start + len)
            .fold(0, |v, i| v << 1 | (self.0.get(i / 8).copied().unwrap_or(0) >> (7 - i % 8) & 1) as u32)
    }

    fn signed(&self, start: usize, len: usize) -> i32 {
        (self.unsigned(start, len) << (32 - len)) as i32 >> (32 - len)
    }

    fn text(&self, start: usize, chars: usize) -> Option<String> {
        const CHARS: &[u8; 64] = b"@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_ !\"#$%&'()*+,-./0123456789:;<=>?";
        let text: String = (0..chars)
            .map(|i| CHARS[self.unsigned(start + i * 6, 6) as usize] as char)
            .take_while(|&c| c != '@')
            .collect();
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_string())
    }

    /// Longitude then latitude, in units of 1/`scale` minutes.
    fn position(&self, start: usize, lon_bits: usize, lat_bits: usize, scale: f64) -> Option<LatLon> {
        let lon = self.signed(start, lon_bits) as f64 / scale / 60.0;
        let lat = self.signed(start + lon_bits, lat_bits) as f64 / scale / 60.0;
        // 181 and 91 mean "not available".
        (lon.abs() <= 180.0 && lat.abs() <= 90.0).then_some(LatLon { lat, lon })
    }

    fn speed(&self, start: usize) -> Option<f64> {
        let v = self.unsigned(start, 10);
        (v < 1023).then_some(v as f64 / 10.0)
    }

    fn course(&self, start: usize) -> Option<f64> {
        let v = self.unsigned(start, 12);
        (v < 3600).then_some(v as f64 / 10.0)
    }

    fn heading(&self, start: usize) -> Option<f64> {
        let v = self.unsigned(start, 9);
        (v < 360).then_some(v as f64)
    }

    /// Distances from the antenna to bow, stern, port and starboard.
    fn size(&self, start: usize) -> (Option<u32>, Option<u32>) {
        let some = |v: u32| (v > 0).then_some(v);
        (
            some(self.unsigned(start, 9) + self.unsigned(start + 9, 9)),
            some(self.unsigned(start + 18, 6) + self.unsigned(start + 24, 6)),
        )
    }

    fn ship_type(&self, start: usize) -> Option<u8> {
        let v = self.unsigned(start, 8) as u8;
        (v > 0).then_some(v)
    }

    fn eta(&self, start: usize) -> Option<String> {
        let (month, day) = (self.unsigned(start, 4), self.unsigned(start + 4, 5));
        let (hour, minute) = (self.unsigned(start + 9, 5), self.unsigned(start + 14, 6));
        if !(1..=12).contains(&month) || day == 0 {
            return None;
        }
        const MONTHS: [&str; 12] =
            ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        let date = format!("{day} {}", MONTHS[month as usize - 1]);
        Some(if hour < 24 && minute < 60 { format!("{date} {hour:02}:{minute:02} UTC") } else { date })
    }
}

/// Returns the sender's identity (MMSI) and the contents. `None` if the frame is not a
/// well-formed AIS message, which catches noise that happens to pass the checksum.
pub fn parse(frame: &[u8]) -> Option<(u32, Message)> {
    let b = Bits(frame);
    let kind = b.unsigned(0, 6);
    let lengths = match kind {
        1..=4 | 9 | 11 | 18 => 168..=168,
        5 => 424..=424,
        19 => 312..=312,
        21 => 272..=360,
        24 => 160..=168,
        27 => 96..=96,
        6..=8 | 10 | 12..=17 | 20 | 22 | 23 | 25 | 26 => 72..=1008,
        _ => return None,
    };
    let mmsi = b.unsigned(8, 30);
    if !lengths.contains(&b.len()) || !(1_000_000..=999_999_999).contains(&mmsi) {
        return None;
    }
    let message = match kind {
        1..=3 => Message::Position(Motion {
            position: b.position(61, 28, 27, 10_000.0),
            speed_kt: b.speed(50),
            course: b.course(116),
            heading: b.heading(128),
            status: status(b.unsigned(38, 4), mmsi),
        }),
        4 => Message::Position(Motion { position: b.position(79, 28, 27, 10_000.0), ..Default::default() }),
        5 => {
            let (length_m, width_m) = b.size(240);
            let draught = b.unsigned(294, 8);
            let imo = b.unsigned(40, 30);
            Message::Particulars(Particulars {
                name: b.text(112, 20),
                callsign: b.text(70, 7),
                imo: (1_000_000..=9_999_999).contains(&imo).then_some(imo),
                ship_type: b.ship_type(232),
                length_m,
                width_m,
                draught_m: (draught > 0).then_some(draught as f64 / 10.0),
                destination: b.text(302, 20),
                eta: b.eta(274),
            })
        }
        // Search and rescue aircraft report whole knots.
        9 => Message::Position(Motion {
            position: b.position(61, 28, 27, 10_000.0),
            speed_kt: Some(b.unsigned(50, 10)).filter(|&v| v < 1023).map(f64::from),
            course: b.course(116),
            ..Default::default()
        }),
        14 => b.text(40, (b.len() - 40) / 6).map_or(Message::Other, Message::Safety),
        18 | 19 => {
            let motion = Motion {
                position: b.position(57, 28, 27, 10_000.0),
                speed_kt: b.speed(46),
                course: b.course(112),
                heading: b.heading(124),
                status: None,
            };
            if kind == 18 {
                Message::Position(motion)
            } else {
                let (length_m, width_m) = b.size(271);
                let ship_type = b.ship_type(263);
                let name = b.text(143, 20);
                Message::Both(motion, Particulars { name, ship_type, length_m, width_m, ..Default::default() })
            }
        }
        21 => Message::Both(
            Motion { position: b.position(164, 28, 27, 10_000.0), ..Default::default() },
            Particulars { name: b.text(43, 20), ..Default::default() },
        ),
        24 if b.unsigned(38, 2) == 0 => {
            Message::Particulars(Particulars { name: b.text(40, 20), ..Default::default() })
        }
        24 if b.unsigned(38, 2) == 1 => {
            // Auxiliary craft (98...) send their mother ship's MMSI in place of a size.
            let (length_m, width_m) = if mmsi / 10_000_000 == 98 { (None, None) } else { b.size(132) };
            Message::Particulars(Particulars {
                callsign: b.text(90, 7),
                ship_type: b.ship_type(40),
                length_m,
                width_m,
                ..Default::default()
            })
        }
        27 => Message::Position(Motion {
            position: b.position(44, 18, 17, 10.0),
            speed_kt: Some(b.unsigned(79, 6)).filter(|&v| v < 63).map(f64::from),
            course: Some(b.unsigned(85, 9)).filter(|&v| v < 360).map(f64::from),
            heading: None,
            status: status(b.unsigned(40, 4), mmsi),
        }),
        _ => Message::Other,
    };
    Some((mmsi, message))
}

pub const NOT_UNDER_COMMAND: &str = "Not under command";
pub const AGROUND: &str = "Aground";
pub const BEACON_ACTIVE: &str = "Distress beacon";
pub const BEACON_TEST: &str = "Beacon test";

fn status(code: u32, mmsi: u32) -> Option<&'static str> {
    Some(match code {
        0 => "Under way",
        1 => "At anchor",
        2 => NOT_UNDER_COMMAND,
        3 => "Restricted manoeuvrability",
        4 => "Constrained by draught",
        5 => "Moored",
        6 => AGROUND,
        7 => "Fishing",
        8 => "Under sail",
        11 => "Towing astern",
        12 => "Pushing ahead",
        14 => BEACON_ACTIVE,
        // From anything else, this means that the status was never set.
        15 if beacon(mmsi).is_some() => BEACON_TEST,
        _ => return None,
    })
}

pub fn ship_type_name(code: u8) -> &'static str {
    match code {
        30 => "Fishing",
        31 | 32 => "Towing",
        33 => "Dredger",
        34 => "Diving",
        35 => "Military",
        36 => "Sailing",
        37 => "Pleasure craft",
        20..=29 => "Wing in ground",
        40..=49 => "High-speed craft",
        50 => "Pilot",
        51 => "Search and rescue",
        52 => "Tug",
        53 => "Port tender",
        54 => "Anti-pollution",
        55 => "Law enforcement",
        58 => "Medical",
        60..=69 => "Passenger",
        70..=79 => "Cargo",
        80..=89 => "Tanker",
        _ => "Other",
    }
}

/// Which kind of distress beacon an MMSI belongs to, as a code used in alerts.
pub fn beacon(mmsi: u32) -> Option<&'static str> {
    match mmsi / 1_000_000 {
        970 => Some("sart"),
        972 => Some("mob"),
        974 => Some("epirb"),
        _ => None,
    }
}

/// What kind of station an MMSI belongs to, from its number.
pub fn station(mmsi: u32) -> &'static str {
    match mmsi {
        0..=9_999_999 => "Coast station",
        111_000_000..=111_999_999 => "Rescue aircraft",
        970_000_000..=974_999_999 => "Distress beacon",
        980_000_000..=989_999_999 => "Auxiliary craft",
        990_000_000..=999_999_999 => "Navigation mark",
        _ => "Ship",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Unpacks the text form used by published examples (an AIVDM payload).
    fn payload(text: &str) -> Vec<u8> {
        let bits: Vec<u8> = text
            .bytes()
            .flat_map(|c| {
                let v = if c < 88 { c - 48 } else { c - 56 };
                (0..6).rev().map(move |i| v >> i & 1)
            })
            .collect();
        bits.as_chunks::<8>().0.iter().map(|b| b.iter().fold(0, |v, bit| v << 1 | bit)).collect()
    }

    #[test]
    fn position_report() {
        let (mmsi, Message::Position(m)) = parse(&payload("177KQJ5000G?tO`K>RA1wUbN0TKH")).unwrap() else { panic!() };
        assert_eq!(mmsi, 477553000);
        let p = m.position.unwrap();
        assert!((p.lat - 47.582833).abs() < 1e-5 && (p.lon + 122.345833).abs() < 1e-5, "{p:?}");
        assert_eq!((m.speed_kt, m.course, m.heading, m.status), (Some(0.0), Some(51.0), Some(181.0), Some("Moored")));
    }

    #[test]
    fn voyage_details() {
        let text = "55?MbV02;H;s<HtKR20EHE:0@T4@Dn2222222216L961O5Gf0NSQEp6ClRp888888888880";
        let (mmsi, Message::Particulars(p)) = parse(&payload(text)).unwrap() else { panic!() };
        assert_eq!(mmsi, 351759000);
        assert_eq!(p.name.as_deref(), Some("EVER DIADEM"));
        assert_eq!(p.callsign.as_deref(), Some("3FOF8"));
        assert_eq!(p.destination.as_deref(), Some("NEW YORK"));
        assert_eq!((p.imo, p.ship_type, p.length_m, p.width_m), (Some(9134270), Some(70), Some(295), Some(32)));
        assert_eq!((p.draught_m, p.eta.as_deref()), (Some(12.2), Some("15 May 14:00 UTC")));
    }

    #[test]
    fn rejects_malformed_messages() {
        let good = payload("177KQJ5000G?tO`K>RA1wUbN0TKH");
        assert!(parse(&good[..20]).is_none());
        assert!(parse(&[0; 21]).is_none());
        assert!(parse(&[]).is_none());
    }
}
