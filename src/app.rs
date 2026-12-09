//! The running application: wires adapters, engine, config store, API and tray together.

use crate::util::{LockExt, RwLockExt};

use crate::adapters::{supervise_audio, supervise_controller, Beats, Bus, Msg, Thread};
use crate::configstore::ConfigStore;
use crate::engine::{AudioCmd, ConnState, ControllerCmd, ControllerEvent, Effect, Engine, LogLevel};
use crate::goxlr_adapter::GoxlrAdapter;
use crate::model::{Config, Source};
use crate::wl_adapter::WaveLinkAdapter;
use crate::logfile::LogFile;
use crate::{api, guard, ipc, tray, util};
use anyhow::Result;
use serde::Serialize;
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc, Mutex, RwLock,
    },
    time::{Duration, Instant, SystemTime},
};

const LOG_KEEP: usize = 500;

static SHARED: std::sync::OnceLock<Arc<Shared>> = std::sync::OnceLock::new();

/// Every panic, in any thread, ends up in the log with thread name and location.
fn install_panic_hook(shared: Arc<Shared>) {
    let _ = SHARED.set(shared);
    std::panic::set_hook(Box::new(|info| {
        let thread = std::thread::current();
        let text = format!("PANIC im Thread `{}`: {info}", thread.name().unwrap_or("?"));
        match SHARED.get() {
            Some(s) => s.add_log(LogLevel::Error, text),
            None => eprintln!("{text}"),
        }
    }));
}
const PUBLISH_EVERY: Duration = Duration::from_millis(100);
const CONFIG_DEBOUNCE: Duration = Duration::from_millis(300);
const WATCH_EVERY: Duration = Duration::from_millis(250);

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
    pub beats: Arc<Beats>,
    logfile: Mutex<LogFile>,
    pub goxlr_connected: AtomicBool,
    pub goxlr_resets: AtomicU64,
    pub device_applies: AtomicU64,
    pub levelsim: Mutex<crate::levelsim::LevelSimStatus>,
    pub levelsim_live: Mutex<crate::levelsim::LiveStatus>,
    /// Standby/shutdown darkness: request line to the GoXLR thread, and the event state.
    pub power: Arc<crate::power::PowerGate>,
    pub power_state: Mutex<crate::power::PowerState>,
    pub lan: Mutex<crate::lan::LanStatus>,
    pub sessions: Mutex<crate::netsec::SessionStore>,
    pub login_guard: Mutex<crate::netsec::LoginGuard>,
    /// Update check result (update.rs) and the line that starts a check now.
    pub update: Mutex<crate::update::UpdateStatus>,
    pub update_wake: Mutex<Option<mpsc::Sender<()>>>,
}

impl Shared {
    pub fn add_log(&self, level: LogLevel, msg: String) {
        let entry = LogEntry { time: util::iso(SystemTime::now()), level, msg };
        eprintln!("[{}] {:?}: {}", entry.time, entry.level, entry.msg);
        self.logfile.lock_ok().write_line(&format!("{} {:?} {}", entry.time, entry.level, entry.msg));
        let mut logs = self.logs.lock_ok();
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
    levelsim_tx: Sender<Option<[f32; 4]>>,
    dirty: bool,
    last_publish: Instant,
    config_stamp: Option<SystemTime>,
    /// A changed file stamp waits CONFIG_DEBOUNCE before it is looked at (editors write in bursts).
    pending_change: Option<(Option<SystemTime>, Instant)>,
    last_watch: Instant,
}

impl Core {
    fn dispatch(&mut self, fx: Vec<Effect>, now: Instant) {
        for e in fx {
            match e {
                Effect::Controller(c) => {
                    let _ = self.controller_tx.send(c);
                }
                Effect::Audio(a) => {
                    if let AudioCmd::SetLevel { target, .. } = &a {
                        if let Some(slot) = self.engine.slot_of(target) {
                            crate::latency::queued(slot, format!("{target:?}"), now);
                        }
                    }
                    let _ = self.audio_tx.send(a);
                }
                Effect::Publish => self.dirty = true,
                Effect::Log(level, msg) => self.shared.add_log(level, msg),
                Effect::PersistConfig(cfg) => {
                    match self.shared.store.save(&cfg) {
                        Ok(()) => {
                            self.config_stamp = file_stamp(&self.shared.store.path);
                            *self.shared.config.write_ok() = *cfg;
                        }
                        Err(e) => self.shared.add_log(LogLevel::Error, format!("Konfiguration nicht gespeichert: {e:#}")),
                    }
                }
                Effect::ReloadConfig => self.reload_from_disk(now),
                Effect::LevelSim(a) => {
                    let _ = self.levelsim_tx.send(a);
                }
            }
        }
    }

