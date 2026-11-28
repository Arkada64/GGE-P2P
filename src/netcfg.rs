//! Reading and writing the dedicated server config (`Bin64/GGDedicatedServer.xml`).
//!
//! The game keeps every server rule in the `Network` VarSet of that file, so the
//! panel is really just a typed editor for this block. Everything outside the block
//! (rendering, engine, user settings, comments, ordering) is preserved byte for byte.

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

/// Free-for-all versus team play is *not* one of these: the dedicated server's registered
/// settings (checked against `GasGuzzlersPlugin`) have no such variable, so it is session
/// state the in-game "game type" vote toggles. A config file can never set it.
pub const GAME_TYPE_NOTE: &str =
    "Team play and free for all are not stored in this file. The server picks one per session \
     and only the in-game vote changes it, so it has to be voted once after the server starts.";

pub const VOTE_FIELDS: &[Field] = &[
    Field { name: "VoteFlagKickPlayer", label: "Kick player", kind: Kind::Check, help: "" },
    Field { name: "VoteFlagChangeTrack", label: "Change track", kind: Kind::Check, help: "" },
    Field { name: "VoteFlagChangeRaceType", label: "Change race type", kind: Kind::Check, help: "" },
    Field { name: "VoteFlagRestartTournament", label: "Restart tournament", kind: Kind::Check, help: "" },
    Field { name: "VoteFlagChangeRubberBanding", label: "Change rubber banding", kind: Kind::Check, help: "" },
    Field { name: "VoteFlagChangeRespawn", label: "Change respawn", kind: Kind::Check, help: "" },
    Field { name: "VoteFlagChangeGameplayType", label: "Change gameplay type", kind: Kind::Check, help: "" },
    Field { name: "VoteFlagChangeFriendlyFire", label: "Change friendly fire", kind: Kind::Check, help: "" },
    Field { name: "VoteFlagAddBot", label: "Add bot", kind: Kind::Check, help: "" },
    Field { name: "VoteFlagRemoveBot", label: "Remove bot", kind: Kind::Check, help: "" },
    Field { name: "VoteFlagChangeBotDifficulty", label: "Change bot difficulty", kind: Kind::Check, help: "" },
    Field { name: "VoteFlagChangeLapsCount", label: "Change laps", kind: Kind::Check, help: "" },
    Field { name: "VoteFlagChangeTeamCarPaint", label: "Change team paint", kind: Kind::Check, help: "" },
    Field { name: "VoteFlagChangeTeamVoiceChat", label: "Change voice chat", kind: Kind::Check, help: "" },
    Field { name: "VoteFlagChangeGameType", label: "Change game type", kind: Kind::Check, help: "" },
    Field { name: "VoteFlagRetireRace", label: "Retire race", kind: Kind::Check, help: "" },
    Field { name: "VoteFlagAddAllBots", label: "Fill with bots", kind: Kind::Check, help: "" },
    Field { name: "VoteFlagRemoveAllBots", label: "Remove all bots", kind: Kind::Check, help: "" },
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
/// folder, then a short walk up from the exe.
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
pub fn user_config_path() -> Option<PathBuf> {
    let mut p = PathBuf::from(std::env::var_os("USERPROFILE")?);
    p.push("Documents");
    p.push("Gamepires");
    p.push("GasGuzzlersExtreme");
    p.push("GGDedicatedServer.xml");
    Some(p)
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

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Rewrite values in place. Unknown vars are untouched; missing ones are appended,
/// typed like the shipped template rather than always as a string, so the engine's
/// typed config reader accepts them.
pub fn write_network_vars(
    text: &str,
    updates: &BTreeMap<String, String>,
    types: &BTreeMap<String, String>,
) -> String {
    let Some((start, end)) = network_block(text) else {
        return text.to_string();
    };
    let mut out = String::with_capacity(text.len() + 512);
    out.push_str(&text[..start]);

    let block = &text[start..end];
    let mut consumed: Vec<String> = Vec::new();
    let mut i = 0usize;
    let mut cursor = 0usize;
    while let Some(off) = block[i..].find("<Var") {
        let abs = i + off;
        let Some(close) = block[abs..].find("/>") else { break };
        let tag_end = abs + close + 2;
        let tag = &block[abs..tag_end];
        if let (Some(n), Some(_t)) = (attr(tag, "name"), attr(tag, "type")) {
            if let Some(newv) = updates.get(&n) {
                consumed.push(n.clone());
                out.push_str(&block[cursor..abs]);
                out.push_str(&retag(tag, newv));
                cursor = tag_end;
            }
        }
        i = tag_end;
    }
    out.push_str(&block[cursor..]);

    // Append anything that did not exist yet, matching the block's indentation.
    let missing: Vec<(&String, &String)> =
        updates.iter().filter(|(k, _)| !consumed.iter().any(|c| c == *k)).collect();
    if !missing.is_empty() {
        let indent = line_indent(text, start);
        let mut extra = String::new();
        for (k, v) in missing {
            let ty = types.get(k).map(|s| s.as_str()).unwrap_or("String");
            extra.push_str(&format!(
                "{}<Var\r\n{}\tname=\"{}\"\r\n{}\ttype=\"{}\"\r\n{}\tvalue=\"{}\" />\r\n",
                indent, indent, k, indent, ty, indent, escape(v)
            ));
        }
        out.push_str(&extra);
    }
    out.push_str(&text[end..]);
    out
}

fn retag(tag: &str, value: &str) -> String {
    let Some(vpos) = tag.find("value=\"") else {
        return tag.to_string();
    };
    let vstart = vpos + 7;
    let Some(vend_rel) = tag[vstart..].find('"') else {
        return tag.to_string();
    };
    let vend = vstart + vend_rel;
    format!("{}{}{}", &tag[..vstart], escape(value), &tag[vend..])
}

fn line_indent(text: &str, pos: usize) -> String {
    let line_start = text[..pos].rfind('\n').map(|i| i + 1).unwrap_or(0);
    text[line_start..pos]
        .chars()
        .take_while(|c| *c == '\t' || *c == ' ')
        .collect()
}

pub fn read_config(root: &Path) -> Result<(String, Vars), String> {
    let p = config_path(root);
    let text = std::fs::read_to_string(&p)
        .map_err(|e| format!("cannot read {}: {e}", p.display()))?;
    let vars = read_network_vars(&text);
    Ok((text, vars))
}

/// Where the panel shows the settings it is editing. The path matters: a second
/// dedicated-server config exists next to the exe and is never read at runtime.
pub fn config_label(root: &Path) -> String {
    let p = config_path(root);
    match p.strip_prefix(std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default()) {
        Ok(rel) => rel.display().to_string(),
        Err(_) => p.display().to_string(),
    }
}

pub fn save_config(root: &Path, updates: &BTreeMap<String, String>) -> Result<PathBuf, String> {
    let p = config_path(root);
    let text = std::fs::read_to_string(&p).map_err(|e| format!("cannot read {}: {e}", p.display()))?;
    let bak = p.with_extension("xml.orig");
    if !bak.exists() {
        std::fs::write(&bak, &text).map_err(|e| format!("cannot write backup: {e}"))?;
    }
    // The shipped template names every stock rule with its type, which is what a var
    // missing from the user's file is appended as.
    let template = std::fs::read_to_string(template_path(root)).unwrap_or_default();
    let types: BTreeMap<String, String> = read_network_vars(&template)
        .into_iter()
        .map(|(name, (ty, _))| (name, ty))
        .collect();
    let new = write_network_vars(&text, updates, &types);
    std::fs::write(&p, new).map_err(|e| format!("cannot write {}: {e}", p.display()))?;
    Ok(p)
}

/// The dedicated server writes its HTML console log beside its config; that log names
/// the file it loaded and any variable it rejected.
pub fn server_log_path() -> Option<PathBuf> {
    let mut p = user_config_path()?;
    p.set_extension("htm");
    Some(p)
}

pub fn server_log_label() -> String {
    server_log_path()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "the dedicated server log".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = "<Config>\r\n    <VarSet\r\n        name=\"Network\">\r\n        <Var\r\n            name=\"NumberOfLaps\"\r\n            type=\"Int\"\r\n            value=\"5\" />\r\n    </VarSet>\r\n</Config>\r\n";

    #[test]
    fn rewrites_in_place_and_keeps_the_type() {
        let mut updates = BTreeMap::new();
        updates.insert("NumberOfLaps".to_string(), "2".to_string());
        let out = write_network_vars(DOC, &updates, &BTreeMap::new());
        assert!(out.contains("value=\"2\""));
        assert!(out.contains("type=\"Int\""));
        assert!(out.contains("name=\"Network\""));
        assert_eq!(out.matches("name=\"NumberOfLaps\"").count(), 1);
    }

    #[test]
    fn appended_var_takes_the_template_type() {
        let mut updates = BTreeMap::new();
        updates.insert("AIDifficulty".to_string(), "4".to_string());
        let mut types = BTreeMap::new();
        types.insert("AIDifficulty".to_string(), "Int".to_string());
        let out = write_network_vars(DOC, &updates, &types);
        assert!(out.contains("type=\"Int\""));
        // Inside the Network block, not after it.
        assert!(out.find("AIDifficulty").unwrap() < out.find("</VarSet>").unwrap());
    }

    #[test]
    fn escaped_values_read_back_unchanged() {
        let mut updates = BTreeMap::new();
        updates.insert("ServerName".to_string(), "A & B <x>".to_string());
        let out = write_network_vars(DOC, &updates, &BTreeMap::new());
        let vars = read_network_vars(&out);
        assert_eq!(vars.get("ServerName").map(|(_, v)| v.as_str()), Some("A & B <x>"));
    }
}
