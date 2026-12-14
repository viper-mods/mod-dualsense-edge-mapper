//! Deterministic DualSense Edge & Touchpad gesture state machine.
//!
//! Translates raw [`ParsedReport`] frames into clean virtual input events:
//! - 4 DualSense Edge physical buttons (`Fn Left`, `Fn Right`, `Left Back Paddle`, `Right Back Paddle`)
//! - 18 regular DualSense buttons (`PS`, `Mute`, `Create`, `Options`, `D-Pad`, `Cross/Circle/Square/Triangle`, `L1/R1/L2/R2`, `L3/R3`)
//! - 4-quadrant Touchpad physical clicks (`Top-Left`, `Top-Right`, `Bottom-Left`, `Bottom-Right`)
//! - 4-quadrant Touchpad taps / touches (`TapOnRelease` or `TouchOnEnter`)
//! - 4-direction 1-Finger Swipes (`Up`, `Down`, `Left`, `Right`)
//! - 4-direction 2-Finger Swipes (`Up`, `Down`, `Left`, `Right`)
//! - Optional **Fn Shift Layer** (`Off`, `FnLeft`, `FnRight`, `Both`) doubling mappable inputs
//!   while still firing a solo Fn quick-tap if no combo was pressed!

use alloc::vec::Vec;

use crate::dualsense_hid::{ParsedReport, TOUCHPAD_HEIGHT, TOUCHPAD_WIDTH};

pub const INPUT_COUNT: usize = 46;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum InputId {
    FnLeft = 0,
    FnRight = 1,
    PaddleLeft = 2,
    PaddleRight = 3,
    TpClickTL = 4,
    TpClickTR = 5,
    TpClickBL = 6,
    TpClickBR = 7,
    TpTapTL = 8,
    TpTapTR = 9,
    TpTapBL = 10,
    TpTapBR = 11,
    SwipeUp = 12,
    SwipeDown = 13,
    SwipeLeft = 14,
    SwipeRight = 15,
    Swipe2Up = 16,
    Swipe2Down = 17,
    Swipe2Left = 18,
    Swipe2Right = 19,
    // Regular DualSense buttons (v0.1.1+)
    PsButton = 20,
    Mute = 21,
    Create = 22,
    Options = 23,
    DpadUp = 24,
    DpadDown = 25,
    DpadLeft = 26,
    DpadRight = 27,
    Cross = 28,
    Circle = 29,
    Square = 30,
    Triangle = 31,
    L1 = 32,
    R1 = 33,
    L2 = 34,
    R2 = 35,
    L3 = 36,
    R3 = 37,
    // Analog Stick 4-Way Digital directions (v0.1.3+)
    LsUp = 38,
    LsDown = 39,
    LsLeft = 40,
    LsRight = 41,
    RsUp = 42,
    RsDown = 43,
    RsLeft = 44,
    RsRight = 45,
}

impl InputId {
    pub const ALL: [InputId; INPUT_COUNT] = [
        InputId::FnLeft,
        InputId::FnRight,
        InputId::PaddleLeft,
        InputId::PaddleRight,
        InputId::TpClickTL,
        InputId::TpClickTR,
        InputId::TpClickBL,
        InputId::TpClickBR,
        InputId::TpTapTL,
        InputId::TpTapTR,
        InputId::TpTapBL,
        InputId::TpTapBR,
        InputId::SwipeUp,
        InputId::SwipeDown,
        InputId::SwipeLeft,
        InputId::SwipeRight,
        InputId::Swipe2Up,
        InputId::Swipe2Down,
        InputId::Swipe2Left,
        InputId::Swipe2Right,
        InputId::PsButton,
        InputId::Mute,
        InputId::Create,
        InputId::Options,
        InputId::DpadUp,
        InputId::DpadDown,
        InputId::DpadLeft,
        InputId::DpadRight,
        InputId::Cross,
        InputId::Circle,
        InputId::Square,
        InputId::Triangle,
        InputId::L1,
        InputId::R1,
        InputId::L2,
        InputId::R2,
        InputId::L3,
        InputId::R3,
        InputId::LsUp,
        InputId::LsDown,
        InputId::LsLeft,
        InputId::LsRight,
        InputId::RsUp,
        InputId::RsDown,
        InputId::RsLeft,
        InputId::RsRight,
    ];

