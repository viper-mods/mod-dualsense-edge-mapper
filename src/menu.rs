//! Interactive in-game VIper Menu (`m.mod_menu`) for DualSense Edge & Touchpad Mapper.
//!
//! All page titles and row labels are concise and ASCII-safe for GTA VI's Scaleform menu.

use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::RefCell;

use viper::menu::{Event, Menu, MenuHandler, Page, Row};
use viper::{Game, Result};

use crate::config::{ActionBind, Config, QUICK_BINDS};
use crate::dispatch;
use crate::dualsense_hid::{self, ControllerSnapshot};
use crate::gesture::{InputId, Quadrant};
use crate::{save_config, worker};

const PAGE_MAIN: u32 = 1;
const PAGE_EDGE_BTNS: u32 = 2;
const PAGE_TP_ZONES: u32 = 3;
const PAGE_SWIPES: u32 = 4;
const PAGE_FN_LAYER: u32 = 5;
const PAGE_SETTINGS: u32 = 6;

const EDGE_INPUTS: [InputId; 4] = [
    InputId::FnLeft,
    InputId::FnRight,
    InputId::PaddleLeft,
    InputId::PaddleRight,
];

const TP_ZONE_INPUTS: [InputId; 8] = [
    InputId::TpClickTL,
    InputId::TpClickTR,
    InputId::TpClickBL,
    InputId::TpClickBR,
    InputId::TpTapTL,
    InputId::TpTapTR,
    InputId::TpTapBL,
    InputId::TpTapBR,
];

const SWIPE_INPUTS: [InputId; 8] = [
    InputId::SwipeUp,
    InputId::SwipeDown,
    InputId::SwipeLeft,
    InputId::SwipeRight,
    InputId::Swipe2Up,
    InputId::Swipe2Down,
    InputId::Swipe2Left,
    InputId::Swipe2Right,
];

const FN_LAYER_INPUTS: [InputId; 18] = [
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
];

pub struct MapperState {
    pub cfg: Config,
    pub last_refresh_ms: u64,
}

impl MapperState {
    pub fn new(cfg: Config) -> Self {
        Self { cfg, last_refresh_ms: 0 }
    }
}

pub struct EdgeMenu {
    state: Rc<RefCell<MapperState>>,
}

impl EdgeMenu {
    pub fn new(state: Rc<RefCell<MapperState>>) -> Self {
        Self { state }
    }

    fn live_readout(snap: &ControllerSnapshot) -> String {
        if !snap.connected {
            return String::from("Waiting for controller...");
        }
        let p = &snap.parsed;
        let tp = if p.fingers[0].active && p.fingers[1].active {
            format!("2F {},{}", p.fingers[0].x, p.fingers[0].y)
        } else if p.fingers[0].active {
            let q = Quadrant::from_xy(p.fingers[0].x, p.fingers[0].y).short();
            format!("TP {},{} ({q})", p.fingers[0].x, p.fingers[0].y)
        } else if p.fingers[1].active {
            let q = Quadrant::from_xy(p.fingers[1].x, p.fingers[1].y).short();
            format!("TP {},{} ({q})", p.fingers[1].x, p.fingers[1].y)
        } else {
            String::from("TP idle")
        };
        let mut btns: Vec<&str> = Vec::new();
        if p.fn_left {
            btns.push("FnL");
        }
        if p.fn_right {
            btns.push("FnR");
        }
        if p.paddle_left {
            btns.push("L4");
        }
        if p.paddle_right {
            btns.push("R4");
        }
        if p.touchpad_click {
            btns.push("Clk");
        }
        if btns.is_empty() {
            tp
        } else {
            format!("{tp} | {}", btns.join("+"))
        }
    }

