//! Persistent binding and gesture configuration (`store.txt` + `[mod]` TOML overrides from
//! `viper_dualsense_edge.ui.html`), plus keyboard VK/chord & VIper bus action parsing.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::gesture::{FnCycleTrigger, FnLayerMode, GestureParams, InputId, StickMode, TapMode, INPUT_COUNT};
use crate::xinput_bridge::{XInputBridgeMode, XInputSlotPolicy};

pub const MOD_CTRL: u8 = 1 << 0;
pub const MOD_SHIFT: u8 = 1 << 1;
pub const MOD_ALT: u8 = 1 << 2;
pub const MAX_PRESETS: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseDir {
    Up,
    Down,
    Left,
    Right,
}

impl MouseDir {
    pub fn as_str(self) -> &'static str {
        match self {
            MouseDir::Up => "mouse:up",
            MouseDir::Down => "mouse:down",
            MouseDir::Left => "mouse:left",
            MouseDir::Right => "mouse:right",
        }
    }

    pub fn display_label(self) -> &'static str {
        match self {
            MouseDir::Up => "Mouse Up",
            MouseDir::Down => "Mouse Down",
            MouseDir::Left => "Mouse Left",
            MouseDir::Right => "Mouse Right",
        }
    }

    pub fn unit_vec(self) -> (f32, f32) {
        match self {
            MouseDir::Up => (0.0, -1.0),
            MouseDir::Down => (0.0, 1.0),
            MouseDir::Left => (-1.0, 0.0),
            MouseDir::Right => (1.0, 0.0),
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "mouse:up" | "mouse_up" => Some(MouseDir::Up),
            "mouse:down" | "mouse_down" => Some(MouseDir::Down),
            "mouse:left" | "mouse_left" => Some(MouseDir::Left),
            "mouse:right" | "mouse_right" => Some(MouseDir::Right),
            _ => None,
        }
    }
}

/// What a DualSense Edge button, touchpad quadrant, swipe, or stick direction triggers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ActionBind {
    #[default]
    None,
    /// Keyboard key or modifier combo (`Ctrl+Shift+F9`, `PageUp`, `Numpad1`, `G`, etc.).
    KeyCombo { mods: u8, vk: u8 },
    /// Continuous relative mouse movement while held (`mouse:up`, `mouse:down`, `mouse:left`, `mouse:right`).
    MouseDir(MouseDir),
    /// Direct VIper bus menu open (`menu:<module>:<action>`).
    BusMenu { module: String, action: String },
    /// Direct VIper bus zero-arg export call (`export:<module>:<name>`).
    BusExport { module: String, export: String },
    /// Hot-swap toggle for the Mod-Only Virtual XInput Bridge (`xinput:toggle`).
    XInputToggle,
}

impl ActionBind {
    pub fn is_none(&self) -> bool {
        matches!(self, ActionBind::None)
    }

    pub fn encode(&self) -> String {
        match self {
            ActionBind::None => String::new(),
            ActionBind::KeyCombo { mods, vk } => format_key_combo(*mods, *vk),
            ActionBind::MouseDir(d) => String::from(d.as_str()),
            ActionBind::BusMenu { module, action } => format!("menu:{module}:{action}"),
            ActionBind::BusExport { module, export } => format!("export:{module}:{export}"),
            ActionBind::XInputToggle => String::from("xinput:toggle"),
        }
    }

    pub fn display_label(&self) -> String {
        match self {
            ActionBind::None => String::from("None"),
            ActionBind::KeyCombo { mods, vk } => format_key_combo(*mods, *vk),
            ActionBind::MouseDir(d) => String::from(d.display_label()),
            ActionBind::BusMenu { module, .. } => format!("Menu: {}", short_mod_name(module)),
            ActionBind::BusExport { module, export } => format!("Bus: {}:{export}", short_mod_name(module)),
            ActionBind::XInputToggle => String::from("Toggle Virtual Xbox"),
        }
    }

    pub fn parse(raw: &str) -> Self {
        let s = raw.trim();
        if s.is_empty() || s.eq_ignore_ascii_case("none") || s.eq_ignore_ascii_case("off") {
            return ActionBind::None;
        }
        if s.eq_ignore_ascii_case("xinput:toggle") || s.eq_ignore_ascii_case("xinput_toggle") {
            return ActionBind::XInputToggle;
        }
        if let Some(md) = MouseDir::parse(s) {
            return ActionBind::MouseDir(md);
        }
        if let Some(rest) = s.strip_prefix("menu:") {
            let mut it = rest.splitn(2, ':');
            let module = it.next().unwrap_or("").trim();
            let action = it.next().unwrap_or("menu").trim();
            if !module.is_empty() && !action.is_empty() {
                return ActionBind::BusMenu {
                    module: String::from(module),
                    action: String::from(action),
                };
            }
            return ActionBind::None;
        }
        if let Some(rest) = s.strip_prefix("export:") {
            let mut it = rest.splitn(2, ':');
            let module = it.next().unwrap_or("").trim();
            let export = it.next().unwrap_or("").trim();
            if !module.is_empty() && !export.is_empty() {
                return ActionBind::BusExport {
                    module: String::from(module),
                    export: String::from(export),
                };
            }
            return ActionBind::None;
        }
        parse_key_combo(s)
            .map(|(mods, vk)| ActionBind::KeyCombo { mods, vk })
            .unwrap_or(ActionBind::None)
    }
}

fn short_mod_name(m: &str) -> &str {
    m.strip_prefix("viper-").unwrap_or(m)
}

