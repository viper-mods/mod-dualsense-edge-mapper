//! Native GTA VI control suppression for mapped DualSense Edge & Touchpad inputs.
//!
//! Calls GTA VI's lock-protected `DISABLE_CONTROL_ACTION` script command (`RVA 0x04BC94F0`,
//! verified zero-TLS global SRW lock) with `disable_related = false` at 125 Hz from our
//! background HID thread (plus home-thread fallback). Because no game code is detoured, this
//! has **zero hook conflicts** with Aircraft Tools, Universal Wheel, Manual Transmission, or
//! any other VIper mod, and leaves zero gaps between 60/120 FPS frames.

use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use viper::controls::Control;

use crate::config::{Config, OverrideTouchpadMode};
use crate::dualsense_hid::ParsedReport;
use crate::gesture::{InputId, Quadrant};

/// Verified GTA VI `ACTION_HASH_TABLE` (`RVA 0x0619_1240`) control hashes for Touchpad Click /
/// View button camera switching.
pub const TOUCHPAD_CAMERA_CONTROLS: &[Control] = &[
    Control::named("INPUT_NEXT_CAMERA"),   // [  1] 0x7F8D09B8
    Control::named("INPUT_PREV_CAMERA"),   // [  2] 0x098C0832
    Control::named("INPUT_SWITCH_CAMERA"), // [  3] 0x9EFB5650
    Control::named("INPUT_CINEMATIC_CAM"), // [138] 0x620A6C5E
    Control::named("INPUT_SCRIPT_SELECT"), // [715] 0xC8722109
];

// Bitmask bits stored in `ACTIVE_MASK`.
pub const BIT_TOUCHPAD_CLICK: u32 = 1 << 0;
pub const BIT_CROSS: u32 = 1 << 1;
pub const BIT_CIRCLE: u32 = 1 << 2;
pub const BIT_SQUARE: u32 = 1 << 3;
pub const BIT_TRIANGLE: u32 = 1 << 4;
pub const BIT_DPAD_UP: u32 = 1 << 5;
pub const BIT_DPAD_DOWN: u32 = 1 << 6;
pub const BIT_DPAD_LEFT: u32 = 1 << 7;
pub const BIT_DPAD_RIGHT: u32 = 1 << 8;
pub const BIT_L1: u32 = 1 << 9;
pub const BIT_R1: u32 = 1 << 10;
pub const BIT_L2: u32 = 1 << 11;
pub const BIT_R2: u32 = 1 << 12;
pub const BIT_L3: u32 = 1 << 13;
pub const BIT_R3: u32 = 1 << 14;
pub const BIT_CREATE: u32 = 1 << 15;
pub const BIT_OPTIONS: u32 = 1 << 16;

