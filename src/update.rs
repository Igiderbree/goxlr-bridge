//! Update check: asks GitHub once a day for the latest published release (DECISIONS D39).
//! One HTTPS GET to api.github.com through WinHTTP (system proxy and certificates), no data about the
//! user or the device is sent. Nothing is downloaded or installed: a newer version is only shown in
//! the web UI and once as a tray notification. Switchable on the System page (`updates.check`).

use crate::app::Shared;
use crate::engine::LogLevel;
use crate::util::{LockExt, RwLockExt};
use anyhow::{bail, Context, Result};
use serde::Serialize;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// "owner/name" from Cargo.toml's `repository`; empty means: no repository known, no check.
pub fn repo() -> Option<String> {
    repo_from_url(env!("CARGO_PKG_REPOSITORY"))
}

fn repo_from_url(url: &str) -> Option<String> {
    let rest = url.trim().trim_end_matches('/').trim_end_matches(".git").strip_prefix("https://github.com/")?;
    let mut parts = rest.split('/');
    let (owner, name) = (parts.next()?, parts.next()?);
    let ok = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    (ok(owner) && ok(name) && parts.next().is_none()).then(|| format!("{owner}/{name}"))
}

/// What the web UI and the tray show.
#[derive(Debug, Clone, Default, Serialize)]
pub struct UpdateStatus {
    pub current: String,
    pub repo: Option<String>,
    /// Newest published release, e.g. "0.2.0" (without the "v").
    pub latest: Option<String>,
    pub url: Option<String>,
    pub available: bool,
    /// Unix seconds of the last finished check.
    pub checked_at: Option<u64>,
    pub error: Option<String>,
    /// Set when the check found a version the tray has not announced yet; the tray takes it.
    #[serde(skip)]
    pub announce: Option<(String, String)>,
}

/// "v1.2.3", "1.2", "1.2.3-beta" → numbers for comparing; anything else is None.
pub fn parse_version(s: &str) -> Option<Vec<u64>> {
    let core = s.trim().trim_start_matches(['v', 'V']).split(['-', '+']).next()?;
    let v: Option<Vec<u64>> = core.split('.').map(|p| p.parse().ok()).collect();
    v.filter(|v| !v.is_empty() && v.len() <= 4)
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(mut a), Some(mut b)) => {
            let n = a.len().max(b.len());
            a.resize(n, 0);
            b.resize(n, 0);
            a > b
        }
        _ => false,
    }
}

/// Extracts version and page from the API answer. The page must be on github.com (the tray opens it).
fn parse_release(body: &str) -> Result<(String, String)> {
    let v: serde_json::Value = serde_json::from_str(body).context("Antwort ist kein JSON")?;
    let tag = v["tag_name"].as_str().context("tag_name fehlt")?;
    let url = v["html_url"].as_str().context("html_url fehlt")?;
    let version = tag.trim_start_matches(['v', 'V']).to_string();
    if parse_version(&version).is_none() {
        bail!("unbekanntes Versionsformat: {tag}");
    }
    if !url.starts_with("https://github.com/") || url.chars().any(|c| c.is_whitespace() || c == '"') {
        bail!("unerwartete Release-Adresse");
    }
    Ok((version, url.to_string()))
}

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// GET https://api.github.com{path}; returns status and body.
fn https_get(host: &str, path: &str) -> Result<(u32, String)> {
    use windows_sys::Win32::Networking::WinHttp::*;
    struct H(*mut core::ffi::c_void);
    impl Drop for H {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { WinHttpCloseHandle(self.0) };
            }
        }
    }
    unsafe {
        let agent = w(concat!("goxlr-bridge/", env!("CARGO_PKG_VERSION")));
        let session = H(WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, std::ptr::null(), std::ptr::null(), 0));
        if session.0.is_null() {
            bail!("WinHttpOpen fehlgeschlagen");
        }
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 10_000, 15_000);
        let conn = H(WinHttpConnect(session.0, w(host).as_ptr(), 443, 0));
        if conn.0.is_null() {
            bail!("Verbindung zu {host} fehlgeschlagen");
        }
        let req = H(WinHttpOpenRequest(conn.0, w("GET").as_ptr(), w(path).as_ptr(), std::ptr::null(), std::ptr::null(), std::ptr::null(), WINHTTP_FLAG_SECURE));
        if req.0.is_null() {
            bail!("Anfrage konnte nicht angelegt werden");
        }
        let headers = w("Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28");
        if WinHttpSendRequest(req.0, headers.as_ptr(), u32::MAX, std::ptr::null(), 0, 0, 0) == 0 || WinHttpReceiveResponse(req.0, std::ptr::null_mut()) == 0 {
            bail!("{host} nicht erreichbar (Fehler {})", std::io::Error::last_os_error().raw_os_error().unwrap_or(0));
        }
        let mut status = 0u32;
        let mut len = 4u32;
        WinHttpQueryHeaders(req.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, std::ptr::null(), (&mut status as *mut u32).cast(), &mut len, std::ptr::null_mut());
        let mut body = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            let mut read = 0u32;
            if WinHttpReadData(req.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut read) == 0 {
                bail!("Antwort abgebrochen");
            }
            if read == 0 {
                break;
            }
            body.extend_from_slice(&buf[..read as usize]);
            if body.len() > 1 << 20 {
                bail!("Antwort zu groß");
            }
        }
        Ok((status, String::from_utf8_lossy(&body).into_owned()))
    }
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// One check; updates `shared.update` and logs the outcome.
pub fn check_now(shared: &Shared) {
    let Some(repo) = repo() else {
        shared.update.lock_ok().error = Some("Kein GitHub-Repository eingetragen".into());
        return;
    };
    let result = https_get("api.github.com", &format!("/repos/{repo}/releases/latest")).and_then(|(status, body)| match status {
        200 => parse_release(&body).map(Some),
        // no published release yet (drafts do not count); a private repository also answers 404
        404 => Ok(None),
        403 | 429 => bail!("GitHub begrenzt gerade Anfragen (HTTP {status}), nächster Versuch später"),
        s => bail!("GitHub antwortet mit HTTP {s}"),
    });
    let notified = shared.config.read_ok().updates.notified.clone();
    let mut u = shared.update.lock_ok();
    u.checked_at = Some(now_secs());
    match result {
        Ok(found) => {
            u.error = None;
            u.available = found.as_ref().is_some_and(|(v, _)| is_newer(v, &u.current));
            if u.available {
                let (v, url) = found.clone().unwrap_or_default();
                if notified != v {
                    u.announce = Some((v.clone(), url));
                    drop(u);
                    shared.add_log(LogLevel::Info, format!("Neue Version {v} verfügbar (installiert: {})", env!("CARGO_PKG_VERSION")));
                    u = shared.update.lock_ok();
                }
            }
            (u.latest, u.url) = found.map_or((None, None), |(v, url)| (Some(v), Some(url)));
        }
        Err(e) => {
            u.error = Some(format!("{e:#}"));
        }
    }
}

