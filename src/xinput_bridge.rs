//! Mod-Only Virtual XInput Bridge (`no_std`, zero static PE imports).
//!
//! Dynamically hooks `XInputGetState`, `XInputGetStateEx` (ordinal `100`), `XInputSetState`,
//! and `XInputGetCapabilities` across any loaded `xinput1_4.dll`, `xinput1_3.dll`, or
//! `xinput9_1_0.dll` without requiring ViGEmBus, DS4Windows, or DSX.
//!
//! In **Mod-Only** mode (recommended), every XInput call inspects the caller's return address
//! against a lock-free PEB module-range table (explicitly separating `GTA6.exe`'s `.viper`
//! section from original game code!):
//! - Calls from `GTA6.exe` (outside `.viper`) or Windows/GameInput/Vodka/LARP system DLLs
//!   **pass straight through unmodified** — preserving 100% native DualSense haptics, adaptive
//!   triggers, and PlayStation button prompts with zero double-input!
//! - Calls from loaded mod DLLs (`.viper` section, `mods\*.dll`, `*.asi`, `viper_*.dll`, or
//!   manual-mapped mods) receive a live synthesized `XINPUT_STATE` driven at 250 Hz from the
//!   DualSense / DualSense Edge HID reader.

#![cfg_attr(not(all(target_os = "windows", target_arch = "x86_64")), allow(dead_code))]

#[cfg(any(all(target_os = "windows", target_arch = "x86_64"), feature = "test-hook"))]
use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};

use crate::config::Config;
use crate::dualsense_hid::ParsedReport;
use crate::gesture::{InputId, StickMode};

pub const ERROR_SUCCESS: u32 = 0;
pub const ERROR_DEVICE_NOT_CONNECTED: u32 = 1167;

// Standard Microsoft XInput button bitmasks
pub const XINPUT_DPAD_UP: u16 = 0x0001;
pub const XINPUT_DPAD_DOWN: u16 = 0x0002;
pub const XINPUT_DPAD_LEFT: u16 = 0x0004;
pub const XINPUT_DPAD_RIGHT: u16 = 0x0008;
pub const XINPUT_START: u16 = 0x0010;
pub const XINPUT_BACK: u16 = 0x0020;
pub const XINPUT_LEFT_THUMB: u16 = 0x0040;
pub const XINPUT_RIGHT_THUMB: u16 = 0x0080;
pub const XINPUT_LEFT_SHOULDER: u16 = 0x0100;
pub const XINPUT_RIGHT_SHOULDER: u16 = 0x0200;
pub const XINPUT_GUIDE: u16 = 0x0400; // XInputGetStateEx (ordinal 100) only
pub const XINPUT_A: u16 = 0x1000;
pub const XINPUT_B: u16 = 0x2000;
pub const XINPUT_X: u16 = 0x4000;
pub const XINPUT_Y: u16 = 0x8000;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct XInputGamepad {
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub thumb_lx: i16,
    pub thumb_ly: i16,
    pub thumb_rx: i16,
    pub thumb_ry: i16,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct XInputState {
    pub packet_number: u32,
    pub gamepad: XInputGamepad,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct XInputVibration {
    pub left_motor_speed: u16,
    pub right_motor_speed: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct XInputCapabilities {
    pub dev_type: u8,
    pub sub_type: u8,
    pub flags: u16,
    pub gamepad: XInputGamepad,
    pub vibration: XInputVibration,
}

const _: () = {
    assert!(core::mem::size_of::<XInputGamepad>() == 12);
    assert!(core::mem::size_of::<XInputState>() == 16);
    assert!(core::mem::size_of::<XInputVibration>() == 4);
    assert!(core::mem::size_of::<XInputCapabilities>() == 20);
};

/// Operating mode of the Virtual XInput Bridge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum XInputBridgeMode {
    /// Bridge disabled; all XInput calls pass straight through to Windows.
    Off = 0,
    /// Serve virtual Xbox pad ONLY to mod DLLs; GTA VI & system callers pass through unmodified.
    #[default]
    ModOnly = 1,
    /// Serve virtual Xbox pad to ALL callers (including game/runtime) for full XInput testing.
    FullSwap = 2,
}

impl XInputBridgeMode {
    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Off,
            2 => Self::FullSwap,
            _ => Self::ModOnly,
        }
    }

    pub fn parse_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" | "0" | "disabled" => Some(Self::Off),
            "mod" | "mod_only" | "mod-only" | "1" => Some(Self::ModOnly),
            "full" | "full_swap" | "full-swap" | "2" => Some(Self::FullSwap),
            _ => None,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::ModOnly,
            Self::ModOnly => Self::FullSwap,
            Self::FullSwap => Self::Off,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::ModOnly => "Mod-Only (Safe)",
            Self::FullSwap => "Full Swap",
        }
    }
}

/// Slot assignment policy for the virtual Xbox controller (`0..=3`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum XInputSlotPolicy {
    /// Serve Slot 0 when no real Xbox pad is on Slot 0, otherwise use first free slot `1..=3`.
    #[default]
    Auto = 0,
    /// Always override Slot 0 (even if another XInput device is connected on Slot 0).
    AlwaysSlot0 = 1,
    /// Always pick the first disconnected real XInput slot (`0..=3`).
    FirstFree = 2,
}

impl XInputSlotPolicy {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::AlwaysSlot0,
            2 => Self::FirstFree,
            _ => Self::Auto,
        }
    }

    pub fn parse_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" | "0" => Some(Self::Auto),
            "slot0" | "slot_0" | "always_slot0" | "1" => Some(Self::AlwaysSlot0),
            "first_free" | "first-free" | "free" | "2" => Some(Self::FirstFree),
            _ => None,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Auto => Self::AlwaysSlot0,
            Self::AlwaysSlot0 => Self::FirstFree,
            Self::FirstFree => Self::Auto,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto (Slot 0 / Free)",
            Self::AlwaysSlot0 => "Always Slot 0",
            Self::FirstFree => "First Free Slot",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum CallerKind {
    GameExe = 0,
    SystemOrRuntime = 1,
    ModDll = 2,
}

#[derive(Clone, Debug, Default)]
pub struct BridgeStats {
    pub hooked_dlls: u8,
    pub hooked_fns: u8,
    pub mod_calls: u32,
    pub game_bypassed: u32,
    pub served_slot: Option<u32>,
}

/// Converts a DualSense 8-bit stick value (`0..=255`, center `128`) into a signed 16-bit XInput
/// thumbstick axis (`-32768..=32767`). DualSense Y is `0 = Up, 255 = Down`, whereas XInput Y is
/// `+32767 = Up, -32768 = Down`, so pass `invert_y = true` for `ly` and `ry`.
#[inline]
pub fn u8_to_xinput_axis(raw: u8, invert_y: bool) -> i16 {
    if raw == 128 {
        return 0;
    }
    let val: i32 = if raw < 128 {
        // 0 -> -32768, 127 -> -256
        ((raw as i32) - 128) * 256
    } else {
        // 129 -> +258, 255 -> +32767
        (((raw as i32) - 128) * 32767) / 127
    };
    let final_val = if invert_y {
        if val <= -32767 {
            32767
        } else if val >= 32767 {
            -32768
        } else {
            -val
        }
    } else {
        val
    };
    final_val.clamp(i16::MIN as i32, i16::MAX as i32) as i16
}

