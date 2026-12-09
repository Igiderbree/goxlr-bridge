//! Configuration model (schema_version 1), curves, targets and actions. See API.md.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const SCHEMA_VERSION: u32 = 3;
pub const SLOTS: usize = 4;
pub const DEFAULT_PORT: u16 = 47800;

pub const BUTTON_NAMES: [&str; 24] = crate::protocol::BUTTON_NAMES;
pub const ENCODER_NAMES: [&str; 4] = crate::protocol::ENCODER_NAMES;

// ---------------------------------------------------------------- curves

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Curve {
    Linear,
    Log { k: f32 },
    Points { points: Vec<[f32; 2]> },
}

impl Default for Curve {
    fn default() -> Self {
        Curve::Linear
    }
}

impl Curve {
    /// Fader position x (0..1) to y (0..1).
    pub fn apply(&self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0);
        match self {
            Curve::Linear => x,
            Curve::Log { k } => {
                let k = k.max(0.01);
                (10f32.powf(k * x) - 1.0) / (10f32.powf(k) - 1.0)
            }
            Curve::Points { points } => {
                for w in points.windows(2) {
                    let (a, b) = (w[0], w[1]);
                    if x <= b[0] {
                        let span = b[0] - a[0];
                        return if span <= f32::EPSILON { b[1] } else { a[1] + (b[1] - a[1]) * (x - a[0]) / span };
                    }
                }
                points.last().map_or(x, |p| p[1])
            }
        }
        .clamp(0.0, 1.0)
    }

    /// Inverse: y (0..1) back to the fader position x (0..1).
    pub fn invert(&self, y: f32) -> f32 {
        let y = y.clamp(0.0, 1.0);
        match self {
            Curve::Linear => y,
            Curve::Log { k } => {
                let k = k.max(0.01);
                ((1.0 + y * (10f32.powf(k) - 1.0)).log10() / k).clamp(0.0, 1.0)
            }
            Curve::Points { points } => {
                for w in points.windows(2) {
                    let (a, b) = (w[0], w[1]);
                    if y <= b[1] {
                        let span = b[1] - a[1];
                        return if span <= f32::EPSILON { a[0] } else { a[0] + (b[0] - a[0]) * (y - a[1]) / span };
                    }
                }
                points.last().map_or(y, |p| p[0])
            }
        }
        .clamp(0.0, 1.0)
    }

    fn validate(&self, ctx: &str, errors: &mut Vec<String>) {
        match self {
            Curve::Linear => {}
            Curve::Log { k } => {
                if !(*k > 0.0 && *k <= 8.0) {
                    errors.push(format!("{ctx}: Kurve log braucht 0 < k <= 8"));
                }
            }
            Curve::Points { points } => {
                if points.len() < 2 || points.len() > 32 {
                    errors.push(format!("{ctx}: Stützpunkte: 2 bis 32 Punkte erforderlich"));
                    return;
                }
                let ok_range = points.iter().all(|p| (0.0..=1.0).contains(&p[0]) && (0.0..=1.0).contains(&p[1]));
                let ascending = points.windows(2).all(|w| w[0][0] < w[1][0] && w[0][1] <= w[1][1]);
                if !ok_range || !ascending || points[0][0] != 0.0 || points[points.len() - 1][0] != 1.0 {
                    errors.push(format!("{ctx}: Stützpunkte: x streng aufsteigend von 0 bis 1, y nicht fallend, alles in 0..1"));
                }
            }
        }
    }
}

// ---------------------------------------------------------------- fader LEDs

/// Display styles the firmware knows (goxlr-utility `FaderDisplayStyle`); sent as two bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaderStyle {
    TwoColour,
    #[default]
    Gradient,
    Meter,
    GradientMeter,
}

