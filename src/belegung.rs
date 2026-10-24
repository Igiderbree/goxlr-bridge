//! The fixed channel layout ("Belegung") of the GoXLR, and the routing derived from it.
//!
//! Playback PC -> GoXLR: System = the Wave Link monitor -> headphones (and Line Out as a copy);
//! Game/Chat/Music/Sample carry only the replacement signal of the level display, are routed
//! nowhere and sit on the four faders. Recording GoXLR -> PC: Chat Mic = microphone,
//! Broadcast Stream Mix = Line In, Sampler = Console (optical). Nothing that comes from the PC
//! ever goes to Chat Mic, Broadcast or Sampler (that would feed back into Wave Link).
//!
//! The routing is not edited by hand any more: it follows from `device.io` (single source of
//! truth). A `device.routing` or `device.faders` in the file that deviates from the layout is
//! rejected with a message that names the difference.

use crate::model::{DeviceConfig, IoConfig, LineOutMode};
use serde::Serialize;
use std::collections::BTreeMap;

/// Faders 1-4, fixed.
pub const FADERS: [&str; 4] = ["game", "chat", "music", "sample"];
/// Inputs that come from the PC (Windows playback devices).
pub const PC_INPUTS: [&str; 5] = ["system", "game", "chat", "music", "sample"];
/// Outputs that go back to the PC (Windows recording devices).
pub const PC_OUTPUTS: [&str; 3] = ["chat_mic", "broadcast", "sampler"];
/// Volumes that `device.io` owns (not settable through `device.volumes`).
pub const IO_VOLUMES: [&str; 3] = ["line_in", "console", "line_out"];

fn push(r: &mut BTreeMap<String, Vec<String>>, input: &str, out: &str) {
    let v = r.entry(input.to_string()).or_default();
    if !v.iter().any(|o| o == out) {
        v.push(out.to_string());
    }
}

/// The routing of the layout, without what the monitoring mode adds (mic -> headphones/line out).
pub fn routing(io: &IoConfig) -> BTreeMap<String, Vec<String>> {
    let copy = io.line_out.mode == LineOutMode::Headphones;
    let mut r = BTreeMap::new();
    push(&mut r, "mic", "chat_mic");
    push(&mut r, "system", "headphones");
    if copy {
        push(&mut r, "system", "line_out");
    }
    for (name, input, target) in [("line_in", &io.line_in, "broadcast"), ("console", &io.console, "sampler")] {
        if !input.enabled {
            continue;
        }
        push(&mut r, name, target);
        if input.monitor {
            push(&mut r, name, "headphones");
            if copy {
                push(&mut r, name, "line_out");
            }
        }
    }
    r
}

/// The device section with routing, io volumes and faders filled in from the layout.
pub fn expand(d: &DeviceConfig) -> DeviceConfig {
    let mut e = d.clone();
    e.routing = routing(&d.io);
    e.faders = FADERS.map(String::from);
    let io = &d.io;
    e.volumes.insert("line_in".into(), if io.line_in.enabled { io.line_in.volume as i64 } else { 0 });
    e.volumes.insert("console".into(), if io.console.enabled { io.console.volume as i64 } else { 0 });
    e.volumes.insert("line_out".into(), if io.line_out.mode == LineOutMode::Headphones { io.line_out.volume as i64 } else { 0 });
    e
}

/// What the monitoring mode adds in direct mode: mic -> headphones, and -> line out when Line Out
/// copies the headphones and the mic is wanted there too.
pub fn direct_outputs(io: &IoConfig) -> Vec<&'static str> {
    let mut v = vec!["headphones"];
    if io.line_out.mode == LineOutMode::Headphones && io.line_out.mic_monitor {
        v.push("line_out");
    }
    v
}

/// Feedback rule: nothing from the PC may go back to the PC.
pub fn feedback_violations(routing: &BTreeMap<String, Vec<String>>) -> Vec<String> {
    let mut e = Vec::new();
    for input in PC_INPUTS {
        for out in routing.get(input).into_iter().flatten() {
            if PC_OUTPUTS.contains(&out.as_str()) {
                e.push(format!("{input} -> {out}"));
            }
        }
    }
    e
}

