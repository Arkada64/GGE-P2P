//! A modern-controller shim named `xinput9_1_0.dll`.
//!
//! The engine in this game imports exactly one controller API - `xinput9_1_0.dll`
//! with `XInputGetState`, `XInputSetState` and `XInputGetCapabilities` - so a DLL of
//! that name sitting next to `GasGuzzlers.exe` is what the game loads instead of the
//! system one. This build forwards every call to the real XInput first, so an Xbox
//! pad behaves exactly as before, and additionally turns any HID gamepad (DualSense,
//! DualShock, Switch Pro, 8BitDo, most third-party pads) into an XInput pad, because
//! those never appear in XInput at all.
//!
//! Settings live in `pad.ini` next to the game executable:
//!
//! ```ini
//! index=auto          ; auto, or 0..3 to pin the virtual pad to a slot
//! prefer_hid=0        ; 1 = the HID pad wins over a real Xbox pad
//! deadzone=12         ; percent of a half-axis
//! invert_y=1          ; HID Y grows downwards, XInput's grows upwards
//! invert_ry=1
//! trigger_mode=auto   ; auto|combined|left|right for a pad with one spare axis
//! ```
//!
//! Nothing is patched in the game: it calls the same four functions it always did.

#![allow(non_snake_case)]

pub mod hidpad;

use std::ffi::{c_char, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

const ERROR_SUCCESS: u32 = 0;
const ERROR_BAD_ARGUMENTS: u32 = 160;
const ERROR_DEVICE_NOT_CONNECTED: u32 = 1167;

/// `XINPUT_GAMEPAD`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct XInputGamepad {
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub thumb_lx: i16,
    pub thumb_ly: i16,
    pub thumb_rx: i16,
    pub thumb_ry: i16,
}

/// `XINPUT_STATE`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct XInputState {
    pub packet: u32,
    pub gamepad: XInputGamepad,
}

/// `XINPUT_VIBRATION`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct XInputVibration {
    pub left_motor_speed: u16,
    pub right_motor_speed: u16,
}

/// `XINPUT_CAPABILITIES`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct XInputCapabilities {
    pub kind: u8,
    pub sub_type: u8,
    pub flags: u16,
    pub gamepad: XInputGamepad,
    pub vibration: XInputVibration,
}

/// `XINPUT_BATTERY_INFORMATION`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct XInputBatteryInformation {
    pub battery_type: u8,
    pub battery_level: u8,
}

type GetStateFn = unsafe extern "system" fn(u32, *mut XInputState) -> u32;
type SetStateFn = unsafe extern "system" fn(u32, *mut XInputVibration) -> u32;
type GetCapsFn = unsafe extern "system" fn(u32, u32, *mut XInputCapabilities) -> u32;
type EnableFn = unsafe extern "system" fn(i32);
type BatteryFn = unsafe extern "system" fn(u32, u8, *mut XInputBatteryInformation) -> u32;

struct Real {
    get_state: Option<GetStateFn>,
    set_state: Option<SetStateFn>,
    get_caps: Option<GetCapsFn>,
    enable: Option<EnableFn>,
    battery: Option<BatteryFn>,
}

#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(lib: *mut c_void, name: *const c_char) -> *mut c_void;
    fn GetModuleFileNameW(module: *mut c_void, buf: *mut u16, len: u32) -> u32;
    fn GetTickCount() -> u32;
}

fn system32(name: &str) -> Option<PathBuf> {
    let root = std::env::var_os("SystemRoot")?;
    Some(PathBuf::from(root).join("System32").join(name))
}

