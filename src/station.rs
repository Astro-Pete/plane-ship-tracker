//! Shares out the connected dongles: one for aircraft and one for ships, or a single
//! dongle for whichever is being viewed, taking turns if that is both.

use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::log::note;
use crate::map::Hub;
use crate::radio::{self, Gain, Recorder, Source, Tuning};
use crate::receiver::{self, Demodulate, Update};
use crate::settings::{Jobs, Mode};
use crate::{aircraft, ships};

pub struct Timing {
    /// How long a missing dongle keeps its job, so that a USB dropout does not retune the other one.
    pub grace: Duration,
    /// How long one dongle spends on aircraft and then on ships, instead of what the user chose.
    pub turns: Option<[Duration; 2]>,
}

pub const TIMING: Timing = Timing { grace: Duration::from_secs(30), turns: None };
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
    /// Moves a dongle that is already open to another band.
    fn retune(&self, mut source: Source, _key: &str, tuning: &Tuning) -> Source {
        source.retune(tuning);
        source
    }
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
        for kind in KINDS {
            if view == kind || view == Mode::Both {
                jobs.set(kind, Some(only.clone()));
            }
        }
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
    /// What to receive; can be changed without closing the dongle.
    plan: Arc<Mutex<Mode>>,
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

/// Receives until `keep_going` says otherwise.
pub fn run(hub: &Arc<Hub>, dongles: Arc<dyn Dongles>, timing: Timing, keep_going: impl Fn() -> bool) {
    // Everything shares one clock, so what was heard before a switch keeps its age.
    let clock = Instant::now();
    let mut seen: Vec<(Dongle, Instant)> = Vec::new();
    // Two dongles, for aircraft and for ships, or one on its own for whatever is viewed.
    let mut running: [Option<Running>; 3] = [None, None, None];

    while keep_going() {
        let now = Jobs {
            aircraft: doing(&running, Mode::Aircraft),
            ships: doing(&running, Mode::Ships),
        };
        let connected = dongles.connected();
        let sharing = running[0].is_some() && running[1].is_some();
        // On its own, a replacement dongle takes over from a missing one straight away.
        let patient = sharing || connected.is_empty();
        seen.retain(|(d, at)| patient && at.elapsed() < timing.grace && !connected.iter().any(|c| c.key == d.key));
        seen.splice(0..0, connected.into_iter().map(|d| (d, Instant::now())));

        let present: Vec<String> = seen.iter().map(|(d, _)| d.key.clone()).collect();
        let mut saved = hub.jobs.lock().unwrap();
        let wanted = assign(&present, &now, &saved, hub.chosen_mode());
        // Remember who does what, as USB order can change between runs.
        if present.len() > 1 && *saved != wanted {
            *saved = wanted.clone();
            if let Err(e) = hub.settings.save_jobs(&wanted) {
                note(format_args!("{e:#}"));
            }
        }
        drop(saved);

        // Release every dongle that is changing before opening any, as they may be swapping.
        let on_its_own = match (&wanted.aircraft, &wanted.ships) {
            (Some(a), Some(b)) if a == b => Some((Mode::Both, a.clone())),
            (Some(a), None) => Some((Mode::Aircraft, a.clone())),
            (None, Some(b)) => Some((Mode::Ships, b.clone())),
            _ => None,
        };
        let tasks = match on_its_own {
            Some(task) => [None, None, Some(task)],
            None => [
                wanted.aircraft.clone().map(|key| (Mode::Aircraft, key)),
                wanted.ships.clone().map(|key| (Mode::Ships, key)),
                None,
            ],
        };
        for (task, slot) in tasks.iter().zip(&mut running) {
            let key = task.as_ref().map(|(_, key)| key);
            if slot.as_ref().is_some_and(|r| Some(&r.key) != key || r.thread.is_finished()) {
                stop(slot);
            }
        }
        if tasks[2].as_ref().is_none_or(|(mode, _)| *mode != Mode::Both) {
            *hub.turn.lock().unwrap() = None;
        }
        for (task, slot) in tasks.into_iter().zip(&mut running) {
            let Some((mode, key)) = task else { continue };
            if let Some(r) = slot {
                let mut plan = r.plan.lock().unwrap();
                if *plan != mode {
                    note(format_args!("Switching {key} to {}", mode.name()));
                    *plan = mode;
                }
            } else {
                note(format_args!("Listening for {} with {key}", mode.name()));
                *slot = Some(start(hub.clone(), dongles.clone(), mode, key, clock, timing.turns));
            }
        }
        let label = |key: &String| seen.iter().find(|(d, _)| d.key == *key).map(|(d, _)| d.label.clone());
        *hub.receiving.lock().unwrap() = Jobs {
            aircraft: wanted.aircraft.as_ref().and_then(label),
            ships: wanted.ships.as_ref().and_then(label),
        };
        // Keep time for whatever is not being received, so what was heard ages and expires as usual.
        // Otherwise an emergency would go on for as long as the other kind is viewed.
        let now = clock.elapsed().as_secs_f64();
        let problem = present.is_empty().then(|| "no dongle connected".to_string());
        if wanted.aircraft.is_none() {
            let mut planes = hub.aircraft.lock().unwrap();
            planes.expire(now);
            planes.problem = problem.clone().or(planes.problem.take());
        }
        if wanted.ships.is_none() {
            let mut boats = hub.ships.lock().unwrap();
            boats.expire(now);
            boats.problem = problem.or(boats.problem.take());
        }
        hub.history.lock().unwrap().check(&hub.aircraft, &hub.ships);
        thread::sleep(TICK);
    }
    running.iter_mut().for_each(stop);
    hub.history.lock().unwrap().save(0);
}

