//! GoXLR as a `ControllerDevice`: polls the control state, drives motors, LEDs and scribbles,
//! keeps the start configuration written (also after a device reset).

use crate::adapters::{Beats, Bus, ControllerDevice, Thread};
use crate::device::Goxlr;
use crate::engine::{ConnState, ControllerCmd, ControllerEvent, LedView, LogLevel, SlotView};
use crate::ipc;
use crate::led;
use crate::model::DeviceConfig;
use crate::protocol::{self, Channel, HwInfo, BUTTON_NAMES, ENCODER_NAMES};
use crate::{config, guard, setup, tusb};
use anyhow::{bail, Context, Result};
use std::{
    collections::VecDeque,
    sync::{mpsc::Receiver, Arc},
    thread::sleep,
    time::{Duration, Instant},
};

const VID_GOXLR: u16 = 0x1220;
const PIDS: [u16; 2] = [0x8fe0, 0x8fe4];
const POLL: Duration = Duration::from_millis(15);
const LEVEL_EVERY: Duration = Duration::from_millis(200);
/// With notifications: the loop still runs this often for commands and display steps.
const IDLE_WAIT: Duration = Duration::from_millis(10);
/// Safety read in case a notification got lost.
const FALLBACK_READ: Duration = Duration::from_millis(100);
/// This many changes in a row found only by the safety read end the use of notifications.
const MAX_MISSED: u32 = 3;
/// More real resets than this within RESET_WINDOW end the session (reconnect with backoff)
/// instead of rewriting everything over and over.
const MAX_RESETS: usize = 3;
const RESET_WINDOW: Duration = Duration::from_secs(120);

/// Marks the adapter thread as active for the watchdog while a session runs.
struct Active(Arc<Beats>);

impl Active {
    fn new(b: &Arc<Beats>) -> Active {
        b.set_active(Thread::Goxlr, true);
        Active(b.clone())
    }
}

impl Drop for Active {
    fn drop(&mut self) {
        self.0.set_active(Thread::Goxlr, false);
    }
}

/// One small unit of display work; the main loop runs at most one per iteration so that
/// fader and button polling is never blocked by a burst of big writes.
enum Step {
    Colours(Vec<u8>),
    States([u8; 24]),
    /// SetFaderDisplayMode: (fader, gradient, meter)
    Style(usize, u8, u8),
    Scribble(usize, Vec<u8>, ScribbleKey),
}

/// What a scribble shows (top, main, bottom, inverted): equal keys need no new rendering.
type ScribbleKey = (String, String, String, bool);

#[derive(Default)]
struct Shown {
    colours: Option<Vec<u8>>,
    states: Option<[u8; 24]>,
    styles: [Option<(u8, u8)>; 4],
    scribbles: [Option<ScribbleKey>; 4],
}

/// Running hardware probe of one fader: three phases (gradient, two colours, meter), then restore.
struct Probe {
    fader: usize,
    started: Instant,
    phase: Option<usize>,
}

const PROBE_PHASE: Duration = Duration::from_secs(7);
const PROBE_STYLES: [(u8, u8); 3] = [(1, 0), (0, 0), (0, 1)];

pub struct GoxlrAdapter {
    probe: Option<Probe>,
    device: DeviceConfig,
    fader_events: bool,
    mic_device_muted: bool,
    pipe: Arc<ipc::Shared>,
    shown: Shown,
    job: VecDeque<Step>,
    resets: VecDeque<Instant>,
    /// Standby/shutdown: dark requests come straight from the power handler (power.rs).
    power: Arc<crate::power::PowerGate>,
    power_handled: u64,
    dark: bool,
    /// Fader positions before they went down to 0 (dark), restored on wake-up.
    parked: Option<[u8; 4]>,
    /// Fader readings until then are motor travel of dark/wake, not a hand on the fader.
    faders_quiet_until: Option<Instant>,
    /// The newest wanted display, kept while dark and written again on wake-up.
    last_display: Option<(Vec<SlotView>, Vec<LedView>, u8, String)>,
}

