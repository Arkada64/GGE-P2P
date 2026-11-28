//! Reading the dedicated server config (`GGDedicatedServer.xml`).
//!
//! Rules are set in the game's own launcher; this module only reads them back, to list
//! them (`ggxnet vars`) and to find the port the server was told to use.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Text,
    Number,
    Check,
    /// Stored inverted: the switch is on when the config value is 0. The stock
    /// dedicated server only has `DoNotUse...DLC`, so presenting them as "use this
    /// DLC" keeps the panel honest without inventing a variable the engine ignores.
    CheckOff,
    Choice(&'static [(&'static str, &'static str)]),
}

pub struct Field {
    pub name: &'static str,
    pub label: &'static str,
    pub kind: Kind,
    pub help: &'static str,
}

pub struct Group {
    pub title: &'static str,
    pub blurb: &'static str,
    pub fields: &'static [Field],
}

/// What a rule expects, for the `vars` listing.
pub fn kind_note(kind: Kind) -> &'static str {
    match kind {
        Kind::Text => "text",
        Kind::Number => "number",
        Kind::Check | Kind::CheckOff => "on/off",
        Kind::Choice(_) => "choice",
    }
}

const LAPS: &[(&str, &str)] = &[
    ("1", "1"), ("2", "2"), ("3", "3"), ("5", "5"), ("10", "10"), ("20", "20"), ("50", "50"),
];
const RUBBER: &[(&str, &str)] = &[("0", "Off"), ("1", "Semi-arcade"), ("2", "Arcade")];
const DIFFICULTY: &[(&str, &str)] = &[
    ("0", "0"), ("1", "1"), ("2", "2"), ("3", "3 (default)"), ("4", "4"), ("5", "5"),
];
const GAMEPLAY: &[(&str, &str)] = &[
    ("0", "0"), ("1", "1 (default)"), ("2", "2"), ("3", "3"), ("4", "4"), ("5", "5"),
];
const PAINT: &[(&str, &str)] = &[("0", "0 (default)"), ("1", "1"), ("2", "2")];
const VOICE: &[(&str, &str)] = &[("0", "0"), ("1", "1 (default)")];
const BOTCOUNT: &[(&str, &str)] = &[
    ("0", "0"), ("1", "1"), ("2", "2"), ("3", "3"), ("4", "4"), ("5", "5"), ("6", "6"), ("7", "7"),
];

