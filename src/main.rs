mod adapters;
mod api;
mod api_net;
mod app;
mod audio_helper;
mod belegung;
mod targets;
mod audio_out;
mod autostart;
mod config;
mod configstore;
mod device;
mod engine;
mod faderled;
mod goxlr_adapter;
mod guard;
mod ipc;
mod lan;
mod latency;
mod led;
mod levelsim;
mod logfile;
mod model;
mod monitoring;
mod notify;
mod netsec;
mod power;
mod protocol;
mod setup;
mod tray;
mod tusb;
mod update;
mod util;
mod wavelink;
mod wl_adapter;

use anyhow::{bail, Context, Result};
use device::Goxlr;
use protocol::HwInfo;
use std::{path::PathBuf, thread::sleep, time::Duration};

const VID_GOXLR: u16 = 0x1220;
const PIDS: [u16; 2] = [0x8fe0, 0x8fe4];

const USAGE: &str = "usage:
  goxlr-bridge run                           own the device, write config.toml at start and after
                                             a device reset, serve queries on a local named pipe
  goxlr-bridge monitor                       print buttons/faders on change (read only)
  goxlr-bridge level [seconds]               print the microphone level (read only)
  goxlr-bridge probe                         firmware/serial/state (read only)
  goxlr-bridge status                        status of a running `run` process
  goxlr-bridge list                          enumerate devices (read only)
  goxlr-bridge apply [--dry-run]             write config.toml once (write; only without `run`)
  goxlr-bridge move <channel-id> <0-255>     move the fader assigned to the channel (write)
  goxlr-bridge assign <fader 0-3> <channel>  assign channel to fader (write)
  goxlr-bridge wavelink [dump|raw|events <s>] read Wave Link 3 state / notifications (read only)
monitor, level and probe ask a running `run` process; without one they open the device
directly (no soft reset unless the device does not answer).
options: --config <path> (default: config.toml next to the exe or in a parent folder)";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("monitor");
    if cmd == "help" || cmd == "--help" {
        println!("{USAGE}");
        return Ok(());
    }
    if cmd == "wavelink" {
        return wavelink::cli(&args[1..]);
    }
    let dry = args.iter().any(|a| a == "--dry-run");
    let explicit_cfg = args.iter().position(|a| a == "--config").and_then(|i| args.get(i + 1)).map(PathBuf::from);
    if cmd == "run" {
        return app::run(explicit_cfg);
    }
    if cmd == "audio-helper" {
        return audio_helper::serve();
    }
    if cmd == "serve-only" {
        return app::serve_only(explicit_cfg);
    }
    let secs: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(10);

    // Read-only commands: a running `run` process owns the device, ask it.
    let served = match cmd {
        "monitor" => ipc::query("watch")?,
        "level" => ipc::query(&format!("level {secs}"))?,
        "probe" => ipc::query("info")?,
        "status" => ipc::query("status")?,
        _ => false,
    };
    if served {
        return Ok(());
    }
    if cmd == "status" {
        println!("no run process is active");
        return Ok(());
    }
    if matches!(cmd, "apply" | "move" | "assign") && ipc::query("status")? {
        bail!("a `run` process owns the device; stop it first (or edit config.toml and restart it)");
    }

    if cmd == "levelsim-test" {
        let max = args.iter().position(|a| a == "--max").and_then(|i| args.get(i + 1)).and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.2);
        let style = args.get(1).map(String::as_str).filter(|s| !s.starts_with("--")).unwrap_or("meter");
        return levelsim_test_cli(style, max, explicit_cfg);
    }
    if cmd == "levelsim-check" {
        println!("{}", levelsim::check_report().map_err(anyhow::Error::msg)?);
        return Ok(());
    }
    if cmd == "levelsim-rate" {
        let channel = args.get(1).map(String::as_str).unwrap_or("Browser");
        let device = args.get(2).cloned().unwrap_or_else(|| "Browser (Elgato Virtual Audio)".into());
        println!("{}", levelsim::meter_rate_test(channel, &device, 8).map_err(anyhow::Error::msg)?);
        return Ok(());
    }
    if cmd == "led-probe" {
        return led_probe_cli(args.get(1).and_then(|s| s.parse::<usize>().ok()).unwrap_or(1), explicit_cfg);
    }
    // `--no-lock` is for development only (tests that must run next to a running `run` process)
    let _lock = if args.iter().any(|a| a == "--no-lock") { None } else { Some(guard::acquire()?) };
    guard::check_no_conflicts()?;
    let api = tusb::Api::load()?;

    match cmd {
        "run" => unreachable!("handled above"),
        "list" => {
            for d in api.devices()? {
                println!("#{} {:04x}:{:04x} {}", d.index, d.vendor_id, d.product_id, d.instance_id);
            }
            Ok(())
        }
        "apply" if dry => {
            let cfg = load_device(explicit_cfg)?;
            let index = find_goxlr(&api)?;
            let mut x = Goxlr::new(api.open_index(index)?, true).dry_run();
            setup::apply(&mut x, &cfg)
        }
        _ => direct(&api, cmd, &args, explicit_cfg, secs),
    }
}