impl GoxlrAdapter {
    pub fn new(device: DeviceConfig, fader_events: bool, pipe: Arc<ipc::Shared>, power: Arc<crate::power::PowerGate>) -> Self {
        GoxlrAdapter {
            probe: None,
            device,
            fader_events,
            mic_device_muted: false,
            pipe,
            shown: Shown::default(),
            job: VecDeque::new(),
            resets: VecDeque::new(),
            power,
            power_handled: 0,
            dark: false,
            parked: None,
            faders_quiet_until: None,
            last_display: None,
        }
    }

    /// A dark/light request of the power handler, before anything else in the loop.
    fn power_step(&mut self, x: &mut Goxlr, bus: &Bus, new_format: bool, faders: &[Channel; 4], positions: [u8; 4]) -> Result<()> {
        let Some((dark, generation)) = self.power.pending(self.power_handled) else { return Ok(()) };
        self.power_handled = generation;
        if dark {
            bus.beats.beat(Thread::Goxlr, "Abdunkeln");
            self.job.clear();
            self.probe = None;
            if new_format {
                self.run_step(x, Step::Colours(led::dark_map().to_vec()))?;
            }
            self.run_step(x, Step::States(led::dark_states()))?;
            for i in 0..4 {
                self.run_step(x, Step::Scribble(i, led::dark_scribble().to_vec(), (String::new(), String::new(), String::new(), false)))?;
            }
            // lights first, then the motors (the fader channels carry no audio, see belegung.rs)
            if self.power.faders_down() && self.parked.is_none() {
                for ch in faders {
                    x.set_channel_volume(*ch as u8, 0)?;
                }
                self.parked = Some(positions);
                self.faders_quiet_until = Some(Instant::now() + FADER_TRAVEL);
            }
            self.dark = true;
        } else {
            self.dark = false;
            if let Some(p) = self.parked.take() {
                for (ch, v) in faders.iter().zip(p) {
                    x.set_channel_volume(*ch as u8, v)?;
                }
                self.faders_quiet_until = Some(Instant::now() + FADER_TRAVEL);
            }
            self.forget_display();
            if let Some((slots, leds, brightness, mode)) = self.last_display.clone() {
                self.plan_display(&slots, &leds, brightness, &mode, new_format)?;
            }
        }
        self.power.ack(generation);
        Ok(())
    }

    /// `running`: the faders stay where they are (see `setup::reapply`). False after connecting and
    /// after a reset, when the device knows nothing; the engine then moves the faders to their levels.
    fn apply_device(&self, x: &mut Goxlr, running: bool) -> Result<()> {
        let cfg = config::resolve(&self.device)?;
        if running {
            setup::reapply(x, &cfg)?;
        } else {
            setup::apply(x, &cfg)?;
        }
        // writing the configuration unmutes everything: a mute that is on stays on
        if self.mic_device_muted {
            write_mic_mute(x, true)?;
        }
        Ok(())
    }

    fn faders(&self) -> Result<[Channel; 4]> {
        Ok(config::resolve(&self.device)?.faders)
    }

    /// Compares the wanted display with what the device shows and queues the difference.
    fn plan_display(&mut self, slots: &[SlotView], leds: &[LedView], brightness: u8, mode: &str, new_format: bool) -> Result<()> {
        self.job.clear();
        if !new_format {
            return Ok(()); // the 328-byte legacy colour map is not implemented
        }
        let map = led::build(slots, leds, brightness)?.to_vec();
        if self.shown.colours.as_ref() != Some(&map) {
            self.job.push_back(Step::Colours(map));
        }
        let states = led::states_in_bit_order(leds);
        if self.shown.states != Some(states) {
            self.job.push_back(Step::States(states));
        }
        for (i, s) in slots.iter().enumerate().take(4) {
            let bytes = s.led.style.bytes();
            if self.shown.styles[i] != Some(bytes) {
                self.job.push_back(Step::Style(i, bytes.0, bytes.1));
            }
        }
        for (i, s) in slots.iter().enumerate().take(4) {
            let (top, main, bottom) = match mode {
                "group" => (String::new(), s.group_name.clone(), s.name.clone()),
                "value" => (s.group_name.clone(), s.name.clone(), s.value_text.clone().unwrap_or_default()),
                _ => (s.group_name.clone(), s.name.clone(), String::new()),
            };
            let key: ScribbleKey = (top, main, bottom, s.muted);
            if self.shown.scribbles[i].as_ref() != Some(&key) {
                let img = led::render_scribble(&key.0, &key.1, &key.2, key.3).to_vec();
                self.job.push_back(Step::Scribble(i, img, key));
            }
        }
        Ok(())
    }

