//! Autostart via HKCU\...\Run. Prepared and switchable from the web UI; never enabled by itself.

use anyhow::{bail, Result};
use windows_sys::Win32::System::Registry::{RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ};

const KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const NAME: &str = "goxlr-bridge";

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

pub fn enabled() -> bool {
    let (key, name) = (w(KEY), w(NAME));
    let mut size = 0u32;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), std::ptr::null_mut(), &mut size) == 0 }
}

pub fn set(enable: bool) -> Result<()> {
    let (key, name) = (w(KEY), w(NAME));
    if enable {
        let exe = std::env::current_exe()?;
        let value = w(&format!("\"{}\" run", exe.display()));
        let rc = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, value.as_ptr().cast(), (value.len() * 2) as u32) };
        if rc != 0 {
            bail!("cannot write autostart entry (error {rc})");
        }
    } else {
        let rc = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) };
        if rc != 0 && rc != 2 {
            bail!("cannot remove autostart entry (error {rc})");
        }
    }
    Ok(())
}
