//! Login, sessions and network settings of the optional LAN access, and the middleware of the
//! network listener. The rules themselves are in netsec.rs.

use crate::adapters::Msg;
use crate::api::{err, invalid, Principal};
use crate::app::Shared;
use crate::engine::LogLevel;
use crate::netsec::{self, Decision, LanRequest, Role};
use crate::util::{LockExt, RwLockExt};
use crate::{configstore, lan};
use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use axum::{
    extract::{ConnectInfo, Path, Request, State},
    http::{header, HeaderValue, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Extension, Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    net::{Ipv4Addr, SocketAddr},
    sync::Arc,
    time::{Duration, Instant},
};

type Api<T> = Result<T, (StatusCode, Json<Value>)>;

pub const MIN_PASSWORD: usize = 10;
const MAX_PASSWORD: usize = 200;

// ---------------------------------------------------------------- password hashing

pub fn hash_password(pw: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default().hash_password(pw.as_bytes(), &salt).map(|h| h.to_string()).map_err(|e| e.to_string())
}

pub fn verify_password(pw: &str, hash: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|h| Argon2::default().verify_password(pw.as_bytes(), &h).is_ok())
}

// ---------------------------------------------------------------- middleware

/// Headers for every response (local and network): no sniffing, no framing, no referrer, a strict CSP.
pub async fn security_headers(req: Request, next: Next) -> Response {
    let api = req.uri().path().starts_with("/api/");
    let mut resp = next.run(req).await;
    let h = resp.headers_mut();
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    h.insert("x-frame-options", HeaderValue::from_static("DENY"));
    h.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    h.insert(
        "content-security-policy",
        HeaderValue::from_static("default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self' ws: wss:; frame-ancestors 'none'; base-uri 'none'; form-action 'self'"),
    );
    if api {
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    resp
}

#[derive(Clone)]
pub struct LanState {
    pub st: Arc<Shared>,
    pub port: u16,
}

/// Every request on a network listener: Host, Origin, session, role, CSRF (see `netsec::decide_lan`).
pub async fn lan_guard(State(ls): State<LanState>, mut req: Request, next: Next) -> Response {
    let net = ls.st.config.read_ok().network.clone();
    if !net.enabled || net.password_hash.is_empty() {
        return err(StatusCode::SERVICE_UNAVAILABLE, "Netzwerkzugriff ist ausgeschaltet").into_response();
    }
    let names = lan::extra_names(&net);
    let ips: Vec<Ipv4Addr> = ls.st.lan.lock_ok().addresses.iter().map(|a| a.ip).collect();
    let (host, origin, csrf, cookie) = {
        let h = req.headers();
        let get = |n: &str| h.get(n).and_then(|v| v.to_str().ok()).map(str::to_owned);
        (get("host"), get("origin"), get("x-csrf-token"), get("cookie"))
    };
    let method = req.method().as_str().to_string();
    let path = req.uri().path().to_string();
    let idle = Duration::from_secs(net.session_hours as u64 * 3600);
    let session = cookie
        .as_deref()
        .and_then(|c| netsec::cookie_value(c, netsec::COOKIE_NAME))
        .and_then(|id| ls.st.sessions.lock_ok().get(id, Instant::now(), idle).map(|(r, c)| (id.to_string(), r, c)));
    let decision = netsec::decide_lan(
        &LanRequest { method: &method, path: &path, host: host.as_deref(), origin: origin.as_deref(), csrf: csrf.as_deref() },
        ls.port,
        &ips,
        &names,
        session.as_ref().map(|(i, r, c)| (i.as_str(), *r, c.as_str())),
    );
    match decision {
        Decision::Deny { status, error } => (StatusCode::from_u16(status).unwrap_or(StatusCode::FORBIDDEN), Json(json!({ "error": error }))).into_response(),
        Decision::Allow { .. } => {
            let principal = match session {
                Some((id, role, csrf)) => Principal::Lan { role, session: id, csrf },
                None => Principal::Anonymous,
            };
            req.extensions_mut().insert(principal);
            next.run(req).await
        }
    }
}

// ---------------------------------------------------------------- session endpoints

pub async fn session_get(Extension(p): Extension<Principal>) -> Json<Value> {
    Json(match p {
        Principal::Local => json!({ "authenticated": true, "role": "admin", "local": true, "csrf": "" }),
        Principal::Lan { role, csrf, .. } => json!({ "authenticated": true, "role": role, "local": false, "csrf": csrf }),
        Principal::Anonymous => json!({ "authenticated": false, "local": false }),
    })
}

#[derive(Deserialize)]
pub struct LoginBody {
    password: String,
}

pub async fn login(State(st): State<Arc<Shared>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, Extension(p): Extension<Principal>, Json(body): Json<LoginBody>) -> Response {
    if matches!(p, Principal::Local) {
        return Json(json!({ "ok": true, "local": true, "role": "admin" })).into_response();
    }
    let ip = peer.ip().to_string();
    if let Some(left) = st.login_guard.lock_ok().locked_for(&ip, Instant::now()) {
        let secs = left.as_secs() + 1;
        let mut r = (StatusCode::TOO_MANY_REQUESTS, Json(json!({ "error": "Zu viele Fehlversuche", "retry_after_seconds": secs }))).into_response();
        r.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from(secs));
        return r;
    }
    if body.password.is_empty() || body.password.len() > MAX_PASSWORD {
        return err(StatusCode::BAD_REQUEST, "Passwort fehlt oder ist zu lang").into_response();
    }
    let net = st.config.read_ok().network.clone();
    let pw = body.password;
    // both hashes are always checked so that the answer time does not tell which one exists
    let (admin_ok, viewer_ok) = tokio::task::spawn_blocking(move || (verify_password(&pw, &net.password_hash), !net.viewer_hash.is_empty() && verify_password(&pw, &net.viewer_hash)))
        .await
        .unwrap_or((false, false));
    let role = if admin_ok {
        Some(Role::Admin)
    } else if viewer_ok {
        Some(Role::Viewer)
    } else {
        None
    };
    let Some(role) = role else {
        st.login_guard.lock_ok().failure(&ip, Instant::now());
        st.add_log(LogLevel::Warn, format!("Netzwerkzugriff: fehlgeschlagene Anmeldung von {ip}"));
        tokio::time::sleep(Duration::from_millis(400)).await;
        return err(StatusCode::UNAUTHORIZED, "Passwort falsch").into_response();
    };
    st.login_guard.lock_ok().success(&ip);
    let net = st.config.read_ok().network.clone();
    let session = st.sessions.lock_ok().create(role, &ip, "", Instant::now());
    st.add_log(LogLevel::Info, format!("Netzwerkzugriff: Anmeldung von {ip} als {}", if role == Role::Admin { "Administrator" } else { "Nur-Ansicht" }));
    let mut r = Json(json!({ "ok": true, "role": role, "csrf": session.csrf })).into_response();
    r.headers_mut().insert(header::SET_COOKIE, HeaderValue::from_str(&netsec::session_cookie(&session.id, Duration::from_secs(net.session_hours as u64 * 3600))).unwrap());
    r
}

