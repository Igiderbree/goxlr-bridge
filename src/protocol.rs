//! GoXLR command framing and the whitelist of allowed commands.
//!
//! Only the commands listed in [`Command`] can be sent. Firmware / flash commands
//! (0x810xxx, 0x004xxx in the reference) are deliberately not implemented.
//! Command IDs follow goxlr-utility (MIT, (c) 2022-2024 Craig McLure, Nathan Adams).

use anyhow::{bail, Result};

pub const HEADER_LEN: usize = 16;
pub const READ_LEN: usize = 1040;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HwInfo {
    FirmwareVersion = 0,
    SerialNumber = 1,
}

/// The whitelist: only these commands can be sent. Some are not used yet.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    ResetCommandIndex,
    // --- read only ---
    GetButtonStates,
    GetHardwareInfo(HwInfo),
    GetMicrophoneLevel,
    // --- writes (blocked unless the device was opened with writes enabled) ---
    SetChannelVolume(u8),
    SetFader(u8),
    SetChannelState(u8),
    SetRouting(u8),
    SetButtonStates,
    SetColourMap,
    SetFaderDisplayMode(u8),
    SetScribble(u8),
    SetMicrophoneParameters,
    SetEncoderValue(u8),
    SetEncoderMode(u8),
    SetEffectParameters,
}

impl Command {
    pub fn id(self) -> u32 {
        use Command::*;
        match self {
            ResetCommandIndex => 0,
            GetButtonStates => 0x800 << 12,
            GetHardwareInfo(i) => (0x80f << 12) | i as u32,
            GetMicrophoneLevel => 0x80c << 12,
            SetChannelVolume(c) => (0x806 << 12) | c as u32,
            SetFader(f) => (0x805 << 12) | f as u32,
            SetChannelState(c) => (0x809 << 12) | c as u32,
            SetRouting(d) => (0x804 << 12) | d as u32,
            SetButtonStates => 0x808 << 12,
            SetColourMap => 0x803 << 12,
            SetFaderDisplayMode(f) => (0x814 << 12) | f as u32,
            SetScribble(f) => (0x802 << 12) | f as u32,
            SetMicrophoneParameters => 0x80b << 12,
            SetEncoderValue(e) => (0x80a << 12) | e as u32,
            SetEncoderMode(e) => (0x811 << 12) | e as u32,
            SetEffectParameters => 0x801 << 12,
        }
    }

    pub fn is_write(self) -> bool {
        use Command::*;
        !matches!(self, ResetCommandIndex | GetButtonStates | GetHardwareInfo(_) | GetMicrophoneLevel)
    }
}

pub fn build_request(cmd: Command, index: u16, body: &[u8]) -> Vec<u8> {
    let mut v = vec![0u8; HEADER_LEN];
    v[0..4].copy_from_slice(&cmd.id().to_le_bytes());
    v[4..6].copy_from_slice(&(body.len() as u16).to_le_bytes());
    v[6..8].copy_from_slice(&index.to_le_bytes());
    v.extend_from_slice(body);
    v
}

/// Splits a response into (index, body).
pub fn parse_response(raw: &[u8]) -> Result<(u16, Vec<u8>)> {
    if raw.len() < HEADER_LEN {
        bail!("response too short ({} bytes)", raw.len());
    }
    let len = u16::from_le_bytes([raw[4], raw[5]]) as usize;
    let index = u16::from_le_bytes([raw[6], raw[7]]);
    let end = (HEADER_LEN + len).min(raw.len());
    Ok((index, raw[HEADER_LEN..end].to_vec()))
}

/// Bit position -> button name (GoXLR Full), from goxlr-utility `usb/src/buttonstate.rs`.
/// Bits 4, 9, 14, 19, 22, 23 are the ones shared with the Mini.
pub const BUTTON_NAMES: [&str; 24] = [
    "EffectSelect1", "EffectSelect5", "SamplerSelectA", "SamplerTopLeft",
    "Fader1Mute", "EffectSelect2", "EffectSelect6", "SamplerSelectB",
    "SamplerTopRight", "Fader2Mute", "EffectSelect3", "EffectRobot",
    "SamplerSelectC", "SamplerBottomRight", "Fader3Mute", "EffectSelect4",
    "EffectHardTune", "SamplerBottomLeft", "SamplerClear", "Fader4Mute",
    "EffectMegaphone", "EffectFx", "Bleep", "MicrophoneMute",
];

pub const ENCODER_NAMES: [&str; 4] = ["Pitch", "Gender", "Reverb", "Echo"];

/// Channel ids (goxlr-utility `ChannelName`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Channel {
    Mic = 0,
    LineIn = 1,
    Console = 2,
    System = 3,
    Game = 4,
    Chat = 5,
    Sample = 6,
    Music = 7,
    Headphones = 8,
    MicMonitor = 9,
    LineOut = 10,
}

impl Channel {
    pub const INPUTS: [Channel; 8] = [
        Channel::Mic, Channel::LineIn, Channel::Console, Channel::System,
        Channel::Game, Channel::Chat, Channel::Music, Channel::Sample,
    ];

    pub fn parse(s: &str) -> Result<Self> {
        Ok(match s.to_ascii_lowercase().as_str() {
            "mic" => Channel::Mic,
            "line_in" => Channel::LineIn,
            "console" => Channel::Console,
            "system" => Channel::System,
            "game" => Channel::Game,
            "chat" => Channel::Chat,
            "sample" => Channel::Sample,
            "music" => Channel::Music,
            "headphones" => Channel::Headphones,
            "mic_monitor" => Channel::MicMonitor,
            "line_out" => Channel::LineOut,
            other => bail!("unknown channel `{other}`"),
        })
    }

