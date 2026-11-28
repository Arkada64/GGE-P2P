//! Modern controllers, read without any per-model tables.
//!
//! The game's engine only asks `xinput9_1_0.dll` for pads (`XInputGetState` and
//! friends). Windows does not put a DualSense, a Switch Pro pad or most third-party
//! controllers there at all: they are plain HID gamepads with their own report
//! layout. This module enumerates those HID devices, decodes their input reports
//! through Windows' own HID parser (`HidP_*`, the same one `joy.cpl` uses) and
//! produces the XInput layout the engine understands.
//!
//! Nothing here is device-specific. Axes are located by HID usage (X, Y, Z, Rx, Ry,
//! Rz, Slider, Hat switch, plus the simulation Brake/Accelerator pair), so a pad that
//! follows the HID conventions works without a table. The few conventions that do
//! differ per model - which axis pair is the right stick, whether Z/Rz are triggers -
//! are resolved from which usages the descriptor actually declares.

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

type Handle = isize;
type Dword = u32;

const INVALID_HANDLE: Handle = -1isize;
const HIDP_STATUS_SUCCESS: i32 = 0x0011_0000;
const RIM_TYPEHID: Dword = 2;
const RIDI_DEVICENAME: Dword = 0x2000_0007;
const FILE_SHARE_READ: Dword = 1;
const FILE_SHARE_WRITE: Dword = 2;
const OPEN_EXISTING: Dword = 3;
const GENERIC_READ: Dword = 0x8000_0000;

const PAGE_GENERIC: u16 = 0x01;
const PAGE_SIMULATION: u16 = 0x02;
const PAGE_BUTTON: u16 = 0x09;

const USAGE_X: u16 = 0x30;
const USAGE_Y: u16 = 0x31;
const USAGE_Z: u16 = 0x32;
const USAGE_RX: u16 = 0x33;
const USAGE_RY: u16 = 0x34;
const USAGE_RZ: u16 = 0x35;
const USAGE_HAT: u16 = 0x39;
const USAGE_BRAKE: u16 = 0xC4;
const USAGE_ACCELERATOR: u16 = 0xC5;

/// XInput button bits, in the order the engine expects them.
pub const DPAD_UP: u16 = 0x0001;
pub const DPAD_DOWN: u16 = 0x0002;
pub const DPAD_LEFT: u16 = 0x0004;
pub const DPAD_RIGHT: u16 = 0x0008;
pub const START: u16 = 0x0010;
pub const BACK: u16 = 0x0020;
pub const LEFT_THUMB: u16 = 0x0040;
pub const RIGHT_THUMB: u16 = 0x0080;
pub const LEFT_SHOULDER: u16 = 0x0100;
pub const RIGHT_SHOULDER: u16 = 0x0200;
pub const GUIDE: u16 = 0x0400;
pub const A: u16 = 0x1000;
pub const B: u16 = 0x2000;
pub const X: u16 = 0x4000;
pub const Y: u16 = 0x8000;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RawInputDeviceList {
    device: Handle,
    kind: Dword,
}

#[repr(C)]
#[derive(Default)]
struct Attributes {
    size: Dword,
    vendor: u16,
    product: u16,
    version: u16,
}

/// `HIDP_CAPS`. Fixed layout, straight from `hidpi.h`.
#[repr(C)]
#[derive(Default)]
struct Caps {
    usage: u16,
    usage_page: u16,
    input_report_byte_length: u16,
    output_report_byte_length: u16,
    feature_report_byte_length: u16,
    reserved: [u16; 17],
    number_link_collection_nodes: u16,
    number_input_button_caps: u16,
    number_input_value_caps: u16,
    number_input_data_indices: u16,
    number_output_button_caps: u16,
    number_output_value_caps: u16,
    number_output_data_indices: u16,
    number_feature_button_caps: u16,
    number_feature_value_caps: u16,
    number_feature_data_indices: u16,
}

/// `HIDP_VALUE_CAPS`, 72 bytes on x64.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ValueCaps {
    usage_page: u16,
    report_id: u8,
    is_alias: u8,
    bit_field: u16,
    link_collection: u16,
    link_usage: u16,
    link_usage_page: u16,
    is_range: u8,
    is_string_range: u8,
    is_designator_range: u8,
    is_absolute: u8,
    has_null: u8,
    reserved: u8,
    bit_size: u16,
    report_count: u16,
    reserved2: [u16; 5],
    units_exp: u32,
    units: u32,
    logical_min: i32,
    logical_max: i32,
    physical_min: i32,
    physical_max: i32,
    usage_min: u16,
    usage_max: u16,
    string_min: u16,
    string_max: u16,
    designator_min: u16,
    designator_max: u16,
    data_index_min: u16,
    data_index_max: u16,
}