    fn main_rows(st: &MapperState, snap: &ControllerSnapshot) -> Vec<Row> {
        let (base_n, fn_n) = st.cfg.bound_count();
        vec![
            Row::toggle("Mapper Enabled", st.cfg.enabled).description(
                "Shared read-only DualSense Edge/Touchpad mapper (100% native haptics & triggers untouched)",
            ),
            Row::action("Controller")
                .detail(snap.status_label())
                .description(format!(
                    "Reports: {} | Bound: {base_n} base, {fn_n} Fn | Dispatched: {} | Enter: rescan",
                    snap.reports,
                    dispatch::dispatch_count()
                )),
            Row::action("Live Inputs")
                .detail(Self::live_readout(snap))
                .description(format!(
                    "Raw buttons2=0x{:02X} | Touchpad 1920x1080 | Use Launcher UI for full combo capture",
                    snap.parsed.buttons2
                )),
            Row::submenu("Edge Buttons & Paddles")
                .description("Bind Fn Left, Fn Right, Left Back Paddle (L4) and Right Back Paddle (R4)"),
            Row::submenu("Touchpad Clicks & Taps")
                .description("Bind 4-quadrant Touchpad Clicks (TL/TR/BL/BR) and 4-quadrant Taps"),
            Row::submenu("Touchpad Swipes")
                .description("Bind 4-way 1-Finger Swipes and 4-way 2-Finger Swipes"),
            Row::submenu("Fn Shift Layer")
                .detail(st.cfg.fn_layer_mode.label())
                .description("Hold Fn Left/Right to access a second bank of 18 extra bindings"),
            Row::submenu("Settings & Diagnostics")
                .description("Swipe distance, tap timing, pulse length, menu pause & raw HID report logger"),
        ]
    }

    fn bind_rows(cfg: &Config, inputs: &[InputId], fn_layer: bool) -> Vec<Row> {
        let mut rows = Vec::with_capacity(inputs.len() + 1);
        for &id in inputs {
            let b = cfg.binding(id, fn_layer);
            rows.push(
                Row::action(id.label())
                    .detail(b.display_label())
                    .description("Enter: cycle key/mod menu binding (use Launcher UI for custom Ctrl/Shift/Alt combos)"),
            );
        }
        rows.push(
            Row::action("Clear Section Bindings")
                .description("Reset every binding on this page back to None"),
        );
        rows
    }

    fn fn_layer_rows(cfg: &Config) -> Vec<Row> {
        let mut rows = vec![Row::action("Fn Shift Modifier")
            .detail(cfg.fn_layer_mode.label())
            .description("Enter: cycle Off / Hold Fn Left / Hold Fn Right / Hold Either Fn")];
        for &id in &FN_LAYER_INPUTS {
            let b = cfg.binding(id, true);
            rows.push(
                Row::action(format!("Fn + {}", id.label()))
                    .detail(b.display_label())
                    .description("Enter: cycle Fn-layer binding for this input"),
            );
        }
        rows.push(Row::action("Clear Fn Layer Bindings").description("Reset all Fn-layer bindings to None"));
        rows
    }

    fn settings_rows(cfg: &Config) -> Vec<Row> {
        vec![
            Row::action("Swipe Threshold")
                .detail(format!("{} px", cfg.swipe_threshold_px))
                .description("Minimum finger travel (on 1920x1080) to trigger a 1F or 2F swipe (default 260 px)"),
            Row::action("Tap Trigger Mode")
                .detail(cfg.tap_mode.label())
                .description("Tap on Release prevents swipes/clicks from firing taps; Touch on Enter is instant"),
            Row::action("Tap Max Duration")
                .detail(format!("{} ms", cfg.tap_max_ms))
                .description("Maximum touch duration to count as a Tap on Release (default 320 ms)"),
            Row::action("Tap/Swipe Pulse")
                .detail(format!("{} ms", cfg.pulse_ms))
                .description("Key press pulse length for discrete taps and swipes (default 65 ms)"),
            Row::toggle("Pause Keys In Menus", cfg.pause_in_menus)
                .description("Pause mapped keyboard keys while any VIper menu is open (direct Bus Menu binds still work)"),
            Row::action("Log Raw HID Report Snapshot")
                .description("Write controller VID/PID, transport, 44-byte raw HID hex & buttons2 bits to log"),
        ]
    }

