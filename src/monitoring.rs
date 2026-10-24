//! Pure helpers for the monitoring mode (direct / wavelink); the state machine is in engine.rs.

use crate::engine::Matrix;
use crate::model::{Curve, DeviceConfig, MonitorMode};

/// Resolves the configured channel and mix names to Wave Link ids (case-insensitive, trimmed).
pub fn resolve(m: &Matrix, mic_channel: &str, monitor_mix: &str) -> Option<(String, String)> {
    let (c, x) = (mic_channel.trim(), monitor_mix.trim());
    if c.is_empty() || x.is_empty() {
        return None;
    }
    let channel = m.channels.iter().find(|ch| ch.name.trim().eq_ignore_ascii_case(c))?;
    let mix = m.mixes.iter().find(|mx| mx.name.trim().eq_ignore_ascii_case(x))?;
    Some((channel.id.clone(), mix.id.clone()))
}

/// GoXLR "Mic Monitor" volume (0..=255) for a Wave Link level (0..1): curve, then trim in dB.
pub fn volume(curve: &Curve, trim_db: f32, level: f32) -> u8 {
    let y = curve.apply(level.clamp(0.0, 1.0));
    (255.0 * y * 10f32.powf(trim_db / 20.0)).round().clamp(0.0, 255.0) as u8
}

/// The device section as it must be written for `mode`: in direct mode the mic is routed to the
/// headphones and Mic Monitor carries `volume`; otherwise that route is off and the volume 0.
pub fn device_for(base: &DeviceConfig, mode: MonitorMode, volume: u8) -> DeviceConfig {
    let mut d = base.clone();
    let direct = crate::belegung::direct_outputs(&d.io);
    let outs = d.routing.entry("mic".into()).or_default();
    outs.retain(|o| o != "headphones" && o != "line_out");
    let v = if mode == MonitorMode::Direct {
        outs.extend(direct.iter().map(|o| o.to_string()));
        volume
    } else {
        0
    };
    d.volumes.insert("mic_monitor".into(), v as i64);
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{MChannel, MMix};

    #[test]
    fn volume_follows_curve_and_trim() {
        assert_eq!(volume(&Curve::Linear, 0.0, 1.0), 255);
        assert_eq!(volume(&Curve::Linear, 0.0, 0.5), 128);
        assert_eq!(volume(&Curve::Linear, 0.0, 0.0), 0);
        assert_eq!(volume(&Curve::Linear, -6.0, 1.0), 128, "-6 dB is about half");
        assert_eq!(volume(&Curve::Linear, 12.0, 0.5), 255, "clamped at full scale");
        assert!(volume(&Curve::Log { k: 2.0 }, 0.0, 0.5) < 64, "log taper is lower at half level");
        assert_eq!(volume(&Curve::Linear, 0.0, 7.0), 255, "out-of-range levels are clamped");
    }

    #[test]
    fn device_for_switches_the_mic_headphone_route() {
        let mut base = DeviceConfig::default();
        base.routing.insert("mic".into(), vec!["chat_mic".into(), "headphones".into()]);
        let d = device_for(&base, MonitorMode::Wavelink, 200);
        assert_eq!(d.routing["mic"], vec!["chat_mic".to_string()], "the route is owned by the mode");
        assert_eq!(d.volumes["mic_monitor"], 0);
        let d = device_for(&base, MonitorMode::Direct, 200);
        assert_eq!(d.routing["mic"], vec!["chat_mic".to_string(), "headphones".to_string()]);
        assert_eq!(d.volumes["mic_monitor"], 200);
        let mut none = DeviceConfig::default();
        none.routing.remove("mic");
        assert_eq!(device_for(&none, MonitorMode::Direct, 1).routing["mic"], vec!["headphones".to_string()]);
    }

    #[test]
    fn names_resolve_case_insensitively() {
        let m = Matrix {
            channels: vec![MChannel { id: "c".into(), name: "Chat Mic (2- GoXLR)".into(), ..Default::default() }],
            mixes: vec![MMix { id: "m".into(), name: "Personal Mix".into(), ..Default::default() }],
        };
        assert_eq!(resolve(&m, " chat mic (2- goxlr) ", "personal mix"), Some(("c".into(), "m".into())));
        assert_eq!(resolve(&m, "Chat Mic", "Personal Mix"), None, "exact names only");
        assert_eq!(resolve(&m, "", "Personal Mix"), None);
    }
}