pub const GROUPS: &[Group] = &[
    Group {
        title: "Server identity",
        blurb: "How the server appears and greets players.",
        fields: &[
            Field { name: "ServerName", label: "Server name", kind: Kind::Text, help: "" },
            Field { name: "ServerPassword", label: "Password (blank = open)", kind: Kind::Text, help: "" },
            Field { name: "WelcomeMessages", label: "Welcome message", kind: Kind::Text, help: "Shown when a player joins." },
            Field { name: "ServerMessages", label: "Broadcast messages", kind: Kind::Text, help: "Separated by ';'." },
            Field { name: "ServerMessageRate", label: "Broadcast interval (s)", kind: Kind::Number, help: "0 disables rotation." },
        ],
    },
    Group {
        title: "Listening and reachability",
        blurb: "The transport settings the launcher and tunnel care about.",
        fields: &[
            Field { name: "DedicatedServerPort", label: "Game port (UDP)", kind: Kind::Number, help: "3555 by default. The tunnel forwards to this." },
            Field { name: "ReportToMasterServer", label: "Register with master server", kind: Kind::Check, help: "Leave OFF: the original master is gone; the tunnel replaces it." },
            Field { name: "MasterServerHost", label: "Master server host", kind: Kind::Text, help: "Unused when registration is off." },
            Field { name: "MasterServerPort", label: "Master server port", kind: Kind::Number, help: "" },
            Field { name: "ReportToMasterServerRate", label: "Registration rate (s)", kind: Kind::Number, help: "" },
            Field { name: "ServerSendDataRate", label: "Server send rate (s)", kind: Kind::Number, help: "0.04 = 25 Hz. Lower is smoother but heavier." },
            Field { name: "PlayerTimeout", label: "Player timeout (s)", kind: Kind::Number, help: "Raise it a little for P2P links." },
            Field { name: "SynchronizeCarParts", label: "Synchronise car parts", kind: Kind::Check, help: "Visual damage sync." },
            Field { name: "SendGeometryDamage", label: "Send geometry damage", kind: Kind::Check, help: "" },
        ],
    },
    Group {
        title: "Match rules",
        blurb: "Game mode, laps and mode-specific win conditions.",
        fields: &[
            Field { name: "GameplayType", label: "Gameplay type", kind: Kind::Choice(GAMEPLAY), help: "Number from the game's own mode list, the same one the in-game vote shows." },
            Field { name: "NumberOfLaps", label: "Laps", kind: Kind::Choice(LAPS), help: "" },
            Field { name: "UseRandomMap", label: "Random map", kind: Kind::Check, help: "" },
            Field { name: "UseRandomRaceType", label: "Random race type", kind: Kind::Check, help: "" },
            Field { name: "ArcadeMode", label: "Arcade mode", kind: Kind::Check, help: "" },
            Field { name: "UseRespawn", label: "Respawn in battle race", kind: Kind::Check, help: "" },
            Field { name: "FriendlyFireEnabled", label: "Friendly fire", kind: Kind::Check, help: "Team modes only." },
            Field { name: "RubberBandingType", label: "Rubber banding", kind: Kind::Choice(RUBBER), help: "" },
            Field { name: "FinishRaceTimeout", label: "Finish timeout (s)", kind: Kind::Number, help: "Grace period after the winner crosses the line." },
            Field { name: "FlagsRespawnDuration", label: "Flag respawn (s)", kind: Kind::Number, help: "Capture the flag." },
            Field { name: "TeamCarPaintType", label: "Team car paint", kind: Kind::Choice(PAINT), help: "" },
            Field { name: "TeamVoiceChatType", label: "Team voice chat", kind: Kind::Choice(VOICE), help: "" },
        ],
    },
    Group {
        title: "Win conditions",
        blurb: "Per-mode limits. Only the active mode's values are used.",
        fields: &[
            Field { name: "DeathmatchMaxKillsCount", label: "Deathmatch kills", kind: Kind::Number, help: "" },
            Field { name: "DeathmatchMaxRaceTime", label: "Deathmatch time (s)", kind: Kind::Number, help: "" },
            Field { name: "TeamDeathmatchMaxKillsCount", label: "Team deathmatch kills", kind: Kind::Number, help: "" },
            Field { name: "CaptureTheFlagMaxTouchdownsCount", label: "CTF touchdowns", kind: Kind::Number, help: "" },
            Field { name: "CaptureTheFlagMaxRaceTime", label: "CTF time (s)", kind: Kind::Number, help: "" },
            Field { name: "BlackFlagMaxFlagScore", label: "Black flag score", kind: Kind::Number, help: "" },
            Field { name: "BlackFlagMaxRaceTime", label: "Black flag time (s)", kind: Kind::Number, help: "" },
        ],
    },
    Group {
        title: "Bots",
        blurb: "Bots are server-side only, which is why the in-game lobby cannot host them alone.",
        fields: &[
            Field { name: "AIPlayerCount", label: "Bots to spawn", kind: Kind::Choice(BOTCOUNT), help: "" },
            Field { name: "AIDifficulty", label: "Bot difficulty", kind: Kind::Choice(DIFFICULTY), help: "" },
        ],
    },
    Group {
        title: "DLC content",
        blurb: "The server's own switches. On = the DLC's cars, tracks and modes are used; off = vanilla. The server drops anyone who does not own a DLC it is using, so leave off anything not everyone has.",
        fields: &[
            Field { name: "DoNotUseFMFDLC", label: "Full Metal Frenzy content", kind: Kind::CheckOff, help: "Stored as DoNotUseFMFDLC, inverted so on means in use." },
            Field { name: "DoNotUseFMZDLC", label: "Full Metal Zombie content", kind: Kind::CheckOff, help: "Stored as DoNotUseFMZDLC, inverted so on means in use." },
        ],
    },
    Group {
        title: "Admin and bans",
        blurb: "Newline or ';' separated Steam IDs.",
        fields: &[
            Field { name: "UserAdminList", label: "Admins", kind: Kind::Text, help: "" },
            Field { name: "UserBanList", label: "Banned players", kind: Kind::Text, help: "" },
        ],
    },
];

/// True if `p` looks like a GasGuzzlers Extreme install.
pub fn is_game_root(p: &Path) -> bool {
    p.join("Bin64").join("GGDedicatedServer.exe").is_file()
}

/// Where the remembered game folder lives: next to the tool, so the tool can sit
/// anywhere and still find the install.
pub fn root_file() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    Some(exe.parent()?.join("root.txt"))
}

