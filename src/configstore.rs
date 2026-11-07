//! config.json: load, migrate, validate, atomic save with rolling backups.

use crate::model::{Config, SCHEMA_VERSION};
use crate::util;
use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::{
    collections::hash_map::DefaultHasher,
    fs,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::SystemTime,
};

pub const KEEP_BACKUPS: usize = 20;
pub const MASK: &str = "***";

#[derive(Debug, Clone)]
pub struct ConfigStore {
    pub path: PathBuf,
    backups: PathBuf,
    /// Hash of the text this process last wrote or loaded: the file watcher ignores changes
    /// whose content equals it (our own writes).
    last_hash: Arc<AtomicU64>,
}

pub fn text_hash(text: &str) -> u64 {
    let mut h = DefaultHasher::new();
    text.hash(&mut h);
    h.finish()
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct BackupInfo {
    pub name: String,
    pub time: String,
    pub size: u64,
}

/// Brings an older config document up to SCHEMA_VERSION (one step per version).
pub fn migrate(mut v: Value) -> Result<Value> {
    let mut version = v["schema_version"].as_u64().unwrap_or(0) as u32;
    if version > SCHEMA_VERSION {
        bail!("config.json has schema_version {version}, this build supports up to {SCHEMA_VERSION}");
    }
    while version < SCHEMA_VERSION {
        match version {
            // 0 -> 1: documents without a version field; all fields have defaults.
            0 => v["schema_version"] = Value::from(1),
            // 1 -> 2: fixed layout (belegung.rs). The free routing becomes `device.io`, the faders
            // move to Game/Chat/Music/Sample, io volumes leave `device.volumes`.
            1 => {
                if v["device"].is_object() {
                    let routing: std::collections::BTreeMap<String, Vec<String>> = serde_json::from_value(v["device"]["routing"].clone()).unwrap_or_default();
                    let volumes: std::collections::BTreeMap<String, i64> = serde_json::from_value(v["device"]["volumes"].clone()).unwrap_or_default();
                    let io = crate::belegung::io_from_routing(&routing, &volumes);
                    let d = v["device"].as_object_mut().unwrap();
                    d.insert("io".into(), serde_json::to_value(io)?);
                    d.remove("routing");
                    d.insert("faders".into(), serde_json::to_value(crate::belegung::FADERS)?);
                    if let Some(vol) = d.get_mut("volumes").and_then(Value::as_object_mut) {
                        for k in crate::belegung::IO_VOLUMES {
                            vol.remove(k);
                        }
                    }
                }
                v["schema_version"] = Value::from(2);
            }
            // the old default send interval of 40 ms was the slowest stage of the fader path; a
            // value the user chose stays
            2 => {
                if v["timing"]["send_interval_ms"] == 40 {
                    v["timing"]["send_interval_ms"] = Value::from(16);
                }
                v["schema_version"] = Value::from(3);
            }
            _ => unreachable!("missing migration for schema {version}"),
        }
        version += 1;
    }
    Ok(v)
}

pub fn parse(text: &str) -> Result<Config> {
    let value: Value = serde_json::from_str(text).context("config is not valid JSON")?;
    let value = migrate(value)?;
    serde_json::from_value(value).context("config has wrong field types")
}

pub fn masked(c: &Config) -> Config {
    let mut c = c.clone();
    c.api.token = MASK.into();
    for h in [&mut c.network.password_hash, &mut c.network.viewer_hash] {
        if !h.is_empty() {
            *h = MASK.into();
        }
    }
    c
}

impl ConfigStore {
    pub fn new(dir: &Path) -> Self {
        ConfigStore { path: dir.join("config.json"), backups: dir.join("backups"), last_hash: Arc::new(AtomicU64::new(0)) }
    }

    /// Loads config.json; creates it on first start (importing a legacy config.toml device
    /// section if there is one) and makes sure a token exists.
    pub fn open(dir: &Path) -> Result<(ConfigStore, Config)> {
        let store = ConfigStore::new(dir);
        let mut cfg = if store.path.is_file() {
            store.load()?
        } else {
            let mut c = Config::default();
            let legacy = dir.join("config.toml");
            if legacy.is_file() {
                match crate::config::load_legacy(&legacy) {
                    Ok(d) => {
                        c.device = d;
                        eprintln!("imported device settings from {}", legacy.display());
                    }
                    Err(e) => eprintln!("legacy {} not imported: {e:#}", legacy.display()),
                }
            }
            c
        };
        if cfg.api.token.is_empty() {
            cfg.api.token = util::random_token();
        }
        if !store.path.is_file() || store.load().map_or(true, |on_disk| on_disk.api.token != cfg.api.token) {
            store.save(&cfg)?;
        }
        Ok((store, cfg))
    }

    pub fn load(&self) -> Result<Config> {
        let text = fs::read_to_string(&self.path).with_context(|| format!("cannot read {}", self.path.display()))?;
        self.last_hash.store(text_hash(&text), Ordering::SeqCst);
        let cfg = parse(&text)?;
        let errors = cfg.validate();
        if !errors.is_empty() {
            bail!("{} is invalid: {}", self.path.display(), errors.join("; "));
        }
        Ok(cfg)
    }

    /// Validates, backs up the current file, writes temp + rename, prunes old backups.
    pub fn save(&self, cfg: &Config) -> Result<()> {
        let errors = cfg.validate();
        if !errors.is_empty() {
            bail!("invalid configuration: {}", errors.join("; "));
        }
        let text = serde_json::to_string_pretty(cfg)?;
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        if self.path.is_file() {
            fs::create_dir_all(&self.backups)?;
            let name = format!("config-{}.json", util::stamp(SystemTime::now()));
            let target = self.backups.join(&name);
            // identical content within the same second: keep the first backup
            if !target.exists() {
                fs::copy(&self.path, &target).context("cannot write backup")?;
            }
            self.prune()?;
        }
        self.last_hash.store(text_hash(&text), Ordering::SeqCst);
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, text).with_context(|| format!("cannot write {}", tmp.display()))?;
        fs::rename(&tmp, &self.path).context("cannot replace config.json")?;
        Ok(())
    }

    /// True if the file on disk has the content this process last wrote or loaded.
    pub fn is_own_content(&self) -> bool {
        fs::read_to_string(&self.path).is_ok_and(|t| text_hash(&t) == self.last_hash.load(Ordering::SeqCst))
    }

    fn prune(&self) -> Result<()> {
        let mut names: Vec<String> = self.list_backups()?.into_iter().map(|b| b.name).collect();
        names.sort();
        while names.len() > KEEP_BACKUPS {
            let old = names.remove(0);
            let _ = fs::remove_file(self.backups.join(old));
        }
        Ok(())
    }

    pub fn list_backups(&self) -> Result<Vec<BackupInfo>> {
        let mut out = Vec::new();
        let Ok(rd) = fs::read_dir(&self.backups) else { return Ok(out) };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !valid_backup_name(&name) {
                continue;
            }
            let meta = e.metadata()?;
            out.push(BackupInfo { name, time: util::iso(meta.modified().unwrap_or(SystemTime::UNIX_EPOCH)), size: meta.len() });
        }
        out.sort_by(|a, b| b.name.cmp(&a.name));
        Ok(out)
    }

    /// Restores a backup (the current file is backed up first). Returns the restored config.
    pub fn restore(&self, name: &str) -> Result<Config> {
        if !valid_backup_name(name) {
            bail!("invalid backup name");
        }
        let text = fs::read_to_string(self.backups.join(name)).context("backup not found")?;
        let mut cfg = parse(&text)?;
        if let Ok(current) = self.load() {
            cfg.api.token = current.api.token; // never lose the token
        }
        self.save(&cfg)?;
        Ok(cfg)
    }
}

