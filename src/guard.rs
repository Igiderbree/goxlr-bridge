//! Single-instance lock and check for conflicting GoXLR software.

use anyhow::{bail, Result};
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::CreateMutexW;

/// Processes that talk to the device themselves. The driver's own tray panel
/// (GoXLRAudioCplApp.exe) is not in this list.
const CONFLICTING: &[&str] = &["goxlr app.exe", "goxlr.exe", "goxlr-daemon.exe", "goxlr-client.exe", "goxlr-utility.exe"];

pub struct InstanceLock(isize);

impl Drop for InstanceLock {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0 as _) };
    }
}

pub fn acquire() -> Result<InstanceLock> {
    let name: Vec<u16> = "Local\\goxlr-bridge-single-instance".encode_utf16().chain(Some(0)).collect();
    let h = unsafe { CreateMutexW(std::ptr::null(), 1, name.as_ptr()) };
    if h.is_null() {
        bail!("CreateMutexW failed (error {})", unsafe { GetLastError() });
    }
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe { CloseHandle(h) };
        bail!("another goxlr-bridge instance is already running");
    }
    Ok(InstanceLock(h as isize))
}

pub fn check_no_conflicts() -> Result<()> {
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE {
        bail!("process snapshot failed (error {})", unsafe { GetLastError() });
    }
    let mut found = Vec::new();
    let mut e: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    let mut ok = unsafe { Process32FirstW(snap, &mut e) } != 0;
    while ok {
        let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
        let name = String::from_utf16_lossy(&e.szExeFile[..len]).to_lowercase();
        if CONFLICTING.contains(&name.as_str()) {
            found.push(name);
        }
        ok = unsafe { Process32NextW(snap, &mut e) } != 0;
    }
    unsafe { CloseHandle(snap) };
    if found.is_empty() {
        Ok(())
    } else {
        bail!("close these programs first: {}", found.join(", "))
    }
}

/// Names of running processes that could talk to the GoXLR or Wave Link (for diagnostics).
pub fn related_processes() -> Vec<String> {
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE {
        return Vec::new();
    }
    let mut out: Vec<String> = Vec::new();
    let mut e: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    let mut ok = unsafe { Process32FirstW(snap, &mut e) } != 0;
    while ok {
        let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
        let name = String::from_utf16_lossy(&e.szExeFile[..len]);
        let l = name.to_lowercase();
        if ["goxlr", "tc-helicon", "tchelicon", "wavelink", "wave link", "elgato"].iter().any(|k| l.contains(k)) && !out.contains(&name) {
            out.push(name);
        }
        ok = unsafe { Process32NextW(snap, &mut e) } != 0;
    }
    unsafe { CloseHandle(snap) };
    out
}

/// Executable name of a process id (None if it is gone or cannot be read).
pub fn process_name(pid: u32) -> Option<String> {
    if pid == 0 {
        return Some("Windows-Systemklänge".into());
    }
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE {
        return None;
    }
    let mut found = None;
    let mut e: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    let mut ok = unsafe { Process32FirstW(snap, &mut e) } != 0;
    while ok {
        if e.th32ProcessID == pid {
            let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
            found = Some(String::from_utf16_lossy(&e.szExeFile[..len]));
            break;
        }
        ok = unsafe { Process32NextW(snap, &mut e) } != 0;
    }
    unsafe { CloseHandle(snap) };
    found
}