    fn run_step(&mut self, x: &mut Goxlr, step: Step) -> Result<()> {
        match step {
            Step::Colours(map) => {
                x.request(protocol::Command::SetColourMap, &map)?;
                self.shown.colours = Some(map);
            }
            Step::States(s) => {
                x.request(protocol::Command::SetButtonStates, &s)?;
                self.shown.states = Some(s);
            }
            Step::Style(i, gradient, meter) => {
                x.request(protocol::Command::SetFaderDisplayMode(i as u8), &[gradient, meter])?;
                self.shown.styles[i] = Some((gradient, meter));
            }
            Step::Scribble(i, img, key) => {
                x.request(protocol::Command::SetScribble(i as u8), &img)?;
                self.shown.scribbles[i] = Some(key);
            }
        }
        Ok(())
    }

    /// Writes the probe pattern per phase and restores the normal display at the end.
    fn run_probe(&mut self, x: &mut Goxlr, bus: &Bus) -> Result<()> {
        let Some(p) = self.probe.as_mut() else { return Ok(()) };
        let phase = (p.started.elapsed().as_secs_f32() / PROBE_PHASE.as_secs_f32()) as usize;
        if p.phase == Some(phase) {
            return Ok(());
        }
        let fader = p.fader;
        if phase >= PROBE_STYLES.len() {
            // restore what was shown before
            self.probe = None;
            if let Some(map) = self.shown.colours.clone() {
                x.request(protocol::Command::SetColourMap, &map)?;
            }
            for (i, st) in self.shown.styles.clone().iter().enumerate() {
                if let Some((g, m)) = st {
                    x.request(protocol::Command::SetFaderDisplayMode(i as u8), &[*g, *m])?;
                }
            }
            bus.log(LogLevel::Info, "LED-Probe beendet, Anzeige wiederhergestellt");
            return Ok(());
        }
        p.phase = Some(phase);
        let base = self.shown.colours.clone().unwrap_or_else(|| vec![0; led::COLOUR_MAP_LEN]);
        x.request(protocol::Command::SetColourMap, &led::probe_map(&base, fader))?;
        let (g, m) = PROBE_STYLES[phase];
        x.request(protocol::Command::SetFaderDisplayMode(fader as u8), &[g, m])?;
        bus.log(LogLevel::Info, format!("LED-Probe Phase {} von 3: Stil gradient={g} meter={m}", phase + 1));
        Ok(())
    }

    fn forget_display(&mut self) {
        self.shown = Shown::default();
        self.job.clear();
    }
}

/// Motor travel of the dark/wake fader move; readings within it are not forwarded.
const FADER_TRAVEL: Duration = Duration::from_millis(1200);

/// When the configuration is written again after connecting (see `session`).
const REWRITE_AFTER_CONNECT: [Duration; 2] = [Duration::from_secs(5), Duration::from_secs(20)];

/// The Mic channel on the device plus the effect parameter for it, as the Utility does for a mute
/// to all (`daemon/src/device.rs:875-876`, `daemon/src/mic_profile.rs:762-785`).
fn write_mic_mute(x: &mut Goxlr, muted: bool) -> Result<()> {
    x.set_channel_state(Channel::Mic as u8, muted)?;
    x.set_effects(&[(protocol::EFFECT_MIC_INPUT_MUTE, muted as i32)])
}

fn find_goxlr(api: &tusb::Api) -> Result<u32> {
    api.devices()?
        .iter()
        .find(|d| d.vendor_id == VID_GOXLR && PIDS.contains(&d.product_id))
        .map(|d| d.index)
        .context("no GoXLR found")
}