    pub fn from_key(k: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|id| id.key() == k)
    }

    pub fn key(self) -> &'static str {
        match self {
            InputId::FnLeft => "fn_left",
            InputId::FnRight => "fn_right",
            InputId::PaddleLeft => "paddle_left",
            InputId::PaddleRight => "paddle_right",
            InputId::TpClickTL => "tp_click_tl",
            InputId::TpClickTR => "tp_click_tr",
            InputId::TpClickBL => "tp_click_bl",
            InputId::TpClickBR => "tp_click_br",
            InputId::TpTapTL => "tp_tap_tl",
            InputId::TpTapTR => "tp_tap_tr",
            InputId::TpTapBL => "tp_tap_bl",
            InputId::TpTapBR => "tp_tap_br",
            InputId::SwipeUp => "swipe_up",
            InputId::SwipeDown => "swipe_down",
            InputId::SwipeLeft => "swipe_left",
            InputId::SwipeRight => "swipe_right",
            InputId::Swipe2Up => "swipe2_up",
            InputId::Swipe2Down => "swipe2_down",
            InputId::Swipe2Left => "swipe2_left",
            InputId::Swipe2Right => "swipe2_right",
            InputId::PsButton => "ps",
            InputId::Mute => "mute",
            InputId::Create => "create",
            InputId::Options => "options",
            InputId::DpadUp => "dpad_up",
            InputId::DpadDown => "dpad_down",
            InputId::DpadLeft => "dpad_left",
            InputId::DpadRight => "dpad_right",
            InputId::Cross => "cross",
            InputId::Circle => "circle",
            InputId::Square => "square",
            InputId::Triangle => "triangle",
            InputId::L1 => "l1",
            InputId::R1 => "r1",
            InputId::L2 => "l2",
            InputId::R2 => "r2",
            InputId::L3 => "l3",
            InputId::R3 => "r3",
            InputId::LsUp => "ls_up",
            InputId::LsDown => "ls_down",
            InputId::LsLeft => "ls_left",
            InputId::LsRight => "ls_right",
            InputId::RsUp => "rs_up",
            InputId::RsDown => "rs_down",
            InputId::RsLeft => "rs_left",
            InputId::RsRight => "rs_right",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            InputId::FnLeft => "Fn Left",
            InputId::FnRight => "Fn Right",
            InputId::PaddleLeft => "Left Back Paddle (L4)",
            InputId::PaddleRight => "Right Back Paddle (R4)",
            InputId::TpClickTL => "TP Click Top-Left",
            InputId::TpClickTR => "TP Click Top-Right",
            InputId::TpClickBL => "TP Click Bottom-Left",
            InputId::TpClickBR => "TP Click Bottom-Right",
            InputId::TpTapTL => "TP Tap Top-Left",
            InputId::TpTapTR => "TP Tap Top-Right",
            InputId::TpTapBL => "TP Tap Bottom-Left",
            InputId::TpTapBR => "TP Tap Bottom-Right",
            InputId::SwipeUp => "Swipe Up",
            InputId::SwipeDown => "Swipe Down",
            InputId::SwipeLeft => "Swipe Left",
            InputId::SwipeRight => "Swipe Right",
            InputId::Swipe2Up => "2-Finger Swipe Up",
            InputId::Swipe2Down => "2-Finger Swipe Down",
            InputId::Swipe2Left => "2-Finger Swipe Left",
            InputId::Swipe2Right => "2-Finger Swipe Right",
            InputId::PsButton => "PS Button",
            InputId::Mute => "Mute Button",
            InputId::Create => "Create (Share)",
            InputId::Options => "Options",
            InputId::DpadUp => "D-Pad Up",
            InputId::DpadDown => "D-Pad Down",
            InputId::DpadLeft => "D-Pad Left",
            InputId::DpadRight => "D-Pad Right",
            InputId::Cross => "Cross (X)",
            InputId::Circle => "Circle (O)",
            InputId::Square => "Square",
            InputId::Triangle => "Triangle",
            InputId::L1 => "L1",
            InputId::R1 => "R1",
            InputId::L2 => "L2 (Digital)",
            InputId::R2 => "R2 (Digital)",
            InputId::L3 => "L3 (Left Stick)",
            InputId::R3 => "R3 (Right Stick)",
            InputId::LsUp => "Left Stick Up",
            InputId::LsDown => "Left Stick Down",
            InputId::LsLeft => "Left Stick Left",
            InputId::LsRight => "Left Stick Right",
            InputId::RsUp => "Right Stick Up",
            InputId::RsDown => "Right Stick Down",
            InputId::RsLeft => "Right Stick Left",
            InputId::RsRight => "Right Stick Right",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Quadrant {
    #[default]
    TopLeft = 0,
    TopRight = 1,
    BottomLeft = 2,
    BottomRight = 3,
}

impl Quadrant {
    pub fn from_xy(x: u16, y: u16) -> Self {
        let right = x >= TOUCHPAD_WIDTH / 2;
        let bottom = y >= TOUCHPAD_HEIGHT / 2;
        match (right, bottom) {
            (false, false) => Quadrant::TopLeft,
            (true, false) => Quadrant::TopRight,
            (false, true) => Quadrant::BottomLeft,
            (true, true) => Quadrant::BottomRight,
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            Quadrant::TopLeft => "TL",
            Quadrant::TopRight => "TR",
            Quadrant::BottomLeft => "BL",
            Quadrant::BottomRight => "BR",
        }
    }

    pub fn click_input(self) -> InputId {
        match self {
            Quadrant::TopLeft => InputId::TpClickTL,
            Quadrant::TopRight => InputId::TpClickTR,
            Quadrant::BottomLeft => InputId::TpClickBL,
            Quadrant::BottomRight => InputId::TpClickBR,
        }
    }

    pub fn tap_input(self) -> InputId {
        match self {
            Quadrant::TopLeft => InputId::TpTapTL,
            Quadrant::TopRight => InputId::TpTapTR,
            Quadrant::BottomLeft => InputId::TpTapBL,
            Quadrant::BottomRight => InputId::TpTapBR,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TapMode {
    /// Fires on quick finger lift if travel < swipe threshold and no click occurred (zero stray taps).
    #[default]
    TapOnRelease = 0,
    /// Fires immediately on touchdown inside a quadrant.
    TouchOnEnter = 1,
}

impl TapMode {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::TouchOnEnter,
            _ => Self::TapOnRelease,
        }
    }
    pub fn toggle(self) -> Self {
        match self {
            Self::TapOnRelease => Self::TouchOnEnter,
            Self::TouchOnEnter => Self::TapOnRelease,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::TapOnRelease => "Tap on Release",
            Self::TouchOnEnter => "Touch on Enter",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum StickMode {
    /// Leave the stick untouched for native GTA VI movement / camera.
    #[default]
    Off = 0,
    /// Map analog stick movement to relative Windows mouse motion (`SendInput`).
    Mouse = 1,
    /// Map stick Up/Down/Left/Right deflection to 4 mappable digital slots.
    Digital4Way = 2,
}

impl StickMode {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Mouse,
            2 => Self::Digital4Way,
            _ => Self::Off,
        }
    }
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::Mouse,
            Self::Mouse => Self::Digital4Way,
            Self::Digital4Way => Self::Off,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off (Native)",
            Self::Mouse => "Mouse Look/Move",
            Self::Digital4Way => "4-Way Digital",
        }
    }
}

/// Special action triggered by a Left/Right Edge button pair (Fn buttons or Back Paddles).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpecialEdgeAction {
    CyclePreset(i8),
    ToggleXInputBridge,
}

impl SpecialEdgeAction {
    fn to_event(self) -> GestureEvent {
        match self {
            SpecialEdgeAction::CyclePreset(delta) => GestureEvent::CyclePreset { delta },
            SpecialEdgeAction::ToggleXInputBridge => GestureEvent::ToggleXInputBridge,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FnLayerMode {
    /// Buttons act as regular independent mappable buttons only.
    #[default]
    Off = 0,
    /// Holding Left activates the Fn Shift Layer (quick solo press still fires Left!).
    FnLeft = 1,
    /// Holding Right activates the Fn Shift Layer.
    FnRight = 2,
    /// Holding either Left or Right activates the Fn Shift Layer.
    Both = 3,
    /// Left = Previous Preset, Right = Next Preset.
    PresetBoth = 4,
    /// Left cycles through enabled presets 1..N (Right stays free to bind).
    PresetFnLeft = 5,
    /// Right cycles through enabled presets 1..N (Left stays free to bind).
    PresetFnRight = 6,
    /// Either Left or Right toggles the Virtual Xbox (XInput) Bridge.
    XInputBoth = 7,
    /// Left toggles the Virtual Xbox (XInput) Bridge (Right stays free to bind).
    XInputLeft = 8,
    /// Right toggles the Virtual Xbox (XInput) Bridge (Left stays free to bind).
    XInputRight = 9,
}

impl FnLayerMode {
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::FnLeft,
            2 => Self::FnRight,
            3 => Self::Both,
            4 => Self::PresetBoth,
            5 => Self::PresetFnLeft,
            6 => Self::PresetFnRight,
            7 => Self::XInputBoth,
            8 => Self::XInputLeft,
            9 => Self::XInputRight,
            _ => Self::Off,
        }
    }
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::FnLeft,
            Self::FnLeft => Self::FnRight,
            Self::FnRight => Self::Both,
            Self::Both => Self::PresetBoth,
            Self::PresetBoth => Self::PresetFnLeft,
            Self::PresetFnLeft => Self::PresetFnRight,
            Self::PresetFnRight => Self::XInputBoth,
            Self::XInputBoth => Self::XInputLeft,
            Self::XInputLeft => Self::XInputRight,
            Self::XInputRight => Self::Off,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off (Normal Btns)",
            Self::FnLeft => "Shift: Fn Left",
            Self::FnRight => "Shift: Fn Right",
            Self::Both => "Shift: Either Fn",
            Self::PresetBoth => "Presets: FnL/FnR",
            Self::PresetFnLeft => "Presets: Fn Left",
            Self::PresetFnRight => "Presets: Fn Right",
            Self::XInputBoth => "Xbox: Either Fn",
            Self::XInputLeft => "Xbox: Fn Left",
            Self::XInputRight => "Xbox: Fn Right",
        }
    }
    pub fn paddle_label(self) -> &'static str {
        match self {
            Self::Off => "Normal Buttons",
            Self::FnLeft => "Shift: Left (L4)",
            Self::FnRight => "Shift: Right (R4)",
            Self::Both => "Shift: Either L4/R4",
            Self::PresetBoth => "Presets: L4 / R4",
            Self::PresetFnLeft => "Presets: Left (L4)",
            Self::PresetFnRight => "Presets: Right (R4)",
            Self::XInputBoth => "Xbox: Either L4/R4",
            Self::XInputLeft => "Xbox: Left (L4)",
            Self::XInputRight => "Xbox: Right (R4)",
        }
    }
    pub fn is_shift_fn_left(self) -> bool {
        matches!(self, Self::FnLeft | Self::Both)
    }
    pub fn is_shift_fn_right(self) -> bool {
        matches!(self, Self::FnRight | Self::Both)
    }
    pub fn special_left(self) -> Option<SpecialEdgeAction> {
        match self {
            Self::PresetBoth => Some(SpecialEdgeAction::CyclePreset(-1)),
            Self::PresetFnLeft => Some(SpecialEdgeAction::CyclePreset(1)),
            Self::XInputBoth | Self::XInputLeft => Some(SpecialEdgeAction::ToggleXInputBridge),
            _ => None,
        }
    }
    pub fn special_right(self) -> Option<SpecialEdgeAction> {
        match self {
            Self::PresetBoth | Self::PresetFnRight => Some(SpecialEdgeAction::CyclePreset(1)),
            Self::XInputBoth | Self::XInputRight => Some(SpecialEdgeAction::ToggleXInputBridge),
            _ => None,
        }
    }
}

