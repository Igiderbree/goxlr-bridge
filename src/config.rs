//! Device start configuration: validation/resolution of the `device` section, plus import of
//! the legacy `config.toml` (schema 0) used before config.json existed.

use crate::model::{DeviceConfig, MicConfig};
use crate::protocol::{Channel, Output};
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

/// Valid mic gain in dB for every mic type (goxlr-utility: "Gain should be between 0 and 72dB").
pub const MAX_GAIN_DB: i64 = 72;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MicType {
    Dynamic,
    Condenser,
    Jack,
}

/// Resolved, validated device configuration (what `setup::apply` writes).
#[derive(Debug)]
pub struct Config {
    pub mic_type: MicType,
    pub mic_gain: u16,
    pub routing: Vec<(Channel, Vec<Output>)>,
    pub volumes: Vec<(Channel, u8)>,
    pub faders: [Channel; 4],
    pub neutral_effects: bool,
}

pub fn from_parts(
    mic_type: &str,
    gain: i64,
    routing: &BTreeMap<String, Vec<String>>,
    volumes: &BTreeMap<String, i64>,
    faders: &[String; 4],
) -> Result<Config> {
    let mic_type = match mic_type.to_ascii_lowercase().as_str() {
        "dynamic" => MicType::Dynamic,
        "condenser" => MicType::Condenser,
        "jack" => MicType::Jack,
        other => bail!("mic.type `{other}` must be dynamic, condenser or jack"),
    };
    if !(0..=MAX_GAIN_DB).contains(&gain) {
        bail!("mic.gain {gain} is outside 0..={MAX_GAIN_DB} dB");
    }

    let mut r = Vec::new();
    for (input, outs) in routing {
        let ch = Channel::parse(input)?;
        if ch.input_ids().is_none() {
            bail!("routing: `{input}` is not a routable input");
        }
        let outs = outs.iter().map(|o| Output::parse(o)).collect::<Result<Vec<_>>>()?;
        r.push((ch, outs));
    }

    let mut vols = Vec::new();
    for (name, v) in volumes {
        let ch = Channel::parse(name)?;
        let v = u8::try_from(*v).map_err(|_| anyhow::anyhow!("volumes.{name} = {v} is outside 0..=255"))?;
        vols.push((ch, v));
    }

    let f = [Channel::parse(&faders[0])?, Channel::parse(&faders[1])?, Channel::parse(&faders[2])?, Channel::parse(&faders[3])?];
    for (i, a) in f.iter().enumerate() {
        if f[..i].contains(a) {
            bail!("faders: channel `{}` is assigned twice", faders[i]);
        }
    }
    Ok(Config { mic_type, mic_gain: gain as u16, routing: r, volumes: vols, faders: f, neutral_effects: true })
}

pub fn resolve(d: &DeviceConfig) -> Result<Config> {
    let mut c = from_parts(&d.mic.r#type, d.mic.gain, &d.routing, &d.volumes, &d.faders)?;
    c.neutral_effects = d.neutral_effects;
    Ok(c)
}

// ---------------------------------------------------------------- legacy config.toml

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyConfig {
    mic: LegacyMic,
    #[serde(default)]
    routing: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    volumes: BTreeMap<String, i64>,
    faders: [String; 4],
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyMic {
    r#type: String,
    gain: i64,
}

/// Loads the legacy TOML file into the new device section.
pub fn load_legacy(path: &Path) -> Result<DeviceConfig> {
    let text = std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    let raw: LegacyConfig = toml::from_str(&text).with_context(|| format!("invalid {}", path.display()))?;
    let d = DeviceConfig {
        mic: MicConfig { r#type: raw.mic.r#type, gain: raw.mic.gain },
        routing: raw.routing,
        volumes: raw.volumes,
        faders: raw.faders,
        io: Default::default(),
        neutral_effects: true,
    };
    resolve(&d)?;
    Ok(d)
}

/// Directory for config.json: next to the executable, otherwise the nearest parent folder of the
/// executable that already has a config.json or config.toml (so `target\debug\goxlr-bridge.exe`
/// finds the project's files). The working directory is deliberately not searched.
pub fn data_dir(explicit: Option<PathBuf>) -> Result<PathBuf> {
    if let Some(p) = explicit {
        return Ok(p.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from(".")));
    }
    let exe = std::env::current_exe().context("cannot determine the executable path")?;
    for dir in exe.ancestors().skip(1).take(5) {
        if dir.join("config.json").is_file() || dir.join("config.toml").is_file() {
            return Ok(dir.to_path_buf());
        }
    }
    Ok(exe.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from(".")))
}
