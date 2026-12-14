//! High-frequency (250 Hz) dual-path output dispatcher for DualSense Edge & Touchpad Mapper:
//!
//! 1. **VIper Keyboard Bus (`KeyTapTable`)** — instantaneously fires any VIper mod hotkey or
//!    menu action listening on that virtual key.
//! 2. **Windows `user32.dll` `SendInput` (PEB-resolved, zero static imports)** — injects hardware
//!    scan-code keyboard down/up events AND smooth relative mouse movement (`INPUT_MOUSE` /
//!    `MOUSEEVENTF_MOVE`) directly from the 250 Hz HID worker thread (< 4 ms latency!).
//!    - Enforces a configurable **minimum key hold (`min_hold_ms`, default 55 ms)** so fast paddle
//!      taps/shifts are NEVER missed by GTA VI or Manual Transmission.
//!    - Handles **rapid sequential presses (double/triple downshifts)** by releasing cleanly,
//!      inserting a crisp 18 ms inter-press gap (`REPRESS_GAP_MS`), and firing the next full
//!      `min_hold_ms` pulse — zero merged or dropped shifts!
//! 3. **Home-thread queue (`PendingHomeAction`)** — queues `BusMenu`, `BusExport`, and
//!    `CyclePreset` actions for clean execution on VIper's home thread where `Game<'_>` lives.

#![cfg_attr(not(all(target_os = "windows", target_arch = "x86_64")), allow(dead_code))]

use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, Ordering};

use viper::{Args, Game};
use viper_rt::bus::{self, Bus};

use crate::config::{ActionBind, Config, MouseDir, MOD_ALT, MOD_CTRL, MOD_SHIFT};
use crate::gesture::{GestureEvent, InputId};

const VK_CONTROL: u8 = 0x11;
const VK_SHIFT: u8 = 0x10;
const VK_MENU: u8 = 0x12;

/// Minimum clean key-up gap (ms) between rapid sequential taps of the same key (e.g. fast double
/// paddle downshift) so `GetAsyncKeyState` / game input sees a crisp rising edge on every shift.
pub const REPRESS_GAP_MS: u64 = 18;

static DISPATCH_COUNT: AtomicU32 = AtomicU32::new(0);

pub fn dispatch_count() -> u32 {
    DISPATCH_COUNT.load(Ordering::Relaxed)
}

/// Actions requiring VIper's home-thread `Game<'_>` handle (drained by `lib.rs`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PendingHomeAction {
    BusMenu { module: String, action: String },
    BusExport { module: String, export: String },
    CyclePreset { delta: i8 },
    ToggleXInputBridge,
}

/// Output sink abstraction (real Win32 `SendInput` + VIper bus in production, mockable in unit tests).
pub trait OutputSink {
    fn key_down(&mut self, mods: u8, vk: u8);
    fn key_up(&mut self, mods: u8, vk: u8);
    fn mouse_move(&mut self, dx: i32, dy: i32);
}

#[derive(Default)]
pub struct LiveSink;

impl OutputSink for LiveSink {
    fn key_down(&mut self, mods: u8, vk: u8) {
        fire_combo_down(mods, vk);
    }
    fn key_up(&mut self, mods: u8, vk: u8) {
        fire_combo_up(mods, vk);
    }
    fn mouse_move(&mut self, dx: i32, dy: i32) {
        if dx != 0 || dy != 0 {
            win::send_mouse_rel(dx, dy);
        }
    }
}

#[derive(Clone, Debug)]
struct ActiveHold {
    input: InputId,
    fn_layer: bool,
    mods: u8,
    vk: u8,
    down_at_ms: u64,
}

#[derive(Clone, Debug)]
struct ActivePulse {
    mods: u8,
    vk: u8,
    release_at_ms: u64,
}

#[derive(Clone, Debug)]
struct PendingRepress {
    input: Option<(InputId, bool)>,
    mods: u8,
    vk: u8,
    fire_at_ms: u64,
    hold_ms: u64,
    /// True if the physical button was already released while waiting for the 18 ms gap.
    already_released: bool,
}