    /// (left, right) routing input ids; only the eight routable inputs have them.
    pub fn input_ids(self) -> Option<(u8, u8)> {
        Some(match self {
            Channel::Mic => (0x02, 0x03),
            Channel::LineIn => (0x04, 0x05),
            Channel::Console => (0x06, 0x07),
            Channel::System => (0x08, 0x09),
            Channel::Game => (0x0a, 0x0b),
            Channel::Chat => (0x0c, 0x0d),
            Channel::Music => (0x0e, 0x0f),
            Channel::Sample => (0x10, 0x11),
            _ => return None,
        })
    }
}

/// Routing outputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    Headphones,
    Broadcast,
    ChatMic,
    Sampler,
    LineOut,
}

impl Output {
    pub fn parse(s: &str) -> Result<Self> {
        Ok(match s.to_ascii_lowercase().as_str() {
            "headphones" => Output::Headphones,
            "broadcast" => Output::Broadcast,
            "chat_mic" => Output::ChatMic,
            "sampler" => Output::Sampler,
            "line_out" => Output::LineOut,
            other => bail!("unknown output `{other}`"),
        })
    }

    /// Byte positions (left, right) in the 22-byte routing table (no Mix2).
    fn positions(self) -> (usize, usize) {
        match self {
            Output::Headphones => (1, 3),
            Output::Broadcast => (5, 7),
            Output::ChatMic => (9, 11),
            Output::Sampler => (13, 15),
            Output::LineOut => (17, 19),
        }
    }
}

pub const ROUTING_LEN: usize = 22;
pub const ROUTE_ON: u8 = 0x20;

/// Routing tables for one input: (left table, right table).
pub fn routing_tables(outputs: &[Output]) -> ([u8; ROUTING_LEN], [u8; ROUTING_LEN]) {
    let (mut l, mut r) = ([0u8; ROUTING_LEN], [0u8; ROUTING_LEN]);
    for o in outputs {
        let (pl, pr) = o.positions();
        l[pl] = ROUTE_ON;
        r[pr] = ROUTE_ON;
    }
    (l, r)
}

/// `EffectKey::MicInputMute` of goxlr-utility (`types/src/lib.rs:260`).
pub const EFFECT_MIC_INPUT_MUTE: u32 = 0x0158;
pub const MIC_KEY_TYPE: u32 = 0x000;
pub const MIC_KEY_DYNAMIC_GAIN: u32 = 0x001;
pub const MIC_KEY_CONDENSER_GAIN: u32 = 0x002;
pub const MIC_KEY_JACK_GAIN: u32 = 0x003;

/// Body of SetMicrophoneParameters: per entry key (u32 LE) + 4 value bytes.
pub fn mic_params_body(entries: &[(u32, [u8; 4])]) -> Vec<u8> {
    let mut v = Vec::with_capacity(entries.len() * 8);
    for (k, val) in entries {
        v.extend_from_slice(&k.to_le_bytes());
        v.extend_from_slice(val);
    }
    v
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ButtonState {
    /// Bit N = button N pressed (mapping to names is added in a later step).
    pub buttons: u32,
    /// Pitch, Gender, Reverb, Echo (signed).
    pub encoders: [i8; 4],
    /// Raw fader/channel volumes, 0..=255.
    pub volumes: [u8; 4],
}

/// "1.4.3 (build 110)" from the 24-byte hardware-info response (layout from the reference).
pub fn describe_firmware(d: &[u8]) -> String {
    if d.len() < 8 {
        return "unknown".into();
    }
    let packed = u32::from_le_bytes(d[0..4].try_into().unwrap());
    let build = u32::from_le_bytes(d[4..8].try_into().unwrap());
    format!("{}.{}.{} (build {build})", packed >> 12, (packed >> 8) & 0xF, packed & 0xFF)
}

/// Serial number (zero-terminated ASCII in the first 24 bytes) of the serial-info response.
pub fn describe_serial(d: &[u8]) -> String {
    let s = &d[..d.len().min(24)];
    let end = s.iter().position(|&b| b == 0).unwrap_or(s.len());
    String::from_utf8_lossy(&s[..end]).into_owned()
}

impl ButtonState {
    /// One line: faders, encoders, raw buttons and the names of the pressed ones.
    pub fn describe(&self) -> String {
        let enc: Vec<String> = ENCODER_NAMES.iter().zip(self.encoders).map(|(n, v)| format!("{n}={v}")).collect();
        format!(
            "faders A..D={:?} {} buttons={:#08x} [{}]",
            self.volumes,
            enc.join(" "),
            self.buttons,
            self.pressed().join(", ")
        )
    }

    /// Names of the pressed buttons; unknown bits are shown as `bitN`.
    pub fn pressed(&self) -> Vec<String> {
        (0..32)
            .filter(|b| self.buttons & (1 << b) != 0)
            .map(|b| BUTTON_NAMES.get(b).map_or_else(|| format!("bit{b}"), |n| n.to_string()))
            .collect()
    }
}

pub fn parse_button_states(body: &[u8]) -> Result<ButtonState> {
    if body.len() < 12 {
        bail!("GetButtonStates body too short ({} bytes)", body.len());
    }
    Ok(ButtonState {
        buttons: u32::from_le_bytes(body[0..4].try_into().unwrap()),
        encoders: [body[4] as i8, body[5] as i8, body[6] as i8, body[7] as i8],
        volumes: [body[8], body[9], body[10], body[11]],
    })
}
