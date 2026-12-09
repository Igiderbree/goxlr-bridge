//! Local REST + WebSocket API and the embedded web UI (see API.md).

use crate::util::{LockExt, RwLockExt};

use crate::adapters::Msg;
use crate::api_net;
use axum::Extension;
use crate::app::Shared;
use crate::configstore;
use crate::engine::LogLevel;
use crate::model::{Action, Config, Source, SCHEMA_VERSION};
use anyhow::Result;
use axum::{
    body::Body,
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, Query, Request, State,
    },
    http::{header, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use rust_embed::RustEmbed;
use serde_json::{json, Value};
use std::{collections::HashMap, net::SocketAddr, sync::atomic::Ordering, sync::mpsc, sync::Arc, time::Duration};

#[derive(RustEmbed)]
#[folder = "web/dist"]
struct Assets;

type Api<T> = Result<T, (StatusCode, Json<Value>)>;

/// Who sends a request: the local listener (no login), a logged-in network session, or an
/// anonymous network visitor (only the UI files and the login are reachable).
#[derive(Clone, Debug)]
pub enum Principal {
    Local,
    Lan { role: crate::netsec::Role, session: String, csrf: String },
    Anonymous,
}

pub(crate) fn err(code: StatusCode, msg: impl Into<String>) -> (StatusCode, Json<Value>) {
    (code, Json(json!({ "error": msg.into() })))
}

pub(crate) fn invalid(errors: Vec<String>) -> (StatusCode, Json<Value>) {
    (StatusCode::UNPROCESSABLE_ENTITY, Json(json!({ "errors": errors })))
}

// ------------------------------------------------------------------ security

fn host_allowed(host: &str, port: u16) -> bool {
    host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}")
}

fn origin_allowed(origin: &str, port: u16) -> bool {
    origin == format!("http://127.0.0.1:{port}") || origin == format!("http://localhost:{port}")
}

fn ct_eq(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn query_token(q: &str) -> Option<String> {
    q.split('&').find_map(|kv| kv.strip_prefix("token=")).map(str::to_owned)
}

/// Pure decision for API.md "Verbindung und Sicherheit"; unit-tested.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    Forbidden,
    Unauthorized,
}

pub fn check_request(path: &str, host: Option<&str>, origin: Option<&str>, sec_fetch_site: Option<&str>, token: Option<&str>, expected_token: &str, port: u16) -> Verdict {
    if !host.is_some_and(|h| host_allowed(h, port)) {
        return Verdict::Forbidden;
    }
    if !path.starts_with("/api/") {
        return Verdict::Allow; // static UI files
    }
    if let Some(o) = origin {
        if !origin_allowed(o, port) {
            return Verdict::Forbidden; // foreign web pages never get in, not even with a token
        }
    }
    let token_ok = token.is_some_and(|t| !expected_token.is_empty() && ct_eq(t, expected_token));
    let origin_ok = origin.is_some();
    let fetch_ok = matches!(sec_fetch_site, Some("same-origin") | Some("none"));
    if token_ok || origin_ok || fetch_ok {
        Verdict::Allow
    } else {
        Verdict::Unauthorized
    }
}

async fn guard(State(st): State<Arc<Shared>>, mut req: Request, next: Next) -> Response {
    let port = st.config.read_ok().api.port;
    let expected = st.config.read_ok().api.token.clone();
    let h = req.headers();
    let get = |n: &str| h.get(n).and_then(|v| v.to_str().ok()).map(str::to_owned);
    let bearer = get("authorization").and_then(|a| a.strip_prefix("Bearer ").map(str::to_owned));
    let token = bearer.or_else(|| req.uri().query().and_then(query_token));
    match check_request(req.uri().path(), get("host").as_deref(), get("origin").as_deref(), get("sec-fetch-site").as_deref(), token.as_deref(), &expected, port) {
        Verdict::Allow => {
            req.extensions_mut().insert(Principal::Local);
            next.run(req).await
        }
        Verdict::Forbidden => err(StatusCode::FORBIDDEN, "Host oder Origin nicht erlaubt").into_response(),
        Verdict::Unauthorized => err(StatusCode::UNAUTHORIZED, "Token erforderlich").into_response(),
    }
}

// ------------------------------------------------------------------ handlers

fn snapshot_data(st: &Shared) -> Value {
    serde_json::from_str::<Value>(&st.snapshot.read_ok()).map(|v| v["data"].clone()).unwrap_or(Value::Null)
}

