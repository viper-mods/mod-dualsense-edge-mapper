//! DualSense Edge & Touchpad Mapper (`viper_dualsense_edge_mapper`) — shared-read native Sony
//! DualSense Edge (`054C:0DF2`) & DualSense (`054C:0CE6`) USB/Bluetooth HID mapper for GTA VI.
//!
//! Preserves 100% native DualSense haptics, adaptive triggers, and PS5 rumble without DS4Windows
//! or DSX, while mapping ALL DualSense & DualSense Edge buttons, 4-quadrant Touchpad Clicks &
//! Taps, 1-Finger & 2-Finger Swipes, Left/Right Analog Sticks (to Mouse or 4-Way Digital),
//! Mouse-Direction buttons, optional Fn Shift Layer, and Fn Preset Cycling — with a synchronous
//! per-frame `CControlMgr::Update` hook for 0-leak native Touchpad Click override and a 250 Hz
//! worker thread with minimum-hold + rapid-shift queuing so zero taps are ever dropped.

#![no_std]
extern crate alloc;

mod config;
mod dispatch;
mod dualsense_hid;
mod gesture;
mod menu;
mod suppress;
mod worker;
mod xinput_bridge;

use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;

use viper::{Flow, Game, Mod, Result};

use crate::config::Config;
use crate::dispatch::PendingHomeAction;
use crate::menu::{EdgeMenu, MapperState};

viper::register!(register);

const MOD_VERSION: &str = "0.1.5-beta.2";
const TICK_MS: u64 = 16;
const BUS_SCAN_MS: u64 = 4000;

fn load_config(g: &Game<'_>, m_settings: &[(String, String)]) -> Config {
    let mut cfg = Config::default();
    let pairs = g.store().with_prefix("dsedge.");
    cfg.apply_kv(|k| pairs.iter().find(|(pk, _)| pk == k).map(|(_, v)| v.as_str()));
    // Apply `[mod]` TOML overrides from the VIper Launcher HTML settings UI.
    cfg.apply_kv(|k| m_settings.iter().find(|(pk, _)| pk == k).map(|(_, v)| v.as_str()));
    cfg
}

pub(crate) fn save_config(g: &Game<'_>, cfg: &Config) {
    worker::set_config(cfg);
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

fn sanitize_field(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '|' | ';' | '\t' | '\r' | '\n' => ' ',
            _ => c,
        })
        .collect()
}

fn encode_bus_actions(actions: &[(u8, String, String, String)]) -> String {
    let mut items = Vec::with_capacity(actions.len());
    for (kind, module, name, help) in actions {
        let k = match *kind {
            viper_rt::bus::KIND_MENU => "menu",
            viper_rt::bus::KIND_COMMAND => "cmd",
            _ => "export",
        };
        items.push(format!(
            "{k}|{}|{}|{}",
            sanitize_field(module),
            sanitize_field(name),
            sanitize_field(help)
        ));
    }
    items.join(";;")
}