impl FaderStyle {
    /// (gradient, meter) bytes of `SetFaderDisplayMode`.
    pub fn bytes(self) -> (u8, u8) {
        match self {
            FaderStyle::TwoColour => (0, 0),
            FaderStyle::Gradient => (1, 0),
            FaderStyle::Meter => (0, 1),
            FaderStyle::GradientMeter => (1, 1),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedMode {
    /// Fixed colours: the hardware draws the gradient bottom -> top.
    #[default]
    Static,
    /// The bridge computes the colour from a value and rewrites it when it changes.
    Relative,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedSource {
    #[default]
    Position,
    /// Live Wave Link level of the slot's target (meter events).
    Level,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColourStop {
    pub pos: f32,
    pub color: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FaderLed {
    pub style: FaderStyle,
    pub mode: LedMode,
    pub source: LedSource,
    /// Empty = one colour (slot/group colour). Otherwise 2..=8 stops, `pos` strictly ascending in 0..1.
    pub stops: Vec<ColourStop>,
    /// How far the bar swings with the level display (meter styles, `display.level_sim`).
    pub meter: MeterTune,
}

/// Swing of the level display: sensitivity, displayed range and ballistics.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MeterTune {
    /// Gain on the Wave Link level before it drives the bar (-20..=20 dB); the replacement
    /// signal's safety ceiling stays, the gain is limited before it.
    pub gain_db: f32,
    /// Lower end of the displayed range (-72..=-12 dB): quieter is an empty bar.
    pub floor_db: f32,
    /// Fall time over the whole bar (0 = follow at once, up to 5000 ms); the rise is always immediate.
    pub release_ms: u32,
    /// Peak hold before the fall begins (0 = off, up to 5000 ms).
    pub hold_ms: u32,
}

impl Default for MeterTune {
    fn default() -> Self {
        MeterTune { gain_db: 0.0, floor_db: -60.0, release_ms: 0, hold_ms: 0 }
    }
}

impl MeterTune {
    pub fn validate(&self, ctx: &str, errors: &mut Vec<String>) {
        if !(-20.0..=20.0).contains(&self.gain_db) {
            errors.push(format!("{ctx}.meter.gain_db: -20 bis +20 dB"));
        }
        if !(-72.0..=-12.0).contains(&self.floor_db) {
            errors.push(format!("{ctx}.meter.floor_db: -72 bis -12 dB"));
        }
        if self.release_ms > 5000 || self.hold_ms > 5000 {
            errors.push(format!("{ctx}.meter: release_ms und hold_ms höchstens 5000"));
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LedTemplate {
    pub id: String,
    pub name: String,
    pub led: FaderLed,
}

impl FaderLed {
    pub fn validate(&self, ctx: &str, errors: &mut Vec<String>) {
        self.meter.validate(ctx, errors);
        if self.stops.is_empty() {
            return;
        }
        if self.stops.len() < 2 || self.stops.len() > 8 {
            errors.push(format!("{ctx}: 2 bis 8 Stützpunkte oder keine"));
            return;
        }
        if self.stops.iter().any(|s| !is_color(&s.color)) {
            errors.push(format!("{ctx}: Stützpunkt-Farben müssen #RRGGBB sein"));
        }
        let ok_pos = self.stops.iter().all(|s| (0.0..=1.0).contains(&s.pos));
        if !ok_pos || !self.stops.windows(2).all(|w| w[0].pos < w[1].pos) {
            errors.push(format!("{ctx}: Stützpunkt-Positionen müssen streng aufsteigend in 0..1 liegen"));
        }
    }

    /// Problems with this LED setting (empty = fine); used by the API for `led/test`.
    pub fn check(&self) -> Vec<String> {
        let mut e = Vec::new();
        self.validate("LED", &mut e);
        e
    }
}

// ---------------------------------------------------------------- groups

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Slot {
    pub name: Option<String>,
    pub channel: Option<String>,
    pub mix: Option<String>,
    pub color: Option<String>,
    pub curve: Curve,
    pub min: f32,
    pub max: f32,
    /// Overrides the group's LED setting for this slot (None = inherit).
    pub fader_led: Option<FaderLed>,
}

impl Default for Slot {
    fn default() -> Self {
        Slot { name: None, channel: None, mix: None, color: None, curve: Curve::Linear, min: 0.0, max: 1.0, fader_led: None }
    }
}

impl Slot {
    /// Wave Link level for a hardware fader value 0..=255.
    pub fn fader_to_level(&self, v: u8) -> f32 {
        let y = self.curve.apply(v as f32 / 255.0);
        self.min + y * (self.max - self.min)
    }

    /// Hardware fader value for a Wave Link level.
    pub fn level_to_fader(&self, level: f32) -> u8 {
        let span = self.max - self.min;
        let y = if span.abs() <= f32::EPSILON { 0.0 } else { ((level - self.min) / span).clamp(0.0, 1.0) };
        (self.curve.invert(y) * 255.0).round().clamp(0.0, 255.0) as u8
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupKind {
    Mix,
    Channel,
    Free,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Group {
    pub id: String,
    pub name: String,
    pub kind: GroupKind,
    pub channel: Option<String>,
    pub mix: Option<String>,
    pub alt: Option<String>,
    pub color: Option<String>,
    pub fader_led: Option<FaderLed>,
    pub slots: Vec<Slot>,
}

impl Default for Group {
    fn default() -> Self {
        Group {
            id: String::new(),
            name: String::new(),
            kind: GroupKind::Mix,
            channel: None,
            mix: None,
            alt: None,
            color: None,
            fader_led: None,
            slots: vec![Slot::default(); SLOTS],
        }
    }
}

/// Resolved target of a slot (Wave Link ids).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Target {
    Cell { channel: String, mix: String },
    Channel { channel: String },
    Mix { mix: String },
}

impl Group {
    pub fn target(&self, slot: usize) -> Option<Target> {
        let s = self.slots.get(slot)?;
        match self.kind {
            GroupKind::Mix => Some(Target::Cell { channel: s.channel.clone()?, mix: self.mix.clone()? }),
            GroupKind::Channel => Some(Target::Cell { channel: self.channel.clone()?, mix: s.mix.clone()? }),
            GroupKind::Free => match (&s.channel, &s.mix) {
                (Some(c), Some(m)) => Some(Target::Cell { channel: c.clone(), mix: m.clone() }),
                (Some(c), None) => Some(Target::Channel { channel: c.clone() }),
                (None, Some(m)) => Some(Target::Mix { mix: m.clone() }),
                (None, None) => None,
            },
        }
    }
}

// ---------------------------------------------------------------- actions

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Action {
    #[serde(rename = "noop")]
    Noop,
    #[serde(rename = "group.select")]
    GroupSelect { id: String },
    #[serde(rename = "group.next")]
    GroupNext,
    #[serde(rename = "group.prev")]
    GroupPrev,
    #[serde(rename = "view.toggle")]
    ViewToggle,
    #[serde(rename = "slot.mute.toggle")]
    SlotMuteToggle { slot: u8 },
    #[serde(rename = "slot.mute.set")]
    SlotMuteSet { slot: u8, muted: bool },
    #[serde(rename = "slot.level.set")]
    SlotLevelSet { slot: u8, value: f32 },
    #[serde(rename = "slot.level.step")]
    SlotLevelStep { slot: u8, delta: f32 },
    #[serde(rename = "monitoring.mode")]
    MonitoringMode { mode: ModeArg },
    #[serde(rename = "device.reapply")]
    DeviceReapply,
    #[serde(rename = "config.reload")]
    ConfigReload,
    /// Direct control of a Wave Link target (cell, row = channel master, column = mix master,
    /// or a set of cells), named by the names Wave Link shows. See targets.rs.
    #[serde(rename = "target")]
    Target {
        target: TargetSel,
        op: TargetOp,
        /// Press phase from sources that report key down/up (Stream Deck, web); GoXLR buttons
        /// are tracked by the bridge itself. `tap` = a single press.
        #[serde(default, skip_serializing_if = "Phase::is_tap")]
        phase: Phase,
        /// Long press (0.5 s) mutes the whole channel ("überall stumm"), like the GoXLR buttons.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        long_press_all: bool,
        /// Also mute the Direct Monitoring signal (monitoring mode "direct"). Default: yes when
        /// the whole mic channel is muted (row or long press), otherwise no.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        direct_monitor: Option<bool>,
    },
}

/// A Wave Link target by names (channel/mix names as Wave Link shows them).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TargetSel {
    /// One channel in one mix.
    Cell { channel: String, mix: String },
    /// One channel: its master in Wave Link (applies to all mixes).
    Row { channel: String },
    /// One mix: its master.
    Column { mix: String },
    /// An own group of cells.
    Set { cells: Vec<CellName> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellName {
    pub channel: String,
    pub mix: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MuteMode {
    On,
    Off,
    Toggle,
    /// Muted while held (GoXLR button, Stream Deck key); a tap toggles.
    Hold,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum TargetOp {
    Mute { mode: MuteMode },
    /// Level 0..1.
    Set { value: f32 },
    /// Relative change -1..1 (encoders: per detent).
    Step { delta: f32 },
    /// Toggle between two levels (e.g. 1.0 <-> 0.3).
    Toggle2 { a: f32, b: f32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    #[default]
    Tap,
    Down,
    Up,
}

impl Phase {
    pub fn is_tap(&self) -> bool {
        *self == Phase::Tap
    }
}

impl TargetSel {
    pub fn validate(&self, ctx: &str, errors: &mut Vec<String>) {
        let ok = |s: &str| !s.trim().is_empty() && s.len() <= 100;
        let good = match self {
            TargetSel::Cell { channel, mix } => ok(channel) && ok(mix),
            TargetSel::Row { channel } => ok(channel),
            TargetSel::Column { mix } => ok(mix),
            TargetSel::Set { cells } => !cells.is_empty() && cells.len() <= 32 && cells.iter().all(|c| ok(&c.channel) && ok(&c.mix)),
        };
        if !good {
            errors.push(format!("{ctx}: Ziel braucht Kanal-/Mix-Namen (Zielgruppe: 1 bis 32 Zellen)"));
        }
    }
}

impl Default for Action {
    fn default() -> Self {
        Action::Noop
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Goxlr,
    Web,
    Streamdeck,
    Api,
    Internal,
}

impl Action {
    /// Problems with this action against the current configuration (empty = fine).
    pub fn check(&self, cfg: &Config) -> Vec<String> {
        let ids: BTreeSet<&str> = cfg.groups.iter().map(|g| g.id.as_str()).collect();
        let mut e = Vec::new();
        self.validate("Action", &ids, &mut e);
        e
    }

    fn validate(&self, ctx: &str, groups: &BTreeSet<&str>, errors: &mut Vec<String>) {
        let slot_ok = |s: u8| (s as usize) < SLOTS;
        match self {
            Action::GroupSelect { id } if !groups.contains(id.as_str()) => errors.push(format!("{ctx}: Gruppe `{id}` existiert nicht")),
            Action::SlotMuteToggle { slot } | Action::SlotMuteSet { slot, .. } | Action::SlotLevelSet { slot, .. } | Action::SlotLevelStep { slot, .. }
                if !slot_ok(*slot) =>
            {
                errors.push(format!("{ctx}: Slot muss 0..3 sein"))
            }
            Action::SlotLevelSet { value, .. } if !(0.0..=1.0).contains(value) => errors.push(format!("{ctx}: value muss 0..1 sein")),
            Action::SlotLevelStep { delta, .. } if !(-1.0..=1.0).contains(delta) => errors.push(format!("{ctx}: delta muss -1..1 sein")),
            Action::Target { target, op, .. } => {
                target.validate(ctx, errors);
                let unit = |v: &f32| (0.0..=1.0).contains(v);
                match op {
                    TargetOp::Set { value } if !unit(value) => errors.push(format!("{ctx}: value muss 0..1 sein")),
                    TargetOp::Step { delta } if !(-1.0..=1.0).contains(delta) || *delta == 0.0 => errors.push(format!("{ctx}: delta muss -1..1 und nicht 0 sein")),
                    TargetOp::Toggle2 { a, b } if !unit(a) || !unit(b) => errors.push(format!("{ctx}: Werte müssen 0..1 sein")),
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModeArg {
    Direct,
    Wavelink,
    Toggle,
}

/// How you hear yourself in the headphones: through the GoXLR ("direct", minimal latency) or
/// through the Wave Link monitor mix ("wavelink").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MonitorMode {
    Direct,
    #[default]
    Wavelink,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MonitoringConfig {
    /// Name of the microphone channel in Wave Link (empty = not configured).
    pub mic_channel: String,
    /// Name of the monitor mix in Wave Link (empty = not configured).
    pub monitor_mix: String,
    pub mode: MonitorMode,
    /// Level offset of the direct signal in dB so that both modes are equally loud.
    pub trim_db: f32,
    /// Wave Link level of the mic in the monitor mix -> Mic Monitor level of the GoXLR.
    pub curve: Curve,
    /// Direct mode: the mic cell's mute state before the switch (restored when switching back).
    pub saved_muted: Option<bool>,
    /// Direct mode: the user's own mute of the direct signal (the Wave Link cell is muted by the bridge).
    pub user_mute: bool,
    /// While the mic is muted everywhere in Wave Link, also mute the Mic channel on the GoXLR, so
    /// that programs recording the "Chat Mic" device directly hear nothing either.
    pub device_mute_on_all: bool,
}

impl Default for MonitoringConfig {
    fn default() -> Self {
        MonitoringConfig { mic_channel: String::new(), monitor_mix: String::new(), mode: MonitorMode::Wavelink, trim_db: 0.0, curve: Curve::Linear, saved_muted: None, user_mute: false, device_mute_on_all: false }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct EncoderBinding {
    pub cw: Action,
    pub ccw: Action,
}

// ---------------------------------------------------------------- config

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ApiConfig {
    pub port: u16,
    pub token: String,
}

impl Default for ApiConfig {
    fn default() -> Self {
        ApiConfig { port: DEFAULT_PORT, token: String::new() }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WavelinkConfig {
    pub port: Option<u16>,
}

/// Optional access to the web UI from the home network (default off). The local listener on
/// 127.0.0.1 always stays as it is; the network listener always needs a login.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkConfig {
    pub enabled: bool,
    /// Port of the network listener (the local one is `api.port`).
    pub port: u16,
    /// Extra names/addresses accepted in the Host header (besides the bridge's own private addresses).
    pub hosts: Vec<String>,
    pub mdns: bool,
    /// The mDNS name without ".local".
    pub mdns_name: String,
    /// Idle time after which a login session ends.
    pub session_hours: u32,
    /// Argon2 hash (PHC string) of the administrator password; never leaves the bridge.
    pub password_hash: String,
    /// Argon2 hash of the optional "view only" password (empty = no such role).
    pub viewer_hash: String,
}

impl Default for NetworkConfig {
    fn default() -> Self {
        NetworkConfig { enabled: false, port: 47801, hosts: Vec::new(), mdns: false, mdns_name: "goxlr-bridge".into(), session_hours: 12, password_hash: String::new(), viewer_hash: String::new() }
    }
}

/// Changed only through /api/update (kept on config uploads).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpdatesConfig {
    /// Ask GitHub once a day whether a newer version is published.
    pub check: bool,
    /// Version the tray already announced (announced once, not at every start).
    pub notified: String,
}

impl Default for UpdatesConfig {
    fn default() -> Self {
        UpdatesConfig { check: true, notified: String::new() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Timing {
    /// A fader moved by hand is not overwritten by the motor for this long.
    pub touch_timeout_ms: u64,
    /// Minimum interval between level updates sent to Wave Link per slot.
    pub send_interval_ms: u64,
    /// Fader readings are treated as motor travel for this long after a motor command.
    pub motor_settle_ms: u64,
    /// Read faders and buttons on the driver's notification instead of polling (needs a restart).
    pub fader_events: bool,
}

impl Default for Timing {
    fn default() -> Self {
        Timing { touch_timeout_ms: 1500, send_interval_ms: 16, motor_settle_ms: 700, fader_events: true }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MicConfig {
    pub r#type: String,
    pub gain: i64,
}

impl Default for MicConfig {
    fn default() -> Self {
        MicConfig { r#type: "dynamic".into(), gain: 40 }
    }
}

/// A hardware input of the GoXLR (Line In, Console).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InputIo {
    pub enabled: bool,
    /// GoXLR channel volume 0..=255.
    pub volume: u16,
    /// Also listen to it directly on the headphones (like Direct Monitoring).
    pub monitor: bool,
}

impl Default for InputIo {
    fn default() -> Self {
        InputIo { enabled: false, volume: 192, monitor: false }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LineOutMode {
    #[default]
    Off,
    /// A copy of the headphone mix (second headphones, speakers), own level.
    Headphones,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct LineOutIo {
    pub mode: LineOutMode,
    /// GoXLR Line Out volume 0..=255 (starts at 0: nothing becomes loud by itself).
    pub volume: u16,
    /// Direct Monitoring of the mic also on Line Out.
    pub mic_monitor: bool,
}

/// Line In, Console and Line Out (see belegung.rs; the routing follows from this).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct IoConfig {
    pub line_in: InputIo,
    pub console: InputIo,
    pub line_out: LineOutIo,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeviceConfig {
    pub mic: MicConfig,
    /// Derived from `io` (fixed layout, belegung.rs). Empty in the file; a value that deviates
    /// from the layout is rejected.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub routing: BTreeMap<String, Vec<String>>,
    pub volumes: BTreeMap<String, i64>,
    /// Fixed: game, chat, music, sample.
    pub faders: [String; 4],
    pub io: IoConfig,
    /// Write all GoXLR voice effects neutral/off at start and after every reset and keep the
    /// encoders from changing the DSP (Wave Link is the only place where audio is shaped).
    pub neutral_effects: bool,
}

impl Default for DeviceConfig {
    fn default() -> Self {
        DeviceConfig {
            mic: MicConfig::default(),
            routing: BTreeMap::new(),
            volumes: BTreeMap::from([("system".into(), 255), ("mic".into(), 255), ("headphones".into(), 30), ("mic_monitor".into(), 0)]),
            faders: crate::belegung::FADERS.map(String::from),
            io: IoConfig::default(),
            neutral_effects: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Display {
    pub brightness: u8,
    /// name | group | value
    pub scribble: String,
    /// Default for every fader LED bar (groups and slots may override).
    pub fader_led: FaderLed,
    /// Swap colour 1 / colour 2 on the device (in case the bar shows them the other way round).
    pub fader_led_swap: bool,
    /// "Pegelanzeige über Ersatzsignal": a quiet tone on Game/Chat/Music/Sample (routed nowhere)
    /// follows the Wave Link level of each slot so that the meter-style LED bars jump with it.
    pub level_sim: bool,
    /// LEDs and scribbles off before standby, hibernation, shutdown, restart and sign-out.
    pub dark_on_sleep: bool,
    /// Also dark while the screen is locked or the display is off.
    pub dark_on_lock: bool,
    /// While dark, the motor faders go down to 0 and come back on wake-up.
    pub dark_faders_down: bool,
}

impl Default for Display {
    fn default() -> Self {
        Display { brightness: 100, scribble: "name".into(), fader_led: FaderLed::default(), fader_led_swap: false, level_sim: false, dark_on_sleep: true, dark_on_lock: false, dark_faders_down: true }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub schema_version: u32,
    pub api: ApiConfig,
    pub wavelink: WavelinkConfig,
    pub timing: Timing,
    pub device: DeviceConfig,
    pub display: Display,
    pub groups: Vec<Group>,
    pub active_group: Option<String>,
    pub buttons: BTreeMap<String, Action>,
    pub encoders: BTreeMap<String, EncoderBinding>,
    pub monitoring: MonitoringConfig,
    pub network: NetworkConfig,
    pub led_templates: Vec<LedTemplate>,
    /// Colours of buttons, encoders, scribble backlights and logo (DECISIONS D34).
    pub lighting: Lighting,
    /// Update check against GitHub releases (DECISIONS D39).
    pub updates: UpdatesConfig,
    /// Internal: default groups were filled from the Wave Link matrix once.
    pub autofill_done: bool,
    /// Internal: monitoring channel/mix names were preset from the matrix once.
    pub monitoring_autofilled: bool,
}

impl Default for Config {
    fn default() -> Self {
        let mut buttons = BTreeMap::new();
        for i in 0..SLOTS {
            buttons.insert(format!("Fader{}Mute", i + 1), Action::SlotMuteToggle { slot: i as u8 });
        }
        for (b, g) in [("SamplerSelectA", "g1"), ("SamplerSelectB", "g2"), ("SamplerSelectC", "g3")] {
            buttons.insert(b.into(), Action::GroupSelect { id: g.into() });
        }
        let groups = (1..=3)
            .map(|i| Group { id: format!("g{i}"), name: format!("Gruppe {i}"), ..Group::default() })
            .collect();
        Config {
            schema_version: SCHEMA_VERSION,
            api: ApiConfig::default(),
            wavelink: WavelinkConfig::default(),
            timing: Timing::default(),
            device: DeviceConfig::default(),
            display: Display::default(),
            groups,
            active_group: Some("g1".into()),
            buttons,
            encoders: BTreeMap::new(),
            monitoring: MonitoringConfig::default(),
            network: NetworkConfig::default(),
            led_templates: Vec::new(),
            lighting: Lighting::default(),
            updates: UpdatesConfig::default(),
            autofill_done: false,
            monitoring_autofilled: false,
        }
    }
}

fn is_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

impl Config {
    /// All problems at once; empty = valid. The single place for validation.
    pub fn validate(&self) -> Vec<String> {
        let mut e = Vec::new();
        if self.schema_version != SCHEMA_VERSION {
            e.push(format!("schema_version {} wird nicht unterstützt", self.schema_version));
        }
        if self.api.port < 1024 {
            e.push("api.port muss >= 1024 sein".into());
        }
        let t = &self.timing;
        if t.touch_timeout_ms == 0 || t.send_interval_ms == 0 || t.motor_settle_ms == 0 {
            e.push("timing.*: Werte müssen > 0 sein".into());
        }
        if self.display.brightness > 100 {
            e.push("display.brightness muss 0..100 sein".into());
        }
        if !["name", "group", "value"].contains(&self.display.scribble.as_str()) {
            e.push("display.scribble muss name, group oder value sein".into());
        }
        // device section reuses the loader's checks
        for m in crate::belegung::check(&self.device) {
            e.push(m);
        }
        let expanded = crate::belegung::expand(&self.device);
        if let Err(err) = crate::config::from_parts(&expanded.mic.r#type, expanded.mic.gain, &expanded.routing, &expanded.volumes, &expanded.faders) {
            e.push(format!("device: {err:#}"));
        }

        let mut ids = BTreeSet::new();
        for g in &self.groups {
            if g.id.is_empty() || !g.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                e.push(format!("Gruppe `{}`: id nur aus Buchstaben, Ziffern, - und _", g.id));
            }
            if !ids.insert(g.id.as_str()) {
                e.push(format!("Gruppen-id `{}` doppelt", g.id));
            }
        }
        for g in &self.groups {
            let ctx = format!("Gruppe `{}`", g.id);
            if g.slots.len() != SLOTS {
                e.push(format!("{ctx}: genau {SLOTS} Slots erforderlich"));
            }
            match g.kind {
                GroupKind::Mix if g.channel.is_some() => e.push(format!("{ctx}: Typ mix darf keinen channel haben")),
                GroupKind::Channel if g.mix.is_some() => e.push(format!("{ctx}: Typ channel darf keinen mix haben")),
                _ => {}
            }
            if let Some(c) = &g.color {
                if !is_color(c) {
                    e.push(format!("{ctx}: Farbe `{c}` ist kein #RRGGBB"));
                }
            }
            if let Some(l) = &g.fader_led {
                l.validate(&format!("{ctx}, fader_led"), &mut e);
            }
            if let Some(a) = &g.alt {
                if !ids.contains(a.as_str()) || *a == g.id {
                    e.push(format!("{ctx}: alt `{a}` ist keine andere vorhandene Gruppe"));
                }
            }
            for (i, s) in g.slots.iter().enumerate() {
                let sctx = format!("{ctx}, Slot {}", i + 1);
                if let Some(c) = &s.color {
                    if !is_color(c) {
                        e.push(format!("{sctx}: Farbe `{c}` ist kein #RRGGBB"));
                    }
                }
                if !(0.0..=1.0).contains(&s.min) || !(0.0..=1.0).contains(&s.max) || s.min > s.max {
                    e.push(format!("{sctx}: min/max müssen 0 <= min <= max <= 1 sein"));
                }
                s.curve.validate(&sctx, &mut e);
                if let Some(l) = &s.fader_led {
                    l.validate(&format!("{sctx}, fader_led"), &mut e);
                }
            }
        }
        if let Some(a) = &self.active_group {
            if !ids.contains(a.as_str()) {
                e.push(format!("active_group `{a}` existiert nicht"));
            }
        }
        for (name, a) in &self.buttons {
            if !BUTTON_NAMES.contains(&name.as_str()) {
                e.push(format!("Taste `{name}` ist unbekannt"));
            }
            a.validate(&format!("Taste {name}"), &ids, &mut e);
        }
        let m = &self.monitoring;
        if !(-24.0..=24.0).contains(&m.trim_db) {
            e.push("monitoring.trim_db muss -24..24 sein".into());
        }
        m.curve.validate("monitoring.curve", &mut e);
        if m.mic_channel.len() > 200 || m.monitor_mix.len() > 200 {
            e.push("monitoring: Namen sind zu lang".into());
        }
        if m.mode == MonitorMode::Direct && (m.mic_channel.trim().is_empty() || m.monitor_mix.trim().is_empty()) {
            e.push("monitoring: Modus direct braucht Mic-Kanal und Monitor-Mix".into());
        }
        let n = &self.network;
        if !(1024..=65535).contains(&n.port) || n.port == self.api.port {
            e.push("network.port muss 1024..65535 sein und sich von api.port unterscheiden".into());
        }
        if n.enabled && n.password_hash.is_empty() {
            e.push("network: Zugriff im Netzwerk braucht ein Passwort".into());
        }
        for (what, h) in [("password_hash", &n.password_hash), ("viewer_hash", &n.viewer_hash)] {
            if !h.is_empty() && !h.starts_with("$argon2") {
                e.push(format!("network.{what} ist kein Argon2-Hash"));
            }
        }
        if n.hosts.len() > 10 || n.hosts.iter().any(|h| !crate::netsec::valid_host(h)) {
            e.push("network.hosts: höchstens 10 gültige Namen oder IPv4-Adressen".into());
        }
        if !crate::netsec::valid_label(&n.mdns_name) {
            e.push("network.mdns_name: nur Kleinbuchstaben, Ziffern und Bindestriche (1 bis 40 Zeichen)".into());
        }
        if !(1..=168).contains(&n.session_hours) {
            e.push("network.session_hours muss 1..168 sein".into());
        }
        self.display.fader_led.validate("display.fader_led", &mut e);
        if self.display.level_sim {
            let routed = crate::levelsim::routed_inputs(&crate::belegung::expand(&self.device));
            if !routed.is_empty() {
                e.push(format!("display.level_sim: die Ersatzsignal-Kanäle {} dürfen im GoXLR-Routing nirgendwohin geroutet sein", routed.join(", ")));
            }
        }
        let mut tids = BTreeSet::new();
        self.lighting.validate(&mut e);
        if self.led_templates.len() > 50 {
            e.push("led_templates: höchstens 50 Vorlagen".into());
        }
        for t in &self.led_templates {
            if t.id.is_empty() || !tids.insert(t.id.as_str()) {
                e.push(format!("LED-Vorlage `{}`: id leer oder doppelt", t.id));
            }
            if t.name.trim().is_empty() || t.name.len() > 60 {
                e.push(format!("LED-Vorlage `{}`: Name fehlt oder ist zu lang", t.id));
            }
            t.led.validate(&format!("LED-Vorlage `{}`", t.id), &mut e);
        }
        for (name, b) in &self.encoders {
            if !ENCODER_NAMES.contains(&name.as_str()) {
                e.push(format!("Encoder `{name}` ist unbekannt"));
            }
            b.cw.validate(&format!("Encoder {name} cw"), &ids, &mut e);
            b.ccw.validate(&format!("Encoder {name} ccw"), &ids, &mut e);
        }
        e
    }

    pub fn group(&self, id: &str) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == id)
    }
}

// ------------------------------------------------------------ lighting

/// What a button shows while it is not active.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum OffStyle {
    /// The off colour, dimmed by the device.
    #[default]
    Dimmed,
    /// The off colour at full brightness.
    Bright,
    /// Nothing.
    Dark,
}

/// A button without a function: dark or a fixed colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FixedLight {
    Off,
    On,
}

/// Overrides of one element; everything left out comes from the function and the scheme.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct LightElement {
    /// Active (muted, group selected, value reached); encoder: active part; scribble, logo: the colour.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
    /// Not active; encoder: inactive part.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub off: Option<String>,
    /// Partly muted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mixed: Option<String>,
    /// Second colour while flashing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blink2: Option<String>,
    /// Encoder: the knob.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub knob: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub off_style: Option<OffStyle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fixed: Option<FixedLight>,
}

/// Global colours. The defaults are the colours the bridge always used.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LightScheme {
    /// Logo, encoders, active buttons without a colour of their own.
    pub accent: String,
    pub muted: String,
    pub mixed: String,
    /// Buttons with a function that has no state.
    pub neutral: String,
    pub off_style: OffStyle,
}

impl Default for LightScheme {
    fn default() -> Self {
        LightScheme { accent: "#4C8DFF".into(), muted: "#FF3B30".into(), mixed: "#FF9F0A".into(), neutral: "#8A8F98".into(), off_style: OffStyle::Dimmed }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct LightTemplate {
    pub scheme: LightScheme,
    pub elements: BTreeMap<String, LightElement>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Lighting {
    pub scheme: LightScheme,
    pub elements: BTreeMap<String, LightElement>,
    pub templates: BTreeMap<String, LightTemplate>,
}

/// Elements of the colour map besides the 24 buttons (fader bars have their own settings).
pub const LIGHT_EXTRAS: [&str; 9] = ["Logo", "EncoderPitch", "EncoderGender", "EncoderReverb", "EncoderEcho", "Scribble1", "Scribble2", "Scribble3", "Scribble4"];

fn is_hex_colour(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

fn check_set(ctx: &str, scheme: &LightScheme, elements: &BTreeMap<String, LightElement>, e: &mut Vec<String>) {
    let mut colour = |what: String, v: &str| {
        if !is_hex_colour(v) {
            e.push(format!("{what}: `{v}` ist keine Farbe (#RRGGBB)"));
        }
    };
    for (n, v) in [("accent", &scheme.accent), ("muted", &scheme.muted), ("mixed", &scheme.mixed), ("neutral", &scheme.neutral)] {
        colour(format!("{ctx}.scheme.{n}"), v);
    }
    for (name, el) in elements {
        for (n, v) in [("on", &el.on), ("off", &el.off), ("mixed", &el.mixed), ("blink2", &el.blink2), ("knob", &el.knob)] {
            if let Some(v) = v {
                colour(format!("{ctx}.elements.{name}.{n}"), v);
            }
        }
    }
    for name in elements.keys() {
        if !BUTTON_NAMES.contains(&name.as_str()) && !LIGHT_EXTRAS.contains(&name.as_str()) {
            e.push(format!("{ctx}.elements: unbekanntes Element `{name}`"));
        }
    }
}

impl Lighting {
    pub fn validate(&self, e: &mut Vec<String>) {
        check_set("lighting", &self.scheme, &self.elements, e);
        if self.templates.len() > 50 {
            e.push("lighting.templates: höchstens 50 Vorlagen".into());
        }
        for (name, t) in &self.templates {
            if name.trim().is_empty() || name.chars().count() > 40 {
                e.push(format!("lighting.templates: Name `{name}` muss 1 bis 40 Zeichen haben"));
            }
            check_set(&format!("lighting.templates[{name}]"), &t.scheme, &t.elements, e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_valid() {
        assert_eq!(Config::default().validate(), Vec::<String>::new());
    }

    #[test]
    fn linear_roundtrip_is_exact() {
        let s = Slot::default();
        for v in 0..=255u8 {
            assert_eq!(s.level_to_fader(s.fader_to_level(v)), v);
        }
    }

    #[test]
    fn log_and_points_roundtrip() {
        for curve in [Curve::Log { k: 2.0 }, Curve::Points { points: vec![[0.0, 0.0], [0.5, 0.2], [1.0, 1.0]] }] {
            let s = Slot { curve, min: 0.1, max: 0.9, ..Slot::default() };
            for v in (0..=255u8).step_by(5) {
                let back = s.level_to_fader(s.fader_to_level(v));
                assert!((back as i32 - v as i32).abs() <= 1, "{v} -> {back}");
            }
        }
    }

    #[test]
    fn curve_edges() {
        let c = Curve::Log { k: 2.0 };
        assert_eq!(c.apply(0.0), 0.0);
        assert!((c.apply(1.0) - 1.0).abs() < 1e-6);
        assert!(c.apply(0.5) < 0.5, "log taper is below linear in the middle");
    }

    #[test]
    fn targets_by_kind() {
        let mut g = Group { kind: GroupKind::Mix, mix: Some("m".into()), ..Group::default() };
        g.slots[1].channel = Some("c".into());
        assert_eq!(g.target(0), None);
        assert_eq!(g.target(1), Some(Target::Cell { channel: "c".into(), mix: "m".into() }));
        let mut g = Group { kind: GroupKind::Channel, channel: Some("c".into()), ..Group::default() };
        g.slots[2].mix = Some("m".into());
        assert_eq!(g.target(2), Some(Target::Cell { channel: "c".into(), mix: "m".into() }));
        let mut g = Group { kind: GroupKind::Free, ..Group::default() };
        g.slots[0].channel = Some("c".into());
        g.slots[3].mix = Some("m".into());
        assert_eq!(g.target(0), Some(Target::Channel { channel: "c".into() }));
        assert_eq!(g.target(3), Some(Target::Mix { mix: "m".into() }));
    }

    #[test]
    fn validation_finds_problems() {
        let mut c = Config::default();
        c.groups[0].color = Some("blue".into());
        c.buttons.insert("Nope".into(), Action::Noop);
        c.buttons.insert("Bleep".into(), Action::GroupSelect { id: "zzz".into() });
        c.device.mic.gain = 100;
        let e = c.validate();
        assert!(e.len() >= 4, "{e:?}");
    }

    #[test]
    fn action_json_shape() {
        let a: Action = serde_json::from_str(r#"{"type":"slot.mute.toggle","slot":2}"#).unwrap();
        assert_eq!(a, Action::SlotMuteToggle { slot: 2 });
        assert_eq!(serde_json::to_string(&Action::GroupNext).unwrap(), r#"{"type":"group.next"}"#);
    }
}