    fn cycle_binding(cur: &ActionBind, now_ms: u64) -> ActionBind {
        let mut choices: Vec<ActionBind> = QUICK_BINDS.iter().map(|s| ActionBind::parse(s)).collect();
        for (module, action, _) in dispatch::list_bus_menus(now_ms) {
            choices.push(ActionBind::BusMenu { module, action });
        }
        let next_idx = choices
            .iter()
            .position(|c| c == cur)
            .map(|i| (i + 1) % choices.len())
            .unwrap_or(1.min(choices.len().saturating_sub(1)));
        choices[next_idx].clone()
    }

    fn refresh_page(&self, menu: &mut Menu) {
        let snap = worker::latest_snapshot();
        let st = self.state.borrow();
        let Some(page) = menu.page_mut() else { return };
        match page.id {
            PAGE_MAIN => page.set_rows(Self::main_rows(&st, &snap)),
            PAGE_EDGE_BTNS => page.set_rows(Self::bind_rows(&st.cfg, &EDGE_INPUTS, false)),
            PAGE_TP_ZONES => page.set_rows(Self::bind_rows(&st.cfg, &TP_ZONE_INPUTS, false)),
            PAGE_SWIPES => page.set_rows(Self::bind_rows(&st.cfg, &SWIPE_INPUTS, false)),
            PAGE_FN_LAYER => page.set_rows(Self::fn_layer_rows(&st.cfg)),
            PAGE_SETTINGS => page.set_rows(Self::settings_rows(&st.cfg)),
            _ => {}
        }
    }
}

impl MenuHandler for EdgeMenu {
    fn open(&mut self, _g: &Game<'_>) -> Result<Page> {
        worker::ensure_started();
        let snap = worker::latest_snapshot();
        let st = self.state.borrow();
        Ok(Page::new(PAGE_MAIN, "DualSense Edge", Self::main_rows(&st, &snap)))
    }

    fn tick(&mut self, g: &Game<'_>, menu: &mut Menu) {
        let now = g.now_ms();
        let refresh = {
            let mut st = self.state.borrow_mut();
            if now.saturating_sub(st.last_refresh_ms) >= 120 {
                st.last_refresh_ms = now;
                true
            } else {
                false
            }
        };
        if refresh && menu.page().map(|p| p.id) == Some(PAGE_MAIN) {
            self.refresh_page(menu);
        }
    }