const FIRST_DELAY: Duration = Duration::from_secs(90);
const EVERY: Duration = Duration::from_secs(24 * 3600);
const RETRY: Duration = Duration::from_secs(3 * 3600);

/// Background thread: first check shortly after start, then daily (after an error every 3 h).
pub fn run(shared: Arc<Shared>, wake: std::sync::mpsc::Receiver<()>) {
    {
        let mut u = shared.update.lock_ok();
        u.current = env!("CARGO_PKG_VERSION").into();
        u.repo = repo();
    }
    let mut wait = FIRST_DELAY;
    loop {
        // a message means "check now" (button on the System page or the switch turned on)
        match wake.recv_timeout(wait) {
            Ok(()) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
        }
        if !shared.config.read_ok().updates.check {
            wait = EVERY;
            continue;
        }
        check_now(&shared);
        wait = if shared.update.lock_ok().error.is_some() { RETRY } else { EVERY };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_numerically() {
        assert!(is_newer("0.2.0", "0.1.0"));
        assert!(is_newer("v0.10.0", "0.9.9"));
        assert!(is_newer("1.0", "0.99.99"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.1", "0.1.0"));
        assert!(!is_newer("0.0.9", "0.1.0"));
        assert!(!is_newer("nightly", "0.1.0"));
        assert!(is_newer("0.2.0-beta", "0.1.0"));
    }

    #[test]
    fn repository_url_becomes_owner_and_name() {
        assert_eq!(repo_from_url("https://github.com/someone/goxlr-bridge").as_deref(), Some("someone/goxlr-bridge"));
        assert_eq!(repo_from_url("https://github.com/someone/goxlr-bridge.git/").as_deref(), Some("someone/goxlr-bridge"));
        assert_eq!(repo_from_url(""), None);
        assert_eq!(repo_from_url("https://example.com/a/b"), None);
        assert_eq!(repo_from_url("https://github.com/a/b/c"), None);
        assert_eq!(repo_from_url("https://github.com/a/b?x=1"), None);
    }

    /// Real request (network): `cargo test live_github -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_github_latest_release() {
        let (status, body) = https_get("api.github.com", "/repos/GoXLR-on-Linux/goxlr-utility/releases/latest").unwrap();
        assert_eq!(status, 200, "{body}");
        let (version, url) = parse_release(&body).unwrap();
        println!("neueste: {version} {url}");
        let (status, _) = https_get("api.github.com", "/repos/GoXLR-on-Linux/gibt-es-nicht-xyz/releases/latest").unwrap();
        assert_eq!(status, 404);
    }

    #[test]
    fn release_answer_is_checked() {
        let ok = r#"{"tag_name":"v0.2.0","html_url":"https://github.com/someone/goxlr-bridge/releases/tag/v0.2.0","draft":false}"#;
        assert_eq!(parse_release(ok).unwrap(), ("0.2.0".into(), "https://github.com/someone/goxlr-bridge/releases/tag/v0.2.0".into()));
        assert!(parse_release(r#"{"tag_name":"v0.2.0","html_url":"https://evil.example/x"}"#).is_err());
        assert!(parse_release(r#"{"tag_name":"latest","html_url":"https://github.com/a/b"}"#).is_err());
        assert!(parse_release("nicht json").is_err());
    }
}