#[link(name = "user32")]
extern "system" {
    fn GetRawInputDeviceList(list: *mut RawInputDeviceList, count: *mut Dword, size: Dword) -> Dword;
    fn GetRawInputDeviceInfoW(dev: Handle, cmd: Dword, data: *mut c_void, size: *mut Dword) -> Dword;
}

#[link(name = "hid")]
extern "system" {
    fn HidD_GetPreparsedData(h: Handle, out: *mut *mut c_void) -> i32;
    fn HidD_FreePreparsedData(p: *mut c_void) -> i32;
    fn HidD_GetAttributes(h: Handle, a: *mut Attributes) -> i32;
    fn HidD_GetProductString(h: Handle, buf: *mut c_void, len: Dword) -> i32;
    fn HidP_GetCaps(p: *mut c_void, caps: *mut Caps) -> i32;
    fn HidP_GetValueCaps(report_type: i32, caps: *mut ValueCaps, len: *mut u16, p: *mut c_void) -> i32;
    fn HidP_GetUsageValue(
        report_type: i32,
        page: u16,
        link: u16,
        usage: u16,
        out: *mut Dword,
        p: *mut c_void,
        report: *const u8,
        len: Dword,
    ) -> i32;
    fn HidP_GetUsages(
        report_type: i32,
        page: u16,
        link: u16,
        list: *mut u16,
        len: *mut Dword,
        p: *mut c_void,
        report: *const u8,
        len_report: Dword,
    ) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: Dword,
        share: Dword,
        sa: *const c_void,
        disposition: Dword,
        flags: Dword,
        template: Handle,
    ) -> Handle;
    fn ReadFile(h: Handle, buf: *mut c_void, len: Dword, read: *mut Dword, overlapped: *mut c_void) -> i32;
    fn CloseHandle(h: Handle) -> i32;
    fn GetTickCount() -> Dword;
}

fn now_ms() -> Dword {
    unsafe { GetTickCount() }
}


fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

fn open(path: &str, access: Dword) -> Handle {
    unsafe {
        let w = wide(path);
        CreateFileW(
            w.as_ptr(),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            INVALID_HANDLE,
        )
    }
}

/// One HID gamepad Windows knows about.
#[derive(Clone)]
pub struct DeviceInfo {
    pub path: String,
    pub name: String,
    pub vendor: u16,
    pub product: u16,
    pub usage: u16,
    /// Axes the descriptor declares, as XInput-ish names ("X", "Y", "Z", "Rx", ...).
    pub axes: Vec<&'static str>,
    pub buttons: u16,
}

impl DeviceInfo {
    pub fn label(&self) -> String {
        format!(
            "{} [{:04x}:{:04x}] {}",
            self.name,
            self.vendor,
            self.product,
            self.axes.join("/")
        )
    }
}

/// Every HID device that reports itself as a joystick, gamepad or multi-axis pad.
pub fn devices() -> Vec<DeviceInfo> {
    let mut count: Dword = 0;
    // With a null list this call reports how many devices there are and returns 0, so
    // its result is not an error code.
    unsafe {
        GetRawInputDeviceList(
            std::ptr::null_mut(),
            &mut count,
            std::mem::size_of::<RawInputDeviceList>() as Dword,
        );
    }
    if count == 0 {
        return Vec::new();
    }
    let mut list = vec![RawInputDeviceList::default(); count as usize];
    let got = unsafe {
        GetRawInputDeviceList(
            list.as_mut_ptr(),
            &mut count,
            std::mem::size_of::<RawInputDeviceList>() as Dword,
        )
    };
    if got == 0 || got == Dword::MAX {
        return Vec::new();
    }
    list.truncate(got as usize);

    let mut out = Vec::new();
    for d in list {
        if d.kind != RIM_TYPEHID {
            continue;
        }
        let mut len: Dword = 512;
        let mut name = vec![0u16; 512];
        let n = unsafe {
            GetRawInputDeviceInfoW(
                d.device,
                RIDI_DEVICENAME,
                name.as_mut_ptr() as *mut c_void,
                &mut len,
            )
        };
        if n == Dword::MAX || n == 0 {
            continue;
        }
        name.truncate(len as usize);
        let path = String::from_utf16_lossy(&name)
            .trim_end_matches('\0')
            .to_string();
        if path.is_empty() {
            continue;
        }
        if let Some(info) = probe(&path) {
            out.push(info);
        }
    }
    out
}