/// Parses `"Ctrl+Shift+F9"` / `"PageUp"` / `"Numpad1"` / `"G"` -> `(mods, vk)`.
pub fn parse_key_combo(s: &str) -> Option<(u8, u8)> {
    let mut mods = 0u8;
    let mut vk: Option<u8> = None;
    for part in s.split('+') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        if p.eq_ignore_ascii_case("ctrl") || p.eq_ignore_ascii_case("control") {
            mods |= MOD_CTRL;
        } else if p.eq_ignore_ascii_case("shift") {
            mods |= MOD_SHIFT;
        } else if p.eq_ignore_ascii_case("alt") {
            mods |= MOD_ALT;
        } else {
            vk = parse_vk_name(p);
        }
    }
    vk.map(|k| (mods, k))
}

pub fn format_key_combo(mods: u8, vk: u8) -> String {
    let mut out = String::new();
    if mods & MOD_CTRL != 0 {
        out.push_str("Ctrl+");
    }
    if mods & MOD_SHIFT != 0 {
        out.push_str("Shift+");
    }
    if mods & MOD_ALT != 0 {
        out.push_str("Alt+");
    }
    out.push_str(&vk_name(vk));
    out
}

pub fn parse_vk_name(s: &str) -> Option<u8> {
    let t = s.trim();
    if t.len() == 1 {
        let b = t.as_bytes()[0].to_ascii_uppercase();
        if b.is_ascii_uppercase() || b.is_ascii_digit() {
            return Some(b);
        }
        return match b {
            b'-' => Some(0xBD),
            b'=' => Some(0xBB),
            b',' => Some(0xBC),
            b'.' => Some(0xBE),
            b'/' => Some(0xBF),
            b'[' => Some(0xDB),
            b']' => Some(0xDD),
            b';' => Some(0xBA),
            b'\'' => Some(0xDE),
            b'`' => Some(0xC0),
            _ => None,
        };
    }
    let low = t.to_ascii_lowercase();
    if let Some(n) = low.strip_prefix('f').and_then(|d| d.parse::<u8>().ok()) {
        if (1..=24).contains(&n) {
            return Some(0x70 + (n - 1));
        }
    }
    if let Some(rest) = low.strip_prefix("numpad").or_else(|| low.strip_prefix("num")) {
        if rest.len() == 1 && rest.as_bytes()[0].is_ascii_digit() {
            return Some(0x60 + (rest.as_bytes()[0] - b'0'));
        }
        return match rest {
            "add" | "+" => Some(0x6B),
            "subtract" | "sub" | "-" => Some(0x6D),
            "multiply" | "mul" | "*" => Some(0x6A),
            "divide" | "div" | "/" => Some(0x6F),
            "decimal" | "dec" | "." => Some(0x6E),
            _ => None,
        };
    }
    if let Some(hex) = low.strip_prefix("vk_") {
        return u8::from_str_radix(hex, 16).ok().filter(|&v| v != 0);
    }
    match low.as_str() {
        "pageup" | "pgup" => Some(0x21),
        "pagedown" | "pgdn" => Some(0x22),
        "end" => Some(0x23),
        "home" => Some(0x24),
        "left" => Some(0x25),
        "up" => Some(0x26),
        "right" => Some(0x27),
        "down" => Some(0x28),
        "insert" | "ins" => Some(0x2D),
        "delete" | "del" => Some(0x2E),
        "pause" => Some(0x13),
        "space" => Some(0x20),
        "tab" => Some(0x09),
        "enter" | "return" => Some(0x0D),
        "esc" | "escape" => Some(0x1B),
        "backspace" | "back" => Some(0x08),
        "minus" => Some(0xBD),
        "equals" | "plus" => Some(0xBB),
        "comma" => Some(0xBC),
        "period" => Some(0xBE),
        "slash" => Some(0xBF),
        "lbracket" => Some(0xDB),
        "rbracket" => Some(0xDD),
        _ => None,
    }
}

pub fn vk_name(vk: u8) -> String {
    match vk {
        b'A'..=b'Z' | b'0'..=b'9' => String::from(vk as char),
        0x70..=0x87 => format!("F{}", vk - 0x70 + 1),
        0x60..=0x69 => format!("Numpad{}", vk - 0x60),
        0x6A => String::from("NumpadMultiply"),
        0x6B => String::from("NumpadAdd"),
        0x6D => String::from("NumpadSubtract"),
        0x6E => String::from("NumpadDecimal"),
        0x6F => String::from("NumpadDivide"),
        0x21 => String::from("PageUp"),
        0x22 => String::from("PageDown"),
        0x23 => String::from("End"),
        0x24 => String::from("Home"),
        0x25 => String::from("Left"),
        0x26 => String::from("Up"),
        0x27 => String::from("Right"),
        0x28 => String::from("Down"),
        0x2D => String::from("Insert"),
        0x2E => String::from("Delete"),
        0x13 => String::from("Pause"),
        0x20 => String::from("Space"),
        0x09 => String::from("Tab"),
        0x0D => String::from("Enter"),
        0x1B => String::from("Esc"),
        0x08 => String::from("Backspace"),
        0xBD => String::from("Minus"),
        0xBB => String::from("Equals"),
        0xBC => String::from("Comma"),
        0xBE => String::from("Period"),
        0xBF => String::from("Slash"),
        0xDB => String::from("LBracket"),
        0xDD => String::from("RBracket"),
        _ => format!("VK_{vk:02X}"),
    }
}