/// Commands that open the device themselves (no `run` process is active).
fn direct(api: &tusb::Api, cmd: &str, args: &[String], explicit_cfg: Option<PathBuf>, secs: u64) -> Result<()> {
    let index = find_goxlr(api)?;
    let writes = matches!(cmd, "move" | "assign" | "apply" | "bench" | "effects-test" | "poke-reset");
    let mut x = Goxlr::new(api.open_index(index)?, writes);
    match cmd {
        "probe" => probe(&mut x),
        "bench" => bench(&mut x),
        "poke-open" => {
            // development: opened and closed only; shows whether merely opening disturbs a running bridge
            println!("device opened and closed");
            Ok(())
        }
        "poke-reset" => {
            // development: sends ResetCommandIndex like a foreign program would
            let req = protocol::build_request(protocol::Command::ResetCommandIndex, 0, &[]);
            x.raw_handle().send_request(2, 0, 0, &req)?;
            std::thread::sleep(Duration::from_millis(10));
            let answer = x.raw_handle().read_response(3, 0, 0, protocol::READ_LEN).map(|(d, _)| d.len());
            println!("ResetCommandIndex sent, answer: {answer:?}");
            Ok(())
        }
        "effects-test" => effects_test(&mut x),
        "monitor" => {
            ensure_alive(&mut x)?;
            let mut last = None;
            loop {
                let s = x.button_states()?;
                if last != Some(s) {
                    println!("{}", s.describe());
                    last = Some(s);
                }
                sleep(Duration::from_millis(50));
            }
        }
        "level" => {
            ensure_alive(&mut x)?;
            x.mic_level()?; // the first value is stale (e.g. 4095), discard it
            let end = std::time::Instant::now() + Duration::from_secs(secs);
            while std::time::Instant::now() < end {
                println!("mic level: {}", x.mic_level()?);
                sleep(Duration::from_millis(200));
            }
            Ok(())
        }
        "apply" => {
            let cfg = load_device(explicit_cfg)?;
            ensure_alive(&mut x)?;
            setup::apply(&mut x, &cfg)?;
            println!("configuration written");
            Ok(())
        }
        "move" => {
            let ch: u8 = args.get(1).context(USAGE)?.parse()?;
            let vol: u8 = args.get(2).context(USAGE)?.parse()?;
            ensure_alive(&mut x)?;
            x.set_channel_volume(ch, vol)?;
            println!("channel {ch} -> {vol}");
            Ok(())
        }
        "assign" => {
            let fader: u8 = args.get(1).context(USAGE)?.parse()?;
            let ch: u8 = args.get(2).context(USAGE)?.parse()?;
            if fader > 3 {
                bail!("fader must be 0..=3");
            }
            ensure_alive(&mut x)?;
            x.assign_fader(fader, ch)?;
            println!("fader {fader} <- channel {ch}");
            Ok(())
        }
        _ => bail!("{USAGE}"),
    }
}

