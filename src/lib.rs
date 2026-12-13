//! DualSense Edge & Touchpad Mapper (`viper_dualsense_edge_mapper`) — shared-read native Sony
//! DualSense Edge (`054C:0DF2`) & DualSense (`054C:0CE6`) USB/Bluetooth HID mapper for GTA VI.
//!
//! Preserves 100% native DualSense haptics, adaptive triggers, and PS5 rumble without DS4Windows
//! or DSX, while mapping Fn Left, Fn Right, Left/Right Back Paddles (L4/R4), 4-quadrant Touchpad
//! Clicks, 4-quadrant Taps, 1-Finger & 2-Finger Swipes, and an optional Fn Shift Layer to any
//! keyboard key/combo or direct VIper mod menu/bus action.

#![no_std]
extern crate alloc;

mod config;
mod dispatch;
mod dualsense_hid;
mod gesture;
mod menu;
mod suppress;
mod worker;

use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;

use viper::{Flow, Game, Mod, Result};

use crate::config::Config;
use crate::dispatch::Dispatcher;
use crate::gesture::GestureTracker;
use crate::menu::{EdgeMenu, MapperState};

viper::register!(register);

const MOD_VERSION: &str = "0.1.2";
const TICK_MS: u64 = 16;

fn load_config(g: &Game<'_>, m_settings: &[(String, String)]) -> Config {
    let mut cfg = Config::default();
    let pairs = g.store().with_prefix("dsedge.");
    cfg.apply_kv(|k| pairs.iter().find(|(pk, _)| pk == k).map(|(_, v)| v.as_str()));
    // Apply `[mod]` TOML overrides from the VIper Launcher HTML settings UI.
    cfg.apply_kv(|k| m_settings.iter().find(|(pk, _)| pk == k).map(|(_, v)| v.as_str()));
    cfg
}

pub(crate) fn save_config(g: &Game<'_>, cfg: &Config) {
    let store = g.store();
    for (k, v) in cfg.to_kv() {
        let _ = store.set(&k, &v);
    }
    let _ = store.save();
}

fn read_mod_toml_settings(m: &Mod) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for k in Config::toml_keys() {
        if let Some(v) = m.setting(&k) {
            out.push((k, String::from(v)));
        }
    }
    out
}

