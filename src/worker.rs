//! Background 4 ms DualSense / DualSense Edge HID polling thread so USB/BT I/O never stalls
//! the game's render or physics loop, with automatic home-thread timer fallback when `CreateThread`
//! is unavailable.

#![cfg_attr(not(all(target_os = "windows", target_arch = "x86_64")), allow(dead_code))]

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, AtomicUsize, Ordering::*};

use crate::dualsense_hid::{self, ControllerSnapshot};

const POLL_CONNECTED_MS: u32 = 4;
const POLL_SEARCH_MS: u32 = 100;
const RECONNECT_EVERY_POLLS: u32 = 20;

struct TryCell<T> {
    busy: AtomicBool,
    v: UnsafeCell<T>,
}
unsafe impl<T> Sync for TryCell<T> {}

impl<T> TryCell<T> {
    const fn new(v: T) -> Self {
        Self { busy: AtomicBool::new(false), v: UnsafeCell::new(v) }
    }
    fn try_with<R>(&self, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        if self.busy.swap(true, Acquire) {
            return None;
        }
        let r = f(unsafe { &mut *self.v.get() });
        self.busy.store(false, Release);
        Some(r)
    }
    fn with_spin<R>(&self, mut f: impl FnMut(&mut T) -> R) -> Option<R> {
        for _ in 0..512 {
            if let Some(r) = self.try_with(|v| f(v)) {
                return Some(r);
            }
            core::hint::spin_loop();
        }
        None
    }
}

static SNAPSHOT: TryCell<ControllerSnapshot> = TryCell::new(ControllerSnapshot {
    connected: false,
    vid: 0,
    pid: 0,
    name: alloc::string::String::new(),
    transport: dualsense_hid::Transport::Unknown,
    reports: 0,
    parsed: dualsense_hid::ParsedReport {
        transport: dualsense_hid::Transport::Unknown,
        is_edge: false,
        report_id: 0,
        report_len: 0,
        buttons0: 0,
        buttons1: 0,
        buttons2: 0,
        dpad_up: false,
        dpad_down: false,
        dpad_left: false,
        dpad_right: false,
        square: false,
        cross: false,
        circle: false,
        triangle: false,
        l1: false,
        r1: false,
        l2: false,
        r2: false,
        create: false,
        options: false,
        l3: false,
        r3: false,
        ps_home: false,
        touchpad_click: false,
        mic_mute: false,
        fn_left: false,
        fn_right: false,
        paddle_left: false,
        paddle_right: false,
        fingers: [dualsense_hid::TouchFinger { active: false, id: 0, x: 0, y: 0 }; 2],
        has_touchpad: false,
    },
    raw_head: alloc::vec::Vec::new(),
    note: alloc::string::String::new(),
});

static RESCAN_REQ: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);
/// 0 = not started, 1 = running, 2 = failed.
static THREAD_STATE: AtomicU8 = AtomicU8::new(0);
static THREAD_HANDLE: AtomicUsize = AtomicUsize::new(0);
static POLL_COUNT: AtomicU32 = AtomicU32::new(0);

#[cfg(feature = "test-hook")]
static SYNTH_SNAP: TryCell<Option<ControllerSnapshot>> = TryCell::new(None);

#[cfg(feature = "test-hook")]
pub fn set_synthetic_snapshot(snap: Option<ControllerSnapshot>) {
    SYNTH_SNAP.with_spin(|s| *s = snap.clone());
}

pub fn request_rescan() {
    RESCAN_REQ.store(true, Release);
}

pub fn latest_snapshot() -> ControllerSnapshot {
    #[cfg(feature = "test-hook")]
    {
        if let Some(Some(s)) = SYNTH_SNAP.with_spin(|v| v.clone()) {
            return s;
        }
    }
    SNAPSHOT.with_spin(|s| s.clone()).unwrap_or_default()
}

pub fn thread_running() -> bool {
    THREAD_STATE.load(Acquire) == 1
}

#[cfg(feature = "test-hook")]
pub fn poll_count() -> u32 {
    POLL_COUNT.load(Relaxed)
}