/// Verified regular DualSense button -> GTA VI control action mappings (all hashes verified in
/// `game_scarlett_master.exe` `ACTION_HASH_TABLE` at `RVA 0x0619_1240`).
const REGULAR_SUPPRESS_TABLE: &[(u32, InputId, &[Control])] = &[
    (
        BIT_CROSS,
        InputId::Cross,
        &[
            Control::named("INPUT_SPRINT"),
            Control::named("INPUT_VEH_HANDBRAKE"),
            Control::named("INPUT_SCRIPT_RDOWN"),
        ],
    ),
    (
        BIT_CIRCLE,
        InputId::Circle,
        &[
            Control::named("INPUT_RELOAD"),
            Control::named("INPUT_MELEE_ATTACK_LIGHT"),
            Control::named("INPUT_SCRIPT_RRIGHT"),
        ],
    ),
    (
        BIT_SQUARE,
        InputId::Square,
        &[
            Control::named("INPUT_JUMP"),
            Control::named("INPUT_SCRIPT_RLEFT"),
        ],
    ),
    (
        BIT_TRIANGLE,
        InputId::Triangle,
        &[
            Control::named("INPUT_ENTER"),
            Control::named("INPUT_VEH_EXIT"),
            Control::named("INPUT_SCRIPT_RUP"),
        ],
    ),
    (
        BIT_DPAD_UP,
        InputId::DpadUp,
        &[
            Control::named("INPUT_PHONE"),
            Control::named("INPUT_SCRIPT_PAD_UP"),
        ],
    ),
    (
        BIT_DPAD_DOWN,
        InputId::DpadDown,
        &[
            Control::named("INPUT_CHARACTER_WHEEL"),
            Control::named("INPUT_HUD_SPECIAL"),
            Control::named("INPUT_MULTIPLAYER_INFO"),
            Control::named("INPUT_SCRIPT_PAD_DOWN"),
        ],
    ),
    (
        BIT_DPAD_LEFT,
        InputId::DpadLeft,
        &[
            Control::named("INPUT_VEH_PREV_RADIO"),
            Control::named("INPUT_SCRIPT_PAD_LEFT"),
        ],
    ),
    (
        BIT_DPAD_RIGHT,
        InputId::DpadRight,
        &[
            Control::named("INPUT_CONTEXT"),
            Control::named("INPUT_VEH_HEADLIGHT"),
            Control::named("INPUT_VEH_NEXT_RADIO"),
            Control::named("INPUT_SCRIPT_PAD_RIGHT"),
        ],
    ),
    (
        BIT_L1,
        InputId::L1,
        &[
            Control::named("INPUT_VEH_AIM"),
            Control::named("INPUT_VEH_ATTACK"),
            Control::named("INPUT_SCRIPT_LB"),
        ],
    ),
    (
        BIT_R1,
        InputId::R1,
        &[
            Control::named("INPUT_COVER"),
            Control::named("INPUT_VEH_HANDBRAKE"),
            Control::named("INPUT_SCRIPT_RB"),
        ],
    ),
    (
        BIT_L2,
        InputId::L2,
        &[
            Control::named("INPUT_AIM"),
            Control::named("INPUT_VEH_BRAKE"),
            Control::named("INPUT_SCRIPT_LT"),
        ],
    ),
    (
        BIT_R2,
        InputId::R2,
        &[
            Control::named("INPUT_ATTACK"),
            Control::named("INPUT_VEH_ACCELERATE"),
            Control::named("INPUT_SCRIPT_RT"),
        ],
    ),
    (
        BIT_L3,
        InputId::L3,
        &[
            Control::named("INPUT_DUCK"),
            Control::named("INPUT_VEH_HORN"),
            Control::named("INPUT_SCRIPT_LS"),
        ],
    ),
    (
        BIT_R3,
        InputId::R3,
        &[
            Control::named("INPUT_LOOK_BEHIND"),
            Control::named("INPUT_SCRIPT_RS"),
        ],
    ),
    (
        BIT_CREATE,
        InputId::Create,
        &[
            Control::named("INPUT_MAP"),
            Control::named("INPUT_SCRIPT_SELECT"),
        ],
    ),
    (
        BIT_OPTIONS,
        InputId::Options,
        &[
            Control::named("INPUT_FRONTEND_PAUSE"),
            Control::named("INPUT_FRONTEND_PAUSE_ALTERNATE"),
        ],
    ),
];

/// Grace period (ms) to keep `INPUT_NEXT_CAMERA` suppressed in `SmartTouch` mode after a bound
/// touchpad quadrant touch or click releases so GTA VI never sees a release-edge camera change.
const SMART_TOUCH_GRACE_MS: u64 = 450;

static GAME_READY: AtomicBool = AtomicBool::new(false);
static ACTIVE_MASK: AtomicU32 = AtomicU32::new(0);
static SMART_UNTIL_MS: AtomicU64 = AtomicU64::new(0);
static SUPPRESS_CALLS: AtomicU32 = AtomicU32::new(0);

pub fn set_game_ready(ready: bool) {
    if !ready {
        ACTIVE_MASK.store(0, Ordering::Release);
    }
    GAME_READY.store(ready, Ordering::Release);
}

#[allow(dead_code)]
pub fn active_mask() -> u32 {
    ACTIVE_MASK.load(Ordering::Relaxed)
}

#[allow(dead_code)]
pub fn suppress_call_count() -> u32 {
    SUPPRESS_CALLS.load(Ordering::Relaxed)
}

/// Returns whether any of the 4 Touchpad Click quadrants has an active binding (base or Fn layer).
pub fn any_tp_click_bound(cfg: &Config) -> bool {
    const CLICKS: [InputId; 4] = [
        InputId::TpClickTL,
        InputId::TpClickTR,
        InputId::TpClickBL,
        InputId::TpClickBR,
    ];
    CLICKS
        .iter()
        .any(|&id| !cfg.binding(id, false).is_none() || !cfg.binding(id, true).is_none())
}