fn probe(path: &str) -> Option<DeviceInfo> {
    let h = open(path, 0);
    if h == INVALID_HANDLE {
        return None;
    }
    let mut attrs = Attributes::default();
    attrs.size = std::mem::size_of::<Attributes>() as Dword;
    let mut preparsed: *mut c_void = std::ptr::null_mut();
    let ok = unsafe { HidD_GetPreparsedData(h, &mut preparsed) } != 0 && !preparsed.is_null();
    if !ok {
        unsafe { CloseHandle(h) };
        return None;
    }
    let mut caps = Caps::default();
    let rc = unsafe { HidP_GetCaps(preparsed, &mut caps) };
    unsafe {
        HidD_GetAttributes(h, &mut attrs);
        HidD_FreePreparsedData(preparsed);
        CloseHandle(h);
    }
    if rc != HIDP_STATUS_SUCCESS {
        return None;
    }
    let is_pad = caps.usage_page == PAGE_GENERIC && matches!(caps.usage, 4 | 5 | 8);
    if !is_pad || caps.input_report_byte_length == 0 {
        return None;
    }

    let mut product = vec![0u16; 128];
    let name = {
        let h = open(path, 0);
        let mut name = String::new();
        if h != INVALID_HANDLE {
            let ok = unsafe { HidD_GetProductString(h, product.as_mut_ptr() as *mut c_void, 0x100) };
            unsafe { CloseHandle(h) };
            if ok != 0 {
                name = String::from_utf16_lossy(&product)
                    .trim_end_matches('\0')
                    .trim()
                    .to_string();
            }
        }
        if name.is_empty() {
            format!("HID gamepad {:04x}:{:04x}", attrs.vendor, attrs.product)
        } else {
            name
        }
    };

    let axes = value_caps(path)
        .map(|caps| {
            let mut names = Vec::new();
            for c in caps {
                if let Some(n) = axis_name(c.usage_page, c.usage_min) {
                    if !names.contains(&n) {
                        names.push(n);
                    }
                }
            }
            names
        })
        .unwrap_or_default();

    Some(DeviceInfo {
        path: path.to_string(),
        name,
        vendor: attrs.vendor,
        product: attrs.product,
        usage: caps.usage,
        axes,
        buttons: caps.number_input_button_caps,
    })
}

fn axis_name(page: u16, usage: u16) -> Option<&'static str> {
    match (page, usage) {
        (PAGE_GENERIC, USAGE_X) => Some("X"),
        (PAGE_GENERIC, USAGE_Y) => Some("Y"),
        (PAGE_GENERIC, USAGE_Z) => Some("Z"),
        (PAGE_GENERIC, USAGE_RX) => Some("Rx"),
        (PAGE_GENERIC, USAGE_RY) => Some("Ry"),
        (PAGE_GENERIC, USAGE_RZ) => Some("Rz"),
        (PAGE_GENERIC, USAGE_HAT) => Some("Hat"),
        (PAGE_SIMULATION, USAGE_BRAKE) => Some("Brake"),
        (PAGE_SIMULATION, USAGE_ACCELERATOR) => Some("Gas"),
        _ => None,
    }
}

fn value_caps(path: &str) -> Option<Vec<ValueCaps>> {
    let h = open(path, 0);
    if h == INVALID_HANDLE {
        return None;
    }
    let mut preparsed: *mut c_void = std::ptr::null_mut();
    if unsafe { HidD_GetPreparsedData(h, &mut preparsed) } == 0 || preparsed.is_null() {
        unsafe { CloseHandle(h) };
        return None;
    }
    let mut caps = Caps::default();
    let rc = unsafe { HidP_GetCaps(preparsed, &mut caps) };
    if rc != HIDP_STATUS_SUCCESS {
        unsafe {
            HidD_FreePreparsedData(preparsed);
            CloseHandle(h)
        };
        return None;
    }
    let n = caps.number_input_value_caps as usize;
    let mut buf = vec![ValueCaps::default(); n.max(1)];
    let mut len: u16 = caps.number_input_value_caps;
    let rc = unsafe { HidP_GetValueCaps(0, buf.as_mut_ptr(), &mut len, preparsed) };
    unsafe {
        HidD_FreePreparsedData(preparsed);
        CloseHandle(h)
    };
    if rc != HIDP_STATUS_SUCCESS {
        return None;
    }
    buf.truncate(len as usize);
    Some(buf)
}