/// The dongle receiving this kind.
fn doing(running: &[Option<Running>], kind: Mode) -> Option<String> {
    let does = |r: &&Running| [kind, Mode::Both].contains(&r.plan.lock().unwrap());
    running.iter().flatten().find(does).map(|r| r.key.clone())
}

/// Waits until the dongle has been released.
fn stop(slot: &mut Option<Running>) {
    if let Some(r) = slot.take() {
        r.stop.store(true, Ordering::Relaxed);
        let _ = r.thread.join();
    }
}

fn start(
    hub: Arc<Hub>,
    dongles: Arc<dyn Dongles>,
    kind: Mode,
    key: String,
    clock: Instant,
    turns: Option<[Duration; 2]>,
) -> Running {
    let stop = Arc::new(AtomicBool::new(false));
    let plan = Arc::new(Mutex::new(kind));
    let session = Session { name: key.clone(), stop: stop.clone(), plan: plan.clone(), clock, problem: None };
    let thread = thread::spawn(move || listen(&hub, &*dongles, session, turns));
    Running { key, plan, stop, thread }
}

/// Receives what the plan says until told to stop, taking turns if that is both.
fn listen(hub: &Hub, dongles: &dyn Dongles, mut session: Session, fixed: Option<[Duration; 2]>) {
    // Asked for throughout a turn, so that a change takes effect at once.
    let turn_of = |kind: usize| {
        fixed.map_or_else(|| {
            let t = *hub.turns.lock().unwrap();
            Duration::from_secs([t.aircraft, t.ships][kind])
        }, |t| t[kind])
    };
    let mut tunings = [aircraft::tuning(Gain::Max, 0), ships::tuning(Gain::Max, 0)];
    for (tuning, control) in tunings.iter_mut().zip(&hub.gains) {
        tuning.control = Some(control.clone());
    }
    let mut planes = aircraft::receiver(hub.aircraft_signal.clone());
    let mut boats = ships::receiver(hub.ships_signal.clone());
    let mut ships_next = session.planned() == Mode::Ships;
    let mut tuned = ships_next;
    let mut source = dongles.open(&session.name, &tunings[tuned as usize]);
    loop {
        let mode = session.planned();
        let both = mode == Mode::Both;
        if !both {
            ships_next = mode == Mode::Ships;
        }
        if tuned != ships_next {
            tuned = ships_next;
            source = dongles.retune(source, &session.name, &tunings[tuned as usize]);
        }
        *hub.turn.lock().unwrap() = both.then_some(KINDS[ships_next as usize]);
        let length = || both.then(|| turn_of(ships_next as usize));
        hub.aircraft.lock().unwrap().away_s = if both { turn_of(1).as_secs_f64() } else { 0.0 };
        // While taking turns, the kind not being received still ages and expires.
        source = if ships_next {
            let finished = session.receive(source, boats, length, |mut u| {
                let mut tracker = hub.ships.lock().unwrap();
                u.frames.retain(|f| tracker.accept(f));
                tracker.expire(u.now);
                tracker.problem = u.problem.clone();
                hub.emergencies.lock().unwrap().check_ships(&tracker);
                drop(tracker);
                hub.feeds.ships(&u.frames);
                if both {
                    let mut other = hub.aircraft.lock().unwrap();
                    other.expire(u.now);
                    other.problem = u.problem;
                }
            });
            // Anything unexpected ends the thread, and `run` starts a new one.
            let Some((idle, demod)) = finished else { return };
            boats = demod;
            idle
        } else {
            let finished = session.receive(source, planes, length, |u| {
                hub.feeds.aircraft(&u.frames);
                let mut tracker = hub.aircraft.lock().unwrap();
                u.frames.iter().for_each(|f| drop(tracker.update(f)));
                tracker.expire(u.now);
                tracker.problem = u.problem.clone();
                hub.emergencies.lock().unwrap().check(&tracker);
                drop(tracker);
                if both {
                    let mut other = hub.ships.lock().unwrap();
                    other.expire(u.now);
                    other.problem = u.problem;
                }
            });
            // Anything unexpected ends the thread, and `run` starts a new one.
            let Some((idle, demod)) = finished else { return };
            planes = demod;
            idle
        };
        let changed = session.planned() != mode;
        // Without a new plan, only taking turns carries on; otherwise the source has ended.
        if session.stop.load(Ordering::Relaxed) || !(both || changed) {
            return;
        }
        // This also makes a change to both start with the kind that was not being received.
        ships_next = !ships_next;
    }
}

