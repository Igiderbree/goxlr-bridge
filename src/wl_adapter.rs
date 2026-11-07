//! Wave Link 3 as an `AudioBackend`: keeps the matrix model current from notifications and
//! applies level/mute commands (JSON-RPC over the local WebSocket, see wavelink.rs).

use crate::adapters::{AudioBackend, Bus, Thread};
use crate::engine::{AudioCmd, AudioEvent, CellPatch, ChannelPatch, ConnState, LogLevel, MCell, MChannel, MMix, Matrix, MeterKey, MixPatch};
use crate::model::Target;
use crate::wavelink::Client;
use anyhow::Result;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, VecDeque},
    sync::mpsc::{Receiver, RecvTimeoutError},
    time::{Duration, Instant},
};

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

fn level_request(target: &Target, level: f32) -> (&'static str, Value) {
    match target {
        Target::Cell { channel, mix } => ("setChannel", json!({ "id": channel, "mixes": [{ "id": mix, "level": level }] })),
        Target::Channel { channel } => ("setChannel", json!({ "id": channel, "level": level })),
        Target::Mix { mix } => ("setMix", json!({ "id": mix, "level": level })),
    }
}

fn mute_request(target: &Target, muted: bool) -> (&'static str, Value) {
    match target {
        Target::Cell { channel, mix } => ("setChannel", json!({ "id": channel, "mixes": [{ "id": mix, "isMuted": muted }] })),
        Target::Channel { channel } => ("setChannel", json!({ "id": channel, "isMuted": muted })),
        Target::Mix { mix } => ("setMix", json!({ "id": mix, "isMuted": muted })),
    }
}

/// Levels on their way out: per target only the newest value waits, and a target gets its next
/// value when Wave Link answered the previous one. So the first value leaves at once, a moving
/// fader never builds a queue of old values, and the rate adapts to how fast Wave Link is.
#[derive(Default)]
pub struct Coalescer {
    wanted: Vec<(String, Target, f32)>,
    in_flight: HashMap<String, Instant>,
}

impl Coalescer {
    pub fn offer(&mut self, target: Target, level: f32) {
        let key = format!("{target:?}");
        match self.wanted.iter_mut().find(|(k, _, _)| *k == key) {
            Some(w) => w.2 = level,
            None => self.wanted.push((key, target, level)),
        }
    }

    /// The next value to write, if any target is free; marks it as under way.
    pub fn next(&mut self, now: Instant) -> Option<(String, Target, f32)> {
        let free = |k: &String, m: &HashMap<String, Instant>| m.get(k).is_none_or(|t| now.duration_since(*t) >= REPLY_PATIENCE);
        let i = self.wanted.iter().position(|(k, _, _)| free(k, &self.in_flight))?;
        let w = self.wanted.remove(i);
        self.in_flight.insert(w.0.clone(), now);
        Some(w)
    }

    pub fn answered(&mut self, key: &str) {
        self.in_flight.remove(key);
    }
}

/// An unanswered write does not hold a target back longer than this.
const REPLY_PATIENCE: Duration = Duration::from_millis(500);
/// Without commands the socket is looked at this often; a command wakes the thread at once.
const IDLE_WAIT: Duration = Duration::from_millis(10);
/// At most this many incoming messages before the commands get their turn again.
const READ_BURST: usize = 64;

