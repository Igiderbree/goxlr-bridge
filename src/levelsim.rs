//! Level simulation: the four GoXLR channels Game/Chat/Music/Sample get a quiet replacement signal
//! whose level follows the Wave Link meter, so that the LED bars can "jump" like on the original.
//!
//! This file holds the safety rules (pure and tested), the feasibility test that is run by hand,
//! and the Wave Link meter rate test. Nothing here plays anything unless the safety check passes,
//! and everything stops at once when a check fails.

use crate::app::Shared;
use crate::audio_helper::AudioHelper;
use crate::audio_out::{self, Endpoint, Player, CHANNEL_LABELS};
use crate::model::{DeviceConfig, FaderStyle};
use crate::util::{LockExt, RwLockExt};
use serde::Serialize;
use std::{
    sync::{atomic::Ordering, Arc},
    time::{Duration, Instant},
};

/// GoXLR channel names (config keys) behind the four Windows devices, in fader order.
pub const CHANNELS: [&str; 4] = ["game", "chat", "music", "sample"];
const TONE_HZ: f32 = 60.0;
/// Amplitude steps of the test (about -46 .. -14 dBFS).
const STAGES: [f32; 6] = [0.005, 0.01, 0.02, 0.05, 0.1, 0.2];

// ---------------------------------------------------------------- the device side (pure)

/// The device section as it must be written while the simulation runs: the faders sit on the four
/// simulation channels, those channels are routed NOWHERE and start at full volume.
pub fn apply(d: &mut DeviceConfig) {
    d.faders = CHANNELS.map(String::from);
    for c in CHANNELS {
        d.routing.remove(c);
        d.volumes.insert(c.into(), 255);
    }
}

/// Inputs among the four simulation channels that the configuration routes somewhere.
pub fn routed_inputs(d: &DeviceConfig) -> Vec<String> {
    CHANNELS.iter().filter(|c| d.routing.get(**c).is_some_and(|o| !o.is_empty())).map(|c| (*c).to_string()).collect()
}

// ---------------------------------------------------------------- safety (pure)

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// The configuration routes these simulation channels somewhere.
    Routed(Vec<String>),
    GoxlrNotConnected,
    /// The GoXLR reset since the check began: its routing is unknown until it is rewritten.
    GoxlrReset,
    EndpointMissing(String),
    /// A simulation device is the Windows default for this role.
    DefaultDevice { device: String, role: String },
    /// A program other than this one is playing on a simulation device.
    ForeignAudio { device: String, programs: Vec<String> },
    /// The Windows audio API could not be asked.
    CheckFailed(String),
}

