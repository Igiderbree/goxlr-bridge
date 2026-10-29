//! GoXLR dark while the PC sleeps or shuts down (optionally while locked or the display is off).
//!
//! The tray window receives the Windows events (WM_POWERBROADCAST, WM_QUERYENDSESSION /
//! WM_ENDSESSION, WM_WTSSESSION_CHANGE, display state) and hands them to `handle`. Darkening
//! goes first and directly to the GoXLR thread through `PowerGate` (it owns the driver handle);
//! nothing else is waited for, and that wait is bounded and logged. The replacement signal stops
//! through the same flag. `POST /api/power/simulate` feeds the same path for tests.

use crate::adapters::Msg;
use crate::app::Shared;
use crate::engine::LogLevel;
use crate::util::{LockExt, RwLockExt};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Condvar, Mutex,
};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerEvent {
    Suspend,
    Resume,
    /// Shutdown, restart or sign-out is about to happen.
    EndSession,
    Lock,
    Unlock,
    DisplayOff,
    DisplayOn,
}

impl PowerEvent {
    pub fn parse(s: &str) -> Option<PowerEvent> {
        Some(match s {
            "suspend" => PowerEvent::Suspend,
            "resume" => PowerEvent::Resume,
            "end_session" => PowerEvent::EndSession,
            "lock" => PowerEvent::Lock,
            "unlock" => PowerEvent::Unlock,
            "display_off" => PowerEvent::DisplayOff,
            "display_on" => PowerEvent::DisplayOn,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            PowerEvent::Suspend => "Standby/Ruhezustand",
            PowerEvent::Resume => "Aufwachen",
            PowerEvent::EndSession => "Herunterfahren/Neustart/Abmelden",
            PowerEvent::Lock => "Bildschirmsperre",
            PowerEvent::Unlock => "Entsperren",
            PowerEvent::DisplayOff => "Bildschirm aus",
            PowerEvent::DisplayOn => "Bildschirm an",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PowerOpts {
    pub dark_on_sleep: bool,
    pub dark_on_lock: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerAction {
    Dark,
    Wake,
    /// Back from standby: the device may have been reset, Wave Link reconnected.
    Resumed,
}

/// Which reasons for darkness are active. Pure, so every sequence is tested.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PowerState {
    suspended: bool,
    ending: bool,
    locked: bool,
    display_off: bool,
}

impl PowerState {
    fn dark(&self, o: PowerOpts) -> bool {
        (o.dark_on_sleep && (self.suspended || self.ending)) || (o.dark_on_lock && (self.locked || self.display_off))
    }

    pub fn on(&mut self, ev: PowerEvent, o: PowerOpts) -> Vec<PowerAction> {
        let before = self.dark(o);
        match ev {
            PowerEvent::Suspend => self.suspended = true,
            PowerEvent::Resume => {
                self.suspended = false;
                self.display_off = false; // the display state is reported again if it stays off
            }
            PowerEvent::EndSession => self.ending = true,
            PowerEvent::Lock => self.locked = true,
            PowerEvent::Unlock => self.locked = false,
            PowerEvent::DisplayOff => self.display_off = true,
            PowerEvent::DisplayOn => self.display_off = false,
        }
        let after = self.dark(o);
        let mut out = Vec::new();
        match (before, after) {
            (false, true) => out.push(PowerAction::Dark),
            (true, false) => out.push(PowerAction::Wake),
            _ => {}
        }
        if ev == PowerEvent::Resume {
            out.push(PowerAction::Resumed);
        }
        out
    }
}

/// Direct line from the power handler to the GoXLR thread: request dark/light, wait for the ack.
#[derive(Default)]
pub struct PowerGate {
    dark: AtomicBool,
    faders_down: AtomicBool,
    requested: AtomicU64,
    done: Mutex<u64>,
    cv: Condvar,
}

impl PowerGate {
    pub fn is_dark(&self) -> bool {
        self.dark.load(Ordering::SeqCst)
    }

    /// Whether the next dark request also moves the faders down (setting `dark_faders_down`).
    pub fn set_faders_down(&self, v: bool) {
        self.faders_down.store(v, Ordering::SeqCst);
    }

    pub fn faders_down(&self) -> bool {
        self.faders_down.load(Ordering::SeqCst)
    }

    pub fn request(&self, dark: bool) -> u64 {
        self.dark.store(dark, Ordering::SeqCst);
        self.requested.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// GoXLR thread: a request newer than `handled`? Returns (dark, generation).
    pub fn pending(&self, handled: u64) -> Option<(bool, u64)> {
        let g = self.requested.load(Ordering::SeqCst);
        (g > handled).then(|| (self.is_dark(), g))
    }

    pub fn ack(&self, generation: u64) {
        let mut d = self.done.lock_ok();
        if generation > *d {
            *d = generation;
        }
        self.cv.notify_all();
    }

    /// True when the GoXLR thread confirmed `generation` within `timeout`.
    pub fn wait(&self, generation: u64, timeout: Duration) -> bool {
        let end = Instant::now() + timeout;
        let mut d = self.done.lock_ok();
        while *d < generation {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            d = match self.cv.wait_timeout(d, left) {
                Ok((g, _)) => g,
                Err(p) => p.into_inner().0,
            };
        }
        true
    }
}

pub const DARK_WAIT: Duration = Duration::from_millis(1500);

/// One Windows event (or a simulated one). Runs on the tray thread; returns quickly.
pub fn handle(shared: &Shared, ev: PowerEvent) {
    let opts = {
        let d = &shared.config.read_ok().display;
        shared.power.set_faders_down(d.dark_faders_down);
        PowerOpts { dark_on_sleep: d.dark_on_sleep, dark_on_lock: d.dark_on_lock }
    };
    let actions = shared.power_state.lock_ok().on(ev, opts);
    for a in actions {
        match a {
            PowerAction::Dark => {
                // first and synchronous: the GoXLR thread writes black LEDs and empty scribbles;
                // the replacement signal stops by the same flag (levelsim runner)
                let t0 = Instant::now();
                let generation = shared.power.request(true);
                let connected = shared.goxlr_connected.load(Ordering::SeqCst);
                let ok = connected && shared.power.wait(generation, DARK_WAIT);
                let ms = t0.elapsed().as_millis();
                let msg = match (connected, ok) {
                    (false, _) => format!("{}: GoXLR nicht verbunden, nichts abzudunkeln", ev.label()),
                    (true, true) => format!(
                        "{}: GoXLR abgedunkelt in {ms} ms{}, Ersatzsignal gestoppt",
                        ev.label(),
                        if shared.power.faders_down() { ", Fader auf 0" } else { "" }
                    ),
                    (true, false) => format!("{}: GoXLR hat das Abdunkeln nicht innerhalb von {ms} ms bestätigt", ev.label()),
                };
                shared.add_log(if connected && !ok { LogLevel::Warn } else { LogLevel::Info }, msg);
            }
            PowerAction::Wake => {
                shared.power.request(false);
                let _ = shared.tx.send(Msg::Redisplay);
                shared.add_log(LogLevel::Info, format!("{}: Anzeige wird wiederhergestellt", ev.label()));
            }
            PowerAction::Resumed => {
                // the GoXLR may have been reset and the Wave Link socket is gone after standby
                let _ = shared.tx.send(Msg::Action { action: crate::model::Action::DeviceReapply, source: crate::model::Source::Internal, reply: None });
                let _ = shared.tx.send(Msg::WavelinkReconnect);
                shared.add_log(LogLevel::Info, "Nach dem Standby: GoXLR-Konfiguration wird neu geschrieben, Wave Link neu verbunden".into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SLEEP: PowerOpts = PowerOpts { dark_on_sleep: true, dark_on_lock: false };
    const BOTH: PowerOpts = PowerOpts { dark_on_sleep: true, dark_on_lock: true };

    #[test]
    fn standby_darkens_and_waking_up_restores_and_reconnects() {
        let mut s = PowerState::default();
        assert_eq!(s.on(PowerEvent::Suspend, SLEEP), vec![PowerAction::Dark]);
        assert_eq!(s.on(PowerEvent::Resume, SLEEP), vec![PowerAction::Wake, PowerAction::Resumed]);
        assert_eq!(s.on(PowerEvent::Resume, SLEEP), vec![PowerAction::Resumed], "a second resume message only reconnects");
    }

    #[test]
    fn shutdown_darkens_and_nothing_brings_it_back() {
        let mut s = PowerState::default();
        assert_eq!(s.on(PowerEvent::EndSession, SLEEP), vec![PowerAction::Dark]);
        assert!(s.on(PowerEvent::Unlock, SLEEP).is_empty());
    }

    #[test]
    fn lock_and_display_off_only_with_the_switch() {
        let mut s = PowerState::default();
        assert!(s.on(PowerEvent::Lock, SLEEP).is_empty(), "switch off: the lock screen changes nothing");
        assert!(s.on(PowerEvent::Unlock, SLEEP).is_empty());
        let mut s = PowerState::default();
        assert_eq!(s.on(PowerEvent::Lock, BOTH), vec![PowerAction::Dark]);
        assert!(s.on(PowerEvent::DisplayOff, BOTH).is_empty(), "already dark");
        assert!(s.on(PowerEvent::Unlock, BOTH).is_empty(), "display still off");
        assert_eq!(s.on(PowerEvent::DisplayOn, BOTH), vec![PowerAction::Wake]);
    }

    #[test]
    fn locked_during_standby_stays_dark_after_waking_up() {
        let mut s = PowerState::default();
        s.on(PowerEvent::Lock, BOTH);
        s.on(PowerEvent::Suspend, BOTH);
        assert_eq!(s.on(PowerEvent::Resume, BOTH), vec![PowerAction::Resumed], "still locked: stays dark");
        assert_eq!(s.on(PowerEvent::Unlock, BOTH), vec![PowerAction::Wake]);
    }

    #[test]
    fn the_gate_hands_the_request_to_the_device_thread_and_waits_bounded() {
        let g = std::sync::Arc::new(PowerGate::default());
        assert_eq!(g.pending(0), None);
        let gen = g.request(true);
        assert!(g.is_dark());
        assert_eq!(g.pending(0), Some((true, gen)));
        assert!(!g.wait(gen, Duration::from_millis(20)), "nobody answered: bounded wait");
        let g2 = g.clone();
        let t = std::thread::spawn(move || {
            let (dark, n) = g2.pending(0).unwrap();
            assert!(dark);
            g2.ack(n);
        });
        assert!(g.wait(gen, Duration::from_secs(2)));
        t.join().unwrap();
        assert_eq!(g.pending(gen), None, "handled");
        let gen2 = g.request(false);
        assert_eq!(g.pending(gen), Some((false, gen2)));
    }
}
