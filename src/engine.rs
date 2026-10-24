//! Pure core logic: state store + event handling + action registry dispatch.
//!
//! The engine never touches devices, sockets or the clock: events and the current time go in,
//! `Effect`s come out. Adapters (GoXLR, Wave Link, API) translate. This keeps the fader/echo/touch
//! behaviour unit-testable with plain data (the "mocks" are the events and the effects).

use crate::model::{Action, Config, Group, Slot, Source, Target, SLOTS};
use serde::Serialize;
use std::{
    collections::{BTreeSet, VecDeque},
    time::{Duration, Instant},
};

// ------------------------------------------------------------ Wave Link model

#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct MCell {
    pub id: String,
    pub level: f32,
    pub muted: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct MChannel {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub level: f32,
    pub muted: bool,
    pub mixes: Vec<MCell>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct MMix {
    pub id: String,
    pub name: String,
    pub level: f32,
    pub muted: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Default)]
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

#[derive(Debug, Clone)]
pub enum AudioEvent {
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
}

/// Lighting of one controller button: `colour` is `#RRGGBB`; `on` = bright, otherwise dimmed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LedView {
    pub button: String,
    pub on: bool,
    pub colour: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ControllerCmd {
    MotorFader { slot: usize, value: u8 },
    SetSlots { slots: Vec<SlotView>, leds: Vec<LedView>, brightness: u8, scribble: String },
    /// Write the device section (mic, routing, volumes, fader assignment) to the controller.
    ApplyDevice(crate::model::DeviceConfig),
}

#[derive(Debug, Clone, PartialEq)]
pub enum AudioCmd {
    SetLevel { target: Target, level: f32 },
    SetMuted { target: Target, muted: bool },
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
}

#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub connections: Connections,
    pub goxlr: GoxlrInfo,
    pub active_group: Option<String>,
    pub slots: Vec<SlotSnapshot>,
    pub buttons_pressed: Vec<String>,
    pub matrix: Matrix,
}

// ------------------------------------------------------------ engine