pub fn saved_root() -> Option<PathBuf> {
    let f = root_file()?;
    let text = std::fs::read_to_string(f).ok()?;
    let p = PathBuf::from(text.trim());
    if is_game_root(&p) {
        Some(p)
    } else {
        None
    }
}

/// Remember an install so no future run needs `--root` or a special working directory.
pub fn save_root(p: &Path) -> Result<PathBuf, String> {
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir().map_err(|e| e.to_string())?.join(p)
    };
    if !is_game_root(&abs) {
        return Err(format!(
            "{} does not look like GasGuzzlers Extreme (no Bin64/GGDedicatedServer.exe)",
            abs.display()
        ));
    }
    let file = root_file().ok_or("cannot work out where this exe lives")?;
    std::fs::write(&file, format!("{}\n", abs.display()))
        .map_err(|e| format!("cannot write {}: {e}", file.display()))?;
    Ok(abs)
}

/// Locate the game: explicit flag, then the working directory, then the remembered
/// folder, then Steam's own library list, then a short walk up from the exe.
pub fn find_game_root(explicit: Option<PathBuf>) -> Result<PathBuf, String> {
    if let Some(p) = explicit {
        return Ok(p);
    }
    if Path::new("Bin64/GGDedicatedServer.exe").is_file() {
        return Ok(std::env::current_dir().unwrap());
    }
    if let Some(p) = saved_root() {
        return Ok(p);
    }
    if let Some(p) = steam_game_root() {
        return Ok(p);
    }
    let mut dir = std::env::current_exe().map_err(|e| e.to_string())?;
    for _ in 0..4 {
        dir.pop();
        if is_game_root(&dir) {
            return Ok(dir);
        }
    }
    Err("could not find the game folder (Bin64/GGDedicatedServer.exe).\n       \
          Run: ggxnet root \"C:\\path\\to\\GasGuzzlersExtreme\""
        .into())
}

/// The install as Steam knows it. Nobody should have to paste a path when Steam already
/// has one: ask the registry where Steam lives, then read every library it uses.
pub fn steam_game_root() -> Option<PathBuf> {
    let steam = steam_install_path()?;
    let mut libraries = vec![steam.clone()];
    let vdf = steam.join("steamapps").join("libraryfolders.vdf");
    if let Ok(text) = std::fs::read_to_string(&vdf) {
        libraries.extend(vdf_library_paths(&text));
    }

    for lib in &libraries {
        let common = lib.join("steamapps").join("common");
        if is_game_root(&common.join("GasGuzzlersExtreme")) {
            return Some(common.join("GasGuzzlersExtreme"));
        }
        // Whatever the folder ended up being called, the dedicated server is the tell.
        let Ok(entries) = std::fs::read_dir(&common) else { continue };
        for entry in entries.flatten() {
            let p = entry.path();
            if is_game_root(&p) {
                return Some(p);
            }
        }
    }
    None
}

/// `InstallPath` from `HKCU\Software\Valve\Steam`, then the 32-bit machine hive, then the
/// two default locations. Steam is 32-bit, so the WOW6432Node one is the usual answer.
fn steam_install_path() -> Option<PathBuf> {
    const HKCU: isize = 0x8000_0001u32 as isize;
    const HKLM: isize = 0x8000_0002u32 as isize;
    for (hive, sub) in [
        (HKCU, "Software\\Valve\\Steam"),
        (HKLM, "SOFTWARE\\WOW6432Node\\Valve\\Steam"),
        (HKLM, "SOFTWARE\\Valve\\Steam"),
    ] {
        if let Some(p) = reg_string(hive, sub, "InstallPath") {
            let p = PathBuf::from(p);
            if p.is_dir() {
                return Some(p);
            }
        }
    }
    for var in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(dir) = std::env::var_os(var) {
            let p = PathBuf::from(dir).join("Steam");
            if p.is_dir() {
                return Some(p);
            }
        }
    }
    None
}

fn reg_string(hive: isize, subkey: &str, value: &str) -> Option<String> {
    use std::ffi::c_void;

    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(
            hive: isize,
            subkey: *const u16,
            value: *const u16,
            flags: u32,
            kind: *mut u32,
            data: *mut c_void,
            size: *mut u32,
        ) -> i32;
    }

    const RRF_RT_REG_SZ: u32 = 0x0000_0002;
    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let sub = wide(subkey);
    let name = wide(value);
    unsafe {
        let mut size = 0u32;
        let rc = RegGetValueW(
            hive,
            sub.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut size,
        );
        if rc != 0 || size == 0 {
            return None;
        }
        let mut buf = vec![0u16; (size as usize + 1) / 2];
        let rc = RegGetValueW(
            hive,
            sub.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut c_void,
            &mut size,
        );
        if rc != 0 {
            return None;
        }
        let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..end]))
    }
}

