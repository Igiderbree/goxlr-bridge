//! GoXLR as a `ControllerDevice`: polls the control state, drives motors, LEDs and scribbles,
//! keeps the start configuration written (also after a device reset).

use crate::adapters::{Bus, ControllerDevice};
use crate::device::Goxlr;
use crate::engine::{ConnState, ControllerCmd, ControllerEvent, LedView, LogLevel, SlotView};
use crate::ipc;
use crate::led;
use crate::model::DeviceConfig;
use crate::protocol::{self, Channel, HwInfo, BUTTON_NAMES, ENCODER_NAMES};
use crate::{config, setup, tusb};
use anyhow::{Context, Result};
use std::{
    sync::{mpsc::Receiver, Arc},
    thread::sleep,
    time::{Duration, Instant},
};

const VID_GOXLR: u16 = 0x1220;
const PIDS: [u16; 2] = [0x8fe0, 0x8fe4];
const POLL: Duration = Duration::from_millis(15);
const LEVEL_EVERY: Duration = Duration::from_millis(200);

pub struct GoxlrAdapter {
    device: DeviceConfig,
    pipe: Arc<ipc::Shared>,
    scribbles: [Option<Vec<u8>>; 4],
    last_leds: Option<(Vec<LedView>, u8)>,
    last_map: Option<Vec<u8>>,
}

impl GoxlrAdapter {
    pub fn new(device: DeviceConfig, pipe: Arc<ipc::Shared>) -> Self {
        GoxlrAdapter { device, pipe, scribbles: Default::default(), last_leds: None, last_map: None }
    }

    fn apply_device(&self, x: &mut Goxlr) -> Result<()> {
        let cfg = config::resolve(&self.device)?;
        setup::apply(x, &cfg)
    }

    fn faders(&self) -> Result<[Channel; 4]> {
        Ok(config::resolve(&self.device)?.faders)
    }

    /// Lighting and scribbles. Failures are logged by the caller and never end the session.
    fn apply_display(&mut self, x: &mut Goxlr, slots: &[SlotView], leds: &[LedView], brightness: u8, mode: &str, new_format: bool) -> Result<()> {
        if !new_format {
            return Ok(()); // the 328-byte legacy colour map is not implemented
        }
        let map = led::build(slots, leds, brightness)?;
        if self.last_map.as_deref() != Some(&map[..]) {
            x.request(protocol::Command::SetColourMap, &map)?;
            self.last_map = Some(map.to_vec());
        }
        let states = led::states_in_bit_order(leds);
        if self.last_leds.as_ref().map(|(l, _)| l) != Some(&leds.to_vec()) || self.last_leds.as_ref().map(|(_, b)| *b) != Some(brightness) {
            x.request(protocol::Command::SetButtonStates, &states)?;
            self.last_leds = Some((leds.to_vec(), brightness));
        }
        for (i, s) in slots.iter().enumerate().take(4) {
            let (top, main, bottom) = match mode {
                "group" => (String::new(), s.group_name.clone(), s.name.clone()),
                "value" => (s.group_name.clone(), s.name.clone(), s.value_text.clone().unwrap_or_default()),
                _ => (s.group_name.clone(), s.name.clone(), String::new()),
            };
            let img = led::render_scribble(&top, &main, &bottom, s.muted).to_vec();
            if self.scribbles[i].as_deref() != Some(&img[..]) {
                x.request(protocol::Command::SetScribble(i as u8), &img)?;
                self.scribbles[i] = Some(img);
            }
        }
        Ok(())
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
        self.scribbles = Default::default();
        self.last_leds = None;
        self.last_map = None;

        let api = tusb::Api::load()?;
        let index = find_goxlr(&api)?;
        let mut x = Goxlr::new(api.open_index(index)?, true);
        x.full_init()?;
        let fw_bytes = x.hardware_info(HwInfo::FirmwareVersion)?;
        let firmware = protocol::describe_firmware(&fw_bytes);
        let serial = protocol::describe_serial(&x.hardware_info(HwInfo::SerialNumber)?);
        let new_format = firmware_tuple(&fw_bytes) >= (1, 3, 40);
        self.apply_device(&mut x)?;
        bus.log(LogLevel::Info, format!("GoXLR verbunden: Firmware {firmware}, Seriennummer {serial}"));
        bus.controller(ControllerEvent::Info { firmware: firmware.clone(), serial: serial.clone() });
        self.pipe.update(|s| {
            s.status = "connected".into();
            s.firmware = firmware;
            s.serial = serial;
        });

        let first = x.button_states()?;
        let mut last = first;
        let mut faders = self.faders()?;
        let mut seen_resyncs = x.resyncs;
        let mut level_at = Instant::now();
        let mut level_primed = false;
        bus.controller(ControllerEvent::State(ConnState::Connected));

        loop {
            if bus.stopped() {
                return Ok(());
            }
            // ---- commands from the core
            let mut display = None;
            while let Ok(cmd) = cmds.try_recv() {
                match cmd {
                    ControllerCmd::MotorFader { slot, value } => {
                        if let Some(ch) = faders.get(slot) {
                            x.set_channel_volume(*ch as u8, value)?;
                        }
                    }
                    ControllerCmd::SetSlots { slots, leds, brightness, scribble } => display = Some((slots, leds, brightness, scribble)),
                    ControllerCmd::ApplyDevice(d) => {
                        self.device = d;
                        self.apply_device(&mut x)?;
                        faders = self.faders()?;
                        self.last_leds = None;
                        self.last_map = None;
                        bus.log(LogLevel::Info, "GoXLR-Konfiguration neu geschrieben");
                        bus.controller(ControllerEvent::State(ConnState::Connected));
                    }
                }
            }
            if let Some(d) = display.take() {
                if let Err(e) = self.apply_display(&mut x, &d.0, &d.1, d.2, &d.3, new_format) {
                    bus.log(LogLevel::Warn, format!("GoXLR Anzeige: {e:#}"));
                }
            }

            // ---- device reset behind our back (index resync): write everything again
            if x.resyncs != seen_resyncs {
                bus.controller(ControllerEvent::Reset);
                x.full_init()?;
                self.apply_device(&mut x)?;
                self.last_leds = None;
                self.last_map = None;
                self.scribbles = Default::default();
                seen_resyncs = x.resyncs;
                last = x.button_states()?;
                bus.controller(ControllerEvent::State(ConnState::Connected));
            }

            // ---- control state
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
