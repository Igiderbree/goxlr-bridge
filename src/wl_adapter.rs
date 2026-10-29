//! Wave Link 3 as an `AudioBackend`: keeps the matrix model current from notifications and
//! applies level/mute commands (JSON-RPC over the local WebSocket, see wavelink.rs).

use crate::adapters::{AudioBackend, Bus, Thread};
use crate::engine::{AudioCmd, AudioEvent, CellPatch, ChannelPatch, ConnState, LogLevel, MCell, MChannel, MMix, Matrix, MeterKey, MixPatch};
use crate::model::Target;
use crate::wavelink::Client;
use anyhow::Result;
use serde_json::{json, Value};
use std::{sync::mpsc::Receiver, time::Duration};

pub struct WaveLinkAdapter {
    preferred_port: Option<u16>,
}

impl WaveLinkAdapter {
    pub fn new(preferred_port: Option<u16>) -> Self {
        WaveLinkAdapter { preferred_port }
    }
}

fn f(v: &Value) -> Option<f32> {
    v.as_f64().map(|x| x as f32)
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}

fn cell_id(m: &Value) -> String {
    // interface revision 2 uses `id`, the older spec `mixId`
    m["id"].as_str().or_else(|| m["mixId"].as_str()).unwrap_or_default().to_owned()
}

pub fn parse_channels(v: &Value) -> Vec<MChannel> {
    v["channels"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| MChannel {
            id: s(&c["id"]),
            name: s(&c["name"]),
            kind: s(&c["type"]),
            level: f(&c["level"]).unwrap_or(1.0),
            muted: c["isMuted"].as_bool().unwrap_or(false),
            mixes: c["mixes"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|m| MCell { id: cell_id(m), level: f(&m["level"]).unwrap_or(1.0), muted: m["isMuted"].as_bool().unwrap_or(false) })
                .collect(),
        })
        .collect()
}

pub fn parse_mixes(v: &Value) -> Vec<MMix> {
    v["mixes"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|m| MMix { id: s(&m["id"]), name: s(&m["name"]), level: f(&m["level"]).unwrap_or(1.0), muted: m["isMuted"].as_bool().unwrap_or(false) })
        .collect()
}

pub fn parse_channel_patch(p: &Value) -> ChannelPatch {
    ChannelPatch {
        id: s(&p["id"]),
        name: p["name"].as_str().map(str::to_owned),
        level: f(&p["level"]),
        muted: p["isMuted"].as_bool(),
        mixes: p["mixes"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|m| CellPatch { id: cell_id(m), level: f(&m["level"]), muted: m["isMuted"].as_bool() })
            .collect(),
    }
}

pub fn parse_mix_patch(p: &Value) -> MixPatch {
    MixPatch { id: s(&p["id"]), name: p["name"].as_str().map(str::to_owned), level: f(&p["level"]), muted: p["isMuted"].as_bool() }
}

fn fetch(c: &mut Client) -> Result<Matrix> {
    let channels = c.call("getChannels", Value::Null)?;
    let mixes = c.call("getMixes", Value::Null)?;
    Ok(Matrix { channels: parse_channels(&channels), mixes: parse_mixes(&mixes) })
}

/// Subscribes/unsubscribes level meters so that exactly `want` is active (the official plugin's
/// format: a concrete id, `subId` only for a channel inside one mix).
fn sync_meters(c: &mut Client, subscribed: &mut Vec<MeterKey>, want: &[MeterKey]) -> Result<()> {
    let sub = |k: &MeterKey, on: bool| {
        let mut m = json!({ "id": k.id, "isEnabled": on, "type": k.kind });
        if let Some(s) = &k.sub {
            m["subId"] = json!(s);
        }
        json!({ "levelMeterChanged": m })
    };
    for k in subscribed.clone().iter().filter(|k| !want.contains(k)) {
        let _ = c.call("setSubscription", sub(k, false));
        subscribed.retain(|x| x != k);
    }
    let add: Vec<&MeterKey> = want.iter().filter(|k| !subscribed.contains(k)).collect();
    for k in add {
        c.call("setSubscription", sub(k, true))?;
        subscribed.push(k.clone());
    }
    Ok(())
}