async fn version() -> Json<Value> {
    Json(json!({ "name": "goxlr-bridge", "version": env!("CARGO_PKG_VERSION"), "api_version": 1, "schema_version": SCHEMA_VERSION }))
}

async fn state(State(st): State<Arc<Shared>>) -> Json<Value> {
    Json(snapshot_data(&st))
}

async fn matrix(State(st): State<Arc<Shared>>) -> Json<Value> {
    Json(snapshot_data(&st)["matrix"].clone())
}

/// The fixed channel layout of the saved configuration (Gerät page, table "Belegung").
async fn belegung(State(st): State<Arc<Shared>>) -> Json<Value> {
    let cfg = st.config.read_ok();
    Json(json!({
        "rows": crate::belegung::table(&cfg.device, cfg.display.level_sim),
        "routing": crate::monitoring::device_for(&crate::belegung::expand(&cfg.device), cfg.monitoring.mode, 0).routing,
    }))
}

async fn groups(State(st): State<Arc<Shared>>) -> Json<Value> {
    let cfg = st.config.read_ok();
    Json(Value::Array(cfg.groups.iter().map(|g| json!({ "id": g.id, "name": g.name, "kind": g.kind, "color": g.color, "alt": g.alt })).collect()))
}

async fn get_config(State(st): State<Arc<Shared>>) -> Json<Config> {
    Json(configstore::masked(&st.config.read_ok()))
}

async fn export_config(State(st): State<Arc<Shared>>) -> Response {
    let text = serde_json::to_string_pretty(&configstore::masked(&st.config.read_ok())).unwrap_or_default();
    ([(header::CONTENT_TYPE, "application/json"), (header::CONTENT_DISPOSITION, "attachment; filename=\"goxlr-bridge-config.json\"")], text).into_response()
}

async fn put_config(State(st): State<Arc<Shared>>, Extension(principal): Extension<Principal>, Json(mut cfg): Json<Config>) -> Api<Json<Value>> {
    let current = st.config.read_ok().clone();
    // network access settings and password hashes change only through /api/network* (local), never through a config upload
    cfg.network = current.network.clone();
    // the update switch changes only through /api/update (the web UI's config type does not carry it)
    cfg.updates = current.updates.clone();
    if !matches!(principal, Principal::Local) {
        cfg.api = current.api.clone(); // a network admin cannot touch the local port or the Stream Deck token
    }
    if cfg.api.token == configstore::MASK || cfg.api.token.is_empty() {
        cfg.api.token = current.api.token.clone();
    }
    let errors = cfg.validate();
    if !errors.is_empty() {
        return Err(invalid(errors));
    }
    // internal flag is not editable from outside
    cfg.autofill_done = current.autofill_done || cfg.autofill_done;
    st.store.save(&cfg).map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")))?;
    let restart = cfg.api.port != current.api.port || cfg.wavelink.port != current.wavelink.port;
    let _ = st.tx.send(Msg::SetConfig(Box::new(cfg)));
    Ok(Json(json!({ "ok": true, "restart_required": restart })))
}

fn registry() -> Value {
    let slot = json!({ "name": "slot", "kind": "slot", "min": 0, "max": 3 });
    json!([
        { "type": "noop", "label": "Keine Aktion", "params": [] },
        { "type": "group.select", "label": "Fadergruppe wählen", "params": [{ "name": "id", "kind": "group" }] },
        { "type": "group.next", "label": "Nächste Gruppe", "params": [] },
        { "type": "group.prev", "label": "Vorherige Gruppe", "params": [] },
        { "type": "view.toggle", "label": "Ansicht Zeile/Spalte umschalten", "params": [] },
        { "type": "slot.mute.toggle", "label": "Slot stumm umschalten", "params": [slot.clone()] },
        { "type": "slot.mute.set", "label": "Slot stumm setzen", "params": [slot.clone(), { "name": "muted", "kind": "bool" }] },
        { "type": "slot.level.set", "label": "Slot-Pegel setzen", "params": [slot.clone(), { "name": "value", "kind": "number", "min": 0, "max": 1 }] },
        { "type": "slot.level.step", "label": "Slot-Pegel ändern", "params": [slot, { "name": "delta", "kind": "number", "min": -1, "max": 1 }] },
        { "type": "monitoring.mode", "label": "Monitoring-Modus", "params": [{ "name": "mode", "kind": "choice", "options": ["direct", "wavelink", "toggle"] }] },
        { "type": "device.reapply", "label": "GoXLR-Konfiguration neu schreiben", "params": [] },
        { "type": "config.reload", "label": "Konfiguration neu einlesen", "params": [] },
        { "type": "target", "label": "Ziel steuern (Zelle, Zeile, Spalte)", "params": [
            { "name": "target", "kind": "target" },
            { "name": "op", "kind": "target_op" },
            { "name": "long_press_all", "kind": "bool" },
            { "name": "direct_monitor", "kind": "bool_opt" }
        ] }
    ])
}