pub async fn logout(State(st): State<Arc<Shared>>, Extension(p): Extension<Principal>) -> Response {
    if let Principal::Lan { session, .. } = &p {
        st.sessions.lock_ok().revoke(session);
    }
    let mut r = Json(json!({ "ok": true })).into_response();
    r.headers_mut().insert(header::SET_COOKIE, HeaderValue::from_str(&netsec::clear_cookie()).unwrap());
    r
}

// ---------------------------------------------------------------- network settings (local only)

fn require_local(p: &Principal) -> Api<()> {
    if matches!(p, Principal::Local) {
        Ok(())
    } else {
        Err(err(StatusCode::FORBIDDEN, "nur lokal"))
    }
}

pub async fn network_get(State(st): State<Arc<Shared>>, Extension(p): Extension<Principal>) -> Api<Json<Value>> {
    require_local(&p)?;
    let net = st.config.read_ok().network.clone();
    let lan_status = st.lan.lock_ok().clone();
    let sessions = st.sessions.lock_ok().list(Instant::now());
    let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
    let mut urls: Vec<String> = lan_status.addresses.iter().map(|a| format!("http://{}:{}/", a.ip, net.port)).collect();
    if net.mdns {
        urls.push(format!("http://{}.local:{}/", net.mdns_name, net.port));
    }
    for h in &net.hosts {
        urls.push(format!("http://{h}:{}/", net.port));
    }
    Ok(Json(json!({
        "enabled": net.enabled,
        "port": net.port,
        "hosts": net.hosts,
        "mdns": net.mdns,
        "mdns_name": net.mdns_name,
        "session_hours": net.session_hours,
        "password_set": !net.password_hash.is_empty(),
        "viewer_password_set": !net.viewer_hash.is_empty(),
        "addresses": lan_status.addresses.iter().map(|a| json!({ "ip": a.ip, "adapter": a.adapter, "url": format!("http://{}:{}/", a.ip, net.port) })).collect::<Vec<_>>(),
        "listening": lan_status.listening,
        "errors": lan_status.errors,
        "mdns_active": lan_status.mdns_active,
        "urls": urls,
        "sessions": sessions,
        "firewall": lan::firewall_commands(&exe, net.port, net.mdns),
        "exe": exe,
    })))
}