/// Curated in-game menu quick-bind cycle (full arbitrary combos & bus actions are also editable in Launcher UI).
pub const QUICK_BINDS: &[&str] = &[
    "",
    "F4",
    "F5",
    "F6",
    "F7",
    "F8",
    "F9",
    "F10",
    "F11",
    "F12",
    "PageUp",
    "PageDown",
    "Home",
    "End",
    "Insert",
    "Delete",
    "Pause",
    "Minus",
    "0",
    "1",
    "2",
    "3",
    "4",
    "5",
    "6",
    "7",
    "8",
    "9",
    "Numpad1",
    "Numpad2",
    "Numpad3",
    "Numpad5",
    "Numpad7",
    "Numpad8",
    "Numpad9",
    "NumpadAdd",
    "NumpadSubtract",
    "NumpadMultiply",
    "E",
    "G",
    "H",
    "I",
    "O",
    "U",
    "X",
    "Space",
    "Tab",
    "mouse:up",
    "mouse:down",
    "mouse:left",
    "mouse:right",
    "xinput:toggle",
];

/// Saved preset slot holding bindings and stick remap modes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresetSlot {
    pub name: String,
    pub ls_mode: StickMode,
    pub rs_mode: StickMode,
    pub base_binds: [ActionBind; INPUT_COUNT],
    pub fn_binds: [ActionBind; INPUT_COUNT],
}

impl PresetSlot {
    pub fn empty(idx: usize) -> Self {
        Self {
            name: format!("Preset {}", idx + 1),
            ls_mode: StickMode::Off,
            rs_mode: StickMode::Off,
            base_binds: core::array::from_fn(|_| ActionBind::None),
            fn_binds: core::array::from_fn(|_| ActionBind::None),
        }
    }

    /// Compact single-line encoding for `store.txt` and `[mod]` TOML (`ls=..;rs=..;key=val;fn:key=val`).
    pub fn encode_data(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if self.ls_mode != StickMode::Off {
            parts.push(format!("ls={}", self.ls_mode as u8));
        }
        if self.rs_mode != StickMode::Off {
            parts.push(format!("rs={}", self.rs_mode as u8));
        }
        for id in InputId::ALL {
            let b = &self.base_binds[id as usize];
            if !b.is_none() {
                parts.push(format!("{}={}", id.key(), b.encode()));
            }
            let fb = &self.fn_binds[id as usize];
            if !fb.is_none() {
                parts.push(format!("fn:{}={}", id.key(), fb.encode()));
            }
        }
        parts.join(";")
    }

    pub fn apply_data(&mut self, data: &str) {
        self.ls_mode = StickMode::Off;
        self.rs_mode = StickMode::Off;
        for b in &mut self.base_binds {
            *b = ActionBind::None;
        }
        for b in &mut self.fn_binds {
            *b = ActionBind::None;
        }
        for token in data.split(';') {
            let t = token.trim();
            if t.is_empty() {
                continue;
            }
            let Some((k, v)) = t.split_once('=') else { continue };
            let k = k.trim();
            let v = v.trim();
            if k == "ls" {
                if let Ok(n) = v.parse::<u8>() {
                    self.ls_mode = StickMode::from_u8(n);
                }
            } else if k == "rs" {
                if let Ok(n) = v.parse::<u8>() {
                    self.rs_mode = StickMode::from_u8(n);
                }
            } else if let Some(fk) = k.strip_prefix("fn:") {
                if let Some(id) = InputId::from_key(fk) {
                    self.fn_binds[id as usize] = ActionBind::parse(v);
                }
            } else if let Some(id) = InputId::from_key(k) {
                self.base_binds[id as usize] = ActionBind::parse(v);
            }
        }
    }
}

/// How native GTA VI Touchpad Click (Change View / `INPUT_NEXT_CAMERA`) is overridden.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum OverrideTouchpadMode {
    /// Leave GTA VI's native Touchpad Click (Change View) untouched.
    Off = 0,
    /// Suppress native Change View whenever any Touchpad Click quadrant is bound (default).
    #[default]
    WhenBound = 1,
    /// Suppress native Change View only while touching/clicking a bound quadrant (+450 ms grace).
    SmartTouch = 2,
    /// Always suppress native Touchpad Click while the mapper is enabled.
    Always = 3,
}