/// One pad's decoded state, in XInput terms.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct PadState {
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub lx: i16,
    pub ly: i16,
    pub rx: i16,
    pub ry: i16,
    pub packet: u32,
    /// What the pad actually reported, before scaling: X, Y, Rx, Ry, Z, Rz. The
    /// descriptor's midpoint is not always where the pad rests, which is what this
    /// makes visible.
    pub raw: [i32; 6],
}

#[derive(Clone, Copy)]
struct Axis {
    page: u16,
    usage: u16,
    link: u16,
    min: i32,
    max: i32,
}

#[derive(Default)]
struct Layout {
    left: Option<(Axis, Axis)>,
    right: Option<(Axis, Axis)>,
    left_trigger: Option<Axis>,
    right_trigger: Option<Axis>,
    /// One axis carrying both triggers: below centre is the left one, above the right.
    combined_trigger: Option<Axis>,
    /// The axis was picked by `auto`, so the first report decides whether it really is
    /// a pair of triggers or a lone left-trigger axis.
    combined_auto: bool,
    hat: Option<Axis>,
}

/// How a pad that has a single spare axis uses it.
#[derive(Clone, Copy, PartialEq)]
pub enum TriggerMode {
    /// Bipolar axis (centred on zero) = both triggers; unipolar = the left one.
    Auto,
    /// The axis is both triggers.
    Combined,
    /// The axis is the left trigger only.
    Left,
    /// The axis is the right trigger only.
    Right,
}

impl TriggerMode {
    pub fn parse(s: &str) -> TriggerMode {
        match s.trim().to_ascii_lowercase().as_str() {
            "combined" => TriggerMode::Combined,
            "left" | "lt" | "zlt" => TriggerMode::Left,
            "right" | "rt" => TriggerMode::Right,
            _ => TriggerMode::Auto,
        }
    }
}

fn bipolar(a: &Axis) -> bool {
    a.min < 0 && a.max > 0
}

fn axis_from(c: &ValueCaps) -> Option<Axis> {
    // Ranged value caps describe several usages with one entry; those are handled by
    // usage, not by the entry's own usage_min as an exact match.
    let (min, max) = logical_range(c);
    if max <= min {
        return None;
    }
    Some(Axis {
        page: c.usage_page,
        usage: c.usage_min,
        link: c.link_collection,
        min,
        max,
    })
}

fn find_axis(caps: &[ValueCaps], page: u16, usage: u16) -> Option<Axis> {
    caps.iter()
        .filter(|c| c.usage_page == page)
        .find(|c| {
            if c.is_range != 0 {
                usage >= c.usage_min && usage <= c.usage_max
            } else {
                c.usage_min == usage
            }
        })
        .and_then(|c| {
            let mut a = axis_from(c)?;
            a.usage = usage;
            Some(a)
        })
}