/// Device section of config.json (created/imported on first use).
fn load_device(explicit: Option<PathBuf>) -> Result<config::Config> {
    let dir = config::data_dir(explicit)?;
    let (_, cfg) = configstore::ConfigStore::open(&dir)?;
    println!("config: {}", dir.join("config.json").display());
    config::resolve(&monitoring::device_for(&belegung::expand(&cfg.device), cfg.monitoring.mode, 0))
}

fn find_goxlr(api: &tusb::Api) -> Result<u32> {
    let devices = api.devices()?;
    let dev = devices
        .iter()
        .find(|d| d.vendor_id == VID_GOXLR && PIDS.contains(&d.product_id))
        .context("no GoXLR found")?;
    println!("GoXLR {:04x}:{:04x} {}", dev.vendor_id, dev.product_id, dev.instance_id);
    Ok(dev.index)
}

/// Direct access: a plain request first, the activation sequence (with soft reset) only
/// if the device does not answer.
fn ensure_alive(x: &mut Goxlr) -> Result<()> {
    if x.button_states().is_ok() {
        return Ok(());
    }
    eprintln!("no response, running init sequence");
    full_init(x)
}

/// Activation sequence incl. soft reset, then verify that the device answers.
fn full_init(x: &mut Goxlr) -> Result<()> {
    x.full_init()
}

/// One authenticated HTTP call to the running bridge: (status code, body).
fn http_call(method: &str, path: &str, body: &str, explicit_cfg: &Option<PathBuf>) -> Result<(u16, String)> {
    use std::io::{Read, Write};
    let dir = config::data_dir(explicit_cfg.clone())?;
    let cfg = configstore::ConfigStore::new(&dir).load()?;
    let port = cfg.api.port;
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        cfg.api.token,
        body.len()
    );
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).context("is `goxlr-bridge run` running?")?;
    s.write_all(req.as_bytes())?;
    let mut resp = String::new();
    s.read_to_string(&mut resp)?;
    let code = resp.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    let body = resp.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
    Ok((code, body))
}

/// `levelsim-test [meter|gradient_meter]`: runs the feasibility test in the RUNNING bridge and
/// prints its progress. Takes about 45 seconds; the GoXLR faders move.
fn levelsim_test_cli(style: &str, max_amplitude: f32, explicit_cfg: Option<PathBuf>) -> Result<()> {
    println!("Pegelsimulation, Machbarkeitstest (Stil {style}, höchste Amplitude {max_amplitude}).");
    println!("Bitte JETZT die Kopfhörer abnehmen. Die Kanäle sind nirgendwohin geroutet, das Signal ist ein leiser 60-Hz-Ton, aber sicher ist sicher.");
    println!("Beobachte die LED-Leiste neben jedem Fader. Start in 8 Sekunden (Strg+C bricht ab).");
    if std::env::var("GXB_NO_COUNTDOWN").is_err() {
        std::thread::sleep(Duration::from_secs(8));
    }
    let (code, body) = http_call("POST", "/api/levelsim/test", &format!("{{\"style\":\"{style}\",\"max_amplitude\":{max_amplitude}}}"), &explicit_cfg)?;
    if code != 200 {
        bail!("Start abgelehnt ({code}): {body}");
    }
    let mut seen = 0;
    loop {
        std::thread::sleep(Duration::from_millis(700));
        let (_, body) = http_call("GET", "/api/levelsim", "", &explicit_cfg)?;
        let v: serde_json::Value = serde_json::from_str(&body)?;
        let log = v["log"].as_array().cloned().unwrap_or_default();
        for line in log.iter().skip(seen) {
            println!("{}", line.as_str().unwrap_or(""));
        }
        seen = log.len();
        if v["running"] == false {
            println!("{}", v["result"].as_str().unwrap_or("kein Ergebnis"));
            for p in v["problems"].as_array().into_iter().flatten() {
                println!("  Problem: {}", p.as_str().unwrap_or(""));
            }
            return Ok(());
        }
    }
}