/// States of targets (`target` action) for keys and the web UI, from the published snapshot.
pub(crate) fn target_states(st: &Shared, sels: &[Value]) -> Vec<Value> {
    let data = snapshot_data(st);
    let matrix: crate::engine::Matrix = serde_json::from_value(data["matrix"].clone()).unwrap_or_default();
    let mon = &data["monitoring"];
    let mon_cell = (mon["mode"] == "direct")
        .then(|| crate::monitoring::resolve(&matrix, mon["mic_channel"].as_str().unwrap_or(""), mon["monitor_mix"].as_str().unwrap_or("")))
        .flatten()
        .map(|(channel, mix)| crate::model::Target::Cell { channel, mix });
    let user_mute = mon["user_mute"] == true;
    let muted_all: Vec<String> = serde_json::from_value(data["muted_all"].clone()).unwrap_or_default();
    sels.iter()
        .map(|v| match serde_json::from_value::<crate::model::TargetSel>(v.clone()) {
            Err(e) => json!({ "error": format!("ungültiges Ziel: {e}") }),
            Ok(sel) => match crate::targets::status(&sel, &matrix, mon_cell.as_ref(), user_mute, &muted_all) {
                Ok(s) => json!({ "state": s.state, "all": s.all, "level": s.level }),
                Err(e) => json!({ "error": e }),
            },
        })
        .collect()
}

async fn target_state(State(st): State<Arc<Shared>>, Json(body): Json<Value>) -> Api<Json<Value>> {
    let list = body["targets"].as_array().cloned().ok_or_else(|| invalid(vec!["targets: Liste von Zielen erwartet".into()]))?;
    if list.len() > 64 {
        return Err(invalid(vec!["höchstens 64 Ziele".into()]));
    }
    Ok(Json(json!({ "states": target_states(&st, &list) })))
}

/// Development and test: feeds a Windows power event into the same path as the tray window
/// (local only). Nothing is put to sleep, it only does what the bridge does on such an event.
async fn power_simulate(State(st): State<Arc<Shared>>, Json(body): Json<Value>) -> Api<Json<Value>> {
    let ev = body["event"].as_str().and_then(crate::power::PowerEvent::parse).ok_or_else(|| {
        invalid(vec!["event: suspend, resume, end_session, lock, unlock, display_off oder display_on".into()])
    })?;
    st.add_log(LogLevel::Info, format!("Energie-Ereignis simuliert: {}", ev.label()));
    let st2 = st.clone();
    tokio::task::spawn_blocking(move || crate::power::handle(&st2, ev)).await.map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "ok": true, "dark": st.power.is_dark() })))
}

/// "Am Gerät testen" of the colours: `{"lighting":…,"state":"auto|on|off|blink","seconds":10}`.
async fn lighting_test(State(st): State<Arc<Shared>>, Json(body): Json<Value>) -> Api<Json<Value>> {
    let lighting: crate::model::Lighting = serde_json::from_value(body["lighting"].clone()).map_err(|e| invalid(vec![format!("ungültiges lighting: {e}")]))?;
    let mut errors = Vec::new();
    lighting.validate(&mut errors);
    if !errors.is_empty() {
        return Err(invalid(errors));
    }
    let state: crate::engine::LightState = match body.get("state") {
        Some(v) => serde_json::from_value(v.clone()).map_err(|_| invalid(vec!["state: auto, on, off oder blink".into()]))?,
        None => Default::default(),
    };
    let seconds = body["seconds"].as_u64().unwrap_or(10).clamp(1, 30);
    let _ = st.tx.send(Msg::LightTest { lighting: Box::new(lighting), state, seconds });
    Ok(Json(json!({ "ok": true, "seconds": seconds })))
}