struct Session {
    name: String,
    stop: Arc<AtomicBool>,
    plan: Arc<Mutex<Mode>>,
    clock: Instant,
    problem: Option<String>,
}

impl Session {
    fn planned(&self) -> Mode {
        *self.plan.lock().unwrap()
    }

    /// Receives for the given time, or until told to stop or do something else. Returns once the source is idle.
    fn receive<D: Demodulate>(
        &mut self,
        source: Source,
        mut demod: D,
        length: impl Fn() -> Option<Duration>,
        mut apply: impl FnMut(Update<D>),
    ) -> Option<(Source, D)> {
        let now = self.clock.elapsed().as_secs_f64();
        let mode = self.planned();
        demod.skip((now - demod.now()).max(0.0));
        let over = |at: f64| length().is_some_and(|l| at >= now + l.as_secs_f64());
        let (updates, worker) = receiver::start(source, demod, Recorder::none(), f64::INFINITY);
        // Updates keep coming even without a dongle, so `stop` is noticed within a few seconds.
        for update in &updates {
            let mut done = false;
            match update {
                Ok(u) => {
                    done = over(u.now);
                    if u.problem != self.problem {
                        self.problem = u.problem.clone();
                        note(format_args!("{}: {}", self.name, self.problem.as_deref().unwrap_or("connected")));
                    }
                    apply(u);
                }
                Err(e) => note(format_args!("{}: {e:#}", self.name)),
            }
            if done || self.stop.load(Ordering::Relaxed) || self.planned() != mode {
                break;
            }
        }
        // Release the dongle before anything else opens it.
        drop(updates);
        worker.join().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use std::path::PathBuf;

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
        // One dongle follows the view.
        check("A", none(), none(), Mode::Ships, jobs("", "A"));
        check("B", none(), jobs("A", "B"), Mode::Aircraft, jobs("B", ""));
        check("B", none(), jobs("A", "B"), Mode::Both, jobs("B", "B"));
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

        fn retune(&self, _: Source, key: &str, tuning: &Tuning) -> Source {
            self.open(key, tuning)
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
                let timing = Timing { grace: Duration::from_secs(2), turns: Some([Duration::from_millis(600); 2]) };
                run(&hub, dongles, timing, || going.load(Ordering::Relaxed))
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
        assert_eq!(*hub.turn.lock().unwrap(), None);

        // One dongle takes turns when asked for both, and both kinds keep time.
        hub.choose(Mode::Both).unwrap();
        *dongles.plugged.lock().unwrap() = vec!["A"];
        wait_for("taking turns", "A", "A");
        let before = dongles.in_use.lock().unwrap().len();
        thread::sleep(Duration::from_millis(3500));
        let bands: Vec<u32> = dongles.in_use.lock().unwrap()[before..].iter().map(|(_, f)| *f).collect();
        assert!(bands.len() >= 3 && bands.windows(2).all(|w| w[0] != w[1]), "{bands:?}");
        assert!(hub.turn.lock().unwrap().is_some());
        let (planes, boats) = (hub.aircraft.lock().unwrap().now(), hub.ships.lock().unwrap().now);
        assert!((planes - boats).abs() < 0.2, "{planes} {boats}");
        hub.choose(Mode::Ships).unwrap();
        wait_for("ships only", "", "A");
        thread::sleep(Duration::from_millis(800));
        assert_eq!(*hub.turn.lock().unwrap(), None);
        let last = dongles.in_use.lock().unwrap().last().cloned();
        assert_eq!(last, Some(("A".into(), ships::FREQUENCY_HZ)));
        let (planes, boats) = (hub.aircraft.lock().unwrap().now(), hub.ships.lock().unwrap().now);
        assert!((planes - boats).abs() < 1.5, "aircraft keep time while only ships are received: {planes} {boats}");

        going.store(false, Ordering::Relaxed);
        worker.join().unwrap();
        let used = dongles.in_use.lock().unwrap();
        assert_eq!(used[0], ("A".into(), aircraft::FREQUENCY_HZ));
        assert!(used.contains(&("A".into(), ships::FREQUENCY_HZ)));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
