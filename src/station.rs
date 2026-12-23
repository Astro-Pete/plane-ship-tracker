//! Shares out the connected dongles: one for aircraft and one for ships, or a single
//! dongle for whichever is being viewed.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::map::Hub;
use crate::radio::{self, Gain, Recorder, Source, Tuning};
use crate::receiver::{self, Demodulate, Update};
use crate::settings::{Jobs, Mode};
use crate::{aircraft, ships};

/// How long a missing dongle keeps its job, so that a USB dropout does not retune the other one.
pub const GRACE: Duration = Duration::from_secs(30);
const TICK: Duration = Duration::from_millis(500);
const KINDS: [Mode; 2] = [Mode::Aircraft, Mode::Ships];

#[derive(Debug, Clone, PartialEq)]
pub struct Dongle {
    /// Identifies it between runs.
    pub key: String,
    pub label: String,
}

/// Where dongles come from; replaced by recordings when testing.
pub trait Dongles: Send + Sync {
    fn connected(&self) -> Vec<Dongle>;
    /// Must return a source even if the dongle cannot be opened yet.
    fn open(&self, key: &str, tuning: &Tuning) -> Source;
}

pub struct UsbDongles;

impl Dongles for UsbDongles {
    fn connected(&self) -> Vec<Dongle> {
        let list = radio::list_keyed().unwrap_or_default();
        list.into_iter().map(|(key, d)| Dongle { label: format!("{} ({key})", d.product), key }).collect()
    }

    fn open(&self, key: &str, tuning: &Tuning) -> Source {
        Source::dongle_when_ready(key, tuning)
    }
}

/// Decides which dongle does what. Saved choices come first, then whatever is happening now.
fn assign(present: &[String], now: &Jobs, saved: &Jobs, view: Mode) -> Jobs {
    let mut jobs = Jobs::default();
    if let [only] = present {
        let job = match view {
            Mode::Both => saved.job_of(only).or(now.job_of(only)).unwrap_or(Mode::Aircraft),
            one => one,
        };
        jobs.set(job, Some(only.clone()));
        return jobs;
    }
    for source in [saved, now] {
        for kind in KINDS {
            if let Some(key) = source.get(kind)
                && jobs.get(kind).is_none()
                && jobs.job_of(key).is_none()
                && present.contains(key)
            {
                jobs.set(kind, Some(key.clone()));
            }
        }
    }
    for kind in KINDS {
        if jobs.get(kind).is_none() {
            let spare = present.iter().find(|key| jobs.job_of(key).is_none()).cloned();
            jobs.set(kind, spare);
        }
    }
    jobs
}

