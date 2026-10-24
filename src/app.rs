//! The running application: wires adapters, engine, config store, API and tray together.

use crate::adapters::{supervise_audio, supervise_controller, Bus, Msg};
use crate::configstore::ConfigStore;
use crate::engine::{AudioCmd, ConnState, ControllerCmd, ControllerEvent, Effect, Engine, LogLevel};
use crate::goxlr_adapter::GoxlrAdapter;
use crate::model::{Config, Source};
use crate::wl_adapter::WaveLinkAdapter;
use crate::{api, guard, ipc, tray, util};
use anyhow::Result;
use serde::Serialize;
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        atomic::{AtomicU8, AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc, Mutex, RwLock,
    },
    time::{Duration, Instant, SystemTime},
};

const LOG_KEEP: usize = 500;
const PUBLISH_EVERY: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Serialize)]
pub struct LogEntry {
    pub time: String,
    pub level: LogLevel,
    pub msg: String,
}

/// State shared with the API and the tray.
pub struct Shared {
    pub store: ConfigStore,
    pub dir: PathBuf,
    pub config: RwLock<Config>,
    pub snapshot: RwLock<String>,
    pub logs: Mutex<VecDeque<LogEntry>>,
    pub events: tokio::sync::broadcast::Sender<String>,
    pub tx: Sender<Msg>,
    pub streamdeck_clients: AtomicUsize,
    /// 0 = both disconnected, 1 = one connected, 2 = both connected (tray icon).
    pub link_state: AtomicU8,
}

impl Shared {
    pub fn add_log(&self, level: LogLevel, msg: String) {
        let entry = LogEntry { time: util::iso(SystemTime::now()), level, msg };
        eprintln!("[{}] {:?}: {}", entry.time, entry.level, entry.msg);
        let mut logs = self.logs.lock().unwrap();
        logs.push_back(entry.clone());
        while logs.len() > LOG_KEEP {
            logs.pop_front();
        }
        drop(logs);
        let _ = self.events.send(serde_json::json!({ "type": "log", "entry": entry }).to_string());
    }
}