/// Synthesizes a complete `XINPUT_GAMEPAD` snapshot from a parsed DualSense / DualSense Edge
/// HID report while respecting active remapped button/stick suppressions.
pub fn synthesize_gamepad(
    r: &ParsedReport,
    cfg: &Config,
    menu_blocking: bool,
    include_guide: bool,
) -> XInputGamepad {
    let suppress_btns = cfg.suppress_regular_btns && !(menu_blocking && cfg.pause_in_menus);
    let suppress_sticks = !(menu_blocking && cfg.pause_in_menus);
    let is_suppressed = |id: InputId| -> bool {
        suppress_btns && !cfg.base_binds[id as usize].is_none()
    };

    let mut buttons: u16 = 0;
    if r.dpad_up && !is_suppressed(InputId::DpadUp) { buttons |= XINPUT_DPAD_UP; }
    if r.dpad_down && !is_suppressed(InputId::DpadDown) { buttons |= XINPUT_DPAD_DOWN; }
    if r.dpad_left && !is_suppressed(InputId::DpadLeft) { buttons |= XINPUT_DPAD_LEFT; }
    if r.dpad_right && !is_suppressed(InputId::DpadRight) { buttons |= XINPUT_DPAD_RIGHT; }
    if r.options && !is_suppressed(InputId::Options) { buttons |= XINPUT_START; }
    if r.create && !is_suppressed(InputId::Create) { buttons |= XINPUT_BACK; }
    if r.l3 && !is_suppressed(InputId::L3) { buttons |= XINPUT_LEFT_THUMB; }
    if r.r3 && !is_suppressed(InputId::R3) { buttons |= XINPUT_RIGHT_THUMB; }
    if r.l1 && !is_suppressed(InputId::L1) { buttons |= XINPUT_LEFT_SHOULDER; }
    if r.r1 && !is_suppressed(InputId::R1) { buttons |= XINPUT_RIGHT_SHOULDER; }
    if include_guide && r.ps_home && !is_suppressed(InputId::PsButton) { buttons |= XINPUT_GUIDE; }
    if r.cross && !is_suppressed(InputId::Cross) { buttons |= XINPUT_A; }
    if r.circle && !is_suppressed(InputId::Circle) { buttons |= XINPUT_B; }
    if r.square && !is_suppressed(InputId::Square) { buttons |= XINPUT_X; }
    if r.triangle && !is_suppressed(InputId::Triangle) { buttons |= XINPUT_Y; }

    let left_trigger = if is_suppressed(InputId::L2) {
        0
    } else if r.l2_analog > 0 {
        r.l2_analog
    } else if r.l2 {
        255
    } else {
        0
    };

    let right_trigger = if is_suppressed(InputId::R2) {
        0
    } else if r.r2_analog > 0 {
        r.r2_analog
    } else if r.r2 {
        255
    } else {
        0
    };

    let (thumb_lx, thumb_ly) = if suppress_sticks && cfg.ls_mode != StickMode::Off {
        (0, 0)
    } else {
        (u8_to_xinput_axis(r.lx, false), u8_to_xinput_axis(r.ly, true))
    };

    let (thumb_rx, thumb_ry) = if suppress_sticks && cfg.rs_mode != StickMode::Off {
        (0, 0)
    } else {
        (u8_to_xinput_axis(r.rx, false), u8_to_xinput_axis(r.ry, true))
    };

    XInputGamepad {
        buttons,
        left_trigger,
        right_trigger,
        thumb_lx,
        thumb_ly,
        thumb_rx,
        thumb_ry,
    }
}

/// Decides whether an XInput call should be served by our virtual Xbox controller.
#[inline]
pub fn should_intercept(mode: XInputBridgeMode, caller: CallerKind) -> bool {
    match mode {
        XInputBridgeMode::Off => false,
        XInputBridgeMode::ModOnly => caller == CallerKind::ModDll,
        XInputBridgeMode::FullSwap => true,
    }
}

/// Chooses which XInput user slot (`0..=3`) our virtual DualSense pad occupies.
#[inline]
pub fn resolve_virtual_slot(policy: XInputSlotPolicy, real_connected: [bool; 4]) -> Option<u32> {
    match policy {
        XInputSlotPolicy::AlwaysSlot0 => Some(0),
        XInputSlotPolicy::Auto => {
            if !real_connected[0] {
                Some(0)
            } else {
                (1..4u32).find(|&i| !real_connected[i as usize])
            }
        }
        XInputSlotPolicy::FirstFree => (0..4u32).find(|&i| !real_connected[i as usize]),
    }
}

/// Pure classifier for a PEB module's lowercase full path & base filename.
pub fn classify_module_path(path_lower: &str, base_lower: &str, is_main_exe: bool) -> CallerKind {
    if is_main_exe {
        return CallerKind::GameExe;
    }
    // Explicit mod locations / prefixes always win so mods placed anywhere are served.
    if path_lower.contains("\\mods\\")
        || path_lower.contains("/mods/")
        || base_lower.ends_with(".asi")
        || base_lower.starts_with("viper_")
        || base_lower.starts_with("mod_")
        || base_lower.contains("scripthook")
    {
        return CallerKind::ModDll;
    }
    // Windows OS, driver overlays, DirectX, GameInput, and GTA VI runtime layers pass through.
    if path_lower.contains("\\windows\\system32\\")
        || path_lower.contains("\\windows\\syswow64\\")
        || path_lower.contains("\\windows\\winsxs\\")
        || path_lower.contains("\\windows\\systemapps\\")
        || path_lower.contains("\\windowsapps\\")
        || path_lower.contains("\\steam\\")
        || path_lower.contains("\\discord\\")
        || path_lower.contains("\\nvidia")
        || path_lower.contains("\\rivatuner")
    {
        return CallerKind::SystemOrRuntime;
    }
    const SYSTEM_PREFIXES: &[&str] = &[
        "ntdll",
        "kernel32",
        "kernelbase",
        "user32",
        "gdi32",
        "ole32",
        "combase",
        "ucrtbase",
        "msvcrt",
        "vcruntime",
        "msvcp",
        "advapi32",
        "rpcrt4",
        "sechost",
        "shlwapi",
        "shell32",
        "win32u",
        "xinput",
        "gameinput",
        "dinput",
        "dxgi",
        "d3d",
        "vulkan",
        "opengl32",
        "winmm",
        "hid",
        "setupapi",
        "bink2",
        "oo2core",
        "amd_ags",
        "nvngx",
        "sl.",
        "xgcore",
        "xgame",
        "xcrt",
        "vodka",
        "larp",
        "darner",
        "victory",
        "default_emulator",
        "steam_api",
        "eos",
        "socialclub",
    ];
    for p in SYSTEM_PREFIXES {
        if base_lower.starts_with(p) {
            return CallerKind::SystemOrRuntime;
        }
    }
    // Any other non-system DLL loaded into the game process is treated as a mod DLL.
    CallerKind::ModDll
}

#[derive(Clone, Copy, Debug)]
pub struct ModuleRange {
    pub start: usize,
    pub end: usize,
    pub kind: CallerKind,
}

impl ModuleRange {
    pub const EMPTY: Self = Self { start: 0, end: 0, kind: CallerKind::ModDll };
}

pub const MAX_MODULE_RANGES: usize = 256;

#[derive(Clone, Copy)]
pub struct ModuleRangeTable {
    pub len: usize,
    pub entries: [ModuleRange; MAX_MODULE_RANGES],
}

impl ModuleRangeTable {
    pub const fn empty() -> Self {
        Self {
            len: 0,
            entries: [ModuleRange::EMPTY; MAX_MODULE_RANGES],
        }
    }

    pub fn push(&mut self, start: usize, end: usize, kind: CallerKind) {
        if start < end && self.len < MAX_MODULE_RANGES {
            self.entries[self.len] = ModuleRange { start, end, kind };
            self.len += 1;
        }
    }

    /// Lock-free O(N) range classification; unknown/manual-mapped addresses default to `ModDll`.
    #[inline]
    pub fn classify(&self, addr: usize) -> CallerKind {
        for i in 0..self.len {
            let e = self.entries[i];
            if addr >= e.start && addr < e.end {
                return e.kind;
            }
        }
        CallerKind::ModDll
    }
}

