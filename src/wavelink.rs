//! Wave Link 3 local WebSocket / JSON-RPC 2.0 client (unofficial protocol, reconstructed
//! from the official Stream Deck plugin; see ARCHITEKTUR.md). Milestone 2: read-only.
//!
//! Only these methods are used: getApplicationInfo, getInputDevices, getOutputDevices,
//! getChannels, getMixes. Nothing is changed in Wave Link.

use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use std::{
    net::{SocketAddr, TcpStream},
    path::PathBuf,
    time::{Duration, Instant},
};
use tungstenite::{client::IntoClientRequest, http::HeaderValue, Message, WebSocket};

const PACKAGE: &str = "Elgato.WaveLink_g54w8ztgkx496";
const FALLBACK_PORTS: std::ops::RangeInclusive<u16> = 1884..=1893;

fn ws_info_path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Packages").join(PACKAGE).join("LocalState").join("ws-info.json"))
}

/// Candidate ports: the one in ws-info.json first, then the documented fallback range.
pub fn candidate_ports() -> Vec<u16> {
    let mut ports = Vec::new();
    if let Some(text) = ws_info_path().and_then(|p| std::fs::read_to_string(p).ok()) {
        if let Some(p) = serde_json::from_str::<Value>(&text).ok().and_then(|v| v["port"].as_u64()) {
            ports.push(p as u16);
        }
    }
    let first = ports.clone();
    ports.extend(FALLBACK_PORTS.filter(|p| !first.contains(p)));
    ports
}

pub struct Client {
    ws: WebSocket<TcpStream>,
    next_id: u64,
    /// Notifications that arrived while waiting for a response.
    pub pending: Vec<Value>,
    pub port: u16,
}

impl Client {
    pub fn connect() -> Result<Client> {
        Self::connect_with(None)
    }

    /// `preferred` is tried first (config override), then ws-info.json and the fallback range.
    pub fn connect_with(preferred: Option<u16>) -> Result<Client> {
        let mut last = None;
        let mut ports = candidate_ports();
        if let Some(p) = preferred {
            ports.retain(|x| *x != p);
            ports.insert(0, p);
        }
        for port in ports {
            match Self::connect_port(port) {
                Ok(c) => return Ok(c),
                Err(e) => last = Some(format!("port {port}: {e:#}")),
            }
        }
        bail!("Wave Link not reachable ({})", last.unwrap_or_default())
    }

    fn connect_port(port: u16) -> Result<Client> {
        let addr: SocketAddr = ([127, 0, 0, 1], port).into();
        let stream = TcpStream::connect_timeout(&addr, Duration::from_millis(500))?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        stream.set_write_timeout(Some(Duration::from_secs(5)))?;
        let mut req = format!("ws://127.0.0.1:{port}").into_client_request()?;
        req.headers_mut().insert("Origin", HeaderValue::from_static("streamdeck://"));
        let (ws, _) = tungstenite::client(req, stream).map_err(|e| anyhow!("websocket handshake: {e}"))?;
        let mut c = Client { ws, next_id: 1, pending: Vec::new(), port };
        let info = c.call("getApplicationInfo", Value::Null)?;
        if info["appID"] != "EWL" {
            bail!("not Wave Link (appID {})", info["appID"]);
        }
        if info["interfaceRevision"].as_u64().unwrap_or(0) < 1 {
            bail!("unsupported interface revision {}", info["interfaceRevision"]);
        }
        Ok(c)
    }