/// Returns whether a finger is currently touching/clicking a bound Touchpad Click quadrant.
fn touching_bound_click_quadrant(cfg: &Config, parsed: &ParsedReport) -> bool {
    for f in &parsed.fingers {
        if f.active {
            let click_id = Quadrant::from_xy(f.x, f.y).click_input();
            if !cfg.binding(click_id, false).is_none() || !cfg.binding(click_id, true).is_none() {
                return true;
            }
        }
    }
    parsed.touchpad_click && any_tp_click_bound(cfg)
}

/// Pure bitmask calculator (unit-tested on host).
pub fn compute_mask(
    cfg: &Config,
    connected: bool,
    menu_blocking: bool,
    parsed: &ParsedReport,
    now_ms: u64,
    smart_until_ms: &mut u64,
) -> u32 {
    if !cfg.enabled || !connected {
        return 0;
    }

    let mut mask = 0u32;

    match cfg.override_tp_click {
        OverrideTouchpadMode::Off => {}
        OverrideTouchpadMode::WhenBound => {
            if any_tp_click_bound(cfg) {
                mask |= BIT_TOUCHPAD_CLICK;
            }
        }
        OverrideTouchpadMode::SmartTouch => {
            if touching_bound_click_quadrant(cfg, parsed) {
                *smart_until_ms = now_ms.saturating_add(SMART_TOUCH_GRACE_MS);
            }
            if now_ms < *smart_until_ms {
                mask |= BIT_TOUCHPAD_CLICK;
            }
        }
        OverrideTouchpadMode::Always => {
            mask |= BIT_TOUCHPAD_CLICK;
        }
    }

    // Never suppress regular button navigation while any VIper menu is open.
    if cfg.suppress_regular_btns && !menu_blocking {
        for &(bit, id, _) in REGULAR_SUPPRESS_TABLE {
            if !cfg.binding(id, false).is_none() {
                mask |= bit;
            }
        }
    }

    mask
}

/// Updates the shared atomic suppression mask from current config and controller snapshot.
pub fn update_mask(cfg: &Config, connected: bool, menu_blocking: bool, parsed: &ParsedReport, now_ms: u64) {
    let mut smart = SMART_UNTIL_MS.load(Ordering::Relaxed);
    let mask = compute_mask(cfg, connected, menu_blocking, parsed, now_ms, &mut smart);
    SMART_UNTIL_MS.store(smart, Ordering::Relaxed);
    ACTIVE_MASK.store(mask, Ordering::Release);
}