    fn reload_from_disk(&mut self, now: Instant) {
        match self.shared.store.load() {
            Ok(mut cfg) => {
                // the token lives in the file but is never replaced by an edit made elsewhere with an empty one
                if cfg.api.token.is_empty() {
                    cfg.api.token = self.shared.config.read_ok().api.token.clone();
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
        if cfg == *self.engine.config() {
            return; // nothing changed (e.g. our own save coming back): no reload, no log
        }
        *self.shared.config.write_ok() = cfg.clone();
        let fx = self.engine.set_config(cfg, now);
        self.dispatch(fx, now);
        let _ = self.shared.events.send(r#"{"type":"config_changed"}"#.to_string());
        self.shared.add_log(LogLevel::Info, "Konfiguration übernommen".into());
    }

    /// Debounced file watcher: a changed file must stay unchanged for CONFIG_DEBOUNCE, and a
    /// file with the content this process wrote or loaded itself is ignored.
    fn watch_config(&mut self, now: Instant) {
        let stamp = file_stamp(&self.shared.store.path);
        if stamp == self.config_stamp || stamp.is_none() {
            self.pending_change = None;
            return;
        }
        match self.pending_change {
            Some((s, since)) if s == stamp => {
                if now.duration_since(since) >= CONFIG_DEBOUNCE {
                    self.pending_change = None;
                    self.config_stamp = stamp;
                    if !self.shared.store.is_own_content() {
                        self.shared.add_log(LogLevel::Info, "config.json wurde von außen geändert, wird neu geladen".into());
                        self.reload_from_disk(now);
                    }
                }
            }
            _ => self.pending_change = Some((stamp, now)),
        }
    }

    fn publish(&mut self, now: Instant) {
        let snap = self.engine.snapshot(now);
        let c = &snap.connections;
        let n = (c.goxlr == ConnState::Connected) as u8 + (c.wavelink == ConnState::Connected) as u8;
        self.shared.link_state.store(n, Ordering::Relaxed);
        let mut data = serde_json::to_value(&snap).unwrap_or_default();
        data["levelsim"] = serde_json::to_value(self.shared.levelsim_live.lock_ok().clone()).unwrap_or_default();
        let json = serde_json::json!({ "type": "state", "data": data }).to_string();
        *self.shared.snapshot.write_ok() = json.clone();
        let _ = self.shared.events.send(json);
        self.dirty = false;
        self.last_publish = now;
    }

    fn handle(&mut self, msg: Msg, now: Instant) {
        let stage = match &msg {
            Msg::Controller(_) => "Controller-Ereignis",
            Msg::LatencyBegin { .. } | Msg::LatencyMotor { .. } | Msg::LatencyEnd => "Latenzmessung",
            Msg::LightTest { .. } | Msg::LightTestStop => "Farbtest",
            Msg::Audio(_) => "Audio-Ereignis",
            Msg::Action { .. } => "Action",
            Msg::SetConfig(_) => "Konfiguration übernehmen",
            Msg::StreamdeckClients(_) => "Stream-Deck-Zähler",
            Msg::Log(..) => "Log",
            Msg::LedTest { .. } | Msg::LedTestStop | Msg::LedProbe { .. } => "LED-Test",
            Msg::LevelSim { .. } | Msg::TestFader { .. } | Msg::Republish => "Pegelsimulation",
            Msg::Redisplay | Msg::WavelinkReconnect => "Energie",
            Msg::Shutdown(_) => "Beenden",
        };
        self.shared.beats.beat(Thread::Core, stage);
        match msg {
            Msg::Controller(ev) => {
                if matches!(ev, ControllerEvent::MicLevel(_)) {
                    self.dirty = true;
                }
                if let ControllerEvent::FaderMoved { slot, .. } = ev {
                    crate::latency::core_in(slot, now);
                }
                match &ev {
                    ControllerEvent::State(s) => {
                        self.shared.goxlr_connected.store(*s == ConnState::Connected, Ordering::SeqCst);
                        if *s == ConnState::Connected {
                            self.shared.device_applies.fetch_add(1, Ordering::SeqCst);
                        }
                    }
                    ControllerEvent::Reset => {
                        self.shared.goxlr_resets.fetch_add(1, Ordering::SeqCst);
                    }
                    _ => {}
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
            Msg::LedTest { slot, led, sweep } => match self.engine.led_test(slot, led, sweep, now) {
                Ok(fx) => self.dispatch(fx, now),
                Err(e) => self.shared.add_log(LogLevel::Warn, format!("LED-Test abgelehnt: {}", e.join("; "))),
            },
            Msg::LedProbe { fader } => {
                self.shared.add_log(LogLevel::Info, format!("LED-Probe auf Fader {}", fader + 1));
                let _ = self.controller_tx.send(ControllerCmd::LedProbe { fader });
            }
            Msg::LevelSim { active, hold, style } => {
                let fx = self.engine.set_levelsim(active, hold, style, now);
                self.dispatch(fx, now);
            }
            Msg::TestFader { slot, value } => {
                let fx = self.engine.test_motor(slot, value, now);
                self.dispatch(fx, now);
            }
            Msg::LightTest { lighting, state, seconds } => {
                let fx = self.engine.light_test(*lighting, state, seconds, now);
                self.dispatch(fx, now);
            }
            Msg::LightTestStop => {
                let fx = self.engine.light_test_stop(now);
                self.dispatch(fx, now);
            }
            Msg::LatencyBegin { slot, reply } => {
                let _ = reply.send(self.engine.latency_begin(slot));
            }
            Msg::LatencyMotor { slot, value } => {
                let fx = self.engine.latency_motor(slot, value, now);
                self.dispatch(fx, now);
            }
            Msg::LatencyEnd => {
                let fx = self.engine.latency_end(now);
                self.dispatch(fx, now);
            }
            Msg::Republish => self.dirty = true,
            Msg::Redisplay => {
                let fx = self.engine.redisplay(now);
                self.dispatch(fx, now);
            }
            Msg::WavelinkReconnect => {
                let _ = self.audio_tx.send(AudioCmd::Reconnect);
            }
            Msg::LedTestStop => {
                let fx = self.engine.led_test_stop(now);
                self.dispatch(fx, now);
            }
            Msg::Shutdown(ack) => {
                let fx = self.engine.shutdown();
                self.dispatch(fx, now);
                std::thread::sleep(Duration::from_millis(700)); // let the adapters send the commands
                let _ = ack.send(());
            }
        }
    }

    /// Runs one step of the core; a panic in it is logged and the core keeps running.
    fn guarded(&mut self, what: &str, f: impl FnOnce(&mut Core)) {
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(self))).is_err() {
            self.shared.add_log(LogLevel::Error, format!("Kern: interner Fehler (Panic) in `{what}`, der Kern läuft weiter"));
        }
    }

    fn run(mut self, rx: Receiver<Msg>) {
        crate::util::raise_thread_priority();
        self.shared.beats.set_active(Thread::Core, true);
        loop {
            match rx.recv_timeout(Duration::from_millis(10)) {
                Ok(m) => {
                    let now = Instant::now(); // after the wait, or a message would look up to 10 ms older
                    self.guarded("Nachricht", |c| c.handle(m, now))
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
            let now = Instant::now();
            self.shared.beats.beat(Thread::Core, "Tick");
            self.guarded("Tick", |c| {
                let fx = c.engine.tick(now);
                c.dispatch(fx, now);
            });
            if now.duration_since(self.last_watch) >= WATCH_EVERY {
                self.last_watch = now;
                self.guarded("Konfigurationsüberwachung", |c| c.watch_config(now));
            }
            self.shared.beats.beat(Thread::Core, "Warten");
            if self.dirty && now.duration_since(self.last_publish) >= PUBLISH_EVERY {
                self.shared.beats.beat(Thread::Core, "Veröffentlichen");
                self.guarded("Zustand veröffentlichen", |c| c.publish(now));
                self.dirty = false; // after a panic as well: no endless retry
            }
        }
    }
}

/// `run`: owns the device, serves API and web UI, shows the tray icon (blocks until quit).
pub fn run(explicit_cfg: Option<PathBuf>) -> Result<()> {
    detach_own_console();
    let dir = crate::config::data_dir(explicit_cfg)?;
    let (store, cfg) = ConfigStore::open(&dir)?;
    // after a watchdog restart the old process may still hold the lock for a moment
    let restarted = std::env::var("GXB_RESTARTS").ok().and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
    let _lock = retry_if(restarted > 0, || guard::acquire())?;
    guard::check_no_conflicts()?;

    let dir_for_log = dir.clone();
    let (tx, rx) = mpsc::channel::<Msg>();
    let (ctl_tx, ctl_rx) = mpsc::channel::<ControllerCmd>();
    let (aud_tx, aud_rx) = mpsc::channel::<AudioCmd>();
    let (ls_tx, ls_rx) = mpsc::channel::<Option<[f32; 4]>>();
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
        beats: bus.beats.clone(),
        logfile: Mutex::new(LogFile::open(&dir_for_log)),
        goxlr_connected: AtomicBool::new(false),
        goxlr_resets: AtomicU64::new(0),
        device_applies: AtomicU64::new(0),
        levelsim: Mutex::new(Default::default()),
        levelsim_live: Mutex::new(Default::default()),
        power: Default::default(),
        power_state: Mutex::new(Default::default()),
        lan: Mutex::new(Default::default()),
        sessions: Mutex::new(Default::default()),
        login_guard: Mutex::new(Default::default()),
        update: Mutex::new(Default::default()),
        update_wake: Mutex::new(None),
    });
    install_panic_hook(shared.clone());
    shared.add_log(LogLevel::Info, format!("goxlr-bridge {} gestartet, Konfiguration {}", env!("CARGO_PKG_VERSION"), store.path.display()));

    // tools (`monitor`, `level`, `probe`) talk to this process over the named pipe
    let pipe = ipc::Shared::new();
    retry_if(restarted > 0, || ipc::serve(pipe.clone()))?;
    if restarted > 0 {
        shared.add_log(LogLevel::Warn, format!("Neustart durch den Watchdog (Versuch {restarted})"));
    }

    let engine = Engine::new(cfg.clone());
    let initial_device = engine.effective_device();
    if cfg.monitoring.mode == crate::model::MonitorMode::Direct {
        shared.add_log(LogLevel::Info, "Direct Monitoring war gespeichert aktiv und wird nach dem Start wieder gesetzt".into());
    }
    let core = Core {
        engine,
        shared: shared.clone(),
        controller_tx: ctl_tx.clone(),
        audio_tx: aud_tx,
        levelsim_tx: ls_tx,
        dirty: true,
        last_publish: Instant::now() - PUBLISH_EVERY,
        config_stamp: file_stamp(&store.path),
        pending_change: None,
        last_watch: Instant::now(),
    };
    // the device section goes first so the controller writes it right after connecting
    let _ = ctl_tx.send(ControllerCmd::ApplyDevice(initial_device));
    // initial state: set the active group etc.
    let _ = tx.send(Msg::Action { action: crate::model::Action::Noop, source: Source::Internal, reply: None });
    std::thread::Builder::new().name("core".into()).spawn(move || core.run(rx))?;

    let b = bus.clone();
    let device = cfg.device.clone();
    let fader_events = cfg.timing.fader_events;
    let power = shared.power.clone();
    std::thread::Builder::new().name("goxlr".into()).spawn(move || supervise_controller(Box::new(GoxlrAdapter::new(device, fader_events, pipe, power)), b, ctl_rx))?;
    let b = bus.clone();
    let wl_port = cfg.wavelink.port;
    std::thread::Builder::new().name("wavelink".into()).spawn(move || supervise_audio(Box::new(WaveLinkAdapter::new(wl_port)), b, aud_rx))?;

    let ls_shared = shared.clone();
    std::thread::Builder::new().name("levelsim".into()).spawn(move || crate::levelsim::run_live(ls_shared, ls_rx))?;

    let (up_tx, up_rx) = mpsc::channel::<()>();
    *shared.update_wake.lock_ok() = Some(up_tx);
    let up_shared = shared.clone();
    std::thread::Builder::new().name("update".into()).spawn(move || crate::update::run(up_shared, up_rx))?;

    let wd_shared = shared.clone();
    std::thread::Builder::new().name("watchdog".into()).spawn(move || watchdog(wd_shared))?;

    let port = cfg.api.port;
    let api_shared = shared.clone();
    std::thread::Builder::new().name("api".into()).spawn(move || {
        if let Err(e) = api::serve(api_shared.clone(), port) {
            api_shared.add_log(LogLevel::Error, format!("API-Server beendet: {e:#}"));
        }
    })?;

    tray::run(shared, port) // blocks on the main thread until "Beenden"
}

/// `serve-only`: development helper. API, web UI and network access only, no device, no tray, no
/// pipe, no single-instance lock. Needs `--config` (its own directory) so that it never touches the
/// real configuration or competes with a running bridge for the GoXLR.
pub fn serve_only(explicit_cfg: Option<PathBuf>) -> Result<()> {
    let Some(dir) = explicit_cfg else { anyhow::bail!("serve-only braucht --config <Ordner> (eigenes Verzeichnis, nicht das echte)") };
    let dir = crate::config::data_dir(Some(dir))?;
    let (store, cfg) = ConfigStore::open(&dir)?;
    let (tx, _rx) = mpsc::channel::<Msg>();
    let (events, _) = tokio::sync::broadcast::channel::<String>(256);
    let shared = Arc::new(Shared {
        store: store.clone(),
        dir: dir.clone(),
        config: RwLock::new(cfg.clone()),
        snapshot: RwLock::new(String::new()),
        logs: Mutex::new(VecDeque::new()),
        events,
        tx,
        streamdeck_clients: AtomicUsize::new(0),
        link_state: AtomicU8::new(0),
        beats: Bus::new(mpsc::channel::<Msg>().0).beats.clone(),
        logfile: Mutex::new(LogFile::open(&dir)),
        goxlr_connected: AtomicBool::new(false),
        goxlr_resets: AtomicU64::new(0),
        device_applies: AtomicU64::new(0),
        levelsim: Mutex::new(Default::default()),
        levelsim_live: Mutex::new(Default::default()),
        power: Default::default(),
        power_state: Mutex::new(Default::default()),
        lan: Mutex::new(Default::default()),
        sessions: Mutex::new(Default::default()),
        login_guard: Mutex::new(Default::default()),
        update: Mutex::new(Default::default()),
        update_wake: Mutex::new(None),
    });
    shared.add_log(LogLevel::Info, format!("serve-only (ohne Gerät), Konfiguration {}", store.path.display()));
    println!("serve-only: http://127.0.0.1:{}/ (Strg+C beendet)", cfg.api.port);
    let _keep = _rx;
    api::serve(shared, cfg.api.port)
}
/// Started on its own (autostart, Explorer, a launcher): Windows opened a console window just
/// for this process. The bridge lives in the tray, so that window goes away again. Started from a
/// terminal, the console is shared with the shell and stays (log lines remain visible there).
fn detach_own_console() {
    use windows_sys::Win32::System::Console::{FreeConsole, GetConsoleProcessList, SetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
    let mut ids = [0u32; 2];
    let n = unsafe { GetConsoleProcessList(ids.as_mut_ptr(), ids.len() as u32) };
    if n == 1 {
        unsafe {
            FreeConsole();
            // no console any more: output is dropped instead of failing (the log file keeps everything)
            for h in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
                SetStdHandle(h, std::ptr::null_mut());
            }
        }
    }
}

/// Runs `f` once, or up to 15 times (1 s apart) when `retry` is set.
fn retry_if<T>(retry: bool, mut f: impl FnMut() -> Result<T>) -> Result<T> {
    let attempts = if retry { 15 } else { 1 };
    let mut last = None;
    for i in 0..attempts {
        match f() {
            Ok(v) => return Ok(v),
            Err(e) => last = Some(e),
        }
        if i + 1 < attempts {
            std::thread::sleep(Duration::from_secs(1));
        }
    }
    Err(last.unwrap())
}

/// How long a thread may stay silent (while marked active) before it is reported / the process restarts.
fn limits(t: Thread) -> (Duration, Duration) {
    if std::env::var("GXB_WATCHDOG_FAST").is_ok() {
        return (Duration::from_secs(2), Duration::from_secs(6)); // test hook
    }
    match t {
        Thread::Core => (Duration::from_secs(10), Duration::from_secs(30)),
        Thread::Goxlr => (Duration::from_secs(15), Duration::from_secs(45)),
        Thread::WaveLink => (Duration::from_secs(30), Duration::from_secs(90)),
    }
}

/// The watchdog's own 2 s sleep took this much longer: the whole process stood still.
const SUSPEND_GAP: Duration = Duration::from_secs(10);

fn watchdog(shared: Arc<Shared>) {
    let started = Instant::now();
    let mut reported = [false; 3];
    let mut last_round = Instant::now();
    loop {
        std::thread::sleep(Duration::from_secs(2));
        // Standby/hibernation: Instant keeps counting while the PC sleeps (observed 2026-10-29:
        // after 10 min of standby the core was taken for hung and the process restarted). The
        // watchdog itself did not run either, so that time belongs to nobody.
        let gap = last_round.elapsed();
        last_round = Instant::now();
        if gap >= SUSPEND_GAP {
            shared.beats.excuse_all();
            shared.add_log(LogLevel::Info, format!("Watchdog: Prozess stand {} s still (Standby oder Ruhezustand), Zeiten neu gesetzt", gap.as_secs()));
            continue;
        }
        for t in Thread::ALL {
            let (age_ms, stage, active) = shared.beats.status(t);
            let age = Duration::from_millis(age_ms);
            let (warn, fatal) = limits(t);
            let i = t as usize;
            if active && age >= warn {
                if !reported[i] {
                    reported[i] = true;
                    shared.add_log(LogLevel::Error, format!("Watchdog: {} reagiert seit {} s nicht (zuletzt: {stage})", t.name(), age.as_secs()));
                }
                if age >= fatal {
                    restart_process(&shared, t, stage, started.elapsed());
                }
            } else if reported[i] {
                reported[i] = false;
                shared.add_log(LogLevel::Info, format!("Watchdog: {} reagiert wieder", t.name()));
            }
        }
    }
}

/// A thread is stuck for good (typically inside a driver call that never returns): start a
/// fresh process and exit. Limited to 3 consecutive restarts; a process that ran for more than
/// 30 minutes starts the count over.
fn restart_process(shared: &Shared, t: Thread, stage: &str, uptime: Duration) {
    let previous = std::env::var("GXB_RESTARTS").ok().and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
    let count = if uptime > Duration::from_secs(1800) { 1 } else { previous + 1 };
    if count > 3 {
        shared.add_log(LogLevel::Error, "Watchdog: Neustart-Limit erreicht, bitte goxlr-bridge von Hand neu starten".into());
        std::thread::sleep(Duration::from_secs(60));
        return;
    }
    shared.add_log(LogLevel::Error, format!("Watchdog: {} hängt in `{stage}`, Prozess wird neu gestartet (Versuch {count})", t.name()));
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => {
            shared.add_log(LogLevel::Error, format!("Watchdog: Pfad der exe unbekannt ({e})"));
            return;
        }
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    match std::process::Command::new(exe).args(args).env("GXB_RESTARTS", count.to_string()).spawn() {
        Ok(_) => {
            std::thread::sleep(Duration::from_millis(300)); // let the log reach the file
            std::process::exit(3);
        }
        Err(e) => shared.add_log(LogLevel::Error, format!("Watchdog: Neustart fehlgeschlagen ({e})")),
    }
}