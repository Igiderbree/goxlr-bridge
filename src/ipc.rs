//! Local named pipe. The `run` process owns the device and answers read-only queries;
//! `monitor`, `level` and `probe` ask it instead of opening the device themselves.
//!
//! Protocol: the client sends one command line, the server answers with text lines.
//!   status        one line: connection / configuration status
//!   info          firmware, serial, status and the latest control state
//!   watch         the control state line, then one line per change, until the client closes
//!   level [secs]  microphone level every 200 ms for `secs` seconds (default 10)
//!
//! Only the pipe's creator and administrators can write to it (default DACL); remote clients
//! are rejected. The first instance is created with FILE_FLAG_FIRST_PIPE_INSTANCE so another
//! process cannot squat on the name.

use crate::util::{LockExt};

use anyhow::{bail, Result};
use std::{
    io::{BufRead, BufReader, Write},
    ptr::{null, null_mut},
    sync::{Arc, Condvar, Mutex},
    time::{Duration, Instant},
};
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_PIPE_CONNECTED, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    FlushFileBuffers, ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};

pub const PIPE_NAME: &str = r"\\.\pipe\goxlr-bridge";

#[derive(Default, Clone)]
pub struct State {
    pub version: u64,
    pub status: String,
    pub firmware: String,
    pub serial: String,
    /// Latest control state (`ButtonState::describe`).
    pub controls: String,
    pub mic_level: Option<u16>,
}

pub struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    pub fn new() -> Arc<Self> {
        Arc::new(Shared { state: Mutex::new(State { status: "starting".into(), ..State::default() }), changed: Condvar::new() })
    }

    pub fn update(&self, f: impl FnOnce(&mut State)) {
        let mut s = self.state.lock_ok();
        f(&mut s);
        s.version += 1;
        self.changed.notify_all();
    }

    fn snapshot(&self) -> State {
        self.state.lock_ok().clone()
    }
}

struct SendHandle(HANDLE);
unsafe impl Send for SendHandle {}

fn create_instance(first: bool) -> Result<SendHandle> {
    let name: Vec<u16> = PIPE_NAME.encode_utf16().chain(Some(0)).collect();
    let mode = PIPE_ACCESS_DUPLEX | if first { FILE_FLAG_FIRST_PIPE_INSTANCE } else { 0 };
    let h = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            mode,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            4096,
            4096,
            0,
            null(),
        )
    };
    if h == INVALID_HANDLE_VALUE {
        bail!("cannot create pipe {PIPE_NAME} (error {}); is another run process active?", unsafe { GetLastError() });
    }
    Ok(SendHandle(h))
}

/// Creates the pipe and serves it on background threads.
pub fn serve(shared: Arc<Shared>) -> Result<()> {
    let mut pending = create_instance(true)?;
    std::thread::spawn(move || loop {
        let h = pending.0;
        let connected = unsafe { ConnectNamedPipe(h, null_mut()) } != 0 || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;
        let client = SendHandle(h);
        pending = match create_instance(false) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("ipc: {e:#}");
                unsafe { CloseHandle(client.0) };
                return;
            }
        };
        if connected {
            let shared = shared.clone();
            std::thread::spawn(move || handle(client, &shared));
        } else {
            unsafe { CloseHandle(client.0) };
        }
    });
    Ok(())
}

fn read_line(h: HANDLE) -> String {
    let mut buf = [0u8; 256];
    let mut n = 0u32;
    let ok = unsafe { ReadFile(h, buf.as_mut_ptr().cast(), buf.len() as u32, &mut n, null_mut()) };
    if ok == 0 {
        return String::new();
    }
    String::from_utf8_lossy(&buf[..n as usize]).lines().next().unwrap_or("").trim().to_string()
}

fn write_line(h: HANDLE, text: &str) -> bool {
    let data = format!("{text}\n");
    let mut written = 0u32;
    let ok = unsafe { WriteFile(h, data.as_ptr().cast(), data.len() as u32, &mut written, null_mut()) };
    ok != 0 && written as usize == data.len()
}

fn handle(client: SendHandle, shared: &Shared) {
    let h = client.0;
    let line = read_line(h);
    let mut parts = line.split_whitespace();
    match parts.next().unwrap_or("") {
        "status" => {
            write_line(h, &shared.snapshot().status);
        }
        "info" => {
            let s = shared.snapshot();
            write_line(h, &format!("status: {}", s.status));
            write_line(h, &format!("firmware: {}", s.firmware));
            write_line(h, &format!("serial: {}", s.serial));
            write_line(h, &format!("controls: {}", s.controls));
        }
        "watch" => watch(h, shared),
        "level" => {
            let secs: u64 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(10).min(600);
            let end = Instant::now() + Duration::from_secs(secs);
            while Instant::now() < end {
                if let Some(l) = shared.snapshot().mic_level {
                    if !write_line(h, &format!("mic level: {l}")) {
                        break;
                    }
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        }
        _ => {
            write_line(h, "error: unknown command (status, info, watch, level [secs])");
        }
    }
    unsafe {
        FlushFileBuffers(h);
        DisconnectNamedPipe(h);
        CloseHandle(h);
    }
}

fn watch(h: HANDLE, shared: &Shared) {
    let mut last = String::new();
    let mut guard = shared.state.lock_ok();
    loop {
        if guard.controls != last && !guard.controls.is_empty() {
            last = guard.controls.clone();
            let out = last.clone();
            drop(guard);
            if !write_line(h, &out) {
                return;
            }
            guard = shared.state.lock_ok();
        }
        guard = shared.changed.wait_timeout(guard, Duration::from_secs(2)).unwrap().0;
    }
}

/// Sends `command` to a running `run` process and prints its answer.
/// Returns Ok(false) if no `run` process is serving the pipe.
pub fn query(command: &str) -> Result<bool> {
    let mut file = None;
    for _ in 0..5 {
        match std::fs::OpenOptions::new().read(true).write(true).open(PIPE_NAME) {
            Ok(f) => {
                file = Some(f);
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(e) if e.raw_os_error() == Some(231) => std::thread::sleep(Duration::from_millis(100)), // pipe busy
            Err(e) => return Err(e.into()),
        }
    }
    let Some(mut file) = file else { bail!("pipe {PIPE_NAME} stays busy") };
    file.write_all(format!("{command}\n").as_bytes())?;
    file.flush()?;
    let mut out = std::io::stdout();
    for line in BufReader::new(file).lines() {
        let Ok(line) = line else { break };
        writeln!(out, "{line}")?;
        out.flush()?;
    }
    Ok(true)
}