const ECHO_TOLERANCE: f32 = 0.008;
const ECHO_WINDOW: Duration = Duration::from_millis(2500);
const FADER_DEADBAND: u8 = 2;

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
                let muted = t.as_ref().and_then(|t| self.matrix.muted(t)).unwrap_or(false);
                let value_text = (self.cfg.display.scribble == "value")
                    .then(|| t.as_ref().and_then(|t| self.matrix.level(t)).map(|l| format!("{:.0}%", l * 100.0)))
                    .flatten();
                SlotView {
                    index: i,
                    name,
                    color: cfg.color.or_else(|| group.and_then(|g| g.color.clone())),
                    muted,
                    value_text,
                    group_name: group.map(|g| g.name.clone()).unwrap_or_default(),
                }
            })
            .collect()
    }

    /// Lighting plan for all 24 buttons, derived from their bindings and the current state.
    fn leds(&self, views: &[SlotView]) -> Vec<LedView> {
        const ACCENT: &str = "#4C8DFF";
        const MUTED: &str = "#FF3B30";
        const NEUTRAL: &str = "#8A8F98";
        let slot_colour = |i: usize| views.get(i).and_then(|v| v.color.clone()).unwrap_or_else(|| "#2EBD59".into());
        crate::model::BUTTON_NAMES
            .iter()
            .map(|name| {
                let (on, colour) = match self.cfg.buttons.get(*name) {
                    Some(Action::GroupSelect { id }) => {
                        let g = self.cfg.group(id);
                        (self.cfg.active_group.as_deref() == Some(id.as_str()), g.and_then(|g| g.color.clone()).unwrap_or_else(|| ACCENT.into()))
                    }
                    Some(Action::SlotMuteToggle { slot } | Action::SlotMuteSet { slot, .. }) => {
                        let i = *slot as usize;
                        match views.get(i) {
                            Some(v) if v.muted => (true, MUTED.to_string()),
                            Some(_) => (false, slot_colour(i)),
                            None => (false, NEUTRAL.into()),
                        }
                    }
                    Some(Action::Noop) | None => (false, "#000000".into()),
                    Some(_) => (false, NEUTRAL.into()),
                };
                LedView { button: (*name).to_string(), on, colour }
            })
            .collect()
    }

    fn refresh_display(&mut self, fx: &mut Vec<Effect>) {
        let v = self.views();
        let leds = self.leds(&v);
        let key = (v, leds);
        if self.last_view.as_ref() != Some(&key) {
            self.last_view = Some(key.clone());
            fx.push(Effect::Controller(ControllerCmd::SetSlots {
                slots: key.0,
                leds: key.1,
                brightness: self.cfg.display.brightness,
                scribble: self.cfg.display.scribble.clone(),
            }));
        }
    }

    // -------------------------------------------------------- motor

    fn motor(&mut self, slot: usize, value: u8, now: Instant, fx: &mut Vec<Effect>) {
        let st = &mut self.slots[slot];
        st.known = Some(value);
        st.motor_until = Some(now + Duration::from_millis(self.cfg.timing.motor_settle_ms));
        fx.push(Effect::Controller(ControllerCmd::MotorFader { slot, value }));
    }

    fn is_echo(&self, slot: usize, level: f32, now: Instant) -> bool {
        self.slots[slot].recent.iter().any(|(l, t)| now.duration_since(*t) < ECHO_WINDOW && (l - level).abs() < ECHO_TOLERANCE)
    }

    /// Bring one fader in line with Wave Link. `force` = unconditional (group switch, connect).
    fn sync_slot(&mut self, slot: usize, now: Instant, force: bool, fx: &mut Vec<Effect>) {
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
        let mut fx = Vec::new();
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
        let mut fx = Vec::new();
        match ev {
            ControllerEvent::State(s) => {
                self.conn_goxlr = s;
                if s == ConnState::Connected {
                    self.last_view = None;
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
                if let Some(until) = self.slots[slot].motor_until {
                    if now < until {
                        fx.push(Effect::Publish); // motor travel: show it, do not forward
                        return fx;
                    }
                    self.slots[slot].motor_until = None;
                }
                let edge = value == 0 || value == 255;
                if self.slots[slot].known.is_some_and(|k| k.abs_diff(value) < FADER_DEADBAND) && !edge {
                    return fx;
                }
                if self.slots[slot].known == Some(value) {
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
                if pressed {
                    self.pressed.insert(name.clone());
                    if let Some(a) = self.cfg.buttons.get(&name).cloned() {
                        fx.extend(self.action(a, Source::Goxlr, now));
                    }
                } else {
                    self.pressed.remove(&name);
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
        let mut fx = Vec::new();
        match ev {
            AudioEvent::State(s) => {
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
                self.sync_all(now, first, &mut fx);
                self.refresh_display(&mut fx);
                fx.push(Effect::Publish);
            }
            AudioEvent::Channel(p) => {
                self.matrix.apply_channel(&p);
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
        let mut fx = Vec::new();
        if cfg.active_group.as_ref().is_none_or(|a| cfg.group(a).is_none()) {
            cfg.active_group = cfg.groups.first().map(|g| g.id.clone());
        }
        if cfg.device != self.cfg.device {
            fx.push(Effect::Controller(ControllerCmd::ApplyDevice(cfg.device.clone())));
        }
        self.cfg = cfg;
        self.last_view = None;
        self.sync_all(now, true, &mut fx);
        self.refresh_display(&mut fx);
        fx.push(Effect::Publish);
        fx
    }

    // -------------------------------------------------------- actions

    fn select_group(&mut self, id: &str, now: Instant, fx: &mut Vec<Effect>) {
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
        let mut fx = Vec::new();
        match a {
            Action::Noop => {}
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
            Action::DeviceReapply => fx.push(Effect::Controller(ControllerCmd::ApplyDevice(self.cfg.device.clone()))),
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
                    target: t,
                }
            })
            .collect();
        Snapshot {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Curve, GroupKind};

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
    fn rate_limit_defers_to_tick() {
        let (mut e, t0) = engine();
        let t = t0 + ms(2000);
        let a = e.controller_event(ControllerEvent::FaderMoved { slot: 0, value: 10 }, t);
        let b = e.controller_event(ControllerEvent::FaderMoved { slot: 0, value: 20 }, t + ms(10));
        let c = e.controller_event(ControllerEvent::FaderMoved { slot: 0, value: 30 }, t + ms(20));
        assert_eq!(levels(&a).len(), 1);
        assert!(levels(&b).is_empty() && levels(&c).is_empty());
        assert!(e.tick(t + ms(30)).iter().all(|f| !matches!(f, Effect::Audio(_))), "still inside the interval");
        let fx = e.tick(t + ms(60));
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
        assert!(fx.contains(&Effect::Audio(AudioCmd::SetMuted { target: Target::Cell { channel: "c2".into(), mix: "m1".into() }, muted: true })));
        let view = fx.iter().find_map(|f| if let Effect::Controller(ControllerCmd::SetSlots { slots, .. }) = f { Some(slots.clone()) } else { None }).unwrap();
        assert!(view[1].muted && !view[0].muted);
        let fx = e.controller_event(ControllerEvent::Button { name: "Fader2Mute".into(), pressed: false }, t0 + ms(20));
        assert!(!fx.iter().any(|f| matches!(f, Effect::Audio(_))), "release does nothing");
        let fx = e.controller_event(ControllerEvent::Button { name: "Fader2Mute".into(), pressed: true }, t0 + ms(30));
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
}
