//! WASAPI output for the level simulation: endpoint discovery, safety queries (default devices,
//! foreign audio sessions, peak) and a low-latency tone player.
//!
//! Everything here is deliberately conservative: the tone is a low sine whose amplitude is capped
//! (`MAX_AMPLITUDE`) so that a mistake (a channel routed to the headphones) is a quiet hum, not a blast.

use anyhow::{anyhow, bail, Context, Result};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc, Arc,
    },
    thread::JoinHandle,
    time::Duration,
};
use windows::{
    core::Interface,
    Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Foundation::CloseHandle,
        Media::Audio::{Endpoints::IAudioMeterInformation, *},
        System::{
            Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, StructuredStorage::PropVariantClear, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ},
            Threading::{CreateEventW, WaitForSingleObject},
        },
    },
};

/// Hard ceiling of the simulated signal (about -12 dBFS). Nothing can ask for more.
pub const MAX_AMPLITUDE: f32 = 0.25;

/// The four Windows playback devices whose GoXLR channels carry the replacement signal.
pub const CHANNEL_LABELS: [&str; 4] = ["Game", "Chat", "Music", "Sample"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub id: String,
    pub name: String,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub pid: u32,
    pub active: bool,
}

fn com_init() {
    // S_FALSE (already initialised) is fine; a mismatching apartment model is not our problem here
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
}

fn enumerator() -> Result<IMMDeviceEnumerator> {
    com_init();
    Ok(unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? })
}

fn device_id(d: &IMMDevice) -> Result<String> {
    unsafe {
        let p = d.GetId()?;
        let s = p.to_string()?;
        CoTaskMemFree(Some(p.0 as _));
        Ok(s)
    }
}

fn friendly_name(d: &IMMDevice) -> Result<String> {
    unsafe {
        let store = d.OpenPropertyStore(STGM_READ)?;
        let mut pv = store.GetValue(&PKEY_Device_FriendlyName)?;
        // VT_LPWSTR: the friendly name is a wide string
        let s = pv.to_string();
        let _ = PropVariantClear(&mut pv);
        Ok(s)
    }
}

/// All playback endpoints (any state; `active` marks the usable ones).
pub fn render_endpoints() -> Result<Vec<Endpoint>> {
    let e = enumerator()?;
    unsafe {
        let col = e.EnumAudioEndpoints(eRender, DEVICE_STATE(DEVICE_STATEMASK_ALL))?;
        let mut out = Vec::new();
        for i in 0..col.GetCount()? {
            let d = col.Item(i)?;
            out.push(Endpoint { id: device_id(&d)?, name: friendly_name(&d).unwrap_or_default(), active: d.GetState()? == DEVICE_STATE_ACTIVE });
        }
        Ok(out)
    }
}

/// Picks the active "<Game|Chat|Music|Sample> (... GoXLR)" endpoints. Pure, so it can be tested.
pub fn pick_channel_endpoints(all: &[Endpoint]) -> Result<[Endpoint; 4]> {
    let mut picked: Vec<Endpoint> = Vec::new();
    for label in CHANNEL_LABELS {
        let found = all.iter().find(|e| {
            let n = e.name.to_lowercase();
            e.active && n.starts_with(&format!("{} (", label.to_lowercase())) && n.contains("goxlr")
        });
        match found {
            Some(e) => picked.push(e.clone()),
            None => bail!("Windows-Wiedergabegerät `{label} (… GoXLR)` nicht gefunden oder nicht aktiv"),
        }
    }
    picked.try_into().map_err(|_| anyhow!("internal: four endpoints expected"))
}

/// Ids of the current default playback devices for console, multimedia and communications.
pub fn default_render_ids() -> Result<Vec<(&'static str, String)>> {
    let e = enumerator()?;
    let mut out = Vec::new();
    for (name, role) in [("Standard", eConsole), ("Multimedia", eMultimedia), ("Kommunikation", eCommunications)] {
        if let Ok(d) = unsafe { e.GetDefaultAudioEndpoint(eRender, role) } {
            out.push((name, device_id(&d)?));
        }
    }
    Ok(out)
}

fn open(id: &str) -> Result<IMMDevice> {
    let e = enumerator()?;
    let wide: Vec<u16> = id.encode_utf16().chain(Some(0)).collect();
    Ok(unsafe { e.GetDevice(windows::core::PCWSTR(wide.as_ptr()))? })
}

