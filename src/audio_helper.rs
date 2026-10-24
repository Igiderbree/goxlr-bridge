//! Windows audio (WASAPI) in a child process of its own.
//!
//! Inside the bridge process the endpoint enumeration hung for good (the driver DLL that talks to
//! the GoXLR lives in the same process), while the same calls from a separate process answer at
//! once. So the bridge starts `goxlr-bridge audio-helper` and talks to it with one JSON line per
//! request and one JSON line per answer over stdin/stdout. When the bridge goes away, stdin closes
//! and the helper silences every tone and exits: no replacement signal can outlive the bridge.

use crate::audio_out::{self, Endpoint, Player, CHANNEL_LABELS};
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::mpsc,
    time::Duration,
};

const TONE_HZ: f32 = 60.0;
/// An answer that takes longer than this counts as a hung helper (it is killed and restarted).
const ANSWER_TIMEOUT: Duration = Duration::from_secs(6);

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Facts {
    /// Names of the four channel devices in fader order (empty when not found).
    pub endpoints: Vec<String>,
    pub endpoint_error: Option<String>,
    /// (device, role) for channel devices that are a Windows default device.
    pub defaults: Vec<(String, String)>,
    /// (device, programs) for other programs playing on a channel device.
    pub foreign: Vec<(String, Vec<String>)>,
    pub check_error: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
enum Request {
    Facts,
    Start { fader: usize },
    Amp { fader: usize, a: f32 },
    Stop { fader: usize },
    Peak { fader: usize },
    StopAll,
}

// ---------------------------------------------------------------- child side

/// `audio-helper`: answers requests from stdin until it closes, then silences everything.
pub fn serve() -> Result<()> {
    let mut players: [Option<Player>; 4] = Default::default();
    let mut endpoints: Option<[Endpoint; 4]> = None;
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let answer = match serde_json::from_str::<Request>(&line) {
            Ok(req) => handle(req, &mut players, &mut endpoints).unwrap_or_else(|e| json!({ "ok": false, "error": format!("{e:#}") })),
            Err(e) => json!({ "ok": false, "error": format!("unbekannte Anfrage: {e}") }),
        };
        if writeln!(out, "{answer}").and_then(|_| out.flush()).is_err() {
            break;
        }
    }
    for p in players.iter_mut() {
        if let Some(p) = p.take() {
            let _ = p.stop();
        }
    }
    Ok(())
}

fn channel_endpoints(cache: &mut Option<[Endpoint; 4]>) -> Result<[Endpoint; 4]> {
    if let Some(e) = cache {
        return Ok(e.clone());
    }
    let all = audio_out::render_endpoints()?;
    let e = audio_out::pick_channel_endpoints(&all)?;
    *cache = Some(e.clone());
    Ok(e)
}

fn handle(req: Request, players: &mut [Option<Player>; 4], cache: &mut Option<[Endpoint; 4]>) -> Result<Value> {
    let check = |f: usize| if f < 4 { Ok(()) } else { Err(anyhow!("fader {f} gibt es nicht")) };
    Ok(match req {
        Request::Facts => {
            *cache = None; // devices can come and go: look again on every check
            let facts = match channel_endpoints(cache) {
                Ok(eps) => {
                    let (defaults, foreign, check_error) = crate::levelsim::windows_facts(&eps);
                    Facts { endpoints: eps.iter().map(|e| e.name.clone()).collect(), endpoint_error: None, defaults, foreign, check_error }
                }
                Err(e) => Facts { endpoint_error: Some(format!("{e:#}")), ..Facts::default() },
            };
            json!({ "ok": true, "facts": facts })
        }
        Request::Start { fader } => {
            check(fader)?;
            if players[fader].is_none() {
                let eps = channel_endpoints(cache)?;
                players[fader] = Some(Player::start(&eps[fader], TONE_HZ)?);
            }
            json!({ "ok": true })
        }
        Request::Amp { fader, a } => {
            check(fader)?;
            match &players[fader] {
                Some(p) => p.set_amplitude(a),
                None => bail!("Ton für {} läuft nicht", CHANNEL_LABELS[fader]),
            }
            json!({ "ok": true })
        }
        Request::Stop { fader } => {
            check(fader)?;
            if let Some(p) = players[fader].take() {
                p.stop()?;
            }
            json!({ "ok": true })
        }
        Request::StopAll => {
            for p in players.iter_mut() {
                if let Some(p) = p.take() {
                    let _ = p.stop();
                }
            }
            json!({ "ok": true })
        }
        Request::Peak { fader } => {
            check(fader)?;
            let eps = channel_endpoints(cache)?;
            json!({ "ok": true, "peak": audio_out::peak(&eps[fader].id)? })
        }
    })
}

