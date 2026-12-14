//! Shared-read native Sony DualSense (`054C:0CE6`) and DualSense Edge (`054C:0DF2`) HID reader.
//!
//! Opens the controller strictly **read-only (`GENERIC_READ`)** with
//! **`FILE_SHARE_READ | FILE_SHARE_WRITE`** and overlapped I/O (`FILE_FLAG_OVERLAPPED`) using
//! dynamic PEB resolution of `hid.dll`, `setupapi.dll`, and `kernel32.dll` (zero static Windows
//! imports). Never takes exclusive access and **NEVER writes HID output/feature reports or
//! touches DualSense Edge onboard firmware / NVRAM hardware profiles** — preserving 100% native
//! DualSense haptics, adaptive triggers, speaker audio, hardware presets, and DualSense Options
//! compatibility.
//!
//! Supports both:
//! - **USB** input reports (`report[0] == 0x01`, 64 bytes, payload at offset 1)
//! - **Bluetooth Full** input reports (`report[0] == 0x31`, 78 bytes, payload at offset 2)

#![cfg_attr(not(all(target_os = "windows", target_arch = "x86_64")), allow(dead_code))]

use alloc::format;
use alloc::string::String;
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
use alloc::vec;
use alloc::vec::Vec;

pub const SONY_VID: u16 = 0x054C;
pub const PID_DUALSENSE: u16 = 0x0CE6;
pub const PID_DUALSENSE_EDGE: u16 = 0x0DF2;

pub const TOUCHPAD_WIDTH: u16 = 1920;
pub const TOUCHPAD_HEIGHT: u16 = 1080;

// `struct dualsense_input_report` `buttons[0..2]` (USB bytes 8..10 / BT Full bytes 9..11)
// verified against Linux kernel `drivers/hid/hid-playstation.c`.
pub const BTN0_DPAD_MASK: u8 = 0x0F;      // Hat: 0=N,1=NE,2=E,3=SE,4=S,5=SW,6=W,7=NW,8=None
pub const BTN0_SQUARE: u8 = 1 << 4;       // 0x10
pub const BTN0_CROSS: u8 = 1 << 5;        // 0x20
pub const BTN0_CIRCLE: u8 = 1 << 6;       // 0x40
pub const BTN0_TRIANGLE: u8 = 1 << 7;     // 0x80

pub const BTN1_L1: u8 = 1 << 0;           // 0x01
pub const BTN1_R1: u8 = 1 << 1;           // 0x02
pub const BTN1_L2: u8 = 1 << 2;           // 0x04 (digital L2)
pub const BTN1_R2: u8 = 1 << 3;           // 0x08 (digital R2)
pub const BTN1_CREATE: u8 = 1 << 4;       // 0x10 (Create / Share)
pub const BTN1_OPTIONS: u8 = 1 << 5;      // 0x20 (Options)
pub const BTN1_L3: u8 = 1 << 6;           // 0x40 (Left Stick Click)
pub const BTN1_R3: u8 = 1 << 7;           // 0x80 (Right Stick Click)

pub const BTN2_PS_HOME: u8 = 1 << 0;      // 0x01
pub const BTN2_TOUCHPAD: u8 = 1 << 1;     // 0x02 (physical touchpad click)
pub const BTN2_MIC_MUTE: u8 = 1 << 2;     // 0x04
pub const BTN2_EDGE_FN_LEFT: u8 = 1 << 4; // 0x10 (DS_EDGE_BUTTONS_FN1)
pub const BTN2_EDGE_FN_RIGHT: u8 = 1 << 5;// 0x20 (DS_EDGE_BUTTONS_FN2)
pub const BTN2_EDGE_PADDLE_L: u8 = 1 << 6;// 0x40 (DS_EDGE_BUTTONS_LEFT_PADDLE / L4)
pub const BTN2_EDGE_PADDLE_R: u8 = 1 << 7;// 0x80 (DS_EDGE_BUTTONS_RIGHT_PADDLE / R4)

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Transport {
    #[default]
    Unknown,
    Usb,
    Bluetooth,
}