    fn event(&mut self, g: &Game<'_>, menu: &mut Menu, event: Event) -> Result<()> {
        let now = g.now_ms();
        match event {
            Event::Selected { page, row } => match (page, row) {
                (PAGE_MAIN, 1) => {
                    worker::request_rescan();
                    let _ = g.notify("Rescanning DualSense / DualSense Edge USB & Bluetooth HID...");
                    self.refresh_page(menu);
                }
                (PAGE_MAIN, 3) => {
                    let st = self.state.borrow();
                    menu.push(Page::new(
                        PAGE_EDGE_BTNS,
                        "Edge Buttons",
                        Self::bind_rows(&st.cfg, &EDGE_INPUTS, false),
                    ));
                }
                (PAGE_MAIN, 4) => {
                    let st = self.state.borrow();
                    menu.push(Page::new(
                        PAGE_TP_ZONES,
                        "Touchpad Zones",
                        Self::bind_rows(&st.cfg, &TP_ZONE_INPUTS, false),
                    ));
                }
                (PAGE_MAIN, 5) => {
                    let st = self.state.borrow();
                    menu.push(Page::new(
                        PAGE_SWIPES,
                        "Touchpad Swipes",
                        Self::bind_rows(&st.cfg, &SWIPE_INPUTS, false),
                    ));
                }
                (PAGE_MAIN, 6) => {
                    let st = self.state.borrow();
                    menu.push(Page::new(PAGE_FN_LAYER, "Fn Shift Layer", Self::fn_layer_rows(&st.cfg)));
                }
                (PAGE_MAIN, 7) => {
                    let st = self.state.borrow();
                    menu.push(Page::new(PAGE_SETTINGS, "Edge Settings", Self::settings_rows(&st.cfg)));
                }
                (PAGE_EDGE_BTNS, r) => {
                    let cfg = {
                        let mut st = self.state.borrow_mut();
                        if let Some(&id) = EDGE_INPUTS.get(r) {
                            let next = Self::cycle_binding(st.cfg.binding(id, false), now);
                            *st.cfg.binding_mut(id, false) = next;
                        } else {
                            for &id in &EDGE_INPUTS {
                                *st.cfg.binding_mut(id, false) = ActionBind::None;
                            }
                        }
                        st.cfg.clone()
                    };
                    save_config(g, &cfg);
                    self.refresh_page(menu);
                }
                (PAGE_TP_ZONES, r) => {
                    let cfg = {
                        let mut st = self.state.borrow_mut();
                        if let Some(&id) = TP_ZONE_INPUTS.get(r) {
                            let next = Self::cycle_binding(st.cfg.binding(id, false), now);
                            *st.cfg.binding_mut(id, false) = next;
                        } else {
                            for &id in &TP_ZONE_INPUTS {
                                *st.cfg.binding_mut(id, false) = ActionBind::None;
                            }
                        }
                        st.cfg.clone()
                    };
                    save_config(g, &cfg);
                    self.refresh_page(menu);
                }
                (PAGE_SWIPES, r) => {
                    let cfg = {
                        let mut st = self.state.borrow_mut();
                        if let Some(&id) = SWIPE_INPUTS.get(r) {
                            let next = Self::cycle_binding(st.cfg.binding(id, false), now);
                            *st.cfg.binding_mut(id, false) = next;
                        } else {
                            for &id in &SWIPE_INPUTS {
                                *st.cfg.binding_mut(id, false) = ActionBind::None;
                            }
                        }
                        st.cfg.clone()
                    };
                    save_config(g, &cfg);
                    self.refresh_page(menu);
                }
                (PAGE_FN_LAYER, r) => {
                    let cfg = {
                        let mut st = self.state.borrow_mut();
                        if r == 0 {
                            st.cfg.fn_layer_mode = st.cfg.fn_layer_mode.next();
                        } else if let Some(&id) = FN_LAYER_INPUTS.get(r - 1) {
                            let next = Self::cycle_binding(st.cfg.binding(id, true), now);
                            *st.cfg.binding_mut(id, true) = next;
                        } else {
                            for &id in &FN_LAYER_INPUTS {
                                *st.cfg.binding_mut(id, true) = ActionBind::None;
                            }
                        }
                        st.cfg.clone()
                    };
                    save_config(g, &cfg);
                    self.refresh_page(menu);
                }
                (PAGE_SETTINGS, r) => match r {
                    0 => {
                        let cfg = {
                            let mut st = self.state.borrow_mut();
                            st.cfg.swipe_threshold_px = if st.cfg.swipe_threshold_px >= 600 {
                                140
                            } else {
                                (st.cfg.swipe_threshold_px + 40).min(600)
                            };
                            st.cfg.clone()
                        };
                        save_config(g, &cfg);
                        self.refresh_page(menu);
                    }
                    1 => {
                        let cfg = {
                            let mut st = self.state.borrow_mut();
                            st.cfg.tap_mode = st.cfg.tap_mode.toggle();
                            st.cfg.clone()
                        };
                        save_config(g, &cfg);
                        self.refresh_page(menu);
                    }
                    2 => {
                        let cfg = {
                            let mut st = self.state.borrow_mut();
                            st.cfg.tap_max_ms = if st.cfg.tap_max_ms >= 550 {
                                150
                            } else {
                                (st.cfg.tap_max_ms + 50).min(550)
                            };
                            st.cfg.clone()
                        };
                        save_config(g, &cfg);
                        self.refresh_page(menu);
                    }
                    3 => {
                        let cfg = {
                            let mut st = self.state.borrow_mut();
                            st.cfg.pulse_ms = if st.cfg.pulse_ms >= 200 {
                                40
                            } else {
                                (st.cfg.pulse_ms + 25).min(200)
                            };
                            st.cfg.clone()
                        };
                        save_config(g, &cfg);
                        self.refresh_page(menu);
                    }
                    5 => {
                        let snap = worker::latest_snapshot();
                        let st = self.state.borrow();
                        let p = &snap.parsed;
                        viper::log!("=== DualSense Edge Raw HID Snapshot ===");
                        viper::log!(
                            "  controller: connected={} vid={:04x} pid={:04x} name='{}' transport={} reports={} note={}",
                            snap.connected,
                            snap.vid,
                            snap.pid,
                            snap.name,
                            snap.transport.label(),
                            snap.reports,
                            snap.note
                        );
                        viper::log!(
                            "  parsed: rid=0x{:02x} len={} b0=0x{:02x} b1=0x{:02x} b2=0x{:02x} (bin={:08b}) fnL={} fnR={} L4={} R4={} tpClick={} mute={}",
                            p.report_id,
                            p.report_len,
                            p.buttons0,
                            p.buttons1,
                            p.buttons2,
                            p.buttons2,
                            p.fn_left,
                            p.fn_right,
                            p.paddle_left,
                            p.paddle_right,
                            p.touchpad_click,
                            p.mic_mute
                        );
                        viper::log!(
                            "  touch: has_tp={} f0(act={} id={} {},{}) f1(act={} id={} {},{})",
                            p.has_touchpad,
                            p.fingers[0].active,
                            p.fingers[0].id,
                            p.fingers[0].x,
                            p.fingers[0].y,
                            p.fingers[1].active,
                            p.fingers[1].id,
                            p.fingers[1].x,
                            p.fingers[1].y
                        );
                        viper::log!("  raw[0..{}]: [{}]", snap.raw_head.len(), dualsense_hid::hex_bytes(&snap.raw_head));
                        for id in InputId::ALL {
                            let b = st.cfg.binding(id, false);
                            if !b.is_none() {
                                viper::log!("  bind base {:12}: {}", id.key(), b.encode());
                            }
                            let fb = st.cfg.binding(id, true);
                            if !fb.is_none() {
                                viper::log!("  bind fn   {:12}: {}", id.key(), fb.encode());
                            }
                        }
                        let _ = g.notify("Logged DualSense Edge HID snapshot to viper-dualsense-edge-mapper.log");
                    }
                    _ => {}
                },
                _ => {}
            },
            Event::Toggled { page, row, on } => {
                let cfg = {
                    let mut st = self.state.borrow_mut();
                    match (page, row) {
                        (PAGE_MAIN, 0) => st.cfg.enabled = on,
                        (PAGE_SETTINGS, 4) => st.cfg.pause_in_menus = on,
                        _ => {}
                    }
                    st.cfg.clone()
                };
                save_config(g, &cfg);
                self.refresh_page(menu);
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_titles_and_rows_are_ascii_and_fit_scaleform() {
        let titles = ["DualSense Edge", "Edge Buttons", "Touchpad Zones", "Touchpad Swipes", "Fn Shift Layer", "Edge Settings"];
        for t in titles {
            assert!(t.is_ascii());
            assert!(t.len() <= 24);
        }
        let st = MapperState::new(Config::default());
        let snap = ControllerSnapshot::default();
        for rows in [
            EdgeMenu::main_rows(&st, &snap),
            EdgeMenu::bind_rows(&st.cfg, &EDGE_INPUTS, false),
            EdgeMenu::bind_rows(&st.cfg, &TP_ZONE_INPUTS, false),
            EdgeMenu::bind_rows(&st.cfg, &SWIPE_INPUTS, false),
            EdgeMenu::fn_layer_rows(&st.cfg),
            EdgeMenu::settings_rows(&st.cfg),
        ] {
            assert!(!rows.is_empty());
            for row in rows {
                assert!(row.label.is_ascii(), "non-ASCII label: {}", row.label);
                assert!(row.label.len() <= 34, "label too long: {}", row.label);
            }
        }
    }
}