fn layout_from(caps: &[ValueCaps], mode: TriggerMode) -> Layout {
    let x = find_axis(caps, PAGE_GENERIC, USAGE_X);
    let y = find_axis(caps, PAGE_GENERIC, USAGE_Y);
    let z = find_axis(caps, PAGE_GENERIC, USAGE_Z);
    let rx = find_axis(caps, PAGE_GENERIC, USAGE_RX);
    let ry = find_axis(caps, PAGE_GENERIC, USAGE_RY);
    let rz = find_axis(caps, PAGE_GENERIC, USAGE_RZ);
    let brake = find_axis(caps, PAGE_SIMULATION, USAGE_BRAKE);
    let gas = find_axis(caps, PAGE_SIMULATION, USAGE_ACCELERATOR);
    let hat = find_axis(caps, PAGE_GENERIC, USAGE_HAT);

    // Right stick: the Rx/Ry pair when the descriptor has one, otherwise the Z/Rz
    // pair. Triggers: the simulation pair when the descriptor names them, then Z/Rz,
    // and finally a lone Z - which on many pads is a single axis holding both
    // triggers (below centre is left, above it is right).
    let mut lt = brake;
    let mut rt = gas;
    let mut combined = None;
    let mut auto_combined = false;
    let right = match (rx, ry, z, rz) {
        (Some(rx), Some(ry), z, rz) => {
            if lt.is_none() && rt.is_none() {
                match (z, rz) {
                    (Some(z), Some(rz)) => {
                        lt = Some(z);
                        rt = Some(rz);
                    }
                    (Some(z), None) => match mode {
                        TriggerMode::Combined => combined = Some(z),
                        TriggerMode::Left => lt = Some(z),
                        TriggerMode::Right => rt = Some(z),
                        // Bipolar is unmistakable: the axis rests at zero. An unsigned
                        // axis could be either a lone left trigger (rests at its
                        // minimum) or a pair (rests in the middle), so the first
                        // report decides.
                        TriggerMode::Auto => {
                            if bipolar(&z) {
                                combined = Some(z);
                            } else {
                                combined = Some(z);
                                auto_combined = true;
                            }
                        }
                    },
                    _ => {}
                }
            }
            Some((rx, ry))
        }
        (_, _, Some(z), Some(rz)) => {
            if lt.is_none() && rt.is_none() {
                lt = Some(z);
                rt = Some(rz);
            }
            None
        }
        (_, _, Some(z), None) => {
            if lt.is_none() && rt.is_none() {
                match mode {
                    TriggerMode::Left => lt = Some(z),
                    TriggerMode::Right => rt = Some(z),
                    TriggerMode::Combined => combined = Some(z),
                    TriggerMode::Auto => {
                        combined = Some(z);
                        auto_combined = true;
                    }
                }
            }
            None
        }
        _ => None,
    };

    Layout {
        left: match (x, y) {
            (Some(x), Some(y)) => Some((x, y)),
            _ => None,
        },
        right,
        left_trigger: lt,
        right_trigger: rt,
        combined_trigger: combined,
        combined_auto: auto_combined,
        hat,
    }
}

/// Each axis this device reports, with the logical range the descriptor gives it. This
/// is what tells a pad apart when its buttons land somewhere unexpected.
pub fn axis_report(path: &str) -> Vec<String> {
    let caps = value_caps(path).unwrap_or_default();
    let mut out: Vec<String> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for c in &caps {
        let name = axis_name(c.usage_page, c.usage_min)
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("page{:02x}:{:02x}", c.usage_page, c.usage_min));
        if seen.contains(&name) {
            continue;
        }
        seen.push(name.clone());
        out.push(format!(
            "{name} {}..{} ({} bit)",
            c.logical_min, c.logical_max, c.bit_size
        ));
    }
    out
}

/// A descriptor may describe a *signed* field as `0..-1` (all bits set). Treat that as
/// the field's full signed width instead of an empty range.
fn logical_range(c: &ValueCaps) -> (i32, i32) {
    let (min, max) = (c.logical_min, c.logical_max);
    if max > min {
        return (min, max);
    }
    // `0..-1` (all bits set) means the field is *signed* and uses its whole width.
    // A 16-bit axis is therefore -32768..32767 resting at zero, not 0..65535 resting
    // in the middle: scaling the latter way leaves every stick at full lock.
    match c.bit_size {
        0..=8 => (-128, 127),
        9..=16 => (-32768, 32767),
        _ => (i32::MIN, i32::MAX),
    }
}

fn read_axis(preparsed: *mut c_void, a: &Axis, report: &[u8]) -> Option<i32> {
    let mut v: Dword = 0;
    let rc = unsafe {
        HidP_GetUsageValue(
            0,
            a.page,
            a.link,
            a.usage,
            &mut v,
            preparsed,
            report.as_ptr(),
            report.len() as Dword,
        )
    };
    if rc == HIDP_STATUS_SUCCESS {
        Some(v as i32)
    } else {
        None
    }
}

/// `min..max` folded onto the XInput thumb range, with the centre of the raw range
/// landing on zero and a deadzone applied.
fn thumb(a: &Axis, raw: i32, center: i32, deadzone: i32, invert: bool) -> i16 {
    // `center` is the value the pad reported while it was at rest, not necessarily the
    // midpoint of the declared range: cheap pads and signed-reporting pads both rest
    // away from it, and scaling from the wrong neutral pins a stick at full lock.
    let center = center.clamp(a.min, a.max);
    let span_up = (a.max - center).max(1);
    let span_down = (center - a.min).max(1);
    let mut v: i32 = if raw >= center {
        (raw - center) * i32::from(i16::MAX) / span_up
    } else {
        (raw - center) * 32768 / span_down
    };
    if v.abs() < deadzone {
        v = 0;
    }
    if invert {
        v = -v;
    }
    v.clamp(-32768, 32767) as i16
}

