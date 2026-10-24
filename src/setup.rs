//! Writes the start configuration into the device (order follows the reference's profile load).

use crate::config::{Config, MicType};
use crate::device::Goxlr;
use crate::protocol::{self, Channel};
use anyhow::Result;

pub fn apply(x: &mut Goxlr, cfg: &Config) -> Result<()> {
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

    // 3. volumes: explicit ones from the config, fader-only channels start at 0
    let mut volumes: Vec<(Channel, u8)> = cfg.faders.iter().map(|c| (*c, 0)).collect();
    for (ch, v) in &cfg.volumes {
        volumes.retain(|(c, _)| c != ch);
        volumes.push((*ch, *v));
    }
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
    Ok(())
}