/// (major, minor, patch) from the firmware info response.
fn firmware_tuple(d: &[u8]) -> (u32, u32, u32) {
    if d.len() < 4 {
        return (0, 0, 0);
    }
    let p = u32::from_le_bytes(d[0..4].try_into().unwrap());
    (p >> 12, (p >> 8) & 0xF, p & 0xFF)
}

fn log_diag(bus: &Bus, x: &mut Goxlr) {
    for d in x.take_diag() {
        bus.log(if d.starts_with("langsame") { LogLevel::Info } else { LogLevel::Warn }, d);
    }
}

impl ControllerDevice for GoxlrAdapter {
    fn name(&self) -> &'static str {
        "GoXLR"
    }

    fn session(&mut self, bus: &Bus, cmds: &Receiver<ControllerCmd>) -> Result<()> {
        crate::util::raise_thread_priority();
        bus.controller(ControllerEvent::State(ConnState::Connecting));
        self.pipe.update(|s| s.status = "connecting".into());
        // commands queued while disconnected are stale; keep only the newest device config
        while let Ok(c) = cmds.try_recv() {
            if let ControllerCmd::ApplyDevice(d) = c {
                self.device = d;
            }
        }
        self.forget_display();
        self.resets.clear();
        self.power_handled = 0;
        self.dark = false;
        self.mic_device_muted = false; // the engine says it again after connecting
        self.parked = None;
        self.faders_quiet_until = None;

        let api = tusb::Api::load()?;
        let index = find_goxlr(&api)?;
        let mut x = Goxlr::new(api.open_index(index)?, true);
        let notifier = match crate::notify::Notifier::start(index) {
            Ok(n) => Some(n),
            Err(e) => {
                bus.log(LogLevel::Warn, format!("GoXLR: Treiber-Benachrichtigung nicht verfügbar: {e:#}"));
                None
            }
        };
        let _active = Active::new(&bus.beats);
        bus.beats.beat(Thread::Goxlr, "Initialisierung");
        x.full_init()?;
        let fw_bytes = x.hardware_info(HwInfo::FirmwareVersion)?;
        let firmware = protocol::describe_firmware(&fw_bytes);
        let serial = protocol::describe_serial(&x.hardware_info(HwInfo::SerialNumber)?);
        let new_format = firmware_tuple(&fw_bytes) >= (1, 3, 40);
        bus.beats.beat(Thread::Goxlr, "Konfiguration schreiben");
        self.apply_device(&mut x, false)?;
        log_diag(bus, &mut x);
        bus.log(LogLevel::Info, format!("GoXLR verbunden: Firmware {firmware}, Seriennummer {serial}"));
        bus.controller(ControllerEvent::Info { firmware: firmware.clone(), serial: serial.clone() });
        self.pipe.update(|s| {
            s.status = "connected".into();
            s.firmware = firmware;
            s.serial = serial;
        });

        let mut last = x.button_states()?;
        let mut faders = self.faders()?;
        let mut seen_resets = x.device_resets;
        let mut level_at = Instant::now();
        let mut level_primed = false;
        // Right after the GoXLR appears (cold start, PC restart) its audio side registers with
        // Windows a moment later and can lose the routing without the command counter jumping
        // (observed 2026-10-26: no headphone audio until the configuration was written again).
        // So the same configuration is written twice more, without the fader positions.
        let connected_at = Instant::now();
        let mut rewrites: Vec<Duration> = REWRITE_AFTER_CONNECT.to_vec();
        bus.controller(ControllerEvent::State(ConnState::Connected));
        let mut use_events = self.fader_events && notifier.is_some();
        let mut last_read = Instant::now();
        let mut missed = 0u32;
        bus.log(LogLevel::Info, if use_events { "GoXLR: Fader und Tasten werden per Treiber-Benachrichtigung gelesen" } else { "GoXLR: Fader und Tasten werden regelmäßig abgefragt" });

        loop {
            if bus.stopped() {
                return Ok(());
            }
            self.power_step(&mut x, bus, new_format, &faders, last.volumes)?;
            // ---- control state, first: a fader must not wait behind a display write
            bus.beats.beat(Thread::Goxlr, "Abfrage");
            let notified = notifier.as_ref().and_then(|n| n.state.take_input());
            if notified.is_some() || !use_events || last_read.elapsed() >= FALLBACK_READ {
                let read_start = Instant::now();
                let s = x.button_states()?;
                let read_done = Instant::now();
                last_read = read_done;
                crate::latency::read_time(read_done - read_start);
                if s != last {
                    // a change only the safety read found: the notifications may have stopped
                    if !use_events || notified.is_some() {
                        missed = 0;
                    } else {
                        missed += 1;
                        if missed >= MAX_MISSED {
                            use_events = false;
                            bus.log(LogLevel::Warn, "GoXLR: Treiber meldet Änderungen nicht mehr, zurück auf regelmäßiges Abfragen");
                        }
                    }
                    // dark, or motor travel of dark/wake: not a hand on the fader, Wave Link stays as it is
                    let quiet = self.dark || self.faders_quiet_until.is_some_and(|t| Instant::now() < t);
                    for (i, (a, b)) in last.volumes.iter().zip(s.volumes).enumerate() {
                        if *a != b && !quiet {
                            crate::latency::fader_read(i, notified, read_start, read_done);
                            bus.controller(ControllerEvent::FaderMoved { slot: i, value: b });
                        }
                    }
                    let changed = last.buttons ^ s.buttons;
                    for (bit, name) in BUTTON_NAMES.iter().enumerate() {
                        if changed & (1 << bit) != 0 {
                            bus.controller(ControllerEvent::Button { name: (*name).into(), pressed: s.buttons & (1 << bit) != 0 });
                        }
                    }
                    for (i, name) in ENCODER_NAMES.iter().enumerate() {
                        let d = s.encoders[i] as i32 - last.encoders[i] as i32;
                        if d != 0 {
                            bus.controller(ControllerEvent::Encoder { name: (*name).into(), delta: d });
                        }
                    }
                    self.pipe.update(|st| st.controls = s.describe());
                    last = s;
                }
            }

            bus.beats.beat(Thread::Goxlr, "Befehle");
            if std::env::var("GXB_TEST_STALL").is_ok() {
                bus.beats.beat(Thread::Goxlr, "Testhaenger");
                sleep(Duration::from_secs(120)); // test hook: simulates a driver call that never returns
            }
            // ---- commands from the core
            let mut display = None;
            while let Ok(cmd) = cmds.try_recv() {
                match cmd {
                    ControllerCmd::MotorFader { slot, value } => {
                        if let Some(p) = self.parked.as_mut().filter(|_| slot < 4) {
                            p[slot] = value; // dark: the fader stays down, the newest position comes back on wake-up
                        } else if let Some(ch) = faders.get(slot) {
                            bus.beats.beat(Thread::Goxlr, "Motor");
                            x.set_channel_volume(*ch as u8, value)?;
                        }
                    }
                    ControllerCmd::SetSlots { slots, leds, brightness, scribble } => display = Some((slots, leds, brightness, scribble)),
                    ControllerCmd::LedProbe { fader } => {
                        self.probe = Some(Probe { fader: fader.min(3), started: Instant::now(), phase: None });
                        bus.log(LogLevel::Info, format!("LED-Probe an Fader {}: {} s je Stil (Verlauf, Zwei Farben, Meter)", fader + 1, PROBE_PHASE.as_secs()));
                    }
                    ControllerCmd::MicDeviceMute(m) => {
                        self.mic_device_muted = m;
                        bus.beats.beat(Thread::Goxlr, "Mic stumm");
                        write_mic_mute(&mut x, m)?;
                    }
                    ControllerCmd::MicMonitor(v) => {
                        // live follow of the Wave Link slider; also kept for the rewrite after a reset
                        self.device.volumes.insert("mic_monitor".into(), v as i64);
                        bus.beats.beat(Thread::Goxlr, "Mic Monitor");
                        x.set_channel_volume(Channel::MicMonitor as u8, v)?;
                    }
                    ControllerCmd::ApplyDevice(d) => {
                        self.device = d;
                        bus.beats.beat(Thread::Goxlr, "Konfiguration schreiben");
                        self.apply_device(&mut x, true)?;
                        faders = self.faders()?;
                        self.forget_display();
                        bus.log(LogLevel::Info, "GoXLR-Konfiguration neu geschrieben");
                        bus.controller(ControllerEvent::State(ConnState::Connected));
                    }
                }
            }
            if let Some((slots, leds, brightness, mode)) = display.take() {
                self.last_display = Some((slots.clone(), leds.clone(), brightness, mode.clone()));
                if self.dark {
                    // kept for the wake-up; nothing is lit while dark
                } else if let Err(e) = self.plan_display(&slots, &leds, brightness, &mode, new_format) {
                    bus.log(LogLevel::Warn, format!("GoXLR Anzeige: {e:#}"));
                }
            }
            if self.dark {
                // dark: no display steps
            } else if self.probe.is_some() {
                if let Err(e) = self.run_probe(&mut x, bus) {
                    bus.log(LogLevel::Warn, format!("LED-Probe: {e:#}"));
                    self.probe = None;
                }
            } else if let Some(step) = self.job.pop_front() {
                bus.beats.beat(Thread::Goxlr, "Anzeige schreiben");
                if let Err(e) = self.run_step(&mut x, step) {
                    bus.log(LogLevel::Warn, format!("GoXLR Anzeige: {e:#}"));
                    self.forget_display();
                }
            }

            // ---- settle rewrites after connecting
            if rewrites.first().is_some_and(|d| connected_at.elapsed() >= *d) {
                let d = rewrites.remove(0);
                bus.beats.beat(Thread::Goxlr, "Konfiguration nachschreiben");
                self.apply_device(&mut x, true)?;
                // nothing tells the engine about this write: a fader that reacts anyway is not a hand
                self.faders_quiet_until = Some(Instant::now() + FADER_TRAVEL);
                self.forget_display();
                bus.log(LogLevel::Info, format!("GoXLR-Konfiguration {} s nach dem Verbinden erneut geschrieben (Absicherung beim Start)", d.as_secs()));
            }

            // ---- the device restarted behind our back: write everything again
            if x.device_resets != seen_resets {
                let now = Instant::now();
                self.resets.push_back(now);
                while self.resets.front().is_some_and(|t| now.duration_since(*t) > RESET_WINDOW) {
                    self.resets.pop_front();
                }
                bus.log(
                    LogLevel::Warn,
                    format!(
                        "GoXLR-Befehlszähler wurde zurückgesetzt. Letzte Anfragen: [{}]. Laufende Programme: [{}]",
                        x.history(),
                        guard::related_processes().join(", ")
                    ),
                );
                if self.resets.len() > MAX_RESETS {
                    bail!("GoXLR setzt sich wiederholt zurück ({MAX_RESETS}+ mal in {} s); Verbindung wird neu aufgebaut", RESET_WINDOW.as_secs());
                }
                bus.controller(ControllerEvent::Reset);
                bus.beats.beat(Thread::Goxlr, "Neuschreiben nach Reset");
                x.full_init()?;
                self.apply_device(&mut x, false)?;
                self.forget_display();
                seen_resets = x.device_resets;
                last = x.button_states()?;
                bus.controller(ControllerEvent::State(ConnState::Connected));
            }
            log_diag(bus, &mut x);

            if level_at.elapsed() >= LEVEL_EVERY {
                level_at = Instant::now();
                bus.beats.beat(Thread::Goxlr, "Mikropegel");
                let l = x.mic_level()?;
                if level_primed {
                    bus.controller(ControllerEvent::MicLevel(l));
                    self.pipe.update(|st| st.mic_level = Some(l));
                } else {
                    level_primed = true; // first value after (re)init is stale
                }
            }
            match notifier.as_ref().filter(|_| use_events) {
                Some(n) => n.state.wait_input(IDLE_WAIT),
                None => sleep(POLL),
            }
        }
    }
}
