//! Passes received messages on to other programs, unchanged: aircraft to feeder programs such
//! as PiAware that connect here (Beast format over TCP), ships to addresses given by sites
//! such as AISHub (NMEA text over UDP). Both are off until chosen.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::access::is_nearby;
use crate::aircraft;
use crate::log::note;
use crate::ships::{self, demod::Channel};

/// Where feeder programs expect Beast data.
pub const BEAST_PORT: u16 = 30005;
const MAX_CLIENTS: usize = 16;
const MAX_DESTINATIONS: usize = 5;
/// Batches held for a feeder that is slow to read. Beyond this it is disconnected.
const QUEUE: usize = 256;
const LOOK_UP_AGAIN: Duration = Duration::from_secs(300);
const RETRY_LOOK_UP: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FeedChoice {
    /// Whether feeder programs may connect for aircraft.
    pub aircraft: bool,
    /// Where to send ships, each as "host:port".
    pub ships: Vec<String>,
}

impl FeedChoice {
    /// Reads `{"aircraft": true, "ships": ["host:port"]}`. None if any part is invalid.
    pub fn parse(v: &Value) -> Option<Self> {
        let ships = v["ships"].as_array()?;
        let ships: Vec<String> = ships.iter().map(|d| d.as_str().filter(|d| is_destination(d)).map(String::from)).collect::<Option<_>>()?;
        (ships.len() <= MAX_DESTINATIONS).then_some(Self { aircraft: v["aircraft"].as_bool()?, ships })
    }

    pub fn to_json(&self) -> Value {
        json!({ "aircraft": self.aircraft, "ships": self.ships })
    }
}

fn is_destination(text: &str) -> bool {
    text.rsplit_once(':').is_some_and(|(host, port)| {
        let good = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-');
        !host.is_empty() && host.len() <= 253 && host.chars().all(good) && port.parse::<u16>().is_ok_and(|p| p > 0)
    })
}

struct Client {
    id: u64,
    queue: SyncSender<Arc<[u8]>>,
}

pub struct Feeds {
    choice: Mutex<FeedChoice>,
    clients: Mutex<Vec<Client>>,
    /// The port in use, once listening.
    port: Mutex<Option<u16>>,
    aircraft_problem: Mutex<Option<String>>,
    aircraft_sent: AtomicU64,
    ships_queue: Mutex<Option<SyncSender<Vec<String>>>>,
    /// Problems by destination.
    ship_problems: Mutex<HashMap<String, String>>,
    ships_sent: AtomicU64,
    /// Marks which parts belong together when a message needs several sentences.
    sequence: AtomicU64,
}

impl Feeds {
    pub fn new(choice: FeedChoice) -> Self {
        Self {
            choice: Mutex::new(choice),
            clients: Mutex::default(),
            port: Mutex::default(),
            aircraft_problem: Mutex::default(),
            aircraft_sent: AtomicU64::new(0),
            ships_queue: Mutex::default(),
            ship_problems: Mutex::default(),
            ships_sent: AtomicU64::new(0),
            sequence: AtomicU64::new(0),
        }
    }

    pub fn choice(&self) -> FeedChoice {
        self.choice.lock().unwrap().clone()
    }

    pub fn choose(&self, choice: FeedChoice) {
        *self.choice.lock().unwrap() = choice;
    }

    /// Starts the background work, which waits until something is chosen.
    pub fn start(self: &Arc<Self>, listen_on: Ipv4Addr, port: u16) {
        let feeds = self.clone();
        thread::spawn(move || feeds.accept_feeders(listen_on, port));
        let (tx, rx) = sync_channel(QUEUE);
        *self.ships_queue.lock().unwrap() = Some(tx);
        let feeds = self.clone();
        thread::spawn(move || feeds.send_ships(rx));
    }