async fn lighting_test_stop(State(st): State<Arc<Shared>>) -> Json<Value> {
    let _ = st.tx.send(Msg::LightTestStop);
    Json(json!({ "ok": true }))
}

async fn latency_get() -> Json<Value> {
    Json(crate::latency::report())
}

/// `{"action":"start"}` measures everything from now on (a hand on the faders), `stop` ends it.
async fn latency_post(Json(body): Json<Value>) -> Api<Json<Value>> {
    match body["action"].as_str() {
        Some("start") => crate::latency::start(),
        Some("stop") => crate::latency::stop(),
        _ => return Err(invalid(vec!["action: start oder stop".into()])),
    }
    Ok(Json(crate::latency::report()))
}

/// Measurement without a hand: the motor moves one fader in small steps, its readings go the
/// normal way to Wave Link; afterwards level and fader are back where they were.
async fn latency_run(State(st): State<Arc<Shared>>, Json(body): Json<Value>) -> Api<Json<Value>> {
    const STEP_MS: u64 = 200;
    let slot = body["slot"].as_u64().unwrap_or(99) as usize;
    let seconds = body["seconds"].as_u64().unwrap_or(6).clamp(1, 15);
    let delta = body["delta"].as_u64().unwrap_or(12).clamp(4, 30) as i32;
    let (reply, rx) = mpsc::channel();
    let _ = st.tx.send(Msg::LatencyBegin { slot, reply });
    let begin = tokio::task::spawn_blocking(move || rx.recv_timeout(Duration::from_secs(2))).await.map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let start = begin.map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?.map_err(|e| err(StatusCode::CONFLICT, e))? as i32;
    let far = if start + delta <= 255 { start + delta } else { start - delta };
    crate::latency::start();
    for i in 0..(seconds * 1000 / STEP_MS) {
        let value = if i % 2 == 0 { far } else { start } as u8;
        let _ = st.tx.send(Msg::LatencyMotor { slot, value });
        tokio::time::sleep(Duration::from_millis(STEP_MS)).await;
    }
    crate::latency::stop();
    let _ = st.tx.send(Msg::LatencyEnd);
    Ok(Json(crate::latency::report()))
}

async fn actions() -> Json<Value> {
    Json(registry())
}

fn source_of(v: &Value) -> Source {
    match v.as_str() {
        Some("web") => Source::Web,
        Some("streamdeck") => Source::Streamdeck,
        _ => Source::Api,
    }
}

/// Parse and check an action body; the optional `source` field is not part of the action.
fn parse_action(st: &Shared, mut body: Value) -> Result<(Action, Source), Vec<String>> {
    let source = source_of(&body["source"]);
    if let Some(o) = body.as_object_mut() {
        o.remove("source");
    }
    let action: Action = serde_json::from_value(body).map_err(|e| vec![format!("ungültige Action: {e}")])?;
    let errors = action.check(&st.config.read_ok());
    if errors.is_empty() {
        Ok((action, source))
    } else {
        Err(errors)
    }
}

async fn post_action(State(st): State<Arc<Shared>>, Json(body): Json<Value>) -> Api<Json<Value>> {
    let (action, source) = parse_action(&st, body).map_err(invalid)?;
    let (rtx, rrx) = mpsc::channel();
    let _ = st.tx.send(Msg::Action { action, source, reply: Some(rtx) });
    match tokio::task::spawn_blocking(move || rrx.recv_timeout(Duration::from_secs(2))).await {
        Ok(Ok(Ok(()))) => Ok(Json(json!({ "ok": true }))),
        Ok(Ok(Err(e))) => Err(invalid(vec![e])),
        _ => Err(err(StatusCode::GATEWAY_TIMEOUT, "keine Antwort vom Kern")),
    }
}

async fn backups(State(st): State<Arc<Shared>>) -> Api<Json<Value>> {
    let list = st.store.list_backups().map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")))?;
    Ok(Json(serde_json::to_value(list).unwrap_or_default()))
}

async fn restore_backup(State(st): State<Arc<Shared>>, Path(name): Path<String>) -> Api<Json<Value>> {
    let cfg = st.store.restore(&name).map_err(|e| err(StatusCode::BAD_REQUEST, format!("{e:#}")))?;
    let _ = st.tx.send(Msg::SetConfig(Box::new(cfg)));
    Ok(Json(json!({ "ok": true })))
}