#[derive(Deserialize)]
pub struct NetworkSettings {
    enabled: Option<bool>,
    port: Option<u16>,
    hosts: Option<Vec<String>>,
    mdns: Option<bool>,
    mdns_name: Option<String>,
    session_hours: Option<u32>,
}

fn save(st: &Shared, cfg: crate::model::Config) -> Api<()> {
    st.store.save(&cfg).map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")))?;
    // visible to the very next request (the core thread sets the same value a moment later)
    *st.config.write_ok() = cfg.clone();
    let _ = st.tx.send(Msg::SetConfig(Box::new(cfg)));
    Ok(())
}

pub async fn network_put(State(st): State<Arc<Shared>>, Extension(p): Extension<Principal>, Json(b): Json<NetworkSettings>) -> Api<Json<Value>> {
    require_local(&p)?;
    let mut cfg = st.config.read_ok().clone();
    let n = &mut cfg.network;
    if let Some(v) = b.enabled {
        n.enabled = v;
    }
    if let Some(v) = b.port {
        n.port = v;
    }
    if let Some(v) = b.hosts {
        n.hosts = v.into_iter().map(|h| h.trim().to_ascii_lowercase()).filter(|h| !h.is_empty()).collect();
    }
    if let Some(v) = b.mdns {
        n.mdns = v;
    }
    if let Some(v) = b.mdns_name {
        n.mdns_name = v.trim().to_ascii_lowercase();
    }
    if let Some(v) = b.session_hours {
        n.session_hours = v;
    }
    let errors = cfg.validate();
    if !errors.is_empty() {
        return Err(invalid(errors));
    }
    let was = st.config.read_ok().network.enabled;
    if was && !cfg.network.enabled {
        st.sessions.lock_ok().revoke_all();
    }
    save(&st, cfg)?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct PasswordBody {
    role: String,
    password: String,
}

pub async fn network_password(State(st): State<Arc<Shared>>, Extension(p): Extension<Principal>, Json(b): Json<PasswordBody>) -> Api<Json<Value>> {
    require_local(&p)?;
    let viewer = match b.role.as_str() {
        "admin" => false,
        "viewer" => true,
        _ => return Err(invalid(vec!["role muss admin oder viewer sein".into()])),
    };
    if b.password.chars().count() < MIN_PASSWORD || b.password.len() > MAX_PASSWORD {
        return Err(invalid(vec![format!("Das Passwort braucht mindestens {MIN_PASSWORD} Zeichen")]));
    }
    let mut cfg = st.config.read_ok().clone();
    if viewer && cfg.network.password_hash.is_empty() {
        return Err(invalid(vec!["Zuerst das Administrator-Passwort setzen".into()]));
    }
    // the two roles must not share a password, otherwise "view only" would be meaningless
    let other = if viewer { cfg.network.password_hash.clone() } else { cfg.network.viewer_hash.clone() };
    let pw = b.password.clone();
    let hashed = tokio::task::spawn_blocking(move || {
        if !other.is_empty() && verify_password(&pw, &other) {
            return Err("Administrator- und Nur-Ansicht-Passwort müssen verschieden sein".to_string());
        }
        hash_password(&pw)
    })
    .await
    .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| invalid(vec![e]))?;
    if viewer {
        cfg.network.viewer_hash = hashed;
    } else {
        cfg.network.password_hash = hashed;
    }
    save(&st, cfg)?;
    // sessions of that role must not survive a password change
    let role = if viewer { Role::Viewer } else { Role::Admin };
    st.sessions.lock_ok().revoke_role(role);
    st.add_log(LogLevel::Info, format!("Netzwerkzugriff: {}-Passwort wurde geändert, Sitzungen dieser Rolle beendet", if viewer { "Nur-Ansicht" } else { "Administrator" }));
    Ok(Json(json!({ "ok": true })))
}