impl OverrideTouchpadMode {
    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Off,
            2 => Self::SmartTouch,
            3 => Self::Always,
            _ => Self::WhenBound,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::WhenBound => Self::SmartTouch,
            Self::SmartTouch => Self::Always,
            Self::Always => Self::Off,
            Self::Off => Self::WhenBound,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::WhenBound => "When Bound",
            Self::SmartTouch => "Smart Touch",
            Self::Always => "Always",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub enabled: bool,
    pub swipe_threshold_px: u16,
    pub tap_max_ms: u16,
    pub tap_mode: TapMode,
    pub pulse_ms: u16,
    /// Minimum key hold duration (ms) for fast physical taps (prevents missed rapid shifts!).
    pub min_hold_ms: u16,
    pub fn_layer_mode: FnLayerMode,
    /// Trigger style when Fn is in a Preset Cycling mode (`Hold` keeps Fn tap mappable; `Tap` cycles immediately).
    pub fn_cycle_trigger: FnCycleTrigger,
    /// Hold duration (ms) to cycle presets / toggle Xbox Bridge when `fn_cycle_trigger == Hold`.
    pub fn_cycle_hold_ms: u16,
    /// Behavior mode for DualSense Edge Back Paddles (L4/R4): Normal, Shift, Presets, or Xbox Bridge.
    pub paddle_mode: FnLayerMode,
    /// Trigger style for Back Paddles when set to Presets or Xbox Bridge (`Hold` keeps tap mappable).
    pub paddle_trigger: FnCycleTrigger,
    /// Hold duration (ms) for Back Paddles when `paddle_trigger == Hold` (`200..=1200`, default `450`).
    pub paddle_hold_ms: u16,
    pub pause_in_menus: bool,
    pub override_tp_click: OverrideTouchpadMode,
    pub suppress_regular_btns: bool,
    pub xinput_bridge_mode: XInputBridgeMode,
    pub xinput_slot_policy: XInputSlotPolicy,
    pub ls_mode: StickMode,
    pub rs_mode: StickMode,
    pub ls_deadzone: u8,
    pub rs_deadzone: u8,
    pub ls_mouse_sens: u8,
    pub rs_mouse_sens: u8,
    pub mouse_btn_speed: u8,
    pub active_preset: u8,
    pub preset_count: u8,
    pub presets: [PresetSlot; MAX_PRESETS],
    pub base_binds: [ActionBind; INPUT_COUNT],
    pub fn_binds: [ActionBind; INPUT_COUNT],
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: true,
            swipe_threshold_px: 260,
            tap_max_ms: 320,
            tap_mode: TapMode::TapOnRelease,
            pulse_ms: 65,
            min_hold_ms: 55,
            fn_layer_mode: FnLayerMode::Off,
            fn_cycle_trigger: FnCycleTrigger::Hold,
            fn_cycle_hold_ms: 450,
            paddle_mode: FnLayerMode::Off,
            paddle_trigger: FnCycleTrigger::Hold,
            paddle_hold_ms: 450,
            pause_in_menus: true,
            override_tp_click: OverrideTouchpadMode::WhenBound,
            suppress_regular_btns: false,
            xinput_bridge_mode: XInputBridgeMode::ModOnly,
            xinput_slot_policy: XInputSlotPolicy::Auto,
            ls_mode: StickMode::Off,
            rs_mode: StickMode::Off,
            ls_deadzone: 14,
            rs_deadzone: 14,
            ls_mouse_sens: 18,
            rs_mouse_sens: 18,
            mouse_btn_speed: 14,
            active_preset: 0,
            preset_count: 3,
            presets: core::array::from_fn(PresetSlot::empty),
            base_binds: core::array::from_fn(|_| ActionBind::None),
            fn_binds: core::array::from_fn(|_| ActionBind::None),
        }
    }
}

impl Config {
    pub fn gesture_params(&self) -> GestureParams {
        GestureParams {
            swipe_threshold_px: self.swipe_threshold_px,
            tap_max_ms: self.tap_max_ms,
            tap_mode: self.tap_mode,
            fn_layer_mode: self.fn_layer_mode,
            fn_cycle_trigger: self.fn_cycle_trigger,
            fn_cycle_hold_ms: self.fn_cycle_hold_ms,
            paddle_mode: self.paddle_mode,
            paddle_trigger: self.paddle_trigger,
            paddle_hold_ms: self.paddle_hold_ms,
            ls_mode: self.ls_mode,
            rs_mode: self.rs_mode,
            ls_deadzone: self.ls_deadzone,
            rs_deadzone: self.rs_deadzone,
        }
    }

    pub fn active_preset_idx(&self) -> usize {
        (self.active_preset as usize).min(MAX_PRESETS - 1)
    }

    pub fn active_preset_name(&self) -> &str {
        let name = self.presets[self.active_preset_idx()].name.as_str();
        if name.is_empty() { "Preset" } else { name }
    }

    /// Snapshots current `base_binds`, `fn_binds`, `ls_mode`, `rs_mode` into `presets[active_preset]`.
    pub fn save_active_to_preset(&mut self) {
        let idx = self.active_preset_idx();
        self.presets[idx].ls_mode = self.ls_mode;
        self.presets[idx].rs_mode = self.rs_mode;
        self.presets[idx].base_binds = self.base_binds.clone();
        self.presets[idx].fn_binds = self.fn_binds.clone();
    }

    /// Saves the current preset slot, switches to `idx`, and loads `presets[idx]` into live fields.
    pub fn switch_preset(&mut self, idx: usize) {
        let idx = idx.min(MAX_PRESETS - 1);
        self.save_active_to_preset();
        self.active_preset = idx as u8;
        self.ls_mode = self.presets[idx].ls_mode;
        self.rs_mode = self.presets[idx].rs_mode;
        self.base_binds = self.presets[idx].base_binds.clone();
        self.fn_binds = self.presets[idx].fn_binds.clone();
    }

    /// Cycles active preset across `0..preset_count` by `delta` (`+1` or `-1`).
    pub fn cycle_preset(&mut self, delta: i8) -> (usize, String) {
        let n = (self.preset_count as usize).clamp(1, MAX_PRESETS);
        let cur = self.active_preset_idx() % n;
        let next = if delta >= 0 { (cur + 1) % n } else { (cur + n - 1) % n };
        self.switch_preset(next);
        (next, self.presets[next].name.clone())
    }

    pub fn binding(&self, input: InputId, fn_layer: bool) -> &ActionBind {
        if fn_layer {
            &self.fn_binds[input as usize]
        } else {
            &self.base_binds[input as usize]
        }
    }

    pub fn binding_mut(&mut self, input: InputId, fn_layer: bool) -> &mut ActionBind {
        if fn_layer {
            &mut self.fn_binds[input as usize]
        } else {
            &mut self.base_binds[input as usize]
        }
    }

    pub fn bound_count(&self) -> (usize, usize) {
        let base = self.base_binds.iter().filter(|b| !b.is_none()).count();
        let fn_n = self.fn_binds.iter().filter(|b| !b.is_none()).count();
        (base, fn_n)
    }

