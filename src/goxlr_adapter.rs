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
    Scribble(usize, Vec<u8>),
}

#[derive(Default)]
struct Shown {
    colours: Option<Vec<u8>>,
    states: Option<[u8; 24]>,
    scribbles: [Option<Vec<u8>>; 4],
}

pub struct GoxlrAdapter {
    device: DeviceConfig,
    pipe: Arc<ipc::Shared>,
    shown: Shown,
    job: VecDeque<Step>,
    resets: VecDeque<Instant>,
}

impl GoxlrAdapter {
    pub fn new(device: DeviceConfig, pipe: Arc<ipc::Shared>) -> Self {
        GoxlrAdapter { device, pipe, shown: Shown::default(), job: VecDeque::new(), resets: VecDeque::new() }
    }

    fn apply_device(&self, x: &mut Goxlr) -> Result<()> {
        let cfg = config::resolve(&self.device)?;
        setup::apply(x, &cfg)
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
            let (top, main, bottom) = match mode {
                "group" => (String::new(), s.group_name.clone(), s.name.clone()),
                "value" => (s.group_name.clone(), s.name.clone(), s.value_text.clone().unwrap_or_default()),
                _ => (s.group_name.clone(), s.name.clone(), String::new()),
            };
            let img = led::render_scribble(&top, &main, &bottom, s.muted).to_vec();
            if self.shown.scribbles[i].as_ref() != Some(&img) {
                self.job.push_back(Step::Scribble(i, img));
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
            Step::Scribble(i, img) => {
                x.request(protocol::Command::SetScribble(i as u8), &img)?;
                self.shown.scribbles[i] = Some(img);
            }
        }
        Ok(())
    }

    fn forget_display(&mut self) {
        self.shown = Shown::default();
        self.job.clear();
    }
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

        let api = tusb::Api::load()?;
        let index = find_goxlr(&api)?;
        let mut x = Goxlr::new(api.open_index(index)?, true);
        let _active = Active::new(&bus.beats);
        bus.beats.beat(Thread::Goxlr, "Initialisierung");
        x.full_init()?;
        let fw_bytes = x.hardware_info(HwInfo::FirmwareVersion)?;
        let firmware = protocol::describe_firmware(&fw_bytes);
        let serial = protocol::describe_serial(&x.hardware_info(HwInfo::SerialNumber)?);
        let new_format = firmware_tuple(&fw_bytes) >= (1, 3, 40);
        bus.beats.beat(Thread::Goxlr, "Konfiguration schreiben");
        self.apply_device(&mut x)?;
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
        bus.controller(ControllerEvent::State(ConnState::Connected));

        loop {
            if bus.stopped() {
                return Ok(());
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
                        if let Some(ch) = faders.get(slot) {
                            bus.beats.beat(Thread::Goxlr, "Motor");
                            x.set_channel_volume(*ch as u8, value)?;
                        }
                    }
                    ControllerCmd::SetSlots { slots, leds, brightness, scribble } => display = Some((slots, leds, brightness, scribble)),
                    ControllerCmd::MicMonitor(v) => {
                        // live follow of the Wave Link slider; also kept for the rewrite after a reset
                        self.device.volumes.insert("mic_monitor".into(), v as i64);
                        bus.beats.beat(Thread::Goxlr, "Mic Monitor");
                        x.set_channel_volume(Channel::MicMonitor as u8, v)?;
                    }
                    ControllerCmd::ApplyDevice(d) => {
                        self.device = d;
                        bus.beats.beat(Thread::Goxlr, "Konfiguration schreiben");
                        self.apply_device(&mut x)?;
                        faders = self.faders()?;
                        self.forget_display();
                        bus.log(LogLevel::Info, "GoXLR-Konfiguration neu geschrieben");
                        bus.controller(ControllerEvent::State(ConnState::Connected));
                    }
                }
            }
            if let Some((slots, leds, brightness, mode)) = display.take() {
                if let Err(e) = self.plan_display(&slots, &leds, brightness, &mode, new_format) {
                    bus.log(LogLevel::Warn, format!("GoXLR Anzeige: {e:#}"));
                }
            }
            if let Some(step) = self.job.pop_front() {
                bus.beats.beat(Thread::Goxlr, "Anzeige schreiben");
                if let Err(e) = self.run_step(&mut x, step) {
                    bus.log(LogLevel::Warn, format!("GoXLR Anzeige: {e:#}"));
                    self.forget_display();
                }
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
                self.apply_device(&mut x)?;
                self.forget_display();
                seen_resets = x.device_resets;
                last = x.button_states()?;
                bus.controller(ControllerEvent::State(ConnState::Connected));
            }
            log_diag(bus, &mut x);

            // ---- control state
            bus.beats.beat(Thread::Goxlr, "Abfrage");
            let s = x.button_states()?;
            if s != last {
                for (i, (a, b)) in last.volumes.iter().zip(s.volumes).enumerate() {
                    if *a != b {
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
            sleep(POLL);
        }
    }
}
