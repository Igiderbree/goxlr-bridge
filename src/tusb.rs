//! FFI layer for the TC-Helicon driver API DLL (`goxlr_audioapi_x64.dll`).
//!
//! Signatures follow the reference in goxlr-utility (MIT, (c) 2022-2024 Craig McLure,
//! Nathan Adams), see ARCHITEKTUR.md. The meaning of the fixed `1, 0` arguments and of the
//! trailing `out` buffer is verified at runtime by the `probe` command.

use anyhow::{anyhow, bail, Context, Result};
use libloading::Library;
use std::path::PathBuf;
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CLASSES_ROOT, RRF_RT_REG_SZ};

const CLSID_KEY: &str = "CLSID\\{024D0372-641F-4B7B-8140-F4DFE458C982}\\InprocServer32";
const FALLBACK_DLLS: [&str; 2] = [
    "C:\\Program Files\\TC-Helicon\\GoXLR_Audio_Driver\\x64\\goxlr_audioapi_x64.dll",
    "C:\\Program Files\\TC-Helicon\\GoXLR_Audio_Driver\\W10_x64\\goxlr_audioapi_x64.dll",
];

/// Size of the `out` buffer handed to the request functions (same as the reference).
pub const OUT_LEN: usize = 64;

type FnEnumerate = unsafe extern "C" fn() -> u32;
type FnCount = unsafe extern "C" fn() -> u32;
type FnOpen = unsafe extern "C" fn(u32, *mut u32) -> u32;
type FnClose = unsafe extern "C" fn(u32) -> u32;
type FnIdString = unsafe extern "C" fn(u32, *mut u16, u32) -> u32;
type FnProps = unsafe extern "C" fn(u32, *mut u8) -> u32;
type FnReqOut = unsafe extern "C" fn(u32, u32, u32, u32, u32, u16, u16, *const u8, *mut u8, u32) -> u32;
type FnReqIn = unsafe extern "C" fn(u32, u32, u32, u32, u32, u16, u16, *mut u8, *mut u8, u32) -> u32;
type FnStatus = unsafe extern "C" fn(u32) -> *const std::ffi::c_char;
type FnRegisterNotification = unsafe extern "C" fn(u32, u32, *mut std::ffi::c_void, u32) -> u32;
type FnReadNotification = unsafe extern "C" fn(u32, *const u32, *mut u8, u32, *mut u32) -> u32;

pub struct Api {
    _lib: Library,
    enumerate: FnEnumerate,
    count: FnCount,
    open: FnOpen,
    close: FnClose,
    id_string: FnIdString,
    props: FnProps,
    req_out: FnReqOut,
    req_in: FnReqIn,
    status_str: FnStatus,
    register_notification: FnRegisterNotification,
    read_notification: FnReadNotification,
}

#[derive(Debug, Clone)]
pub struct DeviceInfo {
    pub index: u32,
    pub instance_id: String,
    pub vendor_id: u16,
    pub product_id: u16,
}

fn locate_library() -> PathBuf {
    let key: Vec<u16> = CLSID_KEY.encode_utf16().chain(Some(0)).collect();
    let mut buf = [0u16; 520];
    let mut size = (buf.len() * 2) as u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_CLASSES_ROOT,
            key.as_ptr(),
            std::ptr::null(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if rc == 0 {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let p = PathBuf::from(String::from_utf16_lossy(&buf[..len]));
        if p.exists() {
            return p;
        }
    }
    // Registry lookup failed or points to a missing file: try the known install folders.
    FALLBACK_DLLS
        .iter()
        .map(PathBuf::from)
        .find(|p| p.exists())
        .unwrap_or_else(|| PathBuf::from(FALLBACK_DLLS[0]))
}

impl Api {
    pub fn load() -> Result<Self> {
        let path = locate_library();
        unsafe {
            let lib = Library::new(&path)
                .with_context(|| format!("driver DLL not loadable: {}", path.display()))?;
            macro_rules! sym {
                ($name:literal, $ty:ty) => {
                    *lib.get::<$ty>(concat!($name, "\0").as_bytes())
                        .with_context(|| concat!("missing export ", $name))?
                };
            }
            let api = Api {
                enumerate: sym!("TUSBAUDIO_EnumerateDevices", FnEnumerate),
                count: sym!("TUSBAUDIO_GetDeviceCount", FnCount),
                open: sym!("TUSBAUDIO_OpenDeviceByIndex", FnOpen),
                close: sym!("TUSBAUDIO_CloseDevice", FnClose),
                id_string: sym!("TUSBAUDIO_GetDeviceInstanceIdString", FnIdString),
                props: sym!("TUSBAUDIO_GetDeviceProperties", FnProps),
                req_out: sym!("TUSBAUDIO_ClassVendorRequestOut", FnReqOut),
                req_in: sym!("TUSBAUDIO_ClassVendorRequestIn", FnReqIn),
                status_str: sym!("TUSBAUDIO_StatusCodeStringA", FnStatus),
                register_notification: sym!("TUSBAUDIO_RegisterDeviceNotification", FnRegisterNotification),
                read_notification: sym!("TUSBAUDIO_ReadDeviceNotification", FnReadNotification),
                _lib: lib,
            };
            Ok(api)
        }
    }

    pub fn status_string(&self, code: u32) -> String {
        let p = unsafe { (self.status_str)(code) };
        if p.is_null() {
            return format!("status 0x{code:08X}");
        }
        let s = unsafe { std::ffi::CStr::from_ptr(p) }.to_string_lossy().into_owned();
        format!("{s} (0x{code:08X})")
    }

    fn check(&self, what: &str, code: u32) -> Result<()> {
        if code == 0 {
            Ok(())
        } else {
            Err(anyhow!("{what}: {}", self.status_string(code)))
        }
    }

    /// Enumerate all devices handled by the driver (opens and closes each one briefly).
    pub fn devices(&self) -> Result<Vec<DeviceInfo>> {
        self.check("EnumerateDevices", unsafe { (self.enumerate)() })?;
        let n = unsafe { (self.count)() };
        let mut out = Vec::new();
        for index in 0..n {
            let h = self.open_index(index)?;
            let r = (|| -> Result<DeviceInfo> {
                let (vendor_id, product_id) = h.properties()?;
                Ok(DeviceInfo { index, instance_id: h.instance_id()?, vendor_id, product_id })
            })();
            r.map(|d| out.push(d))?;
        }
        Ok(out)
    }

    pub fn open_index(&self, index: u32) -> Result<Handle<'_>> {
        let mut handle = 0u32;
        self.check("OpenDeviceByIndex", unsafe { (self.open)(index, &mut handle) })?;
        Ok(Handle { api: self, handle })
    }
}