/// The real XInput, taken from System32 by full path so this file cannot resolve back
/// to itself through the game folder first.
fn real_api() -> &'static Option<Real> {
    static ONCE: OnceLock<Option<Real>> = OnceLock::new();
    ONCE.get_or_init(|| {
        for name in ["xinput1_4.dll", "xinput1_3.dll"] {
            let Some(path) = system32(name) else { continue };
            let w: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
            let lib = unsafe { LoadLibraryW(w.as_ptr()) };
            if lib.is_null() {
                continue;
            }
            let sym = |n: &str| -> *mut c_void {
                let c = std::ffi::CString::new(n).unwrap();
                unsafe { GetProcAddress(lib, c.as_ptr()) }
            };
            let get_state = sym("XInputGetState");
            if get_state.is_null() {
                continue;
            }
            let opt = |p: *mut c_void| if p.is_null() { None } else { Some(p) };
            return Some(Real {
                get_state: Some(unsafe { std::mem::transmute(get_state) }),
                set_state: opt(sym("XInputSetState")).map(|p| unsafe { std::mem::transmute(p) }),
                get_caps: opt(sym("XInputGetCapabilities")).map(|p| unsafe { std::mem::transmute(p) }),
                enable: opt(sym("XInputEnable")).map(|p| unsafe { std::mem::transmute(p) }),
                battery: opt(sym("XInputGetBatteryInformation"))
                    .map(|p| unsafe { std::mem::transmute(p) }),
            });
        }
        None
    })
}

#[derive(Clone, Copy)]
struct Config {
    index: Option<u32>,
    prefer_hid: bool,
    deadzone: i32,
    invert_y: bool,
    invert_ry: bool,
    trigger_mode: hidpad::TriggerMode,
    log: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            // Steam Input's virtual pad already answers XInput 0 and 1, and this game
            // does not read it properly, so the HID pad takes slot 0 by default.
            index: Some(0),
            prefer_hid: true,
            deadzone: 12,
            invert_y: true,
            invert_ry: true,
            trigger_mode: hidpad::TriggerMode::Auto,
            log: false,
        }
    }
}

fn exe_dir() -> Option<PathBuf> {
    let mut buf = vec![0u16; 1024];
    let n = unsafe { GetModuleFileNameW(std::ptr::null_mut(), buf.as_mut_ptr(), buf.len() as u32) };
    if n == 0 {
        return None;
    }
    let path = String::from_utf16_lossy(&buf[..n as usize]);
    PathBuf::from(path).parent().map(|p| p.to_path_buf())
}

fn read_config() -> Config {
    let mut cfg = Config::default();
    let Some(dir) = exe_dir() else { return cfg };
    let Ok(text) = std::fs::read_to_string(dir.join("pad.ini")) else {
        return cfg;
    };
    for line in text.lines() {
        let line = line.split(';').next().unwrap_or("").trim();
        let Some((k, v)) = line.split_once('=') else { continue };
        let (k, v) = (k.trim().to_ascii_lowercase(), v.trim().to_ascii_lowercase());
        match k.as_str() {
            "index" => {
                cfg.index = if v == "auto" || v.is_empty() {
                    None
                } else {
                    v.parse::<u32>().ok().filter(|i| *i < 4)
                };
            }
            "prefer_hid" => cfg.prefer_hid = v == "1" || v == "true" || v == "yes",
            "deadzone" => {
                if let Ok(n) = v.parse::<i32>() {
                    cfg.deadzone = n.clamp(0, 60);
                }
            }
            "invert_y" => cfg.invert_y = !(v == "0" || v == "false" || v == "no"),
            "invert_ry" => cfg.invert_ry = !(v == "0" || v == "false" || v == "no"),
            "trigger_mode" => cfg.trigger_mode = hidpad::TriggerMode::parse(&v),
            "log" => cfg.log = v == "1" || v == "true" || v == "yes",
            _ => {}
        }
    }
    cfg
}

struct Shim {
    config: Config,
    reader: Option<hidpad::Reader>,
    tried: bool,
    real_mask: u32,
    mask_at: u32,
    last_log: hidpad::PadState,
    last_log_at: u32,
}

static SHIM: OnceLock<Mutex<Shim>> = OnceLock::new();
static ENABLED: AtomicBool = AtomicBool::new(true);

fn shim() -> &'static Mutex<Shim> {
    SHIM.get_or_init(|| {
        Mutex::new(Shim {
            config: read_config(),
            reader: None,
            tried: false,
            real_mask: 0,
            mask_at: 0,
            last_log: hidpad::PadState::default(),
            last_log_at: 0,
        })
    })
}

fn now_ms() -> u32 {
    unsafe { GetTickCount() }
}