async fn led_test(State(st): State<Arc<Shared>>, Json(body): Json<Value>) -> Api<Json<Value>> {
    let slot = body["slot"].as_u64().filter(|s| *s < 4).ok_or_else(|| invalid(vec!["slot muss 0..3 sein".into()]))? as usize;
    let led: crate::model::FaderLed = serde_json::from_value(body["led"].clone()).map_err(|e| invalid(vec![format!("ungültiges led: {e}")]))?;
    let errors = led.check();
    if !errors.is_empty() {
        return Err(invalid(errors));
    }
    let sweep = body["sweep"].as_bool().unwrap_or(false);
    let _ = st.tx.send(Msg::LedTest { slot, led, sweep });
    Ok(Json(json!({ "ok": true })))
}

async fn led_probe(State(st): State<Arc<Shared>>, Json(body): Json<Value>) -> Api<Json<Value>> {
    let fader = body["fader"].as_u64().filter(|s| *s < 4).ok_or_else(|| invalid(vec!["fader muss 0..3 sein".into()]))? as usize;
    let _ = st.tx.send(Msg::LedProbe { fader });
    Ok(Json(json!({ "ok": true })))
}

async fn levelsim_status(State(st): State<Arc<Shared>>) -> Json<Value> {
    Json(serde_json::to_value(st.levelsim.lock_ok().clone()).unwrap_or_default())
}

async fn levelsim_test(State(st): State<Arc<Shared>>, Json(body): Json<Value>) -> Api<Json<Value>> {
    let style = match body["style"].as_str().unwrap_or("meter") {
        "meter" => crate::model::FaderStyle::Meter,
        "gradient_meter" => crate::model::FaderStyle::GradientMeter,
        other => return Err(invalid(vec![format!("style `{other}`: erlaubt sind meter und gradient_meter")])),
    };
    let max_amp = body["max_amplitude"].as_f64().unwrap_or(0.2) as f32;
    crate::levelsim::start_test(st.clone(), style, max_amp).map_err(|e| err(StatusCode::CONFLICT, e))?;
    Ok(Json(json!({ "ok": true })))
}

async fn led_test_stop(State(st): State<Arc<Shared>>) -> Json<Value> {
    let _ = st.tx.send(Msg::LedTestStop);
    Json(json!({ "ok": true }))
}

async fn device_apply(State(st): State<Arc<Shared>>) -> Json<Value> {
    let _ = st.tx.send(Msg::Action { action: Action::DeviceReapply, source: Source::Web, reply: None });
    Json(json!({ "ok": true }))
}

async fn logs(State(st): State<Arc<Shared>>, Query(q): Query<HashMap<String, String>>) -> Json<Value> {
    let limit: usize = q.get("limit").and_then(|l| l.parse().ok()).unwrap_or(200).min(500);
    let logs = st.logs.lock_ok();
    let skip = logs.len().saturating_sub(limit);
    Json(serde_json::to_value(logs.iter().skip(skip).collect::<Vec<_>>()).unwrap_or_default())
}

fn plugin_path(st: &Shared) -> Option<std::path::PathBuf> {
    let name = "com.goxlr-bridge.streamdeck.streamDeckPlugin";
    let mut candidates = vec![st.dir.join("streamdeck").join("dist").join(name), st.dir.join(name)];
    if let Some(exe_dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())) {
        candidates.push(exe_dir.join(name));
    }
    candidates.into_iter().find(|p| p.is_file())
}

async fn streamdeck(State(st): State<Arc<Shared>>) -> Json<Value> {
    let token = st.config.read_ok().api.token.clone();
    Json(json!({
        "token": token,
        "clients": st.streamdeck_clients.load(Ordering::Relaxed),
        "plugin_available": plugin_path(&st).is_some(),
        "plugin_url": "/api/streamdeck/plugin"
    }))
}

async fn streamdeck_plugin(State(st): State<Arc<Shared>>) -> Response {
    match plugin_path(&st).and_then(|p| std::fs::read(p).ok()) {
        Some(bytes) => ([(header::CONTENT_TYPE, "application/octet-stream"), (header::CONTENT_DISPOSITION, "attachment; filename=\"com.goxlr-bridge.streamdeck.streamDeckPlugin\"")], bytes).into_response(),
        None => err(StatusCode::NOT_FOUND, "Plugin-Datei nicht gefunden (streamdeck\\dist)").into_response(),
    }
}

