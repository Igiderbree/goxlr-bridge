//! Pure core logic: state store + event handling + action registry dispatch.
//!
//! The engine never touches devices, sockets or the clock: events and the current time go in,
//! `Effect`s come out. Adapters (GoXLR, Wave Link, API) translate. This keeps the fader/echo/touch
//! behaviour unit-testable with plain data (the "mocks" are the events and the effects).

use crate::faderled::{self, FaderLedView};
use crate::model::{Action, Config, DeviceConfig, FaderLed, FaderStyle, Group, LedMode, LedSource, LightElement, Lighting, MeterTune, ModeArg, MonitorMode, MuteMode, OffStyle, Phase, Slot, Source, Target, TargetOp, TargetSel, SLOTS};
use crate::targets::{self, MuteState, Resolved};
use serde::Serialize;
use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    time::{Duration, Instant},
};

// ------------------------------------------------------------ Wave Link model

#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize, Default)]
pub struct MCell {
    pub id: String,
    pub level: f32,
    pub muted: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize, Default)]
pub struct MChannel {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub level: f32,
    pub muted: bool,
    pub mixes: Vec<MCell>,
}

#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize, Default)]
pub struct MMix {
    pub id: String,
    pub name: String,
    pub level: f32,
    pub muted: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize, Default)]