fn register(m: &mut Mod) {
    let toml_settings = read_mod_toml_settings(m);
    let state = Rc::new(RefCell::new(MapperState::new(Config::default())));
    let tracker = Rc::new(RefCell::new(GestureTracker::new()));
    let dispatcher = Rc::new(RefCell::new(Dispatcher::new()));

    // Canonical unbound Mod Menu registration (VIper Key Bindings assigns free F5-F12 automatically;
    // also accessible from the controller via L3 + R3 VIper Mods picker).
    m.mod_menu(EdgeMenu::new(state.clone()));

    let st_start = state.clone();
    let tr_start = tracker.clone();
    let dp_start = dispatcher.clone();
    m.on_start(move |g| -> Result<()> {
        let cfg = load_config(g, &toml_settings);
        let (base_n, fn_n) = cfg.bound_count();
        viper::log!(
            "dualsense-edge-mapper: v{MOD_VERSION} started (enabled={}, base_binds={base_n}, fn_binds={fn_n}, fn_layer={}, override_tp={})",
            cfg.enabled,
            cfg.fn_layer_mode.label(),
            cfg.override_tp_click.label()
        );
        st_start.borrow_mut().cfg = cfg;
        suppress::set_game_ready(true);
        worker::ensure_started();

        #[cfg(feature = "test-hook")]
        {
            if g.store().get("dsedge.test").map(|v| v == "true").unwrap_or(false) {
                test_hook::enable(&st_start);
            }
        }

        let st_tick = st_start.clone();
        let tr_tick = tr_start.clone();
        let dp_tick = dp_start.clone();
        let _ = g.every(TICK_MS, move |g| {
            if !worker::thread_running() {
                worker::poll_fallback();
            }
            let now = g.now_ms();

            #[cfg(feature = "test-hook")]
            test_hook::step(now);

            let cfg = st_tick.borrow().cfg.clone();
            let mut disp = dp_tick.borrow_mut();
            disp.tick(now);

            if !cfg.enabled {
                suppress::update_mask(&cfg, false, false, &dualsense_hid::ParsedReport::default(), now);
                let releases = tr_tick.borrow_mut().reset();
                for ev in releases {
                    disp.apply_event(g, &cfg, ev, now, false);
                }
                disp.release_all();
                return Ok(Flow::Continue);
            }

            let snap = worker::latest_snapshot();
            if !snap.connected {
                suppress::update_mask(&cfg, false, false, &snap.parsed, now);
                let releases = tr_tick.borrow_mut().reset();
                for ev in releases {
                    disp.apply_event(g, &cfg, ev, now, false);
                }
                return Ok(Flow::Continue);
            }

            let menu_blocking = viper_rt::bus::any_menu_blocking(now);
            suppress::update_mask(&cfg, true, menu_blocking, &snap.parsed, now);
            suppress::apply_now();
            let events = tr_tick.borrow_mut().update(&snap.parsed, now, cfg.gesture_params());
            for ev in events {
                disp.apply_event(g, &cfg, ev, now, menu_blocking);
            }

            #[cfg(feature = "test-hook")]
            test_hook::log_summary(now);

            Ok(Flow::Continue)
        });
        Ok(())
    });

    let dp_unload = dispatcher.clone();
    m.on_unload(move |_g| {
        viper::log!("dualsense-edge-mapper: unloading — releasing held keys and closing HID");
        suppress::set_game_ready(false);
        dp_unload.borrow_mut().release_all();
        worker::stop();
        Ok(())
    });
}

#[cfg(feature = "test-hook")]
mod test_hook {
    use super::*;
    use crate::config::ActionBind;
    use crate::dualsense_hid::{
        self, ControllerSnapshot, Transport, BTN2_EDGE_FN_LEFT, BTN2_EDGE_PADDLE_L, BTN2_EDGE_PADDLE_R,
        BTN2_TOUCHPAD, PID_DUALSENSE_EDGE, SONY_VID,
    };
    use crate::gesture::{FnLayerMode, InputId};
    use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    static ENABLED: AtomicBool = AtomicBool::new(false);
    static START_MS: AtomicU64 = AtomicU64::new(0);
    static LAST_LOG_MS: AtomicU64 = AtomicU64::new(0);

    fn pack_touch(active: bool, id: u8, x: u16, y: u16) -> [u8; 4] {
        let contact = (id & 0x7F) | if active { 0 } else { 0x80 };
        [contact, (x & 0xFF) as u8, (((y & 0x0F) << 4) | ((x >> 8) & 0x0F)) as u8, ((y >> 4) & 0xFF) as u8]
    }

    fn make_usb_snap(b2: u8, f0: Option<(u16, u16)>, f1: Option<(u16, u16)>, seq: u32) -> ControllerSnapshot {
        let mut raw = [0u8; 64];
        raw[0] = 0x01;
        raw[10] = b2;
        if let Some((x, y)) = f0 {
            raw[33..37].copy_from_slice(&pack_touch(true, 1, x, y));
        } else {
            raw[33..37].copy_from_slice(&pack_touch(false, 1, 0, 0));
        }
        if let Some((x, y)) = f1 {
            raw[37..41].copy_from_slice(&pack_touch(true, 2, x, y));
        } else {
            raw[37..41].copy_from_slice(&pack_touch(false, 2, 0, 0));
        }
        let parsed = dualsense_hid::parse_report(&raw, true).unwrap();
        ControllerSnapshot {
            connected: true,
            vid: SONY_VID,
            pid: PID_DUALSENSE_EDGE,
            name: String::from("DualSense Edge Wireless Controller"),
            transport: Transport::Usb,
            reports: seq,
            parsed,
            raw_head: raw[..44].to_vec(),
            note: String::from("synthetic"),
        }
    }