#[derive(Clone, Debug)]
struct ActiveMouseHold {
    input: InputId,
    fn_layer: bool,
    dir: MouseDir,
}

#[derive(Clone, Debug)]
struct ActiveMousePulse {
    dir: MouseDir,
    end_at_ms: u64,
}

#[derive(Default)]
pub struct Dispatcher {
    holds: Vec<ActiveHold>,
    pulses: Vec<ActivePulse>,
    represses: Vec<PendingRepress>,
    mouse_holds: Vec<ActiveMouseHold>,
    mouse_pulses: Vec<ActiveMousePulse>,
    mouse_accum: (f32, f32),
    last_mouse_ms: u64,
    pending_home: Vec<PendingHomeAction>,
}

impl Dispatcher {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn take_home_actions(&mut self) -> Vec<PendingHomeAction> {
        core::mem::take(&mut self.pending_home)
    }

    /// Returns whether `(mods, vk)` is currently held down by an active hold or pulse.
    fn is_vk_down(&self, mods: u8, vk: u8) -> bool {
        self.holds.iter().any(|h| h.mods == mods && h.vk == vk)
            || self.pulses.iter().any(|p| p.mods == mods && p.vk == vk)
    }

    fn force_release_vk(&mut self, sink: &mut impl OutputSink, mods: u8, vk: u8) {
        let mut released = false;
        let mut i = 0;
        while i < self.pulses.len() {
            if self.pulses[i].mods == mods && self.pulses[i].vk == vk {
                self.pulses.remove(i);
                released = true;
            } else {
                i += 1;
            }
        }
        let mut j = 0;
        while j < self.holds.len() {
            if self.holds[j].mods == mods && self.holds[j].vk == vk {
                self.holds.remove(j);
                released = true;
            } else {
                j += 1;
            }
        }
        if released {
            sink.key_up(mods, vk);
        }
    }