    pub fn aircraft(&self, frames: &[aircraft::message::Frame]) {
        let mut clients = self.clients.lock().unwrap();
        if frames.is_empty() || clients.is_empty() {
            return;
        }
        let bytes: Arc<[u8]> = frames.iter().flat_map(beast).collect::<Vec<u8>>().into();
        clients.retain(|c| match c.queue.try_send(bytes.clone()) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                note("Disconnected a feeder that had stopped reading.");
                false
            }
            Err(TrySendError::Disconnected(_)) => false,
        });
        self.aircraft_sent.fetch_add(frames.len() as u64, Ordering::Relaxed);
    }

    pub fn ships(&self, frames: &[ships::demod::Frame]) {
        if frames.is_empty() || self.choice.lock().unwrap().ships.is_empty() {
            return;
        }
        let sentences = frames.iter().flat_map(|f| nmea(f.channel, &f.bytes, &self.sequence)).collect();
        if let Some(queue) = &*self.ships_queue.lock().unwrap() {
            // If the network is that far behind, skipping some is better than delaying reception.
            let _ = queue.try_send(sentences);
        }
    }

    pub fn state(&self) -> Value {
        let choice = self.choice();
        let problems = self.ship_problems.lock().unwrap();
        let ships: Vec<Value> = choice.ships.iter().map(|to| json!({ "to": to, "problem": problems.get(to) })).collect();
        json!({
            "aircraft": choice.aircraft,
            "port": *self.port.lock().unwrap(),
            "feeders": self.clients.lock().unwrap().len(),
            "aircraft_sent": self.aircraft_sent.load(Ordering::Relaxed),
            "aircraft_problem": *self.aircraft_problem.lock().unwrap(),
            "ships": ships,
            "ships_sent": self.ships_sent.load(Ordering::Relaxed),
        })
    }

    fn accept_feeders(self: Arc<Self>, listen_on: Ipv4Addr, port: u16) {
        let mut listener: Option<TcpListener> = None;
        let mut next_id = 0;
        loop {
            thread::sleep(Duration::from_millis(200));
            if !self.choice.lock().unwrap().aircraft {
                if listener.take().is_some() {
                    note("Stopped letting feeders connect.");
                }
                *self.port.lock().unwrap() = None;
                *self.aircraft_problem.lock().unwrap() = None;
                self.clients.lock().unwrap().clear();
                continue;
            }
            let Some(open) = &listener else {
                let opened = TcpListener::bind((listen_on, port)).and_then(|l| l.set_nonblocking(true).map(|_| l));
                let problem = match opened {
                    Ok(l) => {
                        *self.port.lock().unwrap() = l.local_addr().ok().map(|a| a.port());
                        note(format!("Feeders can connect on port {port}."));
                        listener = Some(l);
                        None
                    }
                    Err(e) => Some(format!("port {port} is not available ({e}). Another program may be using it")),
                };
                *self.aircraft_problem.lock().unwrap() = problem;
                continue;
            };
            while let Ok((stream, from)) = open.accept() {
                let full = self.clients.lock().unwrap().len() >= MAX_CLIENTS;
                if full || !is_nearby(from.ip()) {
                    continue; // Closes the connection.
                }
                next_id += 1;
                if let Err(e) = self.clone().add_feeder(stream, from, next_id) {
                    note(format!("Could not serve the feeder at {from}: {e}"));
                }
            }
        }
    }

    fn add_feeder(self: Arc<Self>, stream: TcpStream, from: SocketAddr, id: u64) -> std::io::Result<()> {
        stream.set_nonblocking(false)?; // Inherited from the listener on some systems.
        stream.set_nodelay(true)?;
        stream.set_write_timeout(Some(Duration::from_secs(10)))?;
        let mut incoming = stream.try_clone()?;
        let gone = Arc::new(AtomicBool::new(false));
        let (queue, waiting) = sync_channel::<Arc<[u8]>>(QUEUE);
        let noticed = gone.clone();
        // Feeders may send settings meant for a real receiver. Reading also shows when they leave.
        thread::Builder::new().spawn(move || {
            let mut unused = [0; 256];
            while incoming.read(&mut unused).is_ok_and(|n| n > 0) {}
            noticed.store(true, Ordering::Relaxed);
        })?;
        self.clients.lock().unwrap().push(Client { id, queue });
        note(format!("Feeder connected from {}.", from.ip()));
        thread::spawn(move || {
            let mut out = &stream;
            while !gone.load(Ordering::Relaxed) {
                match waiting.recv_timeout(Duration::from_millis(500)) {
                    Ok(bytes) if out.write_all(&bytes).is_ok() => {}
                    Err(RecvTimeoutError::Timeout) => {}
                    _ => break,
                }
            }
            // Also ends the reading thread. Fails harmlessly if already closed.
            let _ = stream.shutdown(Shutdown::Both);
            self.clients.lock().unwrap().retain(|c| c.id != id);
            note(format!("Feeder at {} disconnected.", from.ip()));
        });
        Ok(())
    }

    fn send_ships(&self, batches: Receiver<Vec<String>>) {
        let mut socket = None;
        // Each destination's address, if found, and when to look again.
        let mut found: HashMap<String, (Result<SocketAddr, String>, Instant)> = HashMap::new();
        for sentences in batches {
            let destinations = self.choice().ships;
            found.retain(|to, _| destinations.contains(to));
            let mut problems = HashMap::new();
            for to in &destinations {
                if found.get(to).is_none_or(|(_, again)| Instant::now() >= *again) {
                    let address = look_up(to);
                    let wait = if address.is_ok() { LOOK_UP_AGAIN } else { RETRY_LOOK_UP };
                    found.insert(to.clone(), (address, Instant::now() + wait));
                }
                let sent = found[to].0.clone().and_then(|address| {
                    if socket.is_none() {
                        socket = Some(UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).map_err(|e| e.to_string())?);
                    }
                    let socket = socket.as_ref().expect("just opened");
                    sentences.iter().try_for_each(|s| socket.send_to(s.as_bytes(), address).map(drop)).map_err(|e| e.to_string())
                });
                match sent {
                    Ok(()) => drop(self.ships_sent.fetch_add(sentences.len() as u64, Ordering::Relaxed)),
                    Err(e) => drop(problems.insert(to.clone(), e)),
                }
            }
            *self.ship_problems.lock().unwrap() = problems;
        }
    }
}