/// How Fn buttons trigger Preset Cycling when `FnLayerMode` is set to a Preset Cycling mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum FnCycleTrigger {
    /// Hold Fn for `fn_cycle_hold_ms` to cycle presets; quick tap fires Fn's own mappable binding.
    #[default]
    Hold = 0,
    /// Press Fn immediately cycles presets (classic tap behavior).
    Tap = 1,
}

impl FnCycleTrigger {
    pub fn parse_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "hold" | "0" => Some(Self::Hold),
            "tap" | "1" => Some(Self::Tap),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hold => "hold",
            Self::Tap => "tap",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Hold => Self::Tap,
            Self::Tap => Self::Hold,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Hold => "Hold (Tap mappable)",
            Self::Tap => "Tap (Instant)",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GestureParams {
    pub swipe_threshold_px: u16,
    pub tap_max_ms: u16,
    pub tap_mode: TapMode,
    pub fn_layer_mode: FnLayerMode,
    pub fn_cycle_trigger: FnCycleTrigger,
    pub fn_cycle_hold_ms: u16,
    pub paddle_mode: FnLayerMode,
    pub paddle_trigger: FnCycleTrigger,
    pub paddle_hold_ms: u16,
    pub ls_mode: StickMode,
    pub rs_mode: StickMode,
    pub ls_deadzone: u8,
    pub rs_deadzone: u8,
}

impl Default for GestureParams {
    fn default() -> Self {
        Self {
            swipe_threshold_px: 260,
            tap_max_ms: 320,
            tap_mode: TapMode::TapOnRelease,
            fn_layer_mode: FnLayerMode::Off,
            fn_cycle_trigger: FnCycleTrigger::Hold,
            fn_cycle_hold_ms: 450,
            paddle_mode: FnLayerMode::Off,
            paddle_trigger: FnCycleTrigger::Hold,
            paddle_hold_ms: 450,
            ls_mode: StickMode::Off,
            rs_mode: StickMode::Off,
            ls_deadzone: 14,
            rs_deadzone: 14,
        }
    }
}

/// Output virtual event emitted by [`GestureTracker::update`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GestureEvent {
    /// Physical button / paddle / touchpad click / stick direction pressed (hold-capable).
    HoldStart { input: InputId, fn_layer: bool },
    /// Physical button / paddle / touchpad click / stick direction released.
    HoldEnd { input: InputId, fn_layer: bool },
    /// Discrete pulse gesture (touchpad tap, 1-finger swipe, 2-finger swipe, or solo Fn/Paddle tap).
    Pulse { input: InputId, fn_layer: bool },
    /// Cycle active preset by `delta` (`+1` next, `-1` previous).
    CyclePreset { delta: i8 },
    /// Toggle the Mod-Only Virtual Xbox (XInput) Bridge on/off.
    ToggleXInputBridge,
}

const DIGITAL_BTN_COUNT: usize = 26;

const DIGITAL_BTNS: [InputId; DIGITAL_BTN_COUNT] = [
    InputId::PsButton,
    InputId::Mute,
    InputId::Create,
    InputId::Options,
    InputId::DpadUp,
    InputId::DpadDown,
    InputId::DpadLeft,
    InputId::DpadRight,
    InputId::Cross,
    InputId::Circle,
    InputId::Square,
    InputId::Triangle,
    InputId::L1,
    InputId::R1,
    InputId::L2,
    InputId::R2,
    InputId::L3,
    InputId::R3,
    InputId::LsUp,
    InputId::LsDown,
    InputId::LsLeft,
    InputId::LsRight,
    InputId::RsUp,
    InputId::RsDown,
    InputId::RsLeft,
    InputId::RsRight,
];

fn stick_dir_hyst(raw: u8, neg: bool, engage_pct: u8, prev: bool) -> bool {
    let engage = ((engage_pct.clamp(15, 85) as i32) * 127) / 100;
    let release = (engage * 78) / 100;
    let thresh = if prev { release } else { engage };
    let d = (raw as i32) - 128;
    if neg { d <= -thresh } else { d >= thresh }
}

fn digital_btn_states(r: &ParsedReport, p: GestureParams, prev: &[bool; DIGITAL_BTN_COUNT]) -> [bool; DIGITAL_BTN_COUNT] {
    let ls_4 = p.ls_mode == StickMode::Digital4Way;
    let rs_4 = p.rs_mode == StickMode::Digital4Way;
    let ls_dz = p.ls_deadzone.max(30);
    let rs_dz = p.rs_deadzone.max(30);
    [
        r.ps_home,
        r.mic_mute,
        r.create,
        r.options,
        r.dpad_up,
        r.dpad_down,
        r.dpad_left,
        r.dpad_right,
        r.cross,
        r.circle,
        r.square,
        r.triangle,
        r.l1,
        r.r1,
        r.l2,
        r.r2,
        r.l3,
        r.r3,
        ls_4 && stick_dir_hyst(r.ly, true, ls_dz, prev[18]),
        ls_4 && stick_dir_hyst(r.ly, false, ls_dz, prev[19]),
        ls_4 && stick_dir_hyst(r.lx, true, ls_dz, prev[20]),
        ls_4 && stick_dir_hyst(r.lx, false, ls_dz, prev[21]),
        rs_4 && stick_dir_hyst(r.ry, true, rs_dz, prev[22]),
        rs_4 && stick_dir_hyst(r.ry, false, rs_dz, prev[23]),
        rs_4 && stick_dir_hyst(r.rx, true, rs_dz, prev[24]),
        rs_4 && stick_dir_hyst(r.rx, false, rs_dz, prev[25]),
    ]
}

fn sqrt_f32(x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    let mut g = if x > 1.0 { x * 0.5 } else { 0.5 + x * 0.5 };
    for _ in 0..8 {
        g = 0.5 * (g + x / g);
    }
    g
}

