//! Tray icon with status tooltip, "Weboberfläche öffnen" and "Beenden". Runs the main thread's
//! message loop; `run` returns only if the tray cannot be created (the process then keeps
//! serving headless).

use crate::util::{LockExt, RwLockExt};

use crate::app::Shared;
use anyhow::{bail, Result};
use std::sync::{atomic::Ordering, Arc, OnceLock};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIN_BALLOONUSERCLICK, NOTIFYICONDATAW};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::Win32::System::Power::{RegisterPowerSettingNotification, POWERBROADCAST_SETTING};
use windows_sys::Win32::System::RemoteDesktop::{WTSRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION};
use windows_sys::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
use crate::power::{self, PowerEvent};

const WM_TRAY: u32 = WM_APP + 1;
const ID_OPEN: usize = 1;
const ID_QUIT: usize = 2;
const ID_UPDATE: usize = 3;
const TIMER: usize = 1;

struct Ctx {
    shared: Arc<Shared>,
    port: u16,
}

static CTX: OnceLock<Ctx> = OnceLock::new();
static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// 16x16 slider glyph; the knob colour shows the link state (green both, amber one, grey none).
fn make_icon(state: u8) -> HICON {
    unsafe {
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = 16;
        bmi.bmiHeader.biHeight = -16;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB as u32;
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let color = CreateDIBSection(std::ptr::null_mut(), &bmi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        if color.is_null() || bits.is_null() {
            return std::ptr::null_mut();
        }
        let px = std::slice::from_raw_parts_mut(bits as *mut u32, 256);
        px.fill(0);
        let knob: u32 = match state {
            2 => 0xFF2EBD59,
            1 => 0xFFF2A900,
            _ => 0xFF8A8F98,
        };
        for (i, knob_y) in [(0usize, 9usize), (1, 4), (2, 7)] {
            let x = 2 + i * 5;
            for y in 1..15 {
                px[y * 16 + x] = 0xFFC8CCD2;
                px[y * 16 + x + 1] = 0xFFC8CCD2;
            }
            for dy in 0..3 {
                for dx in -1i32..3 {
                    let xx = (x as i32 + dx).clamp(0, 15) as usize;
                    px[(knob_y + dy) * 16 + xx] = knob;
                }
            }
        }
        let mask = CreateBitmap(16, 16, 1, 1, [0u8; 32].as_ptr().cast());
        let info = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&info);
        DeleteObject(color);
        DeleteObject(mask);
        icon
    }
}

fn tooltip_and_state(c: &Ctx) -> (String, u8) {
    let state = c.shared.link_state.load(Ordering::Relaxed);
    let snap: serde_json::Value = serde_json::from_str(&c.shared.snapshot.read_ok()).unwrap_or_default();
    let name = |v: &serde_json::Value| match v.as_str() {
        Some("connected") => "verbunden",
        Some("connecting") => "verbindet",
        _ => "getrennt",
    };
    let conn = &snap["data"]["connections"];
    let text = format!("goxlr-bridge\nGoXLR: {}\nWave Link: {}", name(&conn["goxlr"]), name(&conn["wavelink"]));
    (text, state)
}

fn set_tip(nid: &mut NOTIFYICONDATAW, text: &str) {
    let t: Vec<u16> = text.encode_utf16().take(127).collect();
    nid.szTip = [0; 128];
    nid.szTip[..t.len()].copy_from_slice(&t);
}

fn notify(hwnd: HWND, op: u32, icon: HICON, tip: &str) -> bool {
    unsafe {
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = icon;
        set_tip(&mut nid, tip);
        Shell_NotifyIconW(op, &nid) != 0
    }
}

fn copy_w<const N: usize>(dst: &mut [u16; N], text: &str) {
    let t: Vec<u16> = text.encode_utf16().take(N - 1).collect();
    *dst = [0; N];
    dst[..t.len()].copy_from_slice(&t);
}

/// Release page of the newest version, while one is available (tray menu and balloon click).
static UPDATE_URL: std::sync::Mutex<Option<(String, String)>> = std::sync::Mutex::new(None);