impl AudioBackend for WaveLinkAdapter {
    fn name(&self) -> &'static str {
        "Wave Link"
    }

    fn session(&mut self, bus: &Bus, cmds: &Receiver<AudioCmd>) -> Result<()> {
        crate::util::raise_thread_priority();
        bus.audio(AudioEvent::State(ConnState::Connecting));
        while cmds.try_recv().is_ok() {} // stale
        let mut c = Client::connect_with(self.preferred_port)?;
        let _ = c.call("setSubscription", json!({ "focusedAppChanged": { "isEnabled": true } }));
        let mut matrix = fetch(&mut c)?;
        bus.log(LogLevel::Info, format!("Wave Link verbunden (Port {}): {} Kanäle, {} Mixe", c.port, matrix.channels.len(), matrix.mixes.len()));
        bus.audio(AudioEvent::State(ConnState::Connected));
        bus.audio(AudioEvent::Matrix(matrix.clone()));
        c.set_nonblocking(true)?;
        let mut incoming: VecDeque<Value> = std::mem::take(&mut c.pending).into();
        let mut subscribed: Vec<MeterKey> = Vec::new();
        let mut out = Coalescer::default();
        // request id -> key of the level it carries (None: a mute)
        let mut waiting: HashMap<u64, Option<String>> = HashMap::new();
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
            // ---- what Wave Link sent
            let mut busy = false;
            for _ in 0..READ_BURST {
                let msg = match incoming.pop_front() {
                    Some(m) => Some(m),
                    None => c.read_json()?,
                };
                let Some(m) = msg else { break };
                busy = true;
                if let Some(id) = m["id"].as_u64() {
                    if let Some(key) = waiting.remove(&id) {
                        if let Some(k) = key {
                            out.answered(&k);
                            crate::latency::wl_reply(&k);
                        }
                        if let Some(err) = m.get("error") {
                            bus.log(LogLevel::Warn, format!("Wave Link lehnt Befehl ab: {err}"));
                        }
                    }
                    continue;
                }
                handle_notification(&m, bus, &mut matrix);
            }
            // ---- commands: sleeps only when there is nothing to do, a command ends the sleep
            let mut cmd = if busy {
                cmds.try_recv().ok()
            } else {
                match cmds.recv_timeout(IDLE_WAIT) {
                    Ok(c) => Some(c),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return Ok(()),
                }
            };
            while let Some(current) = cmd {
                bus.beats.beat(Thread::WaveLink, "Befehl senden");
                match current {
                    AudioCmd::SetLevel { target, level } => out.offer(target, level),
                    AudioCmd::SetMuted { target, muted } => {
                        let (method, params) = mute_request(&target, muted);
                        let id = c.send(method, params)?;
                        waiting.insert(id, None);
                    }
                    AudioCmd::Meters(want) => {
                        if let Err(e) = sync_meters(&mut c, &mut subscribed, &want) {
                            let msg = format!("{e:#}");
                            if !msg.contains("rpc error") {
                                return Err(e);
                            }
                            bus.log(LogLevel::Warn, format!("Wave Link lehnt Befehl ab: {msg}"));
                        }
                        incoming.extend(c.pending.drain(..));
                    }
                    AudioCmd::Reconnect => anyhow::bail!("Neuverbindung nach dem Standby"),
                }
                cmd = cmds.try_recv().ok();
            }
            // ---- levels: the newest value of every free target
            while let Some((key, target, level)) = out.next(Instant::now()) {
                bus.beats.beat(Thread::WaveLink, "Befehl senden");
                crate::latency::wl_write(&key);
                let (method, params) = level_request(&target, level);
                let id = c.send(method, params)?;
                waiting.insert(id, Some(key));
            }
            c.flush()?;
        }
    }
}

