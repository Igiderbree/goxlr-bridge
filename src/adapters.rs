//! Adapter interfaces and the message bus into the core.
//!
//! `ControllerDevice` (today: GoXLR) and `AudioBackend` (today: Wave Link) are the extension
//! points: a new controller or mixer implements one trait and is started in `app.rs`; engine,
//! actions, config and API stay untouched.

use crate::util::{LockExt};

use crate::engine::{AudioCmd, AudioEvent, ControllerCmd, ControllerEvent, LogLevel};
use crate::model::{Action, Config, Source};
use anyhow::Result;
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{Receiver, Sender},
        Arc, Mutex,
    },
    time::Duration,
};

pub enum Msg {
    Controller(ControllerEvent),
    Audio(AudioEvent),
    Action { action: Action, source: Source, reply: Option<Sender<Result<(), String>>> },
    /// Validated and already persisted by the sender.
    SetConfig(Box<Config>),
    StreamdeckClients(usize),
    Log(LogLevel, String),
    /// "Am Gerät testen" (API): show a LED setting on one slot for a while.
    LedTest { slot: usize, led: crate::model::FaderLed, sweep: bool },
    LedTestStop,
    /// Level simulation: `active` puts the faders on Game/Chat/Music/Sample with empty routing,
    /// `hold` additionally stops Wave Link sync (feasibility test), `style` forces the fader LED style.
    LevelSim { active: bool, hold: bool, style: Option<crate::model::FaderStyle> },
    /// Feasibility test: move a fader without Wave Link noticing.
    TestFader { slot: usize, value: u8 },
    /// "Am Gerät testen" of the colours: nothing is saved.
    LightTest { lighting: Box<crate::model::Lighting>, state: crate::engine::LightState, seconds: u64 },
    LightTestStop,
    /// Latency measurement: the motor moves `slot` and its readings count as a hand on the fader.
    LatencyBegin { slot: usize, reply: Sender<Result<u8, String>> },
    LatencyMotor { slot: usize, value: u8 },
    /// Ends the measurement and puts the level and the fader back.
    LatencyEnd,
    /// Hardware probe of one fader's LED colour slots (API `POST /api/led/probe`).
    LedProbe { fader: usize },
    /// The level simulation runner changed its status: publish a new snapshot.
    Republish,
    /// After the GoXLR was dark (standby, lock): write the whole display again.
    Redisplay,
    /// After standby: drop the Wave Link connection and connect again.
    WavelinkReconnect,
    /// Clean exit: the core undoes what the monitoring mode owns, then acknowledges.
    Shutdown(Sender<()>),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Thread {
    Core = 0,
    Goxlr = 1,
    WaveLink = 2,
}

impl Thread {
    pub const ALL: [Thread; 3] = [Thread::Core, Thread::Goxlr, Thread::WaveLink];

    pub fn name(self) -> &'static str {
        match self {
            Thread::Core => "Kern",
            Thread::Goxlr => "GoXLR-Adapter",
            Thread::WaveLink => "Wave-Link-Adapter",
        }
    }
}

/// Liveness of the worker threads: each beats regularly and says where it is; the watchdog
/// reports threads that stopped beating while marked active (e.g. stuck in a driver call).
pub struct Beats {
    start: std::time::Instant,
    last: [AtomicU64; 3],
    active: [AtomicBool; 3],
    stage: [Mutex<&'static str>; 3],
}

impl Beats {
    pub fn new() -> Arc<Self> {
        Arc::new(Beats {
            start: std::time::Instant::now(),
            last: Default::default(),
            active: Default::default(),
            stage: [Mutex::new("-"), Mutex::new("-"), Mutex::new("-")],
        })
    }

    fn now_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    pub fn beat(&self, t: Thread, stage: &'static str) {
        self.last[t as usize].store(self.now_ms(), Ordering::Relaxed);
        *self.stage[t as usize].lock_ok() = stage;
    }

    /// Activating also counts as a beat so that a thread is not blamed for time spent inactive.
    pub fn set_active(&self, t: Thread, active: bool) {
        if active {
            self.last[t as usize].store(self.now_ms(), Ordering::Relaxed);
        }
        self.active[t as usize].store(active, Ordering::Relaxed);
    }

    /// (age in ms, stage, active)
    /// After the whole process stood still (standby, hibernation): every thread gets a fresh
    /// beat, so the time asleep is not taken for a hang. The stage stays for the log.
    pub fn excuse_all(&self) {
        let now = self.now_ms();
        for l in &self.last {
            l.store(now, Ordering::Relaxed);
        }
    }

    pub fn status(&self, t: Thread) -> (u64, &'static str, bool) {
        let age = self.now_ms().saturating_sub(self.last[t as usize].load(Ordering::Relaxed));
        (age, *self.stage[t as usize].lock_ok(), self.active[t as usize].load(Ordering::Relaxed))
    }
}

#[derive(Clone)]
pub struct Bus {
    tx: Sender<Msg>,
    stop: Arc<AtomicBool>,
    pub beats: Arc<Beats>,
}

impl Bus {
    pub fn new(tx: Sender<Msg>) -> Self {
        Bus { tx, stop: Arc::new(AtomicBool::new(false)), beats: Beats::new() }
    }

    pub fn send(&self, m: Msg) {
        let _ = self.tx.send(m);
    }

    pub fn controller(&self, e: ControllerEvent) {
        self.send(Msg::Controller(e));
    }

    pub fn audio(&self, e: AudioEvent) {
        self.send(Msg::Audio(e));
    }