struct Running {
    key: String,
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

/// Receives until `keep_going` says otherwise.
pub fn run(hub: &Arc<Hub>, dongles: Arc<dyn Dongles>, grace: Duration, keep_going: impl Fn() -> bool) {
    // Everything shares one clock, so what was heard before a switch keeps its age.
    let clock = Instant::now();
    let mut seen: Vec<(Dongle, Instant)> = Vec::new();
    let mut running: [Option<Running>; 2] = [None, None];

    while keep_going() {
        let now = Jobs {
            aircraft: running[0].as_ref().map(|r| r.key.clone()),
            ships: running[1].as_ref().map(|r| r.key.clone()),
        };
        let connected = dongles.connected();
        let sharing = now.aircraft.is_some() && now.ships.is_some();
        // On its own, a replacement dongle takes over from a missing one straight away.
        let patient = sharing || connected.is_empty();
        seen.retain(|(d, at)| patient && at.elapsed() < grace && !connected.iter().any(|c| c.key == d.key));
        seen.splice(0..0, connected.into_iter().map(|d| (d, Instant::now())));

        let present: Vec<String> = seen.iter().map(|(d, _)| d.key.clone()).collect();
        let mut saved = hub.jobs.lock().unwrap();
        let wanted = assign(&present, &now, &saved, hub.chosen_mode());
        // Remember who does what, as USB order can change between runs.
        if present.len() > 1 && *saved != wanted {
            *saved = wanted.clone();
            if let Err(e) = hub.settings.save_jobs(&wanted) {
                eprintln!("{e:#}");
            }
        }
        drop(saved);

        // Release every dongle that is changing before opening any, as they may be swapping.
        for (kind, slot) in KINDS.into_iter().zip(&mut running) {
            if slot.as_ref().is_some_and(|r| Some(&r.key) != wanted.get(kind) || r.thread.is_finished()) {
                stop(slot);
            }
        }
        for (kind, slot) in KINDS.into_iter().zip(&mut running) {
            if let (None, Some(key)) = (&slot, wanted.get(kind)) {
                eprintln!("Listening for {} with {key}", kind.name());
                *slot = Some(start(hub.clone(), dongles.clone(), kind, key.clone(), clock));
            }
        }
        let label = |key: &String| seen.iter().find(|(d, _)| d.key == *key).map(|(d, _)| d.label.clone());
        *hub.receiving.lock().unwrap() = Jobs {
            aircraft: wanted.aircraft.as_ref().and_then(label),
            ships: wanted.ships.as_ref().and_then(label),
        };
        if present.is_empty() {
            // Keep time, so what was heard ages and expires as usual.
            let (now, problem) = (clock.elapsed().as_secs_f64(), Some("no dongle connected".to_string()));
            let mut planes = hub.aircraft.lock().unwrap();
            planes.expire(now);
            planes.problem = problem.clone();
            drop(planes);
            let mut boats = hub.ships.lock().unwrap();
            boats.expire(now);
            boats.problem = problem;
        }
        thread::sleep(TICK);
    }
    running.iter_mut().for_each(stop);
}

/// Waits until the dongle has been released.
fn stop(slot: &mut Option<Running>) {
    if let Some(r) = slot.take() {
        r.stop.store(true, Ordering::Relaxed);
        let _ = r.thread.join();
    }
}

fn start(hub: Arc<Hub>, dongles: Arc<dyn Dongles>, kind: Mode, key: String, clock: Instant) -> Running {
    let stop = Arc::new(AtomicBool::new(false));
    let (stopping, name) = (stop.clone(), key.clone());
    let thread = thread::spawn(move || match kind {
        Mode::Ships => {
            let source = dongles.open(&name, &ships::tuning(Gain::Max, 0));
            listen(source, ships::demod::Demodulator::new(), &name, &stopping, clock, |u| {
                let mut tracker = hub.ships.lock().unwrap();
                u.frames.iter().for_each(|f| drop(tracker.update(f)));
                tracker.expire(u.now);
                tracker.problem = u.problem;
            })
        }
        _ => {
            let source = dongles.open(&name, &aircraft::tuning(Gain::Max, 0));
            listen(source, aircraft::demod::Demodulator::new(), &name, &stopping, clock, |u| {
                let mut tracker = hub.aircraft.lock().unwrap();
                u.frames.iter().for_each(|f| drop(tracker.update(f)));
                tracker.expire(u.now);
                tracker.problem = u.problem;
            })
        }
    });
    Running { key, stop, thread }
}

fn listen<D: Demodulate>(
    source: Source,
    mut demod: D,
    name: &str,
    stop: &AtomicBool,
    clock: Instant,
    mut apply: impl FnMut(Update<D>),
) {
    demod.skip(clock.elapsed().as_secs_f64());
    let (updates, worker) = receiver::start(source, demod, Recorder::none(), f64::INFINITY);
    let mut problem = None;
    // Updates keep coming even without a dongle, so `stop` is noticed within a few seconds.
    for update in &updates {
        match update {
            Ok(u) => {
                if u.problem != problem {
                    problem = u.problem.clone();
                    eprintln!("{name}: {}", problem.as_deref().unwrap_or("connected"));
                }
                apply(u);
            }
            Err(e) => eprintln!("{name}: {e:#}"),
        }
        if stop.load(Ordering::Relaxed) {
            break;
        }
    }
    // Release the dongle before anything else opens it.
    drop(updates);
    let _ = worker.join();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use std::path::PathBuf;
    use std::sync::Mutex;

    fn jobs(aircraft: &str, ships: &str) -> Jobs {
        let key = |s: &str| (!s.is_empty()).then(|| s.to_string());
        Jobs { aircraft: key(aircraft), ships: key(ships) }
    }

    #[test]
    fn shares_out_dongles() {
        let check = |present: &str, now: Jobs, saved: Jobs, view, expected: Jobs| {
            let present: Vec<String> = present.split_whitespace().map(String::from).collect();
            assert_eq!(assign(&present, &now, &saved, view), expected, "{present:?}");
        };
        let none = || jobs("", "");
        check("", none(), jobs("A", "B"), Mode::Both, none());
        // One dongle follows the view, unless that is both.
        check("A", none(), none(), Mode::Ships, jobs("", "A"));
        check("B", none(), jobs("A", "B"), Mode::Aircraft, jobs("B", ""));
        check("B", none(), jobs("A", "B"), Mode::Both, jobs("", "B"));
        check("B", jobs("", "B"), none(), Mode::Both, jobs("", "B"));
        // Two share the work whatever the view.
        check("A B", none(), none(), Mode::Ships, jobs("A", "B"));
        check("B A", none(), jobs("A", "B"), Mode::Both, jobs("A", "B"));
        // A second dongle takes the spare job; the first one's antenna suits what it is doing.
        check("A B", jobs("", "A"), none(), Mode::Ships, jobs("B", "A"));
        // Saved choices win, so that swapping works.
        check("A B", jobs("A", "B"), jobs("B", "A"), Mode::Both, jobs("B", "A"));
        // A stranger replaces only the missing one; a third is left unused.
        check("C B", none(), jobs("A", "B"), Mode::Both, jobs("C", "B"));
        check("C A B", none(), jobs("A", "B"), Mode::Both, jobs("A", "B"));
    }

    /// Dongles that play silence and can be unplugged.
    struct Silent {
        plugged: Mutex<Vec<&'static str>>,
        in_use: Mutex<Vec<(String, u32)>>,
        file: PathBuf,
    }

    impl Dongles for Silent {
        fn connected(&self) -> Vec<Dongle> {
            let keys = self.plugged.lock().unwrap();
            keys.iter().map(|k| Dongle { key: k.to_string(), label: format!("Dongle {k}") }).collect()
        }

        fn open(&self, key: &str, tuning: &Tuning) -> Source {
            self.in_use.lock().unwrap().push((key.into(), tuning.frequency_hz));
            Source::recording(&self.file, Some(tuning.sample_rate_hz)).unwrap()
        }
    }

    #[test]
    fn two_dongles_run_together_swap_and_survive_unplugging() {
        let folder = std::env::temp_dir().join(format!("tracker-test-station-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("silence.iq");
        std::fs::write(&file, vec![127u8; 40_000_000]).unwrap();
        let settings = Settings::at(folder.join("receiver.json"));
        let hub = Arc::new(Hub::new(None, 60.0, true, settings));
        let dongles =
            Arc::new(Silent { plugged: Mutex::new(vec!["A"]), in_use: Mutex::default(), file });
        let going = Arc::new(AtomicBool::new(true));
        let worker = {
            let (hub, dongles, going) = (hub.clone(), dongles.clone(), going.clone());
            thread::spawn(move || {
                run(&hub, dongles, Duration::from_secs(2), || going.load(Ordering::Relaxed))
            })
        };
        let wait_for = |what: &str, aircraft: &str, ships: &str| {
            let label = |k: &str| (!k.is_empty()).then(|| format!("Dongle {k}"));
            let expected = Jobs { aircraft: label(aircraft), ships: label(ships) };
            let start = Instant::now();
            while *hub.receiving.lock().unwrap() != expected {
                assert!(start.elapsed() < Duration::from_secs(8), "{what}: {:?}", hub.receiving.lock().unwrap());
                thread::sleep(Duration::from_millis(50));
            }
        };
        wait_for("one dongle", "A", "");
        *dongles.plugged.lock().unwrap() = vec!["B", "A"];
        wait_for("second one added", "A", "B");
        hub.swap_dongles().unwrap();
        wait_for("swapped", "B", "A");
        assert_eq!(hub.settings.load_jobs(), jobs("B", "A"));
        let opened = dongles.in_use.lock().unwrap().len();

        // A brief dropout leaves the other dongle alone; a long one frees it.
        *dongles.plugged.lock().unwrap() = vec!["A"];
        thread::sleep(Duration::from_millis(1200));
        wait_for("dropout", "B", "A");
        assert_eq!(dongles.in_use.lock().unwrap().len(), opened);
        wait_for("left on its own", "A", "");
        *dongles.plugged.lock().unwrap() = vec![];
        thread::sleep(Duration::from_millis(3500));
        assert_eq!(hub.aircraft.lock().unwrap().problem.as_deref(), Some("no dongle connected"));
        *dongles.plugged.lock().unwrap() = vec!["A", "B"];
        wait_for("both back", "B", "A");

        going.store(false, Ordering::Relaxed);
        worker.join().unwrap();
        let used = dongles.in_use.lock().unwrap();
        assert_eq!(used[0], ("A".into(), aircraft::FREQUENCY_HZ));
        assert!(used.contains(&("A".into(), ships::FREQUENCY_HZ)));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