fn handle_notification(m: &Value, bus: &Bus, matrix: &mut Matrix) {
    let p = &m["params"];
    match m["method"].as_str().unwrap_or_default() {
        "channelChanged" => {
            bus.audio(AudioEvent::Channel(parse_channel_patch(p)));
            // keep the local copy in step so full-list events do not drop newer values
            matrix.apply_channel(&parse_channel_patch(p));
        }
        "mixChanged" => {
            bus.audio(AudioEvent::Mix(parse_mix_patch(p)));
            matrix.apply_mix(&parse_mix_patch(p));
        }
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

    fn cell(m: &str) -> Target {
        Target::Cell { channel: "c1".into(), mix: m.into() }
    }

    #[test]
    fn the_first_value_leaves_at_once_and_only_the_newest_waits() {
        let t0 = Instant::now();
        let mut o = Coalescer::default();
        o.offer(cell("m1"), 0.1);
        let (k, _, l) = o.next(t0).unwrap();
        assert_eq!(l, 0.1);
        assert!(o.next(t0).is_none(), "nothing else wants out");
        // while the answer is outstanding values replace each other
        o.offer(cell("m1"), 0.2);
        o.offer(cell("m1"), 0.3);
        assert!(o.next(t0 + Duration::from_millis(5)).is_none());
        o.answered(&k);
        assert_eq!(o.next(t0 + Duration::from_millis(6)).unwrap().2, 0.3, "0.2 never goes out");
        assert!(o.next(t0 + Duration::from_millis(7)).is_none());
    }

    #[test]
    fn targets_do_not_wait_for_each_other_and_a_lost_answer_does_not_block() {
        let t0 = Instant::now();
        let mut o = Coalescer::default();
        o.offer(cell("m1"), 0.1);
        o.next(t0).unwrap();
        o.offer(cell("m2"), 0.5);
        assert_eq!(o.next(t0).unwrap().2, 0.5, "another target goes out at once");
        o.offer(cell("m1"), 0.2);
        assert!(o.next(t0 + Duration::from_millis(100)).is_none());
        assert_eq!(o.next(t0 + REPLY_PATIENCE).unwrap().2, 0.2, "no answer: the next value goes anyway");
    }

    /// Against a fake Wave Link on a real socket: an idle thread sends a command at once, and
    /// values arriving during an unanswered write collapse into the newest.
    #[test]
    fn session_sends_without_waiting_for_the_read_and_collapses_old_values() {
        use std::{net::TcpListener, sync::mpsc};
        use tungstenite::Message;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (seen_tx, seen) = mpsc::channel::<(f64, Instant)>();
        let (answer_tx, answer) = mpsc::channel::<()>();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            while let Ok(Message::Text(t)) = ws.read() {
                let v: Value = serde_json::from_str(&t).unwrap();
                let result = match v["method"].as_str().unwrap() {
                    "getApplicationInfo" => json!({ "appID": "EWL", "interfaceRevision": 2 }),
                    "getChannels" => json!({ "channels": [] }),
                    "getMixes" => json!({ "mixes": [] }),
                    "setChannel" => {
                        seen_tx.send((v["params"]["mixes"][0]["level"].as_f64().unwrap(), Instant::now())).unwrap();
                        if answer.recv_timeout(Duration::from_secs(5)).is_err() {
                            return;
                        }
                        json!({})
                    }
                    _ => json!({}),
                };
                ws.send(Message::Text(json!({ "id": v["id"], "jsonrpc": "2.0", "result": result }).to_string())).unwrap();
            }
        });
        let (tx, rx) = mpsc::channel();
        let bus = Bus::new(tx);
        let (cmd_tx, cmds) = mpsc::channel();
        let b2 = bus.clone();
        std::thread::spawn(move || {
            let mut a = WaveLinkAdapter::new(Some(port));
            let _ = a.session(&b2, &cmds);
        });
        // wait until the session is connected
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Ok(crate::adapters::Msg::Audio(AudioEvent::Matrix(_))) = rx.recv_timeout(Duration::from_millis(100)) {
                break;
            }
            assert!(Instant::now() < deadline, "no connection");
        }
        std::thread::sleep(Duration::from_millis(50)); // the session is idle now
        let t0 = Instant::now();
        cmd_tx.send(AudioCmd::SetLevel { target: cell("m1"), level: 0.25 }).unwrap();
        let (first, at) = seen.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(first, 0.25);
        assert!(at.duration_since(t0) < Duration::from_millis(200), "{:?}", at.duration_since(t0));
        // the answer is outstanding: these overwrite each other
        for level in [0.5, 0.75] {
            cmd_tx.send(AudioCmd::SetLevel { target: cell("m1"), level }).unwrap();
        }
        std::thread::sleep(Duration::from_millis(50));
        assert!(seen.try_recv().is_err(), "nothing goes out before the answer");
        answer_tx.send(()).unwrap();
        let (next, _) = seen.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(next, 0.75, "the newest, 0.5 is gone");
        answer_tx.send(()).unwrap();
    }
}
