//! Runs a dongle (or recording) and its decoder on a thread of their own.

use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::Result;

use crate::radio::{Recorder, Source};

/// Turns samples into decoded frames, keeping time by counting samples.
pub trait Demodulate: Send + 'static {
    type Frame: Send;
    type Stats: Copy + Send;

    fn process(&mut self, iq: &[u8]) -> Vec<Self::Frame>;
    /// Moves the clock on over a gap in reception.
    fn skip(&mut self, seconds: f64);
    /// Seconds since the clock started.
    fn now(&self) -> f64;
    fn stats(&self) -> Self::Stats;
}

/// One block's worth of results.
pub struct Update<D: Demodulate> {
    pub frames: Vec<D::Frame>,
    pub stats: D::Stats,
    pub now: f64,
    pub dropped: u64,
    /// Set while the dongle is disconnected.
    pub problem: Option<String>,
}

pub type Updates<D> = mpsc::Receiver<Result<Update<D>>>;

/// Decodes until `duration` on the decoder's clock, or until the returned channel is dropped.
/// The thread hands back the source and decoder, to be used again.
pub fn start<D: Demodulate>(
    mut source: Source,
    mut demod: D,
    mut recorder: Recorder,
    duration: f64,
) -> (Updates<D>, JoinHandle<(Source, D)>) {
    let (tx, rx) = mpsc::sync_channel::<Result<Update<D>>>(64);
    let worker = thread::spawn(move || {
        loop {
            let chunk = source.next_chunk();
            if let Err(e) = &chunk
                && source.is_dongle()
            {
                if !reconnect(&mut source, &mut demod, &tx, format!("{e:#}")) {
                    break;
                }
                continue;
            }
            let step = (|| {
                let Some(iq) = chunk? else { return Ok(None) };
                recorder.write(&iq)?;
                let gap = source.take_gap();
                if gap > 0.0 {
                    demod.skip(gap);
                }
                let frames = demod.process(&iq);
                Ok(Some(Update {
                    frames,
                    stats: demod.stats(),
                    now: demod.now(),
                    dropped: source.dropped(),
                    problem: None,
                }))
            })();
            let done = !matches!(&step, Ok(Some(u)) if u.now < duration);
            let Some(update) = step.transpose() else { break };
            // A closed channel means nobody is listening any more.
            if tx.send(update).is_err() || done {
                break;
            }
        }
        (source, demod)
    });
    (rx, worker)
}

/// Retries until the dongle is back. False if nobody is listening any more.
fn reconnect<D: Demodulate>(
    source: &mut Source,
    demod: &mut D,
    tx: &mpsc::SyncSender<Result<Update<D>>>,
    mut problem: String,
) -> bool {
    let mut last = Instant::now();
    loop {
        // Keep the clock running so everything ages and expires as usual.
        demod.skip(last.elapsed().as_secs_f64());
        last = Instant::now();
        let update = Update {
            frames: Vec::new(),
            stats: demod.stats(),
            now: demod.now(),
            dropped: 0,
            problem: Some(problem),
        };
        if tx.send(Ok(update)).is_err() {
            return false;
        }
        thread::sleep(Duration::from_secs(1));
        match source.reconnect() {
            Ok(()) => {
                demod.skip(last.elapsed().as_secs_f64());
                return true;
            }
            Err(e) => problem = format!("{e:#}").lines().next().unwrap_or_default().to_string(),
        }
    }
}