/// Minimal verified x64 instruction length & RIP-relative offset decoder for function prologues.
/// Returns `(insn_len, rip_disp32_offset_within_insn)` or `None` if an unsupported/branch opcode
/// would be unsafe to relocate blindly.
pub fn decode_x64_insn(code: &[u8]) -> Option<(usize, Option<usize>)> {
    if code.is_empty() {
        return None;
    }
    let mut i = 0usize;
    let mut rex = 0u8;
    let mut op_size_override = false;

    // 1. Legacy prefixes
    while i < code.len() && i < 6 {
        match code[i] {
            0x66 => {
                op_size_override = true;
                i += 1;
            }
            0x26 | 0x2E | 0x36 | 0x3E | 0x64 | 0x65 | 0x67 | 0xF0 | 0xF2 | 0xF3 => {
                i += 1;
            }
            _ => break,
        }
    }
    // 2. REX prefix
    if i < code.len() && (0x40..=0x4F).contains(&code[i]) {
        rex = code[i];
        i += 1;
    }
    if i >= code.len() {
        return None;
    }
    let rex_w = (rex & 0x08) != 0;
    let op = code[i];
    i += 1;

    // Helper to decode ModRM + optional SIB + displacement
    let decode_modrm = |idx: usize| -> Option<(usize, Option<usize>)> {
        if idx >= code.len() {
            return None;
        }
        let modrm = code[idx];
        let mut p = idx + 1;
        let md = (modrm >> 6) & 3;
        let rm = modrm & 7;
        let mut rip_off = None;
        if md != 3 && rm == 4 {
            // SIB byte
            if p >= code.len() {
                return None;
            }
            let sib = code[p];
            p += 1;
            if md == 0 && (sib & 7) == 5 {
                p += 4; // disp32
            }
        }
        match md {
            0 => {
                if rm == 5 {
                    rip_off = Some(p);
                    p += 4;
                }
            }
            1 => p += 1,
            2 => p += 4,
            _ => {}
        }
        if p <= code.len() { Some((p, rip_off)) } else { None }
    };

    match op {
        // 1-byte register push/pop, nop, int3
        0x50..=0x5F | 0x90 | 0xCC => Some((i, None)),
        // `mov r64/32, imm` (B8..BF)
        0xB8..=0xBF => {
            let imm = if rex_w { 8 } else if op_size_override { 2 } else { 4 };
            if i + imm <= code.len() { Some((i + imm, None)) } else { None }
        }
        // `mov r8, imm8` (B0..B7)
        0xB0..=0xB7 => {
            if i + 1 <= code.len() { Some((i + 1, None)) } else { None }
        }
        // `push imm8` (6A) / `push imm32` (68)
        0x6A => if i + 1 <= code.len() { Some((i + 1, None)) } else { None },
        0x68 => if i + 4 <= code.len() { Some((i + 4, None)) } else { None },
        // `sub/add/cmp/xor/and/or/test/mov/lea` ModRM-only (no imm)
        0x00..=0x03
        | 0x08..=0x0B
        | 0x20..=0x23
        | 0x28..=0x2B
        | 0x30..=0x33
        | 0x38..=0x3B
        | 0x63
        | 0x84..=0x8B
        | 0x8D => decode_modrm(i),
        // Group 1 `r/m, imm8` (0x80, 0x83) / `r/m, imm32` (0x81)
        0x80 | 0x83 => {
            let (p, rip) = decode_modrm(i)?;
            if p + 1 <= code.len() { Some((p + 1, rip)) } else { None }
        }
        0x81 => {
            let (p, rip) = decode_modrm(i)?;
            let imm = if op_size_override && !rex_w { 2 } else { 4 };
            if p + imm <= code.len() { Some((p + imm, rip)) } else { None }
        }
        // `mov r/m8, imm8` (C6) / `mov r/m, imm32` (C7)
        0xC6 => {
            let (p, rip) = decode_modrm(i)?;
            if p + 1 <= code.len() { Some((p + 1, rip)) } else { None }
        }
        0xC7 => {
            let (p, rip) = decode_modrm(i)?;
            let imm = if op_size_override && !rex_w { 2 } else { 4 };
            if p + imm <= code.len() { Some((p + imm, rip)) } else { None }
        }
        // `test r/m, imm` / unary group F6/F7
        0xF6 => {
            let reg = (code.get(i).copied()? >> 3) & 7;
            let (p, rip) = decode_modrm(i)?;
            let imm = if reg == 0 || reg == 1 { 1 } else { 0 };
            if p + imm <= code.len() { Some((p + imm, rip)) } else { None }
        }
        0xF7 => {
            let reg = (code.get(i).copied()? >> 3) & 7;
            let (p, rip) = decode_modrm(i)?;
            let imm = if reg == 0 || reg == 1 {
                if op_size_override && !rex_w { 2 } else { 4 }
            } else {
                0
            };
            if p + imm <= code.len() { Some((p + imm, rip)) } else { None }
        }
        // Group 5 (`inc/dec/call/jmp/push r/m64`, notably `FF 25 disp32` IAT jmp thunk!)
        0xFF => {
            let reg = (code.get(i).copied()? >> 3) & 7;
            // Allow push (6), inc (0), dec (1), indirect jmp (4), indirect call (2)
            if matches!(reg, 0 | 1 | 2 | 4 | 6) {
                decode_modrm(i)
            } else {
                None
            }
        }
        // `call rel32` (E8) / `jmp rel32` (E9)
        0xE8 | 0xE9 => {
            if i + 4 <= code.len() {
                Some((i + 4, Some(i)))
            } else {
                None
            }
        }
        // `al/eax, imm` (`cmp`, `test`, `add`, `sub`)
        0x04 | 0x0C | 0x24 | 0x2C | 0x34 | 0x3C | 0xA8 => {
            if i + 1 <= code.len() { Some((i + 1, None)) } else { None }
        }
        0x05 | 0x0D | 0x25 | 0x2D | 0x35 | 0x3D | 0xA9 => {
            let imm = if op_size_override && !rex_w { 2 } else { 4 };
            if i + imm <= code.len() { Some((i + imm, None)) } else { None }
        }
        // 2-byte opcodes `0F xx` (multi-byte NOP `0F 1F`, `movzx`/`movsx` `0F B6/B7/BE/BF`, `cmov` `0F 40..4F`, `endbr64` `F3 0F 1E FA`)
        0x0F => {
            let op2 = *code.get(i)?;
            i += 1;
            match op2 {
                0x1E | 0x1F | 0x40..=0x4F | 0xB6 | 0xB7 | 0xBE | 0xBF | 0xAF => decode_modrm(i),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Relocates `min_bytes` of prologue instructions from `src_addr` into `dst_addr` (must be within
/// ±2 GiB of `src_addr` for RIP-relative fixups!). Returns `(copied_len, relocated_bytes)`.
pub fn relocate_prologue(src_addr: usize, src_bytes: &[u8], dst_addr: usize, min_bytes: usize) -> Option<(usize, Vec<u8>)> {
    let mut off = 0usize;
    let mut out = Vec::with_capacity(min_bytes + 16);
    while off < min_bytes {
        let (len, rip_off) = decode_x64_insn(&src_bytes[off..])?;
        let insn_start = out.len();
        out.extend_from_slice(&src_bytes[off..off + len]);
        if let Some(ro) = rip_off {
            let disp_pos = insn_start + ro;
            let orig_disp = i32::from_le_bytes([
                out[disp_pos],
                out[disp_pos + 1],
                out[disp_pos + 2],
                out[disp_pos + 3],
            ]);
            let orig_next_rip = src_addr.wrapping_add(off + len) as i128;
            let target = orig_next_rip + (orig_disp as i128);
            let new_next_rip = dst_addr.wrapping_add(insn_start + len) as i128;
            let new_disp = i32::try_from(target - new_next_rip).ok()?;
            out[disp_pos..disp_pos + 4].copy_from_slice(&new_disp.to_le_bytes());
        }
        off += len;
    }
    Some((off, out))
}

// ============================================================================
// Shared lock-free live state updated at 250 Hz by worker.rs
// ============================================================================

static BRIDGE_MODE: AtomicU8 = AtomicU8::new(XInputBridgeMode::ModOnly as u8);
static SLOT_POLICY: AtomicU8 = AtomicU8::new(XInputSlotPolicy::Auto as u8);
static DS_CONNECTED: AtomicBool = AtomicBool::new(false);
static PACKET_NUM: AtomicU32 = AtomicU32::new(1);
static SERVED_SLOT: AtomicU8 = AtomicU8::new(255);
static MOD_CALLS: AtomicU32 = AtomicU32::new(0);
static GAME_BYPASSED: AtomicU32 = AtomicU32::new(0);
static HOOKED_DLLS: AtomicU8 = AtomicU8::new(0);
static HOOKED_FNS: AtomicU8 = AtomicU8::new(0);

// Lock-free seqlock carrying both standard and Ex (with Guide) synthesized gamepads
struct LivePadCell {
    seq: AtomicU32,
    std_pad: core::cell::UnsafeCell<XInputGamepad>,
    ex_pad: core::cell::UnsafeCell<XInputGamepad>,
}
unsafe impl Sync for LivePadCell {}

static LIVE_PAD: LivePadCell = LivePadCell {
    seq: AtomicU32::new(0),
    std_pad: core::cell::UnsafeCell::new(XInputGamepad {
        buttons: 0,
        left_trigger: 0,
        right_trigger: 0,
        thumb_lx: 0,
        thumb_ly: 0,
        thumb_rx: 0,
        thumb_ry: 0,
    }),
    ex_pad: core::cell::UnsafeCell::new(XInputGamepad {
        buttons: 0,
        left_trigger: 0,
        right_trigger: 0,
        thumb_lx: 0,
        thumb_ly: 0,
        thumb_rx: 0,
        thumb_ry: 0,
    }),
};

pub fn update_live_state(connected: bool, r: &ParsedReport, cfg: &Config, menu_blocking: bool) {
    BRIDGE_MODE.store(cfg.xinput_bridge_mode as u8, Ordering::Release);
    SLOT_POLICY.store(cfg.xinput_slot_policy as u8, Ordering::Release);
    DS_CONNECTED.store(connected, Ordering::Release);
    if !connected || !cfg.enabled {
        return;
    }
    let std_pad = synthesize_gamepad(r, cfg, menu_blocking, false);
    let ex_pad = synthesize_gamepad(r, cfg, menu_blocking, true);

    let s = LIVE_PAD.seq.load(Ordering::Relaxed);
    LIVE_PAD.seq.store(s.wrapping_add(1), Ordering::Release); // odd = writing
    unsafe {
        let prev = *LIVE_PAD.ex_pad.get();
        *LIVE_PAD.std_pad.get() = std_pad;
        *LIVE_PAD.ex_pad.get() = ex_pad;
        if prev != ex_pad {
            PACKET_NUM.fetch_add(1, Ordering::Relaxed);
        }
    }
    LIVE_PAD.seq.store(s.wrapping_add(2), Ordering::Release); // even = stable
}

#[inline]
fn read_live_pad(include_guide: bool) -> (u32, XInputGamepad) {
    for _ in 0..8 {
        let s1 = LIVE_PAD.seq.load(Ordering::Acquire);
        if (s1 & 1) != 0 {
            core::hint::spin_loop();
            continue;
        }
        let pad = unsafe {
            if include_guide {
                *LIVE_PAD.ex_pad.get()
            } else {
                *LIVE_PAD.std_pad.get()
            }
        };
        let pkt = PACKET_NUM.load(Ordering::Relaxed);
        let s2 = LIVE_PAD.seq.load(Ordering::Acquire);
        if s1 == s2 {
            return (pkt, pad);
        }
    }
    (PACKET_NUM.load(Ordering::Relaxed), XInputGamepad::default())
}

pub fn stats() -> BridgeStats {
    let slot = SERVED_SLOT.load(Ordering::Relaxed);
    BridgeStats {
        hooked_dlls: HOOKED_DLLS.load(Ordering::Relaxed),
        hooked_fns: HOOKED_FNS.load(Ordering::Relaxed),
        mod_calls: MOD_CALLS.load(Ordering::Relaxed),
        game_bypassed: GAME_BYPASSED.load(Ordering::Relaxed),
        served_slot: if slot < 4 { Some(slot as u32) } else { None },
    }
}

// ============================================================================
// Windows x64 PEB Module Scanner & Detour Engine
// ============================================================================

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod win_bridge {
    use super::*;
    #[cfg(feature = "test-hook")]
    use alloc::format;
    use core::cell::UnsafeCell;
    use core::ffi::c_void;
    use core::sync::atomic::AtomicUsize;
    use viper_rt::win32::{
        self, MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_READWRITE,
    };

    const MAX_DLL_SLOTS: usize = 4; // xinput1_4, xinput1_3, xinput9_1_0 + optional test slot
    const PAGE_LEN: usize = 4096;

    // Double-buffered lock-free module range table
    struct RangeBank(UnsafeCell<[ModuleRangeTable; 2]>);
    unsafe impl Sync for RangeBank {}
    static RANGES: RangeBank = RangeBank(UnsafeCell::new([
        ModuleRangeTable::empty(),
        ModuleRangeTable::empty(),
    ]));
    static ACTIVE_RANGE_IDX: AtomicUsize = AtomicUsize::new(0);

    #[inline]
    fn classify_ret_addr(ret_addr: usize) -> CallerKind {
        let idx = ACTIVE_RANGE_IDX.load(Ordering::Acquire) & 1;
        unsafe { (&(*RANGES.0.get())[idx]).classify(ret_addr) }
    }

    #[repr(C)]
    struct ListEntry {
        flink: *const ListEntry,
        blink: *const ListEntry,
    }

    #[repr(C)]
    struct UnicodeString {
        length: u16,
        maximum_length: u16,
        _pad: u32,
        buffer: *const u16,
    }

    #[repr(C)]
    struct LdrDataTableEntry {
        in_load_order: ListEntry,
        in_memory_order: ListEntry,
        in_init_order: ListEntry,
        dll_base: *const u8,
        entry_point: *const c_void,
        size_of_image: u32,
        _pad0: u32,
        full_dll_name: UnicodeString,
        base_dll_name: UnicodeString,
    }

    fn utf16_to_ascii_lower(us: &UnicodeString) -> String {
        if us.buffer.is_null() || us.length == 0 {
            return String::new();
        }
        let n = (us.length as usize / 2).min(512);
        let mut s = String::with_capacity(n);
        for i in 0..n {
            let ch = unsafe { *us.buffer.add(i) };
            if ch == 0 {
                break;
            }
            if ch < 128 {
                s.push((ch as u8).to_ascii_lowercase() as char);
            } else {
                s.push('?');
            }
        }
        s
    }

    unsafe fn read_peb_ldr_head() -> Option<*const ListEntry> {
        let peb: *const u8;
        core::arch::asm!("mov {}, gs:[0x60]", out(reg) peb, options(nostack, pure, readonly));
        if peb.is_null() {
            return None;
        }
        let ldr = *(peb.add(0x18) as *const *const u8);
        if ldr.is_null() {
            return None;
        }
        Some(ldr.add(0x10) as *const ListEntry) // InLoadOrderModuleList
    }

    /// Finds any `.viper` PE section inside the main executable so VIper mods mapped into `.viper`
    /// are classified as `CallerKind::ModDll`, while original game code stays `CallerKind::GameExe`.
    unsafe fn find_viper_section(base: *const u8, image_size: usize) -> Option<(usize, usize)> {
        if base.is_null() || image_size < 0x1000 {
            return None;
        }
        if *(base as *const u16) != 0x5A4D {
            return None;
        }
        let e_lfanew = *(base.add(0x3C) as *const u32) as usize;
        if e_lfanew + 0x108 > image_size {
            return None;
        }
        let nt = base.add(e_lfanew);
        if *(nt as *const u32) != 0x0000_4550 {
            return None;
        }
        let num_sections = *(nt.add(6) as *const u16) as usize;
        let opt_hdr_size = *(nt.add(20) as *const u16) as usize;
        let sec_start = e_lfanew + 24 + opt_hdr_size;
        if sec_start + num_sections * 40 > image_size {
            return None;
        }
        for s in 0..num_sections.min(64) {
            let sh = base.add(sec_start + s * 40);
            let name = core::slice::from_raw_parts(sh, 8);
            if &name[..6] == b".viper" {
                let vsize = *(sh.add(8) as *const u32) as usize;
                let va = *(sh.add(12) as *const u32) as usize;
                let raw_size = *(sh.add(16) as *const u32) as usize;
                let span = vsize.max(raw_size);
                if va > 0 && span > 0 {
                    return Some((base as usize + va, base as usize + va + span));
                }
            }
        }
        None
    }

    /// Refreshes the lock-free PEB module range table (called on home thread every ~4s and at init).
    pub fn refresh_module_ranges() {
        let next_idx = (ACTIVE_RANGE_IDX.load(Ordering::Acquire) + 1) & 1;
        let mut table = ModuleRangeTable::empty();

        // 1. Always register GTA VI's own mapped image (`viper::hooks::game_base()`) first!
        //    Works identically on standard Windows, Vodka, LARP, Darner, VIctory, and headless runtimes
        //    even when the launcher/host maps `game_scarlett_master.exe` outside PEB entry 0.
        let gbase = viper::hooks::game_base();
        if gbase != 0 {
            let base_ptr = gbase as *const u8;
            let pe_size = unsafe {
                if *(base_ptr as *const u16) == 0x5A4D {
                    let e_lfanew = *(base_ptr.add(0x3C) as *const u32) as usize;
                    let nt = base_ptr.add(e_lfanew);
                    if *(nt as *const u32) == 0x0000_4550 {
                        *(nt.add(0x50) as *const u32) as usize
                    } else {
                        viper::hooks::game_size()
                    }
                } else {
                    viper::hooks::game_size()
                }
            };
            let gsize = pe_size.max(viper::hooks::game_size());
            let gend = gbase.saturating_add(gsize);
            if let Some((vs, ve)) = unsafe { find_viper_section(base_ptr, gsize) } {
                table.push(gbase, vs.min(gend), CallerKind::GameExe);
                table.push(vs, ve.min(gend), CallerKind::ModDll);
                if ve < gend {
                    table.push(ve, gend, CallerKind::GameExe);
                }
            } else {
                table.push(gbase, gend, CallerKind::GameExe);
            }
        }

        // 2. Walk PEB.Ldr.InLoadOrderModuleList for all other loaded EXEs/DLLs.
        if let Some(head) = unsafe { read_peb_ldr_head() } {
            let mut cur = unsafe { (*head).flink };
            let mut count = 0usize;
            while !cur.is_null() && cur != head && count < MAX_MODULE_RANGES {
                let entry = cur as *const LdrDataTableEntry;
                let base = unsafe { (*entry).dll_base };
                let size = unsafe { (*entry).size_of_image as usize };
                if !base.is_null() && size > 0 && (base as usize) != gbase {
                    let is_main = count == 0;
                    let start = base as usize;
                    let end = start.saturating_add(size);
                    if is_main {
                        if let Some((vs, ve)) = unsafe { find_viper_section(base, size) } {
                            table.push(start, vs.min(end), CallerKind::GameExe);
                            table.push(vs, ve.min(end), CallerKind::ModDll);
                            if ve < end {
                                table.push(ve, end, CallerKind::GameExe);
                            }
                        } else {
                            table.push(start, end, CallerKind::GameExe);
                        }
                    } else {
                        let full = utf16_to_ascii_lower(unsafe { &(*entry).full_dll_name });
                        let name = utf16_to_ascii_lower(unsafe { &(*entry).base_dll_name });
                        let kind = classify_module_path(&full, &name, false);
                        table.push(start, end, kind);
                    }
                }
                cur = unsafe { (*cur).flink };
                count += 1;
            }
        }

        unsafe {
            (*RANGES.0.get())[next_idx] = table;
        }
        ACTIVE_RANGE_IDX.store(next_idx, Ordering::Release);
    }

    /// Resolves an export by ASCII name OR ordinal from a loaded PE DLL without static imports.
    /// Returns `None` for forwarded exports (string inside export directory).
    unsafe fn resolve_pe_export(base: *const u8, name: Option<&str>, ordinal: Option<u16>) -> Option<usize> {
        if base.is_null() || *(base as *const u16) != 0x5A4D {
            return None;
        }
        let e_lfanew = *(base.add(0x3C) as *const u32) as usize;
        let nt = base.add(e_lfanew);
        if *(nt as *const u32) != 0x0000_4550 {
            return None;
        }
        let exp_rva = *(nt.add(0x88) as *const u32) as usize;
        let exp_size = *(nt.add(0x8C) as *const u32) as usize;
        if exp_rva == 0 || exp_size == 0 {
            return None;
        }
        let exp = base.add(exp_rva);
        let ord_base = *(exp.add(0x10) as *const u32);
        let num_funcs = *(exp.add(0x14) as *const u32) as usize;
        let num_names = *(exp.add(0x18) as *const u32) as usize;
        let funcs = base.add(*(exp.add(0x1C) as *const u32) as usize) as *const u32;
        let names = base.add(*(exp.add(0x20) as *const u32) as usize) as *const u32;
        let ords = base.add(*(exp.add(0x24) as *const u32) as usize) as *const u16;

        let fn_idx = if let Some(ord) = ordinal {
            let o = ord as u32;
            if o < ord_base {
                return None;
            }
            (o - ord_base) as usize
        } else if let Some(want) = name {
            let mut found = None;
            for i in 0..num_names {
                let n_ptr = base.add(*names.add(i) as usize);
                let mut k = 0usize;
                let wb = want.as_bytes();
                while k < wb.len() && *n_ptr.add(k) == wb[k] {
                    k += 1;
                }
                if k == wb.len() && *n_ptr.add(k) == 0 {
                    found = Some(*ords.add(i) as usize);
                    break;
                }
            }
            found?
        } else {
            return None;
        };

        if fn_idx >= num_funcs {
            return None;
        }
        let fn_rva = *funcs.add(fn_idx) as usize;
        if fn_rva == 0 || (fn_rva >= exp_rva && fn_rva < exp_rva + exp_size) {
            return None; // Forwarded export (e.g. api-ms-*) -> do not patch!
        }
        Some(base as usize + fn_rva)
    }

    fn alloc_near(base: usize, size: usize) -> Option<*mut u8> {
        let api = win32::api()?;
        const STEP: usize = 64 * 1024;
        const MAX_DIST: usize = 0x7000_0000;
        let start_hi = (base.saturating_add(size) + STEP - 1) & !(STEP - 1);
        for step in 0..(MAX_DIST / STEP) {
            let addr = start_hi.saturating_add(step * STEP);
            let p = unsafe {
                (api.virtual_alloc)(addr as *const c_void, PAGE_LEN, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE)
            };
            if !p.is_null() {
                return Some(p.cast());
            }
            if let Some(lo) = base.checked_sub((step + 1) * STEP) {
                if lo >= 0x10000 {
                    let p = unsafe {
                        (api.virtual_alloc)(lo as *const c_void, PAGE_LEN, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE)
                    };
                    if !p.is_null() {
                        return Some(p.cast());
                    }
                }
            }
        }
        None
    }

    #[derive(Clone, Copy)]
    struct HookedFn {
        target: usize,
        trampoline: usize,
        orig_len: usize,
        orig_bytes: [u8; 16],
    }

    impl HookedFn {
        const EMPTY: Self = Self {
            target: 0,
            trampoline: 0,
            orig_len: 0,
            orig_bytes: [0u8; 16],
        };
    }

    #[derive(Clone, Copy)]
    struct DllHookSlot {
        base: usize,
        relay_page: usize,
        relay_used: usize,
        get_state: HookedFn,
        get_state_ex: HookedFn,
        set_state: HookedFn,
        get_caps: HookedFn,
    }

    impl DllHookSlot {
        const EMPTY: Self = Self {
            base: 0,
            relay_page: 0,
            relay_used: 0,
            get_state: HookedFn::EMPTY,
            get_state_ex: HookedFn::EMPTY,
            set_state: HookedFn::EMPTY,
            get_caps: HookedFn::EMPTY,
        };
    }

    struct SlotsCell(UnsafeCell<[DllHookSlot; MAX_DLL_SLOTS]>);
    unsafe impl Sync for SlotsCell {}
    static SLOTS: SlotsCell = SlotsCell(UnsafeCell::new([DllHookSlot::EMPTY; MAX_DLL_SLOTS]));
    static SLOT_COUNT: AtomicUsize = AtomicUsize::new(0);

    type FnGetState = unsafe extern "system" fn(u32, *mut XInputState) -> u32;
    type FnSetState = unsafe extern "system" fn(u32, *const XInputVibration) -> u32;
    type FnGetCaps = unsafe extern "system" fn(u32, u32, *mut XInputCapabilities) -> u32;

    #[inline]
    unsafe fn probe_real_slots(orig_get_state: usize) -> [bool; 4] {
        let mut conn = [false; 4];
        if orig_get_state == 0 {
            return conn;
        }
        let f: FnGetState = core::mem::transmute(orig_get_state);
        for i in 0..4u32 {
            let mut st = XInputState::default();
            conn[i as usize] = f(i, &mut st) == ERROR_SUCCESS;
        }
        conn
    }

    unsafe fn pick_slot_for_call(orig_get_state: usize) -> Option<u32> {
        let policy = XInputSlotPolicy::from_u8(SLOT_POLICY.load(Ordering::Acquire));
        let real = if policy == XInputSlotPolicy::AlwaysSlot0 {
            [false; 4]
        } else {
            probe_real_slots(orig_get_state)
        };
        let s = resolve_virtual_slot(policy, real);
        SERVED_SLOT.store(s.map(|v| v as u8).unwrap_or(255), Ordering::Relaxed);
        s
    }

    unsafe extern "system" fn handle_get_state_inner(
        user_index: u32,
        out_state: *mut XInputState,
        ret_addr: usize,
        slot_idx: u32,
        include_guide: bool,
    ) -> u32 {
        let slot = &(*SLOTS.0.get())[(slot_idx as usize).min(MAX_DLL_SLOTS - 1)];
        let orig = if include_guide {
            slot.get_state_ex.trampoline
        } else {
            slot.get_state.trampoline
        };

        let mode = XInputBridgeMode::from_u8(BRIDGE_MODE.load(Ordering::Acquire));
        let connected = DS_CONNECTED.load(Ordering::Acquire);
        if mode != XInputBridgeMode::Off && connected && user_index < 4 {
            let caller = classify_ret_addr(ret_addr);
            if should_intercept(mode, caller) {
                if let Some(vslot) = pick_slot_for_call(slot.get_state.trampoline) {
                    if user_index == vslot {
                        MOD_CALLS.fetch_add(1, Ordering::Relaxed);
                        if !out_state.is_null() {
                            let (pkt, pad) = read_live_pad(include_guide);
                            (*out_state).packet_number = pkt;
                            (*out_state).gamepad = pad;
                        }
                        return ERROR_SUCCESS;
                    }
                }
            } else {
                GAME_BYPASSED.fetch_add(1, Ordering::Relaxed);
            }
        }

        if orig != 0 {
            let f: FnGetState = core::mem::transmute(orig);
            f(user_index, out_state)
        } else {
            ERROR_DEVICE_NOT_CONNECTED
        }
    }

    unsafe extern "system" fn hook_get_state(user_index: u32, out_state: *mut XInputState, ret_addr: usize, slot_idx: u32) -> u32 {
        handle_get_state_inner(user_index, out_state, ret_addr, slot_idx, false)
    }

    unsafe extern "system" fn hook_get_state_ex(user_index: u32, out_state: *mut XInputState, ret_addr: usize, slot_idx: u32) -> u32 {
        handle_get_state_inner(user_index, out_state, ret_addr, slot_idx, true)
    }

    unsafe extern "system" fn hook_set_state(user_index: u32, vib: *const XInputVibration, ret_addr: usize, slot_idx: u32) -> u32 {
        let slot = &(*SLOTS.0.get())[(slot_idx as usize).min(MAX_DLL_SLOTS - 1)];
        let mode = XInputBridgeMode::from_u8(BRIDGE_MODE.load(Ordering::Acquire));
        let connected = DS_CONNECTED.load(Ordering::Acquire);
        if mode != XInputBridgeMode::Off && connected && user_index < 4 {
            let caller = classify_ret_addr(ret_addr);
            if should_intercept(mode, caller) {
                let vslot = SERVED_SLOT.load(Ordering::Relaxed);
                if vslot < 4 && user_index == vslot as u32 {
                    // Swallow mod rumble silently so native DualSense haptics stay untouched!
                    return ERROR_SUCCESS;
                }
            }
        }
        if slot.set_state.trampoline != 0 {
            let f: FnSetState = core::mem::transmute(slot.set_state.trampoline);
            f(user_index, vib)
        } else {
            ERROR_DEVICE_NOT_CONNECTED
        }
    }

    unsafe fn handle_get_caps_inner(
        user_index: u32,
        flags: u32,
        out_caps: *mut XInputCapabilities,
        ret_addr: usize,
        slot_idx: usize,
    ) -> u32 {
        let slot = &(*SLOTS.0.get())[slot_idx.min(MAX_DLL_SLOTS - 1)];
        let mode = XInputBridgeMode::from_u8(BRIDGE_MODE.load(Ordering::Acquire));
        let connected = DS_CONNECTED.load(Ordering::Acquire);
        if mode != XInputBridgeMode::Off && connected && user_index < 4 {
            let caller = classify_ret_addr(ret_addr);
            if should_intercept(mode, caller) {
                if let Some(vslot) = pick_slot_for_call(slot.get_state.trampoline) {
                    if user_index == vslot {
                        if !out_caps.is_null() {
                            *out_caps = XInputCapabilities {
                                dev_type: 0x01, // XINPUT_DEVTYPE_GAMEPAD
                                sub_type: 0x01, // XINPUT_DEVSUBTYPE_GAMEPAD
                                flags: 0,
                                gamepad: XInputGamepad {
                                    buttons: 0xF3FF,
                                    left_trigger: 0xFF,
                                    right_trigger: 0xFF,
                                    thumb_lx: -64,
                                    thumb_ly: -64,
                                    thumb_rx: -64,
                                    thumb_ry: -64,
                                },
                                vibration: XInputVibration {
                                    left_motor_speed: 0xFF,
                                    right_motor_speed: 0xFF,
                                },
                            };
                        }
                        return ERROR_SUCCESS;
                    }
                }
            }
        }
        if slot.get_caps.trampoline != 0 {
            let f: FnGetCaps = core::mem::transmute(slot.get_caps.trampoline);
            f(user_index, flags, out_caps)
        } else {
            ERROR_DEVICE_NOT_CONNECTED
        }
    }

    unsafe extern "system" fn hook_get_caps_0(u: u32, f: u32, c: *mut XInputCapabilities, ret: usize) -> u32 {
        handle_get_caps_inner(u, f, c, ret, 0)
    }
    unsafe extern "system" fn hook_get_caps_1(u: u32, f: u32, c: *mut XInputCapabilities, ret: usize) -> u32 {
        handle_get_caps_inner(u, f, c, ret, 1)
    }
    unsafe extern "system" fn hook_get_caps_2(u: u32, f: u32, c: *mut XInputCapabilities, ret: usize) -> u32 {
        handle_get_caps_inner(u, f, c, ret, 2)
    }
    unsafe extern "system" fn hook_get_caps_3(u: u32, f: u32, c: *mut XInputCapabilities, ret: usize) -> u32 {
        handle_get_caps_inner(u, f, c, ret, 3)
    }

    fn caps_handler_for(slot_idx: usize) -> usize {
        match slot_idx {
            0 => hook_get_caps_0 as *const c_void as usize,
            1 => hook_get_caps_1 as *const c_void as usize,
            2 => hook_get_caps_2 as *const c_void as usize,
            _ => hook_get_caps_3 as *const c_void as usize,
        }
    }

    /// Installs a 5-byte `E9 rel32` detour on `target` using `relay_page` for both the caller-capture
    /// entry stub and the relocated original-prologue trampoline.
    unsafe fn install_fn_detour(
        target: usize,
        relay_page: usize,
        relay_used: &mut usize,
        handler: usize,
        slot_idx: u32,
        is_three_arg: bool,
    ) -> Option<HookedFn> {
        let api = win32::api()?;
        if target == 0 || relay_page == 0 || *relay_used + 128 > PAGE_LEN {
            return None;
        }
        // Read up to 24 prologue bytes safely
        let mut orig_buf = [0u8; 24];
        core::ptr::copy_nonoverlapping(target as *const u8, orig_buf.as_mut_ptr(), 24);
        // If already starts with our JMP or int3, skip
        if orig_buf[0] == 0xCC {
            return None;
        }

        // 1. Write caller-capture stub on relay_page
        let stub_addr = relay_page + *relay_used;
        let mut stub = [0xCCu8; 32];
        let stub_len = if !is_three_arg {
            // mov r8, [rsp]; mov r9d, slot_idx; mov rax, handler; jmp rax  (22 bytes)
            stub[0..4].copy_from_slice(&[0x4C, 0x8B, 0x04, 0x24]);
            stub[4..6].copy_from_slice(&[0x41, 0xB9]);
            stub[6..10].copy_from_slice(&slot_idx.to_le_bytes());
            stub[10..12].copy_from_slice(&[0x48, 0xB8]);
            stub[12..20].copy_from_slice(&(handler as u64).to_le_bytes());
            stub[20..22].copy_from_slice(&[0xFF, 0xE0]);
            22
        } else {
            // mov r9, [rsp]; mov rax, handler; jmp rax  (16 bytes)
            stub[0..4].copy_from_slice(&[0x4C, 0x8B, 0x0C, 0x24]);
            stub[4..6].copy_from_slice(&[0x48, 0xB8]);
            stub[6..14].copy_from_slice(&(handler as u64).to_le_bytes());
            stub[14..16].copy_from_slice(&[0xFF, 0xE0]);
            16
        };

        // Ensure relay_page is writable while constructing stub + trampoline
        let mut old_r = 0u32;
        if (api.virtual_protect)(relay_page as *const c_void, PAGE_LEN, PAGE_EXECUTE_READWRITE, &mut old_r) == 0 {
            return None;
        }

        // Verify 5-byte rel32 reaches from `target` to `stub_addr`
        let jmp_disp = i32::try_from(stub_addr as i128 - (target.wrapping_add(5) as i128)).ok()?;

        // 2. Relocate >= 5 bytes of prologue to trampoline right after stub (16-byte aligned)
        let tramp_off = (*relay_used + stub_len + 15) & !15;
        let tramp_addr = relay_page + tramp_off;
        let (copied_len, mut tramp_code) = relocate_prologue(target, &orig_buf, tramp_addr, 5)?;
        if copied_len > 16 || tramp_off + tramp_code.len() + 16 > PAGE_LEN {
            return None;
        }
        // Append `jmp qword ptr [rip + 0]` back to `target + copied_len`
        let resume = (target + copied_len) as u64;
        tramp_code.extend_from_slice(&[0xFF, 0x25, 0, 0, 0, 0]);
        tramp_code.extend_from_slice(&resume.to_le_bytes());

        core::ptr::copy_nonoverlapping(stub.as_ptr(), stub_addr as *mut u8, stub_len);
        core::ptr::copy_nonoverlapping(tramp_code.as_ptr(), tramp_addr as *mut u8, tramp_code.len());
        *relay_used = (tramp_off + tramp_code.len() + 15) & !15;

        let proc_h = (api.get_current_process)();
        (api.flush_instruction_cache)(proc_h, relay_page as *const c_void, PAGE_LEN);

        // 3. Patch 5-byte `E9 rel32` into `target`
        let mut old_t = 0u32;
        if (api.virtual_protect)(target as *const c_void, copied_len, PAGE_EXECUTE_READWRITE, &mut old_t) == 0 {
            return None;
        }
        let mut patch = [0x90u8; 16];
        patch[0] = 0xE9;
        patch[1..5].copy_from_slice(&jmp_disp.to_le_bytes());
        core::ptr::copy_nonoverlapping(patch.as_ptr(), target as *mut u8, copied_len);
        let mut _dummy = 0u32;
        (api.virtual_protect)(target as *const c_void, copied_len, old_t, &mut _dummy);
        (api.flush_instruction_cache)(proc_h, target as *const c_void, copied_len);

        let mut saved = [0u8; 16];
        saved[..copied_len].copy_from_slice(&orig_buf[..copied_len]);

        Some(HookedFn {
            target,
            trampoline: tramp_addr,
            orig_len: copied_len,
            orig_bytes: saved,
        })
    }

    unsafe fn restore_fn(h: &mut HookedFn) {
        if h.target == 0 || h.orig_len == 0 {
            return;
        }
        if let Some(api) = win32::api() {
            let mut old = 0u32;
            if (api.virtual_protect)(h.target as *const c_void, h.orig_len, PAGE_EXECUTE_READWRITE, &mut old) != 0 {
                core::ptr::copy_nonoverlapping(h.orig_bytes.as_ptr(), h.target as *mut u8, h.orig_len);
                let mut _d = 0u32;
                (api.virtual_protect)(h.target as *const c_void, h.orig_len, old, &mut _d);
                let proc_h = (api.get_current_process)();
                (api.flush_instruction_cache)(proc_h, h.target as *const c_void, h.orig_len);
            }
        }
        *h = HookedFn::EMPTY;
    }

    fn is_target_xinput_dll(base_lower: &str) -> bool {
        matches!(base_lower, "xinput1_4.dll" | "xinput1_3.dll" | "xinput9_1_0.dll")
    }

    /// Scans PEB for any newly loaded `xinput1_4.dll` / `xinput1_3.dll` / `xinput9_1_0.dll` and
    /// installs clean detours on `XInputGetState`, `XInputGetStateEx` (ord 100), `XInputSetState`,
    /// and `XInputGetCapabilities`. Safe to call repeatedly (idempotent).
    pub fn install_or_rescan() {
        refresh_module_ranges();
        let Some(head) = (unsafe { read_peb_ldr_head() }) else {
            return;
        };

        let mut cur = unsafe { (*head).flink };
        let mut steps = 0usize;
        while !cur.is_null() && cur != head && steps < MAX_MODULE_RANGES {
            let entry = cur as *const LdrDataTableEntry;
            let base = unsafe { (*entry).dll_base };
            let size = unsafe { (*entry).size_of_image as usize };
            let name = utf16_to_ascii_lower(unsafe { &(*entry).base_dll_name });
            if !base.is_null() && size > 0 && is_target_xinput_dll(&name) {
                let b_addr = base as usize;
                let count = SLOT_COUNT.load(Ordering::Acquire);
                let already = (0..count).any(|i| unsafe { (*SLOTS.0.get())[i].base == b_addr });
                if !already && count < MAX_DLL_SLOTS {
                    if let Some(relay) = alloc_near(b_addr, size) {
                        let slot_idx = count;
                        let mut slot = DllHookSlot::EMPTY;
                        slot.base = b_addr;
                        slot.relay_page = relay as usize;
                        let mut fns = 0u8;

                        unsafe {
                            let gs_addr = resolve_pe_export(base, Some("XInputGetState"), None);
                            let ex_addr = resolve_pe_export(base, None, Some(100))
                                .filter(|&a| Some(a) != gs_addr);
                            let ss_addr = resolve_pe_export(base, Some("XInputSetState"), None);
                            let gc_addr = resolve_pe_export(base, Some("XInputGetCapabilities"), None);

                            if let Some(a) = gs_addr {
                                if let Some(h) = install_fn_detour(
                                    a,
                                    slot.relay_page,
                                    &mut slot.relay_used,
                                    hook_get_state as *const c_void as usize,
                                    slot_idx as u32,
                                    false,
                                ) {
                                    slot.get_state = h;
                                    fns += 1;
                                }
                            }
                            if let Some(a) = ex_addr {
                                if let Some(h) = install_fn_detour(
                                    a,
                                    slot.relay_page,
                                    &mut slot.relay_used,
                                    hook_get_state_ex as *const c_void as usize,
                                    slot_idx as u32,
                                    false,
                                ) {
                                    slot.get_state_ex = h;
                                    fns += 1;
                                }
                            }
                            if let Some(a) = ss_addr {
                                if let Some(h) = install_fn_detour(
                                    a,
                                    slot.relay_page,
                                    &mut slot.relay_used,
                                    hook_set_state as *const c_void as usize,
                                    slot_idx as u32,
                                    false,
                                ) {
                                    slot.set_state = h;
                                    fns += 1;
                                }
                            }
                            if let Some(a) = gc_addr {
                                if let Some(h) = install_fn_detour(
                                    a,
                                    slot.relay_page,
                                    &mut slot.relay_used,
                                    caps_handler_for(slot_idx),
                                    slot_idx as u32,
                                    true,
                                ) {
                                    slot.get_caps = h;
                                    fns += 1;
                                }
                            }

                            // Lock relay page to RX (never leave W+X!)
                            if let Some(api) = win32::api() {
                                let mut _old = 0u32;
                                (api.virtual_protect)(
                                    slot.relay_page as *const c_void,
                                    PAGE_LEN,
                                    PAGE_EXECUTE_READ,
                                    &mut _old,
                                );
                            }

                            (*SLOTS.0.get())[slot_idx] = slot;
                            SLOT_COUNT.store(slot_idx + 1, Ordering::Release);
                        }

                        HOOKED_DLLS.fetch_add(1, Ordering::Relaxed);
                        HOOKED_FNS.fetch_add(fns, Ordering::Relaxed);
                        viper::log!(
                            "dualsense-edge-mapper: xinput_bridge hooked {} ({} fns: gs={} ex={} ss={} gc={})",
                            name,
                            fns,
                            slot.get_state.target != 0,
                            slot.get_state_ex.target != 0,
                            slot.set_state.target != 0,
                            slot.get_caps.target != 0
                        );
                    }
                }
            }
            cur = unsafe { (*cur).flink };
            steps += 1;
        }
    }

    pub fn uninstall() {
        let count = SLOT_COUNT.swap(0, Ordering::AcqRel);
        for i in 0..count.min(MAX_DLL_SLOTS) {
            unsafe {
                let slot = &mut (*SLOTS.0.get())[i];
                restore_fn(&mut slot.get_state);
                restore_fn(&mut slot.get_state_ex);
                restore_fn(&mut slot.set_state);
                restore_fn(&mut slot.get_caps);
                *slot = DllHookSlot::EMPTY;
            }
        }
        HOOKED_DLLS.store(0, Ordering::Relaxed);
        HOOKED_FNS.store(0, Ordering::Relaxed);
    }

    /// Headless live verification of the real x64 detour, caller-return-address capture stub,
    /// `.viper`-section ModDll classification, and `GameExe` bypass inside `gta6rt`.
    #[cfg(feature = "test-hook")]
    pub fn run_live_self_test() -> String {
        refresh_module_ranges();
        let Some(api) = win32::api() else {
            return String::from("no win32 api");
        };
        let game_base = viper::hooks::game_base();
        let mod_ret_sample = run_live_self_test as *const c_void as usize;
        let mod_kind = classify_ret_addr(mod_ret_sample);
        let game_kind = if game_base != 0 {
            classify_ret_addr(game_base + 0x2000)
        } else {
            CallerKind::GameExe
        };

        // Allocate a mock XInputGetState stub (`sub rsp, 0x28; mov eax, 1167; add rsp, 0x28; ret`)
        let mock_page = unsafe {
            (api.virtual_alloc)(core::ptr::null(), PAGE_LEN, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE)
        } as usize;
        if mock_page == 0 {
            return String::from("alloc failed");
        }
        let Some(relay) = alloc_near(mock_page, PAGE_LEN) else {
            return String::from("alloc_near failed");
        };
        // Stock x64 prologue returning ERROR_DEVICE_NOT_CONNECTED (1167 = 0x48F)
        let mock_code: [u8; 16] = [
            0x48, 0x83, 0xEC, 0x28, // sub rsp, 0x28
            0xB8, 0x8F, 0x04, 0x00, 0x00, // mov eax, 1167
            0x48, 0x83, 0xC4, 0x28, // add rsp, 0x28
            0xC3, // ret
            0x90, 0x90,
        ];
        unsafe {
            core::ptr::copy_nonoverlapping(mock_code.as_ptr(), mock_page as *mut u8, mock_code.len());
            let mut _old = 0u32;
            (api.virtual_protect)(mock_page as *const c_void, PAGE_LEN, PAGE_EXECUTE_READ, &mut _old);
        }

        let slot_idx = (MAX_DLL_SLOTS - 1) as u32;
        let mut used = 0usize;
        let Some(mut hooked) = (unsafe {
            install_fn_detour(
                mock_page,
                relay as usize,
                &mut used,
                hook_get_state as *const c_void as usize,
                slot_idx,
                false,
            )
        }) else {
            return String::from("detour failed");
        };
        unsafe {
            let mut _old = 0u32;
            (api.virtual_protect)(relay as *const c_void, PAGE_LEN, PAGE_EXECUTE_READ, &mut _old);
            (*SLOTS.0.get())[slot_idx as usize].get_state = hooked;
        }

        // Seed synthetic DualSense state: Cross (A) + Up stick (ly=0 -> +32767) + R2=200
        let mut r = ParsedReport::NEUTRAL;
        r.cross = true;
        r.ly = 0;
        r.r2_analog = 200;
        let mut cfg = Config::default();
        cfg.xinput_bridge_mode = XInputBridgeMode::ModOnly;
        cfg.xinput_slot_policy = XInputSlotPolicy::Auto;
        update_live_state(true, &r, &cfg, false);

        // 1. Call hooked mock XInputGetState(0) from THIS mod (.viper section) -> MUST return virtual pad!
        let mut st = XInputState::default();
        let rc_mod = unsafe {
            let f: FnGetState = core::mem::transmute(mock_page);
            f(0, &mut st)
        };

        // 2. Call handler with a GameExe return address -> MUST bypass and return 1167!
        let mut st_game = XInputState::default();
        let rc_game = unsafe {
            handle_get_state_inner(0, &mut st_game, game_base + 0x2000, slot_idx, false)
        };

        // 3. Cleanly restore mock prologue & confirm stock bytes restored!
        unsafe {
            restore_fn(&mut hooked);
            (*SLOTS.0.get())[slot_idx as usize] = DllHookSlot::EMPTY;
        }
        let restored_ok = unsafe {
            core::slice::from_raw_parts(mock_page as *const u8, 5) == &mock_code[..5]
        };

        format!(
            "mod_kind={:?} game_kind={:?} rc_mod={} btns=0x{:04x} ly={} rt={} rc_game={} mod_calls={} game_bypassed={} restored={}",
            mod_kind,
            game_kind,
            rc_mod,
            st.gamepad.buttons,
            st.gamepad.thumb_ly,
            st.gamepad.right_trigger,
            rc_game,
            MOD_CALLS.load(Ordering::Relaxed),
            GAME_BYPASSED.load(Ordering::Relaxed),
            restored_ok
        )
    }
}

#[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
mod win_bridge {
    pub fn install_or_rescan() {}
    pub fn uninstall() {}
    #[cfg(feature = "test-hook")]
    pub fn run_live_self_test() -> alloc::string::String {
        alloc::string::String::from("stub")
    }
}

pub fn install_or_rescan() {
    win_bridge::install_or_rescan();
}

pub fn uninstall() {
    win_bridge::uninstall();
}

#[cfg(feature = "test-hook")]
pub fn run_live_self_test() -> String {
    win_bridge::run_live_self_test()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ActionBind;

    #[test]
    fn dualsense_to_xinput_gamepad_translates_sticks_triggers_buttons_and_guide() {
        let mut r = ParsedReport::NEUTRAL;
        r.cross = true;
        r.circle = true;
        r.square = true;
        r.triangle = true;
        r.dpad_up = true;
        r.dpad_right = true;
        r.l1 = true;
        r.r1 = true;
        r.create = true;
        r.options = true;
        r.l3 = true;
        r.r3 = true;
        r.ps_home = true;
        r.l2_analog = 123;
        r.r2_analog = 240;
        r.lx = 0;   // full left -> -32768
        r.ly = 0;   // full up on DS -> +32767 on XInput (Y inverted!)
        r.rx = 255; // full right -> +32767
        r.ry = 255; // full down on DS -> -32768 on XInput (Y inverted!)

        let cfg = Config::default();
        let std_pad = synthesize_gamepad(&r, &cfg, false, false);
        assert_eq!(std_pad.buttons & XINPUT_GUIDE, 0, "standard XInputGetState masks out Guide");
        assert_eq!(
            std_pad.buttons,
            XINPUT_A | XINPUT_B | XINPUT_X | XINPUT_Y | XINPUT_DPAD_UP | XINPUT_DPAD_RIGHT
                | XINPUT_LEFT_SHOULDER | XINPUT_RIGHT_SHOULDER | XINPUT_BACK | XINPUT_START
                | XINPUT_LEFT_THUMB | XINPUT_RIGHT_THUMB
        );
        assert_eq!(std_pad.left_trigger, 123);
        assert_eq!(std_pad.right_trigger, 240);
        assert_eq!(std_pad.thumb_lx, -32768);
        assert_eq!(std_pad.thumb_ly, 32767);
        assert_eq!(std_pad.thumb_rx, 32767);
        assert_eq!(std_pad.thumb_ry, -32768);

        let ex_pad = synthesize_gamepad(&r, &cfg, false, true);
        assert_ne!(ex_pad.buttons & XINPUT_GUIDE, 0, "XInputGetStateEx includes Guide bit 0x0400");

        // Center sticks stay exact 0
        let neutral = synthesize_gamepad(&ParsedReport::NEUTRAL, &cfg, false, true);
        assert_eq!((neutral.thumb_lx, neutral.thumb_ly, neutral.thumb_rx, neutral.thumb_ry), (0, 0, 0, 0));
    }

    #[test]
    fn suppression_consistency_clears_bound_buttons_and_remapped_sticks() {
        let mut r = ParsedReport::NEUTRAL;
        r.cross = true;
        r.circle = true;
        r.l2_analog = 200;
        r.lx = 255;
        r.rx = 0;

        let mut cfg = Config::default();
        cfg.suppress_regular_btns = true;
        cfg.base_binds[InputId::Cross as usize] = ActionBind::parse("F9");
        cfg.base_binds[InputId::L2 as usize] = ActionBind::parse("G");
        cfg.ls_mode = StickMode::Mouse;

        let pad = synthesize_gamepad(&r, &cfg, false, false);
        assert_eq!(pad.buttons & XINPUT_A, 0, "bound Cross suppressed in virtual Xbox state");
        assert_ne!(pad.buttons & XINPUT_B, 0, "unbound Circle preserved");
        assert_eq!(pad.left_trigger, 0, "bound L2 suppressed");
        assert_eq!(pad.thumb_lx, 0, "remapped Left Stick zeroed");
        assert_eq!(pad.thumb_rx, -32768, "native Right Stick preserved");
    }

    #[test]
    fn caller_classifier_separates_game_system_and_mod_dlls_including_viper_section() {
        assert_eq!(
            classify_module_path("c:\\games\\gta6\\game_scarlett_master.exe", "game_scarlett_master.exe", true),
            CallerKind::GameExe
        );
        assert_eq!(
            classify_module_path("c:\\windows\\system32\\xinput1_4.dll", "xinput1_4.dll", false),
            CallerKind::SystemOrRuntime
        );
        assert_eq!(
            classify_module_path("c:\\games\\gta6\\gameinputredist.dll", "gameinputredist.dll", false),
            CallerKind::SystemOrRuntime
        );
        assert_eq!(
            classify_module_path("c:\\games\\gta6\\vodka.dll", "vodka.dll", false),
            CallerKind::SystemOrRuntime
        );
        assert_eq!(
            classify_module_path("c:\\games\\gta6\\mods\\viper_manual_transmission.dll", "viper_manual_transmission.dll", false),
            CallerKind::ModDll
        );
        assert_eq!(
            classify_module_path("c:\\games\\gta6\\custom_hud.asi", "custom_hud.asi", false),
            CallerKind::ModDll
        );

        let mut tbl = ModuleRangeTable::empty();
        tbl.push(0x14000_0000, 0x14B00_0000, CallerKind::GameExe);
        tbl.push(0x14B00_0000, 0x14BC0_0000, CallerKind::ModDll); // .viper section inside main exe!
        tbl.push(0x7FF8_1000_0000, 0x7FF8_1002_0000, CallerKind::SystemOrRuntime);
        assert_eq!(tbl.classify(0x14001_2345), CallerKind::GameExe);
        assert_eq!(tbl.classify(0x14B50_1000), CallerKind::ModDll);
        assert_eq!(tbl.classify(0x7FF8_1000_1234), CallerKind::SystemOrRuntime);
        assert_eq!(tbl.classify(0x0000_2200_1234), CallerKind::ModDll); // manual-mapped mod

        assert!(!should_intercept(XInputBridgeMode::Off, CallerKind::ModDll));
        assert!(should_intercept(XInputBridgeMode::ModOnly, CallerKind::ModDll));
        assert!(!should_intercept(XInputBridgeMode::ModOnly, CallerKind::GameExe));
        assert!(!should_intercept(XInputBridgeMode::ModOnly, CallerKind::SystemOrRuntime));
        assert!(should_intercept(XInputBridgeMode::FullSwap, CallerKind::GameExe));
    }

    #[test]
    fn slot_policy_respects_existing_xbox_controllers() {
        assert_eq!(resolve_virtual_slot(XInputSlotPolicy::Auto, [false, false, false, false]), Some(0));
        assert_eq!(resolve_virtual_slot(XInputSlotPolicy::Auto, [true, false, false, false]), Some(1));
        assert_eq!(resolve_virtual_slot(XInputSlotPolicy::Auto, [true, true, true, true]), None);
        assert_eq!(resolve_virtual_slot(XInputSlotPolicy::AlwaysSlot0, [true, true, true, true]), Some(0));
        assert_eq!(resolve_virtual_slot(XInputSlotPolicy::FirstFree, [true, true, false, false]), Some(2));
    }

    #[test]
    fn x64_prologue_decoder_and_rip_relocation_handle_real_xinput_stubs() {
        // Real Win10/11 xinput1_4!XInputGetState prologue:
        // 48 89 5c 24 08 (mov [rsp+8], rbx) | 48 89 74 24 10 (mov [rsp+10], rsi) | 57 (push rdi)
        let win11_prologue = [0x48, 0x89, 0x5C, 0x24, 0x08, 0x48, 0x89, 0x74, 0x24, 0x10, 0x57];
        let (copied, reloc) = relocate_prologue(0x7FF8_1000_1000, &win11_prologue, 0x7FF8_2000_0000, 5).unwrap();
        assert_eq!(copied, 5);
        assert_eq!(reloc, &win11_prologue[..5]);

        // IAT thunk: `FF 25 10 20 00 00` (`jmp qword ptr [rip + 0x2010]`)
        let thunk = [0xFF, 0x25, 0x10, 0x20, 0x00, 0x00];
        let src = 0x7FF8_1000_1000usize;
        let dst = 0x7FF8_1001_0000usize;
        let (copied2, reloc2) = relocate_prologue(src, &thunk, dst, 5).unwrap();
        assert_eq!(copied2, 6);
        let new_disp = i32::from_le_bytes([reloc2[2], reloc2[3], reloc2[4], reloc2[5]]);
        assert_eq!(dst as i128 + 6 + new_disp as i128, src as i128 + 6 + 0x2010);
    }
}