async fn system(State(st): State<Arc<Shared>>) -> Json<Value> {
    Json(json!({ "version": env!("CARGO_PKG_VERSION"), "config_path": st.store.path.display().to_string(), "autostart": { "enabled": crate::autostart::enabled() } }))
}

async fn set_autostart(State(_st): State<Arc<Shared>>, Json(body): Json<Value>) -> Api<Json<Value>> {
    let enabled = body["enabled"].as_bool().ok_or_else(|| invalid(vec!["enabled (bool) fehlt".into()]))?;
    crate::autostart::set(enabled).map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")))?;
    Ok(Json(json!({ "ok": true, "autostart": { "enabled": crate::autostart::enabled() } })))
}

fn update_json(st: &Shared) -> Value {
    let mut v = serde_json::to_value(&*st.update.lock_ok()).unwrap_or_default();
    v["check"] = json!(st.config.read_ok().updates.check);
    v
}

async fn get_update(State(st): State<Arc<Shared>>) -> Json<Value> {
    Json(update_json(&st))
}

/// `{ "check": bool }` switches the daily check; `{ "now": true }` checks right away (in the background).
async fn post_update(State(st): State<Arc<Shared>>, Json(body): Json<Value>) -> Api<Json<Value>> {
    let mut wake = body["now"].as_bool() == Some(true);
    if let Some(check) = body["check"].as_bool() {
        let mut cfg = st.config.read_ok().clone();
        if cfg.updates.check != check {
            cfg.updates.check = check;
            wake |= check;
            st.store.save(&cfg).map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")))?;
            *st.config.write_ok() = cfg.clone();
            let _ = st.tx.send(Msg::SetConfig(Box::new(cfg)));
        }
    }
    if wake {
        if let Some(tx) = st.update_wake.lock_ok().as_ref() {
            let _ = tx.send(());
        }
    }
    Ok(Json(update_json(&st)))
}

// ------------------------------------------------------------------ websocket

async fn ws_upgrade(State(st): State<Arc<Shared>>, Extension(p): Extension<Principal>, ws: WebSocketUpgrade) -> Response {
    // a "view only" session receives the live state but may not send actions; only the local side counts as Stream Deck
    let can_act = !matches!(p, Principal::Lan { role: crate::netsec::Role::Viewer, .. });
    let local = matches!(p, Principal::Local);
    ws.on_upgrade(move |sock| client_loop(sock, st, can_act, local))
}

fn set_clients(st: &Shared, delta: isize) {
    let n = if delta > 0 { st.streamdeck_clients.fetch_add(1, Ordering::Relaxed) + 1 } else { st.streamdeck_clients.fetch_sub(1, Ordering::Relaxed) - 1 };
    let _ = st.tx.send(Msg::StreamdeckClients(n));
}

async fn client_loop(mut sock: WebSocket, st: Arc<Shared>, can_act: bool, local: bool) {
    let mut rx = st.events.subscribe();
    let first = st.snapshot.read_ok().clone();
    if !first.is_empty() && sock.send(Message::Text(first)).await.is_err() {
        return;
    }
    let mut is_streamdeck = false;
    loop {
        tokio::select! {
            incoming = sock.recv() => {
                let Some(Ok(msg)) = incoming else { break };
                match msg {
                    Message::Text(t) => {
                        let Ok(v) = serde_json::from_str::<Value>(&t) else { continue };
                        match v["type"].as_str() {
                            Some("hello") => {
                                if local && v["client"] == "streamdeck" && !is_streamdeck {
                                    is_streamdeck = true;
                                    set_clients(&st, 1);
                                }
                            }
                            Some("target_state") => {
                                let list = v["targets"].as_array().cloned().unwrap_or_default();
                                let reply = json!({ "type": "target_state", "id": v["id"].clone(), "states": target_states(&st, &list[..list.len().min(64)]) });
                                if sock.send(Message::Text(reply.to_string())).await.is_err() { break; }
                            }
                            Some("action") => {
                                let id = v["id"].clone();
                                let mut body = v["action"].clone();
                                if let (Some(o), Some(s)) = (body.as_object_mut(), v.get("source")) {
                                    o.insert("source".into(), s.clone());
                                }
                                let reply = match parse_action(&st, body) {
                                    Ok(_) if !can_act => json!({ "type": "action_result", "id": id, "ok": false, "error": "Nur-Ansicht-Zugang: Aktionen sind nicht erlaubt" }),
                                    Ok((action, source)) => {
                                        let _ = st.tx.send(Msg::Action { action, source, reply: None });
                                        json!({ "type": "action_result", "id": id, "ok": true, "error": null })
                                    }
                                    Err(e) => json!({ "type": "action_result", "id": id, "ok": false, "error": e.join("; ") }),
                                };
                                if sock.send(Message::Text(reply.to_string())).await.is_err() { break; }
                            }
                            _ => {}
                        }
                    }
                    Message::Close(_) => break,
                    _ => {}
                }
            }
            ev = rx.recv() => {
                match ev {
                    Ok(s) => { if sock.send(Message::Text(s)).await.is_err() { break; } }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        let latest = st.snapshot.read_ok().clone();
                        if sock.send(Message::Text(latest)).await.is_err() { break; }
                    }
                    Err(_) => break,
                }
            }
        }
    }
    if is_streamdeck {
        set_clients(&st, -1);
    }
}