/// Converts raw DualSense stick byte coordinates (`0..=255`, center `128`) into smooth integer
/// mouse `(dx, dy)` pixel deltas over `dt_ms`, using radial deadzone, gentle quadratic response
/// curve for fine aiming, and sub-pixel fractional accumulation.
pub fn compute_stick_mouse_delta(
    raw_x: u8,
    raw_y: u8,
    deadzone_pct: u8,
    sens: u8,
    dt_ms: u64,
    accum: &mut (f32, f32),
) -> (i32, i32) {
    let dt = (dt_ms.clamp(1, 50) as f32) / 16.0;
    let nx = (((raw_x as f32) - 128.0) / 127.0).clamp(-1.0, 1.0);
    let ny = (((raw_y as f32) - 128.0) / 127.0).clamp(-1.0, 1.0);
    let mag = sqrt_f32(nx * nx + ny * ny);
    let dz = (deadzone_pct.clamp(2, 60) as f32) / 100.0;
    if mag <= dz || mag <= 1e-4 {
        accum.0 = 0.0;
        accum.1 = 0.0;
        return (0, 0);
    }
    let norm = ((mag - dz) / (1.0 - dz)).clamp(0.0, 1.0);
    // Smooth mixed linear + quadratic curve: fine micro-aim near center, brisk turn at full tilt.
    let curved = norm * (0.35 + 0.65 * norm);
    let speed = (sens.clamp(2, 60) as f32) * 1.15;
    let fx = (nx / mag) * curved * speed * dt;
    let fy = (ny / mag) * curved * speed * dt;
    accum.0 += fx;
    accum.1 += fy;
    let dx = accum.0 as i32;
    let dy = accum.1 as i32;
    accum.0 -= dx as f32;
    accum.1 -= dy as f32;
    (dx, dy)
}

/// Unified press/hold/shift/special-action state for one Edge hardware button (FnL/FnR/L4/R4).
#[derive(Clone, Copy, Debug, Default)]
struct EdgeBtnSlot {
    prev_down: bool,
    used_as_shift: bool,
    hold_layer: Option<bool>,
    special_down_ms: Option<u64>,
    special_fired: bool,
}

#[derive(Clone, Debug, Default)]
pub struct GestureTracker {
    fn_l: EdgeBtnSlot,
    fn_r: EdgeBtnSlot,
    pad_l: EdgeBtnSlot,
    pad_r: EdgeBtnSlot,

    prev_btn: [bool; DIGITAL_BTN_COUNT],
    btn_layer: [bool; DIGITAL_BTN_COUNT],

    prev_click: bool,
    active_click: Option<(InputId, bool)>,
    last_quadrant: Quadrant,

    // Single-finger tracking
    f1_down: bool,
    f1_start_x: i32,
    f1_start_y: i32,
    f1_start_ms: u64,
    f1_start_quad: Quadrant,
    f1_consumed: bool, // true if swipe, click, or 2-finger gesture happened during this touch

    // Two-finger tracking
    f2_down: bool,
    f2_start_x: i32,
    f2_start_y: i32,
    f2_consumed: bool,
}