fn file_stamp(p: &std::path::Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

struct Core {
    engine: Engine,
    shared: Arc<Shared>,
    controller_tx: Sender<ControllerCmd>,
    audio_tx: Sender<AudioCmd>,
    dirty: bool,
    last_publish: Instant,
    config_stamp: Option<SystemTime>,
    last_config_check: Instant,
}

impl Core {
    fn dispatch(&mut self, fx: Vec<Effect>, now: Instant) {
        for e in fx {
            match e {
                Effect::Controller(c) => {
                    let _ = self.controller_tx.send(c);
                }
                Effect::Audio(a) => {
                    let _ = self.audio_tx.send(a);
                }
                Effect::Publish => self.dirty = true,
                Effect::Log(level, msg) => self.shared.add_log(level, msg),
                Effect::PersistConfig(cfg) => {
                    match self.shared.store.save(&cfg) {
                        Ok(()) => {
                            self.config_stamp = file_stamp(&self.shared.store.path);
                            *self.shared.config.write().unwrap() = *cfg;
                        }
                        Err(e) => self.shared.add_log(LogLevel::Error, format!("Konfiguration nicht gespeichert: {e:#}")),
                    }
                }
                Effect::ReloadConfig => self.reload_from_disk(now),
            }
        }
    }

    fn reload_from_disk(&mut self, now: Instant) {
        match self.shared.store.load() {
            Ok(mut cfg) => {
                // the token lives in the file but is never replaced by an edit made elsewhere with an empty one
                if cfg.api.token.is_empty() {
                    cfg.api.token = self.shared.config.read().unwrap().api.token.clone();
                }
                self.config_stamp = file_stamp(&self.shared.store.path);
                self.apply_config(cfg, now);
            }
            Err(e) => {
                self.config_stamp = file_stamp(&self.shared.store.path);
                self.shared.add_log(LogLevel::Error, format!("config.json wird ignoriert: {e:#}"));
            }
        }
    }

    fn apply_config(&mut self, cfg: Config, now: Instant) {
        *self.shared.config.write().unwrap() = cfg.clone();
        let fx = self.engine.set_config(cfg, now);
        self.dispatch(fx, now);
        let _ = self.shared.events.send(r#"{"type":"config_changed"}"#.to_string());
        self.shared.add_log(LogLevel::Info, "Konfiguration übernommen".into());
    }

    fn publish(&mut self, now: Instant) {
        let snap = self.engine.snapshot(now);
        let c = &snap.connections;
        let n = (c.goxlr == ConnState::Connected) as u8 + (c.wavelink == ConnState::Connected) as u8;
        self.shared.link_state.store(n, Ordering::Relaxed);
        let json = serde_json::json!({ "type": "state", "data": snap }).to_string();
        *self.shared.snapshot.write().unwrap() = json.clone();
        let _ = self.shared.events.send(json);
        self.dirty = false;
        self.last_publish = now;
    }

    fn handle(&mut self, msg: Msg, now: Instant) {
        match msg {
            Msg::Controller(ev) => {
                if matches!(ev, ControllerEvent::MicLevel(_)) {
                    self.dirty = true;
                }
                let fx = self.engine.controller_event(ev, now);
                self.dispatch(fx, now);
            }
            Msg::Audio(ev) => {
                let fx = self.engine.audio_event(ev, now);
                self.dispatch(fx, now);
            }
            Msg::Action { action, source, reply } => {
                let errors = action.check(self.engine.config());
                if errors.is_empty() {
                    let fx = self.engine.action(action, source, now);
                    self.dispatch(fx, now);
                }
                if let Some(r) = reply {
                    let _ = r.send(if errors.is_empty() { Ok(()) } else { Err(errors.join("; ")) });
                }
            }
            Msg::SetConfig(cfg) => {
                self.config_stamp = file_stamp(&self.shared.store.path);
                self.apply_config(*cfg, now);
            }
            Msg::StreamdeckClients(n) => {
                let fx = self.engine.set_streamdeck_clients(n);
                self.dispatch(fx, now);
            }
            Msg::Log(level, text) => self.shared.add_log(level, text),
        }
    }

    fn run(mut self, rx: Receiver<Msg>) {
        loop {
            let now = Instant::now();
            match rx.recv_timeout(Duration::from_millis(10)) {
                Ok(m) => self.handle(m, now),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
            let now = Instant::now();
            let fx = self.engine.tick(now);
            self.dispatch(fx, now);
            if now.duration_since(self.last_config_check) > Duration::from_secs(2) {
                self.last_config_check = now;
                let stamp = file_stamp(&self.shared.store.path);
                if stamp.is_some() && stamp != self.config_stamp {
                    self.shared.add_log(LogLevel::Info, "config.json wurde geändert, wird neu geladen".into());
                    self.reload_from_disk(now);
                }
            }
            if self.dirty && now.duration_since(self.last_publish) >= PUBLISH_EVERY {
                self.publish(now);
            }
        }
    }
}

/// `run`: owns the device, serves API and web UI, shows the tray icon (blocks until quit).
pub fn run(explicit_cfg: Option<PathBuf>) -> Result<()> {
    let dir = crate::config::data_dir(explicit_cfg)?;
    let (store, cfg) = ConfigStore::open(&dir)?;
    let _lock = guard::acquire()?;
    guard::check_no_conflicts()?;

    let (tx, rx) = mpsc::channel::<Msg>();
    let (ctl_tx, ctl_rx) = mpsc::channel::<ControllerCmd>();
    let (aud_tx, aud_rx) = mpsc::channel::<AudioCmd>();
    let bus = Bus::new(tx.clone());
    let (events, _) = tokio::sync::broadcast::channel::<String>(256);

    let shared = Arc::new(Shared {
        store: store.clone(),
        dir,
        config: RwLock::new(cfg.clone()),
        snapshot: RwLock::new(String::new()),
        logs: Mutex::new(VecDeque::new()),
        events,
        tx: tx.clone(),
        streamdeck_clients: AtomicUsize::new(0),
        link_state: AtomicU8::new(0),
    });
    shared.add_log(LogLevel::Info, format!("goxlr-bridge {} gestartet, Konfiguration {}", env!("CARGO_PKG_VERSION"), store.path.display()));

    // tools (`monitor`, `level`, `probe`) talk to this process over the named pipe
    let pipe = ipc::Shared::new();
    ipc::serve(pipe.clone())?;

    let engine = Engine::new(cfg.clone());
    let core = Core {
        engine,
        shared: shared.clone(),
        controller_tx: ctl_tx.clone(),
        audio_tx: aud_tx,
        dirty: true,
        last_publish: Instant::now() - PUBLISH_EVERY,
        config_stamp: file_stamp(&store.path),
        last_config_check: Instant::now(),
    };
    // the device section goes first so the controller writes it right after connecting
    let _ = ctl_tx.send(ControllerCmd::ApplyDevice(cfg.device.clone()));
    // initial state: set the active group etc.
    let _ = tx.send(Msg::Action { action: crate::model::Action::Noop, source: Source::Internal, reply: None });
    std::thread::Builder::new().name("core".into()).spawn(move || core.run(rx))?;

    let b = bus.clone();
    let device = cfg.device.clone();
    std::thread::Builder::new().name("goxlr".into()).spawn(move || supervise_controller(Box::new(GoxlrAdapter::new(device, pipe)), b, ctl_rx))?;
    let b = bus.clone();
    let wl_port = cfg.wavelink.port;
    std::thread::Builder::new().name("wavelink".into()).spawn(move || supervise_audio(Box::new(WaveLinkAdapter::new(wl_port)), b, aud_rx))?;

    let port = cfg.api.port;
    let api_shared = shared.clone();
    std::thread::Builder::new().name("api".into()).spawn(move || {
        if let Err(e) = api::serve(api_shared.clone(), port) {
            api_shared.add_log(LogLevel::Error, format!("API-Server beendet: {e:#}"));
        }
    })?;

    tray::run(shared, port) // blocks on the main thread until "Beenden"
}
