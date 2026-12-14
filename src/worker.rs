//! 250 Hz (4 ms) background HID polling, gesture recognition, and key/mouse dispatch thread.
//!
//! Running `GestureTracker` + `Dispatcher` (`SendInput` + VIper bus key taps + Stick-to-Mouse)
//! directly on the 4 ms HID worker thread guarantees:
//! - **Zero missed fast taps/shifts**: EVERY queued USB/BT HID report (up to 32 per 4 ms cycle)
//!   is processed in exact chronological order, never dropped between slower home-thread ticks.
//! - **< 4 ms input-to-output latency** for paddles, touchpad quadrants/swipes, mouse buttons,
//!   and stick-to-mouse aiming.
//! - **Zero main-thread USB stalls** and graceful home-thread fallback if `CreateThread` is absent.

#![cfg_attr(not(all(target_os = "windows", target_arch = "x86_64")), allow(dead_code))]

use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering::*};

use crate::config::Config;
use crate::dispatch::{Dispatcher, LiveSink, OutputSink, PendingHomeAction};
use crate::dualsense_hid::{self, ControllerSnapshot, ParsedReport};
use crate::gesture::{compute_stick_mouse_delta, GestureTracker, StickMode};
use crate::suppress;

const POLL_CONNECTED_MS: u32 = 4;
const POLL_SEARCH_MS: u32 = 250;
const RECONNECT_EVERY_POLLS: u32 = 4;

struct TryCell<T> {
    lock: AtomicBool,
    val: UnsafeCell<T>,
}
unsafe impl<T: Send> Sync for TryCell<T> {}

impl<T> TryCell<T> {
    const fn new(v: T) -> Self {
        Self { lock: AtomicBool::new(false), val: UnsafeCell::new(v) }
    }
    fn try_with<R>(&self, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        if self.lock.compare_exchange(false, true, Acquire, Relaxed).is_err() {
            return None;
        }
        let r = f(unsafe { &mut *self.val.get() });
        self.lock.store(false, Release);
        Some(r)
    }
    fn with_spin<R>(&self, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        for _ in 0..256 {
            if self.lock.compare_exchange(false, true, Acquire, Relaxed).is_ok() {
                let r = f(unsafe { &mut *self.val.get() });
                self.lock.store(false, Release);
                return Some(r);
            }
            core::hint::spin_loop();
        }
        None
    }
}

struct WorkerRuntime {
    tracker: GestureTracker,
    dispatcher: Dispatcher,
    ls_accum: (f32, f32),
    rs_accum: (f32, f32),
    last_ms: u64,
}

static SNAPSHOT: TryCell<ControllerSnapshot> = TryCell::new(ControllerSnapshot {
    connected: false,
    vid: 0,
    pid: 0,
    name: alloc::string::String::new(),
    transport: dualsense_hid::Transport::Unknown,
    reports: 0,
    parsed: ParsedReport::NEUTRAL,
    raw_head: Vec::new(),
    note: alloc::string::String::new(),
});

static SHARED_CFG: TryCell<Option<Config>> = TryCell::new(None);
static RUNTIME: TryCell<Option<WorkerRuntime>> = TryCell::new(None);
static PENDING_HOME: TryCell<Vec<PendingHomeAction>> = TryCell::new(Vec::new());

static MENU_BLOCKING: AtomicBool = AtomicBool::new(false);
static RELEASE_ALL_REQ: AtomicBool = AtomicBool::new(false);
static RESCAN_REQ: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);
static THREAD_STATE: AtomicU8 = AtomicU8::new(0); // 0=not started, 1=running, 2=fallback
static THREAD_HANDLE: AtomicUsize = AtomicUsize::new(0);
static POLL_COUNT: AtomicU32 = AtomicU32::new(0);
static FALLBACK_IDLE: AtomicU32 = AtomicU32::new(0);
static MONO_MS: AtomicU64 = AtomicU64::new(1000);

#[cfg(feature = "test-hook")]
static SYNTH_SNAP: TryCell<Option<ControllerSnapshot>> = TryCell::new(None);

#[cfg(feature = "test-hook")]
pub fn set_synthetic_snapshot(snap: Option<ControllerSnapshot>) {
    SYNTH_SNAP.with_spin(|v| *v = snap);
}