// ---------------------------------------------------------------- bridge side

/// The bridge's handle on the helper. Dropping it closes stdin, which silences and ends the helper.
pub struct AudioHelper {
    child: Child,
    stdin: Option<ChildStdin>,
    answers: mpsc::Receiver<String>,
}

impl AudioHelper {
    pub fn spawn() -> Result<AudioHelper> {
        let exe = std::env::current_exe().context("cannot determine the executable path")?;
        let mut cmd = Command::new(exe);
        cmd.arg("audio-helper").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd.spawn().context("Audio-Hilfsprozess startet nicht")?;
        let stdin = child.stdin.take();
        let stdout: ChildStdout = child.stdout.take().ok_or_else(|| anyhow!("no stdout"))?;
        let (tx, answers) = mpsc::channel();
        std::thread::Builder::new().name("audio-helper-reader".into()).spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        })?;
        Ok(AudioHelper { child, stdin, answers })
    }

    fn call(&mut self, req: Value) -> Result<Value> {
        let stdin = self.stdin.as_mut().ok_or_else(|| anyhow!("Audio-Hilfsprozess ist beendet"))?;
        writeln!(stdin, "{req}").and_then(|_| stdin.flush()).context("Audio-Hilfsprozess antwortet nicht")?;
        let line = self.answers.recv_timeout(ANSWER_TIMEOUT).map_err(|_| {
            let _ = self.child.kill();
            anyhow!("Audio-Hilfsprozess hängt (keine Antwort in {} s), beendet", ANSWER_TIMEOUT.as_secs())
        })?;
        let v: Value = serde_json::from_str(&line).with_context(|| format!("Antwort nicht lesbar: {line}"))?;
        if v["ok"] != true {
            bail!("{}", v["error"].as_str().unwrap_or("unbekannter Fehler"));
        }
        Ok(v)
    }

    pub fn facts(&mut self) -> Result<Facts> {
        let v = self.call(json!({ "cmd": "facts" }))?;
        Ok(serde_json::from_value(v["facts"].clone())?)
    }

    pub fn start(&mut self, fader: usize) -> Result<()> {
        self.call(json!({ "cmd": "start", "fader": fader })).map(|_| ())
    }

    pub fn set_amplitude(&mut self, fader: usize, a: f32) -> Result<()> {
        self.call(json!({ "cmd": "amp", "fader": fader, "a": a })).map(|_| ())
    }

    pub fn stop(&mut self, fader: usize) -> Result<()> {
        self.call(json!({ "cmd": "stop", "fader": fader })).map(|_| ())
    }

    pub fn stop_all(&mut self) -> Result<()> {
        self.call(json!({ "cmd": "stop_all" })).map(|_| ())
    }

    pub fn peak(&mut self, fader: usize) -> Result<f32> {
        Ok(self.call(json!({ "cmd": "peak", "fader": fader }))?["peak"].as_f64().unwrap_or(0.0) as f32)
    }
}

impl Drop for AudioHelper {
    fn drop(&mut self) {
        // closing stdin makes the helper fade out and exit; kill it if it does not within a moment
        self.stdin.take();
        for _ in 0..20 {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_parse_from_the_wire_format() {
        assert!(matches!(serde_json::from_str::<Request>(r#"{"cmd":"facts"}"#).unwrap(), Request::Facts));
        assert!(matches!(serde_json::from_str::<Request>(r#"{"cmd":"amp","fader":2,"a":0.1}"#).unwrap(), Request::Amp { fader: 2, .. }));
        assert!(matches!(serde_json::from_str::<Request>(r#"{"cmd":"stop_all"}"#).unwrap(), Request::StopAll));
        assert!(serde_json::from_str::<Request>(r#"{"cmd":"format_disk"}"#).is_err(), "nothing but the known requests");
    }

    #[test]
    fn a_fader_outside_1_to_4_is_refused_without_touching_audio() {
        let mut players: [Option<Player>; 4] = Default::default();
        let mut cache = None;
        for req in [Request::Start { fader: 4 }, Request::Amp { fader: 9, a: 0.1 }, Request::Stop { fader: 4 }, Request::Peak { fader: 4 }] {
            assert!(handle(req, &mut players, &mut cache).is_err());
        }
        assert!(handle(Request::Amp { fader: 0, a: 0.1 }, &mut players, &mut cache).is_err(), "no amplitude without a running tone");
    }
}
