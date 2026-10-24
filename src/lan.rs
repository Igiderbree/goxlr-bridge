//! Optional network access to the web UI: private-address detection, one listener per private
//! IPv4 address (never 0.0.0.0), optional mDNS name. The rules for who may do what are in netsec.rs
//! and api.rs; the Windows firewall is never touched (the UI shows the command instead).

use crate::app::Shared;
use crate::engine::LogLevel;
use crate::netsec;
use crate::util::{LockExt, RwLockExt};
use serde::Serialize;
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};
use windows_sys::Win32::Foundation::ERROR_BUFFER_OVERFLOW;
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AddrInfo {
    pub ip: Ipv4Addr,
    pub adapter: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct LanStatus {
    /// All private IPv4 addresses found (shown even while the access is off).
    pub addresses: Vec<AddrInfo>,
    /// Addresses (`ip:port`) the network listener is bound to right now.
    pub listening: Vec<String>,
    pub errors: Vec<String>,
    pub mdns_active: bool,
}

/// Private IPv4 addresses of adapters that are up (loopback, link-local and public ones are left out).
pub fn private_addresses() -> Vec<AddrInfo> {
    let mut size: u32 = 16 * 1024;
    let mut buf: Vec<u8>;
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    loop {
        buf = vec![0u8; size as usize];
        let rc = unsafe { GetAdaptersAddresses(AF_INET as u32, flags, std::ptr::null(), buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH, &mut size) };
        if rc == ERROR_BUFFER_OVERFLOW {
            continue;
        }
        if rc != 0 {
            return Vec::new();
        }
        break;
    }
    let mut out = Vec::new();
    let mut adapter = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
    while !adapter.is_null() {
        let a = unsafe { &*adapter };
        // OperStatus 1 = up, IfType 24 = software loopback
        if a.OperStatus == 1 && a.IfType != 24 {
            let name = if a.FriendlyName.is_null() {
                String::new()
            } else {
                let mut len = 0;
                while unsafe { *a.FriendlyName.add(len) } != 0 {
                    len += 1;
                }
                String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(a.FriendlyName, len) })
            };
            let mut u = a.FirstUnicastAddress;
            while !u.is_null() {
                let ua = unsafe { &*u };
                let sa = ua.Address.lpSockaddr;
                if !sa.is_null() && unsafe { (*sa).sa_family } == AF_INET {
                    let s_addr = unsafe { (*(sa as *const SOCKADDR_IN)).sin_addr.S_un.S_addr };
                    let ip = Ipv4Addr::from(u32::from_be(s_addr));
                    if netsec::is_private(ip) && !out.iter().any(|x: &AddrInfo| x.ip == ip) {
                        out.push(AddrInfo { ip, adapter: name.clone() });
                    }
                }
                u = ua.Next;
            }
        }
        adapter = a.Next;
    }
    out
}

/// PowerShell commands for the Windows firewall (shown in the UI, run by the user as administrator).
#[derive(Debug, Clone, Serialize)]
pub struct Firewall {
    pub enable: Vec<String>,
    pub disable: Vec<String>,
}

pub fn firewall_commands(exe: &str, port: u16, mdns: bool) -> Firewall {
    let tcp = "goxlr-bridge Weboberfläche (Privat)";
    let udp = "goxlr-bridge mDNS (Privat)";
    let mut enable = vec![format!("New-NetFirewallRule -DisplayName \"{tcp}\" -Direction Inbound -Action Allow -Protocol TCP -LocalPort {port} -Program \"{exe}\" -Profile Private")];
    let mut disable = vec![format!("Remove-NetFirewallRule -DisplayName \"{tcp}\"")];
    if mdns {
        enable.push(format!("New-NetFirewallRule -DisplayName \"{udp}\" -Direction Inbound -Action Allow -Protocol UDP -LocalPort 5353 -Program \"{exe}\" -Profile Private"));
        disable.push(format!("Remove-NetFirewallRule -DisplayName \"{udp}\""));
    }
    Firewall { enable, disable }
}

/// Names that the Host check accepts besides the own addresses.
pub fn extra_names(n: &crate::model::NetworkConfig) -> Vec<String> {
    let mut v = n.hosts.clone();
    if n.mdns {
        v.push(format!("{}.local", n.mdns_name));
    }
    v
}

struct Mdns {
    daemon: mdns_sd::ServiceDaemon,
    key: (String, u16, Vec<Ipv4Addr>),
}

