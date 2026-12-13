//! Persistent binding and gesture configuration (`store.txt` + `[mod]` TOML overrides from
//! `viper_dualsense_edge.ui.html`), plus keyboard VK/chord & VIper bus action parsing.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use crate::gesture::{FnLayerMode, GestureParams, InputId, TapMode, INPUT_COUNT};

pub const MOD_CTRL: u8 = 1 << 0;
pub const MOD_SHIFT: u8 = 1 << 1;
pub const MOD_ALT: u8 = 1 << 2;

/// What a DualSense Edge button, touchpad quadrant, or swipe triggers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ActionBind {
    #[default]
    None,
    /// Keyboard key or modifier combo (`Ctrl+Shift+F9`, `PageUp`, `Numpad1`, `G`, etc.).
    KeyCombo { mods: u8, vk: u8 },
    /// Direct VIper bus menu open (`menu:<module>:<action>`).
    BusMenu { module: String, action: String },
    /// Direct VIper bus zero-arg export call (`export:<module>:<name>`).
    BusExport { module: String, export: String },
}

impl ActionBind {
    pub fn is_none(&self) -> bool {
        matches!(self, ActionBind::None)
    }

    pub fn encode(&self) -> String {
        match self {
            ActionBind::None => String::new(),
            ActionBind::KeyCombo { mods, vk } => format_key_combo(*mods, *vk),
            ActionBind::BusMenu { module, action } => format!("menu:{module}:{action}"),
            ActionBind::BusExport { module, export } => format!("export:{module}:{export}"),
        }
    }

    pub fn display_label(&self) -> String {
        match self {
            ActionBind::None => String::from("None"),
            ActionBind::KeyCombo { mods, vk } => format_key_combo(*mods, *vk),
            ActionBind::BusMenu { module, .. } => format!("Menu: {}", short_mod_name(module)),
            ActionBind::BusExport { module, export } => format!("Bus: {}:{export}", short_mod_name(module)),
        }
    }

    pub fn parse(raw: &str) -> Self {
        let s = raw.trim();
        if s.is_empty() || s.eq_ignore_ascii_case("none") || s.eq_ignore_ascii_case("off") {
            return ActionBind::None;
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
];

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
    pub fn_layer_mode: FnLayerMode,
    pub pause_in_menus: bool,
    pub override_tp_click: OverrideTouchpadMode,
    pub suppress_regular_btns: bool,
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
            fn_layer_mode: FnLayerMode::Off,
            pause_in_menus: true,
            override_tp_click: OverrideTouchpadMode::WhenBound,
            suppress_regular_btns: false,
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
        }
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
        let mut kv = Vec::new();
        let b = |v: bool| String::from(if v { "true" } else { "false" });
        kv.push((String::from("dsedge.enabled"), b(self.enabled)));
        kv.push((String::from("dsedge.swipe_px"), format!("{}", self.swipe_threshold_px)));
        kv.push((String::from("dsedge.tap_ms"), format!("{}", self.tap_max_ms)));
        kv.push((String::from("dsedge.tap_mode"), format!("{}", self.tap_mode as u8)));
        kv.push((String::from("dsedge.pulse_ms"), format!("{}", self.pulse_ms)));
        kv.push((String::from("dsedge.fn_layer"), format!("{}", self.fn_layer_mode as u8)));
        kv.push((String::from("dsedge.pause_menus"), b(self.pause_in_menus)));
        kv.push((
            String::from("dsedge.override_tp_click"),
            format!("{}", self.override_tp_click as u8),
        ));
        kv.push((
            String::from("dsedge.suppress_regular_btns"),
            b(self.suppress_regular_btns),
        ));
        for id in InputId::ALL {
            kv.push((format!("dsedge.bind.{}", id.key()), self.base_binds[id as usize].encode()));
            kv.push((format!("dsedge.fn.{}", id.key()), self.fn_binds[id as usize].encode()));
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
        if let Some(v) = get("dsedge.fn_layer")
            .or_else(|| get("fn_layer_mode"))
            .and_then(|s| s.trim().parse::<u8>().ok())
        {
            self.fn_layer_mode = FnLayerMode::from_u8(v);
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
    }

    /// Returns all `[mod]` TOML keys read from `mods/viper_dualsense_edge_mapper.toml`.
    pub fn toml_keys() -> Vec<String> {
        let mut keys = alloc::vec![
            String::from("enabled"),
            String::from("swipe_threshold_px"),
            String::from("tap_max_ms"),
            String::from("tap_mode"),
            String::from("pulse_ms"),
            String::from("fn_layer_mode"),
            String::from("pause_in_menus"),
            String::from("override_tp_click"),
            String::from("suppress_regular_btns"),
        ];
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
        assert_eq!(ActionBind::parse("none"), ActionBind::None);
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
        cfg.pause_in_menus = false;
        cfg.base_binds[InputId::PaddleLeft as usize] = ActionBind::parse("PageDown");
        cfg.base_binds[InputId::PaddleRight as usize] = ActionBind::parse("PageUp");
        cfg.base_binds[InputId::TpClickTR as usize] = ActionBind::parse("menu:viper-remove-flight-ceiling:menu");
        cfg.fn_binds[InputId::SwipeUp as usize] = ActionBind::parse("Ctrl+F10");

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
        ];
        let mut from_toml = Config::default();
        from_toml.apply_kv(|k| toml_pairs.iter().find(|(pk, _)| *pk == k).map(|(_, v)| *v));
        assert_eq!(from_toml.swipe_threshold_px, 220);
        assert_eq!(from_toml.fn_layer_mode, FnLayerMode::Both);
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