pub fn poll_once(idle_ticks: &mut u32) -> bool {
    if RESCAN_REQ.swap(false, AcqRel) {
        let found = dualsense_hid::rescan();
        viper::log!("dualsense-edge-mapper: USB/BT rescan complete (found={found})");
        *idle_ticks = 0;
    }
    let try_reconnect = *idle_ticks == 0;
    let snap = dualsense_hid::poll(try_reconnect);
    let connected = snap.connected;
    if connected {
        *idle_ticks = 0;
    } else {
        *idle_ticks = (*idle_ticks + 1) % RECONNECT_EVERY_POLLS;
    }
    SNAPSHOT.try_with(|s| *s = snap);
    POLL_COUNT.fetch_add(1, Relaxed);
    connected
}

static FALLBACK_IDLE: AtomicU32 = AtomicU32::new(0);

pub fn poll_fallback() {
    let mut idle = FALLBACK_IDLE.load(Relaxed);
    let _ = poll_once(&mut idle);
    FALLBACK_IDLE.store(idle, Relaxed);
}

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod imp {
    use super::*;
    use core::ffi::c_void;
    use viper::host::resolve_proc;

    type CreateThread = unsafe extern "system" fn(
        *mut c_void,
        usize,
        unsafe extern "system" fn(*mut c_void) -> u32,
        *mut c_void,
        u32,
        *mut u32,
    ) -> *mut c_void;
    type SleepFn = unsafe extern "system" fn(u32);
    type WaitSingle = unsafe extern "system" fn(*mut c_void, u32) -> u32;
    type CloseHandle = unsafe extern "system" fn(*mut c_void) -> i32;

    unsafe fn kernel(name: &str) -> Option<*const c_void> {
        resolve_proc("kernelbase.dll", name).or_else(|| resolve_proc("kernel32.dll", name))
    }

    unsafe extern "system" fn thread_main(_param: *mut c_void) -> u32 {
        let sleep_fn: Option<SleepFn> = kernel("Sleep").map(|p| core::mem::transmute(p));
        let mut idle_ticks = 0u32;
        let mut suppress_div = 0u32;
        while !STOP.load(Acquire) {
            let connected = poll_once(&mut idle_ticks);
            if connected {
                // Keep native GTA VI control overrides active at ~125 Hz (every 8 ms) so
                // `DISABLE_CONTROL_ACTION` never expires between 60/120 FPS frames.
                suppress_div = suppress_div.wrapping_add(1);
                if suppress_div & 1 == 0 {
                    crate::suppress::apply_now();
                }
            }
            if let Some(sl) = sleep_fn {
                sl(if connected { POLL_CONNECTED_MS } else { POLL_SEARCH_MS });
            }
        }
        0
    }

    pub fn ensure_started() {
        if THREAD_STATE.load(Acquire) != 0 {
            return;
        }
        STOP.store(false, Release);
        unsafe {
            let Some(ct_ptr) = kernel("CreateThread") else {
                THREAD_STATE.store(2, Release);
                viper::log!("dualsense-edge-mapper: CreateThread unavailable (using timer fallback)");
                return;
            };
            let create: CreateThread = core::mem::transmute(ct_ptr);
            let mut tid = 0u32;
            let h = create(core::ptr::null_mut(), 0, thread_main, core::ptr::null_mut(), 0, &mut tid);
            if h.is_null() {
                THREAD_STATE.store(2, Release);
                viper::log!("dualsense-edge-mapper: failed to start HID thread (using timer fallback)");
            } else {
                THREAD_HANDLE.store(h as usize, Release);
                THREAD_STATE.store(1, Release);
                viper::log!("dualsense-edge-mapper: background HID thread started (tid={tid})");
            }
        }
    }

    pub fn stop() {
        STOP.store(true, Release);
        let h = THREAD_HANDLE.swap(0, AcqRel);
        if h != 0 {
            unsafe {
                if let Some(w) = kernel("WaitForSingleObject") {
                    let wait: WaitSingle = core::mem::transmute(w);
                    let _ = wait(h as *mut c_void, 500);
                }
                if let Some(c) = kernel("CloseHandle") {
                    let close: CloseHandle = core::mem::transmute(c);
                    let _ = close(h as *mut c_void);
                }
            }
        }
        THREAD_STATE.store(0, Release);
        dualsense_hid::close();
    }
}

#[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
mod imp {
    pub fn ensure_started() {}
    pub fn stop() {}
}

pub use imp::{ensure_started, stop};