/// Audio sessions on an endpoint that do not belong to this process.
pub fn foreign_sessions(endpoint_id: &str) -> Result<Vec<Session>> {
    let d = open(endpoint_id)?;
    let own = std::process::id();
    unsafe {
        let mgr: IAudioSessionManager2 = d.Activate(CLSCTX_ALL, None)?;
        let list = mgr.GetSessionEnumerator()?;
        let mut out = Vec::new();
        for i in 0..list.GetCount()? {
            let ctl = list.GetSession(i)?;
            let ctl2: IAudioSessionControl2 = ctl.cast()?;
            let pid = ctl2.GetProcessId().unwrap_or(0);
            if pid == own {
                continue;
            }
            out.push(Session { pid, active: ctl.GetState()? == AudioSessionStateActive });
        }
        Ok(out)
    }
}

/// Peak (0..1) of everything rendered to the endpoint right now.
pub fn peak(endpoint_id: &str) -> Result<f32> {
    let d = open(endpoint_id)?;
    unsafe {
        let m: IAudioMeterInformation = d.Activate(CLSCTX_ALL, None)?;
        Ok(m.GetPeakValue()?)
    }
}

// ---------------------------------------------------------------- tone generator (pure)

/// Sine with a smoothed amplitude (no clicks when the level jumps).
pub struct Tone {
    phase: f32,
    step: f32,
    amp: f32,
    smooth: f32,
}

impl Tone {
    pub fn new(freq_hz: f32, sample_rate: f32) -> Tone {
        Tone { phase: 0.0, step: std::f32::consts::TAU * freq_hz / sample_rate, amp: 0.0, smooth: 1.0 - (-1.0 / (0.008 * sample_rate)).exp() }
    }

    /// Next sample for the requested amplitude (clamped to `MAX_AMPLITUDE`).
    pub fn next(&mut self, target: f32) -> f32 {
        let t = target.clamp(0.0, MAX_AMPLITUDE);
        self.amp += (t - self.amp) * self.smooth;
        let s = self.amp * self.phase.sin();
        self.phase += self.step;
        if self.phase > std::f32::consts::TAU {
            self.phase -= std::f32::consts::TAU;
        }
        s
    }
}

// ---------------------------------------------------------------- player

/// Plays the tone to one endpoint on its own thread. Dropping or `stop()` fades out and closes.
pub struct Player {
    pub name: String,
    stop: Arc<AtomicBool>,
    target: Arc<AtomicU32>,
    handle: Option<JoinHandle<Result<()>>>,
}

impl Player {
    pub fn start(endpoint: &Endpoint, freq_hz: f32) -> Result<Player> {
        let stop = Arc::new(AtomicBool::new(false));
        let target = Arc::new(AtomicU32::new(0f32.to_bits()));
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
        let (id, s, t) = (endpoint.id.clone(), stop.clone(), target.clone());
        let handle = std::thread::Builder::new().name(format!("tone {}", endpoint.name)).spawn(move || {
            let r = run_stream(&id, freq_hz, &s, &t, &ready_tx);
            if let Err(e) = &r {
                let _ = ready_tx.send(Err(format!("{e:#}")));
            }
            r
        })?;
        match ready_rx.recv_timeout(Duration::from_secs(4)) {
            Ok(Ok(())) => Ok(Player { name: endpoint.name.clone(), stop, target, handle: Some(handle) }),
            Ok(Err(e)) => bail!("{}: {e}", endpoint.name),
            Err(_) => {
                stop.store(true, Ordering::Relaxed);
                bail!("{}: Audiostrom startet nicht", endpoint.name)
            }
        }
    }

    /// Amplitude 0..1 (clamped to `MAX_AMPLITUDE`); takes effect within a few milliseconds.
    pub fn set_amplitude(&self, a: f32) {
        self.target.store(a.clamp(0.0, MAX_AMPLITUDE).to_bits(), Ordering::Relaxed);
    }

    pub fn stop(mut self) -> Result<()> {
        self.shutdown()
    }