fn trigger(a: &Axis, raw: i32) -> u8 {
    // A signed axis rests at zero, so its travel starts there, not at the negative
    // extreme (which would report half-pressed at rest).
    let lo = if a.min < 0 && a.max > 0 { 0 } else { a.min };
    let span = (a.max - lo).max(1);
    (((raw - lo) * 255) / span).clamp(0, 255) as u8
}

fn buttons_from(preparsed: *mut c_void, report: &[u8]) -> u16 {
    let mut usages = [0u16; 32];
    let mut len: Dword = usages.len() as Dword;
    let rc = unsafe {
        HidP_GetUsages(
            0,
            PAGE_BUTTON,
            0,
            usages.as_mut_ptr(),
            &mut len,
            preparsed,
            report.as_ptr(),
            report.len() as Dword,
        )
    };
    if rc != HIDP_STATUS_SUCCESS {
        return 0;
    }
    let mut out = 0u16;
    for u in &usages[..len as usize] {
        out |= match *u {
            1 => A,
            2 => B,
            3 => X,
            4 => Y,
            5 => LEFT_SHOULDER,
            6 => RIGHT_SHOULDER,
            7 => BACK,
            8 => START,
            9 => LEFT_THUMB,
            10 => RIGHT_THUMB,
            11 => GUIDE,
            _ => 0,
        };
    }
    out
}

fn hat_from(a: &Axis, raw: i32) -> u16 {
    // A null value means "centred"; it is the first value above the top of the range.
    if raw > a.max {
        return 0;
    }
    let i = raw - a.min;
    if a.max - a.min + 1 >= 8 {
        // 0..7 clockwise from north.
        match i {
            0 => DPAD_UP,
            1 => DPAD_UP | DPAD_RIGHT,
            2 => DPAD_RIGHT,
            3 => DPAD_DOWN | DPAD_RIGHT,
            4 => DPAD_DOWN,
            5 => DPAD_DOWN | DPAD_LEFT,
            6 => DPAD_LEFT,
            7 => DPAD_UP | DPAD_LEFT,
            _ => 0,
        }
    } else {
        // 4-way hats report N, E, S, W only.
        match i {
            0 => DPAD_UP,
            1 => DPAD_RIGHT,
            2 => DPAD_DOWN,
            3 => DPAD_LEFT,
            _ => 0,
        }
    }
}

/// Scaling is checked here because getting it wrong is not subtle in play: a signed
/// axis scaled as if it were unsigned rests at full lock, which reads as a car that is
/// accelerating and reversing at once.
#[cfg(test)]
mod tests {
    use super::*;

    fn axis(min: i32, max: i32) -> Axis {
        Axis { page: PAGE_GENERIC, usage: USAGE_X, link: 0, min, max }
    }

    #[test]
    fn signed_axis_rests_at_zero() {
        let a = axis(-32768, 32767);
        assert_eq!(thumb(&a, 0, 0, 3924, false), 0);
        assert_eq!(thumb(&a, 32767, 0, 3924, false), 32767);
        assert_eq!(thumb(&a, -32768, 0, 3924, false), -32768);
    }

    #[test]
    fn unsigned_axis_scales_around_its_middle() {
        let a = axis(0, 65535);
        assert_eq!(thumb(&a, 32767, 32767, 0, false), 0);
        assert_eq!(thumb(&a, 65535, 32767, 0, false), 32767);
        assert_eq!(thumb(&a, 0, 32767, 0, false), -32768);
    }

    #[test]
    fn zero_to_minus_one_is_a_signed_range() {
        let mut c = ValueCaps::default();
        c.logical_min = 0;
        c.logical_max = -1;
        c.bit_size = 16;
        assert_eq!(logical_range(&c), (-32768, 32767));
        c.bit_size = 8;
        assert_eq!(logical_range(&c), (-128, 127));
    }

    #[test]
    fn signed_trigger_starts_at_zero() {
        let a = axis(-32768, 32767);
        assert_eq!(trigger(&a, 0), 0);
        assert_eq!(trigger(&a, 32767), 255);
    }

