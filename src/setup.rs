//! Writes the start configuration into the device (order follows the reference's profile load).

use crate::config::{Config, MicType};
use crate::device::Goxlr;
use crate::protocol::{self, Channel};
use anyhow::Result;

pub fn apply(x: &mut Goxlr, cfg: &Config) -> Result<()> {
    write(x, cfg, volumes_to_write(cfg, false))
}

/// The same while the bridge is running: a fader channel's volume IS the position of the motor, so
/// it stays untouched. Writing it would move the fader, and its readings would reach Wave Link as
/// if a hand had moved it (seen 2026-11-07: Game jumped from 40 to 100 %, 5 s after every start).
pub fn reapply(x: &mut Goxlr, cfg: &Config) -> Result<()> {
    write(x, cfg, volumes_to_write(cfg, true))
}

/// Volumes in writing order: explicit ones from the config, fader-only channels start at 0.
fn volumes_to_write(cfg: &Config, keep_faders: bool) -> Vec<(Channel, u8)> {
    let mut volumes: Vec<(Channel, u8)> = cfg.faders.iter().map(|c| (*c, 0)).collect();
    for (ch, v) in &cfg.volumes {
        volumes.retain(|(c, _)| c != ch);
        volumes.push((*ch, *v));
    }
    // Mic Monitor (direct monitoring level in the headphones) is always written, default off
    if !volumes.iter().any(|(c, _)| *c == Channel::MicMonitor) {
        volumes.push((Channel::MicMonitor, 0));
    }
    if keep_faders {
        volumes.retain(|(c, _)| !cfg.faders.contains(c));
    }
    volumes
}

fn write(x: &mut Goxlr, cfg: &Config, volumes: Vec<(Channel, u8)>) -> Result<()> {
    // 1. fader assignment
    for (i, ch) in cfg.faders.iter().enumerate() {
        x.assign_fader(i as u8, *ch as u8)?;
    }

    // 2. make sure nothing starts muted
    let mut unmute: Vec<Channel> = vec![Channel::Mic, Channel::System];
    unmute.extend(cfg.faders);
    unmute.dedup();
    for ch in unmute {
        x.set_channel_state(ch as u8, false)?;
    }

    // 3. volumes
    for (ch, v) in volumes {
        x.set_channel_volume(ch as u8, v)?;
    }

    // 4. microphone: type (phantom only for condenser) + gain
    let (gain_key, phantom) = match cfg.mic_type {
        MicType::Dynamic => (protocol::MIC_KEY_DYNAMIC_GAIN, 0u8),
        MicType::Condenser => (protocol::MIC_KEY_CONDENSER_GAIN, 1),
        MicType::Jack => (protocol::MIC_KEY_JACK_GAIN, 0),
    };
    let mut gain = [0u8; 4];
    gain[2..].copy_from_slice(&cfg.mic_gain.to_le_bytes());
    x.set_mic_params(&[(protocol::MIC_KEY_TYPE, [phantom, 0, 0, 0]), (gain_key, gain)])?;

    // 5. routing: every input gets a table, unlisted inputs are cleared
    for input in Channel::INPUTS {
        let outs = cfg.routing.iter().find(|(c, _)| *c == input).map(|(_, o)| o.as_slice()).unwrap_or(&[]);
        let (l, r) = protocol::routing_tables(outs);
        let (id_l, id_r) = input.input_ids().expect("routable input");
        x.set_routing(id_l, &l)?;
        x.set_routing(id_r, &r)?;
    }

    // 6. voice effects: neutral and off, encoders must not shape the sound
    if cfg.neutral_effects {
        neutralise_effects(x)?;
    }
    Ok(())
}

/// Effect keys from goxlr-utility (`EffectKey`). Amounts for reverb and echo are in dB where the
/// minimum (-36) is "knob at 0"; the encoder-enabled flags decouple the encoders from the DSP.
pub const NEUTRAL_EFFECTS: [(u32, i32); 13] = [
    (0x014e, 0),   // RobotEnabled
    (0x00d7, 0),   // MegaphoneEnabled
    (0x00d8, 0),   // HardTuneEnabled
    (0x00d5, 0),   // Encoder1Enabled (Pitch)
    (0x00d6, 0),   // Encoder2Enabled (Gender)
    (0x0150, 0),   // Encoder3Enabled (Reverb)
    (0x0151, 0),   // Encoder4Enabled (Echo)
    (0x005d, 0),   // PitchAmount
    (0x0060, 0),   // GenderAmount
    (0x0076, -36), // ReverbAmount
    (0x0075, -36), // EchoAmount
    (0x003c, 0),   // MegaphoneAmount
    (0x005a, 0),   // HardTuneAmount
];

pub fn neutralise_effects(x: &mut Goxlr) -> Result<()> {
    x.set_effects(&NEUTRAL_EFFECTS)?;
    for enc in 0..4u8 {
        x.set_encoder_value(enc, 0)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writing_again_leaves_the_fader_channels_alone() {
        let cfg = Config {
            mic_type: MicType::Dynamic,
            mic_gain: 0,
            routing: Vec::new(),
            // what the level display asks for: all four fader channels at 255
            volumes: vec![(Channel::Game, 255), (Channel::Chat, 255), (Channel::Music, 255), (Channel::Sample, 255), (Channel::Headphones, 167)],
            faders: [Channel::Game, Channel::Chat, Channel::Music, Channel::Sample],
            neutral_effects: false,
        };
        let first = volumes_to_write(&cfg, false);
        assert!(first.contains(&(Channel::Game, 255)), "the first write sets everything");
        let again = volumes_to_write(&cfg, true);
        assert!(again.iter().all(|(c, _)| !cfg.faders.contains(c)), "no motor moves: {again:?}");
        assert!(again.contains(&(Channel::Headphones, 167)), "the rest is written as before");
        assert!(again.contains(&(Channel::MicMonitor, 0)));
    }

    #[test]
    fn neutral_effects_cover_all_effect_switches_and_encoders() {
        let keys: Vec<u32> = NEUTRAL_EFFECTS.iter().map(|(k, _)| *k).collect();
        for k in [0x014e, 0x00d7, 0x00d8, 0x00d5, 0x00d6, 0x0150, 0x0151] {
            let v = NEUTRAL_EFFECTS.iter().find(|(key, _)| *key == k).map(|(_, v)| *v);
            assert_eq!(v, Some(0), "switch {k:#06x} must be written as off");
        }
        let mut sorted = keys.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), keys.len(), "no key twice");
        // reverb and echo amounts are dB where -36 is the minimum, not 0 (which would be full wet)
        assert_eq!(NEUTRAL_EFFECTS.iter().find(|(k, _)| *k == 0x0076).map(|(_, v)| *v), Some(-36));
        assert_eq!(NEUTRAL_EFFECTS.iter().find(|(k, _)| *k == 0x0075).map(|(_, v)| *v), Some(-36));
    }
}