    fn shutdown(&mut self) -> Result<()> {
        self.target.store(0f32.to_bits(), Ordering::Relaxed);
        self.stop.store(true, Ordering::Relaxed);
        match self.handle.take() {
            Some(h) => h.join().map_err(|_| anyhow!("tone thread panicked"))?,
            None => Ok(()),
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

fn run_stream(id: &str, freq: f32, stop: &AtomicBool, target: &AtomicU32, ready: &mpsc::Sender<Result<(), String>>) -> Result<()> {
    com_init();
    let dev = open(id)?;
    unsafe {
        let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
        let fmt = client.GetMixFormat()?;
        let channels = std::ptr::addr_of!((*fmt).nChannels).read_unaligned() as usize;
        let rate = std::ptr::addr_of!((*fmt).nSamplesPerSec).read_unaligned() as f32;
        let bits = std::ptr::addr_of!((*fmt).wBitsPerSample).read_unaligned();
        if channels == 0 || !(bits == 32 || bits == 16) {
            CoTaskMemFree(Some(fmt as _));
            bail!("Mix-Format wird nicht unterstützt ({channels} Kanäle, {bits} Bit)");
        }
        let mut default_period = 0i64;
        client.GetDevicePeriod(Some(&mut default_period), None)?;
        let init = client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, default_period.max(100_000), 0, fmt, None);
        CoTaskMemFree(Some(fmt as _));
        init.context("Audiostrom konnte nicht geöffnet werden")?;
        let event = CreateEventW(None, false, false, None)?;
        client.SetEventHandle(event)?;
        let buffer_frames = client.GetBufferSize()?;
        let render: IAudioRenderClient = client.GetService()?;
        let mut tone = Tone::new(freq, rate);
        // start with a silent buffer, then run
        let first = render.GetBuffer(buffer_frames)?;
        std::ptr::write_bytes(first, 0, buffer_frames as usize * channels * (bits as usize / 8));
        render.ReleaseBuffer(buffer_frames, 0)?;
        client.Start()?;
        let _ = ready.send(Ok(()));
        while !stop.load(Ordering::Relaxed) {
            WaitForSingleObject(event, 100);
            let pad = client.GetCurrentPadding()?;
            let frames = buffer_frames.saturating_sub(pad);
            if frames == 0 {
                continue;
            }
            let ptr = render.GetBuffer(frames)?;
            let amp = f32::from_bits(target.load(Ordering::Relaxed));
            for f in 0..frames as usize {
                let s = tone.next(amp);
                for ch in 0..channels {
                    let at = f * channels + ch;
                    if bits == 32 {
                        (ptr as *mut f32).add(at).write_unaligned(s);
                    } else {
                        (ptr as *mut i16).add(at).write_unaligned((s * i16::MAX as f32) as i16);
                    }
                }
            }
            render.ReleaseBuffer(frames, 0)?;
        }
        // fade to silence before closing
        std::thread::sleep(Duration::from_millis(30));
        client.Stop()?;
        let _ = CloseHandle(event);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ep(name: &str, active: bool) -> Endpoint {
        Endpoint { id: format!("id-{name}-{active}"), name: name.into(), active }
    }

    #[test]
    fn picks_the_active_goxlr_channel_endpoints_only() {
        let all = vec![
            ep("Chat (TC-HELICON GoXLR)", false),
            ep("Chat (2- TC-HELICON GoXLR)", true),
            ep("Music (Elgato Virtual Audio)", true),
            ep("Music (2- TC-HELICON GoXLR)", true),
            ep("Game (2- TC-HELICON GoXLR)", true),
            ep("Sample (2- TC-HELICON GoXLR)", true),
            ep("System (2- TC-HELICON GoXLR)", true),
        ];
        let p = pick_channel_endpoints(&all).unwrap();
        let names: Vec<&str> = p.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Game (2- TC-HELICON GoXLR)", "Chat (2- TC-HELICON GoXLR)", "Music (2- TC-HELICON GoXLR)", "Sample (2- TC-HELICON GoXLR)"]);
        assert!(p.iter().all(|e| e.active), "inactive duplicates never win");
    }

    #[test]
    fn a_missing_endpoint_is_an_error_naming_it() {
        let all = vec![ep("Game (2- TC-HELICON GoXLR)", true), ep("Chat (2- TC-HELICON GoXLR)", true), ep("Music (2- TC-HELICON GoXLR)", true)];
        let e = pick_channel_endpoints(&all).unwrap_err().to_string();
        assert!(e.contains("Sample"), "{e}");
        assert!(pick_channel_endpoints(&[ep("Game (TC-HELICON GoXLR)", false)]).is_err());
    }

    #[test]
    fn the_tone_is_a_capped_smooth_sine() {
        let mut t = Tone::new(60.0, 48_000.0);
        // a request above the ceiling is clamped
        let peak = (0..48_000).map(|_| t.next(5.0).abs()).fold(0.0f32, f32::max);
        assert!(peak <= MAX_AMPLITUDE + 1e-6, "peak {peak}");
        assert!(peak > MAX_AMPLITUDE * 0.95, "reaches the requested level, got {peak}");
        // silence stays silent
        let mut s = Tone::new(60.0, 48_000.0);
        assert!((0..1000).all(|_| s.next(0.0) == 0.0));
        // a jump is smoothed: the first samples after a step are far below the target
        let mut j = Tone::new(500.0, 48_000.0);
        let first: f32 = (0..48).map(|_| j.next(0.2).abs()).fold(0.0, f32::max);
        assert!(first < 0.08, "no click, got {first}");
    }
}