    pub fn log(&self, level: LogLevel, text: impl Into<String>) {
        self.send(Msg::Log(level, text.into()));
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// A physical controller: reports hardware events, accepts commands.
pub trait ControllerDevice: Send {
    fn name(&self) -> &'static str;
    /// One connected session. Returns (with an error) when the device is lost; the supervisor
    /// reconnects with backoff.
    fn session(&mut self, bus: &Bus, cmds: &Receiver<ControllerCmd>) -> Result<()>;
}

/// An audio mixer whose levels/mutes the controller drives.
pub trait AudioBackend: Send {
    fn name(&self) -> &'static str;
    fn session(&mut self, bus: &Bus, cmds: &Receiver<AudioCmd>) -> Result<()>;
}

fn backoff(attempt: u32) -> Duration {
    Duration::from_millis([500, 1000, 2000, 3000, 5000][attempt.min(4) as usize])
}

/// Keeps a device that is simply absent (GoXLR without power, Wave Link closed) from filling
/// the log: the same error is logged once, then only as a reminder every 10 minutes. A session
/// that ran for a while, or a different error, starts over.
#[derive(Default)]
pub struct Repeats {
    last: Option<(String, std::time::Instant, u32)>,
}

pub const REPEAT_REMIND: Duration = Duration::from_secs(600);

impl Repeats {
    pub fn report(&mut self, msg: String, session_ran: Duration, now: std::time::Instant) -> Option<String> {
        if session_ran > Duration::from_secs(30) {
            self.last = None;
        }
        match &mut self.last {
            Some((m, since, n)) if *m == msg => {
                *n += 1;
                if now.duration_since(*since) >= REPEAT_REMIND {
                    let text = format!("{msg} (weiterhin, {} Versuche seit {} min)", n, now.duration_since(*since).as_secs() / 60);
                    *since = now;
                    *n = 0;
                    Some(text)
                } else {
                    None
                }
            }
            _ => {
                self.last = Some((msg.clone(), now, 0));
                Some(msg)
            }
        }
    }
}

#[cfg(test)]
mod repeat_tests {
    use super::*;

    #[test]
    fn excusing_gives_every_thread_a_fresh_beat_and_keeps_its_stage() {
        let b = Beats::new();
        b.set_active(Thread::Core, true);
        b.beat(Thread::Core, "Warten");
        std::thread::sleep(Duration::from_millis(30));
        assert!(b.status(Thread::Core).0 >= 30);
        b.excuse_all();
        let (age, stage, active) = b.status(Thread::Core);
        assert!(age < 30 && stage == "Warten" && active);
    }

    #[test]
    fn an_absent_device_is_logged_once_then_every_ten_minutes() {
        let t0 = std::time::Instant::now();
        let mut r = Repeats::default();
        let s = Duration::from_millis(10);
        assert_eq!(r.report("GoXLR: no GoXLR found".into(), s, t0).as_deref(), Some("GoXLR: no GoXLR found"));
        for k in 1..100u64 {
            assert!(r.report("GoXLR: no GoXLR found".into(), s, t0 + Duration::from_secs(5 * k)).is_none());
        }
        let again = r.report("GoXLR: no GoXLR found".into(), s, t0 + REPEAT_REMIND).unwrap();
        assert!(again.contains("weiterhin"), "{again}");
        // a different error is news
        assert!(r.report("GoXLR: something else".into(), s, t0 + REPEAT_REMIND + s).is_some());
        // after a session that ran for a while the same error is news again
        assert!(r.report("GoXLR: something else".into(), Duration::from_secs(60), t0 + REPEAT_REMIND + s * 2).is_some());
    }
}

pub fn supervise_controller(mut dev: Box<dyn ControllerDevice>, bus: Bus, cmds: Receiver<ControllerCmd>) {
    let mut attempt = 0;
    let mut quiet = Repeats::default();
    while !bus.stopped() {
        let started = std::time::Instant::now();
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| dev.session(&bus, &cmds))) {
            Ok(Err(e)) => {
                if let Some(m) = quiet.report(format!("{}: {e:#}", dev.name()), started.elapsed(), std::time::Instant::now()) {
                    bus.log(LogLevel::Warn, m);
                }
            }
            Ok(Ok(())) => {}
            Err(_) => bus.log(LogLevel::Error, format!("{}: interner Fehler (Panic), Verbindung wird neu aufgebaut", dev.name())),
        }
        bus.controller(ControllerEvent::State(crate::engine::ConnState::Disconnected));
        attempt = if started.elapsed() > Duration::from_secs(30) { 0 } else { attempt + 1 };
        std::thread::sleep(backoff(attempt));
    }
}

pub fn supervise_audio(mut be: Box<dyn AudioBackend>, bus: Bus, cmds: Receiver<AudioCmd>) {
    let mut attempt = 0;
    let mut quiet = Repeats::default();
    while !bus.stopped() {
        let started = std::time::Instant::now();
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| be.session(&bus, &cmds))) {
            Ok(Err(e)) => {
                // a reconnect the bridge asked for itself (after standby) is no warning
                let wanted = format!("{e:#}").contains("Neuverbindung nach dem Standby");
                if let Some(m) = quiet.report(format!("{}: {e:#}", be.name()), started.elapsed(), std::time::Instant::now()) {
                    bus.log(if wanted { LogLevel::Info } else { LogLevel::Warn }, m);
                }
            }
            Ok(Ok(())) => {}
            Err(_) => bus.log(LogLevel::Error, format!("{}: interner Fehler (Panic), Verbindung wird neu aufgebaut", be.name())),
        }
        bus.audio(AudioEvent::State(crate::engine::ConnState::Disconnected));
        attempt = if started.elapsed() > Duration::from_secs(30) { 0 } else { attempt + 1 };
        std::thread::sleep(backoff(attempt));
    }
}