impl GestureTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) -> Vec<GestureEvent> {
        let mut out = Vec::new();
        for (slot, id) in [
            (&mut self.fn_l, InputId::FnLeft),
            (&mut self.fn_r, InputId::FnRight),
            (&mut self.pad_l, InputId::PaddleLeft),
            (&mut self.pad_r, InputId::PaddleRight),
        ] {
            if let Some(layer) = slot.hold_layer.take() {
                out.push(GestureEvent::HoldEnd { input: id, fn_layer: layer });
            }
        }
        for (i, &id) in DIGITAL_BTNS.iter().enumerate() {
            if self.prev_btn[i] {
                out.push(GestureEvent::HoldEnd { input: id, fn_layer: self.btn_layer[i] });
            }
        }
        if let Some((input, layer)) = self.active_click.take() {
            out.push(GestureEvent::HoldEnd { input, fn_layer: layer });
        }
        *self = Self::default();
        out
    }

    fn shift_active(&self, r: &ParsedReport, params: GestureParams) -> bool {
        (params.fn_layer_mode.is_shift_fn_left() && r.fn_left)
            || (params.fn_layer_mode.is_shift_fn_right() && r.fn_right)
            || (params.paddle_mode.is_shift_fn_left() && r.paddle_left)
            || (params.paddle_mode.is_shift_fn_right() && r.paddle_right)
    }

    fn mark_shift_used(&mut self, r: &ParsedReport, params: GestureParams) {
        if params.fn_layer_mode.is_shift_fn_left() && r.fn_left {
            self.fn_l.used_as_shift = true;
        }
        if params.fn_layer_mode.is_shift_fn_right() && r.fn_right {
            self.fn_r.used_as_shift = true;
        }
        if params.paddle_mode.is_shift_fn_left() && r.paddle_left {
            self.pad_l.used_as_shift = true;
        }
        if params.paddle_mode.is_shift_fn_right() && r.paddle_right {
            self.pad_r.used_as_shift = true;
        }
    }

    fn check_one_edge_hold(
        slot: &mut EdgeBtnSlot,
        special: Option<SpecialEdgeAction>,
        trigger: FnCycleTrigger,
        hold_ms: u64,
        now_ms: u64,
        out: &mut Vec<GestureEvent>,
    ) {
        if trigger != FnCycleTrigger::Hold {
            return;
        }
        if let Some(start) = slot.special_down_ms {
            if !slot.special_fired && now_ms.saturating_sub(start) >= hold_ms {
                if let Some(act) = special {
                    slot.special_fired = true;
                    out.push(act.to_event());
                }
            }
        }
    }

    fn check_all_edge_holds(&mut self, now_ms: u64, params: GestureParams, out: &mut Vec<GestureEvent>) {
        let fn_hold = params.fn_cycle_hold_ms.clamp(200, 1200) as u64;
        let pad_hold = params.paddle_hold_ms.clamp(200, 1200) as u64;
        Self::check_one_edge_hold(&mut self.fn_l, params.fn_layer_mode.special_left(), params.fn_cycle_trigger, fn_hold, now_ms, out);
        Self::check_one_edge_hold(&mut self.fn_r, params.fn_layer_mode.special_right(), params.fn_cycle_trigger, fn_hold, now_ms, out);
        Self::check_one_edge_hold(&mut self.pad_l, params.paddle_mode.special_left(), params.paddle_trigger, pad_hold, now_ms, out);
        Self::check_one_edge_hold(&mut self.pad_r, params.paddle_mode.special_right(), params.paddle_trigger, pad_hold, now_ms, out);
    }

    /// Advances time-based hold triggers (Fn & Back Paddle Hold-to-Cycle / Hold-to-Toggle-Xbox)
    /// even when no new HID report arrived during the current 250 Hz tick.
    pub fn tick(&mut self, now_ms: u64, params: GestureParams) -> Vec<GestureEvent> {
        let mut out = Vec::new();
        self.check_all_edge_holds(now_ms, params, &mut out);
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn step_edge_slot(
        slot: &mut EdgeBtnSlot,
        input: InputId,
        down: bool,
        is_shift_self: bool,
        special: Option<SpecialEdgeAction>,
        trigger: FnCycleTrigger,
        hold_ms: u64,
        other_shift_active: bool,
        now_ms: u64,
        out: &mut Vec<GestureEvent>,
    ) -> bool {
        let mut consumed_other_shift = false;
        if down && !slot.prev_down {
            slot.used_as_shift = false;
            slot.special_down_ms = None;
            slot.special_fired = false;
            if let Some(act) = special {
                if trigger == FnCycleTrigger::Tap {
                    out.push(act.to_event());
                } else {
                    slot.special_down_ms = Some(now_ms);
                }
            } else if !is_shift_self {
                let layer = other_shift_active;
                if layer {
                    consumed_other_shift = true;
                }
                slot.hold_layer = Some(layer);
                out.push(GestureEvent::HoldStart { input, fn_layer: layer });
            }
        } else if !down && slot.prev_down {
            if let Some(start) = slot.special_down_ms.take() {
                let fired = core::mem::take(&mut slot.special_fired);
                if !fired {
                    if let Some(act) = special.filter(|_| {
                        trigger == FnCycleTrigger::Hold && now_ms.saturating_sub(start) >= hold_ms
                    }) {
                        out.push(act.to_event());
                    } else {
                        // Released before hold threshold -> fire this button's own mapped tap input!
                        out.push(GestureEvent::Pulse { input, fn_layer: false });
                    }
                }
            } else if let Some(layer) = slot.hold_layer.take() {
                out.push(GestureEvent::HoldEnd { input, fn_layer: layer });
            } else if is_shift_self && !slot.used_as_shift {
                out.push(GestureEvent::Pulse { input, fn_layer: false });
            }
            slot.used_as_shift = false;
        }
        slot.prev_down = down;
        consumed_other_shift
    }

    /// Processes one parsed HID report at `now_ms` and returns any emitted [`GestureEvent`]s.
    pub fn update(&mut self, r: &ParsedReport, now_ms: u64, params: GestureParams) -> Vec<GestureEvent> {
        let mut out = Vec::new();
        let shift = self.shift_active(r, params);
        let fn_hold_ms = params.fn_cycle_hold_ms.clamp(200, 1200) as u64;
        let pad_hold_ms = params.paddle_hold_ms.clamp(200, 1200) as u64;

        let fn_l_shift = params.fn_layer_mode.is_shift_fn_left() && r.fn_left;
        let fn_r_shift = params.fn_layer_mode.is_shift_fn_right() && r.fn_right;
        let pad_l_shift = params.paddle_mode.is_shift_fn_left() && r.paddle_left;
        let pad_r_shift = params.paddle_mode.is_shift_fn_right() && r.paddle_right;

        // 1. Fn Left
        if Self::step_edge_slot(
            &mut self.fn_l,
            InputId::FnLeft,
            r.fn_left,
            params.fn_layer_mode.is_shift_fn_left(),
            params.fn_layer_mode.special_left(),
            params.fn_cycle_trigger,
            fn_hold_ms,
            fn_r_shift || pad_l_shift || pad_r_shift,
            now_ms,
            &mut out,
        ) {
            if fn_r_shift { self.fn_r.used_as_shift = true; }
            if pad_l_shift { self.pad_l.used_as_shift = true; }
            if pad_r_shift { self.pad_r.used_as_shift = true; }
        }

        // 2. Fn Right
        if Self::step_edge_slot(
            &mut self.fn_r,
            InputId::FnRight,
            r.fn_right,
            params.fn_layer_mode.is_shift_fn_right(),
            params.fn_layer_mode.special_right(),
            params.fn_cycle_trigger,
            fn_hold_ms,
            fn_l_shift || pad_l_shift || pad_r_shift,
            now_ms,
            &mut out,
        ) {
            if fn_l_shift { self.fn_l.used_as_shift = true; }
            if pad_l_shift { self.pad_l.used_as_shift = true; }
            if pad_r_shift { self.pad_r.used_as_shift = true; }
        }

        // 3. Left Back Paddle (L4)
        if Self::step_edge_slot(
            &mut self.pad_l,
            InputId::PaddleLeft,
            r.paddle_left,
            params.paddle_mode.is_shift_fn_left(),
            params.paddle_mode.special_left(),
            params.paddle_trigger,
            pad_hold_ms,
            fn_l_shift || fn_r_shift || pad_r_shift,
            now_ms,
            &mut out,
        ) {
            if fn_l_shift { self.fn_l.used_as_shift = true; }
            if fn_r_shift { self.fn_r.used_as_shift = true; }
            if pad_r_shift { self.pad_r.used_as_shift = true; }
        }

        // 4. Right Back Paddle (R4)
        if Self::step_edge_slot(
            &mut self.pad_r,
            InputId::PaddleRight,
            r.paddle_right,
            params.paddle_mode.is_shift_fn_right(),
            params.paddle_mode.special_right(),
            params.paddle_trigger,
            pad_hold_ms,
            fn_l_shift || fn_r_shift || pad_l_shift,
            now_ms,
            &mut out,
        ) {
            if fn_l_shift { self.fn_l.used_as_shift = true; }
            if fn_r_shift { self.fn_r.used_as_shift = true; }
            if pad_l_shift { self.pad_l.used_as_shift = true; }
        }

        // Fire Hold-triggered special actions immediately on threshold crossing.
        self.check_all_edge_holds(now_ms, params, &mut out);

        // 5. 18 regular DualSense buttons + 8 analog stick 4-way directions.
        let states = digital_btn_states(r, params, &self.prev_btn);
        for (i, &id) in DIGITAL_BTNS.iter().enumerate() {
            let down = states[i];
            if down && !self.prev_btn[i] {
                self.btn_layer[i] = shift;
                if shift {
                    self.mark_shift_used(r, params);
                }
                out.push(GestureEvent::HoldStart { input: id, fn_layer: shift });
            } else if !down && self.prev_btn[i] {
                out.push(GestureEvent::HoldEnd { input: id, fn_layer: self.btn_layer[i] });
            }
            self.prev_btn[i] = down;
        }

        // 5. Touchpad finger & quadrant tracking (1920 x 1080)
        let f0 = r.fingers[0];
        let f1 = r.fingers[1];
        let active_count = usize::from(f0.active) + usize::from(f1.active);
        let primary = if f0.active {
            Some(f0)
        } else if f1.active {
            Some(f1)
        } else {
            None
        };
        if let Some(pf) = primary {
            self.last_quadrant = Quadrant::from_xy(pf.x, pf.y);
        }

        // 6. Touchpad physical click -> 4-quadrant click (suppresses tap for this touch!)
        if r.touchpad_click && !self.prev_click {
            let quad = primary.map(|f| Quadrant::from_xy(f.x, f.y)).unwrap_or(self.last_quadrant);
            let input = quad.click_input();
            self.f1_consumed = true;
            self.f2_consumed = true;
            self.active_click = Some((input, shift));
            if shift {
                self.mark_shift_used(r, params);
            }
            out.push(GestureEvent::HoldStart { input, fn_layer: shift });
        } else if !r.touchpad_click && self.prev_click {
            if let Some((input, layer)) = self.active_click.take() {
                out.push(GestureEvent::HoldEnd { input, fn_layer: layer });
            }
        }
        self.prev_click = r.touchpad_click;

        if !r.has_touchpad {
            return out;
        }

        let thresh = (params.swipe_threshold_px as i32).clamp(100, 900);

        // 7. Two-finger swipe tracking
        if active_count == 2 {
            let mx = (f0.x as i32 + f1.x as i32) / 2;
            let my = (f0.y as i32 + f1.y as i32) / 2;
            if !self.f2_down {
                self.f2_down = true;
                self.f2_start_x = mx;
                self.f2_start_y = my;
                self.f2_consumed = r.touchpad_click;
                self.f1_consumed = true; // Never fire 1-finger tap or swipe during 2-finger gesture!
            } else if !self.f2_consumed {
                let dx = mx - self.f2_start_x;
                let dy = my - self.f2_start_y;
                if let Some(dir) = classify_swipe(dx, dy, thresh, true) {
                    self.f2_consumed = true;
                    if shift {
                        self.mark_shift_used(r, params);
                    }
                    out.push(GestureEvent::Pulse { input: dir, fn_layer: shift });
                }
            }
        } else if active_count == 0 {
            self.f2_down = false;
            self.f2_consumed = false;
        } else {
            // Dropped from 2 fingers back to 1 finger: keep f1_consumed so lifting the second finger
            // never triggers a stray 1-finger swipe or tap.
            if self.f2_down {
                self.f1_consumed = true;
            }
        }

        // 8. Single-finger swipe & quadrant tap tracking
        if active_count == 1 {
            let pf = primary.unwrap();
            let q = Quadrant::from_xy(pf.x, pf.y);
            if !self.f1_down {
                self.f1_down = true;
                self.f1_start_x = pf.x as i32;
                self.f1_start_y = pf.y as i32;
                self.f1_start_ms = now_ms;
                self.f1_start_quad = q;
                self.f1_consumed = r.touchpad_click || self.f2_down;
                if params.tap_mode == TapMode::TouchOnEnter && !self.f1_consumed {
                    self.f1_consumed = true;
                    if shift {
                        self.mark_shift_used(r, params);
                    }
                    out.push(GestureEvent::Pulse { input: q.tap_input(), fn_layer: shift });
                }
            } else if !self.f1_consumed {
                let dx = pf.x as i32 - self.f1_start_x;
                let dy = pf.y as i32 - self.f1_start_y;
                if let Some(dir) = classify_swipe(dx, dy, thresh, false) {
                    self.f1_consumed = true;
                    if shift {
                        self.mark_shift_used(r, params);
                    }
                    out.push(GestureEvent::Pulse { input: dir, fn_layer: shift });
                }
            }
        } else if active_count == 0 && self.f1_down {
            if params.tap_mode == TapMode::TapOnRelease && !self.f1_consumed {
                let dur = now_ms.saturating_sub(self.f1_start_ms);
                if dur <= params.tap_max_ms as u64 {
                    if shift {
                        self.mark_shift_used(r, params);
                    }
                    out.push(GestureEvent::Pulse {
                        input: self.f1_start_quad.tap_input(),
                        fn_layer: shift,
                    });
                }
            }
            self.f1_down = false;
            self.f1_consumed = false;
        }

        out
    }
}