fn sorted(r: &BTreeMap<String, Vec<String>>) -> BTreeMap<String, Vec<String>> {
    r.iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| {
            let mut v = v.clone();
            v.sort();
            v.dedup();
            (k.clone(), v)
        })
        .collect()
}

/// Deviations of a stored device section from the layout (empty = fine). `routing` may be empty
/// (derived); mic -> headphones/line_out belongs to the monitoring mode and is ignored.
pub fn check(d: &DeviceConfig) -> Vec<String> {
    let mut e = Vec::new();
    let fixed = FADERS.map(String::from);
    if d.faders != fixed {
        e.push(format!("device.faders: die Fader liegen fest auf {} (gefunden: {})", FADERS.join(", "), d.faders.join(", ")));
    }
    for k in IO_VOLUMES {
        if d.volumes.contains_key(k) {
            e.push(format!("device.volumes.{k}: wird über device.io gesetzt, nicht über volumes"));
        }
    }
    let bad = feedback_violations(&d.routing);
    if !bad.is_empty() {
        e.push(format!("device.routing: vom PC zurück zum PC ist verboten (Rückkopplung): {}", bad.join(", ")));
    }
    if !d.routing.is_empty() {
        let mut stored = d.routing.clone();
        if let Some(m) = stored.get_mut("mic") {
            m.retain(|o| o != "headphones" && o != "line_out");
        }
        let want = routing(&d.io);
        if sorted(&stored) != sorted(&want) {
            let fmt = |r: &BTreeMap<String, Vec<String>>| r.iter().map(|(k, v)| format!("{k} -> {}", v.join("+"))).collect::<Vec<_>>().join("; ");
            e.push(format!(
                "device.routing weicht von der festen Belegung ab (das Routing ergibt sich aus device.io; Feld leer lassen). Erwartet: {}. Gefunden: {}",
                fmt(&sorted(&want)),
                fmt(&sorted(&stored))
            ));
        }
    }
    let io = &d.io;
    for (name, v) in [("line_in", io.line_in.volume), ("console", io.console.volume), ("line_out", io.line_out.volume)] {
        if v > 255 {
            e.push(format!("device.io.{name}.volume: 0..255"));
        }
    }
    e
}

/// One row of the "Belegung" table.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Row {
    /// Windows device / GoXLR connector.
    pub device: String,
    /// GoXLR channel.
    pub channel: String,
    pub direction: &'static str,
    pub usage: String,
    pub active: bool,
}

/// The layout as a table (Gerät page). `level_sim` tells what the fader channels carry.
pub fn table(d: &DeviceConfig, level_sim: bool) -> Vec<Row> {
    let io = &d.io;
    let mut rows = vec![Row {
        device: "System (GoXLR)".into(),
        channel: "system".into(),
        direction: "PC -> GoXLR",
        usage: format!("Wave-Link-Monitor -> Kopfhörer{}", if io.line_out.mode == LineOutMode::Headphones { " + Line Out" } else { "" }),
        active: true,
    }];
    for (i, (dev, ch)) in [("Game", "game"), ("Chat", "chat"), ("Music", "music"), ("Sample", "sample")].iter().enumerate() {
        rows.push(Row {
            device: format!("{dev} (GoXLR)"),
            channel: (*ch).into(),
            direction: "PC -> GoXLR",
            usage: format!("Fader {}: {}; nirgendwohin geroutet", i + 1, if level_sim { "Ersatzsignal der Pegelanzeige" } else { "kein Signal" }),
            active: level_sim,
        });
    }
    rows.push(Row { device: "Chat Mic (GoXLR)".into(), channel: "mic".into(), direction: "GoXLR -> PC", usage: "Mikrofon".into(), active: true });
    rows.push(Row {
        device: "Broadcast Stream Mix (GoXLR)".into(),
        channel: "line_in".into(),
        direction: "GoXLR -> PC",
        usage: format!("Line In{}", if io.line_in.monitor { ", zusätzlich direkt abgehört" } else { "" }),
        active: io.line_in.enabled,
    });
    rows.push(Row {
        device: "Sampler (GoXLR)".into(),
        channel: "console".into(),
        direction: "GoXLR -> PC",
        usage: format!("Console (optisch){}", if io.console.monitor { ", zusätzlich direkt abgehört" } else { "" }),
        active: io.console.enabled,
    });
    rows.push(Row {
        device: "Line Out (Buchse)".into(),
        channel: "line_out".into(),
        direction: "GoXLR -> Gerät",
        usage: match io.line_out.mode {
            LineOutMode::Off => "aus".into(),
            LineOutMode::Headphones => format!("Kopie des Kopfhörers{}", if io.line_out.mic_monitor { " (mit Direct Monitoring)" } else { "" }),
        },
        active: io.line_out.mode == LineOutMode::Headphones,
    });
    rows
}