pub struct Matrix {
    pub channels: Vec<MChannel>,
    pub mixes: Vec<MMix>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CellPatch {
    pub id: String,
    pub level: Option<f32>,
    pub muted: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChannelPatch {
    pub id: String,
    pub name: Option<String>,
    pub level: Option<f32>,
    pub muted: Option<bool>,
    pub mixes: Vec<CellPatch>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct MixPatch {
    pub id: String,
    pub name: Option<String>,
    pub level: Option<f32>,
    pub muted: Option<bool>,
}

impl Matrix {
    pub fn level(&self, t: &Target) -> Option<f32> {
        match t {
            Target::Cell { channel, mix } => self.channels.iter().find(|c| c.id == *channel)?.mixes.iter().find(|m| m.id == *mix).map(|m| m.level),
            Target::Channel { channel } => self.channels.iter().find(|c| c.id == *channel).map(|c| c.level),
            Target::Mix { mix } => self.mixes.iter().find(|m| m.id == *mix).map(|m| m.level),
        }
    }

    pub fn muted(&self, t: &Target) -> Option<bool> {
        match t {
            Target::Cell { channel, mix } => self.channels.iter().find(|c| c.id == *channel)?.mixes.iter().find(|m| m.id == *mix).map(|m| m.muted),
            Target::Channel { channel } => self.channels.iter().find(|c| c.id == *channel).map(|c| c.muted),
            Target::Mix { mix } => self.mixes.iter().find(|m| m.id == *mix).map(|m| m.muted),
        }
    }

    pub fn set_level(&mut self, t: &Target, level: f32) {
        match t {
            Target::Cell { channel, mix } => {
                if let Some(m) = self.channels.iter_mut().find(|c| c.id == *channel).and_then(|c| c.mixes.iter_mut().find(|m| m.id == *mix)) {
                    m.level = level;
                }
            }
            Target::Channel { channel } => {
                if let Some(c) = self.channels.iter_mut().find(|c| c.id == *channel) {
                    c.level = level;
                }
            }
            Target::Mix { mix } => {
                if let Some(m) = self.mixes.iter_mut().find(|m| m.id == *mix) {
                    m.level = level;
                }
            }
        }
    }

    pub fn set_muted(&mut self, t: &Target, muted: bool) {
        match t {
            Target::Cell { channel, mix } => {
                if let Some(m) = self.channels.iter_mut().find(|c| c.id == *channel).and_then(|c| c.mixes.iter_mut().find(|m| m.id == *mix)) {
                    m.muted = muted;
                }
            }
            Target::Channel { channel } => {
                if let Some(c) = self.channels.iter_mut().find(|c| c.id == *channel) {
                    c.muted = muted;
                }
            }
            Target::Mix { mix } => {
                if let Some(m) = self.mixes.iter_mut().find(|m| m.id == *mix) {
                    m.muted = muted;
                }
            }
        }
    }

    pub fn channel_name(&self, id: &str) -> Option<&str> {
        self.channels.iter().find(|c| c.id == id).map(|c| c.name.as_str())
    }

    pub fn mix_name(&self, id: &str) -> Option<&str> {
        self.mixes.iter().find(|m| m.id == id).map(|m| m.name.as_str())
    }

    pub fn apply_channel(&mut self, p: &ChannelPatch) {
        let Some(c) = self.channels.iter_mut().find(|c| c.id == p.id) else { return };
        if let Some(n) = &p.name {
            c.name = n.clone();
        }
        if let Some(l) = p.level {
            c.level = l;
        }
        if let Some(m) = p.muted {
            c.muted = m;
        }
        for cp in &p.mixes {
            match c.mixes.iter_mut().find(|m| m.id == cp.id) {
                Some(cell) => {
                    cell.level = cp.level.unwrap_or(cell.level);
                    cell.muted = cp.muted.unwrap_or(cell.muted);
                }
                None => c.mixes.push(MCell { id: cp.id.clone(), level: cp.level.unwrap_or(1.0), muted: cp.muted.unwrap_or(false) }),
            }
        }
    }

    pub fn apply_mix(&mut self, p: &MixPatch) {
        let Some(m) = self.mixes.iter_mut().find(|m| m.id == p.id) else { return };
        if let Some(n) = &p.name {
            m.name = n.clone();
        }
        if let Some(l) = p.level {
            m.level = l;
        }
        if let Some(x) = p.muted {
            m.muted = x;
        }
    }
}

// ------------------------------------------------------------ events and effects

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnState {
    Connected,
    Connecting,
    Disconnected,
}

#[derive(Debug, Clone)]
pub enum ControllerEvent {
    State(ConnState),
    /// The device lost its configuration (reset / power loss); it is rewritten by the adapter.
    Reset,
    Info { firmware: String, serial: String },
    FaderMoved { slot: usize, value: u8 },
    Button { name: String, pressed: bool },
    Encoder { name: String, delta: i32 },
    MicLevel(u16),
}

/// A Wave Link level meter: `channel` (optionally in one mix, `sub`) or `mix`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MeterKey {
    pub kind: String,
    pub id: String,
    pub sub: Option<String>,
}

pub fn meter_key(t: &Target) -> MeterKey {
    match t {
        Target::Cell { channel, mix } => MeterKey { kind: "channel".into(), id: channel.clone(), sub: Some(mix.clone()) },
        Target::Channel { channel } => MeterKey { kind: "channel".into(), id: channel.clone(), sub: None },
        Target::Mix { mix } => MeterKey { kind: "mix".into(), id: mix.clone(), sub: None },
    }
}

#[derive(Debug, Clone)]
pub enum AudioEvent {
    /// Peak (max of left/right, 0..1) of subscribed meters.
    Meter(Vec<(MeterKey, f32)>),
    State(ConnState),
    Matrix(Matrix),
    Channel(ChannelPatch),
    Mix(MixPatch),
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SlotView {
    pub index: usize,
    pub name: String,
    pub color: Option<String>,
    pub muted: bool,
    /// Only filled when `display.scribble == "value"`.
    pub value_text: Option<String>,
    pub group_name: String,
    /// What the fader's LED bar shows (style and the two colours written to the device).
    pub led: FaderLedView,
}

/// Lighting of one controller button: `colour` is `#RRGGBB`; `on` = bright, otherwise dimmed;
/// `blink` = the device's flashing state ("muted everywhere" by a long press, DECISIONS D31).
///
/// Besides the buttons the list carries `Logo`, `Encoder*` and `Scribble*`, see `led::build`:
/// `colour2` is the second colour of a button (flashing) or an encoder's inactive part, `colour3`
/// an encoder's knob.
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct LedView {
    pub button: String,
    pub on: bool,
    pub colour: String,
    pub blink: bool,
    pub colour2: Option<String>,
    pub colour3: Option<String>,
}

/// "Am Gerät testen": which state the buttons show during a colour test.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LightState {
    /// What they really are.
    #[default]
    Auto,
    On,
    Off,
    Blink,
}

/// A colour test: these colours until `until`, nothing is saved.
struct LightTest {
    lighting: Lighting,
    state: LightState,
    until: Instant,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ControllerCmd {
    MotorFader { slot: usize, value: u8 },
    /// Mic channel on the GoXLR itself (option `monitoring.device_mute_on_all`).
    MicDeviceMute(bool),
    SetSlots { slots: Vec<SlotView>, leds: Vec<LedView>, brightness: u8, scribble: String },
    /// Write the device section (mic, routing, volumes, fader assignment) to the controller.
    ApplyDevice(crate::model::DeviceConfig),
    /// Mic Monitor level (0..=255) of the direct monitoring, followed live from Wave Link.
    MicMonitor(u8),
    /// Development probe: all 14 colour slots of a fader get distinct colours, in three display styles.
    LedProbe { fader: usize },
}

#[derive(Debug, Clone, PartialEq)]
pub enum AudioCmd {
    /// The set of level meters to be subscribed (the adapter diffs against what it has).
    Meters(Vec<MeterKey>),
    SetLevel { target: Target, level: f32 },
    SetMuted { target: Target, muted: bool },
    /// Drop the connection and connect again (after standby).
    Reconnect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    Controller(ControllerCmd),
    Audio(AudioCmd),
    /// Snapshot changed; frontends should be updated.
    Publish,
    Log(LogLevel, String),
    /// Persist this configuration (active group, autofilled groups).
    PersistConfig(Box<Config>),
    ReloadConfig,
    /// Replacement-signal amplitudes for faders 1-4 (None = level simulation off).
    LevelSim(Option<[f32; SLOTS]>),
}

// ------------------------------------------------------------ snapshot (API.md)

#[derive(Debug, Clone, Serialize)]
pub struct Connections {
    pub goxlr: ConnState,
    pub wavelink: ConnState,
    pub streamdeck_clients: usize,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct GoxlrInfo {
    pub firmware: String,
    pub serial: String,
    pub mic_level: Option<u16>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SlotSnapshot {
    pub index: usize,
    pub name: String,
    pub color: Option<String>,
    pub target: Option<Target>,
    pub level: Option<f32>,
    pub fader: u8,
    pub muted: bool,
    pub touched: bool,
    pub led: FaderLedView,
    /// Wave Link meter (0..1 = -60..0 dBFS) of the target, when the bridge subscribes it.
    pub meter: Option<f32>,
    /// Level display: bar fill (0..1, after gain, range and ballistics) the replacement signal
    /// currently stands for; `None` when this fader has no tone.
    pub sim_fill: Option<f32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MonitoringSnapshot {
    /// The Mic channel is muted on the GoXLR itself.
    pub device_muted: bool,
    pub mode: MonitorMode,
    /// Channel and mix names were found in Wave Link.
    pub resolved: bool,
    /// The mic has a cell in the monitor mix (otherwise there is nothing to mute or follow).
    pub cell_present: bool,
    pub user_mute: bool,
    /// Wave Link level of the mic in the monitor mix.
    pub level: Option<f32>,
    /// Mic Monitor volume written to the GoXLR (0..=255).
    pub volume: u8,
    pub trim_db: f32,
    pub mic_channel: String,
    pub monitor_mix: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub connections: Connections,
    pub monitoring: MonitoringSnapshot,
    pub goxlr: GoxlrInfo,
    pub active_group: Option<String>,
    pub slots: Vec<SlotSnapshot>,
    pub buttons_pressed: Vec<String>,
    pub matrix: Matrix,
    /// Channels muted "everywhere" by a long press of a `target` action.
    pub muted_all: Vec<String>,
}

// ------------------------------------------------------------ engine

const ECHO_TOLERANCE: f32 = 0.008;
const ECHO_WINDOW: Duration = Duration::from_millis(2500);
const FADER_DEADBAND: u8 = 2;
/// A motor that reached its target only needs this long to settle (ms).
const MOTOR_ARRIVED: u64 = 150;

#[derive(Debug, Default)]
struct SlotState {
    /// Last hardware reading.
    hw: u8,
    /// Last position known to be on the hardware (user value we forwarded or motor target).
    known: Option<u8>,
    motor_until: Option<Instant>,
    touched_at: Option<Instant>,
    pending: Option<f32>,
    last_sent: Option<Instant>,
    recent: VecDeque<(f32, Instant)>,
    resync_after_touch: bool,
}

pub struct Engine {
    cfg: Config,
    matrix: Matrix,
    conn_goxlr: ConnState,
    conn_wl: ConnState,
    streamdeck_clients: usize,
    info: GoxlrInfo,
    pressed: BTreeSet<String>,
    slots: [SlotState; SLOTS],
    last_view: Option<(Vec<SlotView>, Vec<LedView>)>,
    wl_ready: bool,
    /// The bridge has just muted the monitor cell itself: "unmuted" events in this window are
    /// stale echoes, not the user.
    mon_guard_until: Option<Instant>,
    mon_reassert: bool,
    mon_sent: Option<u8>,
    mon_pending: Option<u8>,
    mon_last_sent: Option<Instant>,
    clock: Instant,
    last_display_emit: Option<Instant>,
    display_pending: bool,
    meters: HashMap<MeterKey, f32>,
    meter_subs: Vec<MeterKey>,
    led_test: Option<LedTest>,
    /// Level simulation: faders on Game/Chat/Music/Sample with empty routing (see levelsim.rs).
    levelsim_active: bool,
    /// Feasibility test: Wave Link sync and hand moves are ignored so the test owns the faders.
    levelsim_hold: bool,
    levelsim_style: Option<FaderStyle>,
    /// Live level simulation: meter followed per slot, when it last changed, last amplitudes sent.
    ls_keys: [Option<MeterKey>; SLOTS],
    ls_switch: [Option<Instant>; SLOTS],
    ls_sent: Option<[f32; SLOTS]>,
    ls_env: [MeterEnv; SLOTS],
    ls_last_emit: Option<Instant>,
    /// `target` actions: presses that wait for their release (hold, long press).
    tgt_press: HashMap<String, TargetPress>,
    /// Channels muted "everywhere" by a long press (master mute), until the next press.
    tgt_all: BTreeSet<String>,
    /// A `target` action muted the Direct Monitoring signal (so only it un-mutes it again).
    tgt_dm: bool,
    light_test: Option<LightTest>,
    /// What the GoXLR's Mic channel was last told; None after a (re)connect or reset.
    device_mic_muted: Option<bool>,
    /// Latency measurement: this slot's motor travel counts as a hand; the level to restore.
    latency_slot: Option<(usize, f32)>,
}

/// A pressed key of a `target` action (GoXLR button, Stream Deck key) until it is released.
#[derive(Debug, Clone)]
struct TargetPress {
    at: Instant,
    sel: TargetSel,
    mode: MuteMode,
    long_all: bool,
    dm: Option<bool>,
    /// Hold: the state before, restored on release.
    prev: Vec<(Target, bool)>,
    long_fired: bool,
}

/// Long press that mutes the whole channel ("überall stumm"): the Utility's default hold time
/// (DECISIONS D31).
pub const LONG_PRESS: Duration = Duration::from_millis(500);
const MIXED_COLOUR: &str = "#FF9F0A";

/// "Am Gerät testen": a LED setting shown for a while on one slot, optionally with a motor sweep.
struct LedTest {
    slot: usize,
    led: FaderLed,
    started: Instant,
    until: Instant,
    sweep: bool,
    last_step: Option<Instant>,
    restore: u8,
    restored: bool,
}

const DISPLAY_MIN_INTERVAL: Duration = Duration::from_millis(125);
/// Silence after the level source of a fader changed (group or page switch).
pub const LEVELSIM_SWITCH_GAP: Duration = Duration::from_millis(150);
/// Replacement-signal amplitude at 0 dBFS in Wave Link (about -14 dBFS, tested on the device).
pub const LEVELSIM_MAX_AMPLITUDE: f32 = 0.2;

/// Bar fill (0..1) for a Wave Link meter value (0..1 = -60..0 dBFS): gain first, then the
/// displayed range from `floor_db` (empty) to 0 dB (full). Above 0 dB it stays full: the gain
/// can never push the replacement signal past its ceiling.
pub fn levelsim_fill(meter: f32, tune: &MeterTune) -> f32 {
    let m = meter.clamp(0.0, 1.0);
    if m <= 0.0 {
        return 0.0;
    }
    let db = 60.0 * m - 60.0 + tune.gain_db.clamp(-20.0, 20.0);
    let floor = tune.floor_db.clamp(-72.0, -12.0);
    ((db - floor) / -floor).clamp(0.0, 1.0)
}

/// Tone amplitude for a bar fill: full = `LEVELSIM_MAX_AMPLITUDE`, each step down 60 dB / bar
/// (the range the device was tested with); empty = silence.
pub fn levelsim_amplitude_for_fill(fill: f32) -> f32 {
    if fill <= 0.0 {
        return 0.0;
    }
    LEVELSIM_MAX_AMPLITUDE * 10f32.powf((fill.min(1.0) - 1.0) * 3.0)
}

/// Tone amplitude for a Wave Link meter value with the default tuning.
#[cfg(test)]
pub fn levelsim_amplitude(meter: f32) -> f32 {
    levelsim_amplitude_for_fill(levelsim_fill(meter, &MeterTune::default()))
}

/// Ballistics of one bar: immediate rise, optional peak hold, then a linear fall over `release_ms`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MeterEnv {
    pub fill: f32,
    peak_at: Option<Instant>,
    last: Option<Instant>,
}

impl MeterEnv {
    pub fn step(&mut self, target: f32, now: Instant, tune: &MeterTune) -> f32 {
        let hold = Duration::from_millis(tune.hold_ms as u64);
        // the fall starts when the hold of the last peak is over, not before
        let since = match (self.last, self.peak_at) {
            (Some(l), Some(p)) if tune.hold_ms > 0 => Some(l.max(p + hold)),
            (l, _) => l,
        };
        let dt = since.map(|s| now.saturating_duration_since(s).as_secs_f32()).unwrap_or(0.0);
        self.last = Some(now);
        if target >= self.fill {
            self.fill = target;
            self.peak_at = Some(now);
            return self.fill;
        }
        let held = tune.hold_ms > 0 && self.peak_at.is_some_and(|p| now.saturating_duration_since(p) < hold);
        if !held {
            self.fill = if tune.release_ms == 0 { target } else { (self.fill - dt * 1000.0 / tune.release_ms as f32).max(target) };
        }
        self.fill
    }
}
const LED_TEST_SECS: u64 = 12;

/// Motor position (0..=255) of the test sweep after `sec` seconds: up, short hold, down.
pub fn sweep_value(sec: f32) -> u8 {
    let p = if sec < 1.5 { sec / 1.5 } else if sec < 1.8 { 1.0 } else { 1.0 - (sec - 1.8) / 1.5 };
    (p.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn same_but_led(a: &[SlotView], b: &[SlotView]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            let mut x = x.clone();
            x.led = y.led.clone();
            x == *y
        })
}

impl Engine {
    pub fn new(cfg: Config) -> Self {
        Engine {
            cfg,
            matrix: Matrix::default(),
            conn_goxlr: ConnState::Disconnected,
            conn_wl: ConnState::Disconnected,
            streamdeck_clients: 0,
            info: GoxlrInfo::default(),
            pressed: BTreeSet::new(),
            slots: Default::default(),
            last_view: None,
            wl_ready: false,
            mon_guard_until: None,
            mon_reassert: false,
            mon_sent: None,
            mon_pending: None,
            mon_last_sent: None,
            clock: Instant::now(),
            last_display_emit: None,
            display_pending: false,
            meters: HashMap::new(),
            meter_subs: Vec::new(),
            led_test: None,
            levelsim_active: false,
            levelsim_hold: false,
            levelsim_style: None,
            ls_keys: Default::default(),
            ls_switch: [None; SLOTS],
            ls_sent: None,
            ls_env: [MeterEnv::default(); SLOTS],
            ls_last_emit: None,
            tgt_press: HashMap::new(),
            tgt_all: BTreeSet::new(),
            tgt_dm: false,
            light_test: None,
            device_mic_muted: None,
            latency_slot: None,
        }
    }

    pub fn config(&self) -> &Config {
        &self.cfg
    }

    fn active(&self) -> Option<&Group> {
        self.cfg.active_group.as_deref().and_then(|id| self.cfg.group(id))
    }

    fn target(&self, slot: usize) -> Option<Target> {
        self.active()?.target(slot)
    }

    fn slot_cfg(&self, slot: usize) -> Slot {
        self.active().and_then(|g| g.slots.get(slot).cloned()).unwrap_or_default()
    }

    fn touch_timeout(&self) -> Duration {
        Duration::from_millis(self.cfg.timing.touch_timeout_ms)
    }

    fn touched(&self, slot: usize, now: Instant) -> bool {
        self.slots[slot].touched_at.is_some_and(|t| now.duration_since(t) < self.touch_timeout())
    }

    // -------------------------------------------------------- display

    fn views(&self) -> Vec<SlotView> {
        let group = self.active();
        (0..SLOTS)
            .map(|i| {
                let t = self.target(i);
                let cfg = self.slot_cfg(i);
                let name = cfg
                    .name
                    .clone()
                    .filter(|n| !n.is_empty())
                    .or_else(|| {
                        t.as_ref().and_then(|t| match t {
                            Target::Cell { channel, .. } | Target::Channel { channel } => self.matrix.channel_name(channel).map(str::to_owned),
                            Target::Mix { mix } => self.matrix.mix_name(mix).map(str::to_owned),
                        })
                    })
                    .unwrap_or_default();
                let muted = t
                    .as_ref()
                    .map(|t| if self.is_mon_cell(t) { self.cfg.monitoring.user_mute } else { self.matrix.muted(t).unwrap_or(false) })
                    .unwrap_or(false)
                    || t.as_ref().is_some_and(|t| self.slot_all(t));
                let value_text = (self.cfg.display.scribble == "value")
                    .then(|| t.as_ref().and_then(|t| self.matrix.level(t)).map(|l| format!("{:.0}%", l * 100.0)))
                    .flatten();
                let color = cfg.color.clone().or_else(|| group.and_then(|g| g.color.clone()));
                let led = self.led_view(i, color.as_deref().unwrap_or(faderled::DEFAULT_COLOUR));
                SlotView {
                    index: i,
                    name,
                    color,
                    muted,
                    value_text,
                    group_name: group.map(|g| g.name.clone()).unwrap_or_default(),
                    led,
                }
            })
            .collect()
    }

    /// Lighting plan for all 24 buttons, derived from their bindings and the current state.
    fn lighting(&self) -> &Lighting {
        self.light_test.as_ref().map_or(&self.cfg.lighting, |t| &t.lighting)
    }

    /// Lighting of all buttons and the other elements. The function of a button decides the state
    /// and its usual colours; the scheme and the element's overrides only change the colours.
    fn leds(&self, views: &[SlotView]) -> Vec<LedView> {
        let light = self.lighting();
        let scheme = &light.scheme;
        let forced = self.light_test.as_ref().map_or(LightState::Auto, |t| t.state);
        let slot_colour = |i: usize| views.get(i).and_then(|v| v.color.clone()).unwrap_or_else(|| "#2EBD59".into());
        let mut out: Vec<LedView> = crate::model::BUTTON_NAMES
            .iter()
            .map(|name| {
                let el = light.elements.get(*name);
                let action = self.cfg.buttons.get(*name);
                // (active, partly, colour when active, colour when not)
                let (active, mixed, on, off) = match action {
                    Some(Action::GroupSelect { id }) => {
                        let c = self.cfg.group(id).and_then(|g| g.color.clone()).unwrap_or_else(|| scheme.accent.clone());
                        (self.cfg.active_group.as_deref() == Some(id.as_str()), false, c.clone(), c)
                    }
                    Some(Action::SlotMuteToggle { slot } | Action::SlotMuteSet { slot, .. }) => {
                        let i = *slot as usize;
                        match views.get(i) {
                            Some(v) => (v.muted, false, scheme.muted.clone(), slot_colour(i)),
                            None => (false, false, scheme.muted.clone(), scheme.neutral.clone()),
                        }
                    }
                    Some(Action::Target { target, op, .. }) => match targets::resolve(target, &self.matrix) {
                        Err(_) => (false, false, scheme.neutral.clone(), scheme.neutral.clone()),
                        Ok(r) => match op {
                            TargetOp::Mute { .. } => {
                                let all = r.channels().iter().any(|c| self.t_all(c));
                                match self.t_state(&r) {
                                    _ if all => (true, false, scheme.muted.clone(), scheme.accent.clone()),
                                    MuteState::Muted => (true, false, scheme.muted.clone(), scheme.accent.clone()),
                                    MuteState::Mixed => (true, true, scheme.muted.clone(), scheme.accent.clone()),
                                    MuteState::Unmuted => (false, false, scheme.muted.clone(), scheme.accent.clone()),
                                }
                            }
                            TargetOp::Set { value } => (targets::level(&r, &self.matrix).is_some_and(|l| (l - value).abs() < 0.02), false, scheme.accent.clone(), scheme.accent.clone()),
                            TargetOp::Toggle2 { b, .. } => (targets::level(&r, &self.matrix).is_some_and(|l| (l - b).abs() < 0.02), false, scheme.accent.clone(), scheme.accent.clone()),
                            TargetOp::Step { .. } => (false, false, scheme.accent.clone(), scheme.accent.clone()),
                        },
                    },
                    // no function: dark, unless the element is given a fixed colour
                    Some(Action::Noop) | None => {
                        let fixed = el.and_then(|e| e.on.clone().filter(|_| e.fixed != Some(crate::model::FixedLight::Off)));
                        return match fixed {
                            Some(colour) => LedView { button: (*name).to_string(), on: true, colour, ..Default::default() },
                            None => LedView { button: (*name).to_string(), colour: "#000000".into(), ..Default::default() },
                        };
                    }
                    Some(_) => (false, false, scheme.neutral.clone(), scheme.neutral.clone()),
                };
                let long_all = match action {
                    Some(Action::SlotMuteToggle { slot }) => self.target(*slot as usize).is_some_and(|t| self.slot_all(&t)),
                    Some(Action::Target { target, op: TargetOp::Mute { .. }, .. }) => {
                        targets::resolve(target, &self.matrix).is_ok_and(|r| r.channels().iter().any(|c| self.t_all(c)))
                    }
                    _ => false,
                };
                let field = |f: fn(&LightElement) -> &Option<String>| el.and_then(|e| f(e).clone());
                let on = if mixed { field(|e| &e.mixed).unwrap_or_else(|| scheme.mixed.clone()) } else { field(|e| &e.on).unwrap_or(on) };
                let off = field(|e| &e.off).unwrap_or(off);
                let (active, blink) = match forced {
                    LightState::Auto => (active, long_all),
                    LightState::On => (true, false),
                    LightState::Off => (false, false),
                    LightState::Blink => (true, true),
                };
                let (bright, colour) = if active {
                    (true, on)
                } else {
                    match el.and_then(|e| e.off_style).unwrap_or(scheme.off_style) {
                        OffStyle::Dimmed => (false, off),
                        OffStyle::Bright => (true, off),
                        OffStyle::Dark => (false, "#000000".to_string()),
                    }
                };
                LedView { button: (*name).to_string(), on: bright, colour, blink, colour2: if blink { field(|e| &e.blink2) } else { None }, colour3: None }
            })
            .collect();
        let el = |n: &str| light.elements.get(n);
        out.push(LedView { button: "Logo".into(), on: true, colour: el("Logo").and_then(|e| e.on.clone()).unwrap_or_else(|| scheme.accent.clone()), ..Default::default() });
        for n in ["EncoderPitch", "EncoderGender", "EncoderReverb", "EncoderEcho"] {
            let e = el(n);
            let pick = |f: fn(&LightElement) -> &Option<String>| e.and_then(|x| f(x).clone()).unwrap_or_else(|| scheme.accent.clone());
            out.push(LedView { button: n.into(), on: true, colour: pick(|x| &x.on), colour2: Some(pick(|x| &x.off)), colour3: Some(pick(|x| &x.knob)), ..Default::default() });
        }
        for n in ["Scribble1", "Scribble2", "Scribble3", "Scribble4"] {
            if let Some(colour) = el(n).and_then(|e| e.on.clone()) {
                out.push(LedView { button: n.into(), on: true, colour, ..Default::default() });
            }
        }
        out
    }

    /// "Am Gerät testen": shows `lighting` for `seconds`, then the saved colours again.
    pub fn light_test(&mut self, lighting: Lighting, state: LightState, seconds: u64, now: Instant) -> Vec<Effect> {
        self.clock = now;
        self.light_test = Some(LightTest { lighting, state, until: now + Duration::from_secs(seconds) });
        let mut fx = Vec::new();
        self.refresh_display(&mut fx);
        fx
    }

    pub fn light_test_stop(&mut self, now: Instant) -> Vec<Effect> {
        self.clock = now;
        let mut fx = Vec::new();
        if self.light_test.take().is_some() {
            self.refresh_display(&mut fx);
        }
        fx
    }

    /// LED setting of a slot: a running test, then slot, then group, then the global default.
    fn led_for(&self, slot: usize) -> FaderLed {
        if let Some(t) = &self.led_test {
            if t.slot == slot {
                return t.led.clone();
            }
        }
        if let Some(style) = self.levelsim_style {
            return FaderLed { style, ..FaderLed::default() };
        }
        self.slot_cfg(slot)
            .fader_led
            .or_else(|| self.active().and_then(|g| g.fader_led.clone()))
            .unwrap_or_else(|| self.cfg.display.fader_led.clone())
    }

    /// What the LED bar shows for a slot right now (the value only matters in relative mode).
    fn led_view(&self, slot: usize, base: &str) -> FaderLedView {
        let led = self.led_for(slot);
        let value = match led.source {
            LedSource::Position => self.slots[slot].hw as f32 / 255.0,
            LedSource::Level => self.target(slot).and_then(|t| self.meters.get(&meter_key(&t)).copied()).unwrap_or(0.0),
        };
        faderled::compute(&led, base, value, self.cfg.display.fader_led_swap)
    }

    /// Subscribes exactly the meters that a relative/level LED needs.
    fn refresh_meters(&mut self, fx: &mut Vec<Effect>) {
        if !self.wl_ready {
            return;
        }
        let mut want = BTreeSet::new();
        for s in 0..SLOTS {
            let led = self.led_for(s);
            let colour = led.mode == LedMode::Relative && led.source == LedSource::Level && !led.stops.is_empty();
            if colour || self.ls_follows(s) {
                if let Some(t) = self.target(s) {
                    want.insert(meter_key(&t));
                }
            }
        }
        let want: Vec<MeterKey> = want.into_iter().collect();
        // a value of a meter that is no longer subscribed would stand still: forget it
        self.meters.retain(|k, _| want.contains(k));
        if want != self.meter_subs {
            self.meter_subs = want.clone();
            fx.push(Effect::Audio(AudioCmd::Meters(want)));
        }
    }

    fn refresh_display(&mut self, fx: &mut Vec<Effect>) {
        self.refresh_meters(fx);
        self.refresh_levelsim(fx);
        let v = self.views();
        let leds = self.leds(&v);
        let key = (v, leds);
        if self.last_view.as_ref() == Some(&key) {
            self.display_pending = false;
            return;
        }
        // a changing LED colour (relative mode) must not flood the device: at most ~8 writes per second
        let only_led = self.last_view.as_ref().is_some_and(|(old, old_leds)| *old_leds == key.1 && same_but_led(old, &key.0));
        if only_led && self.last_display_emit.is_some_and(|t| self.clock.duration_since(t) < DISPLAY_MIN_INTERVAL) {
            self.display_pending = true;
            return;
        }
        self.display_pending = false;
        self.last_display_emit = Some(self.clock);
        self.last_view = Some(key.clone());
        fx.push(Effect::Controller(ControllerCmd::SetSlots {
            slots: key.0,
            leds: key.1,
            brightness: self.cfg.display.brightness,
            scribble: self.cfg.display.scribble.clone(),
        }));
    }

    // -------------------------------------------------------- LED test

    /// Shows `led` on `slot` for a while (optionally sweeping the motor fader); replaces a running test.
    pub fn led_test(&mut self, slot: usize, led: FaderLed, sweep: bool, now: Instant) -> Result<Vec<Effect>, Vec<String>> {
        let mut errors = led.check();
        if slot >= SLOTS {
            errors.push("slot muss 0..3 sein".into());
        }
        if !errors.is_empty() {
            return Err(errors);
        }
        self.clock = now;
        let mut fx = Vec::new();
        if self.led_test.is_some() {
            self.finish_led_test(now, &mut fx);
        }
        let restore = self.slots[slot].hw;
        self.led_test = Some(LedTest { slot, led, started: now, until: now + Duration::from_secs(LED_TEST_SECS), sweep, last_step: None, restore, restored: false });
        fx.push(Effect::Log(LogLevel::Info, format!("LED-Test auf Slot {} ({} s{})", slot + 1, LED_TEST_SECS, if sweep { ", mit Fahrt" } else { "" })));
        self.refresh_display(&mut fx);
        fx.push(Effect::Publish);
        Ok(fx)
    }

    pub fn led_test_stop(&mut self, now: Instant) -> Vec<Effect> {
        self.clock = now;
        let mut fx = Vec::new();
        self.finish_led_test(now, &mut fx);
        fx
    }

    fn finish_led_test(&mut self, now: Instant, fx: &mut Vec<Effect>) {
        let Some(t) = self.led_test.take() else { return };
        if t.sweep {
            self.sync_slot(t.slot, now, true, fx); // the fader goes back to where Wave Link has it
        }
        self.refresh_display(fx);
        fx.push(Effect::Publish);
    }

    fn led_test_tick(&mut self, now: Instant, fx: &mut Vec<Effect>) {
        let (slot, step) = {
            let Some(t) = self.led_test.as_mut() else { return };
            if now >= t.until {
                self.finish_led_test(now, fx);
                return;
            }
            if !t.sweep {
                return;
            }
            let sec = now.duration_since(t.started).as_secs_f32();
            let step = if sec < 3.3 {
                if t.last_step.is_none_or(|l| now.duration_since(l) >= Duration::from_millis(60)) {
                    t.last_step = Some(now);
                    Some(sweep_value(sec))
                } else {
                    None
                }
            } else if !t.restored {
                t.restored = true;
                Some(t.restore)
            } else {
                None
            };
            (t.slot, step)
        };
        if let Some(v) = step {
            self.motor(slot, v, now, fx);
        }
    }
    // -------------------------------------------------------- motor

    fn motor(&mut self, slot: usize, value: u8, now: Instant, fx: &mut Vec<Effect>) {
        let settle = self.cfg.timing.motor_settle_ms;
        let st = &mut self.slots[slot];
        st.known = Some(value);
        // no travel, no long wait: a hand may follow at once
        let wait = if st.hw.abs_diff(value) <= FADER_DEADBAND { MOTOR_ARRIVED.min(settle) } else { settle };
        st.motor_until = Some(now + Duration::from_millis(wait));
        fx.push(Effect::Controller(ControllerCmd::MotorFader { slot, value }));
    }

    fn is_echo(&self, slot: usize, level: f32, now: Instant) -> bool {
        self.slots[slot].recent.iter().any(|(l, t)| now.duration_since(*t) < ECHO_WINDOW && (l - level).abs() < ECHO_TOLERANCE)
    }

    /// Bring one fader in line with Wave Link. `force` = unconditional (group switch, connect).
    fn sync_slot(&mut self, slot: usize, now: Instant, force: bool, fx: &mut Vec<Effect>) {
        if self.levelsim_hold {
            return; // the feasibility test owns the faders
        }
        let Some(target) = self.target(slot) else {
            if force {
                self.motor(slot, 0, now, fx);
            }
            return;
        };
        let Some(level) = self.matrix.level(&target) else {
            // target not in Wave Link (channel not in that mix): show it with the fader at 0,
            // but only once the matrix is known
            if force && self.wl_ready {
                self.motor(slot, 0, now, fx);
            }
            return;
        };
        let value = self.slot_cfg(slot).level_to_fader(level);
        if !force {
            if self.is_echo(slot, level, now) {
                return;
            }
            if self.touched(slot, now) {
                self.slots[slot].resync_after_touch = true;
                return;
            }
            if self.slots[slot].known.is_some_and(|k| k.abs_diff(value) < FADER_DEADBAND) {
                return;
            }
        }
        self.motor(slot, value, now, fx);
    }

    fn sync_all(&mut self, now: Instant, force: bool, fx: &mut Vec<Effect>) {
        for s in 0..SLOTS {
            if force {
                let st = &mut self.slots[s];
                st.touched_at = None;
                st.pending = None;
                st.recent.clear();
                st.resync_after_touch = false;
            }
            self.sync_slot(s, now, force, fx);
        }
    }

    // -------------------------------------------------------- level to Wave Link (rate limited)

    fn flush_slot(&mut self, slot: usize, now: Instant, fx: &mut Vec<Effect>) {
        let interval = Duration::from_millis(self.cfg.timing.send_interval_ms);
        let st = &self.slots[slot];
        let Some(level) = st.pending else { return };
        if st.last_sent.is_some_and(|t| now.duration_since(t) < interval) {
            return;
        }
        let Some(target) = self.target(slot) else {
            self.slots[slot].pending = None;
            return;
        };
        let st = &mut self.slots[slot];
        st.pending = None;
        st.last_sent = Some(now);
        st.recent.push_back((level, now));
        while st.recent.len() > 16 || st.recent.front().is_some_and(|(_, t)| now.duration_since(*t) > ECHO_WINDOW) {
            st.recent.pop_front();
        }
        fx.push(Effect::Audio(AudioCmd::SetLevel { target, level }));
    }

    /// A level chosen on the hardware or by an action: update the model optimistically and send.
    fn user_level(&mut self, slot: usize, level: f32, now: Instant, fx: &mut Vec<Effect>) {
        if let Some(t) = self.target(slot) {
            self.matrix.set_level(&t, level);
        }
        self.slots[slot].pending = Some(level);
        self.flush_slot(slot, now, fx);
        fx.push(Effect::Publish);
    }

    // -------------------------------------------------------- events

    pub fn tick(&mut self, now: Instant) -> Vec<Effect> {
        self.clock = now;
        let mut fx = Vec::new();
        self.refresh_levelsim(&mut fx); // the short silence after a source change ends by time
        self.target_tick(now, &mut fx);
        self.device_mute_tick(&mut fx);
        if self.light_test.as_ref().is_some_and(|t| now >= t.until) {
            self.light_test = None;
            self.refresh_display(&mut fx);
        }
        self.mon_tick(now, &mut fx);
        self.led_test_tick(now, &mut fx);
        if self.display_pending {
            let n = fx.len();
            self.refresh_display(&mut fx);
            if fx.len() > n {
                fx.push(Effect::Publish);
            }
        }
        for s in 0..SLOTS {
            if self.slots[s].pending.is_some() {
                let before = fx.len();
                self.flush_slot(s, now, &mut fx);
                if fx.len() > before {
                    fx.push(Effect::Publish);
                }
            }
            if self.slots[s].resync_after_touch && !self.touched(s, now) {
                self.slots[s].resync_after_touch = false;
                self.sync_slot(s, now, false, &mut fx);
            }
        }
        fx
    }

    pub fn controller_event(&mut self, ev: ControllerEvent, now: Instant) -> Vec<Effect> {
        self.clock = now;
        let mut fx = Vec::new();
        match ev {
            ControllerEvent::State(s) => {
                self.conn_goxlr = s;
                if s == ConnState::Connected {
                    self.last_view = None;
                    self.device_mic_muted = None;
                    self.sync_all(now, true, &mut fx);
                    self.refresh_display(&mut fx);
                }
                fx.push(Effect::Publish);
            }
            ControllerEvent::Reset => {
                fx.push(Effect::Log(LogLevel::Warn, "GoXLR wurde zurückgesetzt, Konfiguration wird neu geschrieben".into()));
                self.last_view = None;
                for st in &mut self.slots {
                    st.known = None;
                }
            }
            ControllerEvent::Info { firmware, serial } => {
                self.info.firmware = firmware;
                self.info.serial = serial;
                fx.push(Effect::Publish);
            }
            ControllerEvent::MicLevel(l) => {
                self.info.mic_level = Some(l);
                // not published on its own: levels change constantly; they ride along with other updates
            }
            ControllerEvent::FaderMoved { slot, value } => {
                if slot >= SLOTS {
                    return fx;
                }
                self.slots[slot].hw = value;
                self.refresh_display(&mut fx); // a relative LED colour follows the position, also during motor travel
                if self.levelsim_hold {
                    fx.push(Effect::Publish); // feasibility test: hand and motor moves are not Wave Link's business
                    return fx;
                }
                let measured = self.latency_slot.is_some_and(|(s, _)| s == slot);
                if let Some(until) = self.slots[slot].motor_until.filter(|_| !measured) {
                    if now < until {
                        // arrived: readings soon count as a hand again, the fader is not blocked for the full time
                        if self.slots[slot].known.is_some_and(|k| k.abs_diff(value) <= FADER_DEADBAND) {
                            let soon = now + Duration::from_millis(MOTOR_ARRIVED);
                            self.slots[slot].motor_until = Some(until.min(soon));
                        }
                        fx.push(Effect::Publish); // motor travel: show it, do not forward
                        return fx;
                    }
                    self.slots[slot].motor_until = None;
                }
                // a measurement run counts every reading, its small moves would end in the deadband
                let edge = value == 0 || value == 255 || measured;
                if self.slots[slot].known.is_some_and(|k| k.abs_diff(value) < FADER_DEADBAND) && !edge {
                    return fx;
                }
                if self.slots[slot].known == Some(value) && !measured {
                    return fx;
                }
                self.slots[slot].known = Some(value);
                self.slots[slot].touched_at = Some(now);
                if self.target(slot).is_some() {
                    let level = self.slot_cfg(slot).fader_to_level(value);
                    self.user_level(slot, level, now, &mut fx);
                } else {
                    fx.push(Effect::Publish);
                }
            }
            ControllerEvent::Button { name, pressed } => {
                let binding = self.cfg.buttons.get(&name).cloned();
                if pressed {
                    self.pressed.insert(name.clone());
                    match binding {
                        Some(Action::Target { target, op, long_press_all, direct_monitor, .. }) => {
                            self.target_action(format!("goxlr:{name}"), target, op, Phase::Down, long_press_all, direct_monitor, now, &mut fx)
                        }
                        Some(Action::SlotMuteToggle { slot }) => self.slot_mute_down(&name, slot as usize, now, &mut fx),
                        Some(a) => fx.extend(self.action(a, Source::Goxlr, now)),
                        None => {}
                    }
                } else {
                    self.pressed.remove(&name);
                    match binding {
                        Some(Action::Target { target, op, long_press_all, direct_monitor, .. }) => {
                            self.target_action(format!("goxlr:{name}"), target, op, Phase::Up, long_press_all, direct_monitor, now, &mut fx);
                        }
                        Some(Action::SlotMuteToggle { .. }) => self.slot_mute_up(&name, now, &mut fx),
                        _ => {}
                    }
                }
                fx.push(Effect::Publish);
            }
            ControllerEvent::Encoder { name, delta } => {
                if let Some(b) = self.cfg.encoders.get(&name).cloned() {
                    let a = if delta > 0 { b.cw } else { b.ccw };
                    for _ in 0..delta.unsigned_abs().min(8) {
                        fx.extend(self.action(a.clone(), Source::Goxlr, now));
                    }
                }
            }
        }
        fx
    }

    pub fn audio_event(&mut self, ev: AudioEvent, now: Instant) -> Vec<Effect> {
        self.clock = now;
        let mut fx = Vec::new();
        match ev {
            AudioEvent::Meter(list) => {
                let mut changed = false;
                for (k, v) in list {
                    if self.meters.insert(k, v) != Some(v) {
                        changed = true;
                    }
                }
                if changed {
                    let n = fx.len();
                    self.refresh_display(&mut fx);
                    // with the level simulation the overview shows the meters live (publishing is rate-limited)
                    if fx.len() > n || self.levelsim_on() {
                        fx.push(Effect::Publish);
                    }
                }
            }
            AudioEvent::State(s) => {
                self.meter_subs.clear(); // a new connection starts without subscriptions
                self.conn_wl = s;
                if s != ConnState::Connected {
                    self.wl_ready = false;
                }
                fx.push(Effect::Publish);
            }
            AudioEvent::Matrix(m) => {
                self.matrix = m;
                let first = !self.wl_ready;
                self.wl_ready = true;
                if let Some(cfg) = autofill(&self.cfg, &self.matrix) {
                    self.cfg = cfg.clone();
                    fx.push(Effect::Log(LogLevel::Info, "Standard-Fadergruppen aus der Wave-Link-Matrix angelegt".into()));
                    fx.push(Effect::PersistConfig(Box::new(cfg)));
                    self.last_view = None;
                }
                if let Some(cfg) = autofill_monitoring(&self.cfg, &self.matrix) {
                    self.cfg = cfg.clone();
                    fx.push(Effect::Log(LogLevel::Info, format!("Monitoring: Mic-Kanal `{}` und Monitor-Mix `{}` aus Wave Link übernommen", cfg.monitoring.mic_channel, cfg.monitoring.monitor_mix)));
                    fx.push(Effect::PersistConfig(Box::new(cfg)));
                }
                self.sync_all(now, first, &mut fx);
                if self.cfg.monitoring.mode == MonitorMode::Direct {
                    self.mon_assert_muted(now, &mut fx);
                    self.mon_push_volume(now, &mut fx, true);
                }
                self.refresh_display(&mut fx);
                fx.push(Effect::Publish);
            }
            AudioEvent::Channel(p) => {
                let user_unmuted = self.cfg.monitoring.mode == MonitorMode::Direct
                    && matches!(self.mon_target(), Some(Target::Cell { channel, mix })
                        if p.id == channel && p.mixes.iter().any(|c| c.id == mix && c.muted == Some(false)));
                self.matrix.apply_channel(&p);
                if user_unmuted {
                    self.mon_user_unmute(now, &mut fx);
                }
                self.mon_push_volume(now, &mut fx, false);
                for s in 0..SLOTS {
                    self.sync_slot(s, now, false, &mut fx);
                }
                self.refresh_display(&mut fx);
                fx.push(Effect::Publish);
            }
            AudioEvent::Mix(p) => {
                self.matrix.apply_mix(&p);
                for s in 0..SLOTS {
                    self.sync_slot(s, now, false, &mut fx);
                }
                self.refresh_display(&mut fx);
                fx.push(Effect::Publish);
            }
        }
        fx
    }

    pub fn set_streamdeck_clients(&mut self, n: usize) -> Vec<Effect> {
        self.streamdeck_clients = n;
        vec![Effect::Publish]
    }

    /// A new configuration (API, file change, restore). Keeps the active group if it still exists.
    pub fn set_config(&mut self, mut cfg: Config, now: Instant) -> Vec<Effect> {
        self.clock = now;
        let mut fx = Vec::new();
        if cfg.active_group.as_ref().is_none_or(|a| cfg.group(a).is_none()) {
            cfg.active_group = cfg.groups.first().map(|g| g.id.clone());
        }
        let before = self.effective_device();
        self.cfg = cfg;
        if self.effective_device() != before {
            fx.push(Effect::Controller(ControllerCmd::ApplyDevice(self.effective_device())));
        }
        if self.cfg.monitoring.mode == MonitorMode::Direct {
            self.mon_assert_muted(now, &mut fx);
        }
        self.last_view = None;
        self.sync_all(now, true, &mut fx);
        self.refresh_display(&mut fx);
        fx.push(Effect::Publish);
        fx
    }

    // -------------------------------------------------------- actions

    fn select_group(&mut self, id: &str, now: Instant, fx: &mut Vec<Effect>) {
        self.led_test = None; // a test belongs to the group that was active when it started
        if self.cfg.group(id).is_none() {
            fx.push(Effect::Log(LogLevel::Warn, format!("Gruppe `{id}` existiert nicht")));
            return;
        }
        if self.cfg.active_group.as_deref() != Some(id) {
            self.cfg.active_group = Some(id.to_owned());
            fx.push(Effect::PersistConfig(Box::new(self.cfg.clone())));
        }
        self.sync_all(now, true, fx);
        self.refresh_display(fx);
        fx.push(Effect::Publish);
    }

    pub fn action(&mut self, a: Action, _source: Source, now: Instant) -> Vec<Effect> {
        self.clock = now;
        let mut fx = Vec::new();
        match a {
            Action::Noop => {}
            Action::Target { target, op, phase, long_press_all, direct_monitor } => {
                let key = format!("{_source:?}:{}", serde_json::to_string(&target).unwrap_or_default());
                self.target_action(key, target, op, phase, long_press_all, direct_monitor, now, &mut fx);
            }
            Action::GroupSelect { id } => self.select_group(&id, now, &mut fx),
            Action::GroupNext | Action::GroupPrev => {
                let n = self.cfg.groups.len();
                if n > 0 {
                    let cur = self.cfg.active_group.as_ref().and_then(|a| self.cfg.groups.iter().position(|g| g.id == *a)).unwrap_or(0);
                    let next = if matches!(a, Action::GroupNext) { (cur + 1) % n } else { (cur + n - 1) % n };
                    let id = self.cfg.groups[next].id.clone();
                    self.select_group(&id, now, &mut fx);
                }
            }
            Action::ViewToggle => match self.active().and_then(|g| g.alt.clone()) {
                Some(alt) => self.select_group(&alt, now, &mut fx),
                None => fx.push(Effect::Log(LogLevel::Info, "view.toggle: die aktive Gruppe hat keine alt-Gruppe".into())),
            },
            Action::SlotMuteToggle { slot } | Action::SlotMuteSet { slot, .. } => {
                let slot = slot as usize;
                if let Some(t) = self.target(slot) {
                    if self.is_mon_cell(&t) {
                        // the Wave Link cell is muted by the bridge; the user's mute is the direct signal's
                        let muted = match a {
                            Action::SlotMuteSet { muted, .. } => muted,
                            _ => !self.cfg.monitoring.user_mute,
                        };
                        self.mon_set_user_mute(muted, now, &mut fx);
                        return fx;
                    }
                    let cur = self.matrix.muted(&t).unwrap_or(false);
                    let muted = match a {
                        Action::SlotMuteSet { muted, .. } => muted,
                        _ => !cur,
                    };
                    self.matrix.set_muted(&t, muted);
                    fx.push(Effect::Audio(AudioCmd::SetMuted { target: t, muted }));
                    self.refresh_display(&mut fx);
                    fx.push(Effect::Publish);
                }
            }
            Action::SlotLevelSet { slot, value } => self.set_position(slot as usize, value, now, &mut fx),
            Action::SlotLevelStep { slot, delta } => {
                let s = slot as usize;
                if let Some(level) = self.target(s).and_then(|t| self.matrix.level(&t)) {
                    let cfg = self.slot_cfg(s);
                    let x = cfg.level_to_fader(level) as f32 / 255.0;
                    self.set_position(s, (x + delta).clamp(0.0, 1.0), now, &mut fx);
                }
            }
            Action::MonitoringMode { mode } => {
                let want = match mode {
                    ModeArg::Direct => MonitorMode::Direct,
                    ModeArg::Wavelink => MonitorMode::Wavelink,
                    ModeArg::Toggle => if self.cfg.monitoring.mode == MonitorMode::Direct { MonitorMode::Wavelink } else { MonitorMode::Direct },
                };
                self.set_mode(want, now, &mut fx);
            }
            Action::DeviceReapply => fx.push(Effect::Controller(ControllerCmd::ApplyDevice(self.effective_device()))),
            Action::ConfigReload => fx.push(Effect::ReloadConfig),
        }
        fx
    }

    /// Set the fader position x (0..1, before the curve) from software and move the motor.
    fn set_position(&mut self, slot: usize, x: f32, now: Instant, fx: &mut Vec<Effect>) {
        if slot >= SLOTS || self.target(slot).is_none() {
            return;
        }
        let cfg = self.slot_cfg(slot);
        let level = cfg.min + cfg.curve.apply(x.clamp(0.0, 1.0)) * (cfg.max - cfg.min);
        self.slots[slot].touched_at = None;
        self.user_level(slot, level, now, fx);
        self.motor(slot, (x.clamp(0.0, 1.0) * 255.0).round() as u8, now, fx);
    }

    // -------------------------------------------------------- monitoring (direct / wavelink)
    //
    // Direct: the GoXLR routes mic -> headphones, the mic's cell in the Wave Link monitor mix is
    // muted by the bridge (no doubling), but its slider stays live and drives the GoXLR's Mic
    // Monitor level. The user's own mute therefore cannot live in that cell: it is kept as
    // `monitoring.user_mute` and applies to the direct signal. An "unmute" event for the cell
    // (the user pressed mute in Wave Link) toggles it, an unmute right after our own mute is stale.

    fn mon_target(&self) -> Option<Target> {
        crate::monitoring::resolve(&self.matrix, &self.cfg.monitoring.mic_channel, &self.cfg.monitoring.monitor_mix)
            .map(|(channel, mix)| Target::Cell { channel, mix })
    }

    fn is_mon_cell(&self, t: &Target) -> bool {
        self.cfg.monitoring.mode == MonitorMode::Direct && self.mon_target().as_ref() == Some(t)
    }

    /// Wave Link level of the mic in the monitor mix; 1.0 if there is no such cell.
    fn mon_level(&self) -> f32 {
        self.mon_target().and_then(|t| self.matrix.level(&t)).unwrap_or(1.0)
    }

    fn mon_volume(&self) -> u8 {
        let m = &self.cfg.monitoring;
        if m.user_mute {
            0
        } else {
            crate::monitoring::volume(&m.curve, m.trim_db, self.mon_level())
        }
    }

    fn device_for(&self, mode: MonitorMode) -> DeviceConfig {
        let vol = if mode == MonitorMode::Direct { self.mon_volume() } else { 0 };
        crate::monitoring::device_for(&crate::belegung::expand(&self.cfg.device), mode, vol)
    }

    /// The device section to write: configuration plus what the monitoring mode owns.
    pub fn effective_device(&self) -> DeviceConfig {
        let mut d = self.device_for(self.cfg.monitoring.mode);
        if self.levelsim_active || self.cfg.display.level_sim {
            crate::levelsim::apply(&mut d);
        }
        d
    }

    /// Switches the level simulation (or its feasibility test) on or off. Returns the effects:
    /// the device section is rewritten, and after a test the faders go back to Wave Link.
    pub fn set_levelsim(&mut self, active: bool, hold: bool, style: Option<FaderStyle>, now: Instant) -> Vec<Effect> {
        self.clock = now;
        let before = self.effective_device();
        self.levelsim_active = active;
        self.levelsim_hold = hold;
        self.levelsim_style = style;
        let mut fx = Vec::new();
        if self.effective_device() != before {
            fx.push(Effect::Controller(ControllerCmd::ApplyDevice(self.effective_device())));
        }
        if !hold {
            self.sync_all(now, true, &mut fx);
        }
        self.refresh_display(&mut fx);
        fx.push(Effect::Publish);
        fx
    }

    // -------------------------------------------------------- direct targets (`target` action)
    //
    // Mutes go through `slot_muted`/`t_set_mute`: the mic cell in the monitor mix belongs to the
    // bridge in direct mode, so a mute meant for it becomes the user's mute of the direct signal
    // (`monitoring.user_mute`) and the Wave Link cell stays as the bridge keeps it.

    fn t_state(&self, r: &Resolved) -> MuteState {
        targets::mute_state(r, &self.matrix, |t| self.slot_muted(t))
    }

    /// "Everywhere" of a long press holds as long as the channel master really is muted; a master
    /// unmuted in Wave Link ends it, so the LED never shows a mute that is gone.
    fn t_all(&self, channel: &str) -> bool {
        self.tgt_all.contains(channel) && self.matrix.muted(&Target::Channel { channel: channel.to_string() }) == Some(true)
    }

    /// The channel behind a slot's target is muted "everywhere" by a long press.
    fn slot_all(&self, t: &Target) -> bool {
        match t {
            Target::Cell { channel, .. } | Target::Channel { channel } => self.t_all(channel),
            Target::Mix { .. } => false,
        }
    }

    fn t_set_mute(&mut self, t: &Target, muted: bool, now: Instant, fx: &mut Vec<Effect>) {
        if self.is_mon_cell(t) {
            self.mon_set_user_mute(muted, now, fx);
            return;
        }
        if self.matrix.muted(t) == Some(muted) {
            return;
        }
        self.matrix.set_muted(t, muted);
        fx.push(Effect::Audio(AudioCmd::SetMuted { target: t.clone(), muted }));
    }

    /// Direct Monitoring follows a mute of the mic channel when wanted (default: when the whole
    /// channel is muted). Only a mute that this function set is lifted again.
    fn t_direct(&mut self, r: &Resolved, whole: bool, dm: Option<bool>, muted: bool, now: Instant, fx: &mut Vec<Effect>) {
        if self.cfg.monitoring.mode != MonitorMode::Direct || !dm.unwrap_or(whole) {
            return;
        }
        let Some(Target::Cell { channel, .. }) = self.mon_target() else { return };
        if !r.channels().contains(&channel) {
            return;
        }
        if muted && !self.cfg.monitoring.user_mute {
            self.tgt_dm = true;
            self.mon_set_user_mute(true, now, fx);
        } else if !muted && self.tgt_dm {
            self.tgt_dm = false;
            self.mon_set_user_mute(false, now, fx);
        }
    }

    fn t_mute(&mut self, r: &Resolved, whole: bool, dm: Option<bool>, muted: bool, now: Instant, fx: &mut Vec<Effect>) {
        for t in r.targets() {
            self.t_set_mute(&t, muted, now, fx);
        }
        self.t_direct(r, whole, dm, muted, now, fx);
    }

    /// A short press: lifts a "mute everywhere" first, together with the button's own target (one
    /// press ends every mute state, DECISIONS D31), otherwise on/off/toggle (hold = toggle).
    fn t_press(&mut self, r: &Resolved, whole: bool, dm: Option<bool>, mode: MuteMode, now: Instant, fx: &mut Vec<Effect>) {
        let all: Vec<String> = r.channels().into_iter().filter(|c| self.t_all(c)).collect();
        for c in r.channels() {
            self.tgt_all.remove(&c); // also forgets one that ended in Wave Link
        }
        if !all.is_empty() {
            for c in all {
                self.t_set_mute(&Target::Channel { channel: c }, false, now, fx);
            }
            for t in r.targets() {
                self.t_set_mute(&t, false, now, fx);
            }
            self.t_direct(r, true, dm, false, now, fx);
            return;
        }
        let muted = match mode {
            MuteMode::On => true,
            MuteMode::Off => false,
            // mixed counts as "not muted": toggling mutes everything (DECISIONS D31)
            MuteMode::Toggle | MuteMode::Hold => self.t_state(r) != MuteState::Muted,
        };
        self.t_mute(r, whole, dm, muted, now, fx);
    }

    /// Fader mute button pressed: like the Utility it acts on release, a long press mutes the whole
    /// channel and flashes (DECISIONS D31); the fader stays where it is. The target is taken now,
    /// a group switch during the press does not change what the button means.
    fn slot_mute_down(&mut self, name: &str, slot: usize, now: Instant, fx: &mut Vec<Effect>) {
        let Some(sel) = self.target(slot).and_then(|t| self.sel_of(&t)) else { return };
        self.target_action(format!("goxlr:{name}"), sel, TargetOp::Mute { mode: MuteMode::Toggle }, Phase::Down, true, None, now, fx);
    }

    fn slot_mute_up(&mut self, name: &str, now: Instant, fx: &mut Vec<Effect>) {
        let key = format!("goxlr:{name}");
        let Some(sel) = self.tgt_press.get(&key).map(|p| p.sel.clone()) else { return };
        self.target_action(key, sel, TargetOp::Mute { mode: MuteMode::Toggle }, Phase::Up, true, None, now, fx);
    }

    /// A slot's target by Wave Link names, the form `target` actions work with.
    fn sel_of(&self, t: &Target) -> Option<TargetSel> {
        Some(match t {
            Target::Cell { channel, mix } => TargetSel::Cell { channel: self.matrix.channel_name(channel)?.to_owned(), mix: self.matrix.mix_name(mix)?.to_owned() },
            Target::Channel { channel } => TargetSel::Row { channel: self.matrix.channel_name(channel)?.to_owned() },
            Target::Mix { mix } => TargetSel::Column { mix: self.matrix.mix_name(mix)?.to_owned() },
        })
    }

    /// The Mic channel on the GoXLR follows the Wave Link master of the mic: of the monitoring
    /// setting's channel and of whatever channel the cough button mutes. Derived on every tick, so
    /// the device can never stay muted after the master was lifted from anywhere.
    fn device_mute_tick(&mut self, fx: &mut Vec<Effect>) {
        if self.conn_goxlr != ConnState::Connected {
            return;
        }
        let wanted = if !self.cfg.monitoring.device_mute_on_all {
            false
        } else if self.conn_wl != ConnState::Connected {
            match self.device_mic_muted {
                Some(v) => v, // Wave Link is away: its state is unknown, nothing changes
                None => false,
            }
        } else {
            self.mic_channels().iter().any(|c| self.matrix.muted(&Target::Channel { channel: c.clone() }) == Some(true))
        };
        // connecting writes the configuration, which unmutes: "not muted" needs no command then
        let current = self.device_mic_muted.unwrap_or(false);
        self.device_mic_muted = Some(wanted);
        if wanted != current {
            fx.push(Effect::Controller(ControllerCmd::MicDeviceMute(wanted)));
            fx.push(Effect::Log(LogLevel::Info, format!("Mic-Kanal am GoXLR {}", if wanted { "stumm" } else { "wieder frei" })));
            fx.push(Effect::Publish);
        }
    }

    /// Wave Link channels that carry the microphone: the monitoring channel, the cough button's.
    fn mic_channels(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(c) = self.matrix.channels.iter().find(|c| c.name.eq_ignore_ascii_case(&self.cfg.monitoring.mic_channel)) {
            out.push(c.id.clone());
        }
        if let Some(Action::Target { target, op: TargetOp::Mute { .. }, .. }) = self.cfg.buttons.get("MicrophoneMute") {
            if let Ok(r) = targets::resolve(target, &self.matrix) {
                out.extend(r.channels());
            }
        }
        out
    }

    fn t_long(&mut self, r: &Resolved, dm: Option<bool>, now: Instant, fx: &mut Vec<Effect>) {
        if r.channels().is_empty() {
            self.t_mute(r, true, dm, true, now, fx); // a whole mix: "everywhere" is the mix itself
            return;
        }
        for c in r.channels() {
            self.t_set_mute(&Target::Channel { channel: c.clone() }, true, now, fx);
            self.tgt_all.insert(c);
        }
        self.t_direct(r, true, dm, true, now, fx);
        fx.push(Effect::Log(LogLevel::Info, "Langes Drücken: überall stumm".into()));
    }

    fn t_level(&mut self, r: &Resolved, f: impl Fn(f32) -> f32, now: Instant, fx: &mut Vec<Effect>) {
        for t in r.targets() {
            let Some(cur) = self.matrix.level(&t) else { continue };
            let level = f(cur).clamp(0.0, 1.0);
            if (level - cur).abs() < 1e-4 {
                continue;
            }
            self.matrix.set_level(&t, level);
            fx.push(Effect::Audio(AudioCmd::SetLevel { target: t, level }));
        }
        self.mon_push_volume(now, fx, false); // the monitor cell's slider drives Mic Monitor
    }

    #[allow(clippy::too_many_arguments)]
    fn target_action(&mut self, key: String, sel: TargetSel, op: TargetOp, phase: Phase, long_all: bool, dm: Option<bool>, now: Instant, fx: &mut Vec<Effect>) {
        let r = match targets::resolve(&sel, &self.matrix) {
            Ok(r) => r,
            Err(e) => {
                if phase != Phase::Up {
                    fx.push(Effect::Log(LogLevel::Warn, format!("Ziel: {e}")));
                }
                return;
            }
        };
        let whole = matches!(sel, TargetSel::Row { .. });
        match op {
            TargetOp::Mute { mode } => match phase {
                Phase::Down if mode == MuteMode::Hold => {
                    let prev = r.targets().into_iter().map(|t| (t.clone(), self.slot_muted(&t))).collect();
                    self.tgt_press.insert(key, TargetPress { at: now, sel, mode, long_all, dm, prev, long_fired: false });
                    self.t_mute(&r, whole, dm, true, now, fx);
                }
                Phase::Down if long_all => {
                    self.tgt_press.insert(key, TargetPress { at: now, sel, mode, long_all, dm, prev: Vec::new(), long_fired: false });
                }
                Phase::Down | Phase::Tap => self.t_press(&r, whole, dm, mode, now, fx),
                Phase::Up => {
                    let Some(p) = self.tgt_press.remove(&key) else { return };
                    if p.mode == MuteMode::Hold {
                        for (t, m) in p.prev {
                            self.t_set_mute(&t, m, now, fx);
                        }
                        self.t_direct(&r, whole, dm, false, now, fx);
                    } else if !p.long_fired {
                        self.t_press(&r, whole, dm, mode, now, fx);
                    }
                }
            },
            _ if phase == Phase::Up => return,
            TargetOp::Set { value } => self.t_level(&r, |_| value, now, fx),
            TargetOp::Step { delta } => self.t_level(&r, |l| l + delta, now, fx),
            TargetOp::Toggle2 { a, b } => {
                let next = targets::toggle2(targets::level(&r, &self.matrix), a, b);
                self.t_level(&r, |_| next, now, fx);
            }
        }
        for s in 0..SLOTS {
            self.sync_slot(s, now, false, fx); // a slot on the same target follows with its motor
        }
        self.refresh_display(fx);
        fx.push(Effect::Publish);
    }

    fn target_tick(&mut self, now: Instant, fx: &mut Vec<Effect>) {
        let due: Vec<String> = self
            .tgt_press
            .iter()
            .filter(|(_, p)| p.long_all && !p.long_fired && p.mode != MuteMode::Hold && now.duration_since(p.at) >= LONG_PRESS)
            .map(|(k, _)| k.clone())
            .collect();
        for k in due {
            let Some(p) = self.tgt_press.get_mut(&k) else { continue };
            p.long_fired = true;
            let (sel, dm) = (p.sel.clone(), p.dm);
            if let Ok(r) = targets::resolve(&sel, &self.matrix) {
                self.t_long(&r, dm, now, fx);
                self.refresh_display(fx);
                fx.push(Effect::Publish);
            }
        }
    }

    // -------------------------------------------------------- live level simulation
    //
    // One tone per physical fader (1 Game, 2 Chat, 3 Music, 4 Sample, routed nowhere). Its amplitude
    // follows the Wave Link meter of whatever the slot controls in the active group; the GoXLR
    // measures after its fader, so the slot volume is not applied a second time. A change of the
    // source (group, page, slot target) silences the tone for a moment, an empty slot keeps it off.

    fn levelsim_on(&self) -> bool {
        self.cfg.display.level_sim && !self.levelsim_hold
    }

    /// The slot drives its tone: simulation on, a meter LED style, and something to follow.
    fn ls_follows(&self, slot: usize) -> bool {
        self.levelsim_on() && matches!(self.led_for(slot).style, FaderStyle::Meter | FaderStyle::GradientMeter) && self.target(slot).is_some()
    }

    fn slot_muted(&self, t: &Target) -> bool {
        if self.is_mon_cell(t) {
            self.cfg.monitoring.user_mute
        } else {
            self.matrix.muted(t).unwrap_or(false)
        }
    }

    /// Amplitudes for the four tones right now (pure apart from reading the state).
    fn ls_amplitudes(&mut self) -> [f32; SLOTS] {
        let mut out = [0.0; SLOTS];
        for (s, amp) in out.iter_mut().enumerate() {
            let key = if self.ls_follows(s) { self.target(s).map(|t| meter_key(&t)) } else { None };
            if key != self.ls_keys[s] {
                self.ls_keys[s] = key.clone();
                self.ls_switch[s] = Some(self.clock);
                self.ls_env[s] = MeterEnv::default(); // a new source starts empty, no held peak of the old one
            }
            let tune = self.led_for(s).meter;
            let target = match &key {
                None => 0.0,
                // fresh source: no old level, start from silence
                Some(_) if self.ls_switch[s].is_some_and(|t| self.clock.duration_since(t) < LEVELSIM_SWITCH_GAP) => 0.0,
                Some(_) if self.target(s).is_some_and(|t| self.slot_muted(&t)) => 0.0,
                Some(k) => levelsim_fill(self.meters.get(k).copied().unwrap_or(0.0), &tune),
            };
            let fill = if key.is_none() {
                self.ls_env[s] = MeterEnv::default();
                0.0
            } else {
                self.ls_env[s].step(target, self.clock, &tune)
            };
            *amp = levelsim_amplitude_for_fill(fill);
        }
        out
    }

    fn refresh_levelsim(&mut self, fx: &mut Vec<Effect>) {
        if !self.levelsim_on() {
            if self.ls_sent.take().is_some() {
                self.ls_keys = Default::default();
                fx.push(Effect::LevelSim(None));
            }
            return;
        }
        let amps = self.ls_amplitudes();
        let (changed, rises) = match &self.ls_sent {
            None => (true, true),
            Some(old) => (
                old.iter().zip(&amps).any(|(a, b)| (a - b).abs() > 0.0005 || ((*a == 0.0) != (*b == 0.0))),
                old.iter().zip(&amps).any(|(a, b)| b > a),
            ),
        };
        // a rise goes out at once; a falling bar (release) is sent at most every 25 ms
        let due = rises || self.ls_last_emit.is_none_or(|t| self.clock.duration_since(t) >= Duration::from_millis(25));
        if changed && due {
            self.ls_last_emit = Some(self.clock);
            self.ls_sent = Some(amps);
            fx.push(Effect::LevelSim(Some(amps)));
        }
    }

    /// After the GoXLR was dark: everything is written again on the next refresh.
    pub fn redisplay(&mut self, now: Instant) -> Vec<Effect> {
        self.clock = now;
        let mut fx = Vec::new();
        self.last_view = None;
        self.refresh_display(&mut fx);
        fx.push(Effect::Publish);
        fx
    }

    /// The slot that currently controls `t`.
    pub fn slot_of(&self, t: &Target) -> Option<usize> {
        (0..SLOTS).find(|s| self.target(*s).as_ref() == Some(t))
    }

    /// Latency measurement on `slot`: returns the fader position the run starts from.
    pub fn latency_begin(&mut self, slot: usize) -> Result<u8, String> {
        let t = self.target(slot.min(SLOTS)).filter(|_| slot < SLOTS).ok_or("dieser Fader hat kein Ziel")?;
        let level = self.matrix.level(&t).ok_or("Pegel des Ziels unbekannt")?;
        self.latency_slot = Some((slot, level));
        // from the level, not from the last reading: a fader that never moved has reported nothing
        Ok(self.slot_cfg(slot).level_to_fader(level))
    }

    pub fn latency_motor(&mut self, slot: usize, value: u8, now: Instant) -> Vec<Effect> {
        self.clock = now;
        let mut fx = Vec::new();
        if self.latency_slot.is_some_and(|(s, _)| s == slot) {
            self.motor(slot, value, now, &mut fx);
        }
        fx
    }

    /// Back to the level from before the run; the motor follows.
    pub fn latency_end(&mut self, now: Instant) -> Vec<Effect> {
        self.clock = now;
        let mut fx = Vec::new();
        if let Some((slot, level)) = self.latency_slot.take() {
            self.slots[slot].touched_at = None;
            self.user_level(slot, level, now, &mut fx);
            self.sync_slot(slot, now, true, &mut fx);
        }
        fx
    }

    /// Feasibility test only: moves the fader of `slot`; Wave Link is not told.
    pub fn test_motor(&mut self, slot: usize, value: u8, now: Instant) -> Vec<Effect> {
        self.clock = now;
        let mut fx = Vec::new();
        if slot < SLOTS && self.levelsim_hold {
            self.motor(slot, value, now, &mut fx);
        }
        fx
    }

    /// Mutes the mic cell in the monitor mix (our job in direct mode) and opens the guard window.
    fn mon_assert_muted(&mut self, now: Instant, fx: &mut Vec<Effect>) {
        let Some(t) = self.mon_target() else { return };
        if self.matrix.level(&t).is_none() {
            return; // no cell, nothing to double
        }
        if self.matrix.muted(&t) != Some(true) {
            self.matrix.set_muted(&t, true);
            fx.push(Effect::Audio(AudioCmd::SetMuted { target: t, muted: true }));
        }
        self.mon_guard_until = Some(now + Duration::from_millis(1200));
    }

    fn mon_push_volume(&mut self, now: Instant, fx: &mut Vec<Effect>, force: bool) {
        if self.cfg.monitoring.mode != MonitorMode::Direct {
            return;
        }
        let v = self.mon_volume();
        if !force && self.mon_sent == Some(v) {
            self.mon_pending = None;
            return;
        }
        let due = force || self.mon_last_sent.is_none_or(|t| now.duration_since(t) >= Duration::from_millis(30));
        if due {
            self.mon_sent = Some(v);
            self.mon_last_sent = Some(now);
            self.mon_pending = None;
            fx.push(Effect::Controller(ControllerCmd::MicMonitor(v)));
        } else {
            self.mon_pending = Some(v);
        }
    }

    fn mon_tick(&mut self, now: Instant, fx: &mut Vec<Effect>) {
        if self.mon_pending.is_some() {
            self.mon_push_volume(now, fx, false);
        }
        if self.mon_reassert && self.mon_guard_until.is_none_or(|g| now >= g) {
            self.mon_reassert = false;
            if self.cfg.monitoring.mode == MonitorMode::Direct {
                self.mon_assert_muted(now, fx); // the stale unmute is undone, without counting as the user
            }
        }
    }

    fn mon_set_user_mute(&mut self, muted: bool, now: Instant, fx: &mut Vec<Effect>) {
        if self.cfg.monitoring.user_mute == muted {
            return;
        }
        self.cfg.monitoring.user_mute = muted;
        fx.push(Effect::Log(LogLevel::Info, format!("Direct Monitoring: {}", if muted { "stumm" } else { "wieder hörbar" })));
        self.mon_push_volume(now, fx, true);
        fx.push(Effect::PersistConfig(Box::new(self.cfg.clone())));
        self.refresh_display(fx);
        fx.push(Effect::Publish);
    }

    /// The user pressed mute for the mic in the monitor mix in Wave Link (cell became unmuted).
    fn mon_user_unmute(&mut self, now: Instant, fx: &mut Vec<Effect>) {
        if self.mon_guard_until.is_some_and(|g| now < g) {
            self.mon_reassert = true; // our own mute is still arriving: not the user
            return;
        }
        let muted = !self.cfg.monitoring.user_mute;
        self.mon_assert_muted(now, fx); // the cell stays muted, the user''s mute goes to the direct signal
        self.mon_set_user_mute(muted, now, fx);
    }

    fn set_mode(&mut self, want: MonitorMode, now: Instant, fx: &mut Vec<Effect>) {
        let cur = self.cfg.monitoring.mode;
        match want {
            MonitorMode::Direct => {
                let Some(t) = self.mon_target() else {
                    fx.push(Effect::Log(LogLevel::Warn, "Direct Monitoring nicht möglich: Mic-Kanal oder Monitor-Mix wurde in Wave Link nicht gefunden (Namen in der Gerät-Seite prüfen)".into()));
                    return;
                };
                if cur != MonitorMode::Direct {
                    self.cfg.monitoring.saved_muted = self.matrix.muted(&t);
                    self.cfg.monitoring.user_mute = false;
                    self.cfg.monitoring.mode = MonitorMode::Direct;
                    fx.push(Effect::Log(LogLevel::Info, "Monitoring: direct (GoXLR-Routing Mic -> Kopfhörer, Mic im Monitor-Mix stumm gesetzt)".into()));
                }
                self.mon_assert_muted(now, fx);
                self.mon_sent = None;
                self.mon_push_volume(now, fx, true);
            }
            MonitorMode::Wavelink => {
                if cur == MonitorMode::Direct {
                    if let Some(t) = self.mon_target() {
                        if self.matrix.level(&t).is_some() {
                            let restore = self.cfg.monitoring.saved_muted.unwrap_or(false);
                            self.matrix.set_muted(&t, restore);
                            fx.push(Effect::Audio(AudioCmd::SetMuted { target: t, muted: restore }));
                        }
                    }
                    fx.push(Effect::Log(LogLevel::Info, "Monitoring: wavelink (Direct aus, Mic im Monitor-Mix wie vor dem Umschalten)".into()));
                }
                self.cfg.monitoring.mode = MonitorMode::Wavelink;
                self.cfg.monitoring.saved_muted = None;
                self.cfg.monitoring.user_mute = false;
                self.mon_reassert = false;
                self.mon_sent = None;
                self.mon_pending = None;
            }
        }
        fx.push(Effect::Controller(ControllerCmd::ApplyDevice(self.effective_device())));
        fx.push(Effect::PersistConfig(Box::new(self.cfg.clone())));
        self.refresh_display(fx);
        fx.push(Effect::Publish);
    }

    /// Clean exit: leave Wave Link as it was (mic audible in the monitor mix unless it was muted before)
    /// and switch the GoXLR route off, but keep `mode = direct` stored so the next start restores it.
    pub fn shutdown(&mut self) -> Vec<Effect> {
        let mut fx = Vec::new();
        if self.device_mic_muted.take() == Some(true) {
            fx.push(Effect::Controller(ControllerCmd::MicDeviceMute(false))); // never leave the mic off without the bridge
        }
        if self.cfg.monitoring.mode == MonitorMode::Direct {
            let mut restored = "Mic im Monitor-Mix unverändert".to_string();
            if let Some(t) = self.mon_target() {
                if self.matrix.level(&t).is_some() {
                    let restore = self.cfg.monitoring.saved_muted.unwrap_or(false);
                    fx.push(Effect::Audio(AudioCmd::SetMuted { target: t, muted: restore }));
                    restored = format!("Mic im Monitor-Mix wieder {}", if restore { "stumm (wie vor dem Umschalten)" } else { "hörbar" });
                }
            }
            fx.push(Effect::Controller(ControllerCmd::ApplyDevice(self.device_for(MonitorMode::Wavelink))));
            fx.push(Effect::Log(LogLevel::Info, format!("Beenden: Direct Monitoring ausgeschaltet ({restored}, GoXLR-Routing Mic -> Kopfhörer aus). Der Modus bleibt gespeichert und wird beim nächsten Start wieder gesetzt.")));
        }
        fx
    }

    fn monitoring_snapshot(&self) -> MonitoringSnapshot {
        let t = self.mon_target();
        let level = t.as_ref().and_then(|t| self.matrix.level(t));
        MonitoringSnapshot {
            mode: self.cfg.monitoring.mode,
            resolved: t.is_some(),
            cell_present: level.is_some(),
            user_mute: self.cfg.monitoring.user_mute,
            device_muted: self.device_mic_muted == Some(true),
            level,
            volume: if self.cfg.monitoring.mode == MonitorMode::Direct { self.mon_volume() } else { 0 },
            trim_db: self.cfg.monitoring.trim_db,
            mic_channel: self.cfg.monitoring.mic_channel.clone(),
            monitor_mix: self.cfg.monitoring.monitor_mix.clone(),
        }
    }

    // -------------------------------------------------------- snapshot

    pub fn snapshot(&self, now: Instant) -> Snapshot {
        let views = self.views();
        let slots = (0..SLOTS)
            .map(|i| {
                let t = self.target(i);
                let level = t.as_ref().and_then(|t| self.matrix.level(t));
                SlotSnapshot {
                    index: i,
                    name: views[i].name.clone(),
                    color: views[i].color.clone(),
                    fader: self.slots[i].hw,
                    level,
                    muted: views[i].muted,
                    touched: self.touched(i, now),
                    led: views[i].led.clone(),
                    meter: t.as_ref().and_then(|t| self.meters.get(&meter_key(t)).copied()),
                    sim_fill: self.ls_follows(i).then_some(self.ls_env[i].fill),
                    target: t,
                }
            })
            .collect();
        Snapshot {
            monitoring: self.monitoring_snapshot(),
            connections: Connections { goxlr: self.conn_goxlr, wavelink: self.conn_wl, streamdeck_clients: self.streamdeck_clients },
            goxlr: {
                // percent for the UI: raw device level 0..4095
                let mut info = self.info.clone();
                info.mic_level = info.mic_level.map(|r| ((r as u32 * 100) / 4095).min(100) as u16);
                info
            },
            active_group: self.cfg.active_group.clone(),
            slots,
            buttons_pressed: self.pressed.iter().cloned().collect(),
            matrix: self.matrix.clone(),
            muted_all: self.tgt_all.iter().filter(|c| self.t_all(c)).cloned().collect(),
        }
    }
}

/// First start: fills the untargeted default groups from the live matrix. Returns the new config
/// if anything changed.
pub fn autofill(cfg: &Config, m: &Matrix) -> Option<Config> {
    if cfg.autofill_done || m.channels.is_empty() || m.mixes.is_empty() {
        return None;
    }
    let mut c = cfg.clone();
    c.autofill_done = true;
    let software: Vec<&MChannel> = m.channels.iter().filter(|ch| ch.kind == "Software").collect();
    let pool: Vec<&MChannel> = if software.len() >= 4 { software } else { m.channels.iter().collect() };
    let empty = |g: &Group| g.slots.iter().all(|s| s.channel.is_none() && s.mix.is_none()) && g.channel.is_none() && g.mix.is_none();
    for (gi, g) in c.groups.iter_mut().enumerate() {
        if !empty(g) {
            continue;
        }
        match gi {
            0 | 1 => {
                let mix = &m.mixes[gi.min(m.mixes.len() - 1)];
                g.kind = crate::model::GroupKind::Mix;
                g.mix = Some(mix.id.clone());
                g.name = mix.name.clone();
                for (i, s) in g.slots.iter_mut().enumerate() {
                    s.channel = pool.get(i).map(|ch| ch.id.clone());
                }
            }
            2 => {
                let ch = pool[0];
                g.kind = crate::model::GroupKind::Channel;
                g.channel = Some(ch.id.clone());
                g.name = ch.name.clone();
                for (i, s) in g.slots.iter_mut().enumerate() {
                    s.mix = m.mixes.get(i).map(|x| x.id.clone());
                }
            }
            _ => {}
        }
    }
    Some(c)
}

/// First contact: presets the monitoring names from the matrix (first hardware channel, "Personal" mix
/// or the first mix). Returns the new config if anything changed.
pub fn autofill_monitoring(cfg: &Config, m: &Matrix) -> Option<Config> {
    if cfg.monitoring_autofilled || m.channels.is_empty() || m.mixes.is_empty() {
        return None;
    }
    let mut c = cfg.clone();
    c.monitoring_autofilled = true;
    if c.monitoring.mic_channel.trim().is_empty() {
        let hw: Vec<&MChannel> = m.channels.iter().filter(|ch| ch.kind == "Hardware").collect();
        if let Some(ch) = hw.iter().find(|ch| ch.name.to_lowercase().contains("mic")).or(hw.first()) {
            c.monitoring.mic_channel = ch.name.clone();
        }
    }
    if c.monitoring.monitor_mix.trim().is_empty() {
        if let Some(mx) = m.mixes.iter().find(|x| x.name.to_lowercase().contains("personal")).or(m.mixes.first()) {
            c.monitoring.monitor_mix = mx.name.clone();
        }
    }
    Some(c)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CellName, ColourStop, Curve, FaderStyle, GroupKind};

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn matrix() -> Matrix {
        let ch = |id: &str, name: &str, kind: &str| MChannel {
            id: id.into(),
            name: name.into(),
            kind: kind.into(),
            level: 1.0,
            muted: false,
            mixes: vec![MCell { id: "m1".into(), level: 0.5, muted: false }, MCell { id: "m2".into(), level: 0.25, muted: false }],
        };
        Matrix {
            channels: vec![ch("c1", "Chat", "Software"), ch("c2", "Music", "Software"), ch("c3", "Game", "Software"), ch("c4", "Browser", "Software")],
            mixes: vec![
                MMix { id: "m1".into(), name: "Personal".into(), level: 1.0, muted: false },
                MMix { id: "m2".into(), name: "Stream".into(), level: 1.0, muted: false },
            ],
        }
    }

    fn cfg() -> Config {
        let mut c = Config::default();
        c.autofill_done = true;
        c.groups = vec![
            Group {
                id: "g1".into(),
                name: "Personal".into(),
                kind: GroupKind::Mix,
                mix: Some("m1".into()),
                alt: Some("g2".into()),
                slots: ["c1", "c2", "c3", "c4"].iter().map(|c| Slot { channel: Some((*c).into()), ..Slot::default() }).collect(),
                ..Group::default()
            },
            Group {
                id: "g2".into(),
                name: "Chat über Mixe".into(),
                kind: GroupKind::Channel,
                channel: Some("c1".into()),
                slots: ["m1", "m2", "m1", "m2"].iter().map(|m| Slot { mix: Some((*m).into()), ..Slot::default() }).collect(),
                ..Group::default()
            },
        ];
        c.active_group = Some("g1".into());
        c
    }

    fn engine() -> (Engine, Instant) {
        let t0 = Instant::now();
        let mut e = Engine::new(cfg());
        e.audio_event(AudioEvent::Matrix(matrix()), t0);
        (e, t0)
    }

    fn motors(fx: &[Effect]) -> Vec<(usize, u8)> {
        fx.iter().filter_map(|f| if let Effect::Controller(ControllerCmd::MotorFader { slot, value }) = f { Some((*slot, *value)) } else { None }).collect()
    }

    fn levels(fx: &[Effect]) -> Vec<(Target, f32)> {
        fx.iter().filter_map(|f| if let Effect::Audio(AudioCmd::SetLevel { target, level }) = f { Some((target.clone(), *level)) } else { None }).collect()
    }

    #[test]
    fn matrix_arrival_moves_motors_to_current_levels() {
        let t0 = Instant::now();
        let mut e = Engine::new(cfg());
        let fx = e.audio_event(AudioEvent::Matrix(matrix()), t0);
        assert_eq!(motors(&fx), vec![(0, 128), (1, 128), (2, 128), (3, 128)]); // 0.5 -> 127.5 -> 128
    }

    #[test]
    fn hand_move_is_forwarded_with_curve_and_range() {
        let (mut e, t0) = engine();
        let t = t0 + ms(2000);
        e.cfg.groups[0].slots[0] = Slot { channel: Some("c1".into()), min: 0.0, max: 0.8, ..Slot::default() };
        let fx = e.controller_event(ControllerEvent::FaderMoved { slot: 0, value: 255 }, t);
        let l = levels(&fx);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].0, Target::Cell { channel: "c1".into(), mix: "m1".into() });
        assert!((l[0].1 - 0.8).abs() < 1e-6);
        assert!(motors(&fx).is_empty(), "a hand-moved fader is never driven by the motor");
    }

    #[test]
    fn log_curve_is_applied() {
        let (mut e, t0) = engine();
        e.cfg.groups[0].slots[1].curve = Curve::Log { k: 2.0 };
        let fx = e.controller_event(ControllerEvent::FaderMoved { slot: 1, value: 100 }, t0 + ms(2000));
        let l = levels(&fx)[0].1;
        assert!(l < 0.2, "log taper at half travel is low, got {l}");
    }

    #[test]
    fn motor_travel_is_not_forwarded() {
        let (mut e, t0) = engine();
        // motors were commanded at t0; readings during settle time are travel
        let fx = e.controller_event(ControllerEvent::FaderMoved { slot: 0, value: 60 }, t0 + ms(100));
        assert!(levels(&fx).is_empty());
        let fx = e.controller_event(ControllerEvent::FaderMoved { slot: 0, value: 200 }, t0 + ms(1000));
        assert_eq!(levels(&fx).len(), 1, "after settling, a reading is a user move");
    }

    #[test]
    fn a_motor_that_arrived_no_longer_blocks_the_hand() {
        let (mut e, t0) = engine();
        // the motors went to 128 at t0: on the way, then there
        assert!(levels(&e.controller_event(ControllerEvent::FaderMoved { slot: 0, value: 60 }, t0 + ms(100))).is_empty());
        assert!(levels(&e.controller_event(ControllerEvent::FaderMoved { slot: 0, value: 128 }, t0 + ms(200))).is_empty());
        // within the settle time of the arrival it can still be the motor
        assert!(levels(&e.controller_event(ControllerEvent::FaderMoved { slot: 0, value: 135 }, t0 + ms(300))).is_empty());
        // long before the 700 ms are over it is a hand
        let fx = e.controller_event(ControllerEvent::FaderMoved { slot: 0, value: 150 }, t0 + ms(400));
        assert_eq!(levels(&fx).len(), 1);
    }

    #[test]
    fn rate_limit_defers_to_tick() {
        let (mut e, t0) = engine();
        let t = t0 + ms(2000);
        let a = e.controller_event(ControllerEvent::FaderMoved { slot: 0, value: 10 }, t);
        let b = e.controller_event(ControllerEvent::FaderMoved { slot: 0, value: 20 }, t + ms(5));
        let c = e.controller_event(ControllerEvent::FaderMoved { slot: 0, value: 30 }, t + ms(10));
        assert_eq!(levels(&a).len(), 1, "the first value leaves at once");
        assert!(levels(&b).is_empty() && levels(&c).is_empty());
        assert!(e.tick(t + ms(12)).iter().all(|f| !matches!(f, Effect::Audio(_))), "still inside the interval");
        let fx = e.tick(t + ms(20));
        let l = levels(&fx);
        assert_eq!(l.len(), 1);
        assert!((l[0].1 - 30.0 / 255.0).abs() < 1e-4, "only the newest value is sent");
    }

    #[test]
    fn own_echo_does_not_move_the_motor() {
        let (mut e, t0) = engine();
        let t = t0 + ms(3000);
        let fx = e.controller_event(ControllerEvent::FaderMoved { slot: 0, value: 51 }, t);
        let sent = levels(&fx)[0].1;
        // Wave Link echoes our own change after the touch timeout
        let echo = ChannelPatch { id: "c1".into(), mixes: vec![CellPatch { id: "m1".into(), level: Some(sent), muted: None }], ..Default::default() };
        let fx = e.audio_event(AudioEvent::Channel(echo), t + ms(1700));
        assert!(motors(&fx).is_empty());
    }

    #[test]
    fn external_change_moves_motor_unless_touched() {
        let (mut e, t0) = engine();
        let t = t0 + ms(3000);
        let ext = |level: f32| ChannelPatch { id: "c1".into(), mixes: vec![CellPatch { id: "m1".into(), level: Some(level), muted: None }], ..Default::default() };
        // not touched: motor follows
        let fx = e.audio_event(AudioEvent::Channel(ext(0.9)), t);
        assert_eq!(motors(&fx), vec![(0, 230)]);
        // touched by hand: external change is held back...
        e.controller_event(ControllerEvent::FaderMoved { slot: 0, value: 100 }, t + ms(1000));
        let fx = e.audio_event(AudioEvent::Channel(ext(0.2)), t + ms(1200));
        assert!(motors(&fx).is_empty());
        // ...and applied once the touch timeout has passed
        let fx = e.tick(t + ms(1000 + 1600));
        assert_eq!(motors(&fx), vec![(0, 51)]);
    }

    #[test]
    fn group_switch_moves_faders_to_current_values() {
        let (mut e, t0) = engine();
        let fx = e.action(Action::GroupSelect { id: "g2".into() }, Source::Web, t0 + ms(5000));
        // g2: chat over m1(0.5) m2(0.25) m1 m2
        assert_eq!(motors(&fx), vec![(0, 128), (1, 64), (2, 128), (3, 64)]);
        assert!(fx.iter().any(|f| matches!(f, Effect::PersistConfig(_))));
        assert_eq!(e.config().active_group.as_deref(), Some("g2"));
    }

    #[test]
    fn group_next_prev_wrap_and_view_toggle() {
        let (mut e, t0) = engine();
        e.action(Action::GroupNext, Source::Api, t0);
        assert_eq!(e.config().active_group.as_deref(), Some("g2"));
        e.action(Action::GroupNext, Source::Api, t0);
        assert_eq!(e.config().active_group.as_deref(), Some("g1"));
        e.action(Action::GroupPrev, Source::Api, t0);
        assert_eq!(e.config().active_group.as_deref(), Some("g2"));
        e.action(Action::GroupSelect { id: "g1".into() }, Source::Api, t0);
        e.action(Action::ViewToggle, Source::Api, t0);
        assert_eq!(e.config().active_group.as_deref(), Some("g2"));
        let fx = e.action(Action::ViewToggle, Source::Api, t0);
        assert!(motors(&fx).is_empty(), "g2 has no alt: nothing happens");
    }

    #[test]
    fn mute_button_toggles_and_updates_display() {
        let (mut e, t0) = engine();
        let fx = e.controller_event(ControllerEvent::Button { name: "Fader2Mute".into(), pressed: true }, t0 + ms(10));
        assert!(!fx.iter().any(|f| matches!(f, Effect::Audio(_))), "the press does nothing yet");
        let fx = e.controller_event(ControllerEvent::Button { name: "Fader2Mute".into(), pressed: false }, t0 + ms(20));
        assert!(fx.contains(&Effect::Audio(AudioCmd::SetMuted { target: Target::Cell { channel: "c2".into(), mix: "m1".into() }, muted: true })));
        let view = fx.iter().find_map(|f| if let Effect::Controller(ControllerCmd::SetSlots { slots, .. }) = f { Some(slots.clone()) } else { None }).unwrap();
        assert!(view[1].muted && !view[0].muted);
        e.controller_event(ControllerEvent::Button { name: "Fader2Mute".into(), pressed: true }, t0 + ms(30));
        let fx = e.controller_event(ControllerEvent::Button { name: "Fader2Mute".into(), pressed: false }, t0 + ms(40));
        assert!(fx.contains(&Effect::Audio(AudioCmd::SetMuted { target: Target::Cell { channel: "c2".into(), mix: "m1".into() }, muted: false })));
    }

    #[test]
    fn external_mute_updates_snapshot() {
        let (mut e, t0) = engine();
        let p = ChannelPatch { id: "c3".into(), mixes: vec![CellPatch { id: "m1".into(), level: None, muted: Some(true) }], ..Default::default() };
        e.audio_event(AudioEvent::Channel(p), t0 + ms(10));
        assert!(e.snapshot(t0 + ms(20)).slots[2].muted);
    }

    #[test]
    fn encoder_steps_a_slot() {
        let (mut e, t0) = engine();
        e.cfg.encoders.insert("Gender".into(), crate::model::EncoderBinding { cw: Action::SlotLevelStep { slot: 0, delta: 0.1 }, ccw: Action::SlotLevelStep { slot: 0, delta: -0.1 } });
        let fx = e.controller_event(ControllerEvent::Encoder { name: "Gender".into(), delta: 1 }, t0 + ms(2000));
        let l = levels(&fx);
        assert_eq!(l.len(), 1);
        assert!((l[0].1 - 0.6).abs() < 0.01, "0.5 + 0.1, got {}", l[0].1);
        assert_eq!(motors(&fx).len(), 1, "software steps drive the motor");
    }

    #[test]
    fn autofill_creates_default_groups_once() {
        let mut c = Config::default();
        c.autofill_done = false;
        let filled = autofill(&c, &matrix()).unwrap();
        assert!(filled.autofill_done);
        assert_eq!(filled.groups[0].mix.as_deref(), Some("m1"));
        assert_eq!(filled.groups[0].slots[3].channel.as_deref(), Some("c4"));
        assert_eq!(filled.groups[1].mix.as_deref(), Some("m2"));
        assert_eq!(filled.groups[2].kind, GroupKind::Channel);
        assert!(filled.validate().is_empty(), "{:?}", filled.validate());
        assert!(autofill(&filled, &matrix()).is_none());
    }

    #[test]
    fn unassigned_slot_goes_to_zero_on_group_switch() {
        let (mut e, t0) = engine();
        e.cfg.groups[1].slots[3].mix = None;
        let fx = e.action(Action::GroupSelect { id: "g2".into() }, Source::Web, t0 + ms(5000));
        assert_eq!(motors(&fx)[3], (3, 0));
    }

    #[test]
    fn slot_whose_cell_is_missing_goes_to_zero_on_group_switch() {
        let (mut e, t0) = engine();
        e.matrix.channels[1].mixes.retain(|m| m.id != "m1"); // Music is not in mix m1
        let fx = e.action(Action::GroupSelect { id: "g1".into() }, Source::Web, t0 + ms(5000));
        assert_eq!(motors(&fx)[1], (1, 0));
    }

    #[test]
    fn nothing_moves_before_the_matrix_is_known() {
        let mut e = Engine::new(cfg());
        let fx = e.action(Action::GroupSelect { id: "g2".into() }, Source::Web, Instant::now());
        assert!(motors(&fx).iter().all(|(s, v)| !(*v == 0 && *s < 4 && e.target(*s).is_some())), "targets with unknown level stay put");
    }

    #[test]
    fn snapshot_has_four_slots_and_names() {
        let (e, t0) = engine();
        let s = e.snapshot(t0);
        assert_eq!(s.slots.len(), 4);
        assert_eq!(s.slots[0].name, "Chat");
        assert_eq!(s.active_group.as_deref(), Some("g1"));
        let j = serde_json::to_value(&s).unwrap();
        assert_eq!(j["slots"][0]["target"]["kind"], "cell");
        assert_eq!(j["connections"]["wavelink"], "disconnected");
    }

    // ------------------------------------------------------------ monitoring

    fn mon_matrix() -> Matrix {
        let mut m = matrix();
        m.channels.push(MChannel {
            id: "mic".into(),
            name: "Chat Mic".into(),
            kind: "Hardware".into(),
            level: 1.0,
            muted: false,
            mixes: vec![MCell { id: "m1".into(), level: 0.5, muted: false }],
        });
        m
    }

    fn mon_cfg() -> Config {
        let mut c = cfg();
        c.monitoring.mic_channel = "Chat Mic".into();
        c.monitoring.monitor_mix = "Personal".into();
        c.monitoring_autofilled = true;
        c.groups[0].slots[0].channel = Some("mic".into()); // slot 1 of g1 = the mic in the monitor mix
        c
    }

    fn mon_engine() -> (Engine, Instant) {
        let t0 = Instant::now();
        let mut e = Engine::new(mon_cfg());
        e.audio_event(AudioEvent::Matrix(mon_matrix()), t0);
        (e, t0)
    }

    fn mic_cell() -> Target {
        Target::Cell { channel: "mic".into(), mix: "m1".into() }
    }

    fn mutes(fx: &[Effect]) -> Vec<(Target, bool)> {
        fx.iter().filter_map(|f| if let Effect::Audio(AudioCmd::SetMuted { target, muted }) = f { Some((target.clone(), *muted)) } else { None }).collect()
    }

    fn monitor_volumes(fx: &[Effect]) -> Vec<u8> {
        fx.iter().filter_map(|f| if let Effect::Controller(ControllerCmd::MicMonitor(v)) = f { Some(*v) } else { None }).collect()
    }

    fn devices(fx: &[Effect]) -> Vec<DeviceConfig> {
        fx.iter().filter_map(|f| if let Effect::Controller(ControllerCmd::ApplyDevice(d)) = f { Some(d.clone()) } else { None }).collect()
    }

    fn persisted(fx: &[Effect]) -> Option<Config> {
        fx.iter().rev().find_map(|f| if let Effect::PersistConfig(c) = f { Some((**c).clone()) } else { None })
    }

    fn unmute_event(muted: bool) -> AudioEvent {
        AudioEvent::Channel(ChannelPatch { id: "mic".into(), mixes: vec![CellPatch { id: "m1".into(), level: None, muted: Some(muted) }], ..Default::default() })
    }

    fn level_event(level: f32) -> AudioEvent {
        AudioEvent::Channel(ChannelPatch { id: "mic".into(), mixes: vec![CellPatch { id: "m1".into(), level: Some(level), muted: None }], ..Default::default() })
    }

    fn direct() -> Action {
        Action::MonitoringMode { mode: ModeArg::Direct }
    }

    #[test]
    fn direct_switch_mutes_the_cell_routes_the_mic_and_persists() {
        let (mut e, t0) = mon_engine();
        let fx = e.action(direct(), Source::Web, t0 + ms(100));
        assert_eq!(mutes(&fx), vec![(mic_cell(), true)]);
        let d = &devices(&fx)[0];
        assert!(d.routing["mic"].contains(&"headphones".to_string()));
        assert_eq!(d.volumes["mic_monitor"], 128, "level 0.5 -> 128 of 255");
        let saved = persisted(&fx).unwrap();
        assert_eq!(saved.monitoring.mode, MonitorMode::Direct);
        assert_eq!(saved.monitoring.saved_muted, Some(false));
        assert_eq!(e.snapshot(t0).monitoring.volume, 128);
    }

    #[test]
    fn the_wave_link_slider_drives_mic_monitor_live_with_curve_and_trim() {
        let (mut e, t0) = mon_engine();
        e.action(direct(), Source::Web, t0 + ms(100));
        let fx = e.audio_event(level_event(0.25), t0 + ms(2000));
        assert_eq!(monitor_volumes(&fx), vec![64]);
        e.cfg.monitoring.trim_db = -6.0;
        let fx = e.audio_event(level_event(0.6), t0 + ms(2100));
        assert_eq!(monitor_volumes(&fx), vec![77], "0.6 of full scale, -6 dB: 153 * 0.5012");
        // fast slider moves are rate limited and the newest value wins
        let a = e.audio_event(level_event(0.7), t0 + ms(2200));
        let b = e.audio_event(level_event(0.8), t0 + ms(2210));
        assert_eq!(monitor_volumes(&a).len() + monitor_volumes(&b).len(), 1);
        let fx = e.tick(t0 + ms(2300));
        assert_eq!(monitor_volumes(&fx), vec![(255.0f32 * 0.8 * 0.501_187).round() as u8]);
    }

    #[test]
    fn a_mute_pressed_in_wave_link_mutes_the_direct_signal_not_the_cell() {
        let (mut e, t0) = mon_engine();
        e.action(direct(), Source::Web, t0 + ms(100));
        // later than the guard window: this is the user
        let fx = e.audio_event(unmute_event(false), t0 + ms(2000));
        assert_eq!(mutes(&fx), vec![(mic_cell(), true)], "the cell stays muted by the bridge");
        assert_eq!(monitor_volumes(&fx), vec![0], "the direct signal is muted");
        let s = e.snapshot(t0 + ms(2000));
        assert!(s.monitoring.user_mute && s.slots[0].muted, "slot and status show the user's mute");
        // pressing again unmutes the direct signal
        let fx = e.audio_event(unmute_event(false), t0 + ms(5000));
        assert_eq!(monitor_volumes(&fx), vec![128]);
        assert!(!e.snapshot(t0 + ms(5000)).monitoring.user_mute);
        assert!(persisted(&fx).is_some_and(|c| !c.monitoring.user_mute));
    }

    #[test]
    fn an_unmute_right_after_our_own_mute_is_not_the_user() {
        let (mut e, t0) = mon_engine();
        e.action(direct(), Source::Web, t0 + ms(100));
        let fx = e.audio_event(unmute_event(false), t0 + ms(400)); // stale event inside the guard window
        assert!(monitor_volumes(&fx).is_empty() && !e.snapshot(t0).monitoring.user_mute);
        let fx = e.tick(t0 + ms(1500)); // guard over, still unmuted: re-assert once, silently
        assert_eq!(mutes(&fx), vec![(mic_cell(), true)]);
        assert!(!e.snapshot(t0).monitoring.user_mute);
        assert!(mutes(&e.tick(t0 + ms(1600))).is_empty(), "only once");
    }

    #[test]
    fn mute_on_the_mic_slot_acts_on_the_direct_signal() {
        let (mut e, t0) = mon_engine();
        e.action(direct(), Source::Web, t0 + ms(100));
        let fx = e.action(Action::SlotMuteToggle { slot: 0 }, Source::Goxlr, t0 + ms(2000));
        assert!(mutes(&fx).is_empty(), "no Wave Link mute: the cell is already muted by the bridge");
        assert_eq!(monitor_volumes(&fx), vec![0]);
        let view = fx.iter().find_map(|f| if let Effect::Controller(ControllerCmd::SetSlots { slots, .. }) = f { Some(slots.clone()) } else { None }).unwrap();
        assert!(view[0].muted, "the LED shows the user's mute");
        // other slots keep their normal behaviour
        let fx = e.action(Action::SlotMuteToggle { slot: 1 }, Source::Goxlr, t0 + ms(2100));
        assert_eq!(mutes(&fx).len(), 1);
    }

    #[test]
    fn in_wavelink_mode_the_mic_slot_is_a_normal_slot() {
        let (mut e, t0) = mon_engine();
        let fx = e.action(Action::SlotMuteToggle { slot: 0 }, Source::Goxlr, t0 + ms(100));
        assert_eq!(mutes(&fx), vec![(mic_cell(), true)]);
        assert!(monitor_volumes(&fx).is_empty());
    }

    #[test]
    fn back_to_wavelink_restores_the_state_before_the_switch() {
        for before in [false, true] {
            let (mut e, t0) = mon_engine();
            e.audio_event(unmute_event(before), t0 + ms(10));
            e.action(direct(), Source::Web, t0 + ms(100));
            assert_eq!(e.config().monitoring.saved_muted, Some(before));
            let fx = e.action(Action::MonitoringMode { mode: ModeArg::Wavelink }, Source::Web, t0 + ms(3000));
            assert_eq!(mutes(&fx), vec![(mic_cell(), before)]);
            let d = &devices(&fx)[0];
            assert!(!d.routing["mic"].contains(&"headphones".to_string()));
            assert_eq!(d.volumes["mic_monitor"], 0);
            assert_eq!(persisted(&fx).unwrap().monitoring.mode, MonitorMode::Wavelink);
        }
    }

    #[test]
    fn toggle_flips_the_mode() {
        let (mut e, t0) = mon_engine();
        e.action(Action::MonitoringMode { mode: ModeArg::Toggle }, Source::Streamdeck, t0 + ms(100));
        assert_eq!(e.config().monitoring.mode, MonitorMode::Direct);
        e.action(Action::MonitoringMode { mode: ModeArg::Toggle }, Source::Streamdeck, t0 + ms(200));
        assert_eq!(e.config().monitoring.mode, MonitorMode::Wavelink);
    }

    #[test]
    fn the_mode_survives_a_restart_and_is_set_again() {
        let mut c = mon_cfg();
        c.monitoring.mode = MonitorMode::Direct;
        c.monitoring.saved_muted = Some(false);
        let t0 = Instant::now();
        let mut e = Engine::new(c);
        assert!(e.effective_device().routing["mic"].contains(&"headphones".to_string()), "the device is written in direct mode right away");
        let fx = e.audio_event(AudioEvent::Matrix(mon_matrix()), t0);
        assert_eq!(mutes(&fx), vec![(mic_cell(), true)], "the cell is muted again after the restart");
        assert_eq!(monitor_volumes(&fx), vec![128]);
        assert_eq!(e.config().monitoring.saved_muted, Some(false), "the state before the switch is not overwritten");
    }

    #[test]
    fn after_a_goxlr_reset_the_effective_device_still_has_direct_monitoring() {
        let (mut e, t0) = mon_engine();
        e.action(direct(), Source::Web, t0 + ms(100));
        e.audio_event(level_event(0.25), t0 + ms(2000));
        let d = e.effective_device();
        assert!(d.routing["mic"].contains(&"headphones".to_string()));
        assert_eq!(d.volumes["mic_monitor"], 64, "the adapter rewrites the current level, not a stale one");
        let fx = e.action(Action::DeviceReapply, Source::Web, t0 + ms(2100));
        assert_eq!(devices(&fx)[0], d);
    }

    #[test]
    fn without_a_cell_there_is_nothing_to_mute() {
        let t0 = Instant::now();
        let mut m = mon_matrix();
        m.channels.iter_mut().find(|c| c.id == "mic").unwrap().mixes.clear();
        let mut e = Engine::new(mon_cfg());
        e.audio_event(AudioEvent::Matrix(m), t0);
        let fx = e.action(direct(), Source::Web, t0 + ms(100));
        assert!(mutes(&fx).is_empty());
        assert_eq!(devices(&fx)[0].volumes["mic_monitor"], 255, "no slider to follow: full level");
        let s = e.snapshot(t0).monitoring;
        assert!(s.resolved && !s.cell_present);
    }

    #[test]
    fn unknown_names_refuse_direct_mode() {
        let t0 = Instant::now();
        let mut c = mon_cfg();
        c.monitoring.mic_channel = "Does not exist".into();
        let mut e = Engine::new(c);
        e.audio_event(AudioEvent::Matrix(mon_matrix()), t0);
        let fx = e.action(direct(), Source::Web, t0 + ms(100));
        assert!(fx.iter().any(|f| matches!(f, Effect::Log(LogLevel::Warn, _))));
        assert_eq!(e.config().monitoring.mode, MonitorMode::Wavelink);
        assert!(devices(&fx).is_empty() && mutes(&fx).is_empty());
    }

    #[test]
    fn a_clean_exit_restores_wave_link_logs_it_and_keeps_the_mode() {
        let (mut e, t0) = mon_engine();
        e.action(direct(), Source::Web, t0 + ms(100));
        let fx = e.shutdown();
        assert_eq!(mutes(&fx), vec![(mic_cell(), false)], "never left muted silently");
        assert!(!devices(&fx)[0].routing["mic"].contains(&"headphones".to_string()));
        assert!(fx.iter().any(|f| matches!(f, Effect::Log(LogLevel::Info, m) if m.contains("Beenden"))));
        assert_eq!(e.config().monitoring.mode, MonitorMode::Direct, "the stored mode survives");
        // nothing to undo in wavelink mode
        let (mut e2, _) = mon_engine();
        assert!(e2.shutdown().is_empty());
    }

    #[test]
    fn matrix_refresh_after_a_wave_link_restart_mutes_the_cell_again() {
        let (mut e, t0) = mon_engine();
        e.action(direct(), Source::Web, t0 + ms(100));
        let fx = e.audio_event(AudioEvent::Matrix(mon_matrix()), t0 + ms(9000)); // fresh matrix: cell unmuted again
        assert_eq!(mutes(&fx), vec![(mic_cell(), true)]);
    }

    #[test]
    fn autofill_presets_monitoring_names_once() {
        let mut c = Config::default();
        c.autofill_done = true;
        let m = mon_matrix();
        let filled = autofill_monitoring(&c, &m).unwrap();
        assert_eq!(filled.monitoring.mic_channel, "Chat Mic");
        assert_eq!(filled.monitoring.monitor_mix, "Personal");
        assert!(autofill_monitoring(&filled, &m).is_none());
        assert!(filled.validate().is_empty());
    }

    // ------------------------------------------------------------ fader LEDs

    fn gyr() -> Vec<ColourStop> {
        [(0.0, "#00FF00"), (0.5, "#FFFF00"), (1.0, "#FF0000")].iter().map(|(p, c)| ColourStop { pos: *p, color: (*c).into() }).collect()
    }

    fn two(a: &str, b: &str) -> Vec<ColourStop> {
        vec![ColourStop { pos: 0.0, color: a.into() }, ColourStop { pos: 1.0, color: b.into() }]
    }

    fn with_cfg(e: &mut Engine, t: Instant, f: impl FnOnce(&mut Config)) -> Vec<Effect> {
        let mut c = e.config().clone();
        f(&mut c);
        e.set_config(c, t)
    }

    fn amps(fx: &[Effect]) -> Option<Option<[f32; SLOTS]>> {
        fx.iter().rev().find_map(|f| if let Effect::LevelSim(a) = f { Some(*a) } else { None })
    }

    fn key(ch: &str, mix: &str) -> MeterKey {
        MeterKey { kind: "channel".into(), id: ch.into(), sub: Some(mix.into()) }
    }

    /// Level simulation on, every bar in the meter style that showed a jumping bar on the device.
    fn levelsim_engine() -> (Engine, Instant) {
        let (mut e, t0) = engine();
        with_cfg(&mut e, t0 + ms(10), |c| {
            c.display.level_sim = true;
            c.display.fader_led = FaderLed { style: FaderStyle::GradientMeter, ..FaderLed::default() };
        });
        (e, t0)
    }

    #[test]
    fn levelsim_amplitude_keeps_the_db_and_puts_full_scale_at_the_tested_maximum() {
        assert_eq!(levelsim_amplitude(0.0), 0.0);
        assert_eq!(levelsim_amplitude(-1.0), 0.0);
        assert!((levelsim_amplitude(1.0) - LEVELSIM_MAX_AMPLITUDE).abs() < 1e-6);
        assert!((levelsim_amplitude(2.0) - LEVELSIM_MAX_AMPLITUDE).abs() < 1e-6, "never above the maximum");
        // -30 dBFS in Wave Link = 30 dB below the maximum
        assert!((levelsim_amplitude(0.5) - LEVELSIM_MAX_AMPLITUDE * 10f32.powf(-1.5)).abs() < 1e-6);
    }

    #[test]
    fn sensitivity_and_range_shape_the_fill_and_never_pass_the_ceiling() {
        let d = MeterTune::default();
        assert!((levelsim_fill(0.5, &d) - 0.5).abs() < 1e-6, "default: Wave Link scale 1:1");
        // +12 dB: a quiet source (-36 dBFS = 0.4) swings further
        let hot = MeterTune { gain_db: 12.0, ..d.clone() };
        assert!((levelsim_fill(0.4, &hot) - 0.6).abs() < 1e-5);
        // range from -36 dB: -48 dBFS is an empty bar, -18 dBFS half full
        let narrow = MeterTune { floor_db: -36.0, ..d.clone() };
        assert_eq!(levelsim_fill(0.2, &narrow), 0.0);
        assert!((levelsim_fill(0.7, &narrow) - 0.5).abs() < 1e-5);
        // gain cannot push past full: the amplitude stays at the tested maximum
        let max = MeterTune { gain_db: 20.0, ..d.clone() };
        assert_eq!(levelsim_fill(1.0, &max), 1.0);
        assert!((levelsim_amplitude_for_fill(levelsim_fill(1.0, &max)) - LEVELSIM_MAX_AMPLITUDE).abs() < 1e-6);
        assert!(LEVELSIM_MAX_AMPLITUDE < crate::audio_out::MAX_AMPLITUDE, "below the -12 dBFS hard cap");
        assert_eq!(levelsim_fill(0.0, &max), 0.0, "silence stays silence, whatever the gain");
        // out-of-range values from a hand-edited file are clamped, not trusted
        let wild = MeterTune { gain_db: 99.0, floor_db: 0.0, ..d };
        assert!(levelsim_fill(0.5, &wild) <= 1.0);
    }

    #[test]
    fn the_bar_rises_at_once_holds_peaks_and_falls_with_the_release_time() {
        let t0 = Instant::now();
        let tune = MeterTune { release_ms: 1000, hold_ms: 200, ..MeterTune::default() };
        let mut e = MeterEnv::default();
        assert_eq!(e.step(0.8, t0, &tune), 0.8, "attack is immediate");
        assert_eq!(e.step(0.1, t0 + ms(100), &tune), 0.8, "held");
        let f = e.step(0.1, t0 + ms(300), &tune);
        assert!((f - 0.7).abs() < 0.01, "after the hold it falls 1 bar per 1000 ms, got {f}");
        let f = e.step(0.1, t0 + ms(2000), &tune);
        assert!((f - 0.1).abs() < 1e-6, "never below the current level");
        // without release and hold it simply follows
        let mut e = MeterEnv::default();
        let none = MeterTune::default();
        e.step(0.9, t0, &none);
        assert_eq!(e.step(0.2, t0 + ms(10), &none), 0.2);
    }

    #[test]
    fn a_falling_bar_is_sent_at_most_every_25_ms_a_rise_at_once() {
        let (mut e, t0) = levelsim_engine();
        with_cfg(&mut e, t0 + ms(20), |c| c.display.fader_led.meter.release_ms = 2000);
        e.audio_event(AudioEvent::Meter(vec![(key("c1", "m1"), 1.0)]), t0 + ms(400));
        let fx = e.audio_event(AudioEvent::Meter(vec![(key("c1", "m1"), 0.0)]), t0 + ms(405));
        assert!(amps(&fx).is_none(), "falling, 5 ms after the last send");
        let fx = e.tick(t0 + ms(430));
        let a = amps(&fx).unwrap().unwrap()[0];
        assert!(a > 0.0 && a < LEVELSIM_MAX_AMPLITUDE, "release: still falling, got {a}");
        let fx = e.audio_event(AudioEvent::Meter(vec![(key("c1", "m1"), 1.0)]), t0 + ms(432));
        assert!((amps(&fx).unwrap().unwrap()[0] - LEVELSIM_MAX_AMPLITUDE).abs() < 1e-6, "a rise is not delayed");
        assert!(e.snapshot(t0 + ms(432)).slots[0].sim_fill == Some(1.0));
    }

    #[test]
    fn levelsim_follows_the_meter_of_each_slot_and_subscribes_exactly_those() {
        let (mut e, t0) = engine();
        let fx = with_cfg(&mut e, t0 + ms(10), |c| {
            c.display.level_sim = true;
            c.display.fader_led = FaderLed { style: FaderStyle::GradientMeter, ..FaderLed::default() };
        });
        // the faders go to Game/Chat/Music/Sample and those channels are routed nowhere
        let dev = fx.iter().find_map(|f| if let Effect::Controller(ControllerCmd::ApplyDevice(d)) = f { Some(d.clone()) } else { None }).expect("device rewritten");
        assert_eq!(dev.faders, ["game", "chat", "music", "sample"].map(String::from));
        assert!(crate::levelsim::routed_inputs(&dev).is_empty());
        let subs: Vec<MeterKey> = ["c1", "c2", "c3", "c4"].iter().map(|c| key(c, "m1")).collect();
        assert!(fx.contains(&Effect::Audio(AudioCmd::Meters(subs))));
        assert_eq!(amps(&fx), Some(Some([0.0; 4])), "a fresh source starts silent");
        // past the switch gap a level arrives: only that fader's tone rises
        let fx = e.audio_event(AudioEvent::Meter(vec![(key("c2", "m1"), 1.0)]), t0 + ms(400));
        let a = amps(&fx).unwrap().unwrap();
        assert!((a[1] - LEVELSIM_MAX_AMPLITUDE).abs() < 1e-6 && a[0] == 0.0 && a[2] == 0.0 && a[3] == 0.0, "{a:?}");
        // the same values again: nothing new to send
        let fx = e.audio_event(AudioEvent::Meter(vec![(key("c2", "m1"), 1.0)]), t0 + ms(450));
        assert_eq!(amps(&fx), None);
    }

    #[test]
    fn a_group_switch_moves_the_source_and_starts_from_silence_without_the_old_level() {
        let (mut e, t0) = levelsim_engine();
        e.audio_event(AudioEvent::Meter(vec![(key("c2", "m1"), 1.0)]), t0 + ms(400));
        // g2 (channel c1 across mixes): slot 1 now follows c1 in m2
        let fx = e.action(Action::GroupSelect { id: "g2".into() }, Source::Web, t0 + ms(1000));
        assert_eq!(amps(&fx), Some(Some([0.0; 4])), "old level gone at once");
        assert!(fx.iter().any(|f| matches!(f, Effect::Audio(AudioCmd::Meters(m)) if m.contains(&key("c1", "m2")) && !m.contains(&key("c2", "m1")))));
        // a level for the new source within the gap is held back ...
        let fx = e.audio_event(AudioEvent::Meter(vec![(key("c1", "m2"), 1.0)]), t0 + ms(1050));
        assert!(amps(&fx).is_none_or(|a| a.unwrap()[1] == 0.0));
        // ... and fades in once the gap is over (tick)
        let fx = e.tick(t0 + ms(1000) + LEVELSIM_SWITCH_GAP + ms(10));
        assert!((amps(&fx).unwrap().unwrap()[1] - LEVELSIM_MAX_AMPLITUDE).abs() < 1e-6);
        // the old meter value is forgotten: going back does not show it again
        let fx = e.action(Action::GroupSelect { id: "g1".into() }, Source::Web, t0 + ms(3000));
        assert_eq!(amps(&fx).unwrap().unwrap()[1], 0.0);
        let fx = e.tick(t0 + ms(3500));
        assert!(amps(&fx).is_none_or(|a| a.unwrap()[1] == 0.0), "no stale level of c2 after coming back");
    }

    #[test]
    fn empty_and_muted_slots_keep_their_tone_off() {
        let (mut e, t0) = levelsim_engine();
        let fx = with_cfg(&mut e, t0 + ms(20), |c| c.groups[0].slots[3].channel = None);
        assert!(fx.iter().any(|f| matches!(f, Effect::Audio(AudioCmd::Meters(m)) if !m.contains(&key("c4", "m1")) && m.len() == 3)), "an empty slot follows nothing");
        e.action(Action::SlotMuteSet { slot: 0, muted: true }, Source::Web, t0 + ms(30));
        let fx = e.audio_event(AudioEvent::Meter(vec![(key("c1", "m1"), 1.0), (key("c2", "m1"), 1.0)]), t0 + ms(500));
        let a = amps(&fx).unwrap().unwrap();
        assert_eq!(a[0], 0.0, "muted: silent");
        assert!(a[1] > 0.0);
        assert_eq!(a[3], 0.0, "empty slot: silent");
    }

    #[test]
    fn a_non_meter_style_or_switching_off_stops_the_tones() {
        let (mut e, t0) = levelsim_engine();
        e.audio_event(AudioEvent::Meter(vec![(key("c1", "m1"), 1.0)]), t0 + ms(400));
        // slot 0 in the gradient style (no meter): its tone is off, the others go on
        let fx = with_cfg(&mut e, t0 + ms(500), |c| c.groups[0].slots[0].fader_led = Some(FaderLed { style: FaderStyle::Gradient, ..FaderLed::default() }));
        assert_eq!(amps(&fx).unwrap().unwrap()[0], 0.0);
        // switched off: the runner is told to stop, the faders go back to the configured channels
        let fx = with_cfg(&mut e, t0 + ms(600), |c| c.display.level_sim = false);
        assert_eq!(amps(&fx), Some(None));
        let dev = fx.iter().find_map(|f| if let Effect::Controller(ControllerCmd::ApplyDevice(d)) = f { Some(d.clone()) } else { None }).expect("device rewritten");
        assert_eq!(dev.faders, Config::default().device.faders);
        // the feasibility test owns the channels: no live tones while it holds them
        let (mut e, t0) = levelsim_engine();
        let fx = e.set_levelsim(true, true, Some(FaderStyle::GradientMeter), t0 + ms(700));
        assert_eq!(amps(&fx), Some(None));
    }

    #[test]
    fn level_sim_with_a_routed_simulation_channel_is_rejected() {
        let mut c = cfg();
        c.display.level_sim = true;
        assert!(!c.validate().iter().any(|e| e.contains("level_sim")), "{:?}", c.validate());
        // the layout itself never routes the four channels; a hand-made routing is rejected anyway
        c.device.routing.insert("music".into(), vec!["headphones".into()]);
        let errs = c.validate();
        assert!(errs.iter().any(|e| e.contains("festen Belegung") && e.contains("music -> headphones")), "{errs:?}");
    }
    // ------------------------------------------------ target actions

    fn tgt(target: TargetSel, op: TargetOp) -> Action {
        Action::Target { target, op, phase: Phase::Tap, long_press_all: false, direct_monitor: None }
    }

    fn mute(mode: MuteMode) -> TargetOp {
        TargetOp::Mute { mode }
    }

    fn cell(channel: &str, mix: &str) -> TargetSel {
        TargetSel::Cell { channel: channel.into(), mix: mix.into() }
    }

    fn levels_of(fx: &[Effect]) -> Vec<(Target, f32)> {
        fx.iter().filter_map(|f| if let Effect::Audio(AudioCmd::SetLevel { target, level }) = f { Some((target.clone(), *level)) } else { None }).collect()
    }

    fn led_of(fx: &[Effect], button: &str) -> Option<(bool, String)> {
        fx.iter().rev().find_map(|f| match f {
            Effect::Controller(ControllerCmd::SetSlots { leds, .. }) => leds.iter().find(|l| l.button == button).map(|l| (l.on, l.colour.clone())),
            _ => None,
        })
    }

    fn press(e: &mut Engine, button: &str, down: bool, t: Instant) -> Vec<Effect> {
        e.controller_event(ControllerEvent::Button { name: button.into(), pressed: down }, t)
    }

    #[test]
    fn a_cell_mute_by_name_goes_to_wave_link_and_the_button_led_follows() {
        let (mut e, t0) = engine();
        with_cfg(&mut e, t0 + ms(1), |c| {
            c.buttons.insert("Bleep".into(), tgt(cell("Music", "Stream"), mute(MuteMode::Toggle)));
        });
        let fx = press(&mut e, "Bleep", true, t0 + ms(10));
        assert_eq!(mutes(&fx), vec![(Target::Cell { channel: "c2".into(), mix: "m2".into() }, true)]);
        assert_eq!(led_of(&fx, "Bleep"), Some((true, "#FF3B30".into())), "red while muted");
        press(&mut e, "Bleep", false, t0 + ms(60));
        let fx = press(&mut e, "Bleep", true, t0 + ms(200));
        assert_eq!(mutes(&fx), vec![(Target::Cell { channel: "c2".into(), mix: "m2".into() }, false)]);
        // a change made in Wave Link shows on the button too
        let fx = e.audio_event(
            AudioEvent::Channel(ChannelPatch { id: "c2".into(), mixes: vec![CellPatch { id: "m2".into(), level: None, muted: Some(true) }], ..ChannelPatch::default() }),
            t0 + ms(400),
        );
        assert_eq!(led_of(&fx, "Bleep"), Some((true, "#FF3B30".into())));
    }

    #[test]
    fn a_row_is_the_channel_master_and_shows_mixed_when_muted_in_some_mixes() {
        let (mut e, t0) = engine();
        with_cfg(&mut e, t0 + ms(1), |c| {
            c.buttons.insert("Bleep".into(), tgt(TargetSel::Row { channel: "Chat".into() }, mute(MuteMode::Toggle)));
        });
        // Chat is muted in one mix only: the button shows "partly"
        let fx = e.action(tgt(cell("Chat", "Stream"), mute(MuteMode::On)), Source::Web, t0 + ms(10));
        assert_eq!(led_of(&fx, "Bleep"), Some((true, MIXED_COLOUR.into())));
        // toggling a mixed row mutes everything (the master)
        let fx = press(&mut e, "Bleep", true, t0 + ms(20));
        assert_eq!(mutes(&fx), vec![(Target::Channel { channel: "c1".into() }, true)]);
        assert_eq!(led_of(&fx, "Bleep"), Some((true, "#FF3B30".into())));
        press(&mut e, "Bleep", false, t0 + ms(40));
        let fx = press(&mut e, "Bleep", true, t0 + ms(60));
        assert_eq!(mutes(&fx), vec![(Target::Channel { channel: "c1".into() }, false)], "only the master; the cell stays as the user set it");
    }

    #[test]
    fn hold_mutes_while_pressed_and_restores_the_state_before() {
        let (mut e, t0) = engine();
        with_cfg(&mut e, t0 + ms(1), |c| {
            c.buttons.insert(
                "Bleep".into(),
                tgt(TargetSel::Set { cells: vec![CellName { channel: "Chat".into(), mix: "Personal".into() }, CellName { channel: "Chat".into(), mix: "Stream".into() }] }, mute(MuteMode::Hold)),
            );
        });
        e.action(tgt(cell("Chat", "Stream"), mute(MuteMode::On)), Source::Web, t0 + ms(5)); // one was muted before
        let fx = press(&mut e, "Bleep", true, t0 + ms(10));
        assert_eq!(mutes(&fx), vec![(Target::Cell { channel: "c1".into(), mix: "m1".into() }, true)]);
        let fx = press(&mut e, "Bleep", false, t0 + ms(800));
        assert_eq!(mutes(&fx), vec![(Target::Cell { channel: "c1".into(), mix: "m1".into() }, false)], "the one muted before stays muted");
        // a tap (web UI) on a hold action toggles
        let fx = e.action(tgt(cell("Chat", "Personal"), mute(MuteMode::Hold)), Source::Web, t0 + ms(900));
        assert_eq!(mutes(&fx), vec![(Target::Cell { channel: "c1".into(), mix: "m1".into() }, true)]);
    }

    #[test]
    fn a_long_press_mutes_the_whole_channel_and_the_next_press_lifts_it() {
        let (mut e, t0) = engine();
        let a = Action::Target { target: cell("Chat", "Stream"), op: mute(MuteMode::Toggle), phase: Phase::Tap, long_press_all: true, direct_monitor: None };
        with_cfg(&mut e, t0 + ms(1), |c| {
            c.buttons.insert("Bleep".into(), a.clone());
        });
        // short press: acts on release, on the cell only
        assert!(mutes(&press(&mut e, "Bleep", true, t0 + ms(10))).is_empty(), "waits for the release");
        let fx = press(&mut e, "Bleep", false, t0 + ms(300));
        assert_eq!(mutes(&fx), vec![(Target::Cell { channel: "c1".into(), mix: "m2".into() }, true)]);
        press(&mut e, "Bleep", true, t0 + ms(400));
        press(&mut e, "Bleep", false, t0 + ms(500)); // unmuted again
        // long press: after LONG_PRESS the channel master is muted, the release changes nothing more
        press(&mut e, "Bleep", true, t0 + ms(1000));
        assert!(mutes(&e.tick(t0 + ms(1400))).is_empty());
        let fx = e.tick(t0 + ms(1000) + LONG_PRESS + ms(10));
        assert_eq!(mutes(&fx), vec![(Target::Channel { channel: "c1".into() }, true)]);
        assert!(mutes(&press(&mut e, "Bleep", false, t0 + ms(2500))).is_empty());
        assert_eq!(led_of(&e.tick(t0 + ms(2600)), "Bleep").or(Some((true, "#FF3B30".into()))), Some((true, "#FF3B30".into())));
        // the next short press lifts "everywhere" and does not toggle the cell
        press(&mut e, "Bleep", true, t0 + ms(3000));
        let fx = press(&mut e, "Bleep", false, t0 + ms(3200));
        assert_eq!(mutes(&fx), vec![(Target::Channel { channel: "c1".into() }, false)]);
    }

    fn blink_of(e: &Engine, name: &str) -> (bool, bool, String) {
        let l = e.leds(&e.views()).into_iter().find(|l| l.button == name).unwrap();
        (l.on, l.blink, l.colour)
    }

    #[test]
    fn a_latency_run_forwards_motor_travel_and_restores_level_and_fader() {
        let (mut e, t0) = engine();
        let level = e.matrix.level(&e.target(0).unwrap()).unwrap();
        e.controller_event(ControllerEvent::FaderMoved { slot: 0, value: 100 }, t0 + ms(1000));
        let start = e.latency_begin(0).unwrap();
        assert!(start.abs_diff(100) <= 1, "{start}");
        let level = e.latency_slot.map(|(_, l)| l).unwrap_or(level);
        assert_eq!(motors(&e.latency_motor(0, 120, t0 + ms(2000))), vec![(0, 120)]);
        let fx = e.controller_event(ControllerEvent::FaderMoved { slot: 0, value: 110 }, t0 + ms(2010));
        assert!(fx.iter().any(|f| matches!(f, Effect::Audio(AudioCmd::SetLevel { .. }))), "travel counts as a hand during the run");
        let fx = e.latency_end(t0 + ms(2100));
        assert_eq!(e.matrix.level(&e.target(0).unwrap()), Some(level), "level restored");
        assert!(!motors(&fx).is_empty(), "the motor follows");
        assert!(e.latency_begin(9).is_err());
        // afterwards motor travel is not forwarded any more
        e.latency_slot = None;
        e.motor(0, 40, t0 + ms(3000), &mut Vec::new());
        let fx = e.controller_event(ControllerEvent::FaderMoved { slot: 0, value: 60 }, t0 + ms(3010));
        assert!(!fx.iter().any(|f| matches!(f, Effect::Audio(AudioCmd::SetLevel { .. }))));
    }

    fn device_mutes(fx: &[Effect]) -> Vec<bool> {
        fx.iter().filter_map(|f| if let Effect::Controller(ControllerCmd::MicDeviceMute(m)) = f { Some(*m) } else { None }).collect()
    }

    /// Bleep = fader mute of slot 0 (a button like the fader mute buttons).
    fn slot_button(e: &mut Engine, t0: Instant) {
        with_cfg(e, t0 + ms(1), |c| {
            c.buttons.insert("Bleep".into(), Action::SlotMuteToggle { slot: 0 });
        });
    }

    #[test]
    fn a_fader_mute_button_acts_on_release_and_the_fader_stays() {
        let (mut e, t0) = engine();
        slot_button(&mut e, t0);
        let t = e.target(0).unwrap();
        assert!(mutes(&press(&mut e, "Bleep", true, t0 + ms(10))).is_empty(), "nothing on press");
        let fx = press(&mut e, "Bleep", false, t0 + ms(100));
        assert_eq!(mutes(&fx), vec![(t.clone(), true)]);
        assert!(motors(&fx).is_empty(), "the fader does not move");
        assert_eq!(blink_of(&e, "Bleep"), (true, false, "#FF3B30".to_string()), "solid red");
        press(&mut e, "Bleep", true, t0 + ms(200));
        let fx = press(&mut e, "Bleep", false, t0 + ms(300));
        assert_eq!(mutes(&fx), vec![(t, false)]);
    }

    #[test]
    fn a_long_fader_mute_press_mutes_everywhere_flashes_and_one_press_ends_it() {
        let (mut e, t0) = engine();
        slot_button(&mut e, t0);
        let channel = match e.target(0).unwrap() {
            Target::Cell { channel, .. } | Target::Channel { channel } => channel,
            Target::Mix { .. } => panic!("the test group uses channels"),
        };
        press(&mut e, "Bleep", true, t0 + ms(10));
        let fx = e.tick(t0 + ms(10) + LONG_PRESS + ms(10));
        assert_eq!(mutes(&fx), vec![(Target::Channel { channel: channel.clone() }, true)]);
        assert!(motors(&fx).is_empty(), "the fader does not move");
        assert_eq!(blink_of(&e, "Bleep"), (true, true, "#FF3B30".to_string()));
        assert!(mutes(&press(&mut e, "Bleep", false, t0 + ms(900))).is_empty(), "release after a long press does nothing");
        press(&mut e, "Bleep", true, t0 + ms(1000));
        let fx = press(&mut e, "Bleep", false, t0 + ms(1100));
        assert!(mutes(&fx).contains(&(Target::Channel { channel }, false)));
        assert!(!blink_of(&e, "Bleep").1);
    }

    #[test]
    fn the_api_action_still_toggles_at_once() {
        let (mut e, t0) = engine();
        let t = e.target(0).unwrap();
        let fx = e.action(Action::SlotMuteToggle { slot: 0 }, Source::Streamdeck, t0 + ms(10));
        assert_eq!(mutes(&fx), vec![(t, true)]);
    }

    #[test]
    fn device_mute_is_off_by_default_and_follows_the_master_when_enabled() {
        let (mut e, t0) = mon_engine();
        e.audio_event(AudioEvent::State(ConnState::Connected), t0);
        e.controller_event(ControllerEvent::State(ConnState::Connected), t0);
        let mic = Target::Channel { channel: "mic".into() };
        e.matrix.set_muted(&mic, true);
        assert!(device_mutes(&e.tick(t0 + ms(10))).is_empty(), "default: off");
        with_cfg(&mut e, t0 + ms(20), |c| c.monitoring.device_mute_on_all = true);
        assert_eq!(device_mutes(&e.tick(t0 + ms(30))), vec![true]);
        assert!(device_mutes(&e.tick(t0 + ms(40))).is_empty(), "only on a change");
        assert!(e.snapshot(t0 + ms(40)).monitoring.device_muted);
        // lifted anywhere (here: in Wave Link): the device opens as well
        e.matrix.set_muted(&mic, false);
        assert_eq!(device_mutes(&e.tick(t0 + ms(50))), vec![false]);
        assert!(!e.snapshot(t0 + ms(50)).monitoring.device_muted);
    }

    #[test]
    fn device_mute_comes_back_after_a_reconnect_and_ends_when_the_option_is_switched_off() {
        let (mut e, t0) = mon_engine();
        e.audio_event(AudioEvent::State(ConnState::Connected), t0);
        e.controller_event(ControllerEvent::State(ConnState::Connected), t0);
        with_cfg(&mut e, t0 + ms(1), |c| c.monitoring.device_mute_on_all = true);
        e.matrix.set_muted(&Target::Channel { channel: "mic".into() }, true);
        assert_eq!(device_mutes(&e.tick(t0 + ms(10))), vec![true]);
        // the GoXLR came back: writing the configuration unmuted it
        e.controller_event(ControllerEvent::State(ConnState::Connected), t0 + ms(20));
        assert_eq!(device_mutes(&e.tick(t0 + ms(30))), vec![true]);
        with_cfg(&mut e, t0 + ms(40), |c| c.monitoring.device_mute_on_all = false);
        assert_eq!(device_mutes(&e.tick(t0 + ms(50))), vec![false]);
    }

    #[test]
    fn device_mute_also_follows_the_channel_of_the_cough_button() {
        let (mut e, t0) = engine();
        e.audio_event(AudioEvent::State(ConnState::Connected), t0);
        e.controller_event(ControllerEvent::State(ConnState::Connected), t0);
        with_cfg(&mut e, t0 + ms(1), |c| {
            c.monitoring.device_mute_on_all = true;
            c.buttons.insert("MicrophoneMute".into(), Action::Target { target: cell("Chat", "Stream"), op: mute(MuteMode::Toggle), phase: Phase::Tap, long_press_all: true, direct_monitor: None });
        });
        // a mute of the single cell is not "everywhere"
        press(&mut e, "MicrophoneMute", true, t0 + ms(10));
        press(&mut e, "MicrophoneMute", false, t0 + ms(100));
        assert!(device_mutes(&e.tick(t0 + ms(110))).is_empty());
        press(&mut e, "MicrophoneMute", true, t0 + ms(200));
        let mut fx = e.tick(t0 + ms(200) + LONG_PRESS + ms(10));
        fx.extend(e.tick(t0 + ms(200) + LONG_PRESS + ms(20)));
        assert_eq!(device_mutes(&fx), vec![true], "the long press mutes the master");
    }

    fn led(e: &Engine, name: &str) -> LedView {
        e.leds(&e.views()).into_iter().find(|l| l.button == name).unwrap()
    }

    #[test]
    fn colours_without_settings_are_the_old_ones() {
        let (mut e, t0) = engine();
        with_cfg(&mut e, t0 + ms(1), |c| {
            c.buttons.insert("Bleep".into(), Action::SlotMuteToggle { slot: 0 });
        });
        let l = led(&e, "Bleep");
        assert!(!l.on && !l.blink);
        assert_eq!(l.colour2, None, "colour 2 stays black");
        assert_eq!(led(&e, "SamplerClear").colour, "#000000", "no function: dark");
        assert_eq!(led(&e, "Logo").colour, "#4C8DFF");
        assert!(!e.leds(&e.views()).iter().any(|l| l.button.starts_with("Scribble")), "scribbles keep the slot colour");
    }

    #[test]
    fn an_element_changes_the_colour_and_keeps_the_function_of_the_state() {
        let (mut e, t0) = engine();
        let elements = |c: &mut Config| {
            c.buttons.insert("Bleep".into(), Action::Target { target: cell("Chat", "Stream"), op: mute(MuteMode::Toggle), phase: Phase::Tap, long_press_all: true, direct_monitor: None });
            c.lighting.elements.insert("Bleep".into(), LightElement { on: Some("#112233".into()), off: Some("#445566".into()), blink2: Some("#778899".into()), ..Default::default() });
        };
        with_cfg(&mut e, t0 + ms(1), elements);
        let l = led(&e, "Bleep");
        assert_eq!((l.on, l.colour.as_str()), (false, "#445566"), "not muted: own off colour, dimmed");
        press(&mut e, "Bleep", true, t0 + ms(10));
        press(&mut e, "Bleep", false, t0 + ms(100));
        let l = led(&e, "Bleep");
        assert_eq!((l.on, l.colour.as_str(), l.blink), (true, "#112233", false), "the mute still decides");
        press(&mut e, "Bleep", true, t0 + ms(200));
        e.tick(t0 + ms(200) + LONG_PRESS + ms(10));
        let l = led(&e, "Bleep");
        assert!(l.blink);
        assert_eq!(l.colour2.as_deref(), Some("#778899"));
    }

    #[test]
    fn scheme_and_off_style_apply_and_an_element_wins() {
        let (mut e, t0) = engine();
        with_cfg(&mut e, t0 + ms(1), |c| {
            c.buttons.insert("Bleep".into(), Action::ConfigReload);
            c.buttons.insert("SamplerClear".into(), Action::ConfigReload);
            c.lighting.scheme.neutral = "#010101".into();
            c.lighting.scheme.off_style = OffStyle::Bright;
            c.lighting.elements.insert("SamplerClear".into(), LightElement { off_style: Some(OffStyle::Dark), ..Default::default() });
        });
        let l = led(&e, "Bleep");
        assert_eq!((l.on, l.colour.as_str()), (true, "#010101"));
        let l = led(&e, "SamplerClear");
        assert_eq!((l.on, l.colour.as_str()), (false, "#000000"));
    }

    #[test]
    fn a_button_without_a_function_can_be_static_or_off() {
        let (mut e, t0) = engine();
        with_cfg(&mut e, t0 + ms(1), |c| {
            c.lighting.elements.insert("SamplerClear".into(), LightElement { on: Some("#ABCDEF".into()), ..Default::default() });
            c.lighting.elements.insert("Bleep".into(), LightElement { on: Some("#ABCDEF".into()), fixed: Some(crate::model::FixedLight::Off), ..Default::default() });
            c.buttons.remove("Bleep");
        });
        let l = led(&e, "SamplerClear");
        assert_eq!((l.on, l.colour.as_str()), (true, "#ABCDEF"));
        assert_eq!(led(&e, "Bleep").colour, "#000000");
    }

    #[test]
    fn a_colour_test_forces_the_state_ends_by_itself_and_saves_nothing() {
        let (mut e, t0) = engine();
        with_cfg(&mut e, t0 + ms(1), |c| {
            c.buttons.insert("Bleep".into(), Action::SlotMuteToggle { slot: 0 });
        });
        let saved = e.config().clone();
        let mut l = Lighting::default();
        l.elements.insert("Bleep".into(), LightElement { on: Some("#00FF00".into()), blink2: Some("#0000FF".into()), ..Default::default() });
        let fx = e.light_test(l, LightState::Blink, 10, t0 + ms(10));
        assert!(fx.iter().any(|f| matches!(f, Effect::Controller(ControllerCmd::SetSlots { .. }))));
        let v = led(&e, "Bleep");
        assert!(v.blink && v.colour == "#00FF00" && v.colour2.as_deref() == Some("#0000FF"));
        assert_eq!(e.config(), &saved);
        assert!(!e.tick(t0 + ms(10_000)).iter().any(|f| matches!(f, Effect::Controller(ControllerCmd::SetSlots { .. }))));
        assert!(e.tick(t0 + ms(10_011)).iter().any(|f| matches!(f, Effect::Controller(ControllerCmd::SetSlots { .. }))), "back by itself");
        assert!(!led(&e, "Bleep").blink);
    }

    #[test]
    fn long_press_flashes_and_one_press_ends_every_mute_state_like_the_utility() {
        let (mut e, t0) = engine();
        let a = Action::Target { target: cell("Chat", "Stream"), op: mute(MuteMode::Toggle), phase: Phase::Tap, long_press_all: true, direct_monitor: None };
        with_cfg(&mut e, t0 + ms(1), |c| {
            c.buttons.insert("Bleep".into(), a.clone());
        });
        // short press: muted to one mix, solid
        press(&mut e, "Bleep", true, t0 + ms(10));
        press(&mut e, "Bleep", false, t0 + ms(100));
        assert_eq!(blink_of(&e, "Bleep"), (true, false, "#FF3B30".to_string()));
        // long press on top: flashing, also shown to other clients
        press(&mut e, "Bleep", true, t0 + ms(200));
        e.tick(t0 + ms(200) + LONG_PRESS + ms(10));
        assert_eq!(blink_of(&e, "Bleep"), (true, true, "#FF3B30".to_string()));
        assert_eq!(e.snapshot(t0 + ms(800)).muted_all, vec!["c1".to_string()]);
        press(&mut e, "Bleep", false, t0 + ms(900));
        // one short press: master and cell are both open again
        press(&mut e, "Bleep", true, t0 + ms(1000));
        let fx = press(&mut e, "Bleep", false, t0 + ms(1100));
        assert_eq!(
            mutes(&fx),
            vec![(Target::Channel { channel: "c1".into() }, false), (Target::Cell { channel: "c1".into(), mix: "m2".into() }, false)]
        );
        assert_eq!(blink_of(&e, "Bleep").1, false);
        assert!(e.snapshot(t0 + ms(1200)).muted_all.is_empty());
    }

    #[test]
    fn a_master_unmuted_in_wave_link_ends_the_flashing() {
        let (mut e, t0) = engine();
        let a = Action::Target { target: cell("Chat", "Stream"), op: mute(MuteMode::Toggle), phase: Phase::Tap, long_press_all: true, direct_monitor: None };
        with_cfg(&mut e, t0 + ms(1), |c| {
            c.buttons.insert("Bleep".into(), a.clone());
        });
        press(&mut e, "Bleep", true, t0 + ms(10));
        e.tick(t0 + ms(10) + LONG_PRESS + ms(10));
        assert!(blink_of(&e, "Bleep").1);
        e.matrix.set_muted(&Target::Channel { channel: "c1".into() }, false);
        assert_eq!(blink_of(&e, "Bleep"), (false, false, "#4C8DFF".to_string()));
        assert!(e.snapshot(t0 + ms(800)).muted_all.is_empty());
    }

    #[test]
    fn hold_mode_ignores_the_long_press_like_the_utility() {
        let (mut e, t0) = engine();
        let a = Action::Target { target: TargetSel::Row { channel: "Chat".into() }, op: mute(MuteMode::Hold), phase: Phase::Tap, long_press_all: true, direct_monitor: None };
        with_cfg(&mut e, t0 + ms(1), |c| {
            c.buttons.insert("Bleep".into(), a.clone());
        });
        let fx = press(&mut e, "Bleep", true, t0 + ms(10));
        assert_eq!(mutes(&fx), vec![(Target::Channel { channel: "c1".into() }, true)], "acts on press");
        assert!(mutes(&e.tick(t0 + ms(10) + LONG_PRESS + ms(10))).is_empty());
        assert!(!blink_of(&e, "Bleep").1);
        let fx = press(&mut e, "Bleep", false, t0 + ms(900));
        assert_eq!(mutes(&fx), vec![(Target::Channel { channel: "c1".into() }, false)], "open again on release");
    }

    #[test]
    fn muting_the_mic_row_in_direct_mode_also_mutes_the_direct_signal_and_never_touches_the_bridge_cell() {
        let (mut e, t0) = mon_engine();
        e.action(Action::MonitoringMode { mode: ModeArg::Direct }, Source::Web, t0 + ms(10));
        assert!(!e.config().monitoring.user_mute);
        let fx = e.action(tgt(TargetSel::Row { channel: "Chat Mic".into() }, mute(MuteMode::On)), Source::Streamdeck, t0 + ms(3000));
        assert_eq!(mutes(&fx), vec![(Target::Channel { channel: "mic".into() }, true)]);
        assert!(e.config().monitoring.user_mute, "direct signal muted too (default for a whole channel)");
        let fx = e.action(tgt(TargetSel::Row { channel: "Chat Mic".into() }, mute(MuteMode::Off)), Source::Streamdeck, t0 + ms(3100));
        assert_eq!(mutes(&fx), vec![(Target::Channel { channel: "mic".into() }, false)]);
        assert!(!e.config().monitoring.user_mute);
        // only a cell: the direct signal stays, unless asked for
        let only = Action::Target { target: TargetSel::Row { channel: "Chat Mic".into() }, op: mute(MuteMode::On), phase: Phase::Tap, long_press_all: false, direct_monitor: Some(false) };
        e.action(only, Source::Web, t0 + ms(3200));
        assert!(!e.config().monitoring.user_mute);
        // the mic cell in the monitor mix is the bridge's in direct mode: a mute for it is the user's mute
        let fx = e.action(tgt(cell("Chat Mic", "Personal"), mute(MuteMode::Toggle)), Source::Web, t0 + ms(3300));
        assert!(!mutes(&fx).contains(&(mic_cell(), false)), "the bridge mute of the cell is never lifted");
        assert!(e.config().monitoring.user_mute);
    }

    #[test]
    fn level_operations_set_step_and_toggle_between_two_values() {
        let (mut e, t0) = engine();
        let fx = e.action(tgt(TargetSel::Column { mix: "Stream".into() }, TargetOp::Set { value: 0.4 }), Source::Web, t0 + ms(10));
        assert_eq!(levels_of(&fx), vec![(Target::Mix { mix: "m2".into() }, 0.4)]);
        let fx = e.action(tgt(cell("Music", "Personal"), TargetOp::Step { delta: -0.1 }), Source::Goxlr, t0 + ms(20));
        assert_eq!(levels_of(&fx).len(), 1);
        assert!((levels_of(&fx)[0].1 - 0.4).abs() < 1e-5, "0.5 - 0.1");
        let t2 = tgt(cell("Music", "Personal"), TargetOp::Toggle2 { a: 1.0, b: 0.3 });
        assert!((levels_of(&e.action(t2.clone(), Source::Web, t0 + ms(30)))[0].1 - 1.0).abs() < 1e-5);
        assert!((levels_of(&e.action(t2, Source::Web, t0 + ms(40)))[0].1 - 0.3).abs() < 1e-5);
        // the slot that shows the same cell follows with its motor
        let fx = e.action(tgt(cell("Music", "Personal"), TargetOp::Set { value: 0.8 }), Source::Web, t0 + ms(3000));
        assert!(!motors(&fx).is_empty());
    }

    #[test]
    fn an_unknown_name_is_reported_and_changes_nothing() {
        let (mut e, t0) = engine();
        let fx = e.action(tgt(TargetSel::Row { channel: "Gibt es nicht".into() }, mute(MuteMode::On)), Source::Web, t0 + ms(10));
        assert!(mutes(&fx).is_empty());
        assert!(fx.iter().any(|f| matches!(f, Effect::Log(LogLevel::Warn, m) if m.contains("Gibt es nicht"))));
    }

    fn last_slots(fx: &[Effect]) -> Option<Vec<SlotView>> {
        fx.iter().rev().find_map(|f| if let Effect::Controller(ControllerCmd::SetSlots { slots, .. }) = f { Some(slots.clone()) } else { None })
    }

    fn moves(fx: &[Effect]) -> Vec<(usize, u8)> {
        motors(fx)
    }

    #[test]
    fn default_led_is_the_slot_colour_in_gradient_style() {
        let (e, t0) = engine();
        let led = e.snapshot(t0).slots[0].led.clone();
        assert_eq!(led.style, FaderStyle::Gradient);
        assert_eq!((led.colour_one.as_str(), led.colour_two.as_str()), ("#2EBD59", "#2EBD59"));
    }

    #[test]
    fn static_led_writes_first_and_last_stop_and_the_style() {
        let (mut e, t0) = engine();
        let fx = with_cfg(&mut e, t0 + ms(1000), |c| {
            c.groups[0].fader_led = Some(FaderLed { style: FaderStyle::TwoColour, stops: gyr(), ..FaderLed::default() });
        });
        let s = last_slots(&fx).expect("the display is rewritten");
        assert_eq!(s[0].led.style, FaderStyle::TwoColour);
        assert_eq!((s[0].led.colour_one.as_str(), s[0].led.colour_two.as_str()), ("#00FF00", "#FF0000"));
    }

    #[test]
    fn slot_overrides_group_overrides_the_default() {
        let (mut e, t0) = engine();
        with_cfg(&mut e, t0 + ms(1000), |c| {
            c.display.fader_led = FaderLed { stops: two("#111111", "#222222"), ..FaderLed::default() };
        });
        assert_eq!(e.snapshot(t0).slots[0].led.colour_one, "#111111", "global default");
        with_cfg(&mut e, t0 + ms(1100), |c| c.groups[0].fader_led = Some(FaderLed { stops: two("#333333", "#444444"), ..FaderLed::default() }));
        assert_eq!(e.snapshot(t0).slots[0].led.colour_one, "#333333", "group wins over the default");
        with_cfg(&mut e, t0 + ms(1200), |c| c.groups[0].slots[1].fader_led = Some(FaderLed { style: FaderStyle::Meter, stops: two("#555555", "#666666"), ..FaderLed::default() }));
        let s = e.snapshot(t0).slots;
        assert_eq!(s[0].led.colour_one, "#333333");
        assert_eq!((s[1].led.colour_one.as_str(), s[1].led.style), ("#555555", FaderStyle::Meter), "slot wins over the group");
        assert_eq!(s[2].led.colour_one, "#333333");
    }

    #[test]
    fn swap_exchanges_colour_one_and_two() {
        let (mut e, t0) = engine();
        with_cfg(&mut e, t0 + ms(1000), |c| {
            c.display.fader_led = FaderLed { stops: two("#000001", "#000002"), ..FaderLed::default() };
            c.display.fader_led_swap = true;
        });
        let l = e.snapshot(t0).slots[0].led.clone();
        assert_eq!((l.colour_one.as_str(), l.colour_two.as_str()), ("#000002", "#000001"));
    }

    #[test]
    fn relative_led_follows_the_position_and_is_rate_limited() {
        let (mut e, t0) = engine();
        with_cfg(&mut e, t0 + ms(1000), |c| {
            c.groups[0].fader_led = Some(FaderLed { mode: LedMode::Relative, source: LedSource::Position, stops: gyr(), ..FaderLed::default() });
        });
        let t = t0 + ms(3000);
        let fx = e.controller_event(ControllerEvent::FaderMoved { slot: 0, value: 255 }, t);
        assert_eq!(last_slots(&fx).unwrap()[0].led.colour_one, "#FF0000", "top = red");
        // 50 ms later: the colour would change again, but the device is not flooded
        let fx = e.controller_event(ControllerEvent::FaderMoved { slot: 0, value: 128 }, t + ms(50));
        assert!(last_slots(&fx).is_none());
        let fx = e.tick(t + ms(200));
        assert_eq!(last_slots(&fx).unwrap()[0].led.colour_one, "#FFFF00", "the newest colour follows with the next tick");
        // a move inside the same sixteenth does not change the colour: nothing to write
        let fx = e.controller_event(ControllerEvent::FaderMoved { slot: 0, value: 130 }, t + ms(400));
        let fx2 = e.tick(t + ms(600));
        assert!(last_slots(&fx).is_none() && last_slots(&fx2).is_none());
    }

    #[test]
    fn rate_limiting_never_delays_other_display_changes() {
        let (mut e, t0) = engine();
        e.controller_event(ControllerEvent::Button { name: "Fader2Mute".into(), pressed: true }, t0 + ms(2));
        let fx = e.controller_event(ControllerEvent::Button { name: "Fader2Mute".into(), pressed: false }, t0 + ms(5));
        assert!(last_slots(&fx).is_some(), "a mute LED shows at once, even right after the previous write");
    }

    #[test]
    fn level_driven_led_subscribes_to_exactly_the_needed_meters() {
        let (mut e, t0) = engine();
        let fx = with_cfg(&mut e, t0 + ms(1000), |c| {
            c.groups[0].slots[0].fader_led = Some(FaderLed { mode: LedMode::Relative, source: LedSource::Level, stops: gyr(), ..FaderLed::default() });
        });
        let want = MeterKey { kind: "channel".into(), id: "c1".into(), sub: Some("m1".into()) };
        assert!(fx.contains(&Effect::Audio(AudioCmd::Meters(vec![want.clone()]))));
        // a meter value drives the colour
        let fx = e.audio_event(AudioEvent::Meter(vec![(want.clone(), 1.0)]), t0 + ms(2000));
        assert_eq!(last_slots(&fx).unwrap()[0].led.colour_one, "#FF0000");
        let fx = e.audio_event(AudioEvent::Meter(vec![(want.clone(), 0.0)]), t0 + ms(2300));
        assert_eq!(last_slots(&fx).unwrap()[0].led.colour_one, "#00FF00");
        // leaving the group (g2 has no level LED) unsubscribes again
        let fx = e.action(Action::GroupSelect { id: "g2".into() }, Source::Web, t0 + ms(3000));
        assert!(fx.contains(&Effect::Audio(AudioCmd::Meters(vec![]))));
        // a new Wave Link connection starts without subscriptions and asks again
        e.action(Action::GroupSelect { id: "g1".into() }, Source::Web, t0 + ms(3100));
        e.audio_event(AudioEvent::State(ConnState::Disconnected), t0 + ms(3200));
        let fx = e.audio_event(AudioEvent::Matrix(matrix()), t0 + ms(3300));
        assert!(fx.contains(&Effect::Audio(AudioCmd::Meters(vec![want]))));
    }

    #[test]
    fn static_leds_never_subscribe_to_meters() {
        let (mut e, t0) = engine();
        let fx = with_cfg(&mut e, t0 + ms(1000), |c| c.display.fader_led = FaderLed { stops: gyr(), ..FaderLed::default() });
        assert!(!fx.iter().any(|f| matches!(f, Effect::Audio(AudioCmd::Meters(m)) if !m.is_empty())));
    }

    #[test]
    fn led_test_shows_the_setting_sweeps_the_motor_and_restores() {
        let (mut e, t0) = engine();
        let t = t0 + ms(2000);
        let led = FaderLed { mode: LedMode::Static, stops: two("#0000FF", "#FF00FF"), ..FaderLed::default() };
        let fx = e.led_test(2, led.clone(), true, t).unwrap();
        let s = last_slots(&fx).unwrap();
        assert_eq!(s[2].led.colour_one, "#0000FF");
        assert_eq!(s[0].led.colour_one, "#2EBD59", "only the tested slot changes");
        // the sweep moves the motor up, and back to the original position afterwards
        let up = e.tick(t + ms(1500));
        assert_eq!(moves(&up), vec![(2, 255)]);
        let down = e.tick(t + ms(3000));
        assert_eq!(moves(&down).len(), 1);
        assert!(moves(&down)[0].1 < 255);
        let back = e.tick(t + ms(3500));
        assert_eq!(moves(&back), vec![(2, 0)], "the fader returns to where it was (it was at 0: Music has no cell)");
        // after 12 s the test ends by itself and the configured look returns
        let end = e.tick(t + ms(12_100));
        assert_eq!(last_slots(&end).unwrap()[2].led.colour_one, "#2EBD59");
        assert!(e.led_test.is_none());
    }

    #[test]
    fn led_test_can_be_stopped_and_rejects_bad_input() {
        let (mut e, t0) = engine();
        let bad = FaderLed { stops: vec![ColourStop { pos: 0.0, color: "red".into() }, ColourStop { pos: 1.0, color: "#FF0000".into() }], ..FaderLed::default() };
        assert!(e.led_test(0, bad, false, t0).is_err());
        assert!(e.led_test(9, FaderLed::default(), false, t0).is_err());
        let led = FaderLed { stops: two("#010203", "#040506"), ..FaderLed::default() };
        e.led_test(1, led, false, t0 + ms(100)).unwrap();
        assert_eq!(e.snapshot(t0).slots[1].led.colour_one, "#010203");
        e.tick(t0 + ms(300)); // the device write follows the rate limit
        let fx = e.led_test_stop(t0 + ms(500));
        assert_eq!(last_slots(&fx).unwrap()[1].led.colour_one, "#2EBD59");
        assert!(moves(&fx).is_empty(), "no sweep: no motor movement");
        // switching group ends a test as well
        e.led_test(1, FaderLed { stops: two("#010203", "#040506"), ..FaderLed::default() }, false, t0 + ms(600)).unwrap();
        e.action(Action::GroupSelect { id: "g2".into() }, Source::Web, t0 + ms(700));
        assert!(e.led_test.is_none());
    }

    #[test]
    fn sweep_goes_up_holds_and_comes_down() {
        assert_eq!(sweep_value(0.0), 0);
        assert_eq!(sweep_value(1.5), 255);
        assert_eq!(sweep_value(1.7), 255);
        assert!(sweep_value(2.5) > 0 && sweep_value(2.5) < 255);
        assert_eq!(sweep_value(3.3), 0);
    }

    // ------------------------------------------------------------ level simulation

    #[test]
    fn levelsim_test_puts_the_faders_on_the_four_channels_routes_nothing_and_forces_the_style() {
        let (mut e, t0) = engine();
        let fx = e.set_levelsim(true, true, Some(FaderStyle::Meter), t0 + ms(1000));
        let d = &devices(&fx)[0];
        assert_eq!(d.faders, ["game", "chat", "music", "sample"].map(String::from));
        assert!(["game", "chat", "music", "sample"].iter().all(|c| !d.routing.contains_key(*c) && d.volumes[*c] == 255));
        assert!(e.snapshot(t0).slots.iter().all(|s| s.led.style == FaderStyle::Meter));
    }

    #[test]
    fn during_the_test_wave_link_does_not_move_the_faders_and_hand_moves_do_not_reach_it() {
        let (mut e, t0) = engine();
        e.set_levelsim(true, true, Some(FaderStyle::Meter), t0 + ms(1000));
        let ext = ChannelPatch { id: "c1".into(), mixes: vec![CellPatch { id: "m1".into(), level: Some(0.9), muted: None }], ..Default::default() };
        let fx = e.audio_event(AudioEvent::Channel(ext), t0 + ms(2000));
        assert!(motors(&fx).is_empty(), "no Wave Link driven motor while the test owns the faders");
        let fx = e.controller_event(ControllerEvent::FaderMoved { slot: 0, value: 40 }, t0 + ms(3000));
        assert!(levels(&fx).is_empty(), "a moved fader is not a Wave Link level during the test");
        let fx = e.test_motor(1, 77, t0 + ms(3100));
        assert_eq!(motors(&fx), vec![(1, 77)], "the test can still drive the motor");
    }

    #[test]
    fn test_motor_is_refused_outside_a_test() {
        let (mut e, t0) = engine();
        assert!(e.test_motor(0, 10, t0 + ms(100)).is_empty());
    }

    #[test]
    fn ending_the_test_restores_the_device_and_brings_the_faders_back_to_wave_link() {
        let (mut e, t0) = engine();
        let original = e.effective_device();
        e.set_levelsim(true, true, Some(FaderStyle::GradientMeter), t0 + ms(1000));
        let fx = e.set_levelsim(false, false, None, t0 + ms(9000));
        assert_eq!(devices(&fx)[0], original, "back to the configured fader channels");
        assert_eq!(motors(&fx), vec![(0, 128), (1, 128), (2, 128), (3, 128)], "faders follow Wave Link again");
        assert!(e.snapshot(t0).slots.iter().all(|s| s.led.style == FaderStyle::Gradient));
    }}