impl Problem {
    pub fn message(&self) -> String {
        match self {
            Problem::Routed(c) => format!("Die Kanäle {} sind im GoXLR-Routing geroutet (müssen leer sein)", c.join(", ")),
            Problem::GoxlrNotConnected => "GoXLR ist nicht verbunden".into(),
            Problem::GoxlrReset => "Das GoXLR wurde zurückgesetzt, sein Routing ist unbekannt".into(),
            Problem::EndpointMissing(m) => m.clone(),
            Problem::DefaultDevice { device, role } => format!("`{device}` ist das Windows-Standardgerät ({role}); es darf nicht verwendet werden"),
            Problem::ForeignAudio { device, programs } => format!("Auf `{device}` gibt ein anderes Programm Audio aus: {}", programs.join(", ")),
            Problem::CheckFailed(e) => format!("Sicherheitsprüfung fehlgeschlagen: {e}"),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SafetyInput {
    pub routed: Vec<String>,
    pub goxlr_connected: bool,
    pub goxlr_reset: bool,
    pub endpoint_error: Option<String>,
    /// (device name, role) pairs for simulation devices that are a Windows default.
    pub defaults: Vec<(String, String)>,
    /// (device name, program names) for foreign active sessions on simulation devices.
    pub foreign: Vec<(String, Vec<String>)>,
    pub check_error: Option<String>,
}

/// Every rule that forbids playing right now; empty = safe.
pub fn evaluate(i: &SafetyInput) -> Vec<Problem> {
    let mut p = Vec::new();
    if !i.routed.is_empty() {
        p.push(Problem::Routed(i.routed.clone()));
    }
    if !i.goxlr_connected {
        p.push(Problem::GoxlrNotConnected);
    }
    if i.goxlr_reset {
        p.push(Problem::GoxlrReset);
    }
    if let Some(e) = &i.endpoint_error {
        p.push(Problem::EndpointMissing(e.clone()));
    }
    for (device, role) in &i.defaults {
        p.push(Problem::DefaultDevice { device: device.clone(), role: role.clone() });
    }
    for (device, programs) in &i.foreign {
        p.push(Problem::ForeignAudio { device: device.clone(), programs: programs.clone() });
    }
    if let Some(e) = &i.check_error {
        p.push(Problem::CheckFailed(e.clone()));
    }
    p
}

/// The Windows side of the safety check: which simulation devices are a default device, and
/// which programs play on them. Needs no bridge state.
pub fn windows_facts(endpoints: &[Endpoint; 4]) -> (Vec<(String, String)>, Vec<(String, Vec<String>)>, Option<String>) {
    let (mut defaults, mut foreign, mut error) = (Vec::new(), Vec::new(), None);
    match audio_out::default_render_ids() {
        Ok(ids) => {
            for e in endpoints {
                for (role, id) in &ids {
                    if *id == e.id {
                        defaults.push((e.name.clone(), (*role).to_string()));
                    }
                }
            }
        }
        Err(e) => error = Some(format!("{e:#}")),
    }
    for e in endpoints {
        match audio_out::foreign_sessions(&e.id) {
            Ok(sessions) => {
                let programs: Vec<String> =
                    sessions.iter().filter(|s| s.active).map(|s| crate::guard::process_name(s.pid).unwrap_or_else(|| format!("PID {}", s.pid))).collect();
                if !programs.is_empty() {
                    foreign.push((e.name.clone(), programs));
                }
            }
            Err(e2) => error = Some(format!("{}: {e2:#}", e.name)),
        }
    }
    (defaults, foreign, error)
}

/// Gathers the live facts; the Windows part (asked from the audio helper) only when `with_windows`.
fn gather(shared: &Shared, helper: &mut AudioHelper, resets_at_start: u64, with_windows: bool) -> SafetyInput {
    let mut i = SafetyInput {
        routed: routed_inputs(&crate::belegung::expand(&shared.config.read_ok().device)),
        goxlr_connected: shared.goxlr_connected.load(Ordering::Relaxed),
        goxlr_reset: shared.goxlr_resets.load(Ordering::Relaxed) != resets_at_start,
        ..SafetyInput::default()
    };
    if with_windows {
        match helper.facts() {
            Ok(f) => {
                i.endpoint_error = f.endpoint_error;
                i.defaults = f.defaults;
                i.foreign = f.foreign;
                i.check_error = f.check_error;
            }
            Err(e) => i.check_error = Some(format!("{e:#}")),
        }
    }
    i
}
/// Read-only report for `levelsim-check`: what the safety rules see on this machine right now.
pub fn check_report() -> Result<String, String> {
    let all = audio_out::render_endpoints().map_err(|e| format!("{e:#}"))?;
    let eps = audio_out::pick_channel_endpoints(&all).map_err(|e| format!("{e:#}"))?;
    let mut out = String::new();
    for e in &eps {
        let peak = audio_out::peak(&e.id).unwrap_or(-1.0);
        let sessions = audio_out::foreign_sessions(&e.id).map(|s| s.len()).unwrap_or(0);
        out.push_str(&format!("{:<34} Peak {:.3}, fremde Sitzungen {}\n", e.name, peak, sessions));
    }
    let (defaults, foreign, error) = windows_facts(&eps);
    out.push_str(&format!("Standardgerät-Treffer: {}\n", if defaults.is_empty() { "keine".into() } else { format!("{defaults:?}") }));
    out.push_str(&format!("Aktives fremdes Audio: {}\n", if foreign.is_empty() { "keins".into() } else { format!("{foreign:?}") }));
    if let Some(e) = error {
        out.push_str(&format!("Prüfung meldet Fehler: {e}\n"));
    }
    Ok(out)
}
// ---------------------------------------------------------------- status for API / CLI

#[derive(Debug, Clone, Default, Serialize)]
pub struct LevelSimStatus {
    pub running: bool,
    pub step: String,
    pub problems: Vec<String>,
    pub result: Option<String>,
    pub log: Vec<String>,
}

fn note(shared: &Shared, line: impl Into<String>) {
    let line = line.into();
    shared.add_log(crate::engine::LogLevel::Info, format!("Pegelsimulation: {line}"));
    let mut s = shared.levelsim.lock_ok();
    s.step = line.clone();
    s.log.push(line);
}

fn fail(shared: &Shared, problems: &[Problem]) -> String {
    let msgs: Vec<String> = problems.iter().map(Problem::message).collect();
    shared.add_log(crate::engine::LogLevel::Error, format!("Pegelsimulation gestoppt: {}", msgs.join("; ")));
    shared.levelsim.lock_ok().problems = msgs.clone();
    msgs.join("; ")
}

/// Sets the device and LED state of the test and undoes it again, whatever happens.
struct Cleanup(Arc<Shared>);

impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = self.0.tx.send(crate::adapters::Msg::LevelSim { active: false, hold: false, style: None });
    }
}

// ---------------------------------------------------------------- the feasibility test

/// Starts the feasibility test on its own thread (refused while one runs).
pub fn start_test(shared: Arc<Shared>, style: FaderStyle, max_amplitude: f32) -> Result<(), String> {
    {
        let mut s = shared.levelsim.lock_ok();
        if s.running {
            return Err("Ein Test läuft bereits".into());
        }
        if shared.config.read_ok().display.level_sim {
            return Err("Die Pegelanzeige über Ersatzsignal ist eingeschaltet; für den Test bitte zuerst ausschalten".into());
        }
        *s = LevelSimStatus { running: true, step: "Vorbereitung".into(), ..LevelSimStatus::default() };
    }
    std::thread::Builder::new()
        .name("levelsim-test".into())
        .spawn(move || {
            let r = run_test(&shared, style, max_amplitude.clamp(0.005, 0.2));
            let mut s = shared.levelsim.lock_ok();
            s.running = false;
            match r {
                Ok(text) => s.result = Some(text),
                Err(e) => s.result = Some(format!("ABGEBROCHEN: {e}")),
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn run_test(shared: &Arc<Shared>, style: FaderStyle, max_amp: f32) -> Result<String, String> {
    note(shared, "Audio-Hilfsprozess starten");
    // dropping the helper (any return below) closes its stdin: every tone stops
    let mut helper = AudioHelper::spawn().map_err(|e| format!("{e:#}"))?;
    let h = &mut helper;
    let resets0 = shared.goxlr_resets.load(Ordering::Relaxed);

    note(shared, "Sicherheitsprüfung vor dem Start");
    let pre = evaluate(&gather(shared, h, resets0, true));
    if !pre.is_empty() {
        return Err(fail(shared, &pre));
    }

    note(shared, format!("GoXLR vorbereiten: Fader 1-4 auf Game, Chat, Music, Sample; diese Kanäle werden nirgendwohin geroutet; LED-Stil {style:?}; höchste Amplitude {max_amp} ({:.0} dBFS)", 20.0 * max_amp.log10()));
    let _cleanup = Cleanup(shared.clone());
    let applies0 = shared.device_applies.load(Ordering::Relaxed);
    let _ = shared.tx.send(crate::adapters::Msg::LevelSim { active: true, hold: true, style: Some(style) });
    let t0 = Instant::now();
    while shared.device_applies.load(Ordering::Relaxed) == applies0 {
        if t0.elapsed() > Duration::from_secs(10) {
            return Err(fail(shared, &[Problem::CheckFailed("das GoXLR hat die Konfiguration nicht bestätigt".into())]));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(1500));
    let post = evaluate(&gather(shared, h, resets0, true));
    if !post.is_empty() {
        return Err(fail(shared, &post));
    }
    note(shared, "Routing von Game, Chat, Music, Sample ist leer (geprüft), GoXLR bestätigt, kein Standardgerät, kein fremdes Audio");

    let mut summary = Vec::new();
    for (i, label) in CHANNEL_LABELS.iter().enumerate() {
        note(shared, format!("Kanal {label} (Fader {}): Stufen, beobachte die LED-Leiste von Fader {}", i + 1, i + 1));
        h.start(i).map_err(|e| format!("{e:#}"))?;
        let mut peak_seen = 0f32;
        for amp in STAGES.into_iter().filter(|a| *a <= max_amp + 1e-6) {
            h.set_amplitude(i, amp).map_err(|e| format!("{e:#}"))?;
            note(shared, format!("{label}: Amplitude {amp} ({:.0} dBFS)", 20.0 * amp.log10()));
            watch(shared, h, resets0, Duration::from_millis(800), |h| {
                peak_seen = peak_seen.max(h.peak(i).unwrap_or(0.0));
            })?;
        }
        h.set_amplitude(i, 0.0).map_err(|e| format!("{e:#}"))?;
        watch(shared, h, resets0, Duration::from_millis(500), |_| {})?;
        let sweep_amp = 0.1f32.min(max_amp);
        note(shared, format!("{label}: Fader fährt bei konstantem Signal (Amplitude {sweep_amp}) von 100 % auf 0 % und zurück"));
        h.set_amplitude(i, sweep_amp).map_err(|e| format!("{e:#}"))?;
        let sweep_start = Instant::now();
        let mut last_step = Instant::now() - Duration::from_secs(1);
        while sweep_start.elapsed() < Duration::from_millis(5200) {
            watch(shared, h, resets0, Duration::from_millis(40), |_| {})?;
            if last_step.elapsed() >= Duration::from_millis(80) {
                last_step = Instant::now();
                let t = sweep_start.elapsed().as_secs_f32();
                let p = if t < 2.4 { 1.0 - t / 2.4 } else if t < 2.8 { 0.0 } else { ((t - 2.8) / 2.4).min(1.0) };
                let _ = shared.tx.send(crate::adapters::Msg::TestFader { slot: i, value: (p * 255.0).round() as u8 });
            }
        }
        let _ = shared.tx.send(crate::adapters::Msg::TestFader { slot: i, value: 255 });
        h.set_amplitude(i, 0.0).map_err(|e| format!("{e:#}"))?;
        watch(shared, h, resets0, Duration::from_millis(400), |_| {})?;
        h.stop(i).map_err(|e| format!("{e:#}"))?;
        summary.push(format!("{label}: Windows-Endpunkt meldete höchstens {peak_seen:.3}"));
    }
    let _ = h.stop_all();
    note(shared, "Test beendet, Konfiguration wird wiederhergestellt");
    Ok(format!("Test beendet. {}", summary.join("; ")))
}

/// Waits `d` while checking the cheap facts every 40 ms and the Windows facts every second;
/// the first problem silences every tone and ends the wait with an error.
fn watch(shared: &Arc<Shared>, h: &mut AudioHelper, resets0: u64, d: Duration, mut each: impl FnMut(&mut AudioHelper)) -> Result<(), String> {
    let end = Instant::now() + d;
    let mut last_windows = Instant::now();
    loop {
        each(h);
        let windows = last_windows.elapsed() >= Duration::from_secs(1);
        if windows {
            last_windows = Instant::now();
        }
        let p = evaluate(&gather(shared, h, resets0, windows));
        if !p.is_empty() {
            let _ = h.stop_all();
            return Err(fail(shared, &p));
        }
        let now = Instant::now();
        if now >= end {
            return Ok(());
        }
        std::thread::sleep((end - now).min(Duration::from_millis(40)));
    }
}
// ---------------------------------------------------------------- live operation

/// What the live level simulation is doing (snapshot field `levelsim`, Übersicht).
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct LiveStatus {
    pub enabled: bool,
    pub playing: bool,
    pub problems: Vec<String>,
}

/// After a GoXLR reset its routing is unknown until the bridge has written the device section
/// again. Pure, so it can be tested.
#[derive(Debug, Default)]
pub struct ResetGate {
    resets_seen: u64,
    /// `device_applies` at the moment the reset was noticed; open again once it moved on.
    applies_at_reset: Option<u64>,
}

impl ResetGate {
    pub fn new(resets: u64) -> ResetGate {
        ResetGate { resets_seen: resets, applies_at_reset: None }
    }

    /// True while a reset has not been answered by a new write of the device section.
    pub fn blocked(&mut self, resets: u64, applies: u64) -> bool {
        if resets != self.resets_seen {
            self.resets_seen = resets;
            self.applies_at_reset = Some(applies);
        }
        match self.applies_at_reset {
            Some(a) if a == applies => true,
            _ => {
                self.applies_at_reset = None;
                false
            }
        }
    }
}

fn set_live(shared: &Shared, status: LiveStatus) {
    let changed = {
        let mut s = shared.levelsim_live.lock_ok();
        let changed = *s != status;
        *s = status;
        changed
    };
    if changed {
        let _ = shared.tx.send(crate::adapters::Msg::Republish);
    }
}

/// The live runner (own thread): receives the amplitudes from the core (`None` = off), keeps the
/// audio helper and the four tones, and checks the safety rules all the time: the cheap ones every
/// 100 ms, the Windows ones every second. Any problem silences every tone at once.
pub fn run_live(shared: Arc<Shared>, rx: std::sync::mpsc::Receiver<Option<[f32; 4]>>) {
    use std::sync::mpsc::RecvTimeoutError;
    let mut want: Option<[f32; 4]> = None;
    let mut helper: Option<AudioHelper> = None;
    let mut playing = false;
    let mut sent = [f32::NAN; 4];
    let mut windows = SafetyInput::default();
    let mut last_windows: Option<Instant> = None;
    let mut retry_at: Option<Instant> = None;
    let mut gate = ResetGate::new(shared.goxlr_resets.load(Ordering::Relaxed));
    let mut reported: Vec<String> = Vec::new();
    // right after the start the GoXLR connects a moment later: stay silent, but do not warn about it
    let started = Instant::now();
    loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(v) => {
                want = v;
                while let Ok(v) = rx.try_recv() {
                    want = v;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        // GoXLR dark (standby, shutdown, lock): no replacement signal either
        let Some(amps) = want.filter(|_| !shared.power.is_dark()) else {
            if helper.take().is_some() {
                shared.add_log(crate::engine::LogLevel::Info, "Pegelanzeige über Ersatzsignal: aus".into());
            }
            playing = false;
            reported.clear();
            last_windows = None;
            set_live(&shared, LiveStatus::default());
            continue;
        };
        let problems = (|| -> Vec<Problem> {
            if helper.is_none() {
                if retry_at.is_some_and(|t| Instant::now() < t) {
                    return vec![Problem::CheckFailed("Audio-Hilfsprozess wird neu gestartet".into())];
                }
                match AudioHelper::spawn() {
                    Ok(h) => helper = Some(h),
                    Err(e) => {
                        retry_at = Some(Instant::now() + Duration::from_secs(5));
                        return vec![Problem::CheckFailed(format!("{e:#}"))];
                    }
                }
            }
            let h = helper.as_mut().unwrap();
            if last_windows.is_none_or(|t| t.elapsed() >= Duration::from_secs(1)) {
                last_windows = Some(Instant::now());
                windows = SafetyInput::default();
                match h.facts() {
                    Ok(f) => {
                        windows.endpoint_error = f.endpoint_error;
                        windows.defaults = f.defaults;
                        windows.foreign = f.foreign;
                        windows.check_error = f.check_error;
                    }
                    Err(e) => {
                        helper = None;
                        retry_at = Some(Instant::now() + Duration::from_secs(5));
                        return vec![Problem::CheckFailed(format!("{e:#}"))];
                    }
                }
            }
            let input = SafetyInput {
                routed: routed_inputs(&crate::belegung::expand(&shared.config.read_ok().device)),
                goxlr_connected: shared.goxlr_connected.load(Ordering::Relaxed),
                goxlr_reset: gate.blocked(shared.goxlr_resets.load(Ordering::Relaxed), shared.device_applies.load(Ordering::Relaxed)),
                ..windows.clone()
            };
            evaluate(&input)
        })();

        if !problems.is_empty() {
            if playing {
                if let Some(h) = helper.as_mut() {
                    if h.stop_all().is_err() {
                        helper = None; // dropping it closes stdin: the helper silences itself
                    }
                }
                playing = false;
                sent = [f32::NAN; 4];
            }
            let msgs: Vec<String> = problems.iter().map(Problem::message).collect();
            let startup = started.elapsed() < Duration::from_secs(10) && problems.iter().all(|p| *p == Problem::GoxlrNotConnected);
            if msgs != reported && !startup {
                shared.add_log(crate::engine::LogLevel::Warn, format!("Pegelanzeige über Ersatzsignal angehalten: {}", msgs.join("; ")));
                reported = msgs.clone();
            }
            set_live(&shared, LiveStatus { enabled: true, playing: false, problems: msgs });
            continue;
        }

        let h = helper.as_mut().unwrap();
        let mut result: anyhow::Result<()> = Ok(());
        if !playing {
            result = (0..4).try_for_each(|i| h.start(i));
            if result.is_ok() {
                playing = true;
                sent = [f32::NAN; 4];
                shared.add_log(crate::engine::LogLevel::Info, "Pegelanzeige über Ersatzsignal läuft (Game, Chat, Music, Sample; nirgendwohin geroutet)".into());
                reported.clear();
            }
        }
        if result.is_ok() {
            for i in 0..4 {
                if (sent[i] - amps[i]).abs() > 0.0001 || sent[i].is_nan() {
                    if let Err(e) = h.set_amplitude(i, amps[i]) {
                        result = Err(e);
                        break;
                    }
                    sent[i] = amps[i];
                }
            }
        }
        match result {
            Ok(()) => set_live(&shared, LiveStatus { enabled: true, playing: true, problems: Vec::new() }),
            Err(e) => {
                helper = None;
                playing = false;
                retry_at = Some(Instant::now() + Duration::from_secs(5));
                let msg = format!("Audio-Hilfsprozess: {e:#}");
                shared.add_log(crate::engine::LogLevel::Warn, format!("Pegelanzeige über Ersatzsignal angehalten: {msg}"));
                set_live(&shared, LiveStatus { enabled: true, playing: false, problems: vec![msg] });
            }
        }
    }
}

// ---------------------------------------------------------------- Wave Link meter rate

/// Measures how often Wave Link sends `levelMeterChanged` for a channel while a quiet tone runs
/// into that channel's Windows device (CLI `levelsim-rate`). Refuses to play if the channel is
/// audible in any mix.
pub fn meter_rate_test(channel_name: &str, device_name: &str, seconds: u64) -> Result<String, String> {
    use crate::wavelink::Client;
    use serde_json::{json, Value};
    let mut c = Client::connect().map_err(|e| format!("{e:#}"))?;
    let channels = c.call("getChannels", Value::Null).map_err(|e| format!("{e:#}"))?;
    let ch = channels["channels"].as_array().into_iter().flatten().find(|x| x["name"] == channel_name).ok_or("Kanal nicht gefunden")?.clone();
    if ch["isMuted"] == false {
        for cell in ch["mixes"].as_array().into_iter().flatten() {
            if cell["isMuted"] == false && cell["level"].as_f64().unwrap_or(0.0) > 0.0 {
                return Err(format!("`{channel_name}` ist in einem Mix hörbar (Zelle {}): das Testsignal würde man hören", cell["id"]));
            }
        }
    }
    let all = audio_out::render_endpoints().map_err(|e| format!("{e:#}"))?;
    let ep = all.iter().find(|e| e.active && e.name == device_name).ok_or("Windows-Gerät nicht gefunden")?.clone();
    let id = ch["id"].clone();
    let sub = |on: bool| json!({ "levelMeterChanged": { "id": id, "isEnabled": on, "type": "channel" } });
    c.call("setSubscription", sub(true)).map_err(|e| format!("{e:#}"))?;
    c.set_read_timeout(Duration::from_millis(50)).map_err(|e| format!("{e:#}"))?;
    let player = Player::start(&ep, TONE_HZ).map_err(|e| format!("{e:#}"))?;
    // first half: amplitude steps (messages only when the value changes), second half: constant
    // 4 Hz modulation (the fastest Wave Link will report)
    let (mut steady, mut busy) = (Vec::<Instant>::new(), Vec::<Instant>::new());
    let mut max_level = 0f64;
    let start = Instant::now();
    let total = Duration::from_secs(seconds);
    let mut stage = usize::MAX;
    while start.elapsed() < total {
        let el = start.elapsed();
        let modulated = el >= total / 2;
        if modulated {
            let t = (el - total / 2).as_secs_f32();
            player.set_amplitude(0.055 + 0.045 * (std::f32::consts::TAU * 4.0 * t).sin());
        } else {
            let s = ((el.as_secs_f32() / (seconds as f32 / 2.0)) * STAGES.len() as f32) as usize;
            if s.min(STAGES.len() - 1) != stage {
                stage = s.min(STAGES.len() - 1);
                player.set_amplitude(STAGES[stage] * 0.5);
            }
        }
        if let Ok(Some(m)) = c.read_json() {
            if m["method"] == "levelMeterChanged" {
                for e in m["params"]["channels"].as_array().into_iter().flatten().filter(|e| e["id"] == id) {
                    (if modulated { &mut busy } else { &mut steady }).push(Instant::now());
                    max_level = max_level.max(e["levelLeftPercentage"].as_f64().unwrap_or(0.0)).max(e["levelRightPercentage"].as_f64().unwrap_or(0.0));
                }
            }
        }
    }
    player.set_amplitude(0.0);
    let _ = player.stop();
    let _ = c.call("setSubscription", sub(false));
    let describe = |label: &str, s: &[Instant], secs: f64| {
        if s.len() < 2 {
            return format!("{label}: {} Nachrichten", s.len());
        }
        let gaps: Vec<f64> = s.windows(2).map(|w| w[1].duration_since(w[0]).as_secs_f64() * 1000.0).collect();
        let mean = gaps.iter().sum::<f64>() / gaps.len() as f64;
        let (min, max) = gaps.iter().fold((f64::MAX, 0f64), |(a, b), g| (a.min(*g), b.max(*g)));
        format!("{label}: {} Nachrichten = {:.1} pro Sekunde, Abstand im Mittel {mean:.0} ms (min {min:.0}, max {max:.0})", s.len(), s.len() as f64 / secs)
    };
    let half = seconds as f64 / 2.0;
    Ok(format!("{}\n{}\nhöchster Pegel {max_level:.3}", describe("Stufen", &steady, half), describe("Dauernd moduliert", &busy, half)))
}
#[cfg(test)]
mod tests {
    use super::*;

    fn safe() -> SafetyInput {
        SafetyInput { goxlr_connected: true, ..SafetyInput::default() }
    }

    #[test]
    fn a_clean_situation_is_safe() {
        assert!(evaluate(&safe()).is_empty());
    }

    #[test]
    fn every_rule_stops_the_simulation() {
        let mut i = safe();
        i.routed = vec!["chat".into()];
        assert!(matches!(evaluate(&i)[0], Problem::Routed(_)));
        assert!(evaluate(&SafetyInput { goxlr_connected: false, ..safe() }).contains(&Problem::GoxlrNotConnected));
        assert!(evaluate(&SafetyInput { goxlr_reset: true, ..safe() }).contains(&Problem::GoxlrReset));
        assert!(!evaluate(&SafetyInput { endpoint_error: Some("fehlt".into()), ..safe() }).is_empty());
        assert!(!evaluate(&SafetyInput { defaults: vec![("Game".into(), "Standard".into())], ..safe() }).is_empty());
        assert!(!evaluate(&SafetyInput { foreign: vec![("Chat".into(), vec!["discord.exe".into()])], ..safe() }).is_empty());
        assert!(!evaluate(&SafetyInput { check_error: Some("COM".into()), ..safe() }).is_empty(), "a failed check is not a pass");
    }

    #[test]
    fn problems_are_explained_in_german() {
        let m = Problem::DefaultDevice { device: "Game (2- TC-HELICON GoXLR)".into(), role: "Standard".into() }.message();
        assert!(m.contains("Standardgerät") && m.contains("Game"));
        assert!(Problem::ForeignAudio { device: "Chat".into(), programs: vec!["discord.exe".into()] }.message().contains("discord.exe"));
        assert!(Problem::Routed(vec!["game".into(), "chat".into()]).message().contains("game, chat"));
    }

    #[test]
    fn the_device_section_for_the_simulation_routes_nothing_and_puts_the_faders_on_the_four_channels() {
        let mut d = crate::belegung::expand(&DeviceConfig::default());
        d.routing.insert("game".into(), vec!["headphones".into()]);
        d.routing.insert("sample".into(), vec![]);
        d.volumes.insert("music".into(), 10);
        assert_eq!(routed_inputs(&d), vec!["game".to_string()], "an empty list is not routed");
        apply(&mut d);
        assert_eq!(d.faders, ["game", "chat", "music", "sample"].map(String::from));
        assert!(routed_inputs(&d).is_empty());
        assert!(!d.routing.contains_key("game"));
        assert!(CHANNELS.iter().all(|c| d.volumes[*c] == 255));
        assert!(d.routing.contains_key("mic") && d.routing.contains_key("system"), "other routing is untouched");
        let cfg = crate::config::resolve(&d).expect("the result must be a valid device section");
        assert_eq!(cfg.faders.len(), 4);
    }

    #[test]
    fn after_a_reset_the_gate_stays_closed_until_the_device_section_was_written_again() {
        let mut g = ResetGate::new(3);
        assert!(!g.blocked(3, 10), "no reset, open");
        assert!(g.blocked(4, 10), "reset noticed");
        assert!(g.blocked(4, 10), "still no new write");
        assert!(!g.blocked(4, 11), "written again: open");
        assert!(!g.blocked(4, 11));
        assert!(g.blocked(5, 11), "the next reset closes it again");
    }
}