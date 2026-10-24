//! config.json: load, migrate, validate, atomic save with rolling backups.

use crate::model::{Config, SCHEMA_VERSION};
use crate::util;
use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

pub const KEEP_BACKUPS: usize = 20;
pub const MASK: &str = "***";

#[derive(Debug, Clone)]
pub struct ConfigStore {
    pub path: PathBuf,
    backups: PathBuf,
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
    c
}

impl ConfigStore {
    pub fn new(dir: &Path) -> Self {
        ConfigStore { path: dir.join("config.json"), backups: dir.join("backups") }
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
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, text).with_context(|| format!("cannot write {}", tmp.display()))?;
        fs::rename(&tmp, &self.path).context("cannot replace config.json")?;
        Ok(())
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
        assert_eq!(cfg.schema_version, 1);
        assert_eq!(cfg.groups.len(), 1);
        assert_eq!(cfg.groups[0].slots.len(), 4);
        assert!(parse(r#"{"schema_version":99}"#).is_err());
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
    fn masking_hides_token() {
        let mut c = Config::default();
        c.api.token = "secret".into();
        assert_eq!(masked(&c).api.token, MASK);
    }
}
