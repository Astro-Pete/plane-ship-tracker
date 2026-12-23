//! Mode S message parsing: turns a CRC-checked frame into its contents.

const CRC_POLY: u32 = 0xFFF409;

const CRC_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = (i as u32) << 16;
        let mut bit = 0;
        while bit < 8 {
            c = if c & 0x80_0000 != 0 { (c << 1) ^ CRC_POLY } else { c << 1 };
            bit += 1;
        }
        table[i] = c & 0xFF_FFFF;
        i += 1;
    }
    table
};

/// CRC remainder XOR the parity field. Zero for an intact DF17/18 squitter; the
/// aircraft address for replies that overlay it on the parity.
pub fn crc_residual(frame: &[u8]) -> u32 {
    let (body, parity) = frame.split_at(frame.len() - 3);
    let crc = body.iter().fold(0u32, |crc, &b| {
        ((crc << 8) ^ CRC_TABLE[((crc >> 16) as u8 ^ b) as usize]) & 0xFF_FFFF
    });
    crc ^ be24(parity)
}

fn be24(b: &[u8]) -> u32 {
    (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32
}

pub fn downlink_format(frame: &[u8]) -> u8 {
    frame[0] >> 3
}

/// Address transmitted in the clear (DF11, DF17, DF18).
pub fn clear_address(frame: &[u8]) -> u32 {
    be24(&frame[1..4])
}

/// A frame whose checksum has been accepted.
#[derive(Debug, Clone)]
pub struct Frame {
    pub icao: u32,
    pub bytes: Vec<u8>,
    /// Seconds since the start of the sample stream.
    pub time: f64,
    /// Signal strength relative to full scale.
    pub rssi_dbfs: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CprPosition {
    pub odd: bool,
    pub lat: u32,
    pub lon: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Heading {
    /// Direction of travel over the ground, degrees true.
    Track(f64),
    /// Direction the nose points (airspeed reports).
    Nose(f64),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Message {
    Identity { callsign: String, category: String },
    AirbornePosition { altitude_ft: Option<i32>, gnss_altitude: bool, position: Option<CprPosition> },
    SurfacePosition { speed_kt: Option<f64>, track: Option<f64>, position: CprPosition },
    Velocity { speed_kt: Option<f64>, airspeed: bool, heading: Option<Heading>, vertical_fpm: Option<i32> },
    Status { squawk: String, emergency: u8 },
    Altitude { altitude_ft: Option<i32> },
    Squawk { squawk: String },
    /// Valid, but carries nothing we display.
    Other,
}

/// Extracts `len` bits starting at `start` (0-based, most significant first).
fn bits(data: &[u8], start: usize, len: usize) -> u32 {
    (start..start + len).fold(0, |v, i| v << 1 | (data[i / 8] >> (7 - i % 8) & 1) as u32)
}

pub fn parse(frame: &[u8]) -> Message {
    match downlink_format(frame) {
        0 | 4 | 16 | 20 => Message::Altitude { altitude_ft: altitude13(bits(frame, 19, 13)) },
        5 | 21 => Message::Squawk { squawk: squawk(bits(frame, 19, 13)) },
        17 | 18 => parse_extended(&frame[4..11]),
        _ => Message::Other,
    }
}

fn parse_extended(me: &[u8]) -> Message {
    let type_code = bits(me, 0, 5);
    match type_code {
        1..=4 => {
            const CHARS: &[u8; 64] =
                b"#ABCDEFGHIJKLMNOPQRSTUVWXYZ##### ###############0123456789######";
            let callsign: String =
                (0..8).map(|i| CHARS[bits(me, 8 + i * 6, 6) as usize] as char).collect();
            if callsign.contains('#') {
                return Message::Other;
            }
            let set = (b'A' + (4 - type_code) as u8) as char;
            Message::Identity {
                callsign: callsign.trim().to_string(),
                category: format!("{set}{}", bits(me, 5, 3)),
            }
        }
        5..=8 => Message::SurfacePosition {
            speed_kt: surface_speed(bits(me, 5, 7)),
            track: (bits(me, 12, 1) == 1).then(|| bits(me, 13, 7) as f64 * 360.0 / 128.0),
            position: cpr(me),
        },
        // Type 0 is altitude without a position.
        0 | 9..=18 => {
            let field = bits(me, 8, 12);
            // Re-insert the metric flag that the 12-bit form leaves out.
            let altitude_ft = altitude13((field & 0xFC0) << 1 | field & 0x3F);
            Message::AirbornePosition {
                altitude_ft,
                gnss_altitude: false,
                position: (type_code != 0).then(|| cpr(me)),
            }
        }
        20..=22 => Message::AirbornePosition {
            altitude_ft: Some((bits(me, 8, 12) as f64 * 3.28084).round() as i32),
            gnss_altitude: true,
            position: Some(cpr(me)),
        },
        19 => velocity(me),
        28 if bits(me, 5, 3) == 1 => Message::Status {
            squawk: squawk(bits(me, 11, 13)),
            emergency: bits(me, 8, 3) as u8,
        },
        _ => Message::Other,
    }
}

fn cpr(me: &[u8]) -> CprPosition {
    CprPosition { odd: bits(me, 21, 1) == 1, lat: bits(me, 22, 17), lon: bits(me, 39, 17) }
}

fn velocity(me: &[u8]) -> Message {
    let subtype = bits(me, 5, 3);
    let scale = if subtype == 2 || subtype == 4 { 4.0 } else { 1.0 };
    let (speed_kt, airspeed, heading) = match subtype {
        1 | 2 => {
            let (ew, ns) = (bits(me, 14, 10), bits(me, 25, 10));
            if ew == 0 || ns == 0 {
                (None, false, None)
            } else {
                let sign = |bit| if bits(me, bit, 1) == 1 { -1.0 } else { 1.0 };
                let east = (ew - 1) as f64 * scale * sign(13);
                let north = (ns - 1) as f64 * scale * sign(24);
                let speed = east.hypot(north);
                let track = east.atan2(north).to_degrees().rem_euclid(360.0);
                (Some(speed), false, (speed > 0.0).then_some(Heading::Track(track)))
            }
        }
        3 | 4 => {
            let speed = bits(me, 25, 10);
            (
                (speed != 0).then(|| (speed - 1) as f64 * scale),
                true,
                (bits(me, 13, 1) == 1).then(|| Heading::Nose(bits(me, 14, 10) as f64 * 360.0 / 1024.0)),
            )
        }
        _ => return Message::Other,
    };
    let rate = bits(me, 37, 9) as i32;
    let vertical_fpm =
        (rate != 0).then(|| (rate - 1) * 64 * if bits(me, 36, 1) == 1 { -1 } else { 1 });
    Message::Velocity { speed_kt, airspeed, heading, vertical_fpm }
}

fn surface_speed(code: u32) -> Option<f64> {
    let c = code as f64;
    match code {
        1 => Some(0.0),
        2..=8 => Some(0.125 + (c - 2.0) * 0.125),
        9..=12 => Some(1.0 + (c - 9.0) * 0.25),
        13..=38 => Some(2.0 + (c - 13.0) * 0.5),
        39..=93 => Some(15.0 + (c - 39.0)),
        94..=108 => Some(70.0 + (c - 94.0) * 2.0),
        109..=123 => Some(100.0 + (c - 109.0) * 5.0),
        124 => Some(175.0),
        _ => None,
    }
}

/// Splits a 13-bit identity field (C1 A1 C2 A2 C4 A4 X B1 D1 B2 D2 B4 D4) into A, B, C, D.
fn abcd(field: u32) -> [u32; 4] {
    let bit = |n: u32| field >> (12 - n) & 1;
    [
        bit(1) << 2 | bit(3) << 1 | bit(5),
        bit(7) << 2 | bit(9) << 1 | bit(11),
        bit(0) << 2 | bit(2) << 1 | bit(4),
        bit(8) << 2 | bit(10) << 1 | bit(12),
    ]
    // Each group is stored 1-2-4, i.e. the first transmitted bit is the units bit.
    .map(|g| (g & 1) << 2 | g & 2 | g >> 2)
}

fn squawk(field: u32) -> String {
    abcd(field).iter().map(|d| d.to_string()).collect()
}

/// Barometric altitude in feet from a 13-bit altitude field.
fn altitude13(field: u32) -> Option<i32> {
    if field == 0 {
        return None;
    }
    if field & 0x40 != 0 {
        return None; // Metric altitudes are not used in practice.
    }
    if field & 0x10 != 0 {
        let n = (field & 0x1F80) >> 2 | (field & 0x20) >> 1 | field & 0xF;
        return Some(n as i32 * 25 - 1000);
    }
    gillham_altitude(field)
}

/// Older transponders: 100 ft steps in Gillham (Gray) code.
fn gillham_altitude(field: u32) -> Option<i32> {
    let gray = |code: u32| {
        let (mut v, mut shift) = (code, code >> 1);
        while shift != 0 {
            v ^= shift;
            shift >>= 1;
        }
        v as i32
    };
    let bit = |n: u32| field >> (12 - n) & 1;
    // D2 D4 A1 A2 A4 B1 B2 B4, then C1 C2 C4.
    let n500 = gray([10, 12, 1, 3, 5, 7, 9, 11].iter().fold(0, |v, &n| v << 1 | bit(n)));
    let mut n100 = gray(bit(0) << 2 | bit(2) << 1 | bit(4));
    if matches!(n100, 0 | 5 | 6) {
        return None;
    }
    if n100 == 7 {
        n100 = 5;
    }
    if n500 % 2 == 1 {
        n100 = 6 - n100;
    }
    Some(n500 * 500 + n100 * 100 - 1300)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    // Published reference messages from "The 1090 Megahertz Riddle" and pyModeS.
    #[test]
    fn callsign() {
        let f = hex("8D4840D6202CC371C32CE0576098");
        assert_eq!(crc_residual(&f), 0);
        assert_eq!(clear_address(&f), 0x4840D6);
        assert_eq!(parse(&f), Message::Identity { callsign: "KLM1023".into(), category: "A0".into() });
    }

    #[test]
    fn ground_velocity() {
        let Message::Velocity { speed_kt, airspeed, heading: Some(Heading::Track(t)), vertical_fpm } =
            parse(&hex("8D485020994409940838175B284F"))
        else {
            panic!()
        };
        assert!((speed_kt.unwrap() - 159.2).abs() < 0.1 && !airspeed);
        assert!((t - 182.88).abs() < 0.01);
        assert_eq!(vertical_fpm, Some(-832));
    }

    #[test]
    fn airspeed_velocity() {
        let Message::Velocity { speed_kt, airspeed, heading: Some(Heading::Nose(h)), vertical_fpm } =
            parse(&hex("8DA05F219B06B6AF189400CBC33F"))
        else {
            panic!()
        };
        assert!(speed_kt == Some(375.0) && airspeed);
        assert!((h - 243.98).abs() < 0.01);
        assert_eq!(vertical_fpm, Some(-2304));
    }

    #[test]
    fn altitude_and_squawk_replies() {
        assert_eq!(
            parse(&hex("A02014B400000000000000F9D514")),
            Message::Altitude { altitude_ft: Some(32300) }
        );
        assert_eq!(
            parse(&hex("A800292DFFBBA9383FFCEB903D01")),
            Message::Squawk { squawk: "1346".into() }
        );
    }

    #[test]
    fn crc_detects_every_single_bit_error() {
        let good = hex("8D4840D6202CC371C32CE0576098");
        for i in 0..112 {
            let mut bad = good.clone();
            bad[i / 8] ^= 0x80 >> (i % 8);
            assert_ne!(crc_residual(&bad), 0);
        }
    }
}