fn real_mask(real: &Option<Real>) -> u32 {
    let mut mask = 0;
    if let Some(api) = real {
        if let Some(get) = api.get_state {
            for i in 0..4u32 {
                let mut st = XInputState::default();
                if unsafe { get(i, &mut st) } == ERROR_SUCCESS {
                    mask |= 1 << i;
                }
            }
        }
    }
    mask
}

/// Which XInput slot, if any, the HID pad should answer on.
fn slot_for(shim: &Shim, idx: u32) -> bool {
    let Some(reader) = shim.reader.as_ref() else { return false };
    if !reader.connected() {
        return false;
    }
    let ours = match shim.config.index {
        Some(fixed) => fixed,
        None if shim.config.prefer_hid => 0,
        None => (0..4u32).find(|i| shim.real_mask & (1 << i) == 0).unwrap_or(9),
    };
    ours == idx && ours < 4
}

fn ensure_reader(shim: &mut Shim) {
    if shim.tried {
        return;
    }
    shim.tried = true;
    match hidpad::start(
        None,
        shim.config.deadzone,
        shim.config.invert_y,
        shim.config.invert_ry,
        shim.config.trigger_mode,
    ) {
        Ok(r) => shim.reader = Some(r),
        Err(_) => shim.reader = None,
    }
}

fn synthetic(user: u32) -> Option<XInputState> {
    let real = real_api();
    let mut guard = shim().lock().ok()?;
    if !ENABLED.load(Ordering::Relaxed) {
        return None;
    }
    ensure_reader(&mut guard);
    if guard.reader.is_none() {
        return None;
    }
    // Probing the real pads costs four XInput calls, so it is refreshed once a second
    // rather than on every frame.
    let t = now_ms();
    if t.wrapping_sub(guard.mask_at) > 1000 {
        guard.real_mask = real_mask(real);
        guard.mask_at = t;
    }
    if !slot_for(&guard, user) {
        return None;
    }
    let pad = guard.reader.as_ref()?.snapshot();
    if guard.config.log {
        log_state(&mut guard, user, &pad);
    }
    Some(XInputState {
        packet: pad.packet,
        gamepad: XInputGamepad {
            buttons: pad.buttons,
            left_trigger: pad.left_trigger,
            right_trigger: pad.right_trigger,
            thumb_lx: pad.lx,
            thumb_ly: pad.ly,
            thumb_rx: pad.rx,
            thumb_ry: pad.ry,
        },
    })
}

/// With `log=1` in `pad.ini`, every change the game is fed lands in `pad.log` next to
/// the game, so an in-race problem can be read back instead of guessed at.
fn log_state(shim: &mut Shim, slot: u32, pad: &hidpad::PadState) {
    let t = now_ms();
    let moved = (pad.lx - shim.last_log.lx).abs() > 1500
        || (pad.ly - shim.last_log.ly).abs() > 1500
        || (pad.rx - shim.last_log.rx).abs() > 1500
        || (pad.ry - shim.last_log.ry).abs() > 1500;
    let changed = pad.buttons != shim.last_log.buttons
        || pad.left_trigger != shim.last_log.left_trigger
        || pad.right_trigger != shim.last_log.right_trigger
        || moved;
    if !changed && t.wrapping_sub(shim.last_log_at) < 2000 {
        return;
    }
    shim.last_log = *pad;
    shim.last_log_at = t;
    let Some(dir) = exe_dir() else { return };
    let path = dir.join("pad.log");
    let fresh = !path.exists();
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        if fresh {
            let _ = writeln!(f, "# t slot buttons lt rt lx ly rx ry | raw x y rx ry z rz");
        }
        let r = pad.raw;
        let _ = writeln!(
            f,
            "t={t} slot={slot} btns=0x{:04x} lt={} rt={} lx={} ly={} rx={} ry={} | raw {} {} {} {} {} {}",
            pad.buttons,
            pad.left_trigger,
            pad.right_trigger,
            pad.lx,
            pad.ly,
            pad.rx,
            pad.ry,
            r[0],
            r[1],
            r[2],
            r[3],
            r[4],
            r[5]
        );
    }
}

