//! Steam P2P transport.
//!
//! Two code paths, chosen by what the loaded `steam_api64.dll` provides:
//!
//! * **Flat API** (SDK >= 1.42, `SteamNetworking006`): the `SteamAPI_ISteamNetworking_*`
//!   entry points. Stable, and what `native/steam_api64.dll` is for.
//! * **Legacy vtable** (the 2013 DLL shipped with the game, `SteamNetworking005`):
//!   the accessors return the interface and the P2P methods sit at vtable 0..6.
//!   Works, but that old build is not reliable for a long-lived process, so it is
//!   only used as a fallback.
//!
//! The local SteamID64 comes from Steam's registry key rather than
//! `ISteamUser::GetSteamID`, because `CSteamID` is returned by value and its ABI is
//! not part of Steam's stable contract.

use std::ffi::{c_char, c_void, CString};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

#[allow(non_snake_case)]
mod k32 {
    use super::*;
    #[link(name = "kernel32")]
    extern "system" {
        pub fn LoadLibraryW(name: *const u16) -> *mut c_void;
        pub fn GetProcAddress(lib: *mut c_void, name: *const c_char) -> *mut c_void;
    }
}

type InitFn = unsafe extern "system" fn() -> i32;
type RunCallbacksFn = unsafe extern "system" fn();
type SendFn = unsafe extern "system" fn(*mut c_void, u64, *const c_void, u32, i32, i32) -> i32;
type AvailFn = unsafe extern "system" fn(*mut c_void, *mut u32, i32) -> i32;
type ReadFn =
    unsafe extern "system" fn(*mut c_void, *mut c_void, u32, *mut u32, *mut u64, i32) -> i32;
type AcceptFn = unsafe extern "system" fn(*mut c_void, u64) -> i32;
type PresenceFn = unsafe extern "system" fn(*mut c_void, *const c_char, *const c_char) -> i32;
type ClearPresenceFn = unsafe extern "system" fn(*mut c_void, *const c_char) -> i32;

/// `ISteamFriends` rich presence. This is what puts "Join Game" next to the host's
/// name in a friend's Steam list: the game advertises `<ip>:<port>` under the key
/// `connect`, and a joiner's client dials whatever is there.
struct Presence {
    iface: *mut c_void,
    set: PresenceFn,
    clear: Option<ClearPresenceFn>,
}

const P2P_UNRELIABLE_NODELAY: i32 = 1;
const P2P_RELIABLE: i32 = 2;
const CHANNEL: i32 = 0;
const MAX_UNRELIABLE: usize = 1200;

pub type PeerId = u64;

/// App id of GasGuzzlers Extreme, used to spot a friend who is already in game.
pub const GAME_APPID: u32 = 243800;

const EFRIEND_IMMEDIATE: i32 = 0x04;

/// `FriendGameInfo_t`. `game_id` is a `CGameID`; the low 24 bits are the app id.
#[repr(C)]
#[derive(Default)]
struct FriendGameInfo {
    game_id: u64,
    game_ip: u32,
    game_port: u16,
    query_port: u16,
    lobby: u64,
}

type FriendCountFn = unsafe extern "system" fn(*mut c_void, i32) -> i32;
type FriendByIndexFn = unsafe extern "system" fn(*mut c_void, i32, i32) -> u64;
type FriendNameFn = unsafe extern "system" fn(*mut c_void, u64) -> *const c_char;
type FriendPlayedFn =
    unsafe extern "system" fn(*mut c_void, u64, *mut FriendGameInfo) -> i32;

/// Friend-list access. Only resolvable on the modern SDK: the 2013 DLL exposes no
/// flat `ISteamFriends_*` entry points.
struct Friends {
    iface: *mut c_void,
    count: FriendCountFn,
    by_index: FriendByIndexFn,
    name: FriendNameFn,
    played: Option<FriendPlayedFn>,
}

#[derive(Clone)]
pub struct Friend {
    pub id: u64,
    pub name: String,
    /// App the friend is running right now, 0 if not in a game.
    pub app: u32,
}

