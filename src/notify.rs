//! Driver notifications of the GoXLR: "a button or fader changed" without asking the device.
//!
//! Same way as goxlr-utility (MIT, `usb/src/device/tusb/tusbaudio.rs:413-561`): an own handle in an
//! own thread, a Windows event registered with the driver, a 6-byte message per event. `1,1,0`
//! means input changed (`:496-512`), `1,1,1` a response is waiting (`:484-494`).

use crate::tusb::Api;
use crate::util::LockExt;
use anyhow::{anyhow, Result};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Arc, Condvar, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

fn origin() -> Instant {
    static O: OnceLock<Instant> = OnceLock::new();
    *O.get_or_init(Instant::now)
}

/// What the listener saw.
#[derive(Default)]
pub struct State {
    /// First input change not yet taken (ns since `origin` + 1, 0 = none).
    input_ns: AtomicU64,
    pub inputs: AtomicU64,
    gate: Mutex<()>,
    wake: Condvar,
}

impl State {
    /// Called for "input changed".
    pub fn note_input(&self) {
        let now = origin().elapsed().as_nanos() as u64 + 1;
        let _ = self.input_ns.compare_exchange(0, now, Ordering::SeqCst, Ordering::SeqCst);
        self.inputs.fetch_add(1, Ordering::Relaxed);
        let _guard = self.gate.lock_ok();
        self.wake.notify_all();
    }

    /// Sleeps until an input change is waiting, at most `timeout`.
    pub fn wait_input(&self, timeout: Duration) {
        let guard = self.gate.lock_ok();
        let _ = self.wake.wait_timeout_while(guard, timeout, |_| self.input_ns.load(Ordering::SeqCst) == 0);
    }

    /// When the oldest unread input change was signalled, if any; the next one starts anew.
    pub fn take_input(&self) -> Option<Instant> {
        match self.input_ns.swap(0, Ordering::SeqCst) {
            0 => None,
            ns => Some(origin() + Duration::from_nanos(ns - 1)),
        }
    }
}

/// True for the message that says a button or fader changed.
pub fn is_input_changed(msg: &[u8]) -> bool {
    msg.len() == 6 && msg[0] == 1 && msg[1] == 1 && msg[2] == 0
}

/// The listener thread; stops by itself after the owner is gone.
pub struct Notifier {
    pub state: Arc<State>,
    stop: Arc<AtomicBool>,
}

impl Notifier {
    pub fn start(index: u32) -> Result<Notifier> {
        let state = Arc::new(State::default());
        let stop = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready) = mpsc::channel();
        let (s, st) = (state.clone(), stop.clone());
        std::thread::Builder::new().name("goxlr-notify".into()).spawn(move || listen(index, &s, &st, ready_tx))?;
        ready.recv_timeout(Duration::from_secs(2)).map_err(|_| anyhow!("keine Antwort vom Treiber"))?.map_err(|e: String| anyhow!(e))?;
        Ok(Notifier { state, stop })
    }
}

impl Drop for Notifier {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn listen(index: u32, state: &State, stop: &AtomicBool, ready: mpsc::Sender<Result<(), String>>) {
    crate::util::raise_thread_priority();
    let setup = (|| -> Result<_> {
        let api = Api::load()?;
        let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
        if event.is_null() {
            return Err(anyhow!("CreateEvent fehlgeschlagen"));
        }
        Ok((api, event))
    })();
    let (api, event) = match setup {
        Ok(v) => v,
        Err(e) => {
            let _ = ready.send(Err(format!("{e:#}")));
            return;
        }
    };
    let handle = match api.open_index(index).and_then(|h| h.register_notification(event).map(|()| h)) {
        Ok(h) => h,
        Err(e) => {
            let _ = ready.send(Err(format!("{e:#}")));
            unsafe { CloseHandle(event) };
            return;
        }
    };
    let _ = ready.send(Ok(()));
    let mut buf = [0u8; 1024];
    while !stop.load(Ordering::SeqCst) {
        if unsafe { WaitForSingleObject(event, 500) } != WAIT_OBJECT_0 {
            continue;
        }
        // the queue is read until the driver reports it empty
        while let Some(msg) = handle.read_notification(&mut buf) {
            if is_input_changed(msg) {
                state.note_input();
            }
        }
    }
    drop(handle);
    unsafe { CloseHandle(event) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_input_message_counts() {
        assert!(is_input_changed(&[1, 1, 0, 0, 0, 0]));
        assert!(!is_input_changed(&[1, 1, 1, 0, 0, 0]), "a waiting response");
        assert!(!is_input_changed(&[]), "the empty audio-end message");
        assert!(!is_input_changed(&[1, 1, 0]));
    }

    #[test]
    fn a_change_wakes_the_waiter_at_once() {
        let s = Arc::new(State::default());
        let s2 = s.clone();
        let t0 = Instant::now();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(5));
            s2.note_input();
        });
        s.wait_input(Duration::from_secs(5));
        assert!(t0.elapsed() < Duration::from_secs(2), "woken by the change, not by the timeout");
        assert!(s.take_input().is_some());
        let t0 = Instant::now();
        s.wait_input(Duration::from_millis(20));
        assert!(t0.elapsed() >= Duration::from_millis(15), "nothing waiting: the timeout counts");
    }

    #[test]
    fn the_first_unread_change_counts_until_it_is_taken() {
        let s = State::default();
        assert!(s.take_input().is_none());
        s.note_input();
        let first = origin().elapsed();
        std::thread::sleep(Duration::from_millis(3));
        s.note_input();
        let t = s.take_input().unwrap();
        assert!(t.duration_since(origin()) <= first, "the older stamp stays");
        assert!(s.take_input().is_none());
        assert_eq!(s.inputs.load(Ordering::Relaxed), 2);
    }
}