// ------------------------------------------------------------------ static files

async fn static_files(uri: axum::http::Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    if path.starts_with("api/") {
        return err(StatusCode::NOT_FOUND, "unbekannter API-Pfad").into_response();
    }
    let path = if path.is_empty() { "index.html" } else { path };
    let (file, name) = match Assets::get(path) {
        Some(f) => (f, path),
        None => match Assets::get("index.html") {
            Some(f) if !path.contains('.') => (f, "index.html"), // SPA routes
            _ => return err(StatusCode::NOT_FOUND, "nicht gefunden").into_response(),
        },
    };
    let mime = mime_guess::from_path(name).first_or_octet_stream();
    Response::builder().header(header::CONTENT_TYPE, mime.as_ref()).header(header::CACHE_CONTROL, "no-cache").body(Body::from(file.data.into_owned())).unwrap()
}

fn routes() -> Router<Arc<Shared>> {
    Router::new()
        .route("/api/version", get(version))
        .route("/api/state", get(state))
        .route("/api/matrix", get(matrix))
        .route("/api/groups", get(groups))
        .route("/api/belegung", get(belegung))
        .route("/api/config", get(get_config).put(put_config))
        .route("/api/config/export", get(export_config))
        .route("/api/actions", get(actions).post(post_action))
        .route("/api/target/state", post(target_state))
        .route("/api/power/simulate", post(power_simulate))
        .route("/api/lighting/test", post(lighting_test).delete(lighting_test_stop))
        .route("/api/latency", get(latency_get).post(latency_post))
        .route("/api/latency/run", post(latency_run))
        .route("/api/backups", get(backups))
        .route("/api/backups/:name/restore", post(restore_backup))
        .route("/api/device/apply", post(device_apply))
        .route("/api/led/test", post(led_test).delete(led_test_stop))
        .route("/api/led/probe", post(led_probe))
        .route("/api/levelsim", get(levelsim_status))
        .route("/api/levelsim/test", post(levelsim_test))
        .route("/api/logs", get(logs))
        .route("/api/streamdeck", get(streamdeck))
        .route("/api/streamdeck/plugin", get(streamdeck_plugin))
        .route("/api/system", get(system))
        .route("/api/system/autostart", post(set_autostart))
        .route("/api/update", get(get_update).post(post_update))
        .route("/api/session", get(api_net::session_get))
        .route("/api/login", post(api_net::login))
        .route("/api/logout", post(api_net::logout))
        .route("/api/network", get(api_net::network_get).put(api_net::network_put))
        .route("/api/network/password", post(api_net::network_password))
        .route("/api/network/password/viewer", delete(api_net::network_viewer_delete))
        .route("/api/network/sessions", delete(api_net::sessions_revoke_all))
        .route("/api/network/sessions/:short", delete(api_net::session_revoke))
        .route("/api/ws", get(ws_upgrade))
        .fallback(static_files)
}

/// The listener on 127.0.0.1: token / same-origin rules, never a login.
pub fn router(st: Arc<Shared>) -> Router {
    routes().layer(middleware::from_fn(api_net::security_headers)).layer(middleware::from_fn_with_state(st.clone(), guard)).with_state(st)
}