    pub fn to_kv(&self) -> Vec<(String, String)> {
        let mut copy = self.clone();
        copy.save_active_to_preset();
        let mut kv = Vec::new();
        let b = |v: bool| String::from(if v { "true" } else { "false" });
        kv.push((String::from("dsedge.enabled"), b(copy.enabled)));
        kv.push((String::from("dsedge.swipe_px"), format!("{}", copy.swipe_threshold_px)));
        kv.push((String::from("dsedge.tap_ms"), format!("{}", copy.tap_max_ms)));
        kv.push((String::from("dsedge.tap_mode"), format!("{}", copy.tap_mode as u8)));
        kv.push((String::from("dsedge.pulse_ms"), format!("{}", copy.pulse_ms)));
        kv.push((String::from("dsedge.min_hold_ms"), format!("{}", copy.min_hold_ms)));
        kv.push((String::from("dsedge.fn_layer"), format!("{}", copy.fn_layer_mode as u8)));
        kv.push((String::from("dsedge.fn_cycle_trigger"), String::from(copy.fn_cycle_trigger.as_str())));
        kv.push((String::from("dsedge.fn_cycle_hold_ms"), format!("{}", copy.fn_cycle_hold_ms)));
        kv.push((String::from("dsedge.paddle_mode"), format!("{}", copy.paddle_mode as u8)));
        kv.push((String::from("dsedge.paddle_trigger"), String::from(copy.paddle_trigger.as_str())));
        kv.push((String::from("dsedge.paddle_hold_ms"), format!("{}", copy.paddle_hold_ms)));
        kv.push((String::from("dsedge.pause_menus"), b(copy.pause_in_menus)));
        kv.push((
            String::from("dsedge.override_tp_click"),
            format!("{}", copy.override_tp_click as u8),
        ));
        kv.push((
            String::from("dsedge.suppress_regular_btns"),
            b(copy.suppress_regular_btns),
        ));
        kv.push((
            String::from("dsedge.xinput_bridge_mode"),
            format!("{}", copy.xinput_bridge_mode as u8),
        ));
        kv.push((
            String::from("dsedge.xinput_slot_policy"),
            format!("{}", copy.xinput_slot_policy as u8),
        ));
        kv.push((String::from("dsedge.ls_mode"), format!("{}", copy.ls_mode as u8)));
        kv.push((String::from("dsedge.rs_mode"), format!("{}", copy.rs_mode as u8)));
        kv.push((String::from("dsedge.ls_deadzone"), format!("{}", copy.ls_deadzone)));
        kv.push((String::from("dsedge.rs_deadzone"), format!("{}", copy.rs_deadzone)));
        kv.push((String::from("dsedge.ls_mouse_sens"), format!("{}", copy.ls_mouse_sens)));
        kv.push((String::from("dsedge.rs_mouse_sens"), format!("{}", copy.rs_mouse_sens)));
        kv.push((String::from("dsedge.mouse_btn_speed"), format!("{}", copy.mouse_btn_speed)));
        kv.push((String::from("dsedge.active_preset"), format!("{}", copy.active_preset)));
        kv.push((String::from("dsedge.preset_count"), format!("{}", copy.preset_count)));
        for i in 0..MAX_PRESETS {
            let n = i + 1;
            kv.push((format!("dsedge.preset_{n}_name"), copy.presets[i].name.clone()));
            kv.push((format!("dsedge.preset_{n}_data"), copy.presets[i].encode_data()));
        }
        for id in InputId::ALL {
            kv.push((format!("dsedge.bind.{}", id.key()), copy.base_binds[id as usize].encode()));
            kv.push((format!("dsedge.fn.{}", id.key()), copy.fn_binds[id as usize].encode()));
        }
        kv
    }

