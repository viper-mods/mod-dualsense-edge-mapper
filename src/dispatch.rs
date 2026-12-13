//! Dual-path output dispatcher for mapped DualSense Edge & Touchpad events:
//! 1. **VIper Keyboard Bus (`viper_rt::bus::note_key_taps`)** — instantaneously fires any VIper
//!    mod hotkey or menu action listening on that virtual key.
//! 2. **Windows `user32.dll` `SendInput` (PEB-resolved, zero static imports)** — injects hardware
//!    scan-code keyboard down/up events so GTA VI keyboard bindings (`kbm` / `default_emulator.dll`)
//!    and `GetAsyncKeyState` mods (`Manual Transmission`, `Trainer`, etc.) respond with native
//!    hold-while-held semantics for physical buttons/paddles/clicks and timed pulses for taps/swipes.
//! 3. **Direct VIper Bus Menu / Export** — opens any running VIper mod's menu (`KIND_MENU`) or calls
//!    any zero-arg mod export directly over the bus without even needing a keyboard key.

#![cfg_attr(not(all(target_os = "windows", target_arch = "x86_64")), allow(dead_code))]

use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, Ordering};

use viper::{Args, Game};
use viper_rt::bus::{self, Bus};

use crate::config::{ActionBind, Config, MOD_ALT, MOD_CTRL, MOD_SHIFT};
use crate::gesture::{GestureEvent, InputId};

const VK_CONTROL: u8 = 0x11;
const VK_SHIFT: u8 = 0x10;
const VK_MENU: u8 = 0x12;

static DISPATCH_COUNT: AtomicU32 = AtomicU32::new(0);

pub fn dispatch_count() -> u32 {
    DISPATCH_COUNT.load(Ordering::Relaxed)
}

#[derive(Clone, Debug)]
struct ActiveHold {
    input: InputId,
    fn_layer: bool,
    mods: u8,
    vk: u8,
}

#[derive(Clone, Debug)]
struct ActivePulse {
    mods: u8,
    vk: u8,
    release_at_ms: u64,
}

#[derive(Default)]
pub struct Dispatcher {
    holds: Vec<ActiveHold>,
    pulses: Vec<ActivePulse>,
}

impl Dispatcher {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn apply_event(
        &mut self,
        g: &Game<'_>,
        cfg: &Config,
        ev: GestureEvent,
        now_ms: u64,
        menu_blocking: bool,
    ) {
        match ev {
            GestureEvent::HoldStart { input, fn_layer } => {
                let bind = cfg.binding(input, fn_layer);
                match bind {
                    ActionBind::None => {}
                    ActionBind::KeyCombo { mods, vk } => {
                        if menu_blocking && cfg.pause_in_menus {
                            return;
                        }
                        if !self.holds.iter().any(|h| h.input == input && h.fn_layer == fn_layer) {
                            self.holds.push(ActiveHold { input, fn_layer, mods: *mods, vk: *vk });
                            fire_combo_down(*mods, *vk);
                            DISPATCH_COUNT.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                    ActionBind::BusMenu { module, action } => {
                        if open_bus_menu(module, action, now_ms) {
                            DISPATCH_COUNT.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                    ActionBind::BusExport { module, export } => {
                        if g.call_export(module, export, &Args::new()).is_ok() {
                            DISPATCH_COUNT.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
            }
            GestureEvent::HoldEnd { input, fn_layer } => {
                if let Some(pos) = self.holds.iter().position(|h| h.input == input && h.fn_layer == fn_layer) {
                    let h = self.holds.remove(pos);
                    fire_combo_up(h.mods, h.vk);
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
                        fire_combo_down(*mods, *vk);
                        self.pulses.push(ActivePulse {
                            mods: *mods,
                            vk: *vk,
                            release_at_ms: now_ms.saturating_add(cfg.pulse_ms as u64),
                        });
                        DISPATCH_COUNT.fetch_add(1, Ordering::Relaxed);
                    }
                    ActionBind::BusMenu { module, action } => {
                        if open_bus_menu(module, action, now_ms) {
                            DISPATCH_COUNT.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                    ActionBind::BusExport { module, export } => {
                        if g.call_export(module, export, &Args::new()).is_ok() {
                            DISPATCH_COUNT.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
            }
        }
    }

    /// Releases any pulse keys whose `pulse_ms` window has elapsed.
    pub fn tick(&mut self, now_ms: u64) {
        let mut i = 0;
        while i < self.pulses.len() {
            if now_ms >= self.pulses[i].release_at_ms {
                let p = self.pulses.remove(i);
                fire_combo_up(p.mods, p.vk);
            } else {
                i += 1;
            }
        }
    }

    /// Releases every held or pulsing key cleanly (called on unload, disconnect, or disable).
    pub fn release_all(&mut self) {
        for h in self.holds.drain(..) {
            fire_combo_up(h.mods, h.vk);
        }
        for p in self.pulses.drain(..) {
            fire_combo_up(p.mods, p.vk);
        }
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
        send_vk(VK_CONTROL, true);
    }
    if mods & MOD_SHIFT != 0 {
        send_vk(VK_SHIFT, true);
    }
    if mods & MOD_ALT != 0 {
        send_vk(VK_MENU, true);
    }
    send_vk(vk, true);
}

fn fire_combo_up(mods: u8, vk: u8) {
    send_vk(vk, false);
    if mods & MOD_ALT != 0 {
        send_vk(VK_MENU, false);
    }
    if mods & MOD_SHIFT != 0 {
        send_vk(VK_SHIFT, false);
    }
    if mods & MOD_CTRL != 0 {
        send_vk(VK_CONTROL, false);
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

    const INPUT_KEYBOARD: u32 = 1;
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
    struct Input {
        r#type: u32,
        _pad0: u32,
        ki: KeybdInput,
    }
    const _: () = assert!(core::mem::size_of::<Input>() == 40);

    type LoadLibraryW = unsafe extern "system" fn(*const u16) -> *const u8;
    type SendInputFn = unsafe extern "system" fn(u32, *const Input, i32) -> u32;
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

    pub fn send_vk(vk: u8, down: bool) {
        if vk == 0 {
            return;
        }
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
        if STATE.load(Ordering::Acquire) != 1 {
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
        let inp = Input {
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
            let _ = si(1, &inp, core::mem::size_of::<Input>() as i32);
        }
    }
}

#[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
mod win {
    pub fn send_vk(_vk: u8, _down: bool) {}
}

use win::send_vk;