/// Migration helper (schema 1 -> 2): derives `io` from an old free routing.
pub fn io_from_routing(routing: &BTreeMap<String, Vec<String>>, volumes: &BTreeMap<String, i64>) -> IoConfig {
    let mut io = IoConfig::default();
    let has = |i: &str, o: &str| routing.get(i).is_some_and(|v| v.iter().any(|x| x == o));
    let any = |i: &str| routing.get(i).is_some_and(|v| !v.is_empty());
    let vol = |k: &str, dflt: u16| volumes.get(k).map(|v| (*v).clamp(0, 255) as u16).unwrap_or(dflt);
    if any("line_in") {
        io.line_in.enabled = true;
        io.line_in.monitor = has("line_in", "headphones");
        io.line_in.volume = vol("line_in", io.line_in.volume);
    }
    if any("console") {
        io.console.enabled = true;
        io.console.monitor = has("console", "headphones");
        io.console.volume = vol("console", io.console.volume);
    }
    if has("system", "line_out") {
        io.line_out.mode = LineOutMode::Headphones;
        io.line_out.mic_monitor = has("mic", "line_out");
        io.line_out.volume = vol("line_out", 0);
    }
    io
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{InputIo, LineOutIo};

    fn io(line_in: (bool, bool), console: (bool, bool), line_out: LineOutMode, mic_lo: bool) -> IoConfig {
        IoConfig {
            line_in: InputIo { enabled: line_in.0, monitor: line_in.1, volume: 180 },
            console: InputIo { enabled: console.0, monitor: console.1, volume: 170 },
            line_out: LineOutIo { mode: line_out, volume: 90, mic_monitor: mic_lo },
        }
    }

    fn r(list: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
        list.iter().map(|(k, v)| ((*k).to_string(), v.iter().map(|s| (*s).to_string()).collect())).collect()
    }

    #[test]
    fn the_basic_layout_routes_mic_to_chat_mic_and_system_to_the_headphones_only() {
        let got = routing(&IoConfig::default());
        assert_eq!(got, r(&[("mic", &["chat_mic"]), ("system", &["headphones"])]));
        for ch in FADERS {
            assert!(!got.contains_key(ch), "{ch} is routed nowhere");
        }
    }

    #[test]
    fn line_in_goes_to_broadcast_console_to_sampler_and_monitoring_adds_the_headphones() {
        let got = routing(&io((true, false), (true, true), LineOutMode::Off, false));
        assert_eq!(got["line_in"], vec!["broadcast"]);
        assert_eq!(got["console"], vec!["sampler", "headphones"]);
        assert!(feedback_violations(&got).is_empty());
    }

    #[test]
    fn line_out_copies_the_headphones_including_monitored_inputs_and_optionally_the_mic() {
        let i = io((true, true), (false, true), LineOutMode::Headphones, true);
        let got = routing(&i);
        assert_eq!(got["system"], vec!["headphones", "line_out"]);
        assert_eq!(got["line_in"], vec!["broadcast", "headphones", "line_out"]);
        assert!(!got.contains_key("console"), "a disabled input routes nowhere, monitor or not");
        assert_eq!(direct_outputs(&i), vec!["headphones", "line_out"]);
        assert_eq!(direct_outputs(&io((false, false), (false, false), LineOutMode::Off, true)), vec!["headphones"], "mic on line out only while line out copies the headphones");
    }

    #[test]
    fn expand_fills_routing_faders_and_io_volumes() {
        let d = DeviceConfig { io: io((true, false), (false, false), LineOutMode::Headphones, false), ..DeviceConfig::default() };
        let e = expand(&d);
        assert_eq!(e.faders, FADERS.map(String::from));
        assert_eq!(e.volumes["line_in"], 180);
        assert_eq!(e.volumes["console"], 0, "disabled input is silent");
        assert_eq!(e.volumes["line_out"], 90);
        assert!(check(&DeviceConfig::default()).is_empty(), "{:?}", check(&DeviceConfig::default()));
    }

    #[test]
    fn deviations_are_rejected_with_a_clear_message() {
        let mut d = DeviceConfig::default();
        d.faders = ["line_in".into(), "console".into(), "sample".into(), "music".into()];
        d.routing = r(&[("mic", &["chat_mic", "headphones"]), ("system", &["headphones"]), ("music", &["headphones"])]);
        d.volumes.insert("line_out".into(), 200);
        let e = check(&d).join("\n");
        assert!(e.contains("device.faders") && e.contains("game, chat, music, sample"), "{e}");
        assert!(e.contains("weicht von der festen Belegung ab") && e.contains("music -> headphones"), "{e}");
        assert!(e.contains("device.volumes.line_out"), "{e}");
        // the stored routing that equals the layout (with the monitoring part) is fine
        let ok = DeviceConfig { routing: r(&[("mic", &["headphones", "chat_mic"]), ("system", &["headphones"])]), ..DeviceConfig::default() };
        assert!(check(&ok).is_empty(), "{:?}", check(&ok));
    }

    #[test]
    fn nothing_from_the_pc_may_go_back_to_the_pc() {
        let bad = r(&[("system", &["headphones", "broadcast"]), ("game", &["chat_mic"]), ("line_in", &["broadcast"]), ("console", &["chat_mic"])]);
        let v = feedback_violations(&bad);
        assert_eq!(v, vec!["system -> broadcast".to_string(), "game -> chat_mic".to_string()], "hardware inputs may go there");
        let d = DeviceConfig { routing: bad, ..DeviceConfig::default() };
        assert!(check(&d).iter().any(|e| e.contains("Rückkopplung")));
    }

    #[test]
    fn migration_reads_the_old_free_routing() {
        let old = r(&[("mic", &["headphones", "chat_mic"]), ("system", &["headphones", "line_out"]), ("line_in", &["broadcast", "headphones"])]);
        let vols = BTreeMap::from([("line_in".to_string(), 150i64), ("line_out".to_string(), 80)]);
        let io = io_from_routing(&old, &vols);
        assert!(io.line_in.enabled && io.line_in.monitor && io.line_in.volume == 150);
        assert!(!io.console.enabled);
        assert_eq!(io.line_out.mode, LineOutMode::Headphones);
        assert_eq!(io.line_out.volume, 80);
        assert!(!io.line_out.mic_monitor);
        let user = r(&[("mic", &["headphones", "chat_mic"]), ("system", &["headphones"])]);
        assert_eq!(io_from_routing(&user, &BTreeMap::new()), IoConfig::default(), "the current setup needs nothing extra");
    }

    #[test]
    fn the_table_names_every_channel_and_what_it_is_used_for() {
        let d = DeviceConfig { io: io((true, true), (false, false), LineOutMode::Headphones, true), ..DeviceConfig::default() };
        let t = table(&d, true);
        assert_eq!(t.len(), 9);
        assert!(t.iter().any(|r| r.channel == "game" && r.usage.contains("Fader 1") && r.usage.contains("Ersatzsignal")));
        assert!(t.iter().any(|r| r.channel == "line_in" && r.active && r.usage.contains("abgehört")));
        assert!(t.iter().any(|r| r.channel == "console" && !r.active));
        assert!(t.iter().any(|r| r.channel == "line_out" && r.usage.contains("Direct Monitoring")));
    }
}