    pub fn apply_event(
        &mut self,
        sink: &mut impl OutputSink,
        cfg: &Config,
        ev: GestureEvent,
        now_ms: u64,
        menu_blocking: bool,
    ) {
        match ev {
            GestureEvent::CyclePreset { delta } => {
                self.pending_home.push(PendingHomeAction::CyclePreset { delta });
                DISPATCH_COUNT.fetch_add(1, Ordering::Relaxed);
            }
            GestureEvent::ToggleXInputBridge => {
                self.pending_home.push(PendingHomeAction::ToggleXInputBridge);
                DISPATCH_COUNT.fetch_add(1, Ordering::Relaxed);
            }
            GestureEvent::HoldStart { input, fn_layer } => {
                let bind = cfg.binding(input, fn_layer);
                match bind {
                    ActionBind::None => {}
                    ActionBind::KeyCombo { mods, vk } => {
                        if menu_blocking && cfg.pause_in_menus {
                            return;
                        }
                        let (mods, vk) = (*mods, *vk);
                        if self.is_vk_down(mods, vk) {
                            // Rapid sequential press while previous press is still in its
                            // min-hold tail: release cleanly now and re-press after 18 ms!
                            self.force_release_vk(sink, mods, vk);
                            self.represses.push(PendingRepress {
                                input: Some((input, fn_layer)),
                                mods,
                                vk,
                                fire_at_ms: now_ms.saturating_add(REPRESS_GAP_MS),
                                hold_ms: cfg.min_hold_ms as u64,
                                already_released: false,
                            });
                            DISPATCH_COUNT.fetch_add(1, Ordering::Relaxed);
                            return;
                        }
                        // If a previous repress is already queued for this same key, chain behind it.
                        if let Some(last) = self.represses.iter().rev().find(|r| r.mods == mods && r.vk == vk) {
                            let fire_at = last
                                .fire_at_ms
                                .saturating_add(last.hold_ms)
                                .saturating_add(REPRESS_GAP_MS);
                            self.represses.push(PendingRepress {
                                input: Some((input, fn_layer)),
                                mods,
                                vk,
                                fire_at_ms: fire_at,
                                hold_ms: cfg.min_hold_ms as u64,
                                already_released: false,
                            });
                            DISPATCH_COUNT.fetch_add(1, Ordering::Relaxed);
                            return;
                        }
                        self.holds.push(ActiveHold { input, fn_layer, mods, vk, down_at_ms: now_ms });
                        sink.key_down(mods, vk);
                        DISPATCH_COUNT.fetch_add(1, Ordering::Relaxed);
                    }
                    ActionBind::MouseDir(dir) => {
                        if menu_blocking && cfg.pause_in_menus {
                            return;
                        }
                        if !self.mouse_holds.iter().any(|h| h.input == input && h.fn_layer == fn_layer) {
                            self.mouse_holds.push(ActiveMouseHold { input, fn_layer, dir: *dir });
                            DISPATCH_COUNT.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                    ActionBind::BusMenu { module, action } => {
                        self.pending_home.push(PendingHomeAction::BusMenu {
                            module: module.clone(),
                            action: action.clone(),
                        });
                    }
                    ActionBind::BusExport { module, export } => {
                        self.pending_home.push(PendingHomeAction::BusExport {
                            module: module.clone(),
                            export: export.clone(),
                        });
                    }
                    ActionBind::XInputToggle => {
                        self.pending_home.push(PendingHomeAction::ToggleXInputBridge);
                        DISPATCH_COUNT.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
            GestureEvent::HoldEnd { input, fn_layer } => {
                // If this input is waiting in `represses`, mark it already released so when it
                // fires after the gap it executes a guaranteed `min_hold_ms` pulse!
                if let Some(rp) = self
                    .represses
                    .iter_mut()
                    .rev()
                    .find(|r| r.input == Some((input, fn_layer)) && !r.already_released)
                {
                    rp.already_released = true;
                }
                if let Some(pos) = self.holds.iter().position(|h| h.input == input && h.fn_layer == fn_layer) {
                    let h = self.holds.remove(pos);
                    let min_release = h.down_at_ms.saturating_add(cfg.min_hold_ms as u64);
                    if now_ms >= min_release {
                        sink.key_up(h.mods, h.vk);
                    } else {
                        // Enforce minimum hold floor so fast shifts are NEVER dropped!
                        self.pulses.push(ActivePulse {
                            mods: h.mods,
                            vk: h.vk,
                            release_at_ms: min_release,
                        });
                    }
                }
                if let Some(pos) = self.mouse_holds.iter().position(|h| h.input == input && h.fn_layer == fn_layer) {
                    self.mouse_holds.remove(pos);
                }
            }
            GestureEvent::Pulse { input, fn_layer } => {
                let bind = cfg.binding(input, fn_layer);
                match bind {
                    ActionBind::None => {}
                    ActionBind::KeyCombo { mods, vk } => {
                        if menu_blocking && cfg.pause_in_menus {
                            return;
                        }
                        let (mods, vk) = (*mods, *vk);
                        let dur = (cfg.pulse_ms as u64).max(cfg.min_hold_ms as u64);
                        if self.is_vk_down(mods, vk) {
                            self.force_release_vk(sink, mods, vk);
                            self.represses.push(PendingRepress {
                                input: None,
                                mods,
                                vk,
                                fire_at_ms: now_ms.saturating_add(REPRESS_GAP_MS),
                                hold_ms: dur,
                                already_released: true,
                            });
                        } else {
                            sink.key_down(mods, vk);
                            self.pulses.push(ActivePulse {
                                mods,
                                vk,
                                release_at_ms: now_ms.saturating_add(dur),
                            });
                        }
                        DISPATCH_COUNT.fetch_add(1, Ordering::Relaxed);
                    }
                    ActionBind::MouseDir(dir) => {
                        if menu_blocking && cfg.pause_in_menus {
                            return;
                        }
                        self.mouse_pulses.push(ActiveMousePulse {
                            dir: *dir,
                            end_at_ms: now_ms.saturating_add(cfg.pulse_ms as u64),
                        });
                        DISPATCH_COUNT.fetch_add(1, Ordering::Relaxed);
                    }
                    ActionBind::BusMenu { module, action } => {
                        self.pending_home.push(PendingHomeAction::BusMenu {
                            module: module.clone(),
                            action: action.clone(),
                        });
                    }
                    ActionBind::BusExport { module, export } => {
                        self.pending_home.push(PendingHomeAction::BusExport {
                            module: module.clone(),
                            export: export.clone(),
                        });
                    }
                    ActionBind::XInputToggle => {
                        self.pending_home.push(PendingHomeAction::ToggleXInputBridge);
                        DISPATCH_COUNT.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
        }
    }

    /// Advances timed pulses, queued rapid re-presses, and continuous mouse-direction holds.
    pub fn tick(&mut self, sink: &mut impl OutputSink, cfg: &Config, now_ms: u64, menu_blocking: bool) {
        // 1. Release completed pulses first so queued represses see a clean released state.
        let mut i = 0;
        while i < self.pulses.len() {
            if now_ms >= self.pulses[i].release_at_ms {
                let p = self.pulses.remove(i);
                sink.key_up(p.mods, p.vk);
            } else {
                i += 1;
            }
        }

        // 2. Fire any queued rapid sequential presses whose inter-press gap has elapsed.
        let mut j = 0;
        while j < self.represses.len() {
            if now_ms >= self.represses[j].fire_at_ms {
                let rp = self.represses.remove(j);
                if self.is_vk_down(rp.mods, rp.vk) {
                    self.force_release_vk(sink, rp.mods, rp.vk);
                }
                sink.key_down(rp.mods, rp.vk);
                if rp.already_released || rp.input.is_none() {
                    self.pulses.push(ActivePulse {
                        mods: rp.mods,
                        vk: rp.vk,
                        release_at_ms: now_ms.saturating_add(rp.hold_ms),
                    });
                } else if let Some((input, fn_layer)) = rp.input {
                    self.holds.push(ActiveHold {
                        input,
                        fn_layer,
                        mods: rp.mods,
                        vk: rp.vk,
                        down_at_ms: now_ms,
                    });
                }
            } else {
                j += 1;
            }
        }

        // 3. Expire discrete mouse pulses and inject smooth relative mouse motion for active mouse binds.
        self.mouse_pulses.retain(|p| now_ms < p.end_at_ms);
        let dt_ms = if self.last_mouse_ms == 0 {
            4
        } else {
            now_ms.saturating_sub(self.last_mouse_ms).clamp(1, 50)
        };
        self.last_mouse_ms = now_ms;

        if menu_blocking && cfg.pause_in_menus {
            self.mouse_accum = (0.0, 0.0);
            return;
        }

        let mut vx = 0.0f32;
        let mut vy = 0.0f32;
        for h in &self.mouse_holds {
            let (ux, uy) = h.dir.unit_vec();
            vx += ux;
            vy += uy;
        }
        for p in &self.mouse_pulses {
            let (ux, uy) = p.dir.unit_vec();
            vx += ux;
            vy += uy;
        }
        if vx != 0.0 || vy != 0.0 {
            let dt = (dt_ms as f32) / 16.0;
            let speed = (cfg.mouse_btn_speed.clamp(2, 60) as f32) * 1.1;
            self.mouse_accum.0 += vx * speed * dt;
            self.mouse_accum.1 += vy * speed * dt;
            let dx = self.mouse_accum.0 as i32;
            let dy = self.mouse_accum.1 as i32;
            self.mouse_accum.0 -= dx as f32;
            self.mouse_accum.1 -= dy as f32;
            if dx != 0 || dy != 0 {
                sink.mouse_move(dx, dy);
            }
        } else {
            self.mouse_accum = (0.0, 0.0);
        }
    }

    /// Releases every held, pulsing, or queued key cleanly (called on unload, disconnect, disable, or preset switch).
    pub fn release_all(&mut self, sink: &mut impl OutputSink) {
        for h in self.holds.drain(..) {
            sink.key_up(h.mods, h.vk);
        }
        for p in self.pulses.drain(..) {
            sink.key_up(p.mods, p.vk);
        }
        self.represses.clear();
        self.mouse_holds.clear();
        self.mouse_pulses.clear();
        self.mouse_accum = (0.0, 0.0);
    }
}

/// Executes a queued home-thread bus action (`BusMenu` or `BusExport`).
pub fn run_home_bus_action(g: &Game<'_>, action: &PendingHomeAction, now_ms: u64) {
    match action {
        PendingHomeAction::BusMenu { module, action } => {
            if open_bus_menu(module, action, now_ms) {
                DISPATCH_COUNT.fetch_add(1, Ordering::Relaxed);
            }
        }
        PendingHomeAction::BusExport { module, export } => {
            if g.call_export(module, export, &Args::new()).is_ok() {
                DISPATCH_COUNT.fetch_add(1, Ordering::Relaxed);
            }
        }
        PendingHomeAction::CyclePreset { .. } | PendingHomeAction::ToggleXInputBridge => {}
    }
}

/// Lists all currently running VIper mod menus on the bus (`(module, action, title)`).
pub fn list_bus_menus(now_ms: u64) -> Vec<(String, String, String)> {
    let Ok(b) = Bus::open() else { return Vec::new() };
    b.exports(now_ms)
        .into_iter()
        .filter(|e| e.kind == bus::KIND_MENU && e.running && e.module != "viper-dualsense-edge-mapper")
        .map(|e| (e.module, e.name, e.help))
        .collect()
}

/// Lists ALL mappable running VIper bus entries (`KIND_MENU`, `KIND_EXPORT`, `KIND_COMMAND`)
/// across all installed running mods so the Launcher UI can populate a complete action dropdown.
pub fn list_all_bus_actions(now_ms: u64) -> Vec<(u8, String, String, String)> {
    let Ok(b) = Bus::open() else { return Vec::new() };
    b.exports(now_ms)
        .into_iter()
        .filter(|e| {
            e.running
                && e.module != "viper-dualsense-edge-mapper"
                && matches!(e.kind, bus::KIND_MENU | bus::KIND_EXPORT | bus::KIND_COMMAND)
        })
        .map(|e| (e.kind, e.module, e.name, e.help))
        .collect()
}

fn open_bus_menu(module: &str, action: &str, now_ms: u64) -> bool {
    let Ok(b) = Bus::open() else { return false };
    let Some(entry) = b.entry(module, now_ms) else { return false };
    let mut out = [0u8; 16];
    let mut n = 0usize;
    let code = unsafe {
        entry(
            bus::KIND_MENU as u32,
            action.as_ptr(),
            action.len(),
            [].as_ptr(),
            0,
            out.as_mut_ptr(),
            out.len(),
            &mut n,
        )
    };
    code == bus::CALL_OK
}

const KEY_TAP_TABLE_OFFSET: usize = bus::SIZE - 1536;
const KEY_TAP_MAGIC: u64 = u64::from_le_bytes(*b"VIPRTAP1");

#[repr(C)]
struct KeyTapTable {
    magic: core::sync::atomic::AtomicU64,
    taps: [core::sync::atomic::AtomicU32; 256],
}

fn key_tap_table() -> Option<&'static KeyTapTable> {
    let b = Bus::open().ok()?;
    let addr = b.address();
    if addr == 0 {
        return None;
    }
    let ptr = (addr + KEY_TAP_TABLE_OFFSET) as *const KeyTapTable;
    let tbl = unsafe { &*ptr };
    match tbl.magic.load(Ordering::Acquire) {
        KEY_TAP_MAGIC => Some(tbl),
        0 => match tbl
            .magic
            .compare_exchange(0, KEY_TAP_MAGIC, Ordering::AcqRel, Ordering::Acquire)
        {
            Ok(_) | Err(KEY_TAP_MAGIC) => Some(tbl),
            Err(_) => None,
        },
        _ => None,
    }
}

fn note_bus_tap(vk: u8) {
    if let Some(tbl) = key_tap_table() {
        tbl.taps[vk as usize].fetch_add(1, Ordering::AcqRel);
    }
}

#[cfg(feature = "test-hook")]
pub fn bus_key_taps() -> [u32; 256] {
    let mut out = [0u32; 256];
    if let Some(tbl) = key_tap_table() {
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = tbl.taps[i].load(Ordering::Acquire);
        }
    }
    out
}

fn fire_combo_down(mods: u8, vk: u8) {
    if mods == 0 {
        note_bus_tap(vk);
    }
    if mods & MOD_CTRL != 0 {
        win::send_vk(VK_CONTROL, true);
    }
    if mods & MOD_SHIFT != 0 {
        win::send_vk(VK_SHIFT, true);
    }
    if mods & MOD_ALT != 0 {
        win::send_vk(VK_MENU, true);
    }
    win::send_vk(vk, true);
}

fn fire_combo_up(mods: u8, vk: u8) {
    win::send_vk(vk, false);
    if mods & MOD_ALT != 0 {
        win::send_vk(VK_MENU, false);
    }
    if mods & MOD_SHIFT != 0 {
        win::send_vk(VK_SHIFT, false);
    }
    if mods & MOD_CTRL != 0 {
        win::send_vk(VK_CONTROL, false);
    }
}

fn is_extended_vk(vk: u8) -> bool {
    matches!(vk, 0x21..=0x28 | 0x2D | 0x2E | 0x6F | 0xA3 | 0xA5)
}

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod win {
    use super::*;
    use core::sync::atomic::{AtomicU8, AtomicUsize};
    use viper::host::{find_export, find_module, resolve_proc};

    const INPUT_MOUSE: u32 = 0;
    const INPUT_KEYBOARD: u32 = 1;
    const MOUSEEVENTF_MOVE: u32 = 0x0001;
    const KEYEVENTF_EXTENDEDKEY: u32 = 0x0001;
    const KEYEVENTF_KEYUP: u32 = 0x0002;
    const MAPVK_VK_TO_VSC: u32 = 0;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct KeybdInput {
        w_vk: u16,
        w_scan: u16,
        dw_flags: u32,
        time: u32,
        dw_extra_info: usize,
        _pad: [u64; 1],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct MouseInput {
        dx: i32,
        dy: i32,
        mouse_data: u32,
        dw_flags: u32,
        time: u32,
        _pad0: u32,
        dw_extra_info: usize,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct KbPkg {
        r#type: u32,
        _pad0: u32,
        ki: KeybdInput,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct MousePkg {
        r#type: u32,
        _pad0: u32,
        mi: MouseInput,
    }
    const _: () = assert!(core::mem::size_of::<KbPkg>() == 40);
    const _: () = assert!(core::mem::size_of::<MousePkg>() == 40);

    type LoadLibraryW = unsafe extern "system" fn(*const u16) -> *const u8;
    type SendInputFn = unsafe extern "system" fn(u32, *const u8, i32) -> u32;
    type MapVkFn = unsafe extern "system" fn(u32, u32) -> u32;

    static STATE: AtomicU8 = AtomicU8::new(0);
    static SEND_INPUT: AtomicUsize = AtomicUsize::new(0);
    static MAP_VK: AtomicUsize = AtomicUsize::new(0);

    unsafe fn load() -> Option<(usize, usize)> {
        let user32 = if let Some(b) = find_module("user32.dll") {
            b
        } else {
            let load_ptr = resolve_proc("kernelbase.dll", "LoadLibraryW")
                .or_else(|| resolve_proc("kernel32.dll", "LoadLibraryW"))?;
            let load_fn: LoadLibraryW = core::mem::transmute(load_ptr);
            let wide: Vec<u16> = "user32.dll\0".encode_utf16().collect();
            let b = load_fn(wide.as_ptr());
            if b.is_null() {
                return None;
            }
            b
        };
        let si = find_export(user32, "SendInput")? as usize;
        let mv = find_export(user32, "MapVirtualKeyW").map_or(0, |p| p as usize);
        Some((si, mv))
    }

    fn ensure_loaded() -> bool {
        if STATE.load(Ordering::Acquire) == 0 {
            match unsafe { load() } {
                Some((si, mv)) => {
                    SEND_INPUT.store(si, Ordering::Relaxed);
                    MAP_VK.store(mv, Ordering::Relaxed);
                    STATE.store(1, Ordering::Release);
                }
                None => {
                    STATE.store(2, Ordering::Release);
                }
            }
        }
        STATE.load(Ordering::Acquire) == 1
    }

    pub fn send_vk(vk: u8, down: bool) {
        if vk == 0 || !ensure_loaded() {
            return;
        }
        let si_ptr = SEND_INPUT.load(Ordering::Relaxed);
        let mv_ptr = MAP_VK.load(Ordering::Relaxed);
        let scan = if mv_ptr != 0 {
            let mv: MapVkFn = unsafe { core::mem::transmute(mv_ptr) };
            (unsafe { mv(vk as u32, MAPVK_VK_TO_VSC) } & 0xFF) as u16
        } else {
            0
        };
        let mut flags = 0u32;
        if is_extended_vk(vk) {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        if !down {
            flags |= KEYEVENTF_KEYUP;
        }
        let inp = KbPkg {
            r#type: INPUT_KEYBOARD,
            _pad0: 0,
            ki: KeybdInput {
                w_vk: vk as u16,
                w_scan: scan,
                dw_flags: flags,
                time: 0,
                dw_extra_info: 0,
                _pad: [0],
            },
        };
        let si: SendInputFn = unsafe { core::mem::transmute(si_ptr) };
        unsafe {
            let _ = si(1, &inp as *const KbPkg as *const u8, core::mem::size_of::<KbPkg>() as i32);
        }
    }

    pub fn send_mouse_rel(dx: i32, dy: i32) {
        if (dx == 0 && dy == 0) || !ensure_loaded() {
            return;
        }
        let si_ptr = SEND_INPUT.load(Ordering::Relaxed);
        let inp = MousePkg {
            r#type: INPUT_MOUSE,
            _pad0: 0,
            mi: MouseInput {
                dx,
                dy,
                mouse_data: 0,
                dw_flags: MOUSEEVENTF_MOVE,
                time: 0,
                _pad0: 0,
                dw_extra_info: 0,
            },
        };
        let si: SendInputFn = unsafe { core::mem::transmute(si_ptr) };
        unsafe {
            let _ = si(1, &inp as *const MousePkg as *const u8, core::mem::size_of::<MousePkg>() as i32);
        }
    }
}

#[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
mod win {
    pub fn send_vk(_vk: u8, _down: bool) {}
    pub fn send_mouse_rel(_dx: i32, _dy: i32) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Eq)]
    enum MockEv {
        Down(u8, u8),
        Up(u8, u8),
        Mouse(i32, i32),
    }

    #[derive(Default)]
    struct MockSink {
        events: Vec<MockEv>,
    }

    impl OutputSink for MockSink {
        fn key_down(&mut self, mods: u8, vk: u8) {
            self.events.push(MockEv::Down(mods, vk));
        }
        fn key_up(&mut self, mods: u8, vk: u8) {
            self.events.push(MockEv::Up(mods, vk));
        }
        fn mouse_move(&mut self, dx: i32, dy: i32) {
            self.events.push(MockEv::Mouse(dx, dy));
        }
    }

    #[test]
    fn fast_paddle_tap_enforces_min_hold_ms_and_rapid_double_shift_never_drops() {
        let mut cfg = Config::default();
        cfg.min_hold_ms = 55;
        cfg.base_binds[InputId::PaddleRight as usize] = ActionBind::parse("PageUp"); // VK 0x21

        let mut d = Dispatcher::new();
        let mut s = MockSink::default();

        // Tap 1: press at t=100, release quickly at t=112 (12 ms micro-tap)
        d.apply_event(&mut s, &cfg, GestureEvent::HoldStart { input: InputId::PaddleRight, fn_layer: false }, 100, false);
        assert_eq!(s.events, alloc::vec![MockEv::Down(0, 0x21)]);
        d.apply_event(&mut s, &cfg, GestureEvent::HoldEnd { input: InputId::PaddleRight, fn_layer: false }, 112, false);
        // MUST NOT release yet at t=112 (< 100 + 55)!
        assert_eq!(s.events, alloc::vec![MockEv::Down(0, 0x21)]);

        // Rapid Tap 2 arrives at t=125 while Tap 1 is still in its 55 ms tail!
        d.apply_event(&mut s, &cfg, GestureEvent::HoldStart { input: InputId::PaddleRight, fn_layer: false }, 125, false);
        // Releases Tap 1 cleanly at t=125 and queues Tap 2 after REPRESS_GAP_MS (125 + 18 = 143)
        assert_eq!(s.events, alloc::vec![MockEv::Down(0, 0x21), MockEv::Up(0, 0x21)]);
        // Tap 2 physically released at t=135 (even before the 18 ms gap ends!)
        d.apply_event(&mut s, &cfg, GestureEvent::HoldEnd { input: InputId::PaddleRight, fn_layer: false }, 135, false);

        // At t=140: still inside 18 ms gap
        d.tick(&mut s, &cfg, 140, false);
        assert_eq!(s.events.len(), 2);

        // At t=144: Tap 2 fires cleanly!
        d.tick(&mut s, &cfg, 144, false);
        assert_eq!(s.events, alloc::vec![MockEv::Down(0, 0x21), MockEv::Up(0, 0x21), MockEv::Down(0, 0x21)]);

        // At t=180: still held during its 55 ms hold floor (144 + 55 = 199)
        d.tick(&mut s, &cfg, 180, false);
        assert_eq!(s.events.len(), 3);

        // At t=200: Tap 2 releases cleanly -> 2 full distinct shifts captured!
        d.tick(&mut s, &cfg, 200, false);
        assert_eq!(
            s.events,
            alloc::vec![
                MockEv::Down(0, 0x21),
                MockEv::Up(0, 0x21),
                MockEv::Down(0, 0x21),
                MockEv::Up(0, 0x21),
            ]
        );
    }

    #[test]
    fn mouse_direction_button_emits_smooth_deltas_while_held() {
        let mut cfg = Config::default();
        cfg.mouse_btn_speed = 20;
        cfg.base_binds[InputId::DpadRight as usize] = ActionBind::MouseDir(MouseDir::Right);

        let mut d = Dispatcher::new();
        let mut s = MockSink::default();

        d.apply_event(&mut s, &cfg, GestureEvent::HoldStart { input: InputId::DpadRight, fn_layer: false }, 100, false);
        d.tick(&mut s, &cfg, 116, false);
        d.tick(&mut s, &cfg, 132, false);
        let total_dx: i32 = s.events.iter().map(|e| match e { MockEv::Mouse(dx, _) => *dx, _ => 0 }).sum();
        assert!(total_dx >= 20, "expected smooth positive mouse X deltas, got {total_dx}");

        s.events.clear();
        d.apply_event(&mut s, &cfg, GestureEvent::HoldEnd { input: InputId::DpadRight, fn_layer: false }, 140, false);
        d.tick(&mut s, &cfg, 156, false);
        assert!(s.events.is_empty(), "releasing mouse direction button must stop mouse movement");
    }
}
