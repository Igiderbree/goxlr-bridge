//! Measures the path from a fader movement to Wave Link, stage by stage (ARCHITEKTUR.md).
//!
//! Off by default and then only one atomic load per stage. A sample follows the newest value of a
//! fader: older values that were overwritten on the way are not samples, they never went out.

use crate::util::LockExt;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex, OnceLock,
    },
    time::{Duration, Instant},
};

const MAX_SAMPLES: usize = 5000;

static ON: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Default)]
struct Stamp {
    notified: Option<Instant>,
    read_start: Option<Instant>,
    read_done: Option<Instant>,
    core_in: Option<Instant>,
    queued: Option<Instant>,
    write: Option<Instant>,
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Sample {
    /// Driver notification until the values are read.
    detect: Option<f32>,
    /// The GetButtonStates request that brought the value.
    read: Option<f32>,
    /// Bus into the core.
    core: Option<f32>,
    /// Engine: waiting for the send interval.
    hold: Option<f32>,
    /// Queue and wait in the Wave Link thread until the write.
    wl_queue: Option<f32>,
    /// Write until Wave Link answered.
    wl_reply: Option<f32>,
    /// Driver notification (or, without one, read start) until the write.
    to_wire: Option<f32>,
    /// The same until Wave Link answered.
    to_reply: Option<f32>,
}

#[derive(Default)]
struct Trace {
    slots: [Option<Stamp>; 4],
    targets: HashMap<String, Stamp>,
    samples: VecDeque<Sample>,
    reads: VecDeque<f32>,
    started: Option<Instant>,
}

fn ms(a: Option<Instant>, b: Option<Instant>) -> Option<f32> {
    Some(b?.checked_duration_since(a?)?.as_secs_f32() * 1000.0)
}

impl Trace {
    fn finish(&mut self, s: Stamp, reply: Instant) {
        let reply = Some(reply);
        let origin = s.notified.or(s.read_start);
        let sample = Sample {
            detect: ms(s.notified, s.read_done),
            read: ms(s.read_start, s.read_done),
            core: ms(s.read_done, s.core_in),
            hold: ms(s.core_in, s.queued),
            wl_queue: ms(s.queued, s.write),
            wl_reply: ms(s.write, reply),
            to_wire: ms(origin, s.write),
            to_reply: ms(origin, reply),
        };
        self.samples.push_back(sample);
        while self.samples.len() > MAX_SAMPLES {
            self.samples.pop_front();
        }
    }

    fn report(&self) -> Value {
        let stage = |f: fn(&Sample) -> Option<f32>| stats(&self.samples.iter().filter_map(f).collect::<Vec<_>>());
        json!({
            "running": ON.load(Ordering::Relaxed),
            "seconds": self.started.map(|t| t.elapsed().as_secs_f32()),
            "samples": self.samples.len(),
            "stages": {
                "detect": stage(|s| s.detect),
                "read": stage(|s| s.read),
                "core": stage(|s| s.core),
                "hold": stage(|s| s.hold),
                "wl_queue": stage(|s| s.wl_queue),
                "wl_reply": stage(|s| s.wl_reply),
                "to_wire": stage(|s| s.to_wire),
                "to_reply": stage(|s| s.to_reply),
            },
            "all_reads": stats(&self.reads.iter().copied().collect::<Vec<_>>()),
        })
    }
}

/// Count, mean, median, 95th percentile and maximum in ms.
fn stats(v: &[f32]) -> Value {
    if v.is_empty() {
        return json!({ "n": 0 });
    }
    let mut s = v.to_vec();
    s.sort_by(f32::total_cmp);
    let at = |p: f32| s[((s.len() - 1) as f32 * p).round() as usize];
    let round = |x: f32| (x * 10.0).round() / 10.0;
    json!({ "n": s.len(), "mean": round(s.iter().sum::<f32>() / s.len() as f32), "p50": round(at(0.5)), "p95": round(at(0.95)), "max": round(s[s.len() - 1]) })
}

fn trace() -> &'static Mutex<Trace> {
    static T: OnceLock<Mutex<Trace>> = OnceLock::new();
    T.get_or_init(Default::default)
}

fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

pub fn start() {
    *trace().lock_ok() = Trace { started: Some(Instant::now()), ..Default::default() };
    ON.store(true, Ordering::Relaxed);
}

pub fn stop() {
    ON.store(false, Ordering::Relaxed);
}

pub fn report() -> Value {
    trace().lock_ok().report()
}

/// Every GetButtonStates request, also those that found no change.
pub fn read_time(d: Duration) {
    if on() {
        let mut t = trace().lock_ok();
        t.reads.push_back(d.as_secs_f32() * 1000.0);
        while t.reads.len() > MAX_SAMPLES {
            t.reads.pop_front();
        }
    }
}

/// The GoXLR thread read a new position of `slot`.
pub fn fader_read(slot: usize, notified: Option<Instant>, read_start: Instant, read_done: Instant) {
    if on() && slot < 4 {
        trace().lock_ok().slots[slot] = Some(Stamp { notified, read_start: Some(read_start), read_done: Some(read_done), ..Default::default() });
    }
}

pub fn core_in(slot: usize, now: Instant) {
    if on() && slot < 4 {
        if let Some(s) = trace().lock_ok().slots[slot].as_mut() {
            s.core_in = Some(now);
        }
    }
}

/// The core handed the newest level of `slot` to the Wave Link thread.
pub fn queued(slot: usize, target: String, now: Instant) {
    if on() && slot < 4 {
        let mut t = trace().lock_ok();
        if let Some(mut s) = t.slots[slot].take() {
            s.queued = Some(now);
            t.targets.insert(target, s);
        }
    }
}

/// The Wave Link thread wrote the level of `target`.
pub fn wl_write(target: &str) {
    if on() {
        if let Some(s) = trace().lock_ok().targets.get_mut(target) {
            s.write.get_or_insert(Instant::now());
        }
    }
}

/// Wave Link answered the write of `target`.
pub fn wl_reply(target: &str) {
    if on() {
        let now = Instant::now();
        let mut t = trace().lock_ok();
        if let Some(s) = t.targets.remove(target) {
            if s.write.is_some() {
                t.finish(s, now);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_of_a_known_list() {
        let v: Vec<f32> = (1..=100).map(|x| x as f32).collect();
        let s = stats(&v);
        assert_eq!(s["n"], 100);
        assert_eq!(s["p50"].as_f64(), Some(51.0));
        assert_eq!(s["p95"].as_f64(), Some(95.0));
        assert_eq!(s["max"].as_f64(), Some(100.0));
        assert_eq!(stats(&[])["n"], 0);
    }

    #[test]
    fn a_sample_splits_the_path_into_its_stages() {
        let t0 = Instant::now();
        let at = |m: u64| Some(t0 + Duration::from_millis(m));
        let mut t = Trace::default();
        let s = Stamp { notified: at(0), read_start: at(10), read_done: at(13), core_in: at(14), queued: at(34), write: at(50) };
        t.finish(s, t0 + Duration::from_millis(53));
        let got = t.samples[0];
        let near = |v: Option<f32>, want: f32| assert!((v.unwrap() - want).abs() < 0.01, "{v:?} != {want}");
        near(got.detect, 13.0);
        near(got.read, 3.0);
        near(got.core, 1.0);
        near(got.hold, 20.0);
        near(got.wl_queue, 16.0);
        near(got.wl_reply, 3.0);
        near(got.to_wire, 50.0);
        near(got.to_reply, 53.0);
    }

    #[test]
    fn without_a_notification_the_path_starts_at_the_read() {
        let t0 = Instant::now();
        let at = |m: u64| Some(t0 + Duration::from_millis(m));
        let mut t = Trace::default();
        t.finish(Stamp { read_start: at(10), read_done: at(13), core_in: at(14), queued: at(14), write: at(20), ..Default::default() }, t0 + Duration::from_millis(22));
        assert_eq!(t.samples[0].detect, None);
        assert!((t.samples[0].to_wire.unwrap() - 10.0).abs() < 0.01);
    }
}