fn register(m: &mut Mod) {
    let toml_settings = read_mod_toml_settings(m);
    let state = Rc::new(RefCell::new(MapperState::new(Config::default())));

    // Canonical unbound Mod Menu registration (VIper Key Bindings assigns free F5-F12 automatically;
    // also accessible from the controller via View+DPadDown / L3+R3 VIper Mods picker).
    m.mod_menu(EdgeMenu::new(state.clone()));

    let st_start = state.clone();
    m.on_start(move |g| -> Result<()> {
        let cfg = load_config(g, &toml_settings);
        let (base_n, fn_n) = cfg.bound_count();
        viper::log!(
            "dualsense-edge-mapper: v{MOD_VERSION} started (enabled={}, preset={}/{}:'{}', base_binds={base_n}, fn_binds={fn_n}, fn_mode={} [{}:{}ms], pad_mode={} [{}:{}ms], override_tp={}, min_hold={}ms, xinput={}/{})",
            cfg.enabled,
            cfg.active_preset_idx() + 1,
            cfg.preset_count,
            cfg.active_preset_name(),
            cfg.fn_layer_mode.label(),
            cfg.fn_cycle_trigger.as_str(),
            cfg.fn_cycle_hold_ms,
            cfg.paddle_mode.paddle_label(),
            cfg.paddle_trigger.as_str(),
            cfg.paddle_hold_ms,
            cfg.override_tp_click.label(),
            cfg.min_hold_ms,
            cfg.xinput_bridge_mode.label(),
            cfg.xinput_slot_policy.label()
        );
        worker::set_config(&cfg);
        st_start.borrow_mut().cfg = cfg;
        suppress::install_frame_hook();
        suppress::set_game_ready(true);
        xinput_bridge::install_or_rescan();
        worker::ensure_started();

        #[cfg(feature = "test-hook")]
        {
            if g.store().get("dsedge.test").map(|v| v == "true").unwrap_or(false) {
                test_hook::enable(&st_start);
                let xres = xinput_bridge::run_live_self_test();
                viper::log!("dualsense-edge-mapper: xinput_bridge live self-test: {xres}");
            }
        }

        let st_tick = st_start.clone();
        let mut last_bus_scan_ms: u64 = 0;
        let mut last_bus_encoded = String::new();
        let _ = g.every(TICK_MS, move |g| {
            let now = g.now_ms();
            let menu_blocking = viper_rt::bus::any_menu_blocking(now);
            worker::set_menu_blocking(menu_blocking);

            #[cfg(feature = "test-hook")]
            test_hook::step(now);

            if !worker::thread_running() {
                worker::poll_fallback(now);
                suppress::apply_now();
            }

            // Execute queued home-thread actions (BusMenu, BusExport, Fn Preset Cycling).
            for act in worker::drain_home_actions() {
                match act {
                    PendingHomeAction::CyclePreset { delta } => {
                        let (idx, count, name, cfg_copy) = {
                            let mut st = st_tick.borrow_mut();
                            let (idx, name) = st.cfg.cycle_preset(delta);
                            (idx, st.cfg.preset_count, name, st.cfg.clone())
                        };
                        worker::request_release_all();
                        save_config(g, &cfg_copy);
                        let msg = format!("DualSense Edge: Preset {}/{} - {}", idx + 1, count, name);
                        viper::log!("dualsense-edge-mapper: {msg}");
                        let _ = g.notify(&msg);
                    }
                    PendingHomeAction::ToggleXInputBridge => {
                        let (label, cfg_copy) = {
                            let mut st = st_tick.borrow_mut();
                            let next = match st.cfg.xinput_bridge_mode {
                                xinput_bridge::XInputBridgeMode::Off => st.last_xinput_active_mode,
                                active => {
                                    st.last_xinput_active_mode = active;
                                    xinput_bridge::XInputBridgeMode::Off
                                }
                            };
                            st.cfg.xinput_bridge_mode = next;
                            (next.label(), st.cfg.clone())
                        };
                        save_config(g, &cfg_copy);
                        let msg = format!("Virtual Xbox Bridge: {label}");
                        viper::log!("dualsense-edge-mapper: {msg}");
                        let _ = g.notify(&msg);
                    }
                    other => dispatch::run_home_bus_action(g, &other, now),
                }
            }

            // Periodically snapshot live running VIper bus menus & exports into `store.txt`
            // so the Launcher HTML UI can offer a complete dropdown of all installed mod actions.
            if last_bus_scan_ms == 0 || now.saturating_sub(last_bus_scan_ms) >= BUS_SCAN_MS {
                last_bus_scan_ms = now;
                xinput_bridge::install_or_rescan();
                let acts = dispatch::list_all_bus_actions(now);
                let encoded = encode_bus_actions(&acts);
                if encoded != last_bus_encoded {
                    last_bus_encoded = encoded.clone();
                    let store = g.store();
                    let _ = store.set("dsedge.discovered_bus", &encoded);
                    let _ = store.save();
                }
            }

            #[cfg(feature = "test-hook")]
            test_hook::log_summary(now);

            Ok(Flow::Continue)
        });
        Ok(())
    });

    m.on_unload(move |_g| {
        viper::log!("dualsense-edge-mapper: unloading — restoring hooks, releasing held keys, closing HID");
        suppress::set_game_ready(false);
        suppress::uninstall_frame_hook();
        xinput_bridge::uninstall();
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
        raw[1] = 128;
        raw[2] = 128;
        raw[3] = 128;
        raw[4] = 128;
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
        let cfg_copy = {
            let mut st = state.borrow_mut();
            st.cfg.enabled = true;
            st.cfg.fn_layer_mode = FnLayerMode::FnLeft;
            st.cfg.base_binds[InputId::PaddleLeft as usize] = ActionBind::parse("PageDown"); // VK 0x22
            st.cfg.base_binds[InputId::SwipeUp as usize] = ActionBind::parse("F9");         // VK 0x78
            st.cfg.base_binds[InputId::TpClickTR as usize] = ActionBind::parse("Home");     // VK 0x24
            st.cfg.fn_binds[InputId::PaddleRight as usize] = ActionBind::parse("F10");      // VK 0x79
            st.cfg.save_active_to_preset();
            st.cfg.clone()
        };
        worker::set_config(&cfg_copy);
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
        let snap = if dt < 2000 {
            make_usb_snap(0, None, None, 1)
        } else if dt < 3500 {
            make_usb_snap(BTN2_EDGE_PADDLE_L, None, None, 2)
        } else if dt < 4500 {
            make_usb_snap(0, None, None, 3)
        } else if dt < 6000 {
            make_usb_snap(BTN2_TOUCHPAD, Some((1500, 200)), None, 4)
        } else if dt < 7000 {
            make_usb_snap(0, None, None, 5)
        } else if dt < 8500 {
            make_usb_snap(BTN2_EDGE_FN_LEFT | BTN2_EDGE_PADDLE_R, None, None, 6)
        } else {
            make_usb_snap(0, None, None, 7)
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
            "dualsense-edge-mapper: test diag polls={} dispatched={} frame_hooks={} suppress_mask=0x{:x} suppress_calls={} bus_taps(PgDn={},F9={},Home={},F10={})",
            worker::poll_count(),
            dispatch::dispatch_count(),
            suppress::frame_hook_calls(),
            suppress::active_mask(),
            suppress::suppress_call_count(),
            taps[0x22],
            taps[0x78],
            taps[0x24],
            taps[0x79],
        );
    }
}