    pub fn apply_kv<'a>(&mut self, get: impl Fn(&str) -> Option<&'a str>) {
        let parse_bool = |s: &str| match s.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" | "on" => Some(true),
            "false" | "0" | "no" | "off" => Some(false),
            _ => None,
        };
        if let Some(v) = get("dsedge.enabled").or_else(|| get("enabled")).and_then(parse_bool) {
            self.enabled = v;
        }
        if let Some(v) = get("dsedge.swipe_px")
            .or_else(|| get("swipe_threshold_px"))
            .and_then(|s| s.trim().parse::<u16>().ok())
        {
            self.swipe_threshold_px = v.clamp(120, 700);
        }
        if let Some(v) = get("dsedge.tap_ms")
            .or_else(|| get("tap_max_ms"))
            .and_then(|s| s.trim().parse::<u16>().ok())
        {
            self.tap_max_ms = v.clamp(100, 600);
        }
        if let Some(v) = get("dsedge.tap_mode")
            .or_else(|| get("tap_mode"))
            .and_then(|s| s.trim().parse::<u8>().ok())
        {
            self.tap_mode = TapMode::from_u8(v);
        }
        if let Some(v) = get("dsedge.pulse_ms")
            .or_else(|| get("pulse_ms"))
            .and_then(|s| s.trim().parse::<u16>().ok())
        {
            self.pulse_ms = v.clamp(30, 250);
        }
        if let Some(v) = get("dsedge.min_hold_ms")
            .or_else(|| get("min_hold_ms"))
            .and_then(|s| s.trim().parse::<u16>().ok())
        {
            self.min_hold_ms = v.clamp(25, 150);
        }
        if let Some(v) = get("dsedge.fn_layer")
            .or_else(|| get("fn_layer_mode"))
            .and_then(|s| s.trim().parse::<u8>().ok())
        {
            self.fn_layer_mode = FnLayerMode::from_u8(v);
        }
        if let Some(v) = get("dsedge.fn_cycle_trigger")
            .or_else(|| get("fn_cycle_trigger"))
            .and_then(FnCycleTrigger::parse_str)
        {
            self.fn_cycle_trigger = v;
        }
        if let Some(v) = get("dsedge.fn_cycle_hold_ms")
            .or_else(|| get("fn_cycle_hold_ms"))
            .and_then(|s| s.trim().parse::<u16>().ok())
        {
            self.fn_cycle_hold_ms = v.clamp(200, 1200);
        }
        if let Some(v) = get("dsedge.paddle_mode")
            .or_else(|| get("paddle_mode"))
            .and_then(|s| s.trim().parse::<u8>().ok())
        {
            self.paddle_mode = FnLayerMode::from_u8(v);
        }
        if let Some(v) = get("dsedge.paddle_trigger")
            .or_else(|| get("paddle_trigger"))
            .and_then(FnCycleTrigger::parse_str)
        {
            self.paddle_trigger = v;
        }
        if let Some(v) = get("dsedge.paddle_hold_ms")
            .or_else(|| get("paddle_hold_ms"))
            .and_then(|s| s.trim().parse::<u16>().ok())
        {
            self.paddle_hold_ms = v.clamp(200, 1200);
        }
        if let Some(v) = get("dsedge.pause_menus")
            .or_else(|| get("pause_in_menus"))
            .and_then(parse_bool)
        {
            self.pause_in_menus = v;
        }
        if let Some(v) = get("dsedge.override_tp_click")
            .or_else(|| get("override_tp_click"))
            .and_then(|s| s.trim().parse::<u8>().ok())
        {
            self.override_tp_click = OverrideTouchpadMode::from_u8(v);
        }
        if let Some(v) = get("dsedge.suppress_regular_btns")
            .or_else(|| get("suppress_regular_btns"))
            .and_then(parse_bool)
        {
            self.suppress_regular_btns = v;
        }
        if let Some(v) = get("dsedge.xinput_bridge_mode")
            .or_else(|| get("xinput_bridge_mode"))
            .and_then(XInputBridgeMode::parse_str)
        {
            self.xinput_bridge_mode = v;
        }
        if let Some(v) = get("dsedge.xinput_slot_policy")
            .or_else(|| get("xinput_slot_policy"))
            .and_then(XInputSlotPolicy::parse_str)
        {
            self.xinput_slot_policy = v;
        }
        if let Some(v) = get("dsedge.ls_deadzone")
            .or_else(|| get("ls_deadzone"))
            .and_then(|s| s.trim().parse::<u8>().ok())
        {
            self.ls_deadzone = v.clamp(4, 60);
        }
        if let Some(v) = get("dsedge.rs_deadzone")
            .or_else(|| get("rs_deadzone"))
            .and_then(|s| s.trim().parse::<u8>().ok())
        {
            self.rs_deadzone = v.clamp(4, 60);
        }
        if let Some(v) = get("dsedge.ls_mouse_sens")
            .or_else(|| get("ls_mouse_sens"))
            .and_then(|s| s.trim().parse::<u8>().ok())
        {
            self.ls_mouse_sens = v.clamp(2, 60);
        }
        if let Some(v) = get("dsedge.rs_mouse_sens")
            .or_else(|| get("rs_mouse_sens"))
            .and_then(|s| s.trim().parse::<u8>().ok())
        {
            self.rs_mouse_sens = v.clamp(2, 60);
        }
        if let Some(v) = get("dsedge.mouse_btn_speed")
            .or_else(|| get("mouse_btn_speed"))
            .and_then(|s| s.trim().parse::<u8>().ok())
        {
            self.mouse_btn_speed = v.clamp(2, 60);
        }
        if let Some(v) = get("dsedge.preset_count")
            .or_else(|| get("preset_count"))
            .and_then(|s| s.trim().parse::<u8>().ok())
        {
            self.preset_count = v.clamp(1, MAX_PRESETS as u8);
        }
        if let Some(v) = get("dsedge.active_preset")
            .or_else(|| get("active_preset"))
            .and_then(|s| s.trim().parse::<u8>().ok())
        {
            self.active_preset = v.min((MAX_PRESETS - 1) as u8);
        }
        let mut any_preset_data = false;
        for i in 0..MAX_PRESETS {
            let n = i + 1;
            let nk1 = format!("dsedge.preset_{n}_name");
            let nk2 = format!("preset_{n}_name");
            if let Some(name) = get(&nk1).or_else(|| get(&nk2)) {
                let t = name.trim();
                if !t.is_empty() {
                    self.presets[i].name = String::from(t);
                }
            }
            let dk1 = format!("dsedge.preset_{n}_data");
            let dk2 = format!("preset_{n}_data");
            if let Some(data) = get(&dk1).or_else(|| get(&dk2)) {
                self.presets[i].apply_data(data);
                any_preset_data = true;
            }
        }
        if any_preset_data {
            let idx = self.active_preset_idx();
            self.ls_mode = self.presets[idx].ls_mode;
            self.rs_mode = self.presets[idx].rs_mode;
            self.base_binds = self.presets[idx].base_binds.clone();
            self.fn_binds = self.presets[idx].fn_binds.clone();
        }
        // Top-level stick modes & bind_*/fn_* apply on top (full v0.1.0-0.1.2 backwards compat!).
        if let Some(v) = get("dsedge.ls_mode")
            .or_else(|| get("ls_mode"))
            .and_then(|s| s.trim().parse::<u8>().ok())
        {
            self.ls_mode = StickMode::from_u8(v);
        }
        if let Some(v) = get("dsedge.rs_mode")
            .or_else(|| get("rs_mode"))
            .and_then(|s| s.trim().parse::<u8>().ok())
        {
            self.rs_mode = StickMode::from_u8(v);
        }
        for id in InputId::ALL {
            let k1 = format!("dsedge.bind.{}", id.key());
            let k2 = format!("bind_{}", id.key());
            if let Some(raw) = get(&k1).or_else(|| get(&k2)) {
                self.base_binds[id as usize] = ActionBind::parse(raw);
            }
            let f1 = format!("dsedge.fn.{}", id.key());
            let f2 = format!("fn_{}", id.key());
            if let Some(raw) = get(&f1).or_else(|| get(&f2)) {
                self.fn_binds[id as usize] = ActionBind::parse(raw);
            }
        }
        self.save_active_to_preset();
    }

    /// Returns all `[mod]` TOML keys read from `mods/viper_dualsense_edge_mapper.toml`.
    pub fn toml_keys() -> Vec<String> {
        let mut keys = alloc::vec![
            String::from("enabled"),
            String::from("swipe_threshold_px"),
            String::from("tap_max_ms"),
            String::from("tap_mode"),
            String::from("pulse_ms"),
            String::from("min_hold_ms"),
            String::from("fn_layer_mode"),
            String::from("fn_cycle_trigger"),
            String::from("fn_cycle_hold_ms"),
            String::from("paddle_mode"),
            String::from("paddle_trigger"),
            String::from("paddle_hold_ms"),
            String::from("pause_in_menus"),
            String::from("override_tp_click"),
            String::from("suppress_regular_btns"),
            String::from("xinput_bridge_mode"),
            String::from("xinput_slot_policy"),
            String::from("ls_mode"),
            String::from("rs_mode"),
            String::from("ls_deadzone"),
            String::from("rs_deadzone"),
            String::from("ls_mouse_sens"),
            String::from("rs_mouse_sens"),
            String::from("mouse_btn_speed"),
            String::from("active_preset"),
            String::from("preset_count"),
        ];
        for i in 0..MAX_PRESETS {
            let n = i + 1;
            keys.push(format!("preset_{n}_name"));
            keys.push(format!("preset_{n}_data"));
        }
        for id in InputId::ALL {
            keys.push(format!("bind_{}", id.key()));
            keys.push(format!("fn_{}", id.key()));
        }
        keys
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_formats_key_combos_and_bus_actions() {
        let k1 = ActionBind::parse("Ctrl+Shift+F9");
        assert_eq!(k1, ActionBind::KeyCombo { mods: MOD_CTRL | MOD_SHIFT, vk: 0x78 });
        assert_eq!(k1.encode(), "Ctrl+Shift+F9");

        let k2 = ActionBind::parse("PageUp");
        assert_eq!(k2, ActionBind::KeyCombo { mods: 0, vk: 0x21 });
        assert_eq!(k2.encode(), "PageUp");

        let k3 = ActionBind::parse("Numpad7");
        assert_eq!(k3, ActionBind::KeyCombo { mods: 0, vk: 0x67 });
        assert_eq!(k3.encode(), "Numpad7");

        let m = ActionBind::parse("menu:viper-remove-flight-ceiling:menu");
        assert_eq!(
            m,
            ActionBind::BusMenu {
                module: String::from("viper-remove-flight-ceiling"),
                action: String::from("menu"),
            }
        );
        assert_eq!(m.encode(), "menu:viper-remove-flight-ceiling:menu");

        let e = ActionBind::parse("export:viper-dualsense-options:status");
        assert_eq!(
            e,
            ActionBind::BusExport {
                module: String::from("viper-dualsense-options"),
                export: String::from("status"),
            }
        );
        assert_eq!(e.encode(), "export:viper-dualsense-options:status");
        assert_eq!(ActionBind::parse("mouse:up"), ActionBind::MouseDir(MouseDir::Up));
        assert_eq!(ActionBind::parse("mouse:right").encode(), "mouse:right");
        assert_eq!(ActionBind::parse("xinput:toggle"), ActionBind::XInputToggle);
        assert_eq!(ActionBind::XInputToggle.encode(), "xinput:toggle");
        assert_eq!(ActionBind::parse("none"), ActionBind::None);
    }

    #[test]
    fn presets_save_cycle_and_round_trip() {
        let mut cfg = Config::default();
        cfg.preset_count = 3;
        cfg.presets[0].name = String::from("Driving");
        cfg.base_binds[InputId::PaddleLeft as usize] = ActionBind::parse("PageDown");
        cfg.base_binds[InputId::PaddleRight as usize] = ActionBind::parse("PageUp");
        cfg.save_active_to_preset();

        cfg.switch_preset(1);
        cfg.presets[1].name = String::from("Flight");
        cfg.rs_mode = StickMode::Mouse;
        cfg.base_binds[InputId::PaddleLeft as usize] = ActionBind::parse("F9");
        cfg.base_binds[InputId::DpadUp as usize] = ActionBind::parse("mouse:up");
        cfg.save_active_to_preset();

        // Cycle forward: 1 -> 2 -> 0 (wraps around preset_count=3)
        let (idx2, _) = cfg.cycle_preset(1);
        assert_eq!(idx2, 2);
        assert_eq!(cfg.base_binds[InputId::PaddleLeft as usize], ActionBind::None);
        let (idx0, name0) = cfg.cycle_preset(1);
        assert_eq!((idx0, name0.as_str()), (0, "Driving"));
        assert_eq!(cfg.base_binds[InputId::PaddleLeft as usize], ActionBind::parse("PageDown"));
        let (idx_back, name_back) = cfg.cycle_preset(-1);
        assert_eq!((idx_back, name_back.as_str()), (2, "Preset 3"));

        // Switch back to Flight and round-trip through store KV
        cfg.switch_preset(1);
        let kv = cfg.to_kv();
        let mut restored = Config::default();
        restored.apply_kv(|k| kv.iter().find(|(pk, _)| pk == k).map(|(_, v)| v.as_str()));
        assert_eq!(restored.active_preset, 1);
        assert_eq!(restored.rs_mode, StickMode::Mouse);
        assert_eq!(restored.base_binds[InputId::DpadUp as usize], ActionBind::MouseDir(MouseDir::Up));
        restored.switch_preset(0);
        assert_eq!(restored.base_binds[InputId::PaddleRight as usize], ActionBind::parse("PageUp"));
    }

    #[test]
    fn config_round_trips_both_store_kv_and_launcher_toml_keys() {
        let mut cfg = Config::default();
        cfg.enabled = true;
        cfg.swipe_threshold_px = 310;
        cfg.tap_max_ms = 250;
        cfg.tap_mode = TapMode::TouchOnEnter;
        cfg.pulse_ms = 80;
        cfg.fn_layer_mode = FnLayerMode::FnLeft;
        cfg.fn_cycle_trigger = FnCycleTrigger::Tap;
        cfg.fn_cycle_hold_ms = 600;
        cfg.pause_in_menus = false;
        cfg.base_binds[InputId::PaddleLeft as usize] = ActionBind::parse("PageDown");
        cfg.base_binds[InputId::PaddleRight as usize] = ActionBind::parse("PageUp");
        cfg.base_binds[InputId::TpClickTR as usize] = ActionBind::parse("menu:viper-remove-flight-ceiling:menu");
        cfg.fn_binds[InputId::SwipeUp as usize] = ActionBind::parse("Ctrl+F10");
        cfg.save_active_to_preset();

        let pairs = cfg.to_kv();
        let mut parsed = Config::default();
        parsed.apply_kv(|k| pairs.iter().find(|(pk, _)| pk == k).map(|(_, v)| v.as_str()));
        assert_eq!(parsed, cfg);

        // Verify launcher `[mod]` TOML key names (`bind_*` / `fn_*`) including v0.1.0 & v0.1.1 regular buttons
        let toml_pairs = [
            ("swipe_threshold_px", "220"),
            ("fn_layer_mode", "3"),
            ("bind_paddle_left", "F9"),
            ("fn_swipe_down", "Alt+G"),
            ("bind_ps", "Home"),
            ("bind_mute", "F12"),
            ("fn_cross", "Ctrl+Shift+T"),
            ("fn_dpad_up", "PageUp"),
            ("bind_l1", "Q"),
            ("fn_r3", "End"),
            ("override_tp_click", "2"),
            ("suppress_regular_btns", "true"),
            ("fn_cycle_trigger", "hold"),
            ("fn_cycle_hold_ms", "550"),
            ("xinput_bridge_mode", "2"),
            ("xinput_slot_policy", "1"),
            ("paddle_mode", "7"),
            ("paddle_trigger", "tap"),
            ("paddle_hold_ms", "650"),
        ];
        let mut from_toml = Config::default();
        from_toml.fn_cycle_trigger = FnCycleTrigger::Tap;
        from_toml.apply_kv(|k| toml_pairs.iter().find(|(pk, _)| *pk == k).map(|(_, v)| *v));
        assert_eq!(from_toml.swipe_threshold_px, 220);
        assert_eq!(from_toml.fn_layer_mode, FnLayerMode::Both);
        assert_eq!(from_toml.fn_cycle_trigger, FnCycleTrigger::Hold);
        assert_eq!(from_toml.fn_cycle_hold_ms, 550);
        assert_eq!(from_toml.xinput_bridge_mode, XInputBridgeMode::FullSwap);
        assert_eq!(from_toml.xinput_slot_policy, XInputSlotPolicy::AlwaysSlot0);
        assert_eq!(from_toml.paddle_mode, FnLayerMode::XInputBoth);
        assert_eq!(from_toml.paddle_trigger, FnCycleTrigger::Tap);
        assert_eq!(from_toml.paddle_hold_ms, 650);
        assert_eq!(from_toml.base_binds[InputId::PaddleLeft as usize], ActionBind::parse("F9"));
        assert_eq!(from_toml.fn_binds[InputId::SwipeDown as usize], ActionBind::parse("Alt+G"));
        assert_eq!(from_toml.base_binds[InputId::PsButton as usize], ActionBind::parse("Home"));
        assert_eq!(from_toml.base_binds[InputId::Mute as usize], ActionBind::parse("F12"));
        assert_eq!(from_toml.fn_binds[InputId::Cross as usize], ActionBind::parse("Ctrl+Shift+T"));
        assert_eq!(from_toml.fn_binds[InputId::DpadUp as usize], ActionBind::parse("PageUp"));
        assert_eq!(from_toml.base_binds[InputId::L1 as usize], ActionBind::parse("Q"));
        assert_eq!(from_toml.fn_binds[InputId::R3 as usize], ActionBind::parse("End"));
        assert_eq!(from_toml.override_tp_click, OverrideTouchpadMode::SmartTouch);
        assert!(from_toml.suppress_regular_btns);
    }
}
