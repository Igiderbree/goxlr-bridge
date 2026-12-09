//! Security rules for the optional LAN access (pure and tested): which request needs which role,
//! the Host/Origin/CSRF checks, the login lockout and the session store.
//!
//! The local listener (127.0.0.1) is not covered here: it keeps its own rules in api.rs
//! (token / same-origin) and never asks for a login.

use crate::util;
use std::{
    collections::{HashMap, VecDeque},
    net::Ipv4Addr,
    time::{Duration, Instant, SystemTime},
};

// ---------------------------------------------------------------- roles and access classes

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Everything except what is local-only.
    Admin,
    /// Status and faders may be seen, nothing can be changed.
    Viewer,
}

/// What a request needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    /// Static UI files, `GET /api/session`, `POST /api/login`.
    Public,
    /// Any logged-in session (viewer or admin).
    View,
    /// Admin session.
    Admin,
    /// Only the local listener (127.0.0.1): hardware experiments, backups, autostart, network
    /// settings, the Stream Deck token.
    LocalOnly,
}

/// Default deny: anything not listed here is local-only.
pub fn classify(method: &str, path: &str) -> Need {
    if !path.starts_with("/api/") {
        return Need::Public; // the UI itself (HTML, JS, CSS): contains nothing secret
    }
    let get = method.eq_ignore_ascii_case("GET");
    match (get, path) {
        (true, "/api/session") => Need::Public,
        (false, "/api/login") => Need::Public,
        (false, "/api/logout" | "/api/target/state") => Need::View,
        (true, "/api/state" | "/api/matrix" | "/api/groups" | "/api/actions" | "/api/logs" | "/api/version" | "/api/config" | "/api/belegung" | "/api/ws") => Need::View,
        (true, "/api/config/export") => Need::Admin,
        (false, "/api/actions") => Need::Admin,
        (false, "/api/led/test" | "/api/lighting/test") => Need::Admin,
        _ if !get && matches!(method, "PUT" | "POST" | "DELETE") && matches!(path, "/api/config" | "/api/device/apply") => Need::Admin,
        _ => Need::LocalOnly,
    }
}

// ---------------------------------------------------------------- Host / Origin / CSRF

fn normalise(h: &str) -> String {
    h.trim().to_ascii_lowercase()
}

/// Allowed `Host` values on the LAN listener: one of the bridge's own private addresses, a
/// configured name or the mDNS name, always with the LAN port. Anything else is refused, which
/// is what stops DNS rebinding (a foreign site resolving to this address keeps its own Host).
pub fn lan_host_allowed(host: &str, port: u16, ips: &[Ipv4Addr], names: &[String]) -> bool {
    let h = normalise(host);
    let Some((name, p)) = h.rsplit_once(':') else { return false };
    if p.parse::<u16>().ok() != Some(port) {
        return false;
    }
    if let Ok(ip) = name.parse::<Ipv4Addr>() {
        return ips.contains(&ip);
    }
    names.iter().any(|n| normalise(n) == name)
}

/// The browser's `Origin` of a same-site request is exactly `http://<Host>`.
pub fn origin_matches_host(origin: &str, host: &str) -> bool {
    normalise(origin) == format!("http://{}", normalise(host))
}

/// Constant-time comparison of two secrets.
pub fn ct_eq(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub fn cookie_value<'a>(header: &'a str, name: &str) -> Option<&'a str> {
    header.split(';').filter_map(|kv| kv.trim().split_once('=')).find(|(k, _)| *k == name).map(|(_, v)| v)
}

pub const COOKIE_NAME: &str = "gxb_session";

pub fn session_cookie(id: &str, max_age: Duration) -> String {
    // Secure cannot be set: the LAN listener speaks plain HTTP (stated in the UI and in DECISIONS)
    format!("{COOKIE_NAME}={id}; HttpOnly; SameSite=Strict; Path=/; Max-Age={}", max_age.as_secs())
}