enum Api {
    /// Modern flat exports; no interface pointer needed beyond `iface`.
    Flat { send: SendFn, avail: AvailFn, read: ReadFn, accept: AcceptFn },
    /// Legacy interface accessed through its vtable.
    Vtable { vt: *const usize },
}

type RelayFn = unsafe extern "system" fn(*mut c_void, i32) -> i32;

pub struct Steam {
    api: Api,
    iface: *mut c_void,
    relay: Option<RelayFn>,
    run_callbacks: RunCallbacksFn,
    steam_id: u64,
    friends: Option<Friends>,
    presence: Option<Presence>,
    pub dll: PathBuf,
}

unsafe impl Send for Steam {}
unsafe impl Sync for Steam {}

impl Steam {
    pub fn steam_id(&self) -> u64 {
        self.steam_id
    }

    pub fn backend(&self) -> &'static str {
        match self.api {
            Api::Flat { .. } => "flat (modern SDK)",
            Api::Vtable { .. } => "vtable (2013 SDK)",
        }
    }

    /// Everyone on the local account's friend list, with the app each is running.
    /// `CSteamID` is returned in RAX by this build (verified: the hidden-pointer
    /// convention crashes), so `GetFriendByIndex` is declared as returning `u64`.
    pub fn friends(&self) -> Result<Vec<Friend>, String> {
        let f = self.friends.as_ref().ok_or_else(|| {
            "friend lookup needs the modern SDK (native/steam_api64.dll); \
             pass --peer <steamid64> instead"
                .to_string()
        })?;
        let mut out = Vec::new();
        unsafe {
            let n = (f.count)(f.iface, EFRIEND_IMMEDIATE);
            for i in 0..n {
                let id = (f.by_index)(f.iface, i, EFRIEND_IMMEDIATE);
                if id == 0 {
                    continue;
                }
                let p = (f.name)(f.iface, id);
                let name = if p.is_null() {
                    String::new()
                } else {
                    std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned()
                };
                let mut info = FriendGameInfo::default();
                let app = match f.played {
                    Some(played) if played(f.iface, id, &mut info) != 0 => {
                        (info.game_id & 0xFFFFFF) as u32
                    }
                    _ => 0,
                };
                out.push(Friend { id, name, app });
            }
        }
        Ok(out)
    }

    /// The callback pump is only safe on a modern SDK build. The 2013 DLL shipped
    /// with the game faults inside RunCallbacks.
    pub fn callbacks_safe(&self) -> bool {
        matches!(self.api, Api::Flat { .. })
    }

    fn locate_dll(explicit: Option<&Path>, game_root: &Path) -> Option<PathBuf> {
        let mut cands: Vec<PathBuf> = Vec::new();
        if let Some(p) = explicit {
            cands.push(p.to_path_buf());
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(d) = exe.parent() {
                // Prefer a modern redistributable dropped next to the tool.
                cands.push(d.join("native").join("steam_api64.dll"));
                cands.push(d.join("steam_api64.dll"));
            }
        }
        cands.push(game_root.join("Bin64").join("steam_api64.dll"));
        cands.into_iter().find(|p| p.is_file())
    }

    pub fn init(explicit: Option<&Path>, game_root: &Path) -> Result<Steam, String> {
        let dll = Steam::locate_dll(explicit, game_root).ok_or_else(|| {
            "steam_api64.dll not found (looked in native/, the tool folder and game Bin64)".to_string()
        })?;

        ensure_appid_cwd(game_root);

        unsafe {
            let wide: Vec<u16> = dll.as_os_str().encode_wide().chain(Some(0)).collect();
            let lib = k32::LoadLibraryW(wide.as_ptr());
            if lib.is_null() {
                return Err(format!("LoadLibrary failed for {}", dll.display()));
            }
            let sym = |name: &str| -> *mut c_void {
                let c = CString::new(name).unwrap();
                k32::GetProcAddress(lib, c.as_ptr())
            };
            let trace = std::env::var_os("GGX_TRACE").is_some();

            let p_init = sym("SteamAPI_Init");
            if p_init.is_null() {
                return Err(format!("{} is not the Steamworks API", dll.display()));
            }
            let init: InitFn = std::mem::transmute(p_init);
            if init() == 0 {
                return Err(format!(
                    "SteamAPI_Init failed: is Steam running, and does this account own appid {}?",
                    desired_appid(game_root)
                ));
            }

            // Interface pointer: modern accessor if present, else the legacy one.
            let p_acc = {
                let modern = sym("SteamAPI_SteamNetworking_v006");
                if modern.is_null() { sym("SteamNetworking") } else { modern }
            };
            if p_acc.is_null() {
                return Err("no SteamNetworking accessor in the loaded DLL".into());
            }
            type AccessorFn = unsafe extern "system" fn() -> *mut c_void;
            let accessor: AccessorFn = std::mem::transmute(p_acc);
            let iface = accessor();
            if iface.is_null() {
                return Err("Steam returned a null networking interface".into());
            }

            // Prefer the flat API.
            let api = if let (false, false, false, false) = (
                sym("SteamAPI_ISteamNetworking_SendP2PPacket").is_null(),
                sym("SteamAPI_ISteamNetworking_IsP2PPacketAvailable").is_null(),
                sym("SteamAPI_ISteamNetworking_ReadP2PPacket").is_null(),
                sym("SteamAPI_ISteamNetworking_AcceptP2PSessionWithUser").is_null(),
            ) {
                Api::Flat {
                    send: std::mem::transmute(sym("SteamAPI_ISteamNetworking_SendP2PPacket")),
                    avail: std::mem::transmute(sym("SteamAPI_ISteamNetworking_IsP2PPacketAvailable")),
                    read: std::mem::transmute(sym("SteamAPI_ISteamNetworking_ReadP2PPacket")),
                    accept: std::mem::transmute(sym("SteamAPI_ISteamNetworking_AcceptP2PSessionWithUser")),
                }
            } else {
                Api::Vtable { vt: *(iface as *const *const usize) }
            };

            if trace {
                eprintln!(
                    "[steam] loaded {} ({})",
                    dll.display(),
                    match api {
                        Api::Flat { .. } => "flat",
                        Api::Vtable { .. } => "vtable",
                    }
                );
            }

            let p_cb = sym("SteamAPI_RunCallbacks");
            let run_callbacks: RunCallbacksFn =
                if p_cb.is_null() { noop_cb } else { std::mem::transmute(p_cb) };

            let relay: Option<RelayFn> = match api {
                Api::Flat { .. } => {
                    let p = sym("SteamAPI_ISteamNetworking_AllowP2PPacketRelay");
                    if p.is_null() { None } else { Some(std::mem::transmute(p)) }
                }
                Api::Vtable { vt } => Some(std::mem::transmute(*vt.add(6))),
            };

            let friends = {
                let p_acc = [
                    "SteamAPI_SteamFriends_v018",
                    "SteamAPI_SteamFriends_v017",
                    "SteamFriends",
                ]
                .iter()
                .map(|n| sym(n))
                .find(|p| !p.is_null());
                let p_count = sym("SteamAPI_ISteamFriends_GetFriendCount");
                let p_by = sym("SteamAPI_ISteamFriends_GetFriendByIndex");
                let p_name = sym("SteamAPI_ISteamFriends_GetFriendPersonaName");
                let p_played = sym("SteamAPI_ISteamFriends_GetFriendGamePlayed");
                match p_acc {
                    Some(acc) if !p_count.is_null() && !p_by.is_null() && !p_name.is_null() => {
                        type AccessorFn = unsafe extern "system" fn() -> *mut c_void;
                        let a: AccessorFn = std::mem::transmute(acc);
                        let fi = a();
                        if fi.is_null() {
                            None
                        } else {
                            Some(Friends {
                                iface: fi,
                                count: std::mem::transmute(p_count),
                                by_index: std::mem::transmute(p_by),
                                name: std::mem::transmute(p_name),
                                played: if p_played.is_null() {
                                    None
                                } else {
                                    Some(std::mem::transmute(p_played))
                                },
                            })
                        }
                    }
                    _ => None,
                }
            };

            // Rich presence lives on ISteamFriends too, but does not depend on the
            // friend-list entry points, so it is resolved separately.
            let presence = {
                let p_acc = ["SteamAPI_SteamFriends_v018", "SteamAPI_SteamFriends_v017"]
                    .iter()
                    .map(|n| sym(n))
                    .find(|p| !p.is_null());
                let p_set = sym("SteamAPI_ISteamFriends_SetRichPresence");
                let p_clear = sym("SteamAPI_ISteamFriends_ClearRichPresence");
                match p_acc {
                    Some(acc) if !p_set.is_null() => {
                        type AccessorFn = unsafe extern "system" fn() -> *mut c_void;
                        let a: AccessorFn = std::mem::transmute(acc);
                        let fi = a();
                        if fi.is_null() {
                            None
                        } else {
                            Some(Presence {
                                iface: fi,
                                set: std::mem::transmute(p_set),
                                clear: if p_clear.is_null() {
                                    None
                                } else {
                                    Some(std::mem::transmute(p_clear))
                                },
                            })
                        }
                    }
                    _ => None,
                }
            };

            let steam_id = local_steam_id64().unwrap_or(0);
            let s = Steam { api, iface, relay, run_callbacks, steam_id, friends, presence, dll };

            // Allow Valve's relay network so symmetric-NAT pairs still connect.
            if let Some(f) = s.relay {
                f(s.iface, 1);
            }
            Ok(s)
        }
    }

    pub fn callbacks(&self) {
        unsafe { (self.run_callbacks)() }
    }

    /// Publish what the "Join Game" button should dial. Steam keeps the value for
    /// the account, so this works while the game itself is untouched and unaware.
    pub fn set_presence(&self, key: &str, value: &str) -> Result<(), String> {
        let p = self.presence.as_ref().ok_or_else(|| {
            "rich presence needs the modern SDK (native/steam_api64.dll)".to_string()
        })?;
        let k = CString::new(key).map_err(|_| "key contains a NUL".to_string())?;
        let v = CString::new(value).map_err(|_| "value contains a NUL".to_string())?;
        let ok = unsafe { (p.set)(p.iface, k.as_ptr(), v.as_ptr()) };
        if ok == 0 {
            return Err("Steam rejected SetRichPresence".into());
        }
        Ok(())
    }

    pub fn clear_presence(&self, key: &str) -> Result<(), String> {
        let p = self.presence.as_ref().ok_or_else(|| {
            "rich presence needs the modern SDK (native/steam_api64.dll)".to_string()
        })?;
        let k = CString::new(key).map_err(|_| "key contains a NUL".to_string())?;
        match p.clear {
            Some(f) => {
                unsafe { (f)(p.iface, k.as_ptr()) };
                Ok(())
            }
            None => Err("this SDK has no ClearRichPresence".into()),
        }
    }

    /// Pre-authorise a peer's session. Legacy P2P normally learns about pending
    /// sessions through `P2PSessionRequest_t`; accepting by id avoids depending on
    /// the callback pump. Idempotent.
    pub fn accept(&self, peer: PeerId) {
        unsafe {
            match self.api {
                Api::Flat { accept, .. } => {
                    accept(self.iface, peer);
                }
                Api::Vtable { vt } => {
                    let f: AcceptFn = std::mem::transmute(*vt.add(3));
                    f(self.iface, peer);
                }
            }
        }
    }

    pub fn send(&self, peer: PeerId, data: &[u8]) -> Result<(), String> {
        let mode = if data.len() <= MAX_UNRELIABLE { P2P_UNRELIABLE_NODELAY } else { P2P_RELIABLE };
        self.accept(peer);
        unsafe {
            let ok = match self.api {
                Api::Flat { send, .. } => {
                    send(self.iface, peer, data.as_ptr() as *const c_void, data.len() as u32, mode, CHANNEL)
                }
                Api::Vtable { vt } => {
                    let f: SendFn = std::mem::transmute(*vt.add(0));
                    f(self.iface, peer, data.as_ptr() as *const c_void, data.len() as u32, mode, CHANNEL)
                }
            };
            if ok == 0 {
                return Err("SendP2PPacket failed (peer offline, or P2P not enabled for this app)".into());
            }
        }
        Ok(())
    }

    pub fn poll(&self) -> Option<(PeerId, Vec<u8>)> {
        unsafe {
            let (avail, read): (AvailFn, ReadFn) = match self.api {
                Api::Flat { avail, read, .. } => (avail, read),
                Api::Vtable { vt } => (
                    std::mem::transmute(*vt.add(1)),
                    std::mem::transmute(*vt.add(2)),
                ),
            };
            let mut size: u32 = 0;
            if avail(self.iface, &mut size, CHANNEL) == 0 || size == 0 {
                return None;
            }
            let mut buf = vec![0u8; size as usize];
            let mut n: u32 = 0;
            let mut remote: u64 = 0;
            if read(self.iface, buf.as_mut_ptr() as *mut c_void, size, &mut n, &mut remote, CHANNEL) == 0 {
                return None;
            }
            buf.truncate(n as usize);
            self.accept(remote);
            Some((remote, buf))
        }
    }

    /// One send to ourselves: proves the entry points and the ABI without needing
    /// a second account. Steam does not loop it back, so no reply is expected.
    pub fn probe(&self) -> String {
        if self.steam_id == 0 {
            return "no SteamID64 available; cannot probe P2P".to_string();
        }
        match self.send(self.steam_id, b"ggxnet-probe") {
            Ok(()) => format!("P2P send path OK via {}", self.backend()),
            Err(e) => format!("SendP2PPacket rejected: {e}"),
        }
    }
}