/// Library roots from `libraryfolders.vdf`: `"path"  "D:\\\\SteamLibrary"` in current
/// Steam, `"1"  "D:\\\\SteamLibrary"` in the old format.
fn vdf_library_paths(text: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for line in text.lines() {
        let quoted: Vec<&str> = line.split('"').skip(1).step_by(2).collect();
        if quoted.len() < 2 {
            continue;
        }
        let value = quoted[1];
        if !value.contains(":") {
            continue;
        }
        out.push(PathBuf::from(value.replace("\\\\", "\\")));
    }
    out
}

/// The engine keeps its live config in the user's Documents folder and loads *that*
/// one at startup - its own log says `Loading config file: ...Documents\Gamepires\
/// GasGuzzlersExtreme\GGDedicatedServer.xml`. The copy in `Bin64` is only the shipped
/// template, read once to seed the user file. Editing the template changes nothing,
/// which is why settings could look ignored.
pub fn config_path(root: &Path) -> PathBuf {
    match user_config_path() {
        Some(p) if p.is_file() => p,
        _ => template_path(root),
    }
}

pub fn template_path(root: &Path) -> PathBuf {
    root.join("Bin64").join("GGDedicatedServer.xml")
}

/// `%USERPROFILE%\Documents\Gamepires\GasGuzzlersExtreme\GGDedicatedServer.xml`
/// The config the server was last told to use. The launcher writes numbered ones
/// (`GGDedicatedServer2.xml`) and leaves the old files alone, so the newest wins.
pub fn user_config_path() -> Option<PathBuf> {
    let mut dir = PathBuf::from(std::env::var_os("USERPROFILE")?);
    dir.push("Documents");
    dir.push("Gamepires");
    dir.push("GasGuzzlersExtreme");
    let default = dir.join("GGDedicatedServer.xml");

    let mut newest: Option<(std::time::SystemTime, PathBuf)> = None;
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !name.starts_with("GGDedicatedServer")
                || name.starts_with("GGDedicatedServerLauncher")
                || !name.ends_with(".xml")
            {
                continue;
            }
            let Some(time) = entry.metadata().ok().and_then(|m| m.modified().ok()) else {
                continue;
            };
            if newest.as_ref().map(|(best, _)| time > *best).unwrap_or(true) {
                newest = Some((time, p));
            }
        }
    }
    Some(newest.map(|(_, p)| p).unwrap_or(default))
}

pub type Vars = BTreeMap<String, (String, String)>; // name -> (type, value)

/// Extract every `<Var>` inside the `Network` VarSet.
pub fn read_network_vars(text: &str) -> Vars {
    let mut out = Vars::new();
    let Some((start, end)) = network_block(text) else {
        return out;
    };
    let mut i = start;
    while let Some(off) = text[i..end].find("<Var") {
        let abs = i + off;
        let Some(close) = text[abs..].find("/>") else { break };
        let tag = &text[abs..abs + close + 2];
        let name = attr(tag, "name");
        let ty = attr(tag, "type");
        let val = attr(tag, "value");
        if let (Some(n), Some(t), Some(v)) = (name, ty, val) {
            out.insert(n, (t, unescape(&v)));
        }
        i = abs + close + 2;
        if i >= end {
            break;
        }
    }
    out
}

fn network_block(text: &str) -> Option<(usize, usize)> {
    let mut from = 0;
    while let Some(off) = text[from..].find("<VarSet") {
        let abs = from + off;
        let gt = text[abs..].find('>')? + abs;
        let head = &text[abs..gt];
        if attr(head, "name").as_deref() == Some("Network") {
            let close = text[gt..].find("</VarSet>")? + gt;
            return Some((gt + 1, close));
        }
        from = gt + 1;
    }
    None
}

fn attr(tag: &str, key: &str) -> Option<String> {
    let pat = format!("{}=\"", key);
    let i = tag.find(&pat)? + pat.len();
    let j = tag[i..].find('"')? + i;
    Some(tag[i..j].to_string())
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

pub fn read_config(root: &Path) -> Result<(String, Vars), String> {
    let p = config_path(root);
    let text = std::fs::read_to_string(&p)
        .map_err(|e| format!("cannot read {}: {e}", p.display()))?;
    let vars = read_network_vars(&text);
    Ok((text, vars))
}