    #[test]
    fn hat_positions() {
        let a = Axis { page: PAGE_GENERIC, usage: USAGE_HAT, link: 0, min: 1, max: 8 };
        assert_eq!(hat_from(&a, 1), DPAD_UP);
        assert_eq!(hat_from(&a, 3), DPAD_RIGHT);
        assert_eq!(hat_from(&a, 0), 0);
    }
}

/// A pad being read on its own thread. The engine only ever asks for the newest
/// state, so reports are collapsed rather than queued.
pub struct Reader {
    state: Arc<Mutex<PadState>>,
    stop: Arc<AtomicBool>,
    counter: Arc<AtomicU32>,
    last: Arc<AtomicU32>,
    pub device: DeviceInfo,
    pub layout_note: String,
}

impl Reader {
    pub fn snapshot(&self) -> PadState {
        let mut s = *self.state.lock().unwrap();
        s.packet = self.counter.load(Ordering::Relaxed);
        s
    }

    /// A pad that stopped sending reports (unplugged, out of range) must stop looking
    /// like a connected controller, or the game keeps reading the last state forever.
    pub fn connected(&self) -> bool {
        !self.stop.load(Ordering::Relaxed) && now_ms().wrapping_sub(self.last.load(Ordering::Relaxed)) < 1500
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Start reading `path` (or the first HID gamepad found). `deadzone` is a percentage
/// of a half-axis; `invert_y` / `invert_ry` match XInput's up-is-positive convention.
pub fn start(
    path: Option<&str>,
    deadzone: i32,
    invert_y: bool,
    invert_ry: bool,
    trigger_mode: TriggerMode,
) -> Result<Reader, String> {
    let device = match path {
        Some(p) => probe(p).ok_or_else(|| format!("{p} is not a HID gamepad"))?,
        None => devices()
            .into_iter()
            .next()
            .ok_or_else(|| "no HID gamepad is connected".to_string())?,
    };

    let h = open(&device.path, GENERIC_READ);
    if h == INVALID_HANDLE {
        return Err(format!("cannot open {}", device.path));
    }
    let mut preparsed: *mut c_void = std::ptr::null_mut();
    if unsafe { HidD_GetPreparsedData(h, &mut preparsed) } == 0 || preparsed.is_null() {
        unsafe { CloseHandle(h) };
        return Err("no preparsed data".into());
    }
    let mut caps = Caps::default();
    let rc = unsafe { HidP_GetCaps(preparsed, &mut caps) };
    let caps_ok = rc == HIDP_STATUS_SUCCESS && caps.input_report_byte_length > 0;
    if !caps_ok {
        unsafe {
            HidD_FreePreparsedData(preparsed);
            CloseHandle(h)
        };
        return Err("the device declares no input reports".into());
    }
    let caps_list = value_caps(&device.path).unwrap_or_default();
    let layout = layout_from(&caps_list, trigger_mode);
    let dz = (deadzone.clamp(0, 60) as i32) * 327;

    let layout_note = {
        let mut parts = Vec::new();
        if layout.left.is_some() {
            parts.push("left stick");
        }
        if layout.right.is_some() {
            parts.push("right stick");
        }
        if layout.left_trigger.is_some() || layout.right_trigger.is_some() || layout.combined_trigger.is_some() {
            parts.push("triggers");
        }
        if layout.hat.is_some() {
            parts.push("d-pad");
        }
        if parts.is_empty() {
            "no usable axes".to_string()
        } else {
            parts.join(", ")
        }
    };

    let state = Arc::new(Mutex::new(PadState::default()));
    let stop = Arc::new(AtomicBool::new(false));
    let counter = Arc::new(AtomicU32::new(0));
    let last = Arc::new(AtomicU32::new(now_ms()));
    let report_len = caps.input_report_byte_length as usize;

    {
        let state = Arc::clone(&state);
        let stop = Arc::clone(&stop);
        let counter = Arc::clone(&counter);
        let last = Arc::clone(&last);
        // The preparsed block is created here, then only read and finally freed by the
        // reader thread; carrying it as an address keeps it out of the closure's
        // `Send` requirement without handing out any shared ownership.
        let preparsed_addr = preparsed as usize;
        let layout2 = Layout {
            left: layout.left,
            right: layout.right,
            left_trigger: layout.left_trigger,
            right_trigger: layout.right_trigger,
            combined_trigger: layout.combined_trigger,
            combined_auto: layout.combined_auto,
            hat: layout.hat,
        };
        std::thread::Builder::new()
            .name("ggx-hidpad".into())
            .spawn(move || {
                let preparsed = preparsed_addr as *mut c_void;
                let mut buf = vec![0u8; report_len];
                // `None` until the first report shows where the spare axis rests.
                let mut combined_confirmed: Option<bool> = if layout2.combined_auto { None } else { Some(true) };
                // Rest positions, learned from the first report of each stick axis.
                let mut neutral: [Option<i32>; 4] = [None; 4];
                loop {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let mut read: Dword = 0;
                    let ok = unsafe {
                        ReadFile(
                            h,
                            buf.as_mut_ptr() as *mut c_void,
                            report_len as Dword,
                            &mut read,
                            std::ptr::null_mut(),
                        )
                    };
                    if ok == 0 || read == 0 {
                        // A pad that was unplugged, or a read the descriptor did not
                        // expect; either way there is nothing useful to publish.
                        std::thread::sleep(std::time::Duration::from_millis(20));
                        continue;
                    }
                    let report = &buf[..read as usize];
                    let mut s = PadState::default();
                    if let Some((xa, ya)) = layout2.left {
                        if let Some(v) = read_axis(preparsed, &xa, report) {
                            let c = *neutral[0].get_or_insert(v);
                            s.lx = thumb(&xa, v, c, dz, false);
                            s.raw[0] = v;
                        }
                        if let Some(v) = read_axis(preparsed, &ya, report) {
                            let c = *neutral[1].get_or_insert(v);
                            s.ly = thumb(&ya, v, c, dz, invert_y);
                            s.raw[1] = v;
                        }
                    }
                    if let Some((xa, ya)) = layout2.right {
                        if let Some(v) = read_axis(preparsed, &xa, report) {
                            let c = *neutral[2].get_or_insert(v);
                            s.rx = thumb(&xa, v, c, dz, false);
                            s.raw[2] = v;
                        }
                        if let Some(v) = read_axis(preparsed, &ya, report) {
                            let c = *neutral[3].get_or_insert(v);
                            s.ry = thumb(&ya, v, c, dz, invert_ry);
                            s.raw[3] = v;
                        }
                    }
                    if let Some(a) = layout2.left_trigger {
                        if let Some(v) = read_axis(preparsed, &a, report) {
                            s.left_trigger = trigger(&a, v);
                            s.raw[4] = v;
                        }
                    }
                    if let Some(a) = layout2.right_trigger {
                        if let Some(v) = read_axis(preparsed, &a, report) {
                            s.right_trigger = trigger(&a, v);
                            s.raw[5] = v;
                        }
                    }
                    s.buttons = buttons_from(preparsed, report);
                    if let Some(a) = layout2.combined_trigger {
                        if let Some(v) = read_axis(preparsed, &a, report) {
                            s.raw[4] = v;
                            let center = a.min + (a.max - a.min) / 2;
                            let is_pair = match combined_confirmed {
                                Some(known) => known,
                                None => {
                                    // A pair of triggers rests in the middle of its
                                    // axis; a lone left trigger rests at the bottom.
                                    let span = (a.max - a.min) as i64;
                                    let near = ((v - center) as i64).abs() * 100 < span * 15;
                                    combined_confirmed = Some(near);
                                    near
                                }
                            };
                            if is_pair {
                                if v >= center {
                                    s.right_trigger = trigger(&a, v);
                                } else {
                                    // The left half runs down from the centre.
                                    let span = (center - a.min).max(1);
                                    s.left_trigger =
                                        (((center - v) * 255) / span).clamp(0, 255) as u8;
                                }
                            } else {
                                s.left_trigger = trigger(&a, v);
                            }
                        }
                    }
                    if let Some(a) = layout2.hat {
                        if let Some(v) = read_axis(preparsed, &a, report) {
                            s.buttons |= hat_from(&a, v);
                        }
                    }
                    *state.lock().unwrap() = s;
                    counter.fetch_add(1, Ordering::Relaxed);
                    last.store(now_ms(), Ordering::Relaxed);
                }
                unsafe {
                    HidD_FreePreparsedData(preparsed);
                    CloseHandle(h);
                }
            })
            .map_err(|e| format!("cannot start the reader thread: {e}"))?;
    }

    Ok(Reader { state, stop, counter, last, device, layout_note })
}