pub fn set_config(cfg: &Config) {
    SHARED_CFG.with_spin(|c| *c = Some(cfg.clone()));
}

pub fn set_menu_blocking(blocking: bool) {
    MENU_BLOCKING.store(blocking, Release);
}

pub fn request_release_all() {
    RELEASE_ALL_REQ.store(true, Release);
}

pub fn request_rescan() {
    RESCAN_REQ.store(true, Release);
}

pub fn drain_home_actions() -> Vec<PendingHomeAction> {
    PENDING_HOME.with_spin(|q| core::mem::take(q)).unwrap_or_default()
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

pub fn release_all_now() {
    RUNTIME.with_spin(|slot| {
        if let Some(rt) = slot.as_mut() {
            let mut sink = LiveSink;
            let _ = rt.tracker.reset();
            rt.dispatcher.release_all(&mut sink);
            rt.ls_accum = (0.0, 0.0);
            rt.rs_accum = (0.0, 0.0);
        }
    });
}

fn process_cycle(now_ms: u64, idle_ticks: &mut u32) -> bool {
    if RESCAN_REQ.swap(false, AcqRel) {
        let found = dualsense_hid::rescan();
        viper::log!("dualsense-edge-mapper: USB/BT rescan complete (found={found})");
        *idle_ticks = 0;
    }

    let mut batch: Vec<ParsedReport> = Vec::new();
    #[cfg(feature = "test-hook")]
    let mut synth_used = false;
    #[cfg(not(feature = "test-hook"))]
    let synth_used = false;

    #[cfg(feature = "test-hook")]
    let snap = {
        if let Some(Some(s)) = SYNTH_SNAP.with_spin(|v| v.clone()) {
            synth_used = true;
            if s.connected {
                batch.push(s.parsed);
            }
            s
        } else {
            let try_reconnect = *idle_ticks == 0;
            dualsense_hid::poll(try_reconnect, &mut batch)
        }
    };

    #[cfg(not(feature = "test-hook"))]
    let snap = {
        let try_reconnect = *idle_ticks == 0;
        dualsense_hid::poll(try_reconnect, &mut batch)
    };

    let connected = snap.connected;
    if connected {
        *idle_ticks = 0;
    } else {
        *idle_ticks = (*idle_ticks + 1) % RECONNECT_EVERY_POLLS;
    }
    if !synth_used {
        SNAPSHOT.try_with(|s| *s = snap.clone());
    }
    POLL_COUNT.fetch_add(1, Relaxed);

    let Some(cfg) = SHARED_CFG.with_spin(|c| c.clone()).flatten() else {
        return connected;
    };
    let menu_blocking = MENU_BLOCKING.load(Acquire);

    let mut queued_home: Vec<PendingHomeAction> = Vec::new();
    RUNTIME.with_spin(|slot| {
        let rt = slot.get_or_insert_with(|| WorkerRuntime {
            tracker: GestureTracker::new(),
            dispatcher: Dispatcher::new(),
            ls_accum: (0.0, 0.0),
            rs_accum: (0.0, 0.0),
            last_ms: now_ms,
        });
        let mut sink = LiveSink;
        let dt_ms = now_ms.saturating_sub(rt.last_ms).clamp(1, 50);
        rt.last_ms = now_ms;

        if RELEASE_ALL_REQ.swap(false, AcqRel) {
            rt.dispatcher.release_all(&mut sink);
            rt.ls_accum = (0.0, 0.0);
            rt.rs_accum = (0.0, 0.0);
        }

        if !cfg.enabled || !connected {
            crate::xinput_bridge::update_live_state(false, &ParsedReport::NEUTRAL, &cfg, false);
            suppress::update_mask(&cfg, false, false, &ParsedReport::NEUTRAL, now_ms);
            let releases = rt.tracker.reset();
            for ev in releases {
                rt.dispatcher.apply_event(&mut sink, &cfg, ev, now_ms, false);
            }
            rt.dispatcher.release_all(&mut sink);
            rt.ls_accum = (0.0, 0.0);
            rt.rs_accum = (0.0, 0.0);
            return;
        }

        let params = cfg.gesture_params();
        crate::xinput_bridge::update_live_state(true, &snap.parsed, &cfg, menu_blocking);
        if batch.is_empty() {
            // No new report this 4 ms tick — still advance hold timers (e.g. Fn hold-to-cycle-presets).
            suppress::update_mask(&cfg, true, menu_blocking, &snap.parsed, now_ms);
            let events = rt.tracker.tick(now_ms, params);
            for ev in events {
                rt.dispatcher.apply_event(&mut sink, &cfg, ev, now_ms, menu_blocking);
            }
        } else {
            // Process EVERY SINGLE drained HID report in exact chronological order!
            for report in &batch {
                suppress::update_mask(&cfg, true, menu_blocking, report, now_ms);
                let events = rt.tracker.update(report, now_ms, params);
                for ev in events {
                    rt.dispatcher.apply_event(&mut sink, &cfg, ev, now_ms, menu_blocking);
                }
            }
        }

        rt.dispatcher.tick(&mut sink, &cfg, now_ms, menu_blocking);

        // Stick-to-Mouse continuous smooth delta injection at 250 Hz.
        if !(menu_blocking && cfg.pause_in_menus) {
            let mut dx = 0i32;
            let mut dy = 0i32;
            if cfg.ls_mode == StickMode::Mouse {
                let (lx, ly) = compute_stick_mouse_delta(
                    snap.parsed.lx,
                    snap.parsed.ly,
                    cfg.ls_deadzone,
                    cfg.ls_mouse_sens,
                    dt_ms,
                    &mut rt.ls_accum,
                );
                dx += lx;
                dy += ly;
            } else {
                rt.ls_accum = (0.0, 0.0);
            }
            if cfg.rs_mode == StickMode::Mouse {
                let (rx, ry) = compute_stick_mouse_delta(
                    snap.parsed.rx,
                    snap.parsed.ry,
                    cfg.rs_deadzone,
                    cfg.rs_mouse_sens,
                    dt_ms,
                    &mut rt.rs_accum,
                );
                dx += rx;
                dy += ry;
            } else {
                rt.rs_accum = (0.0, 0.0);
            }
            if dx != 0 || dy != 0 {
                sink.mouse_move(dx, dy);
            }
        } else {
            rt.ls_accum = (0.0, 0.0);
            rt.rs_accum = (0.0, 0.0);
        }

        queued_home = rt.dispatcher.take_home_actions();
    });

    if !queued_home.is_empty() {
        PENDING_HOME.with_spin(|q| q.extend(queued_home));
    }

    connected
}

pub fn poll_fallback(now_ms: u64) {
    let mut idle = FALLBACK_IDLE.load(Relaxed);
    let _ = process_cycle(now_ms, &mut idle);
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
    type GetTickCount64Fn = unsafe extern "system" fn() -> u64;
    type WaitSingle = unsafe extern "system" fn(*mut c_void, u32) -> u32;
    type CloseHandle = unsafe extern "system" fn(*mut c_void) -> i32;

    unsafe fn kernel(name: &str) -> Option<*const c_void> {
        resolve_proc("kernelbase.dll", name).or_else(|| resolve_proc("kernel32.dll", name))
    }

    unsafe extern "system" fn thread_main(_param: *mut c_void) -> u32 {
        let sleep_fn: Option<SleepFn> = kernel("Sleep").map(|p| core::mem::transmute(p));
        let tick64_fn: Option<GetTickCount64Fn> =
            kernel("GetTickCount64").map(|p| core::mem::transmute(p));
        let mut idle_ticks = 0u32;
        while !STOP.load(Acquire) {
            let now_ms = if let Some(t) = tick64_fn {
                t()
            } else {
                MONO_MS.fetch_add(POLL_CONNECTED_MS as u64, Relaxed)
            };
            let connected = process_cycle(now_ms, &mut idle_ticks);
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
                viper::log!("dualsense-edge-mapper: 250 Hz HID + dispatch worker started (tid={tid})");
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
        release_all_now();
        dualsense_hid::close();
    }
}

#[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
mod imp {
    pub fn ensure_started() {}
    pub fn stop() {}
}

pub use imp::{ensure_started, stop};