/// Peak (max of left/right, 0..1) per meter of a `levelMeterChanged` notification.
pub fn parse_meters(p: &Value) -> Vec<(MeterKey, f32)> {
    let mut out = Vec::new();
    for (list, kind) in [("channels", "channel"), ("mixes", "mix")] {
        for e in p[list].as_array().into_iter().flatten() {
            let level = f(&e["levelLeftPercentage"]).unwrap_or(0.0).max(f(&e["levelRightPercentage"]).unwrap_or(0.0)).clamp(0.0, 1.0);
            out.push((MeterKey { kind: kind.into(), id: s(&e["id"]), sub: e["subId"].as_str().map(str::to_owned) }, level));
        }
    }
    out
}

fn apply(c: &mut Client, cmd: &AudioCmd, subscribed: &mut Vec<MeterKey>) -> Result<()> {
    let (method, params) = match cmd {
        AudioCmd::Meters(want) => return sync_meters(c, subscribed, want),
        AudioCmd::Reconnect => anyhow::bail!("Neuverbindung nach dem Standby"),
        AudioCmd::SetLevel { target, level } => match target {
            Target::Cell { channel, mix } => ("setChannel", json!({ "id": channel, "mixes": [{ "id": mix, "level": level }] })),
            Target::Channel { channel } => ("setChannel", json!({ "id": channel, "level": level })),
            Target::Mix { mix } => ("setMix", json!({ "id": mix, "level": level })),
        },
        AudioCmd::SetMuted { target, muted } => match target {
            Target::Cell { channel, mix } => ("setChannel", json!({ "id": channel, "mixes": [{ "id": mix, "isMuted": muted }] })),
            Target::Channel { channel } => ("setChannel", json!({ "id": channel, "isMuted": muted })),
            Target::Mix { mix } => ("setMix", json!({ "id": mix, "isMuted": muted })),
        },
    };
    c.call(method, params).map(|_| ())
}