fn valid_backup_name(n: &str) -> bool {
    n.len() == 27
        && n.starts_with("config-")
        && n.ends_with(".json")
        && n[7..15].chars().all(|c| c.is_ascii_digit())
        && &n[15..16] == "-"
        && n[16..22].chars().all(|c| c.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("gxb-test-{tag}-{}", util::random_token()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn first_start_creates_file_with_token() {
        let d = tmpdir("first");
        let (store, cfg) = ConfigStore::open(&d).unwrap();
        assert_eq!(cfg.api.token.len(), 32);
        assert!(store.path.is_file());
        assert_eq!(store.load().unwrap(), cfg);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn migration_from_unversioned() {
        let cfg = parse(r#"{"groups":[{"id":"a","name":"A"}],"active_group":"a"}"#).unwrap();
        assert_eq!(cfg.schema_version, SCHEMA_VERSION);
        assert_eq!(cfg.groups.len(), 1);
        assert_eq!(cfg.groups[0].slots.len(), 4);
        assert!(parse(r#"{"schema_version":99}"#).is_err());
    }

    #[test]
    fn schema_2_replaces_only_the_old_default_send_interval() {
        let old = parse(r#"{"schema_version":2,"timing":{"touch_timeout_ms":1500,"send_interval_ms":40,"motor_settle_ms":700}}"#).unwrap();
        assert_eq!(old.timing.send_interval_ms, 16);
        assert!(old.timing.fader_events);
        let chosen = parse(r#"{"schema_version":2,"timing":{"touch_timeout_ms":1500,"send_interval_ms":25,"motor_settle_ms":700}}"#).unwrap();
        assert_eq!(chosen.timing.send_interval_ms, 25, "a value the user chose stays");
    }

    #[test]
    fn schema_1_moves_the_free_routing_into_the_fixed_layout() {
        let v1 = r#"{"schema_version":1,"device":{"mic":{"type":"dynamic","gain":50},
            "routing":{"mic":["headphones","chat_mic"],"system":["headphones","line_out"],"line_in":["broadcast"]},
            "volumes":{"headphones":100,"line_out":70,"line_in":150},"faders":["line_in","console","sample","music"]}}"#;
        let cfg = parse(v1).unwrap();
        assert_eq!(cfg.schema_version, SCHEMA_VERSION);
        assert!(cfg.device.routing.is_empty(), "the routing is derived now");
        assert_eq!(cfg.device.faders, crate::belegung::FADERS.map(String::from));
        assert!(cfg.device.io.line_in.enabled && cfg.device.io.line_in.volume == 150);
        assert_eq!(cfg.device.io.line_out.mode, crate::model::LineOutMode::Headphones);
        assert_eq!(cfg.device.io.line_out.volume, 70);
        assert!(!cfg.device.volumes.contains_key("line_out") && !cfg.device.volumes.contains_key("line_in"));
        assert_eq!(cfg.device.volumes["headphones"], 100, "other volumes stay");
        assert!(crate::belegung::check(&cfg.device).is_empty(), "{:?}", crate::belegung::check(&cfg.device));
    }

    #[test]
    fn older_config_without_new_device_fields_gets_safe_defaults() {
        let cfg = parse(r#"{"device":{"mic":{"type":"dynamic","gain":50},"volumes":{"headphones":100}}}"#).unwrap();
        assert!(cfg.device.neutral_effects, "effects are neutralised unless switched off explicitly");
        assert_eq!(cfg.device.volumes.get("mic_monitor"), None, "an explicit volumes map stays as written; setup writes mic monitor 0 itself");
        assert!(Config::default().device.volumes.contains_key("mic_monitor"));
        assert_eq!(Config::default().device.volumes["mic_monitor"], 0);
        assert!(!crate::belegung::expand(&Config::default().device).routing["mic"].contains(&"headphones".to_string()), "direct monitoring is off by default");
    }

    #[test]
    fn save_makes_backups_and_prunes() {
        let d = tmpdir("save");
        let (store, mut cfg) = ConfigStore::open(&d).unwrap();
        cfg.display.brightness = 50;
        store.save(&cfg).unwrap();
        assert_eq!(store.list_backups().unwrap().len(), 1);
        assert!(!store.path.with_extension("json.tmp").exists());
        // forged older backups get pruned down to KEEP_BACKUPS
        fs::create_dir_all(&store.backups).unwrap();
        for i in 0..30 {
            fs::write(store.backups.join(format!("config-20200101-{:06}.json", i)), "{}").unwrap();
        }
        cfg.display.brightness = 60;
        store.save(&cfg).unwrap();
        assert!(store.list_backups().unwrap().len() <= KEEP_BACKUPS);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn invalid_config_is_rejected_and_file_untouched() {
        let d = tmpdir("invalid");
        let (store, mut cfg) = ConfigStore::open(&d).unwrap();
        let before = fs::read_to_string(&store.path).unwrap();
        cfg.device.mic.gain = 100;
        assert!(store.save(&cfg).is_err());
        assert_eq!(fs::read_to_string(&store.path).unwrap(), before);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn restore_rejects_path_traversal_and_keeps_token() {
        let d = tmpdir("restore");
        let (store, mut cfg) = ConfigStore::open(&d).unwrap();
        assert!(store.restore("..\\..\\x.json").is_err());
        cfg.display.brightness = 10;
        store.save(&cfg).unwrap();
        let name = store.list_backups().unwrap()[0].name.clone();
        let restored = store.restore(&name).unwrap();
        assert_eq!(restored.api.token, cfg.api.token);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn own_writes_are_recognised_and_foreign_edits_are_not() {
        let d = tmpdir("own");
        let (store, mut cfg) = ConfigStore::open(&d).unwrap();
        assert!(store.is_own_content());
        cfg.display.brightness = 42;
        store.save(&cfg).unwrap();
        assert!(store.is_own_content(), "our own save is not a foreign change");
        fs::write(&store.path, serde_json::to_string_pretty(&cfg).unwrap() + "\n ").unwrap();
        assert!(!store.is_own_content(), "an edit by someone else is detected");
        store.load().unwrap();
        assert!(store.is_own_content(), "after loading, the content counts as known");
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn masking_hides_token() {
        let mut c = Config::default();
        c.api.token = "secret".into();
        assert_eq!(masked(&c).api.token, MASK);
    }
}
