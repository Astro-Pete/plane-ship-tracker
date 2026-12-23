//! Compact Position Reporting: recovers latitude and longitude from the
//! truncated coordinates aircraft broadcast in alternating even/odd messages.

use super::message::CprPosition;

const SCALE: f64 = 131072.0; // 2^17

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LatLon {
    pub lat: f64,
    pub lon: f64,
}

/// Number of longitude zones at a latitude.
fn nl(lat: f64) -> i32 {
    let lat = lat.abs();
    if lat < 1e-9 {
        return 59;
    }
    if lat > 87.0 {
        return 1;
    }
    let a = 1.0 - (std::f64::consts::PI / 30.0).cos();
    let c = lat.to_radians().cos();
    let x = (1.0 - a / (c * c)).clamp(-1.0, 1.0);
    ((2.0 * std::f64::consts::PI / x.acos()) + 1e-9).floor() as i32
}

fn wrap_lon(lon: f64) -> f64 {
    (lon + 180.0).rem_euclid(360.0) - 180.0
}

/// Combines an even and an odd message. `latest_odd` selects which one the result
/// is for. Surface positions are ambiguous and need a nearby `reference`.
pub fn global(
    even: CprPosition,
    odd: CprPosition,
    latest_odd: bool,
    surface: bool,
    reference: Option<LatLon>,
) -> Option<LatLon> {
    let span = if surface { 90.0 } else { 360.0 };
    let (y0, y1) = (even.lat as f64 / SCALE, odd.lat as f64 / SCALE);
    let (x0, x1) = (even.lon as f64 / SCALE, odd.lon as f64 / SCALE);
    let j = (59.0 * y0 - 60.0 * y1 + 0.5).floor();
    let mut lat0 = span / 60.0 * (j.rem_euclid(60.0) + y0);
    let mut lat1 = span / 59.0 * (j.rem_euclid(59.0) + y1);
    if surface {
        let r = reference?;
        let nearest = |l: f64| if (l - r.lat).abs() <= (l - 90.0 - r.lat).abs() { l } else { l - 90.0 };
        lat0 = nearest(lat0);
        lat1 = nearest(lat1);
    } else {
        if lat0 >= 270.0 {
            lat0 -= 360.0;
        }
        if lat1 >= 270.0 {
            lat1 -= 360.0;
        }
    }
    if lat0.abs() > 90.0 || lat1.abs() > 90.0 || nl(lat0) != nl(lat1) {
        return None;
    }
    let (lat, x) = if latest_odd { (lat1, x1) } else { (lat0, x0) };
    let zones = nl(lat);
    let ni = (zones - latest_odd as i32).max(1) as f64;
    let m = (x0 * (zones - 1) as f64 - x1 * zones as f64 + 0.5).floor();
    let mut lon = wrap_lon(span / ni * (m.rem_euclid(ni) + x));
    if surface {
        let r = reference?;
        lon = (0..4)
            .map(|k| wrap_lon(lon + 90.0 * k as f64))
            .min_by(|a, b| wrap_lon(a - r.lon).abs().total_cmp(&wrap_lon(b - r.lon).abs()))?;
    }
    Some(LatLon { lat, lon })
}

/// Decodes one message using a position known to be nearby
/// (within about 180 nm airborne, 45 nm on the surface).
pub fn local(p: CprPosition, surface: bool, reference: LatLon) -> Option<LatLon> {
    let span = if surface { 90.0 } else { 360.0 };
    let resolve = |reference: f64, zone: f64, frac: f64| {
        let j = (reference / zone).floor()
            + (0.5 + reference.rem_euclid(zone) / zone - frac).floor();
        zone * (j + frac)
    };
    let lat = resolve(reference.lat, span / (60 - p.odd as i32) as f64, p.lat as f64 / SCALE);
    if lat.abs() > 90.0 {
        return None;
    }
    let ni = (nl(lat) - p.odd as i32).max(1) as f64;
    let lon = resolve(reference.lon, span / ni, p.lon as f64 / SCALE);
    Some(LatLon { lat, lon: wrap_lon(lon) })
}

/// Great-circle distance in nautical miles.
pub fn distance_nm(a: LatLon, b: LatLon) -> f64 {
    let (la, lb) = (a.lat.to_radians(), b.lat.to_radians());
    let dlat = (lb - la) / 2.0;
    let dlon = (b.lon - a.lon).to_radians() / 2.0;
    let h = dlat.sin().powi(2) + la.cos() * lb.cos() * dlon.sin().powi(2);
    2.0 * 3440.065 * h.sqrt().min(1.0).asin()
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVEN: CprPosition = CprPosition { odd: false, lat: 93000, lon: 51372 };
    const ODD: CprPosition = CprPosition { odd: true, lat: 74158, lon: 50194 };

    fn close(p: LatLon, lat: f64, lon: f64) {
        assert!((p.lat - lat).abs() < 1e-4 && (p.lon - lon).abs() < 1e-4, "{p:?}");
    }

    #[test]
    fn global_airborne() {
        close(global(EVEN, ODD, false, false, None).unwrap(), 52.25720, 3.91937);
    }

    #[test]
    fn local_airborne() {
        close(local(EVEN, false, LatLon { lat: 52.258, lon: 3.918 }).unwrap(), 52.25720, 3.91937);
    }

    #[test]
    fn zone_table_edges() {
        assert_eq!((nl(0.0), nl(10.4), nl(10.5), nl(87.0), nl(-88.0)), (59, 59, 58, 2, 1));
    }

    /// Encodes positions worldwide per the CPR definition and decodes them again.
    #[test]
    fn round_trips() {
        let encode = |p: LatLon, odd: bool, span: f64| {
            let dlat = span / (60 - odd as i32) as f64;
            let yz = (SCALE * p.lat.rem_euclid(dlat) / dlat + 0.5).floor();
            let rlat = dlat * (yz / SCALE + (p.lat / dlat).floor());
            let dlon = span / (nl(rlat) - odd as i32).max(1) as f64;
            let xz = (SCALE * p.lon.rem_euclid(dlon) / dlon + 0.5).floor();
            CprPosition { odd, lat: yz as u32 % 131072, lon: xz as u32 % 131072 }
        };
        let mut decoded = 0;
        for lat in (-80..=80).step_by(7) {
            for lon in (-179..=179).step_by(13) {
                let p = LatLon { lat: lat as f64 + 0.123, lon: lon as f64 + 0.456 };
                let near = LatLon { lat: p.lat + 0.1, lon: p.lon - 0.1 };
                for surface in [false, true] {
                    let span = if surface { 90.0 } else { 360.0 };
                    let (e, o) = (encode(p, false, span), encode(p, true, span));
                    for (latest_odd, m) in [(false, e), (true, o)] {
                        assert!(distance_nm(local(m, surface, near).unwrap(), p) < 0.02);
                        // None only when the pair straddles a longitude-zone boundary.
                        if let Some(q) = global(e, o, latest_odd, surface, Some(near)) {
                            assert!(distance_nm(q, p) < 0.02, "{p:?} {q:?}");
                            decoded += 1;
                        }
                    }
                }
            }
        }
        assert!(decoded > 2000, "{decoded}");
    }
}