/// `led-probe <fader 1-4>`: asks the RUNNING bridge to write a colour pattern into all 14 colour slots of
/// one fader (three display styles, 7 s each) so you can see what the device does with them.
fn led_probe_cli(fader_1based: usize, explicit_cfg: Option<PathBuf>) -> Result<()> {
    use std::io::{Read, Write};
    if !(1..=4).contains(&fader_1based) {
        bail!("fader must be 1..4");
    }
    let dir = config::data_dir(explicit_cfg)?;
    let cfg = configstore::ConfigStore::new(&dir).load()?;
    let port = cfg.api.port;
    let body = format!("{{\"fader\":{}}}", fader_1based - 1);
    let req = format!(
        "POST /api/led/probe HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        cfg.api.token,
        body.len()
    );
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).context("is `goxlr-bridge run` running?")?;
    s.write_all(req.as_bytes())?;
    let mut resp = String::new();
    s.read_to_string(&mut resp)?;
    println!("{}", resp.lines().next().unwrap_or("no answer"));
    println!("Watch fader {fader_1based}: 3 patterns of 7 s each (gradient, two colours, meter), then the normal display returns.");
    Ok(())
}

/// Development: neutral effects, then checks that the encoders still report positions.
fn effects_test(x: &mut Goxlr) -> Result<()> {
    ensure_alive(x)?;
    setup::neutralise_effects(x)?;
    println!("neutral effects written");
    println!("encoders after neutralising: {:?}", x.button_states()?.encoders);
    x.set_encoder_value(1, 5)?;
    std::thread::sleep(Duration::from_millis(100));
    println!("Gender set to 5, reads back: {:?}", x.button_states()?.encoders);
    x.set_encoder_value(1, 0)?;
    std::thread::sleep(Duration::from_millis(100));
    println!("Gender set to 0, reads back: {:?}", x.button_states()?.encoders);
    Ok(())
}

/// Development: latency of small and big requests (writes colours and scribbles, like `run` does).
fn bench(x: &mut Goxlr) -> Result<()> {
    use std::time::Instant;
    ensure_alive(x)?;
    let t = Instant::now();
    for _ in 0..50 {
        x.button_states()?;
    }
    println!("GetButtonStates: {:.1} ms im Mittel (50x)", t.elapsed().as_secs_f64() * 1000.0 / 50.0);
    let slots: Vec<engine::SlotView> = (0..4).map(|i| engine::SlotView { index: i, name: format!("S{i}"), color: Some("#2EBD59".into()), muted: false, value_text: None, group_name: "G".into(), led: faderled::FaderLedView { style: model::FaderStyle::Gradient, colour_one: "#2EBD59".into(), colour_two: "#2EBD59".into() } }).collect();
    let map = led::build(&slots, &[], 100)?;
    let t = Instant::now();
    x.request(protocol::Command::SetColourMap, &map)?;
    println!("SetColourMap (520 B): {} ms", t.elapsed().as_millis());
    let t = Instant::now();
    x.request(protocol::Command::SetButtonStates, &[2u8; 24])?;
    println!("SetButtonStates (24 B): {} ms", t.elapsed().as_millis());
    for i in 0..4u8 {
        let img = led::render_scribble("Gruppe", &format!("Slot {i}"), "", false);
        let t = Instant::now();
        x.request(protocol::Command::SetScribble(i), &img)?;
        println!("SetScribble {i} (1024 B): {} ms", t.elapsed().as_millis());
    }
    println!("resyncs={} device_resets={}", x.resyncs, x.device_resets);
    for d in x.take_diag() {
        println!("diag: {d}");
    }
    Ok(())
}

fn probe(x: &mut Goxlr) -> Result<()> {
    match x.raw_handle().read_response(3, 0, 0, protocol::READ_LEN) {
        Ok((d, out)) => println!("IN req3 (idle): {} bytes, out[0..16]={:02x?}", d.len(), &out[..16]),
        Err(e) => println!("IN req3 (idle): {e:#}"),
    }
    ensure_alive(x)?;
    println!("firmware {}", protocol::describe_firmware(&x.hardware_info(HwInfo::FirmwareVersion)?));
    println!("serial {}", protocol::describe_serial(&x.hardware_info(HwInfo::SerialNumber)?));
    println!("{}", x.button_states()?.describe());
    Ok(())
}
