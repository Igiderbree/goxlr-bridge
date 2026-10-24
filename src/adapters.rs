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
    /// Hardware probe of one fader's LED colour slots (API `POST /api/led/probe`).
    LedProbe { fader: usize },
    /// The level simulation runner changed its status: publish a new snapshot.
    Republish,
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

pub fn supervise_controller(mut dev: Box<dyn ControllerDevice>, bus: Bus, cmds: Receiver<ControllerCmd>) {
    let mut attempt = 0;
    while !bus.stopped() {
        let started = std::time::Instant::now();
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| dev.session(&bus, &cmds))) {
            Ok(Err(e)) => bus.log(LogLevel::Warn, format!("{}: {e:#}", dev.name())),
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
    while !bus.stopped() {
        let started = std::time::Instant::now();
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| be.session(&bus, &cmds))) {
            Ok(Err(e)) => bus.log(LogLevel::Warn, format!("{}: {e:#}", be.name())),
            Ok(Ok(())) => {}
            Err(_) => bus.log(LogLevel::Error, format!("{}: interner Fehler (Panic), Verbindung wird neu aufgebaut", be.name())),
        }
        bus.audio(AudioEvent::State(crate::engine::ConnState::Disconnected));
        attempt = if started.elapsed() > Duration::from_secs(30) { 0 } else { attempt + 1 };
        std::thread::sleep(backoff(attempt));
    }
}