#[no_mangle]
pub unsafe extern "system" fn XInputGetState(user: u32, state: *mut XInputState) -> u32 {
    if state.is_null() {
        return ERROR_BAD_ARGUMENTS;
    }
    if let Some(s) = synthetic(user) {
        *state = s;
        return ERROR_SUCCESS;
    }
    match real_api().as_ref().and_then(|r| r.get_state) {
        Some(f) => f(user, state),
        None => ERROR_DEVICE_NOT_CONNECTED,
    }
}

#[no_mangle]
pub unsafe extern "system" fn XInputSetState(user: u32, vibration: *mut XInputVibration) -> u32 {
    if vibration.is_null() {
        return ERROR_BAD_ARGUMENTS;
    }
    match real_api().as_ref().and_then(|r| r.set_state) {
        Some(f) => {
            let rc = f(user, vibration);
            // A virtual pad has no rumble motors to drive; report success so the game
            // does not treat the pad as failing.
            if rc == ERROR_DEVICE_NOT_CONNECTED && synthetic(user).is_some() {
                ERROR_SUCCESS
            } else {
                rc
            }
        }
        None => ERROR_SUCCESS,
    }
}

#[no_mangle]
pub unsafe extern "system" fn XInputGetCapabilities(
    user: u32,
    flags: u32,
    caps: *mut XInputCapabilities,
) -> u32 {
    if caps.is_null() {
        return ERROR_BAD_ARGUMENTS;
    }
    if synthetic(user).is_some() {
        *caps = XInputCapabilities {
            kind: 1,     // XINPUT_DEVTYPE_GAMEPAD
            sub_type: 1, // XINPUT_DEVSUBTYPE_GAMEPAD
            flags: 0,
            gamepad: XInputGamepad {
                buttons: 0xF3FF,
                left_trigger: 255,
                right_trigger: 255,
                thumb_lx: i16::MAX,
                thumb_ly: i16::MAX,
                thumb_rx: i16::MAX,
                thumb_ry: i16::MAX,
            },
            vibration: XInputVibration::default(),
        };
        return ERROR_SUCCESS;
    }
    match real_api().as_ref().and_then(|r| r.get_caps) {
        Some(f) => f(user, flags, caps),
        None => ERROR_DEVICE_NOT_CONNECTED,
    }
}

#[no_mangle]
pub extern "system" fn XInputEnable(enable: i32) {
    ENABLED.store(enable != 0, Ordering::Relaxed);
    if let Some(f) = real_api().as_ref().and_then(|r| r.enable) {
        unsafe { f(enable) }
    }
}

#[no_mangle]
pub unsafe extern "system" fn XInputGetBatteryInformation(
    user: u32,
    device_type: u8,
    battery: *mut XInputBatteryInformation,
) -> u32 {
    if battery.is_null() {
        return ERROR_BAD_ARGUMENTS;
    }
    if synthetic(user).is_some() {
        *battery = XInputBatteryInformation { battery_type: 3, battery_level: 4 };
        return ERROR_SUCCESS;
    }
    match real_api().as_ref().and_then(|r| r.battery) {
        Some(f) => f(user, device_type, battery),
        None => ERROR_DEVICE_NOT_CONNECTED,
    }
}

/// `XInputGetKeystroke` is not used by this engine, but the export must exist so a
/// loader that asks for it does not fail on this DLL.
#[no_mangle]
pub unsafe extern "system" fn XInputGetKeystroke(user: u32, _reserved: u32, out: *mut c_void) -> u32 {
    if out.is_null() {
        return ERROR_BAD_ARGUMENTS;
    }
    if synthetic(user).is_some() {
        return ERROR_DEVICE_NOT_CONNECTED;
    }
    ERROR_DEVICE_NOT_CONNECTED
}

#[no_mangle]
pub unsafe extern "system" fn XInputGetAudioDeviceIds(
    _user: u32,
    _render: *mut u16,
    _render_len: *mut u32,
    _capture: *mut u16,
    _capture_len: *mut u32,
) -> u32 {
    ERROR_DEVICE_NOT_CONNECTED
}

#[no_mangle]
pub unsafe extern "system" fn XInputGetDSoundAudioDeviceGuids(
    _user: u32,
    _render: *mut c_void,
    _capture: *mut c_void,
) -> u32 {
    ERROR_DEVICE_NOT_CONNECTED
}
