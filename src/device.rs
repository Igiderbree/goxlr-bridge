//! Request/response handling on top of the driver handle.

use crate::protocol::{self, ButtonState, Command, HwInfo, HEADER_LEN, READ_LEN};
use crate::tusb::Handle;
use anyhow::{anyhow, bail, Result};
use std::{thread::sleep, time::Duration};

const POLL_ATTEMPTS: usize = 20;
const POLL_DELAY: Duration = Duration::from_millis(3);

pub struct Goxlr<'a> {
    handle: Handle<'a>,
    index: u16,
    allow_writes: bool,
    dry_run: bool,
    /// Counts index resyncs; a change means the device restarted behind our back.
    pub resyncs: u32,
}

impl<'a> Goxlr<'a> {
    pub fn new(handle: Handle<'a>, allow_writes: bool) -> Self {
        Goxlr { handle, index: 0, allow_writes, dry_run: false, resyncs: 0 }
    }

    /// Print write commands instead of sending them.
    pub fn dry_run(mut self) -> Self {
        self.dry_run = true;
        self
    }

    /// Soft reset of the vendor pipe (OUT req 1, as done by the reference) plus the
    /// activation read (IN req 0). Only needed if plain requests fail.
    pub fn init_pipe(&self) -> Result<()> {
        self.handle.read_response(0, 0, 0, 24)?;
        self.handle.send_request(1, 0, 0, &[])?;
        sleep(Duration::from_millis(100));
        let _ = self.handle.read_response(3, 0, 0, READ_LEN);
        Ok(())
    }

    /// Activation sequence incl. soft reset, then verify that the device answers.
    pub fn full_init(&mut self) -> Result<()> {
        use anyhow::Context;
        self.init_pipe().context("init sequence failed")?;
        self.button_states().map(|_| ()).context("device does not respond after init")
    }

    pub fn raw_handle(&self) -> &Handle<'a> {
        &self.handle
    }

    pub fn request(&mut self, cmd: Command, body: &[u8]) -> Result<Vec<u8>> {
        if cmd.is_write() && !self.allow_writes {
            bail!("{cmd:?} is a write command and writes are not enabled");
        }
        if self.dry_run && cmd.is_write() {
            println!("DRY-RUN {cmd:?} id={:#08x} body={body:02x?}", cmd.id());
            return Ok(Vec::new());
        }
        for attempt in 0..2 {
            // the device counts from 1 after a reset: increment before use
            self.index = self.index.wrapping_add(1);
            let index = self.index;
            self.handle.send_request(2, 0, 0, &protocol::build_request(cmd, index, body))?;
            let mut mismatch = false;
            for _ in 0..POLL_ATTEMPTS {
                sleep(POLL_DELAY);
                let Ok((raw, _)) = self.handle.read_response(3, 0, 0, READ_LEN) else { continue };
                if raw.len() < HEADER_LEN {
                    continue;
                }
                let (got, data) = protocol::parse_response(&raw)?;
                if got == index {
                    return Ok(data);
                }
                eprintln!("index mismatch: sent {index}, got {got}");
                mismatch = true;
                break;
            }
            if attempt == 0 {
                // resync: reset the index counter, then retry once
                self.resyncs += 1;
                self.index = 0;
                let reset = protocol::build_request(Command::ResetCommandIndex, 0, &[]);
                self.handle.send_request(2, 0, 0, &reset)?;
                sleep(POLL_DELAY);
                let _ = self.handle.read_response(3, 0, 0, READ_LEN);
                self.index = 0;
            } else if mismatch {
                bail!("response index mismatch for {cmd:?}");
            }
        }
        Err(anyhow!("no response to {cmd:?}"))
    }

    pub fn button_states(&mut self) -> Result<ButtonState> {
        protocol::parse_button_states(&self.request(Command::GetButtonStates, &[])?)
    }

    pub fn hardware_info(&mut self, what: HwInfo) -> Result<Vec<u8>> {
        self.request(Command::GetHardwareInfo(what), &[])
    }

    /// Moves the motorised fader assigned to `channel` (volume 0..=255).
    pub fn set_channel_volume(&mut self, channel: u8, volume: u8) -> Result<()> {
        self.request(Command::SetChannelVolume(channel), &[volume]).map(|_| ())
    }

    pub fn set_channel_state(&mut self, channel: u8, muted: bool) -> Result<()> {
        self.request(Command::SetChannelState(channel), &[muted as u8]).map(|_| ())
    }

    pub fn set_mic_params(&mut self, entries: &[(u32, [u8; 4])]) -> Result<()> {
        self.request(Command::SetMicrophoneParameters, &protocol::mic_params_body(entries)).map(|_| ())
    }

    /// `input` is a routing input id (see `Channel::input_ids`).
    pub fn set_routing(&mut self, input: u8, table: &[u8; protocol::ROUTING_LEN]) -> Result<()> {
        self.request(Command::SetRouting(input), table).map(|_| ())
    }

    pub fn mic_level(&mut self) -> Result<u16> {
        let d = self.request(Command::GetMicrophoneLevel, &[])?;
        if d.len() < 2 {
            bail!("mic level response too short");
        }
        Ok(u16::from_le_bytes([d[0], d[1]]))
    }

    /// Assigns a channel to a fader (0..=3 = A..D).
    pub fn assign_fader(&mut self, fader: u8, channel: u8) -> Result<()> {
        self.request(Command::SetFader(fader), &[channel, 0, 0, 0]).map(|_| ())
    }
}