fn look_up(to: &str) -> Result<SocketAddr, String> {
    let mut addresses = to.to_socket_addrs().map_err(|_| "address not found".to_string())?;
    addresses.find(|a| matches!(a.ip(), IpAddr::V4(_))).ok_or_else(|| "address not found".into())
}

/// One message in the Beast binary format: its length type, a 12 MHz clock, the signal
/// strength and the message. Any 0x1A after the first two bytes is sent twice.
fn beast(frame: &aircraft::message::Frame) -> Vec<u8> {
    let ticks = (frame.time * 12e6).round() as u64;
    let strength = (10f32.powf(frame.rssi_dbfs / 20.0) * 255.0).round().clamp(1.0, 255.0) as u8;
    let mut out = vec![0x1A, if frame.bytes.len() == 7 { b'2' } else { b'3' }];
    for &b in ticks.to_be_bytes()[2..].iter().chain([&strength]).chain(&frame.bytes) {
        out.push(b);
        if b == 0x1A {
            out.push(b);
        }
    }
    out
}

/// A message as `!AIVDM` sentences, each at most 82 characters including the line ending.
fn nmea(channel: Channel, bytes: &[u8], sequence: &AtomicU64) -> Vec<String> {
    const LONGEST: usize = 56;
    let bit = |i: usize| bytes.get(i / 8).map_or(0, |b| b >> (7 - i % 8) & 1);
    let text: Vec<u8> = (0..bytes.len() * 8)
        .step_by(6)
        .map(|start| {
            let v = (start..start + 6).fold(0, |v, i| v << 1 | bit(i));
            if v < 40 { v + 48 } else { v + 56 }
        })
        .collect();
    let padding = text.len() * 6 - bytes.len() * 8;
    let parts = text.len().div_ceil(LONGEST);
    let group = if parts > 1 { (sequence.fetch_add(1, Ordering::Relaxed) % 10).to_string() } else { String::new() };
    let letter = if channel == Channel::A { 'A' } else { 'B' };
    let sentence = |(i, part): (usize, &[u8])| {
        let fill = if i + 1 == parts { padding } else { 0 };
        let part: String = part.iter().map(|&c| c as char).collect();
        let body = format!("AIVDM,{parts},{},{group},{letter},{part},{fill}", i + 1);
        let sum = body.bytes().fold(0, |sum, b| sum ^ b);
        format!("!{body}*{sum:02X}\r\n")
    };
    text.chunks(LONGEST).enumerate().map(sentence).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    fn frame(bytes: &str, time: f64) -> aircraft::message::Frame {
        aircraft::message::Frame { icao: 0x4840D6, bytes: hex(bytes), time, rssi_dbfs: -20.0 }
    }

    fn eventually(what: &str, check: impl Fn() -> bool) {
        let start = Instant::now();
        while !check() {
            assert!(start.elapsed() < Duration::from_secs(5), "{what}");
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn beast_message() {
        // 26/12e6 s puts 0x1A in the clock, which must be doubled. -20 dBFS is a tenth of 255.
        let sent = beast(&frame("8D4840D6202CC371C32CE0576098", 26.0 / 12e6));
        assert_eq!(sent, [hex("1A33"), hex("00000000001A1A"), hex("1A1A"), hex("8D4840D6202CC371C32CE0576098")].concat());
        assert_eq!(beast(&frame("5D4840D6000000", 1.0))[..8], hex("1A32000000B71B00"));
    }

    /// Published examples, whose text and checksum must come out the same.
    #[test]
    fn nmea_sentences() {
        let unpack = |text: &str| -> Vec<u8> {
            let bits: Vec<u8> = text
                .bytes()
                .flat_map(|c| (0..6).rev().map(move |i| (if c < 88 { c - 48 } else { c - 56 }) >> i & 1))
                .collect();
            bits.as_chunks::<8>().0.iter().map(|b| b.iter().fold(0, |v, bit| v << 1 | bit)).collect()
        };
        let sequence = AtomicU64::new(3);
        let one = nmea(Channel::B, &unpack("177KQJ5000G?tO`K>RA1wUbN0TKH"), &sequence);
        assert_eq!(one, ["!AIVDM,1,1,,B,177KQJ5000G?tO`K>RA1wUbN0TKH,0*5C\r\n"]);

        let long = "55?MbV02;H;s<HtKR20EHE:0@T4@Dn2222222216L961O5Gf0NSQEp6ClRp888888888880";
        let two = nmea(Channel::A, &unpack(long), &sequence);
        assert_eq!(two.len(), 2);
        assert!(two[0].starts_with("!AIVDM,2,1,3,A,") && two[1].starts_with("!AIVDM,2,2,3,A,"), "{two:?}");
        assert!(two[1].contains(",2*") && two.iter().all(|s| s.len() <= 82), "{two:?}");
        let joined: String = two.iter().map(|s| s.split(',').nth(5).unwrap()).collect();
        assert_eq!(joined, long);
    }

    #[test]
    fn destinations() {
        let parse = |v| FeedChoice::parse(&v);
        let good = parse(json!({ "aircraft": true, "ships": ["data.example.com:2345", "10.0.0.2:5000"] })).unwrap();
        assert_eq!(parse(good.to_json()), Some(good));
        for bad in ["example.com", "example.com:0", "example.com:70000", ":5000", "http://example.com:80", "a b:80", "[::1]:80"] {
            assert_eq!(parse(json!({ "aircraft": true, "ships": [bad] })), None, "{bad}");
        }
        assert_eq!(parse(json!({ "aircraft": false, "ships": vec!["a:1"; 6] })), None);
        assert_eq!(parse(json!({ "ships": [] })), None);
    }

    #[test]
    fn feeders_connect_and_leave() {
        let feeds = Arc::new(Feeds::new(FeedChoice::default()));
        feeds.start(Ipv4Addr::LOCALHOST, 0);
        thread::sleep(Duration::from_millis(300));
        assert!(feeds.state()["port"].is_null(), "off until chosen");
        feeds.choose(FeedChoice { aircraft: true, ships: Vec::new() });
        eventually("listens", || feeds.port.lock().unwrap().is_some());
        let port = feeds.port.lock().unwrap().unwrap();
        let connect = || {
            let s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            s
        };
        let (mut a, mut b) = (connect(), connect());
        let count = |n: usize| move |f: &Feeds| f.clients.lock().unwrap().len() == n;
        eventually("two connect", || count(2)(&feeds));
        let f = frame("8D4840D6202CC371C32CE0576098", 2.0);
        feeds.aircraft(std::slice::from_ref(&f));
        let expected = beast(&f);
        for s in [&mut a, &mut b] {
            let mut got = vec![0; expected.len()];
            s.read_exact(&mut got).unwrap();
            assert_eq!(got, expected);
        }
        drop(a);
        eventually("notices one leave with nothing being sent", || count(1)(&feeds));
        feeds.choose(FeedChoice::default());
        eventually("lets go of the rest", || count(0)(&feeds));
        assert_eq!(b.read(&mut [0; 8]).unwrap(), 0);
    }

    #[test]
    fn ships_are_sent_and_problems_shown() {
        let listener = UdpSocket::bind("127.0.0.1:0").unwrap();
        listener.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let to = listener.local_addr().unwrap().to_string();
        let feeds = Arc::new(Feeds::new(FeedChoice { aircraft: false, ships: vec![to, "no-such-host.invalid:99".into()] }));
        feeds.start(Ipv4Addr::LOCALHOST, 0);
        let bytes = hex("04C7DA1A800005F7F27D9B38A207F95AA780915B");
        feeds.ships(&[ships::demod::Frame { channel: Channel::A, bytes, time: 0.0, rssi_dbfs: -10.0 }]);
        let mut got = [0; 200];
        let n = listener.recv(&mut got).unwrap();
        assert!(got[..n].starts_with(b"!AIVDM,1,1,,A,") && got[..n].ends_with(b"\r\n"));
        eventually("reports the bad address", || feeds.state()["ships"][1]["problem"] == "address not found");
        assert!(feeds.state()["ships"][0]["problem"].is_null());
    }
}