pub async fn network_viewer_delete(State(st): State<Arc<Shared>>, Extension(p): Extension<Principal>) -> Api<Json<Value>> {
    require_local(&p)?;
    let mut cfg = st.config.read_ok().clone();
    cfg.network.viewer_hash.clear();
    save(&st, cfg)?;
    st.sessions.lock_ok().revoke_role(Role::Viewer);
    Ok(Json(json!({ "ok": true })))
}

pub async fn sessions_revoke_all(State(st): State<Arc<Shared>>, Extension(p): Extension<Principal>) -> Api<Json<Value>> {
    require_local(&p)?;
    let n = st.sessions.lock_ok().revoke_all();
    st.add_log(LogLevel::Info, format!("Netzwerkzugriff: {n} Sitzung(en) widerrufen"));
    Ok(Json(json!({ "ok": true, "revoked": n })))
}

pub async fn session_revoke(State(st): State<Arc<Shared>>, Extension(p): Extension<Principal>, Path(short): Path<String>) -> Api<Json<Value>> {
    require_local(&p)?;
    if st.sessions.lock_ok().revoke_short(&short) {
        st.add_log(LogLevel::Info, format!("Netzwerkzugriff: Sitzung {short} widerrufen"));
        Ok(Json(json!({ "ok": true })))
    } else {
        Err(err(StatusCode::NOT_FOUND, "Sitzung nicht gefunden"))
    }
}

/// Keeps `configstore` linked for the masked-config tests of this module.
#[allow(dead_code)]
fn _masked_marker() -> &'static str {
    configstore::MASK
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords_are_hashed_with_argon2_and_verify_only_for_the_right_one() {
        let h = hash_password("ein langes Passwort").unwrap();
        assert!(h.starts_with("$argon2"), "{h}");
        assert!(!h.contains("langes"), "the password is not in the hash");
        assert!(verify_password("ein langes Passwort", &h));
        assert!(!verify_password("ein langes Passwort ", &h));
        assert!(!verify_password("", &h));
        assert!(!verify_password("x", "not a hash"), "garbage in the config never lets anybody in");
        assert!(!verify_password("x", ""), "no password set means nobody gets in");
        assert_ne!(h, hash_password("ein langes Passwort").unwrap(), "every hash has its own salt");
    }
}