    pub fn enable(state: &Rc<RefCell<MapperState>>) {
        ENABLED.store(true, Ordering::Release);
        let mut st = state.borrow_mut();
        st.cfg.enabled = true;
        st.cfg.fn_layer_mode = FnLayerMode::FnLeft;
        st.cfg.base_binds[InputId::PaddleLeft as usize] = ActionBind::parse("PageDown"); // VK 0x22
        st.cfg.base_binds[InputId::SwipeUp as usize] = ActionBind::parse("F9");         // VK 0x78
        st.cfg.base_binds[InputId::TpClickTR as usize] = ActionBind::parse("Home");     // VK 0x24
        st.cfg.fn_binds[InputId::PaddleRight as usize] = ActionBind::parse("F10");      // VK 0x79
        viper::log!("dualsense-edge-mapper: test-hook synthetic DualSense Edge active");
    }

    pub fn step(now: u64) {
        if !ENABLED.load(Ordering::Acquire) {
            return;
        }
        let t0 = START_MS.load(Ordering::Relaxed);
        let t0 = if t0 == 0 {
            START_MS.store(now, Ordering::Relaxed);
            now
        } else {
            t0
        };
        let dt = now.saturating_sub(t0);
        let snap = if dt < 1000 {
            make_usb_snap(0, None, None, 1)
        } else if dt < 1400 {
            // 1. Left Back Paddle (L4) -> PageDown
            make_usb_snap(BTN2_EDGE_PADDLE_L, None, None, 2)
        } else if dt < 1800 {
            make_usb_snap(0, None, None, 3)
        } else if dt < 2000 {
            // 2. Touchpad Swipe Up start (600, 820)
            make_usb_snap(0, Some((600, 820)), None, 4)
        } else if dt < 2400 {
            // 2b. Touchpad Swipe Up end (600, 460) -> F9
            make_usb_snap(0, Some((600, 460)), None, 5)
        } else if dt < 2800 {
            make_usb_snap(0, None, None, 6)
        } else if dt < 3200 {
            // 3. Touchpad Click Top-Right (1500, 200) -> Home
            make_usb_snap(BTN2_TOUCHPAD, Some((1500, 200)), None, 7)
        } else if dt < 3600 {
            make_usb_snap(0, None, None, 8)
        } else if dt < 3800 {
            // 4a. Hold Fn Left
            make_usb_snap(BTN2_EDGE_FN_LEFT, None, None, 9)
        } else if dt < 4200 {
            // 4b. Fn Left + Right Back Paddle (R4) -> F10
            make_usb_snap(BTN2_EDGE_FN_LEFT | BTN2_EDGE_PADDLE_R, None, None, 10)
        } else {
            make_usb_snap(0, None, None, 11)
        };
        worker::set_synthetic_snapshot(Some(snap));
    }

    pub fn log_summary(now: u64) {
        if !ENABLED.load(Ordering::Acquire) {
            return;
        }
        let prev = LAST_LOG_MS.load(Ordering::Relaxed);
        if now.saturating_sub(prev) < 1500 {
            return;
        }
        LAST_LOG_MS.store(now, Ordering::Relaxed);
        let taps = dispatch::bus_key_taps();
        viper::log!(
            "dualsense-edge-mapper: test diag polls={} dispatched={} suppress_mask=0x{:x} suppress_calls={} bus_taps(PgDn={},F9={},Home={},F10={})",
            worker::poll_count(),
            dispatch::dispatch_count(),
            suppress::active_mask(),
            suppress::suppress_call_count(),
            taps[0x22],
            taps[0x78],
            taps[0x24],
            taps[0x79],
        );
    }
}