impl Transport {
    pub fn label(self) -> &'static str {
        match self {
            Transport::Unknown => "?",
            Transport::Usb => "USB",
            Transport::Bluetooth => "BT",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TouchFinger {
    pub active: bool,
    pub id: u8,
    /// `0..=1919` (left to right).
    pub x: u16,
    /// `0..=1079` (top to bottom).
    pub y: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParsedReport {
    pub transport: Transport,
    pub is_edge: bool,
    pub report_id: u8,
    pub report_len: u16,
    /// Left Stick X (`0..=255`, center `128`).
    pub lx: u8,
    /// Left Stick Y (`0..=255`, center `128`, `0` = Up, `255` = Down).
    pub ly: u8,
    /// Right Stick X (`0..=255`, center `128`).
    pub rx: u8,
    /// Right Stick Y (`0..=255`, center `128`, `0` = Up, `255` = Down).
    pub ry: u8,
    /// Analog Left Trigger L2 (`0..=255`).
    pub l2_analog: u8,
    /// Analog Right Trigger R2 (`0..=255`).
    pub r2_analog: u8,
    pub buttons0: u8,
    pub buttons1: u8,
    pub buttons2: u8,
    // Regular DualSense buttons (buttons[0..2])
    pub dpad_up: bool,
    pub dpad_down: bool,
    pub dpad_left: bool,
    pub dpad_right: bool,
    pub square: bool,
    pub cross: bool,
    pub circle: bool,
    pub triangle: bool,
    pub l1: bool,
    pub r1: bool,
    pub l2: bool,
    pub r2: bool,
    pub create: bool,
    pub options: bool,
    pub l3: bool,
    pub r3: bool,
    pub ps_home: bool,
    pub touchpad_click: bool,
    pub mic_mute: bool,
    // DualSense Edge extra hardware buttons (buttons[2] bits 4..7)
    pub fn_left: bool,
    pub fn_right: bool,
    pub paddle_left: bool,
    pub paddle_right: bool,
    pub fingers: [TouchFinger; 2],
    pub has_touchpad: bool,
}

impl ParsedReport {
    pub const NEUTRAL: Self = Self {
        transport: Transport::Unknown,
        is_edge: false,
        report_id: 0,
        report_len: 0,
        lx: 128,
        ly: 128,
        rx: 128,
        ry: 128,
        l2_analog: 0,
        r2_analog: 0,
        buttons0: 0,
        buttons1: 0,
        buttons2: 0,
        dpad_up: false,
        dpad_down: false,
        dpad_left: false,
        dpad_right: false,
        square: false,
        cross: false,
        circle: false,
        triangle: false,
        l1: false,
        r1: false,
        l2: false,
        r2: false,
        create: false,
        options: false,
        l3: false,
        r3: false,
        ps_home: false,
        touchpad_click: false,
        mic_mute: false,
        fn_left: false,
        fn_right: false,
        paddle_left: false,
        paddle_right: false,
        fingers: [TouchFinger { active: false, id: 0, x: 0, y: 0 }; 2],
        has_touchpad: false,
    };
}

impl Default for ParsedReport {
    fn default() -> Self {
        Self::NEUTRAL
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ControllerSnapshot {
    pub connected: bool,
    pub vid: u16,
    pub pid: u16,
    pub name: String,
    pub transport: Transport,
    pub reports: u32,
    pub parsed: ParsedReport,
    pub raw_head: Vec<u8>,
    pub note: String,
}

impl ControllerSnapshot {
    pub fn is_edge(&self) -> bool {
        self.pid == PID_DUALSENSE_EDGE || self.parsed.is_edge
    }

    pub fn status_label(&self) -> String {
        if !self.connected {
            return String::from("Not Detected");
        }
        let kind = if self.is_edge() { "DualSense Edge" } else { "DualSense" };
        format!("{kind} ({})", self.transport.label())
    }
}

/// Decodes one 4-byte `struct dualsense_touch_point`:
/// `[contact, x_lo, (y_lo << 4) | x_hi, y_hi]`.
pub fn parse_touch_point(bytes: &[u8]) -> TouchFinger {
    if bytes.len() < 4 {
        return TouchFinger::default();
    }
    let contact = bytes[0];
    let active = (contact & 0x80) == 0;
    let id = contact & 0x7F;
    let x = (bytes[1] as u16) | (((bytes[2] & 0x0F) as u16) << 8);
    let y = (((bytes[2] & 0xF0) >> 4) as u16) | ((bytes[3] as u16) << 4);
    TouchFinger {
        active,
        id,
        x: x.min(TOUCHPAD_WIDTH - 1),
        y: y.min(TOUCHPAD_HEIGHT - 1),
    }
}

/// Parses a raw Sony DualSense / DualSense Edge HID input report (USB `0x01` or Bluetooth `0x31`).
///
/// Layout of `struct dualsense_input_report` starting at `base`:
/// - USB (`report[0] == 0x01`, `len >= 42`): `base = 1` (`buttons[2]` = byte 10, `points` = bytes 33..41)
/// - Bluetooth Full (`report[0] == 0x31`, `len >= 43`): `base = 2` (`buttons[2]` = byte 11, `points` = bytes 34..42)
/// - Bluetooth Simple (`report[0] == 0x01`, `10 <= len < 42`): buttons only, no touchpad data.
pub fn parse_report(report: &[u8], is_edge: bool) -> Option<ParsedReport> {
    let &rid = report.first()?;
    let (transport, base, has_touchpad) = match rid {
        0x31 if report.len() >= 42 => (Transport::Bluetooth, 2usize, true),
        0x01 if report.len() >= 41 => (Transport::Usb, 1usize, true),
        0x01 if report.len() >= 10 => (Transport::Bluetooth, 1usize, false),
        _ => return None,
    };

    let (lx, ly, rx, ry, l2_analog, r2_analog, buttons0, buttons1, buttons2) = if has_touchpad {
        if report.len() <= base + 9 {
            return None;
        }
        (
            report[base],
            report[base + 1],
            report[base + 2],
            report[base + 3],
            report[base + 4],
            report[base + 5],
            report[base + 7],
            report[base + 8],
            report[base + 9],
        )
    } else {
        // Bluetooth Simple report (0x01, 10 bytes): sticks at 1..5, buttons at 5, 6, 7, triggers at 8, 9.
        if report.len() <= 7 {
            return None;
        }
        let l2a = if report.len() > 8 { report[8] } else { 0 };
        let r2a = if report.len() > 9 { report[9] } else { 0 };
        (report[1], report[2], report[3], report[4], l2a, r2a, report[5], report[6], report[7])
    };

    let dpad_hat = buttons0 & BTN0_DPAD_MASK;
    let dpad_up = matches!(dpad_hat, 0 | 1 | 7);
    let dpad_right = matches!(dpad_hat, 1 | 2 | 3);
    let dpad_down = matches!(dpad_hat, 3 | 4 | 5);
    let dpad_left = matches!(dpad_hat, 5 | 6 | 7);

    let fingers = if has_touchpad && report.len() >= base + 40 {
        [
            parse_touch_point(&report[base + 32..base + 36]),
            parse_touch_point(&report[base + 36..base + 40]),
        ]
    } else {
        [TouchFinger::default(); 2]
    };

    Some(ParsedReport {
        transport,
        is_edge,
        report_id: rid,
        report_len: report.len().min(u16::MAX as usize) as u16,
        lx,
        ly,
        rx,
        ry,
        l2_analog,
        r2_analog,
        buttons0,
        buttons1,
        buttons2,
        dpad_up,
        dpad_down,
        dpad_left,
        dpad_right,
        square: (buttons0 & BTN0_SQUARE) != 0,
        cross: (buttons0 & BTN0_CROSS) != 0,
        circle: (buttons0 & BTN0_CIRCLE) != 0,
        triangle: (buttons0 & BTN0_TRIANGLE) != 0,
        l1: (buttons1 & BTN1_L1) != 0,
        r1: (buttons1 & BTN1_R1) != 0,
        l2: (buttons1 & BTN1_L2) != 0,
        r2: (buttons1 & BTN1_R2) != 0,
        create: (buttons1 & BTN1_CREATE) != 0,
        options: (buttons1 & BTN1_OPTIONS) != 0,
        l3: (buttons1 & BTN1_L3) != 0,
        r3: (buttons1 & BTN1_R3) != 0,
        ps_home: (buttons2 & BTN2_PS_HOME) != 0,
        touchpad_click: (buttons2 & BTN2_TOUCHPAD) != 0,
        mic_mute: (buttons2 & BTN2_MIC_MUTE) != 0,
        fn_left: is_edge && (buttons2 & BTN2_EDGE_FN_LEFT) != 0,
        fn_right: is_edge && (buttons2 & BTN2_EDGE_FN_RIGHT) != 0,
        paddle_left: is_edge && (buttons2 & BTN2_EDGE_PADDLE_L) != 0,
        paddle_right: is_edge && (buttons2 & BTN2_EDGE_PADDLE_R) != 0,
        fingers,
        has_touchpad,
    })
}

pub fn hex_bytes(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" ")
}

pub fn is_supported_sony_pid(vid: u16, pid: u16) -> bool {
    vid == SONY_VID && matches!(pid, PID_DUALSENSE_EDGE | PID_DUALSENSE)
}

pub fn vid_pid_from_path(path: &str) -> (u16, u16) {
    let low = path.to_ascii_lowercase();
    let hex4 = |key: &str| {
        low.find(key)
            .and_then(|i| low.get(i + key.len()..i + key.len() + 4))
            .and_then(|h| u16::from_str_radix(h, 16).ok())
            .unwrap_or(0)
    };
    (hex4("vid_"), hex4("pid_"))
}

// --- Windows x86_64 shared-read HID reader -------------------------------------------------------

#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
mod imp {
    use super::*;
    use alloc::boxed::Box;
    use core::cell::UnsafeCell;
    use core::ffi::c_void;
    use core::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
    use viper::host::{find_export, find_module, resolve_proc};

    type Handle = *mut c_void;
    const INVALID: Handle = usize::MAX as Handle;

    #[repr(C)]
    struct Overlapped {
        internal: usize,
        internal_high: usize,
        offset: u32,
        offset_high: u32,
        event: Handle,
    }

    #[repr(C)]
    struct DevIfData {
        size: u32,
        class: [u8; 16],
        flags: u32,
        reserved: usize,
    }

    #[repr(C)]
    #[derive(Default)]
    struct Attributes {
        size: u32,
        vid: u16,
        pid: u16,
        version: u16,
    }

    #[repr(C)]
    #[derive(Default)]
    struct RawCaps {
        usage: u16,
        usage_page: u16,
        input_len: u16,
        output_len: u16,
        feature_len: u16,
        reserved: [u16; 17],
        link_nodes: u16,
        rest: [u16; 9],
    }

    const GENERIC_READ: u32 = 0x8000_0000;
    const FILE_SHARE_READ_WRITE: u32 = 0x1 | 0x2;
    const OPEN_EXISTING: u32 = 3;
    const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
    const DIGCF_PRESENT: u32 = 0x2;
    const DIGCF_DEVICEINTERFACE: u32 = 0x10;
    const ERROR_IO_INCOMPLETE: u32 = 996;
    const ERROR_IO_PENDING: u32 = 997;
    const ERROR_NO_MORE_ITEMS: u32 = 259;
    const HIDP_STATUS_SUCCESS: u32 = 0x0011_0000;

    type LoadLibraryW = unsafe extern "system" fn(*const u16) -> *const u8;
    type CreateFileW = unsafe extern "system" fn(*const u16, u32, u32, *mut c_void, u32, u32, Handle) -> Handle;
    type ReadFile = unsafe extern "system" fn(Handle, *mut u8, u32, *mut u32, *mut Overlapped) -> i32;
    type GetOverlappedResult = unsafe extern "system" fn(Handle, *mut Overlapped, *mut u32, i32) -> i32;
    type CancelIoEx = unsafe extern "system" fn(Handle, *mut Overlapped) -> i32;
    type CloseHandle = unsafe extern "system" fn(Handle) -> i32;
    type CreateEventW = unsafe extern "system" fn(*mut c_void, i32, i32, *const u16) -> Handle;
    type GetLastError = unsafe extern "system" fn() -> u32;

    type GetClassDevsW = unsafe extern "system" fn(*const [u8; 16], *const u16, Handle, u32) -> Handle;
    type EnumDeviceInterfaces = unsafe extern "system" fn(Handle, *mut c_void, *const [u8; 16], u32, *mut DevIfData) -> i32;
    type GetDeviceInterfaceDetailW = unsafe extern "system" fn(Handle, *mut DevIfData, *mut u8, u32, *mut u32, *mut c_void) -> i32;
    type DestroyDeviceInfoList = unsafe extern "system" fn(Handle) -> i32;

    type GetHidGuid = unsafe extern "system" fn(*mut [u8; 16]);
    type GetAttributes = unsafe extern "system" fn(Handle, *mut Attributes) -> u8;
    type GetPreparsedData = unsafe extern "system" fn(Handle, *mut *mut c_void) -> u8;
    type FreePreparsedData = unsafe extern "system" fn(*mut c_void) -> u8;
    type GetString = unsafe extern "system" fn(Handle, *mut u16, u32) -> u8;
    type GetFeature = unsafe extern "system" fn(Handle, *mut u8, u32) -> u8;
    type GetCaps = unsafe extern "system" fn(*mut c_void, *mut RawCaps) -> u32;

    struct Api {
        create_file: CreateFileW,
        read_file: ReadFile,
        overlapped_result: GetOverlappedResult,
        cancel_io: CancelIoEx,
        close: CloseHandle,
        create_event: CreateEventW,
        last_error: GetLastError,
        class_devs: GetClassDevsW,
        enum_ifaces: EnumDeviceInterfaces,
        iface_detail: GetDeviceInterfaceDetailW,
        destroy_list: DestroyDeviceInfoList,
        hid_guid: GetHidGuid,
        attributes: GetAttributes,
        preparsed: GetPreparsedData,
        free_preparsed: FreePreparsedData,
        product: GetString,
        get_feature: Option<GetFeature>,
        caps: GetCaps,
    }

    static API_STATE: AtomicU8 = AtomicU8::new(0);
    static API: AtomicUsize = AtomicUsize::new(0);

    unsafe fn kernel(name: &str) -> Option<*const c_void> {
        resolve_proc("kernelbase.dll", name).or_else(|| resolve_proc("kernel32.dll", name))
    }

    unsafe fn module(name: &str) -> Option<*const u8> {
        if let Some(b) = find_module(name) {
            return Some(b);
        }
        let load: LoadLibraryW = core::mem::transmute::<*const c_void, LoadLibraryW>(kernel("LoadLibraryW")?);
        let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        let b = load(wide.as_ptr());
        (!b.is_null()).then_some(b)
    }

    #[allow(clippy::missing_transmute_annotations)]
    unsafe fn load_api() -> Option<Api> {
        let hid = module("hid.dll")?;
        let setup = module("setupapi.dll")?;
        macro_rules! k {
            ($n:literal) => {
                core::mem::transmute::<*const c_void, _>(kernel($n)?)
            };
        }
        macro_rules! h {
            ($n:literal) => {
                core::mem::transmute::<*const c_void, _>(find_export(hid, $n)?)
            };
        }
        macro_rules! s {
            ($n:literal) => {
                core::mem::transmute::<*const c_void, _>(find_export(setup, $n)?)
            };
        }
        let get_feature = find_export(hid, "HidD_GetFeature")
            .map(|p| core::mem::transmute::<*const c_void, GetFeature>(p));
        Some(Api {
            create_file: k!("CreateFileW"),
            read_file: k!("ReadFile"),
            overlapped_result: k!("GetOverlappedResult"),
            cancel_io: k!("CancelIoEx"),
            close: k!("CloseHandle"),
            create_event: k!("CreateEventW"),
            last_error: k!("GetLastError"),
            class_devs: s!("SetupDiGetClassDevsW"),
            enum_ifaces: s!("SetupDiEnumDeviceInterfaces"),
            iface_detail: s!("SetupDiGetDeviceInterfaceDetailW"),
            destroy_list: s!("SetupDiDestroyDeviceInfoList"),
            hid_guid: h!("HidD_GetHidGuid"),
            attributes: h!("HidD_GetAttributes"),
            preparsed: h!("HidD_GetPreparsedData"),
            free_preparsed: h!("HidD_FreePreparsedData"),
            product: h!("HidD_GetProductString"),
            get_feature,
            caps: h!("HidP_GetCaps"),
        })
    }

    fn api() -> Option<&'static Api> {
        if API_STATE.load(Ordering::Acquire) == 0 {
            match unsafe { load_api() } {
                Some(a) => {
                    API.store(Box::into_raw(Box::new(a)) as usize, Ordering::Relaxed);
                    API_STATE.store(1, Ordering::Release);
                }
                None => {
                    viper::log!("dualsense-edge-mapper: HID API (hid.dll/setupapi.dll) unavailable");
                    API_STATE.store(2, Ordering::Release);
                }
            }
        }
        if API_STATE.load(Ordering::Acquire) != 1 {
            return None;
        }
        Some(unsafe { &*(API.load(Ordering::Relaxed) as *const Api) })
    }

    struct Pending {
        ov: Overlapped,
        buf: Vec<u8>,
        in_flight: bool,
    }

    struct OpenPad {
        handle: Handle,
        event: Handle,
        pending: Box<Pending>,
        bt_woke: bool,
        snap: ControllerSnapshot,
    }

    struct SpinCell<T> {
        busy: AtomicBool,
        v: UnsafeCell<T>,
    }
    unsafe impl<T> Sync for SpinCell<T> {}

    static OPEN: SpinCell<Option<OpenPad>> = SpinCell { busy: AtomicBool::new(false), v: UnsafeCell::new(None) };

    fn with_open<R>(f: impl FnOnce(&mut Option<OpenPad>) -> R) -> Option<R> {
        if OPEN.busy.swap(true, Ordering::Acquire) {
            return None;
        }
        let r = f(unsafe { &mut *OPEN.v.get() });
        OPEN.busy.store(false, Ordering::Release);
        Some(r)
    }

    fn wide(w: &[u16]) -> String {
        let end = w.iter().position(|&c| c == 0).unwrap_or(w.len());
        String::from_utf16_lossy(&w[..end])
    }

    unsafe fn enum_paths(a: &Api) -> Vec<Vec<u16>> {
        let mut guid = [0u8; 16];
        (a.hid_guid)(&mut guid);
        let set = (a.class_devs)(&guid, core::ptr::null(), core::ptr::null_mut(), DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
        if set == INVALID || set.is_null() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for i in 0..256u32 {
            let mut ifd = DevIfData {
                size: core::mem::size_of::<DevIfData>() as u32,
                class: [0; 16],
                flags: 0,
                reserved: 0,
            };
            if (a.enum_ifaces)(set, core::ptr::null_mut(), &guid, i, &mut ifd) == 0 {
                if (a.last_error)() != ERROR_NO_MORE_ITEMS {
                    break;
                }
                break;
            }
            let mut need = 0u32;
            (a.iface_detail)(set, &mut ifd, core::ptr::null_mut(), 0, &mut need, core::ptr::null_mut());
            if !(8..=4096).contains(&need) {
                continue;
            }
            let mut buf = vec![0u64; (need as usize).div_ceil(8)];
            let p = buf.as_mut_ptr() as *mut u8;
            *(p as *mut u32) = 8;
            if (a.iface_detail)(set, &mut ifd, p, need, core::ptr::null_mut(), core::ptr::null_mut()) == 0 {
                continue;
            }
            let chars = (need as usize - 4) / 2;
            let s = core::slice::from_raw_parts(p.add(4) as *const u16, chars);
            let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
            let mut path: Vec<u16> = s[..end].to_vec();
            path.push(0);
            out.push(path);
        }
        (a.destroy_list)(set);
        out
    }

    unsafe fn close_pad(a: &Api, pad: &mut OpenPad) {
        if pad.pending.in_flight {
            (a.cancel_io)(pad.handle, &mut pad.pending.ov);
            let mut n = 0u32;
            (a.overlapped_result)(pad.handle, &mut pad.pending.ov, &mut n, 1);
            pad.pending.in_flight = false;
        }
        if !pad.event.is_null() {
            (a.close)(pad.event);
            pad.event = core::ptr::null_mut();
        }
        if pad.handle != INVALID {
            (a.close)(pad.handle);
            pad.handle = INVALID;
        }
    }

    unsafe fn try_open_best(a: &Api) -> Option<OpenPad> {
        let null = core::ptr::null_mut();
        let mut best_regular: Option<OpenPad> = None;

        for path in enum_paths(a) {
            let path_str = wide(&path);
            let (pvid, ppid) = vid_pid_from_path(&path_str);
            // Quick path pre-filter to avoid touching non-Sony devices.
            if pvid != 0 && !is_supported_sony_pid(pvid, ppid) {
                continue;
            }
            let probe = (a.create_file)(path.as_ptr(), 0, FILE_SHARE_READ_WRITE, null, OPEN_EXISTING, 0, null);
            if probe == INVALID {
                continue;
            }
            let mut at = Attributes {
                size: core::mem::size_of::<Attributes>() as u32,
                ..Default::default()
            };
            let ok_at = (a.attributes)(probe, &mut at) != 0;
            let (vid, pid) = if ok_at { (at.vid, at.pid) } else { (pvid, ppid) };
            if !is_supported_sony_pid(vid, pid) {
                (a.close)(probe);
                continue;
            }
            let mut pp: *mut c_void = null;
            if (a.preparsed)(probe, &mut pp) == 0 || pp.is_null() {
                (a.close)(probe);
                continue;
            }
            let mut caps = RawCaps::default();
            let ok_caps = (a.caps)(pp, &mut caps) == HIDP_STATUS_SUCCESS;
            (a.free_preparsed)(pp);
            if !ok_caps || caps.usage_page != 0x01 || caps.usage != 0x05 || caps.input_len < 10 {
                // Only open the main Gamepad (01:05) collection, not audio/vendor sub-collections.
                (a.close)(probe);
                continue;
            }
            let mut name_buf = [0u16; 128];
            if (a.product)(probe, name_buf.as_mut_ptr(), 256) == 0 {
                name_buf[0] = 0;
            }
            (a.close)(probe);

            // Strictly read-only, shared read+write so native haptics/adaptive triggers are untouched!
            let h = (a.create_file)(
                path.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ_WRITE,
                null,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                null,
            );
            if h == INVALID {
                continue;
            }
            let event = (a.create_event)(null, 1, 0, core::ptr::null());
            if event.is_null() {
                (a.close)(h);
                continue;
            }
            let transport = if caps.input_len >= 78 { Transport::Bluetooth } else { Transport::Usb };
            let name_s = wide(&name_buf);
            let label = if name_s.trim().is_empty() {
                String::from(if pid == PID_DUALSENSE_EDGE { "DualSense Edge" } else { "DualSense" })
            } else {
                name_s
            };
            let len = (caps.input_len as usize).max(78);
            let pad = OpenPad {
                handle: h,
                event,
                pending: Box::new(Pending {
                    ov: Overlapped { internal: 0, internal_high: 0, offset: 0, offset_high: 0, event },
                    buf: vec![0u8; len],
                    in_flight: false,
                }),
                bt_woke: false,
                snap: ControllerSnapshot {
                    connected: true,
                    vid,
                    pid,
                    name: label.clone(),
                    transport,
                    reports: 0,
                    parsed: ParsedReport {
                        transport,
                        is_edge: pid == PID_DUALSENSE_EDGE,
                        ..Default::default()
                    },
                    raw_head: Vec::new(),
                    note: format!("in_len={}", caps.input_len),
                },
            };
            viper::log!(
                "dualsense-edge-mapper: opened {:04x}:{:04x} '{}' ({}, in={}b, shared read-only)",
                vid,
                pid,
                label,
                transport.label(),
                caps.input_len
            );
            // Prefer DualSense Edge if both an Edge and a standard DualSense are connected!
            if pid == PID_DUALSENSE_EDGE {
                if let Some(mut old) = best_regular.take() {
                    close_pad(a, &mut old);
                }
                return Some(pad);
            }
            if best_regular.is_none() {
                best_regular = Some(pad);
            } else {
                let mut dup = pad;
                close_pad(a, &mut dup);
            }
        }
        best_regular
    }

    unsafe fn wake_bt_full_mode_if_needed(a: &Api, pad: &mut OpenPad) {
        if pad.bt_woke {
            return;
        }
        pad.bt_woke = true;
        // Read-only Feature Report 0x05 (Sony calibration read) switches BT DualSense from simple
        // 10-byte 0x01 mode into full 78-byte 0x31 mode without touching haptics/triggers/LEDs!
        if let Some(gf) = a.get_feature {
            let mut feat = [0u8; 64];
            feat[0] = 0x05;
            let _ = gf(pad.handle, feat.as_mut_ptr(), feat.len() as u32);
        }
    }

    pub fn rescan() -> bool {
        let Some(a) = api() else { return false };
        with_open(|slot| {
            if let Some(mut old) = slot.take() {
                unsafe { close_pad(a, &mut old) };
            }
            *slot = unsafe { try_open_best(a) };
            slot.is_some()
        })
        .unwrap_or(false)
    }

    pub fn poll(try_reconnect: bool, batch: &mut Vec<ParsedReport>) -> ControllerSnapshot {
        let Some(a) = api() else { return ControllerSnapshot::default() };
        with_open(|slot| {
            if slot.is_none() && try_reconnect {
                *slot = unsafe { try_open_best(a) };
            }
            let Some(pad) = slot.as_mut() else {
                return ControllerSnapshot::default();
            };
            let is_edge = pad.snap.pid == PID_DUALSENSE_EDGE;
            let mut disconnected = false;
            unsafe {
                for _ in 0..32 {
                    let mut n = 0u32;
                    if pad.pending.in_flight {
                        if (a.overlapped_result)(pad.handle, &mut pad.pending.ov, &mut n, 0) == 0 {
                            let e = (a.last_error)();
                            if e == ERROR_IO_INCOMPLETE {
                                break;
                            }
                            pad.pending.in_flight = false;
                            if e == 1167 || e == 2 || e == 6 {
                                disconnected = true;
                            }
                            break;
                        }
                        pad.pending.in_flight = false;
                        let len = (n as usize).min(pad.pending.buf.len());
                        if len >= 10 {
                            let parsed_opt = parse_report(&pad.pending.buf[..len], is_edge);
                            if let Some(parsed) = parsed_opt {
                                pad.snap.raw_head = pad.pending.buf[..len.min(44)].to_vec();
                                pad.snap.transport = parsed.transport;
                                pad.snap.parsed = parsed;
                                pad.snap.reports = pad.snap.reports.wrapping_add(1);
                                batch.push(parsed);
                                if !parsed.has_touchpad && parsed.transport == Transport::Bluetooth {
                                    wake_bt_full_mode_if_needed(a, pad);
                                }
                            }
                        }
                    }
                    let p = &mut *pad.pending;
                    p.ov.internal = 0;
                    p.ov.internal_high = 0;
                    p.ov.offset = 0;
                    p.ov.offset_high = 0;
                    let len = p.buf.len() as u32;
                    if (a.read_file)(pad.handle, p.buf.as_mut_ptr(), len, core::ptr::null_mut(), &mut p.ov) != 0 {
                        p.in_flight = true;
                        continue;
                    }
                    let e = (a.last_error)();
                    if e == ERROR_IO_PENDING {
                        p.in_flight = true;
                        break;
                    }
                    if e == 1167 || e == 2 || e == 6 {
                        disconnected = true;
                    }
                    break;
                }
            }
            if disconnected {
                viper::log!(
                    "dualsense-edge-mapper: controller {:04x}:{:04x} disconnected",
                    pad.snap.vid,
                    pad.snap.pid
                );
                if let Some(mut old) = slot.take() {
                    unsafe { close_pad(a, &mut old) };
                }
                return ControllerSnapshot::default();
            }
            pad.snap.clone()
        })
        .unwrap_or_default()
    }

    pub fn close() {
        let Some(a) = api() else { return };
        for _ in 0..64 {
            if with_open(|slot| {
                if let Some(mut old) = slot.take() {
                    unsafe { close_pad(a, &mut old) };
                }
            })
            .is_some()
            {
                return;
            }
            core::hint::spin_loop();
        }
    }
}

#[cfg(not(all(target_os = "windows", target_arch = "x86_64")))]
mod imp {
    use super::*;
    pub fn rescan() -> bool { false }
    pub fn poll(_try_reconnect: bool, _batch: &mut Vec<ParsedReport>) -> ControllerSnapshot {
        ControllerSnapshot::default()
    }
    pub fn close() {}
}

#[allow(unused_imports)]
pub use imp::{close, poll, rescan};

#[cfg(test)]
mod tests {
    use super::*;

    fn pack_touch(active: bool, id: u8, x: u16, y: u16) -> [u8; 4] {
        let contact = (id & 0x7F) | if active { 0 } else { 0x80 };
        let x_lo = (x & 0xFF) as u8;
        let x_hi = ((x >> 8) & 0x0F) as u8;
        let y_lo = (y & 0x0F) as u8;
        let y_hi = ((y >> 4) & 0xFF) as u8;
        [contact, x_lo, (y_lo << 4) | x_hi, y_hi]
    }

    #[test]
    fn parses_usb_0x01_dualsense_edge_buttons_and_dual_touch_points() {
        let mut r = [0u8; 64];
        r[0] = 0x01; // USB report ID
        // USB byte 10 (`base=1 + 9`) = buttons[2]: TP click + FnL + Right Paddle
        r[10] = BTN2_TOUCHPAD | BTN2_EDGE_FN_LEFT | BTN2_EDGE_PADDLE_R;
        // Finger 0 at (1450, 220), active, id=7
        r[33..37].copy_from_slice(&pack_touch(true, 7, 1450, 220));
        // Finger 1 inactive
        r[37..41].copy_from_slice(&pack_touch(false, 8, 500, 900));

        let p = parse_report(&r, true).expect("valid USB Edge report");
        assert_eq!(p.transport, Transport::Usb);
        assert!(p.is_edge);
        assert!(p.has_touchpad);
        assert!(p.touchpad_click);
        assert!(p.fn_left);
        assert!(!p.fn_right);
        assert!(!p.paddle_left);
        assert!(p.paddle_right);
        assert!(p.fingers[0].active);
        assert_eq!(p.fingers[0].id, 7);
        assert_eq!((p.fingers[0].x, p.fingers[0].y), (1450, 220));
        assert!(!p.fingers[1].active);
    }

    #[test]
    fn parses_bluetooth_0x31_dualsense_edge_shifted_by_one_byte() {
        let mut r = [0u8; 78];
        r[0] = 0x31; // Bluetooth full report ID
        r[1] = 0x02; // BT header byte
        // BT byte 11 (`base=2 + 9`) = buttons[2]: FnR + Left Paddle + Mic Mute
        r[11] = BTN2_EDGE_FN_RIGHT | BTN2_EDGE_PADDLE_L | BTN2_MIC_MUTE;
        // Finger 0 at (320, 810), Finger 1 at (1600, 900)
        r[34..38].copy_from_slice(&pack_touch(true, 1, 320, 810));
        r[38..42].copy_from_slice(&pack_touch(true, 2, 1600, 900));

        let p = parse_report(&r, true).expect("valid BT Edge report");
        assert_eq!(p.transport, Transport::Bluetooth);
        assert!(p.has_touchpad);
        assert!(p.fn_right);
        assert!(p.paddle_left);
        assert!(p.mic_mute);
        assert!(!p.fn_left);
        assert!(!p.paddle_right);
        assert_eq!((p.fingers[0].x, p.fingers[0].y), (320, 810));
        assert_eq!((p.fingers[1].x, p.fingers[1].y), (1600, 900));
    }

    #[test]
    fn standard_dualsense_ignores_edge_bits_but_keeps_touchpad() {
        let mut r = [0u8; 64];
        r[0] = 0x01;
        r[10] = BTN2_TOUCHPAD | BTN2_EDGE_PADDLE_L;
        r[33..37].copy_from_slice(&pack_touch(true, 3, 100, 100));

        let p = parse_report(&r, false).expect("valid standard DualSense report");
        assert!(p.touchpad_click);
        assert!(!p.paddle_left, "non-Edge DualSense must not interpret reserved bits as paddles");
        assert!(p.fingers[0].active);
    }

    #[test]
    fn parses_all_regular_dualsense_buttons_usb_and_bt() {
        // USB 0x01: sticks=bytes 1..5, buttons[0]=byte 8, buttons[1]=byte 9, buttons[2]=byte 10
        let mut usb = [0u8; 64];
        usb[0] = 0x01;
        usb[1] = 20;   // lx left
        usb[2] = 240;  // ly down
        usb[3] = 255;  // rx right
        usb[4] = 10;   // ry up
        // D-Pad NE (1 => Up + Right) + Cross + Triangle
        usb[8] = 1 | BTN0_CROSS | BTN0_TRIANGLE;
        // L1 + R2 + Create + L3
        usb[9] = BTN1_L1 | BTN1_R2 | BTN1_CREATE | BTN1_L3;
        // PS + Mute
        usb[10] = BTN2_PS_HOME | BTN2_MIC_MUTE;
        let pu = parse_report(&usb, true).expect("valid USB report");
        assert_eq!((pu.lx, pu.ly, pu.rx, pu.ry), (20, 240, 255, 10));
        assert!(pu.dpad_up && pu.dpad_right && !pu.dpad_down && !pu.dpad_left);
        assert!(pu.cross && pu.triangle && !pu.square && !pu.circle);
        assert!(pu.l1 && !pu.r1 && !pu.l2 && pu.r2);
        assert!(pu.create && !pu.options && pu.l3 && !pu.r3);
        assert!(pu.ps_home && pu.mic_mute);

        // Bluetooth 0x31: sticks=bytes 2..6, buttons[0]=byte 9, buttons[1]=byte 10, buttons[2]=byte 11
        let mut bt = [0u8; 78];
        bt[0] = 0x31;
        bt[1] = 0x02;
        bt[2] = 128;
        bt[3] = 0;
        bt[4] = 64;
        bt[5] = 192;
        // D-Pad SW (5 => Down + Left) + Square + Circle
        bt[9] = 5 | BTN0_SQUARE | BTN0_CIRCLE;
        // R1 + L2 + Options + R3
        bt[10] = BTN1_R1 | BTN1_L2 | BTN1_OPTIONS | BTN1_R3;
        // PS only
        bt[11] = BTN2_PS_HOME;
        let pb = parse_report(&bt, true).expect("valid BT report");
        assert_eq!((pb.lx, pb.ly, pb.rx, pb.ry), (128, 0, 64, 192));
        assert!(!pb.dpad_up && !pb.dpad_right && pb.dpad_down && pb.dpad_left);
        assert!(pb.square && pb.circle && !pb.cross && !pb.triangle);
        assert!(!pb.l1 && pb.r1 && pb.l2 && !pb.r2);
        assert!(!pb.create && pb.options && !pb.l3 && pb.r3);
        assert!(pb.ps_home && !pb.mic_mute);

        // Neutral D-Pad (8) must leave all 4 directions false
        let mut neutral = [0u8; 64];
        neutral[0] = 0x01;
        neutral[8] = 8;
        let pn = parse_report(&neutral, false).expect("valid neutral USB report");
        assert!(!pn.dpad_up && !pn.dpad_down && !pn.dpad_left && !pn.dpad_right);
    }
}