/// A listener on a private LAN address: login, roles, Host/Origin/CSRF checks (see netsec.rs).
pub fn lan_router(st: Arc<Shared>, port: u16) -> Router {
    let ls = api_net::LanState { st: st.clone(), port };
    routes().layer(middleware::from_fn(api_net::security_headers)).layer(middleware::from_fn_with_state(ls, api_net::lan_guard)).with_state(st)
}

/// Blocks: runs the HTTP server on 127.0.0.1:`port` and keeps the optional network listeners.
pub fn serve(st: Arc<Shared>, port: u16) -> Result<()> {
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?;
    rt.block_on(async move {
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        let listener = tokio::net::TcpListener::bind(addr).await?;
        st.add_log(LogLevel::Info, format!("Weboberfläche und API: http://127.0.0.1:{port}/"));
        tokio::spawn(crate::lan::manage(st.clone()));
        axum::serve(listener, router(st).into_make_service_with_connect_info::<SocketAddr>()).await?;
        Ok(())
    })
}
#[cfg(test)]
mod tests {
    use super::*;

    const P: u16 = 47800;
    const T: &str = "secrettoken";
    fn verdict(path: &str, host: Option<&str>, origin: Option<&str>, fetch: Option<&str>, token: Option<&str>) -> Verdict {
        check_request(path, host, origin, fetch, token, T, P)
    }

    #[test]
    fn host_header_is_enforced_against_dns_rebinding() {
        assert_eq!(verdict("/api/state", Some("evil.example:47800"), None, Some("same-origin"), Some(T)), Verdict::Forbidden);
        assert_eq!(verdict("/", Some("rebind.test"), None, None, None), Verdict::Forbidden);
        assert_eq!(verdict("/api/state", None, None, None, Some(T)), Verdict::Forbidden);
        assert_eq!(verdict("/api/state", Some("127.0.0.1:47800"), None, None, Some(T)), Verdict::Allow);
        assert_eq!(verdict("/api/state", Some("localhost:47800"), None, None, Some(T)), Verdict::Allow);
        assert_eq!(verdict("/api/state", Some("127.0.0.1:1234"), None, None, Some(T)), Verdict::Forbidden);
    }

    #[test]
    fn foreign_origin_never_passes_even_with_token() {
        assert_eq!(verdict("/api/state", Some("127.0.0.1:47800"), Some("https://evil.example"), Some("cross-site"), Some(T)), Verdict::Forbidden);
        assert_eq!(verdict("/api/state", Some("127.0.0.1:47800"), Some("null"), None, Some(T)), Verdict::Forbidden);
        assert_eq!(verdict("/api/state", Some("127.0.0.1:47800"), Some("http://127.0.0.1:9999"), None, None), Verdict::Forbidden);
    }

    #[test]
    fn ui_origin_and_same_origin_fetch_are_allowed_without_token() {
        assert_eq!(verdict("/api/state", Some("127.0.0.1:47800"), Some("http://127.0.0.1:47800"), None, None), Verdict::Allow);
        assert_eq!(verdict("/api/state", Some("localhost:47800"), None, Some("same-origin"), None), Verdict::Allow);
    }

    #[test]
    fn plain_clients_need_the_token() {
        assert_eq!(verdict("/api/state", Some("127.0.0.1:47800"), None, None, None), Verdict::Unauthorized);
        assert_eq!(verdict("/api/state", Some("127.0.0.1:47800"), None, None, Some("wrong")), Verdict::Unauthorized);
        assert_eq!(verdict("/api/state", Some("127.0.0.1:47800"), None, Some("cross-site"), None), Verdict::Unauthorized);
        assert_eq!(verdict("/api/state", Some("127.0.0.1:47800"), None, None, Some(T)), Verdict::Allow);
        assert_eq!(check_request("/api/state", Some("127.0.0.1:47800"), None, None, Some(""), "", P), Verdict::Unauthorized, "empty token never matches");
    }

    #[test]
    fn static_files_need_no_token_but_a_valid_host() {
        assert_eq!(verdict("/", Some("127.0.0.1:47800"), None, None, None), Verdict::Allow);
        assert_eq!(verdict("/assets/app.js", Some("localhost:47800"), None, None, None), Verdict::Allow);
    }

    #[test]
    fn token_from_query() {
        assert_eq!(query_token("a=1&token=abc"), Some("abc".into()));
        assert_eq!(query_token("a=1"), None);
        assert!(ct_eq("abc", "abc") && !ct_eq("abc", "abd") && !ct_eq("abc", "ab"));
    }
}