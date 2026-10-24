//! Adapter interfaces and the message bus into the core.
//!
//! `ControllerDevice` (today: GoXLR) and `AudioBackend` (today: Wave Link) are the extension
//! points: a new controller or mixer implements one trait and is started in `app.rs`; engine,
//! actions, config and API stay untouched.

use crate::engine::{AudioCmd, AudioEvent, ControllerCmd, ControllerEvent, LogLevel};
use crate::model::{Action, Config, Source};
use anyhow::Result;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender},
        Arc,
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
}

#[derive(Clone)]
pub struct Bus {
    tx: Sender<Msg>,
    stop: Arc<AtomicBool>,
}

impl Bus {
    pub fn new(tx: Sender<Msg>) -> Self {
        Bus { tx, stop: Arc::new(AtomicBool::new(false)) }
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
        if let Err(e) = dev.session(&bus, &cmds) {
            bus.log(LogLevel::Warn, format!("{}: {e:#}", dev.name()));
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
        if let Err(e) = be.session(&bus, &cmds) {
            bus.log(LogLevel::Warn, format!("{}: {e:#}", be.name()));
        }
        bus.audio(AudioEvent::State(crate::engine::ConnState::Disconnected));
        attempt = if started.elapsed() > Duration::from_secs(30) { 0 } else { attempt + 1 };
        std::thread::sleep(backoff(attempt));
    }
}