    /// Writes a request and returns its id; the answer comes in through `read_json`.
    pub fn send(&mut self, method: &str, params: Value) -> Result<u64> {
        let id = self.next_id;
        self.next_id += 1;
        let req = json!({ "id": id, "jsonrpc": "2.0", "method": method, "params": params });
        match self.ws.send(Message::Text(req.to_string())) {
            Ok(()) => Ok(id),
            // non-blocking socket, send buffer full: the frame is queued, `flush` finishes it
            Err(tungstenite::Error::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(id),
            Err(e) => Err(e.into()),
        }
    }

    pub fn flush(&mut self) -> Result<()> {
        match self.ws.flush() {
            Ok(()) => Ok(()),
            Err(tungstenite::Error::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.send(method, params)?;
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            let _ = self.flush();
            let Some(msg) = self.read_json()? else {
                std::thread::sleep(Duration::from_millis(1)); // non-blocking socket: nothing there yet
                continue;
            };
            if msg["id"] == id {
                if let Some(err) = msg.get("error") {
                    bail!("{method}: rpc error {err}");
                }
                return Ok(msg["result"].clone());
            }
            self.pending.push(msg); // a notification or the answer to an earlier `send`
        }
        bail!("{method}: no response")
    }

    /// Reads one JSON message; Ok(None) on read timeout or non-text frames.
    pub fn read_json(&mut self) -> Result<Option<Value>> {
        match self.ws.read() {
            Ok(Message::Text(t)) => Ok(Some(serde_json::from_str(&t).context("invalid JSON from Wave Link")?)),
            Ok(Message::Close(_)) => bail!("Wave Link closed the connection"),
            Ok(_) => Ok(None),
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn set_nonblocking(&mut self, on: bool) -> Result<()> {
        self.ws.get_ref().set_nonblocking(on)?;
        Ok(())
    }

    pub fn set_read_timeout(&mut self, d: Duration) -> Result<()> {
        self.ws.get_ref().set_read_timeout(Some(d))?;
        Ok(())
    }
}

/// Removes bulky image data before printing.
fn strip_images(v: &mut Value) {
    match v {
        Value::Object(m) => {
            m.remove("image");
            m.remove("imgData");
            m.values_mut().for_each(strip_images);
        }
        Value::Array(a) => a.iter_mut().for_each(strip_images),
        _ => {}
    }
}

fn pct(v: &Value) -> String {
    v.as_f64().map_or("-".into(), |x| format!("{:.0}%", x * 100.0))
}

fn flag(v: &Value) -> &'static str {
    match v.as_bool() {
        Some(true) => "muted",
        Some(false) => "on",
        None => "?",
    }
}

fn name<'a>(v: &'a Value) -> &'a str {
    v["name"].as_str().unwrap_or("?")
}

fn print_summary(inputs: &Value, outputs: &Value, channels: &Value, mixes: &Value) {
    println!("Input devices:");
    for d in inputs["inputDevices"].as_array().into_iter().flatten() {
        println!("  {} [{}]{}", name(d), d["id"].as_str().unwrap_or("?"), if d["isWaveDevice"] == true { " (Wave device)" } else { "" });
        for i in d["inputs"].as_array().into_iter().flatten() {
            let gain = i["gain"]["value"].as_f64().map_or(String::new(), |g| format!(", gain {:.0}%", g * 100.0));
            println!("    - {} [{}] {}{gain}", name(i), i["id"].as_str().unwrap_or("?"), flag(&i["isMuted"]));
        }
    }
    println!("Output devices (main: {}/{}):", outputs["mainOutput"]["outputDeviceId"].as_str().unwrap_or("?"), outputs["mainOutput"]["outputId"].as_str().unwrap_or("?"));
    for d in outputs["outputDevices"].as_array().into_iter().flatten() {
        println!("  {} [{}]", name(d), d["id"].as_str().unwrap_or("?"));
        for o in d["outputs"].as_array().into_iter().flatten() {
            println!("    - {} [{}] level {} {}", name(o), o["id"].as_str().unwrap_or("?"), pct(&o["level"]), flag(&o["isMuted"]));
        }
    }
    println!("Mixes:");
    for m in mixes["mixes"].as_array().into_iter().flatten() {
        println!("  {} [{}] level {} {}", name(m), m["id"].as_str().unwrap_or("?"), pct(&m["level"]), flag(&m["isMuted"]));
    }
    println!("Channels:");
    for c in channels["channels"].as_array().into_iter().flatten() {
        let apps = c["apps"].as_array().map_or(0, |a| a.len());
        println!("  {} [{}] type {} level {} {} apps {apps}", name(c), c["id"].as_str().unwrap_or("?"), c["type"].as_str().unwrap_or("?"), pct(&c["level"]), flag(&c["isMuted"]));
        for m in c["mixes"].as_array().into_iter().flatten() {
            // interface revision 2 uses `id`, the older spec `mixId`
            let id = m["id"].as_str().or_else(|| m["mixId"].as_str()).unwrap_or("?");
            let mix_name = mixes["mixes"].as_array().into_iter().flatten().find(|x| x["id"] == id).map_or(id, name);
            println!("      in mix {mix_name}: level {} {}", pct(&m["level"]), flag(&m["isMuted"]));
        }
    }
}

fn brief(v: &Value) -> String {
    let mut v = v.clone();
    strip_images(&mut v);
    let s = v.to_string();
    if s.len() > 400 { format!("{}...", &s[..400]) } else { s }
}

/// Reads notifications for `ms` milliseconds and prints them (level meters only counted).
fn drain(c: &mut Client, ms: u64) -> Result<()> {
    c.set_read_timeout(Duration::from_millis(200))?;
    let end = Instant::now() + Duration::from_millis(ms);
    let mut meters = 0;
    let mut queued = std::mem::take(&mut c.pending);
    while Instant::now() < end || !queued.is_empty() {
        let Some(m) = queued.pop().or(c.read_json()?) else { continue };
        if m["method"] == "levelMeterChanged" {
            meters += 1;
        } else {
            println!("    <- {}", brief(&m));
        }
    }
    if meters > 0 {
        println!("    <- levelMeterChanged x{meters}");
    }
    Ok(())
}

/// Subscribes to events and makes small, reversible changes (Music channel level/mute,
/// Voice chat level in its mix); every change is restored. Prints the resulting events.
fn test_write(c: &mut Client) -> Result<()> {
    let sub = c.call("setSubscription", json!({
        "focusedAppChanged": { "isEnabled": true }
    }))?;
    println!("setSubscription -> {}", brief(&sub));
    drain(c, 1500)?;

    let channels = c.call("getChannels", Value::Null)?;
    let find = |n: &str| channels["channels"].as_array().into_iter().flatten().find(|x| x["name"] == n).cloned();
    let music = find("Music").context("channel `Music` not found")?;
    let voice = find("Voice chat").context("channel `Voice chat` not found")?;
    let (music_id, voice_id) = (music["id"].clone(), voice["id"].clone());
    let music_level = music["level"].clone();
    let music_muted = music["isMuted"].clone();
    let voice_mix = voice["mixes"].as_array().and_then(|m| m.first()).cloned().context("`Voice chat` has no mix")?;

    let mut steps: Vec<(String, Value)> = vec![
        ("Music channel level 0.9".into(), json!({ "id": music_id, "level": 0.9 })),
        ("Music channel muted".into(), json!({ "id": music_id, "isMuted": true })),
        ("Voice chat in mix level 0.9".into(), json!({ "id": voice_id, "mixes": [{ "id": voice_mix["id"], "level": 0.9 }] })),
        ("Voice chat in mix muted".into(), json!({ "id": voice_id, "mixes": [{ "id": voice_mix["id"], "isMuted": true }] })),
    ];
    let mut result = Ok(());
    for (label, params) in steps.drain(..) {
        println!("  {label}");
        match c.call("setChannel", params) {
            Ok(r) => println!("    result: {}", brief(&r)),
            Err(e) => {
                result = Err(e);
                break;
            }
        }
        drain(c, 800)?;
    }
    // restore the original state, whatever happened above
    println!("  restoring");
    let restore = [
        json!({ "id": music_id, "level": music_level, "isMuted": music_muted }),
        json!({ "id": voice_id, "mixes": [{ "id": voice_mix["id"], "level": voice_mix["level"], "isMuted": voice_mix["isMuted"] }] }),
    ];
    for p in restore {
        c.call("setChannel", p)?;
        drain(c, 500)?;
    }
    let after = c.call("getChannels", Value::Null)?;
    let same = |id: &Value| {
        let get = |v: &Value| v["channels"].as_array().into_iter().flatten().find(|x| x["id"] == *id).cloned();
        get(&channels) == get(&after)
    };
    println!("restored: Music {} / Voice chat {}", same(&music_id), same(&voice_id));
    result
}

/// `wavelink [dump|raw|events <secs>|subscribe <secs>|test-write]`
pub fn cli(args: &[String]) -> Result<()> {
    let sub = args.first().map(String::as_str).unwrap_or("dump");
    let mut c = Client::connect()?;
    let info = c.call("getApplicationInfo", Value::Null)?;
    println!("Wave Link on port {}: {} (appID {}, interface revision {})", c.port, info["name"].as_str().unwrap_or("?"), info["appID"].as_str().unwrap_or("?"), info["interfaceRevision"]);
    match sub {
        "dump" | "raw" => {
            let mut inputs = c.call("getInputDevices", Value::Null)?;
            let mut outputs = c.call("getOutputDevices", Value::Null)?;
            let mut channels = c.call("getChannels", Value::Null)?;
            let mut mixes = c.call("getMixes", Value::Null)?;
            if sub == "raw" {
                for (n, v) in [("inputDevices", &mut inputs), ("outputDevices", &mut outputs), ("channels", &mut channels), ("mixes", &mut mixes)] {
                    strip_images(v);
                    println!("{n}: {}", serde_json::to_string_pretty(v)?);
                }
            } else {
                print_summary(&inputs, &outputs, &channels, &mixes);
            }
            Ok(())
        }
        "events" => {
            let secs: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(30);
            println!("listening for notifications for {secs} s (change something in Wave Link; no subscription is set)");
            c.set_read_timeout(Duration::from_millis(500))?;
            let end = Instant::now() + Duration::from_secs(secs);
            let mut queued: Vec<Value> = std::mem::take(&mut c.pending);
            while Instant::now() < end {
                if let Some(m) = queued.pop().or(c.read_json()?) {
                    let mut m = m;
                    strip_images(&mut m);
                    println!("{}", m);
                }
            }
            Ok(())
        }
        "subscribe" => {
            let secs: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(20);
            let r = c.call("setSubscription", json!({
                "focusedAppChanged": { "isEnabled": true }
            }))?;
            println!("setSubscription -> {}", brief(&r));
            drain(&mut c, secs * 1000)
        }
        "try-sub" => {
            let shapes = [
                json!({ "levelMeterChanged": { "isEnabled": true, "type": "channel", "id": "all", "subId": "all" } }),
                json!({ "levelMeterChanged": { "isEnabled": true, "type": "channel", "id": "all", "subId": "" } }),
                json!({ "levelMeterChanged": { "isEnabled": true, "type": "all", "id": "all" } }),
                json!({ "levelMeterChanged": { "isEnabled": true, "type": "all", "id": "all", "subId": "all" } }),
                json!({ "levelMeterChanged": { "isEnabled": true, "type": "mix", "id": "all", "subId": "all" } }),
                json!({ "levelMeterChanged": { "isEnabled": true, "type": "input", "id": "all", "subId": "all" } }),
                json!({ "levelMeterChanged": { "isEnabled": true, "type": "output", "id": "all", "subId": "all" } }),
                json!({ "levelMeterChanged": { "isEnabled": true } }),
                json!({ "levelMeterChanged": { "isEnabled": false, "type": "all", "id": "all" } }),
            ];
            for s in shapes {
                match c.call("setSubscription", s.clone()) {
                    Ok(r) => println!("OK   {s} -> {}", brief(&r)),
                    Err(e) => println!("FAIL {s}: {e}"),
                }
            }
            Ok(())
        }
        "set-level" => {
            // development helper: wavelink set-level <channel name> <mix name> <0..1>
            let (Some(ch), Some(mix), Some(level)) = (args.get(1), args.get(2), args.get(3).and_then(|s| s.parse::<f64>().ok())) else {
                bail!("usage: wavelink set-level <channel name> <mix name> <0..1>");
            };
            if !(0.0..=1.0).contains(&level) {
                bail!("level must be 0..1");
            }
            let channels = c.call("getChannels", Value::Null)?;
            let mixes = c.call("getMixes", Value::Null)?;
            let cid = channels["channels"].as_array().into_iter().flatten().find(|x| x["name"] == *ch).map(|x| x["id"].clone()).context("channel not found")?;
            let mid = mixes["mixes"].as_array().into_iter().flatten().find(|x| x["name"] == *mix).map(|x| x["id"].clone()).context("mix not found")?;
            let r = c.call("setChannel", json!({ "id": cid, "mixes": [{ "id": mid, "level": level }] }))?;
            println!("{}", brief(&r));
            Ok(())
        }
        "meter" => {
            // development: wavelink meter <channel|mix|input|output> <name> [secs]
            // Subscribes like the official Stream Deck plugin (concrete id, never "all") and prints the meter values.
            let (Some(kind), Some(name)) = (args.get(1), args.get(2)) else { bail!("usage: wavelink meter <channel|mix|input|output> <name> [secs]") };
            let secs: u64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(6);
            let (list, key) = match kind.as_str() {
                "channel" => (c.call("getChannels", Value::Null)?, "channels"),
                "mix" => (c.call("getMixes", Value::Null)?, "mixes"),
                "input" => (c.call("getInputDevices", Value::Null)?, "inputDevices"),
                "output" => (c.call("getOutputDevices", Value::Null)?, "outputDevices"),
                other => bail!("unknown kind {other}"),
            };
            let id = list[key].as_array().into_iter().flatten().find(|x| x["name"] == *name).map(|x| x["id"].clone()).context("name not found")?;
            let r = c.call("setSubscription", json!({ "levelMeterChanged": { "id": id, "isEnabled": true, "type": kind } }));
            println!("setSubscription -> {}", r.as_ref().map_or_else(|e| format!("FAILED {e}"), |v| brief(v)));
            r?;
            c.set_read_timeout(Duration::from_millis(300))?;
            let end = Instant::now() + Duration::from_secs(secs);
            let (mut n, mut max_l, mut max_r) = (0, 0f64, 0f64);
            while Instant::now() < end {
                let Some(m) = c.read_json()? else { continue };
                if m["method"] != "levelMeterChanged" {
                    continue;
                }
                if n < 2 {
                    println!("sample message: {}", brief(&m));
                }
                n += 1;
                for group in m["params"].as_object().into_iter().flat_map(|o| o.values()) {
                    for e in group.as_array().into_iter().flatten().filter(|e| e["id"] == id) {
                        max_l = max_l.max(e["levelLeftPercentage"].as_f64().unwrap_or(0.0));
                        max_r = max_r.max(e["levelRightPercentage"].as_f64().unwrap_or(0.0));
                    }
                }
            }
            println!("{n} meter messages in {secs} s; max left {max_l:.3}, max right {max_r:.3}");
            let _ = c.call("setSubscription", json!({ "levelMeterChanged": { "id": id, "isEnabled": false, "type": kind } }));
            Ok(())
        }
        "set-mute" => {
            // development helper (simulates a mute click in Wave Link): wavelink set-mute <channel> <mix> <true|false>
            let (Some(ch), Some(mix), Some(muted)) = (args.get(1), args.get(2), args.get(3).and_then(|s| s.parse::<bool>().ok())) else {
                bail!("usage: wavelink set-mute <channel name> <mix name> <true|false>");
            };
            let channels = c.call("getChannels", Value::Null)?;
            let mixes = c.call("getMixes", Value::Null)?;
            let cid = channels["channels"].as_array().into_iter().flatten().find(|x| x["name"] == *ch).map(|x| x["id"].clone()).context("channel not found")?;
            let mid = mixes["mixes"].as_array().into_iter().flatten().find(|x| x["name"] == *mix).map(|x| x["id"].clone()).context("mix not found")?;
            let r = c.call("setChannel", json!({ "id": cid, "mixes": [{ "id": mid, "isMuted": muted }] }))?;
            println!("{}", brief(&r));
            Ok(())
        }
        "test-write" => test_write(&mut c),
        other => bail!("unknown wavelink subcommand `{other}` (dump, raw, events <s>, subscribe <s>, test-write)"),
    }
}