/// Classifies `(dx, dy)` into a 4-way swipe once travel reaches `thresh` and the dominant axis
/// clearly exceeds the minor axis (`>= 1.35x`, preventing accidental diagonal misfires).
fn classify_swipe(dx: i32, dy: i32, thresh: i32, two_finger: bool) -> Option<InputId> {
    let ax = dx.abs();
    let ay = dy.abs();
    if ax < thresh && ay < thresh {
        return None;
    }
    if ax >= ay {
        if ax * 100 < ay * 135 {
            return None;
        }
        Some(match (dx > 0, two_finger) {
            (true, false) => InputId::SwipeRight,
            (false, false) => InputId::SwipeLeft,
            (true, true) => InputId::Swipe2Right,
            (false, true) => InputId::Swipe2Left,
        })
    } else {
        if ay * 100 < ax * 135 {
            return None;
        }
        Some(match (dy > 0, two_finger) {
            (true, false) => InputId::SwipeDown,
            (false, false) => InputId::SwipeUp,
            (true, true) => InputId::Swipe2Down,
            (false, true) => InputId::Swipe2Up,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dualsense_hid::{TouchFinger, Transport};

    fn rep(fn_l: bool, pad_l: bool, click: bool, f0: Option<(u16, u16)>, f1: Option<(u16, u16)>) -> ParsedReport {
        ParsedReport {
            transport: Transport::Usb,
            is_edge: true,
            has_touchpad: true,
            fn_left: fn_l,
            paddle_left: pad_l,
            touchpad_click: click,
            fingers: [
                f0.map(|(x, y)| TouchFinger { active: true, id: 1, x, y }).unwrap_or_default(),
                f1.map(|(x, y)| TouchFinger { active: true, id: 2, x, y }).unwrap_or_default(),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn four_quadrant_hit_testing_matches_1920x1080() {
        assert_eq!(Quadrant::from_xy(0, 0), Quadrant::TopLeft);
        assert_eq!(Quadrant::from_xy(959, 539), Quadrant::TopLeft);
        assert_eq!(Quadrant::from_xy(960, 0), Quadrant::TopRight);
        assert_eq!(Quadrant::from_xy(1919, 539), Quadrant::TopRight);
        assert_eq!(Quadrant::from_xy(0, 540), Quadrant::BottomLeft);
        assert_eq!(Quadrant::from_xy(960, 540), Quadrant::BottomRight);
        assert_eq!(Quadrant::from_xy(1919, 1079), Quadrant::BottomRight);
    }

    #[test]
    fn swipe_fires_once_and_suppresses_tap_on_release() {
        let mut tr = GestureTracker::new();
        let p = GestureParams::default();

        // Touch down at (400, 800)
        assert!(tr.update(&rep(false, false, false, Some((400, 800)), None), 100, p).is_empty());
        // Drag up 300px -> (400, 500) -> fires SwipeUp once
        let ev = tr.update(&rep(false, false, false, Some((400, 500)), None), 140, p);
        assert_eq!(ev, alloc::vec![GestureEvent::Pulse { input: InputId::SwipeUp, fn_layer: false }]);
        // Continue dragging up -> does not re-fire
        assert!(tr.update(&rep(false, false, false, Some((400, 200)), None), 180, p).is_empty());
        // Lift finger quickly -> MUST NOT emit a stray tap!
        assert!(tr.update(&rep(false, false, false, None, None), 200, p).is_empty());
    }

    #[test]
    fn quick_tap_fires_quadrant_and_physical_click_suppresses_tap() {
        let mut tr = GestureTracker::new();
        let p = GestureParams::default();

        // Quick tap in Bottom-Right (1400, 800)
        assert!(tr.update(&rep(false, false, false, Some((1400, 800)), None), 100, p).is_empty());
        let ev = tr.update(&rep(false, false, false, None, None), 180, p);
        assert_eq!(ev, alloc::vec![GestureEvent::Pulse { input: InputId::TpTapBR, fn_layer: false }]);

        // Physical click in Top-Right (1500, 200) -> HoldStart/HoldEnd TpClickTR, NO TpTapTR on lift!
        let ev1 = tr.update(&rep(false, false, true, Some((1500, 200)), None), 500, p);
        assert_eq!(ev1, alloc::vec![GestureEvent::HoldStart { input: InputId::TpClickTR, fn_layer: false }]);
        let ev2 = tr.update(&rep(false, false, false, Some((1500, 200)), None), 560, p);
        assert_eq!(ev2, alloc::vec![GestureEvent::HoldEnd { input: InputId::TpClickTR, fn_layer: false }]);
        let ev3 = tr.update(&rep(false, false, false, None, None), 590, p);
        assert!(ev3.is_empty(), "releasing finger after physical click must not fire a tap");
    }

    #[test]
    fn two_finger_swipe_suppresses_one_finger_swipe_and_tap() {
        let mut tr = GestureTracker::new();
        let p = GestureParams::default();

        assert!(tr.update(&rep(false, false, false, Some((500, 500)), Some((700, 500))), 100, p).is_empty());
        let ev = tr.update(&rep(false, false, false, Some((820, 500)), Some((1020, 500))), 150, p);
        assert_eq!(ev, alloc::vec![GestureEvent::Pulse { input: InputId::Swipe2Right, fn_layer: false }]);
        // Lifting one finger then the other emits nothing
        assert!(tr.update(&rep(false, false, false, Some((1020, 500)), None), 180, p).is_empty());
        assert!(tr.update(&rep(false, false, false, None, None), 210, p).is_empty());
    }

    #[test]
    fn fn_shift_layer_routes_combo_and_preserves_solo_fn_tap() {
        let mut tr = GestureTracker::new();
        let p = GestureParams { fn_layer_mode: FnLayerMode::FnLeft, ..Default::default() };

        // 1. Solo Fn Left press & release -> emits Pulse FnLeft
        assert!(tr.update(&rep(true, false, false, None, None), 100, p).is_empty());
        let solo = tr.update(&rep(false, false, false, None, None), 180, p);
        assert_eq!(solo, alloc::vec![GestureEvent::Pulse { input: InputId::FnLeft, fn_layer: false }]);

        // 2. Hold Fn Left + press Left Paddle -> emits PaddleLeft on fn_layer=true, and releasing Fn Left does NOT fire solo FnLeft!
        assert!(tr.update(&rep(true, false, false, None, None), 300, p).is_empty());
        let combo = tr.update(&rep(true, true, false, None, None), 340, p);
        assert_eq!(combo, alloc::vec![GestureEvent::HoldStart { input: InputId::PaddleLeft, fn_layer: true }]);
        let rel_pad = tr.update(&rep(true, false, false, None, None), 400, p);
        assert_eq!(rel_pad, alloc::vec![GestureEvent::HoldEnd { input: InputId::PaddleLeft, fn_layer: true }]);
        let rel_fn = tr.update(&rep(false, false, false, None, None), 440, p);
        assert!(rel_fn.is_empty(), "releasing Fn after a combo must not emit solo FnLeft");
    }

    #[test]
    fn regular_dualsense_buttons_work_on_base_and_fn_layers() {
        let mut tr = GestureTracker::new();
        let p = GestureParams { fn_layer_mode: FnLayerMode::FnLeft, ..Default::default() };

        // 1. Base-layer PS button & Mute button press/release
        let mut r = rep(false, false, false, None, None);
        r.ps_home = true;
        r.mic_mute = true;
        let down = tr.update(&r, 100, p);
        assert_eq!(
            down,
            alloc::vec![
                GestureEvent::HoldStart { input: InputId::PsButton, fn_layer: false },
                GestureEvent::HoldStart { input: InputId::Mute, fn_layer: false },
            ]
        );
        let up = tr.update(&rep(false, false, false, None, None), 180, p);
        assert_eq!(
            up,
            alloc::vec![
                GestureEvent::HoldEnd { input: InputId::PsButton, fn_layer: false },
                GestureEvent::HoldEnd { input: InputId::Mute, fn_layer: false },
            ]
        );

        // 2. Fn Left + Cross & D-Pad Up -> routes to fn_layer=true, and releasing Fn before Cross keeps fn_layer=true on HoldEnd!
        assert!(tr.update(&rep(true, false, false, None, None), 300, p).is_empty());
        let mut combo = rep(true, false, false, None, None);
        combo.cross = true;
        combo.dpad_up = true;
        let c_down = tr.update(&combo, 340, p);
        assert_eq!(
            c_down,
            alloc::vec![
                GestureEvent::HoldStart { input: InputId::DpadUp, fn_layer: true },
                GestureEvent::HoldStart { input: InputId::Cross, fn_layer: true },
            ]
        );
        // Release Fn Left while Cross & D-Pad Up are still held -> no solo FnLeft pulse!
        let mut still_held = rep(false, false, false, None, None);
        still_held.cross = true;
        still_held.dpad_up = true;
        assert!(tr.update(&still_held, 380, p).is_empty());
        // Now release Cross & D-Pad Up -> HoldEnd MUST still carry fn_layer=true!
        let c_up = tr.update(&rep(false, false, false, None, None), 420, p);
        assert_eq!(
            c_up,
            alloc::vec![
                GestureEvent::HoldEnd { input: InputId::DpadUp, fn_layer: true },
                GestureEvent::HoldEnd { input: InputId::Cross, fn_layer: true },
            ]
        );
    }

    #[test]
    fn stick_digital_4way_and_mouse_delta_and_fn_preset_cycling() {
        let mut tr = GestureTracker::new();
        let p = GestureParams {
            fn_layer_mode: FnLayerMode::PresetBoth,
            fn_cycle_trigger: FnCycleTrigger::Tap,
            ls_mode: StickMode::Digital4Way,
            rs_mode: StickMode::Digital4Way,
            ls_deadzone: 30,
            rs_deadzone: 30,
            ..Default::default()
        };

        // Tap trigger mode: Fn Left cycles -1 immediately, Fn Right cycles +1 immediately
        let mut r = rep(true, false, false, None, None);
        assert_eq!(tr.update(&r, 100, p), alloc::vec![GestureEvent::CyclePreset { delta: -1 }]);
        r.fn_left = false;
        r.fn_right = true;
        assert_eq!(tr.update(&r, 140, p), alloc::vec![GestureEvent::CyclePreset { delta: 1 }]);
        r.fn_right = false;
        assert!(tr.update(&r, 180, p).is_empty());

        // Left stick up (ly=10) + Right stick right (rx=245) -> HoldStart LsUp & RsRight
        r.ly = 10;
        r.rx = 245;
        assert_eq!(
            tr.update(&r, 220, p),
            alloc::vec![
                GestureEvent::HoldStart { input: InputId::LsUp, fn_layer: false },
                GestureEvent::HoldStart { input: InputId::RsRight, fn_layer: false },
            ]
        );
        // Back to center (128, 128) -> HoldEnd both
        r.ly = 128;
        r.rx = 128;
        assert_eq!(
            tr.update(&r, 260, p),
            alloc::vec![
                GestureEvent::HoldEnd { input: InputId::LsUp, fn_layer: false },
                GestureEvent::HoldEnd { input: InputId::RsRight, fn_layer: false },
            ]
        );

        // Stick-to-Mouse deadzone + smooth motion
        let mut acc = (0.0f32, 0.0f32);
        assert_eq!(compute_stick_mouse_delta(132, 125, 14, 20, 16, &mut acc), (0, 0));
        let (dx, dy) = compute_stick_mouse_delta(255, 128, 14, 20, 16, &mut acc);
        assert!(dx > 15 && dy == 0, "expected positive X mouse delta, got ({dx}, {dy})");
        let (dx2, dy2) = compute_stick_mouse_delta(128, 0, 14, 20, 16, &mut acc);
        assert!(dx2 == 0 && dy2 < -15, "expected negative Y mouse delta, got ({dx2}, {dy2})");
    }

    #[test]
    fn fn_preset_cycle_hold_mode_keeps_tap_mappable_and_cycles_on_hold() {
        let mut tr = GestureTracker::new();
        let p = GestureParams {
            fn_layer_mode: FnLayerMode::PresetBoth,
            fn_cycle_trigger: FnCycleTrigger::Hold,
            fn_cycle_hold_ms: 450,
            ..Default::default()
        };

        // 1. Short tap on Fn Left (< 450 ms) -> fires Pulse(FnLeft), does NOT cycle preset!
        assert!(tr.update(&rep(true, false, false, None, None), 1000, p).is_empty());
        assert!(tr.tick(1200, p).is_empty());
        assert_eq!(
            tr.update(&rep(false, false, false, None, None), 1250, p),
            alloc::vec![GestureEvent::Pulse { input: InputId::FnLeft, fn_layer: false }]
        );

        // 2. Short tap on Fn Right (< 450 ms) -> fires Pulse(FnRight), does NOT cycle preset!
        let mut fn_r_down = rep(false, false, false, None, None);
        fn_r_down.fn_right = true;
        assert!(tr.update(&fn_r_down, 1400, p).is_empty());
        assert_eq!(
            tr.update(&rep(false, false, false, None, None), 1600, p),
            alloc::vec![GestureEvent::Pulse { input: InputId::FnRight, fn_layer: false }]
        );

        // 3. Sustained hold on Fn Right (>= 450 ms) -> cycles preset +1 at threshold via tick() even without new reports,
        //    never double-fires, and does NOT fire Pulse(FnRight) on release!
        assert!(tr.update(&fn_r_down, 2000, p).is_empty());
        assert!(tr.tick(2449, p).is_empty());
        assert_eq!(tr.tick(2450, p), alloc::vec![GestureEvent::CyclePreset { delta: 1 }]);
        assert!(tr.tick(2600, p).is_empty());
        assert!(tr.update(&fn_r_down, 2650, p).is_empty());
        assert!(tr.update(&rep(false, false, false, None, None), 2700, p).is_empty());

        // 4. Sustained hold on Fn Left (>= 450 ms) -> cycles preset -1, and release emits nothing!
        assert!(tr.update(&rep(true, false, false, None, None), 3000, p).is_empty());
        assert_eq!(
            tr.update(&rep(true, false, false, None, None), 3500, p),
            alloc::vec![GestureEvent::CyclePreset { delta: -1 }]
        );
        assert!(tr.update(&rep(false, false, false, None, None), 3600, p).is_empty());
    }

    #[test]
    fn fn_and_back_paddles_support_xbox_bridge_toggle_shift_and_preset_modes() {
        // A. Fn Left set to XInputLeft in Hold mode: tap fires FnLeft, hold toggles Xbox Bridge!
        let mut tr = GestureTracker::new();
        let p_fn_xb = GestureParams {
            fn_layer_mode: FnLayerMode::XInputLeft,
            fn_cycle_trigger: FnCycleTrigger::Hold,
            fn_cycle_hold_ms: 450,
            ..Default::default()
        };
        assert!(tr.update(&rep(true, false, false, None, None), 100, p_fn_xb).is_empty());
        assert_eq!(
            tr.update(&rep(false, false, false, None, None), 300, p_fn_xb),
            alloc::vec![GestureEvent::Pulse { input: InputId::FnLeft, fn_layer: false }]
        );
        assert!(tr.update(&rep(true, false, false, None, None), 500, p_fn_xb).is_empty());
        assert_eq!(tr.tick(950, p_fn_xb), alloc::vec![GestureEvent::ToggleXInputBridge]);
        assert!(tr.update(&rep(false, false, false, None, None), 1000, p_fn_xb).is_empty());

        // B. Fn Right set to XInputRight in Tap mode: immediate ToggleXInputBridge on press!
        let p_fn_tap = GestureParams {
            fn_layer_mode: FnLayerMode::XInputRight,
            fn_cycle_trigger: FnCycleTrigger::Tap,
            ..Default::default()
        };
        let mut fn_r = rep(false, false, false, None, None);
        fn_r.fn_right = true;
        assert_eq!(tr.update(&fn_r, 1200, p_fn_tap), alloc::vec![GestureEvent::ToggleXInputBridge]);
        assert!(tr.update(&rep(false, false, false, None, None), 1250, p_fn_tap).is_empty());

        // C. Back Paddles as Shift Layer (Left Paddle L4): holding L4 shifts Cross -> fn_layer=true!
        let mut tr2 = GestureTracker::new();
        let p_pad_shift = GestureParams {
            paddle_mode: FnLayerMode::FnLeft,
            ..Default::default()
        };
        assert!(tr2.update(&rep(false, true, false, None, None), 100, p_pad_shift).is_empty());
        let mut combo = rep(false, true, false, None, None);
        combo.cross = true;
        assert_eq!(
            tr2.update(&combo, 140, p_pad_shift),
            alloc::vec![GestureEvent::HoldStart { input: InputId::Cross, fn_layer: true }]
        );
        assert_eq!(
            tr2.update(&rep(false, true, false, None, None), 180, p_pad_shift),
            alloc::vec![GestureEvent::HoldEnd { input: InputId::Cross, fn_layer: true }]
        );
        // Releasing L4 after using it as Shift emits NO solo tap!
        assert!(tr2.update(&rep(false, false, false, None, None), 220, p_pad_shift).is_empty());

        // D. Back Paddles as Cycle Presets (Hold) & Toggle Xbox Bridge (Hold/Tap):
        let mut tr3 = GestureTracker::new();
        let p_pad_preset = GestureParams {
            paddle_mode: FnLayerMode::PresetBoth,
            paddle_trigger: FnCycleTrigger::Hold,
            paddle_hold_ms: 400,
            ..Default::default()
        };
        // Short tap on L4 -> Pulse(PaddleLeft); hold L4 >= 400 ms -> CyclePreset(-1)
        assert!(tr3.update(&rep(false, true, false, None, None), 100, p_pad_preset).is_empty());
        assert_eq!(
            tr3.update(&rep(false, false, false, None, None), 250, p_pad_preset),
            alloc::vec![GestureEvent::Pulse { input: InputId::PaddleLeft, fn_layer: false }]
        );
        assert!(tr3.update(&rep(false, true, false, None, None), 400, p_pad_preset).is_empty());
        assert_eq!(tr3.tick(800, p_pad_preset), alloc::vec![GestureEvent::CyclePreset { delta: -1 }]);
        assert!(tr3.update(&rep(false, false, false, None, None), 850, p_pad_preset).is_empty());

        // Right Paddle R4 set to Toggle Xbox Bridge (Hold): tap fires PaddleRight, hold toggles Xbox Bridge!
        let p_pad_xb = GestureParams {
            paddle_mode: FnLayerMode::XInputRight,
            paddle_trigger: FnCycleTrigger::Hold,
            paddle_hold_ms: 400,
            ..Default::default()
        };
        let mut r4 = rep(false, false, false, None, None);
        r4.paddle_right = true;
        assert!(tr3.update(&r4, 1000, p_pad_xb).is_empty());
        assert_eq!(
            tr3.update(&rep(false, false, false, None, None), 1200, p_pad_xb),
            alloc::vec![GestureEvent::Pulse { input: InputId::PaddleRight, fn_layer: false }]
        );
        assert!(tr3.update(&r4, 1400, p_pad_xb).is_empty());
        assert_eq!(tr3.tick(1800, p_pad_xb), alloc::vec![GestureEvent::ToggleXInputBridge]);
        assert!(tr3.update(&rep(false, false, false, None, None), 1850, p_pad_xb).is_empty());
    }
}