/// Keeps the network listeners and the mDNS name in line with the configuration. Runs forever
/// inside the API runtime; re-checks the addresses every few seconds (network changes).
pub async fn manage(st: Arc<Shared>) {
    let mut running: HashMap<Ipv4Addr, tokio::task::JoinHandle<()>> = HashMap::new();
    let mut running_port = 0u16;
    let mut reported: Vec<String> = Vec::new();
    let mut mdns: Option<Mdns> = None;
    let mut was_enabled = false;
    loop {
        let net = st.config.read_ok().network.clone();
        let addrs = tokio::task::spawn_blocking(private_addresses).await.unwrap_or_default();
        let active = net.enabled && !net.password_hash.is_empty();
        let want: Vec<Ipv4Addr> = if active { addrs.iter().map(|a| a.ip).collect() } else { Vec::new() };

        if running_port != net.port || !active {
            for (_, h) in running.drain() {
                h.abort();
            }
            running_port = net.port;
        }
        running.retain(|ip, h| {
            let keep = want.contains(ip) && !h.is_finished();
            if !keep {
                h.abort();
            }
            keep
        });
        let mut errors = Vec::new();
        for ip in &want {
            if running.contains_key(ip) {
                continue;
            }
            let addr = SocketAddr::new(IpAddr::V4(*ip), net.port);
            match tokio::net::TcpListener::bind(addr).await {
                Ok(listener) => {
                    st.add_log(LogLevel::Info, format!("Netzwerkzugriff: Weboberfläche erreichbar unter http://{addr}/ (Anmeldung erforderlich)"));
                    let app = crate::api::lan_router(st.clone(), net.port);
                    let h = tokio::spawn(async move {
                        let _ = axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await;
                    });
                    running.insert(*ip, h);
                }
                Err(e) => errors.push(format!("{addr}: {e}")),
            }
        }
        for e in &errors {
            if !reported.contains(e) {
                st.add_log(LogLevel::Warn, format!("Netzwerkzugriff: Port nicht verfügbar ({e})"));
            }
        }
        reported = errors.clone();

        // mDNS: only while the access is on
        let ips: Vec<Ipv4Addr> = running.keys().copied().collect();
        let mut sorted = ips.clone();
        sorted.sort();
        let wanted_mdns = (net.mdns && active && !ips.is_empty()).then(|| (net.mdns_name.clone(), net.port, sorted));
        if mdns.as_ref().map(|m| &m.key) != wanted_mdns.as_ref() {
            if let Some(old) = mdns.take() {
                let _ = old.daemon.shutdown();
            }
            if let Some(key) = wanted_mdns {
                match start_mdns(&key.0, key.1, &key.2) {
                    Ok(daemon) => {
                        st.add_log(LogLevel::Info, format!("mDNS-Name {}.local ist aktiv", key.0));
                        mdns = Some(Mdns { daemon, key });
                    }
                    Err(e) => st.add_log(LogLevel::Warn, format!("mDNS konnte nicht gestartet werden: {e}")),
                }
            }
        }

        if was_enabled && !active {
            let n = st.sessions.lock_ok().revoke_all();
            st.add_log(LogLevel::Info, format!("Netzwerkzugriff ausgeschaltet, {n} Sitzung(en) beendet"));
        }
        was_enabled = active;

        {
            let mut s = st.lan.lock_ok();
            s.addresses = addrs;
            s.listening = running.keys().map(|ip| format!("{ip}:{}", net.port)).collect();
            s.errors = errors;
            s.mdns_active = mdns.is_some();
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
}

fn start_mdns(name: &str, port: u16, ips: &[Ipv4Addr]) -> Result<mdns_sd::ServiceDaemon, String> {
    let daemon = mdns_sd::ServiceDaemon::new().map_err(|e| e.to_string())?;
    let addrs: Vec<IpAddr> = ips.iter().map(|i| IpAddr::V4(*i)).collect();
    let info = mdns_sd::ServiceInfo::new("_http._tcp.local.", name, &format!("{name}.local."), &addrs[..], port, &[("path", "/")][..]).map_err(|e| e.to_string())?;
    daemon.register(info).map_err(|e| e.to_string())?;
    Ok(daemon)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firewall_commands_are_limited_to_private_networks_this_port_and_this_program() {
        let f = firewall_commands("C:\\Tools\\goxlr-bridge.exe", 47801, false);
        assert_eq!(f.enable.len(), 1);
        let c = &f.enable[0];
        assert!(c.contains("-Profile Private") && c.contains("-LocalPort 47801") && c.contains("-Program \"C:\\Tools\\goxlr-bridge.exe\"") && c.contains("-Direction Inbound"));
        assert!(!c.contains("Any") && !c.contains("-RemoteAddress Any"));
        assert!(f.disable[0].starts_with("Remove-NetFirewallRule"));
        let m = firewall_commands("x.exe", 47801, true);
        assert_eq!(m.enable.len(), 2);
        assert!(m.enable[1].contains("-Protocol UDP") && m.enable[1].contains("-LocalPort 5353") && m.enable[1].contains("-Profile Private"));
    }

    #[test]
    fn extra_names_include_the_mdns_name_only_when_enabled() {
        let mut n = crate::model::NetworkConfig { hosts: vec!["meinpc".into()], ..Default::default() };
        assert_eq!(extra_names(&n), vec!["meinpc".to_string()]);
        n.mdns = true;
        assert_eq!(extra_names(&n), vec!["meinpc".to_string(), "goxlr-bridge.local".to_string()]);
    }

    #[test]
    fn detection_returns_only_private_addresses() {
        for a in private_addresses() {
            assert!(netsec::is_private(a.ip), "{}", a.ip);
        }
    }
}