pub fn clear_cookie() -> String {
    format!("{COOKIE_NAME}=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Let it through; `session` is the id of the session, if any.
    Allow { session: Option<String>, role: Option<Role> },
    Deny { status: u16, error: &'static str },
}

pub struct LanRequest<'a> {
    pub method: &'a str,
    pub path: &'a str,
    pub host: Option<&'a str>,
    pub origin: Option<&'a str>,
    pub csrf: Option<&'a str>,
}

/// The decision for a request on the LAN listener. `session` = (id, role, csrf token) of the
/// session named by the cookie, if it exists and is valid.
pub fn decide_lan(r: &LanRequest, port: u16, ips: &[Ipv4Addr], names: &[String], session: Option<(&str, Role, &str)>) -> Decision {
    let deny = |status, error| Decision::Deny { status, error };
    let Some(host) = r.host else { return deny(403, "Host fehlt") };
    if !lan_host_allowed(host, port, ips, names) {
        return deny(403, "Host nicht erlaubt");
    }
    let need = classify(r.method, r.path);
    let state_changing = !r.method.eq_ignore_ascii_case("GET");
    let websocket = r.path == "/api/ws";
    // a cross-site page must never drive the bridge: browsers always send Origin on writes and websockets
    if (state_changing && r.path.starts_with("/api/")) || websocket {
        match r.origin {
            Some(o) if origin_matches_host(o, host) => {}
            _ => return deny(403, "Origin nicht erlaubt"),
        }
    }
    if need == Need::Public {
        return Decision::Allow { session: None, role: None };
    }
    let Some((id, role, csrf)) = session else { return deny(401, "login") };
    match need {
        Need::LocalOnly => return deny(403, "nur lokal"),
        Need::Admin if role != Role::Admin => return deny(403, "nur mit Administrator-Anmeldung"),
        _ => {}
    }
    if state_changing && !r.csrf.is_some_and(|t| ct_eq(t, csrf)) {
        return deny(403, "CSRF-Token fehlt oder ist falsch");
    }
    Decision::Allow { session: Some(id.to_string()), role: Some(role) }
}

// ---------------------------------------------------------------- login lockout

const WINDOW: Duration = Duration::from_secs(600);
const MAX_FAILS_PER_IP: usize = 5;
const LOCK_PER_IP: Duration = Duration::from_secs(900);
const MAX_FAILS_TOTAL: usize = 40;
const LOCK_TOTAL: Duration = Duration::from_secs(300);

/// Counts failed logins per source address and overall; locks after too many.
#[derive(Default)]
pub struct LoginGuard {
    fails: HashMap<String, VecDeque<Instant>>,
    locked: HashMap<String, Instant>,
    all: VecDeque<Instant>,
    global_lock: Option<Instant>,
}

impl LoginGuard {
    /// Remaining lock time for `ip`, if locked (per address or globally).
    pub fn locked_for(&mut self, ip: &str, now: Instant) -> Option<Duration> {
        self.locked.retain(|_, until| *until > now);
        if self.global_lock.is_some_and(|u| u <= now) {
            self.global_lock = None;
        }
        let a = self.locked.get(ip).map(|u| *u - now);
        let g = self.global_lock.map(|u| u - now);
        a.max(g)
    }

    pub fn failure(&mut self, ip: &str, now: Instant) {
        let q = self.fails.entry(ip.to_string()).or_default();
        q.push_back(now);
        while q.front().is_some_and(|t| now.duration_since(*t) > WINDOW) {
            q.pop_front();
        }
        if q.len() >= MAX_FAILS_PER_IP {
            self.locked.insert(ip.to_string(), now + LOCK_PER_IP);
            q.clear();
        }
        self.all.push_back(now);
        while self.all.front().is_some_and(|t| now.duration_since(*t) > WINDOW) {
            self.all.pop_front();
        }
        if self.all.len() >= MAX_FAILS_TOTAL {
            self.global_lock = Some(now + LOCK_TOTAL);
            self.all.clear();
        }
    }

    pub fn success(&mut self, ip: &str) {
        self.fails.remove(ip);
    }
}

// ---------------------------------------------------------------- sessions

pub const SESSION_ABSOLUTE: Duration = Duration::from_secs(7 * 24 * 3600);

#[derive(Debug, Clone)]
pub struct Session {
    pub id: String,
    pub role: Role,
    pub csrf: String,
    pub created: Instant,
    pub last_seen: Instant,
    pub created_iso: String,
    pub ip: String,
    pub agent: String,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct SessionInfo {
    /// First 8 characters of the id: enough to revoke, useless to hijack.
    pub short: String,
    pub role: Role,
    pub created: String,
    pub idle_seconds: u64,
    pub ip: String,
    pub agent: String,
}

#[derive(Default)]
pub struct SessionStore {
    sessions: HashMap<String, Session>,
}

impl SessionStore {
    pub fn create(&mut self, role: Role, ip: &str, agent: &str, now: Instant) -> Session {
        let s = Session {
            id: format!("{}{}", util::random_token(), util::random_token()),
            role,
            csrf: util::random_token(),
            created: now,
            last_seen: now,
            created_iso: util::iso(SystemTime::now()),
            ip: ip.to_string(),
            agent: agent.chars().take(120).collect(),
        };
        self.sessions.insert(s.id.clone(), s.clone());
        s
    }

    /// The session for a cookie value if it is still valid; touches `last_seen`.
    pub fn get(&mut self, id: &str, now: Instant, idle: Duration) -> Option<(Role, String)> {
        let expired = match self.sessions.get(id) {
            None => return None,
            Some(s) => now.duration_since(s.last_seen) > idle || now.duration_since(s.created) > SESSION_ABSOLUTE,
        };
        if expired {
            self.sessions.remove(id);
            return None;
        }
        let s = self.sessions.get_mut(id)?;
        s.last_seen = now;
        Some((s.role, s.csrf.clone()))
    }

    pub fn revoke(&mut self, id: &str) -> bool {
        self.sessions.remove(id).is_some()
    }

    pub fn revoke_short(&mut self, short: &str) -> bool {
        if short.len() < 8 {
            return false;
        }
        let ids: Vec<String> = self.sessions.keys().filter(|k| k.starts_with(short)).cloned().collect();
        if ids.len() != 1 {
            return false;
        }
        self.sessions.remove(&ids[0]).is_some()
    }

    /// Ends every session of a role (after its password changed or was removed).
    pub fn revoke_role(&mut self, role: Role) -> usize {
        let before = self.sessions.len();
        self.sessions.retain(|_, s| s.role != role);
        before - self.sessions.len()
    }

    pub fn revoke_all(&mut self) -> usize {
        let n = self.sessions.len();
        self.sessions.clear();
        n
    }

    pub fn list(&self, now: Instant) -> Vec<SessionInfo> {
        let mut v: Vec<&Session> = self.sessions.values().collect();
        v.sort_by_key(|s| s.created);
        v.iter()
            .map(|s| SessionInfo {
                short: s.id.chars().take(8).collect(),
                role: s.role,
                created: s.created_iso.clone(),
                idle_seconds: now.duration_since(s.last_seen).as_secs(),
                ip: s.ip.clone(),
                agent: s.agent.clone(),
            })
            .collect()
    }
}

// ---------------------------------------------------------------- addresses

/// Private IPv4 ranges (RFC 1918). Link-local and loopback are deliberately not included.
pub fn is_private(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 10 || (o[0] == 172 && (16..=31).contains(&o[1])) || (o[0] == 192 && o[1] == 168)
}

/// A mDNS / host name: lower-case letters, digits and hyphens, 1..=40 characters, no leading or
/// trailing hyphen.
pub fn valid_label(s: &str) -> bool {
    !s.is_empty() && s.len() <= 40 && !s.starts_with('-') && !s.ends_with('-') && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// A configured extra host: a DNS name (labels separated by dots) or an IPv4 address.
pub fn valid_host(s: &str) -> bool {
    if s.parse::<Ipv4Addr>().is_ok() {
        return true;
    }
    !s.is_empty() && s.len() <= 100 && s.split('.').all(|l| valid_label(&l.to_ascii_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PORT: u16 = 47801;
    fn ips() -> Vec<Ipv4Addr> {
        vec!["192.168.1.20".parse().unwrap()]
    }
    fn names() -> Vec<String> {
        vec!["goxlr-bridge.local".into(), "MeinPC".into()]
    }
    fn req<'a>(method: &'a str, path: &'a str) -> LanRequest<'a> {
        LanRequest { method, path, host: Some("192.168.1.20:47801"), origin: None, csrf: None }
    }
    fn admin() -> Option<(&'static str, Role, &'static str)> {
        Some(("sid", Role::Admin, "tok"))
    }
    fn viewer() -> Option<(&'static str, Role, &'static str)> {
        Some(("sid", Role::Viewer, "tok"))
    }
    fn decide(r: &LanRequest, s: Option<(&str, Role, &str)>) -> Decision {
        decide_lan(r, PORT, &ips(), &names(), s)
    }
    fn denied(d: &Decision) -> Option<u16> {
        if let Decision::Deny { status, .. } = d { Some(*status) } else { None }
    }

    #[test]
    fn host_header_must_be_an_own_address_or_a_configured_name_with_the_lan_port() {
        assert!(lan_host_allowed("192.168.1.20:47801", PORT, &ips(), &names()));
        assert!(lan_host_allowed("goxlr-bridge.local:47801", PORT, &ips(), &names()));
        assert!(lan_host_allowed("MEINPC:47801", PORT, &ips(), &names()), "names compare case-insensitively");
        assert!(!lan_host_allowed("evil.example:47801", PORT, &ips(), &names()), "DNS rebinding: a foreign name");
        assert!(!lan_host_allowed("192.168.1.99:47801", PORT, &ips(), &names()), "an address that is not ours");
        assert!(!lan_host_allowed("192.168.1.20:80", PORT, &ips(), &names()), "wrong port");
        assert!(!lan_host_allowed("192.168.1.20", PORT, &ips(), &names()), "no port");
        assert!(!lan_host_allowed("localhost:47801", PORT, &ips(), &names()), "localhost belongs to the local listener");
        assert!(!lan_host_allowed("", PORT, &ips(), &names()));
        assert_eq!(denied(&decide(&LanRequest { host: Some("evil.example:47801"), ..req("GET", "/") }, admin())), Some(403));
        assert_eq!(denied(&decide(&LanRequest { host: None, ..req("GET", "/") }, admin())), Some(403));
    }

    #[test]
    fn the_ui_files_and_the_login_are_public_everything_else_needs_a_session() {
        assert!(matches!(decide(&req("GET", "/"), None), Decision::Allow { .. }));
        assert!(matches!(decide(&req("GET", "/assets/app.js"), None), Decision::Allow { .. }));
        assert!(matches!(decide(&req("GET", "/api/session"), None), Decision::Allow { .. }));
        let login = LanRequest { origin: Some("http://192.168.1.20:47801"), ..req("POST", "/api/login") };
        assert!(matches!(decide(&login, None), Decision::Allow { .. }));
        for p in ["/api/state", "/api/config", "/api/groups", "/api/matrix", "/api/logs"] {
            assert_eq!(denied(&decide(&req("GET", p), None)), Some(401), "{p}");
        }
        assert!(matches!(decide(&req("GET", "/api/state"), viewer()), Decision::Allow { .. }));
    }

    #[test]
    fn a_login_from_a_foreign_page_is_refused_too() {
        let evil = LanRequest { origin: Some("http://evil.example"), ..req("POST", "/api/login") };
        assert_eq!(denied(&decide(&evil, None)), Some(403));
        let none = req("POST", "/api/login");
        assert_eq!(denied(&decide(&none, None)), Some(403), "browsers always send Origin on a POST");
    }

    #[test]
    fn writes_need_origin_and_csrf_token() {
        let good = LanRequest { origin: Some("http://192.168.1.20:47801"), csrf: Some("tok"), ..req("POST", "/api/actions") };
        assert!(matches!(decide(&good, admin()), Decision::Allow { .. }));
        let no_token = LanRequest { csrf: None, ..LanRequest { origin: Some("http://192.168.1.20:47801"), ..req("POST", "/api/actions") } };
        assert_eq!(denied(&decide(&no_token, admin())), Some(403));
        let wrong_token = LanRequest { csrf: Some("other"), ..LanRequest { origin: Some("http://192.168.1.20:47801"), ..req("PUT", "/api/config") } };
        assert_eq!(denied(&decide(&wrong_token, admin())), Some(403));
        let foreign_origin = LanRequest { origin: Some("http://evil.example"), csrf: Some("tok"), ..req("POST", "/api/actions") };
        assert_eq!(denied(&decide(&foreign_origin, admin())), Some(403), "even with a valid token");
        let no_origin = LanRequest { csrf: Some("tok"), ..req("POST", "/api/actions") };
        assert_eq!(denied(&decide(&no_origin, admin())), Some(403));
        let same_but_other_host = LanRequest { origin: Some("http://goxlr-bridge.local:47801"), csrf: Some("tok"), ..req("POST", "/api/actions") };
        assert_eq!(denied(&decide(&same_but_other_host, admin())), Some(403), "Origin must equal the Host of this very request");
    }

    #[test]
    fn the_websocket_needs_a_matching_origin() {
        let ws = LanRequest { origin: Some("http://192.168.1.20:47801"), ..req("GET", "/api/ws") };
        assert!(matches!(decide(&ws, viewer()), Decision::Allow { .. }));
        assert_eq!(denied(&decide(&LanRequest { origin: Some("http://evil.example"), ..req("GET", "/api/ws") }, admin())), Some(403));
        assert_eq!(denied(&decide(&req("GET", "/api/ws"), admin())), Some(403));
    }

    #[test]
    fn the_viewer_may_look_but_not_touch() {
        let post = |p| LanRequest { origin: Some("http://192.168.1.20:47801"), csrf: Some("tok"), ..req("POST", p) };
        for p in ["/api/actions", "/api/device/apply", "/api/led/test"] {
            assert_eq!(denied(&decide(&post(p), viewer())), Some(403), "{p}");
            assert!(matches!(decide(&post(p), admin()), Decision::Allow { .. }), "{p} for the admin");
        }
        let put = LanRequest { origin: Some("http://192.168.1.20:47801"), csrf: Some("tok"), ..req("PUT", "/api/config") };
        assert_eq!(denied(&decide(&put, viewer())), Some(403));
        assert_eq!(denied(&decide(&req("GET", "/api/config/export"), viewer())), Some(403));
        assert!(matches!(decide(&LanRequest { origin: Some("http://192.168.1.20:47801"), csrf: Some("tok"), ..req("POST", "/api/logout") }, viewer()), Decision::Allow { .. }));
    }

    #[test]
    fn hardware_experiments_backups_network_settings_and_the_stream_deck_token_stay_local() {
        let origin = Some("http://192.168.1.20:47801");
        for (m, p) in [
            ("GET", "/api/streamdeck"),
            ("GET", "/api/streamdeck/plugin"),
            ("POST", "/api/led/probe"),
            ("POST", "/api/levelsim/test"),
            ("GET", "/api/levelsim"),
            ("GET", "/api/backups"),
            ("POST", "/api/backups/config-20261024-031500.json/restore"),
            ("POST", "/api/system/autostart"),
            ("GET", "/api/system"),
            ("GET", "/api/update"),
            ("POST", "/api/update"),
            ("GET", "/api/network"),
            ("PUT", "/api/network"),
            ("POST", "/api/network/password"),
            ("DELETE", "/api/network/sessions"),
            ("GET", "/api/never-heard-of-it"),
        ] {
            let r = LanRequest { origin, csrf: Some("tok"), ..req(m, p) };
            assert_eq!(denied(&decide(&r, admin())), Some(403), "{m} {p} must not work from the network, not even as admin");
        }
    }

    #[test]
    fn classification_is_default_deny() {
        assert_eq!(classify("GET", "/api/unknown"), Need::LocalOnly);
        assert_eq!(classify("DELETE", "/api/config"), Need::Admin, "same path, write method: admin, and still CSRF-protected");
        assert_eq!(classify("GET", "/index.html"), Need::Public);
    }

    #[test]
    fn five_wrong_passwords_lock_the_address_not_the_others() {
        let mut g = LoginGuard::default();
        let t = Instant::now();
        for i in 0..4 {
            g.failure("1.2.3.4", t + Duration::from_secs(i));
            assert!(g.locked_for("1.2.3.4", t + Duration::from_secs(i)).is_none(), "attempt {i}");
        }
        g.failure("1.2.3.4", t + Duration::from_secs(5));
        let left = g.locked_for("1.2.3.4", t + Duration::from_secs(6)).expect("locked");
        assert!(left > Duration::from_secs(800) && left <= LOCK_PER_IP);
        assert!(g.locked_for("5.6.7.8", t + Duration::from_secs(6)).is_none(), "other addresses are fine");
        assert!(g.locked_for("1.2.3.4", t + LOCK_PER_IP + Duration::from_secs(10)).is_none(), "the lock ends");
    }

    #[test]
    fn old_failures_expire_and_a_success_clears_the_count() {
        let mut g = LoginGuard::default();
        let t = Instant::now();
        for i in 0..4 {
            g.failure("a", t + Duration::from_secs(i));
        }
        g.failure("a", t + WINDOW + Duration::from_secs(60)); // the first four are older than the window
        assert!(g.locked_for("a", t + WINDOW + Duration::from_secs(61)).is_none());
        for i in 0..4 {
            g.failure("b", t + Duration::from_secs(i));
        }
        g.success("b");
        g.failure("b", t + Duration::from_secs(10));
        assert!(g.locked_for("b", t + Duration::from_secs(11)).is_none(), "success reset the counter");
    }

    #[test]
    fn many_addresses_together_trigger_the_global_lock() {
        let mut g = LoginGuard::default();
        let t = Instant::now();
        for i in 0..MAX_FAILS_TOTAL {
            g.failure(&format!("10.0.0.{i}"), t + Duration::from_millis(i as u64));
        }
        assert!(g.locked_for("10.9.9.9", t + Duration::from_secs(1)).is_some(), "a distributed guess is stopped for everybody");
        assert!(g.locked_for("10.9.9.9", t + LOCK_TOTAL + Duration::from_secs(5)).is_none());
    }

    #[test]
    fn sessions_expire_idle_and_absolute_and_can_be_revoked() {
        let mut s = SessionStore::default();
        let t = Instant::now();
        let a = s.create(Role::Admin, "192.168.1.5", "Firefox", t);
        assert_eq!(a.id.len(), 64, "256 bit");
        assert_ne!(a.csrf, a.id);
        let idle = Duration::from_secs(3600);
        assert_eq!(s.get(&a.id, t + Duration::from_secs(10), idle).map(|(r, _)| r), Some(Role::Admin));
        assert!(s.get(&a.id, t + Duration::from_secs(10) + idle + Duration::from_secs(1), idle).is_none(), "idle timeout");
        let b = s.create(Role::Viewer, "192.168.1.6", "Safari", t);
        let mut now = t;
        for _ in 0..300 {
            now += Duration::from_secs(3000);
            if s.get(&b.id, now, idle).is_none() {
                break;
            }
        }
        assert!(s.get(&b.id, now, idle).is_none(), "absolute lifetime ends even for an active session");
        let c = s.create(Role::Admin, "1.1.1.1", "x", t);
        assert!(s.revoke(&c.id));
        assert!(s.get(&c.id, t, idle).is_none());
        assert!(!s.revoke("nope"));
        assert!(s.get("", t, idle).is_none());
    }

    #[test]
    fn revoking_by_short_id_needs_a_unique_match() {
        let mut s = SessionStore::default();
        let t = Instant::now();
        let a = s.create(Role::Admin, "1.1.1.1", "x", t);
        let b = s.create(Role::Viewer, "2.2.2.2", "y", t);
        let list = s.list(t);
        assert_eq!(list.len(), 2);
        assert!(list.iter().all(|i| i.short.len() == 8));
        assert!(!s.revoke_short("abc"), "too short");
        assert!(s.revoke_short(&a.id[..8]));
        assert_eq!(s.list(t).len(), 1);
        assert_eq!(s.revoke_all(), 1);
        assert!(s.get(&b.id, t, Duration::from_secs(10)).is_none());
    }

    #[test]
    fn the_session_list_never_exposes_a_usable_id() {
        let mut s = SessionStore::default();
        let a = s.create(Role::Admin, "1.1.1.1", &"x".repeat(500), Instant::now());
        let json = serde_json::to_string(&s.list(Instant::now())).unwrap();
        assert!(!json.contains(&a.id) && !json.contains(&a.csrf));
        assert!(a.agent.len() <= 120, "a long user agent is truncated");
    }

    #[test]
    fn cookie_helpers() {
        assert_eq!(cookie_value("a=1; gxb_session=abc; b=2", COOKIE_NAME), Some("abc"));
        assert_eq!(cookie_value("a=1", COOKIE_NAME), None);
        let c = session_cookie("abc", Duration::from_secs(60));
        assert!(c.contains("HttpOnly") && c.contains("SameSite=Strict") && c.contains("Path=/") && c.contains("Max-Age=60"));
        assert!(clear_cookie().contains("Max-Age=0"));
        assert!(ct_eq("same", "same") && !ct_eq("same", "diff") && !ct_eq("a", "ab"));
    }

    #[test]
    fn addresses_and_names() {
        for ip in ["10.1.2.3", "172.16.0.1", "172.31.255.1", "192.168.0.1"] {
            assert!(is_private(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["8.8.8.8", "172.32.0.1", "172.15.0.1", "169.254.1.1", "127.0.0.1", "192.169.0.1", "100.64.0.1"] {
            assert!(!is_private(ip.parse().unwrap()), "{ip}");
        }
        assert!(valid_label("goxlr-bridge") && !valid_label("-x") && !valid_label("x-") && !valid_label("Gross") && !valid_label("") && !valid_label("a b"));
        assert!(valid_host("meinpc.fritz.box") && valid_host("192.168.1.5") && !valid_host("evil/..") && !valid_host("a..b") && !valid_host(""));
    }
}