/// Applies `DISABLE_CONTROL_ACTION` for every active bit in `ACTIVE_MASK`.
/// Safe to invoke from both the 4 ms background HID worker thread (125 Hz) and the home thread.
pub fn apply_now() {
    if !GAME_READY.load(Ordering::Acquire) {
        return;
    }
    let mask = ACTIVE_MASK.load(Ordering::Acquire);
    if mask == 0 {
        return;
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        if !viper_rt::link::is_linked() {
            return;
        }
        if mask & BIT_TOUCHPAD_CLICK != 0 {
            for &c in TOUCHPAD_CAMERA_CONTROLS {
                disable_control_raw(c);
            }
        }
        if mask & !BIT_TOUCHPAD_CLICK != 0 {
            for &(bit, _, controls) in REGULAR_SUPPRESS_TABLE {
                if mask & bit != 0 {
                    for &c in controls {
                        disable_control_raw(c);
                    }
                }
            }
        }
        SUPPRESS_CALLS.fetch_add(1, Ordering::Relaxed);
    }
    #[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
    {
        let _ = SUPPRESS_CALLS.fetch_add(1, Ordering::Relaxed);
    }
}

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
#[inline]
fn disable_control_raw(c: Control) {
    use viper_rt::command::{self as raw_cmd, Args as CmdArgs};
    use viper_rt::layout::game as g_layout;
    let mut a = CmdArgs::new();
    a.i32(0).u32(c.hash()).bool(false);
    // SAFETY: `DISABLE_CONTROL_ACTION` (`0x04BC94F0`) takes its own global SRW lock and reads no
    // script-thread TLS; verified safe across worker threads.
    unsafe { raw_cmd::call(&g_layout::DISABLE_CONTROL_ACTION, &a, 0) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ActionBind;
    use crate::dualsense_hid::TouchFinger;

    #[test]
    fn touchpad_camera_control_hashes_match_verified_game_table() {
        let hashes: [u32; 5] = [
            0x7F8D_09B8, // INPUT_NEXT_CAMERA
            0x098C_0832, // INPUT_PREV_CAMERA
            0x9EFB_5650, // INPUT_SWITCH_CAMERA
            0x620A_6C5E, // INPUT_CINEMATIC_CAM
            0xC872_2109, // INPUT_SCRIPT_SELECT
        ];
        assert_eq!(TOUCHPAD_CAMERA_CONTROLS.len(), hashes.len());
        for (c, expected) in TOUCHPAD_CAMERA_CONTROLS.iter().zip(hashes.iter()) {
            assert_eq!(c.hash(), *expected);
        }
    }

    #[test]
    fn when_bound_mode_suppresses_camera_only_when_tp_click_is_bound() {
        let mut cfg = Config::default();
        assert_eq!(cfg.override_tp_click, OverrideTouchpadMode::WhenBound);
        let p = ParsedReport::default();
        let mut smart = 0u64;

        // No touchpad click bound -> no suppression
        assert_eq!(compute_mask(&cfg, true, false, &p, 1000, &mut smart), 0);

        // Bind a swipe only -> still no touchpad click suppression in WhenBound mode
        cfg.base_binds[InputId::SwipeUp as usize] = ActionBind::parse("F9");
        assert_eq!(compute_mask(&cfg, true, false, &p, 1000, &mut smart), 0);

        // Bind any touchpad click quadrant -> immediately suppresses native Change View
        cfg.base_binds[InputId::TpClickTL as usize] = ActionBind::parse("Home");
        assert_eq!(compute_mask(&cfg, true, false, &p, 1000, &mut smart), BIT_TOUCHPAD_CLICK);

        // Controller disconnected or mapper disabled -> zero suppression
        assert_eq!(compute_mask(&cfg, false, false, &p, 1000, &mut smart), 0);
        cfg.enabled = false;
        assert_eq!(compute_mask(&cfg, true, false, &p, 1000, &mut smart), 0);
    }

    #[test]
    fn smart_touch_mode_suppresses_only_bound_quadrant_plus_grace() {
        let mut cfg = Config::default();
        cfg.override_tp_click = OverrideTouchpadMode::SmartTouch;
        cfg.base_binds[InputId::TpClickTL as usize] = ActionBind::parse("F9");
        let mut smart = 0u64;

        // Touching unbound Bottom-Right quadrant -> NOT suppressed
        let mut br = ParsedReport::default();
        br.fingers[0] = TouchFinger { active: true, id: 1, x: 1500, y: 800 };
        assert_eq!(compute_mask(&cfg, true, false, &br, 1000, &mut smart), 0);

        // Touching bound Top-Left quadrant -> suppressed + extends grace window
        let mut tl = ParsedReport::default();
        tl.fingers[0] = TouchFinger { active: true, id: 2, x: 300, y: 200 };
        assert_eq!(compute_mask(&cfg, true, false, &tl, 1100, &mut smart), BIT_TOUCHPAD_CLICK);

        // Finger lifted 200ms later -> STILL suppressed during grace period
        let idle = ParsedReport::default();
        assert_eq!(compute_mask(&cfg, true, false, &idle, 1300, &mut smart), BIT_TOUCHPAD_CLICK);
        // 500ms after lift -> grace expired, native Change View restored
        assert_eq!(compute_mask(&cfg, true, false, &idle, 1600, &mut smart), 0);
    }

    #[test]
    fn regular_button_suppression_respects_toggle_and_menu_blocking() {
        let mut cfg = Config::default();
        cfg.base_binds[InputId::Cross as usize] = ActionBind::parse("F10");
        cfg.base_binds[InputId::DpadUp as usize] = ActionBind::parse("F11");
        let p = ParsedReport::default();
        let mut smart = 0u64;

        // Default suppress_regular_btns = false -> does NOT suppress Cross / D-Pad Up
        assert_eq!(compute_mask(&cfg, true, false, &p, 1000, &mut smart), 0);

        // Enable suppress_regular_btns -> suppresses bound Cross & D-Pad Up
        cfg.suppress_regular_btns = true;
        assert_eq!(
            compute_mask(&cfg, true, false, &p, 1000, &mut smart),
            BIT_CROSS | BIT_DPAD_UP
        );

        // While a VIper menu is open -> regular buttons are NOT suppressed so menu nav works
        assert_eq!(compute_mask(&cfg, true, true, &p, 1000, &mut smart), 0);
    }
}