impl AudioBackend for WaveLinkAdapter {
    fn name(&self) -> &'static str {
        "Wave Link"
    }

    fn session(&mut self, bus: &Bus, cmds: &Receiver<AudioCmd>) -> Result<()> {
        bus.audio(AudioEvent::State(ConnState::Connecting));
        while cmds.try_recv().is_ok() {} // stale
        let mut c = Client::connect_with(self.preferred_port)?;
        let _ = c.call("setSubscription", json!({ "focusedAppChanged": { "isEnabled": true } }));
        let mut matrix = fetch(&mut c)?;
        bus.log(LogLevel::Info, format!("Wave Link verbunden (Port {}): {} Kanäle, {} Mixe", c.port, matrix.channels.len(), matrix.mixes.len()));
        bus.audio(AudioEvent::State(ConnState::Connected));
        bus.audio(AudioEvent::Matrix(matrix.clone()));
        c.set_read_timeout(Duration::from_millis(25))?;
        let mut queue: Vec<Value> = std::mem::take(&mut c.pending);
        let mut subscribed: Vec<MeterKey> = Vec::new();
        bus.beats.set_active(Thread::WaveLink, true);
        struct Off(std::sync::Arc<crate::adapters::Beats>);
        impl Drop for Off {
            fn drop(&mut self) {
                self.0.set_active(Thread::WaveLink, false);
            }
        }
        let _off = Off(bus.beats.clone());
        loop {
            if bus.stopped() {
                return Ok(());
            }
            bus.beats.beat(Thread::WaveLink, "Warten");
            while let Ok(cmd) = cmds.try_recv() {
                bus.beats.beat(Thread::WaveLink, "Befehl senden");
                if let Err(e) = apply(&mut c, &cmd, &mut subscribed) {
                    let msg = format!("{e:#}");
                    if msg.contains("rpc error") {
                        bus.log(LogLevel::Warn, format!("Wave Link lehnt Befehl ab: {msg}"));
                    } else {
                        return Err(e);
                    }
                }
                queue.append(&mut c.pending);
            }
            let msg = match queue.pop() {
                Some(m) => Some(m),
                None => c.read_json()?,
            };
            let Some(m) = msg else { continue };
            let p = &m["params"];
            match m["method"].as_str().unwrap_or_default() {
                "channelChanged" => bus.audio(AudioEvent::Channel(parse_channel_patch(p))),
                "mixChanged" => bus.audio(AudioEvent::Mix(parse_mix_patch(p))),
                "levelMeterChanged" => {
                    let list = parse_meters(p);
                    if !list.is_empty() {
                        bus.audio(AudioEvent::Meter(list));
                    }
                }
                "channelsChanged" => {
                    matrix.channels = parse_channels(p);
                    bus.audio(AudioEvent::Matrix(matrix.clone()));
                }
                "mixesChanged" => {
                    matrix.mixes = parse_mixes(p);
                    bus.audio(AudioEvent::Matrix(matrix.clone()));
                }
                _ => {}
            }
            // keep the local copy in step so full-list events do not drop newer values
            match m["method"].as_str().unwrap_or_default() {
                "channelChanged" => matrix.apply_channel(&parse_channel_patch(p)),
                "mixChanged" => matrix.apply_mix(&parse_mix_patch(p)),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_revision_2_channel_json() {
        let v: Value = serde_json::from_str(
            r#"{"channels":[{"id":"c1","name":"System","type":"Software","level":1,"isMuted":false,"apps":[],"effects":[],
               "mixes":[{"id":"m1","isMuted":true,"level":0.5}]}]}"#,
        )
        .unwrap();
        let ch = parse_channels(&v);
        assert_eq!(ch[0].mixes[0], MCell { id: "m1".into(), level: 0.5, muted: true });
        assert_eq!(ch[0].kind, "Software");
    }

    #[test]
    fn parses_partial_channel_changed() {
        let v: Value = serde_json::from_str(r#"{"id":"c1","name":"Music","type":"Software","mixes":[{"id":"m1","isMuted":false,"level":0.9}]}"#).unwrap();
        let p = parse_channel_patch(&v);
        assert_eq!(p.level, None);
        assert_eq!(p.mixes[0].level, Some(0.9));
        assert_eq!(p.name.as_deref(), Some("Music"));
    }

    #[test]
    fn old_spec_mix_id_is_accepted() {
        let v: Value = serde_json::from_str(r#"{"id":"c1","mixes":[{"mixId":"m9","level":0.1}]}"#).unwrap();
        assert_eq!(parse_channel_patch(&v).mixes[0].id, "m9");
    }

    #[test]
    fn parses_level_meter_notifications_like_the_official_plugin_sees_them() {
        let v: Value = serde_json::from_str(
            r#"{"channels":[{"id":"c1","subId":"m1","levelLeftPercentage":0.25,"levelRightPercentage":0.5},{"id":"c2","levelLeftPercentage":0.1,"levelRightPercentage":0}],
                "mixes":[{"id":"m1","levelLeftPercentage":2.0,"levelRightPercentage":0}]}"#,
        )
        .unwrap();
        let m = parse_meters(&v);
        assert_eq!(m[0], (MeterKey { kind: "channel".into(), id: "c1".into(), sub: Some("m1".into()) }, 0.5), "peak of left and right");
        assert_eq!(m[1].0, MeterKey { kind: "channel".into(), id: "c2".into(), sub: None });
        assert_eq!(m[2], (MeterKey { kind: "mix".into(), id: "m1".into(), sub: None }, 1.0), "clamped to 1");
        assert!(parse_meters(&json!({})).is_empty());
    }
}