pub struct Handle<'a> {
    api: &'a Api,
    handle: u32,
}

impl Handle<'_> {
    pub fn instance_id(&self) -> Result<String> {
        let mut buf = vec![0u16; 256];
        self.api.check("GetDeviceInstanceIdString", unsafe {
            (self.api.id_string)(self.handle, buf.as_mut_ptr(), buf.len() as u32)
        })?;
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Ok(String::from_utf16_lossy(&buf[..len]))
    }

    /// Returns (vendor_id, product_id). The struct is read from an oversized zeroed buffer
    /// because its full layout is not documented; only the first two i32 fields are used.
    pub fn properties(&self) -> Result<(u16, u16)> {
        let mut buf = vec![0u8; 4096];
        self.api.check("GetDeviceProperties", unsafe { (self.api.props)(self.handle, buf.as_mut_ptr()) })?;
        let vid = i32::from_le_bytes(buf[0..4].try_into().unwrap());
        let pid = i32::from_le_bytes(buf[4..8].try_into().unwrap());
        Ok((vid as u16, pid as u16))
    }

    /// The driver signals `event` for every notification of this device (all categories).
    pub fn register_notification(&self, event: *mut std::ffi::c_void) -> Result<()> {
        self.api.check("RegisterDeviceNotification", unsafe { (self.api.register_notification)(self.handle, u32::MAX, event, 0) })
    }

    /// The next queued notification; None once the driver reports the queue empty.
    pub fn read_notification<'b>(&self, buf: &'b mut [u8]) -> Option<&'b [u8]> {
        let reserved = 0u32; // the reference passes a pointer to 0, its meaning is not documented
        let mut len = 0u32;
        let rc = unsafe { (self.api.read_notification)(self.handle, &reserved, buf.as_mut_ptr(), buf.len() as u32, &mut len) };
        (rc == 0).then(|| &buf[..(len as usize).min(buf.len())])
    }

    /// Vendor request, device -> host, recipient interface. Returns the data and the raw
    /// `out` buffer (for verification of its meaning).
    pub fn read_response(&self, request: u8, value: u16, index: u16, len: usize) -> Result<(Vec<u8>, [u8; OUT_LEN])> {
        let len16: u16 = len.try_into().map_err(|_| anyhow!("length too large"))?;
        let mut data = vec![0u8; len];
        let mut out = [0u8; OUT_LEN];
        let rc = unsafe {
            (self.api.req_in)(
                self.handle, 1, 0, request as u32, value as u32, index, len16,
                data.as_mut_ptr(), out.as_mut_ptr(), OUT_LEN as u32,
            )
        };
        self.api.check("ClassVendorRequestIn", rc)?;
        // Per reference: first 4 bytes of `out` = number of bytes returned (to be verified).
        let got = u32::from_le_bytes(out[0..4].try_into().unwrap()) as usize;
        if got > len {
            bail!("driver reported {got} bytes for a {len} byte buffer");
        }
        data.truncate(got);
        Ok((data, out))
    }

    /// Vendor request, host -> device, recipient interface.
    pub fn send_request(&self, request: u8, value: u16, index: u16, data: &[u8]) -> Result<[u8; OUT_LEN]> {
        let len16: u16 = data.len().try_into().map_err(|_| anyhow!("body too large"))?;
        let mut out = [0u8; OUT_LEN];
        let rc = unsafe {
            (self.api.req_out)(
                self.handle, 1, 0, request as u32, value as u32, index, len16,
                data.as_ptr(), out.as_mut_ptr(), OUT_LEN as u32,
            )
        };
        self.api.check("ClassVendorRequestOut", rc)?;
        Ok(out)
    }
}

impl Drop for Handle<'_> {
    fn drop(&mut self) {
        unsafe { (self.api.close)(self.handle) };
    }
}