/// A newer version the tray has not announced yet: one Windows notification, then remembered in
/// the config (`updates.notified`) so it does not come back at every start.
fn announce_update(hwnd: HWND, c: &Ctx) {
    let (available, announce) = {
        let mut u = c.shared.update.lock_ok();
        let available = if u.available { u.latest.clone().zip(u.url.clone()) } else { None };
        (available, u.announce.take())
    };
    *UPDATE_URL.lock_ok() = available;
    let Some((version, _)) = announce else { return };
    unsafe {
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_INFO;
        nid.dwInfoFlags = NIIF_INFO;
        copy_w(&mut nid.szInfoTitle, &format!("GoXLR Bridge {version} ist verfügbar"));
        copy_w(&mut nid.szInfo, &format!("Installiert ist {}. Klicken öffnet die Download-Seite.", env!("CARGO_PKG_VERSION")));
        Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
    let mut cfg = c.shared.config.read_ok().clone();
    cfg.updates.notified = version;
    if c.shared.store.save(&cfg).is_ok() {
        *c.shared.config.write_ok() = cfg.clone();
        let _ = c.shared.tx.send(crate::adapters::Msg::SetConfig(Box::new(cfg)));
    }
}

fn open_url(url: &str) {
    if url.starts_with("https://github.com/") {
        unsafe { ShellExecuteW(std::ptr::null_mut(), w("open").as_ptr(), w(url).as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
    }
}

fn open_ui(port: u16) {
    let url = w(&format!("http://127.0.0.1:{port}/"));
    unsafe { ShellExecuteW(std::ptr::null_mut(), w("open").as_ptr(), url.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
}

fn show_menu(hwnd: HWND, c: &Ctx) {
    unsafe {
        let menu = CreatePopupMenu();
        let (tip, _) = tooltip_and_state(c);
        AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, w(&tip.replace('\n', " | ")).as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(menu, MF_STRING, ID_OPEN, w("Weboberfläche öffnen").as_ptr());
        if let Some((version, _)) = UPDATE_URL.lock_ok().as_ref() {
            AppendMenuW(menu, MF_STRING, ID_UPDATE, w(&format!("Version {version} herunterladen …")).as_ptr());
        }
        AppendMenuW(menu, MF_STRING, ID_QUIT, w("Beenden").as_ptr());
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        TrackPopupMenu(menu, TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, std::ptr::null());
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
    }
}

static LAST_STATE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(255);
static LAST_TIP: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

fn refresh(hwnd: HWND, force: bool) {
    let Some(c) = CTX.get() else { return };
    let (tip, state) = tooltip_and_state(c);
    let mut last = LAST_TIP.lock_ok();
    if force || LAST_STATE.swap(state, Ordering::Relaxed) != state || *last != tip {
        *last = tip.clone();
        let icon = make_icon(state);
        notify(hwnd, if force { NIM_ADD } else { NIM_MODIFY }, icon, &tip);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY => {
            if let Some(c) = CTX.get() {
                match (lparam & 0xFFFF) as u32 {
                    WM_LBUTTONUP => open_ui(c.port),
                    WM_RBUTTONUP => show_menu(hwnd, c),
                    NIN_BALLOONUSERCLICK => {
                        if let Some((_, url)) = UPDATE_URL.lock_ok().clone() {
                            open_url(&url);
                        }
                    }
                    _ => {}
                }
            }
            0
        }
        WM_TIMER => {
            refresh(hwnd, false);
            if let Some(c) = CTX.get() {
                announce_update(hwnd, c);
            }
            0
        }
        // ---- power and session events (power.rs): darkening goes first and returns quickly
        WM_POWERBROADCAST => {
            let ev = match wparam as u32 {
                PBT_APMSUSPEND => Some(PowerEvent::Suspend),
                // sent on every resume (PBT_APMRESUMESUSPEND only after a user action as well)
                PBT_APMRESUMEAUTOMATIC => Some(PowerEvent::Resume),
                PBT_POWERSETTINGCHANGE if lparam != 0 => {
                    let s = &*(lparam as *const POWERBROADCAST_SETTING);
                    let (g, want) = (&s.PowerSetting, &GUID_CONSOLE_DISPLAY_STATE);
                    let same = (g.data1, g.data2, g.data3, g.data4) == (want.data1, want.data2, want.data3, want.data4);
                    match (same, s.DataLength >= 1, s.Data[0]) {
                        (true, true, 0) => Some(PowerEvent::DisplayOff),
                        (true, true, 1) => Some(PowerEvent::DisplayOn),
                        _ => None, // 2 = dimmed: not off
                    }
                }
                _ => None,
            };
            if let (Some(ev), Some(c)) = (ev, CTX.get()) {
                power::handle(&c.shared, ev);
            }
            1
        }
        WM_QUERYENDSESSION => {
            // shutdown, restart or sign-out: dark now, while there is still time; never blocks it
            if let Some(c) = CTX.get() {
                power::handle(&c.shared, PowerEvent::EndSession);
            }
            1
        }
        WM_ENDSESSION => {
            if wparam != 0 {
                if let Some(c) = CTX.get() {
                    power::handle(&c.shared, PowerEvent::EndSession); // no-op when already dark
                    // then, if there is time left, the core undoes what the monitoring mode owns
                    let t0 = std::time::Instant::now();
                    let (ack, done) = std::sync::mpsc::channel();
                    let ok = c.shared.tx.send(crate::adapters::Msg::Shutdown(ack)).is_ok() && done.recv_timeout(std::time::Duration::from_millis(1500)).is_ok();
                    c.shared.add_log(crate::engine::LogLevel::Info, format!("Windows beendet die Sitzung: Aufräumen {} nach {} ms", if ok { "fertig" } else { "abgebrochen" }, t0.elapsed().as_millis()));
                }
            }
            0
        }
        WM_WTSSESSION_CHANGE => {
            let ev = match wparam as u32 {
                WTS_SESSION_LOCK => Some(PowerEvent::Lock),
                WTS_SESSION_UNLOCK => Some(PowerEvent::Unlock),
                _ => None,
            };
            if let (Some(ev), Some(c)) = (ev, CTX.get()) {
                power::handle(&c.shared, ev);
            }
            0
        }
        WM_COMMAND => {
            match wparam & 0xFFFF {
                ID_OPEN => {
                    if let Some(c) = CTX.get() {
                        open_ui(c.port);
                    }
                }
                ID_UPDATE => {
                    if let Some((_, url)) = UPDATE_URL.lock_ok().clone() {
                        open_url(&url);
                    }
                }
                ID_QUIT => {
                    if let Some(c) = CTX.get() {
                        // let the core undo the monitoring mode first (and log it)
                        let (ack, done) = std::sync::mpsc::channel();
                        if c.shared.tx.send(crate::adapters::Msg::Shutdown(ack)).is_ok() {
                            let _ = done.recv_timeout(std::time::Duration::from_secs(3));
                        }
                    }
                    notify(hwnd, NIM_DELETE, std::ptr::null_mut(), "");
                    PostQuitMessage(0);
                }
                _ => {}
            }
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        m if Some(&m) == TASKBAR_CREATED.get() => {
            LAST_STATE.store(255, Ordering::Relaxed);
            refresh(hwnd, true); // Explorer restarted: add the icon again
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Runs the tray on the calling thread until "Beenden", then exits the process.
pub fn run(shared: Arc<Shared>, port: u16) -> Result<()> {
    let _ = CTX.set(Ctx { shared, port });
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let class = w("GoxlrBridgeTray");
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class.as_ptr(),
        };
        if RegisterClassW(&wc) == 0 {
            bail!("tray: RegisterClassW failed");
        }
        let _ = TASKBAR_CREATED.set(RegisterWindowMessageW(w("TaskbarCreated").as_ptr()));
        let hwnd = CreateWindowExW(0, class.as_ptr(), w("goxlr-bridge").as_ptr(), 0, 0, 0, 0, 0, std::ptr::null_mut(), std::ptr::null_mut(), hinst, std::ptr::null());
        if hwnd.is_null() {
            bail!("tray: CreateWindowExW failed");
        }
        refresh(hwnd, true);
        SetTimer(hwnd, TIMER, 1000, None);
        // lock/unlock and display on/off reach this (hidden, top-level) window; standby and
        // end-of-session messages reach every top-level window anyway
        if WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) == 0 {
            if let Some(c) = CTX.get() {
                c.shared.add_log(crate::engine::LogLevel::Warn, "Bildschirmsperre wird nicht gemeldet (WTSRegisterSessionNotification fehlgeschlagen)".into());
            }
        }
        RegisterPowerSettingNotification(hwnd as _, &GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE);
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    std::process::exit(0);
}