unsafe extern "system" fn noop_cb() {}

/// Steam's own record of the logged-in account, as a SteamID64.
/// HKCU\Software\Valve\Steam\ActiveProcess\ActiveUser is the 32-bit account id.
/// Reads the registry only, so it is safe to call without initialising the API.
pub fn local_steam_id64() -> Option<u64> {
    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(
            hkey: isize,
            subkey: *const u16,
            value: *const u16,
            flags: u32,
            ty: *mut u32,
            data: *mut c_void,
            size: *mut u32,
        ) -> i32;
    }

    let sub: Vec<u16> = "Software\\Valve\\Steam\\ActiveProcess\0".encode_utf16().collect();
    let val: Vec<u16> = "ActiveUser\0".encode_utf16().collect();
    let mut account: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let rc = unsafe {
        RegGetValueW(
            0x8000_0001u32 as isize, // HKEY_CURRENT_USER
            sub.as_ptr(),
            val.as_ptr(),
            0x0000_0010, // RRF_RT_REG_DWORD
            std::ptr::null_mut(),
            &mut account as *mut u32 as *mut c_void,
            &mut size,
        )
    };
    if rc != 0 || account == 0 {
        return None;
    }
    Some(76_561_197_960_265_728 + account as u64)
}

/// The appid wanted by the game (243800) unless a file says otherwise.
fn desired_appid(game_root: &Path) -> String {
    std::fs::read_to_string(game_root.join("Bin64").join("steam_appid.txt"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "243800".to_string())
}

/// Put `steam_appid.txt` in the working directory, which is where Steam API init
/// looks for it when the process was not launched by the Steam client.
fn ensure_appid_cwd(game_root: &Path) {
    let cwd_file = Path::new("steam_appid.txt");
    if cwd_file.is_file() {
        return;
    }
    let id = desired_appid(game_root);
    let _ = std::fs::write(cwd_file, format!("{id}\n"));
}
