//! Request/response handling on top of the driver handle.

use crate::protocol::{self, ButtonState, Command, HwInfo, HEADER_LEN, READ_LEN};
use crate::tusb::Handle;
use anyhow::{anyhow, bail, Result};
use std::{collections::VecDeque, thread::sleep, time::{Duration, Instant}};

const POLL_STEP: Duration = Duration::from_millis(2);
/// Small commands answer within a few ms; big writes (colour map, scribbles) can take longer.
const TIMEOUT_SMALL: Duration = Duration::from_millis(300);
const TIMEOUT_BIG: Duration = Duration::from_millis(1000);
const SLOW: Duration = Duration::from_millis(60);
const HISTORY: usize = 40;

/// A device whose command counter restarted answers at once with its own small counter
/// (e.g. `sent 7, got 1`). A merely slow device still shows the previous reply (`sent 7, got 6`),
/// and a freshly opened handle sees the old, larger counter of the previous session.
pub fn counter_restarted(got: u16, sent: u16) -> bool {
    got <= 2 && sent >= 4 && got < sent
}

pub struct Goxlr<'a> {
    handle: Handle<'a>,
    index: u16,
    allow_writes: bool,
    dry_run: bool,
    /// Index resyncs of any kind (also harmless ones).
    pub resyncs: u32,
    /// Resyncs that showed the restart signature: the device lost its state behind our back.
    pub device_resets: u32,
    last_ok: Instant,
    history: VecDeque<String>,
    diag: Vec<String>,
}

impl<'a> Goxlr<'a> {
    pub fn new(handle: Handle<'a>, allow_writes: bool) -> Self {
        Goxlr { handle, index: 0, allow_writes, dry_run: false, resyncs: 0, device_resets: 0, last_ok: Instant::now(), history: VecDeque::new(), diag: Vec::new() }
    }

    /// Print write commands instead of sending them.
    pub fn dry_run(mut self) -> Self {
        self.dry_run = true;
        self
    }

    /// Soft reset of the vendor pipe (OUT req 1, as done by the reference) plus the
    /// activation read (IN req 0). Only needed if plain requests fail.
    pub fn init_pipe(&mut self) -> Result<()> {
        self.handle.read_response(0, 0, 0, 24)?;
        self.handle.send_request(1, 0, 0, &[])?;
        sleep(Duration::from_millis(100));
        let _ = self.handle.read_response(3, 0, 0, READ_LEN);
        self.index = 0; // the soft reset restarts the device's counter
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

    /// Messages about slow answers and resyncs since the last call (for the log).
    pub fn take_diag(&mut self) -> Vec<String> {
        std::mem::take(&mut self.diag)
    }

    /// The most recent requests, oldest first: `index command bytes duration`.
    pub fn history(&self) -> String {
        self.history.iter().cloned().collect::<Vec<_>>().join("; ")
    }

    fn note(&mut self, entry: String) {
        self.history.push_back(entry);
        while self.history.len() > HISTORY {
            self.history.pop_front();
        }
    }

    pub fn request(&mut self, cmd: Command, body: &[u8]) -> Result<Vec<u8>> {
        if cmd.is_write() && !self.allow_writes {
            bail!("{cmd:?} is a write command and writes are not enabled");
        }
        if self.dry_run && cmd.is_write() {
            println!("DRY-RUN {cmd:?} id={:#08x} body={body:02x?}", cmd.id());
            return Ok(Vec::new());
        }
        let timeout = if body.len() > 200 { TIMEOUT_BIG } else { TIMEOUT_SMALL };
        for attempt in 0..2 {
            // the device counts from 1 after a reset: increment before use (0 is the reset value)
            self.index = self.index.wrapping_add(1).max(1);
            let index = self.index;
            self.handle.send_request(2, 0, 0, &protocol::build_request(cmd, index, body))?;
            let started = Instant::now();
            let mut seen: Option<u16> = None;
            while started.elapsed() < timeout {
                sleep(POLL_STEP);
                let Ok((raw, _)) = self.handle.read_response(3, 0, 0, READ_LEN) else { continue };
                if raw.len() < HEADER_LEN {
                    continue;
                }
                let (got, data) = protocol::parse_response(&raw)?;
                if got == index {
                    let took = started.elapsed();
                    self.note(format!("{index} {cmd:?} {}B {}ms", body.len(), took.as_millis()));
                    if took >= SLOW {
                        self.diag.push(format!("langsame Antwort auf {cmd:?} ({} B): {} ms", body.len(), took.as_millis()));
                    }
                    self.last_ok = Instant::now();
                    return Ok(data);
                }
                seen = Some(got);
                // The previous reply (a slow device) is worth waiting past. Anything else is a
                // counter that will not become ours by waiting: a restarted device (small counter)
                // or the old counter of an earlier session (large one).
                if got != index.wrapping_sub(1) {
                    break;
                }
            }
            let waited = started.elapsed();
            let restarted = seen.is_some_and(|g| counter_restarted(g, index));
            self.note(format!("{index} {cmd:?} {}B FEHLER antwort={seen:?} nach {}ms", body.len(), waited.as_millis()));
            if attempt == 0 {
                self.resyncs += 1;
                if restarted {
                    self.device_resets += 1;
                }
                self.diag.push(format!(
                    "Index-Abgleich bei {cmd:?}: gesendet {index}, Antwort {seen:?}, gewartet {} ms, letzte erfolgreiche Anfrage vor {} ms{}",
                    waited.as_millis(),
                    self.last_ok.elapsed().as_millis(),
                    if restarted { " (Zähler des Geräts neu gestartet)" } else { "" }
                ));
                self.index = 0;
                let reset = protocol::build_request(Command::ResetCommandIndex, 0, &[]);
                self.handle.send_request(2, 0, 0, &reset)?;
                sleep(Duration::from_millis(5));
                let _ = self.handle.read_response(3, 0, 0, READ_LEN);
                self.index = 0;
            } else {
                bail!("{cmd:?}: keine passende Antwort (Index {index}, zuletzt {seen:?})");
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

    /// Effect parameters: (key, value) pairs, sent in small batches.
    pub fn set_effects(&mut self, entries: &[(u32, i32)]) -> Result<()> {
        for chunk in entries.chunks(12) {
            let mut body = Vec::with_capacity(chunk.len() * 8);
            for (k, v) in chunk {
                body.extend_from_slice(&k.to_le_bytes());
                body.extend_from_slice(&v.to_le_bytes());
            }
            self.request(Command::SetEffectParameters, &body)?;
        }
        Ok(())
    }

    /// Position of an encoder (0 = Pitch, 1 = Gender, 2 = Reverb, 3 = Echo).
    pub fn set_encoder_value(&mut self, encoder: u8, value: i8) -> Result<()> {
        self.request(Command::SetEncoderValue(encoder), &[value as u8]).map(|_| ())
    }

    /// Assigns a channel to a fader (0..=3 = A..D).
    pub fn assign_fader(&mut self, fader: u8, channel: u8) -> Result<()> {
        self.request(Command::SetFader(fader), &[channel, 0, 0, 0]).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::counter_restarted;

    #[test]
    fn restart_signature() {
        assert!(counter_restarted(1, 7), "the observed case: sent 7, got 1");
        assert!(counter_restarted(2, 9));
        assert!(!counter_restarted(6, 7), "slow device: still the previous reply");
        assert!(!counter_restarted(195, 1), "fresh handle sees the old, larger counter");
        assert!(!counter_restarted(1, 3), "too early to tell");
        assert!(!counter_restarted(3, 9));
    }
}