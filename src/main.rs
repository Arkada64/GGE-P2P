//! GGXNet - GasGuzzlers Extreme: host through the game's own launcher, join over Steam.
//!
//!   ggxnet                                    no arguments: the double-click menu
//!   ggxnet launch                             open the server's own launcher and host
//!   ggxnet stop                               stop a server/launcher left running
//!   ggxnet host   [--steam|--loopback] [--server-port 3555] [--announce ip:port]
//!   ggxnet reach  [--server-port 3555]        can the internet dial this machine?
//!   ggxnet presence [--set ip:port | --clear] what the Steam Join Game button dials
//!   ggxnet pad    [--install|--remove] [--watch]   modern controller support
//!   ggxnet join   --peer <steamid64> [--local-port 3555] [--steam]
//!   ggxnet selftest                            verify the relay end to end
//!   ggxnet vars                                list every editable server rule
//!   ggxnet pack                                rebuild the joiner kit in dist/
//!   ggxnet root   [DIR|--ask]                  where the game is installed
//!   ggxnet steamid                             check Steam and print your ID

mod joinlink;
mod launcher;
mod netcfg;
mod reach;
mod steam;
mod tunnel;
mod udplink;

use xinput9_1_0::hidpad;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

fn main() {
    // Started with no arguments at all means it was double-clicked: ask what to do
    // instead of guessing that they want to host. Anything with arguments keeps the
    // non-interactive behaviour, which is what scripts and the verify harness use.
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut wait_at_end = false;
    if args.is_empty() && console_attached() {
        match menu() {
            Some(choice) => args = choice,
            None => fast_exit(0),
        }
        wait_at_end = true;
    }

    // A pipe or a script with no arguments gets help, not a launched game server.
    let cmd = args.first().cloned().unwrap_or_else(|| "help".into());

    // Only these actually read or write the install. Everything else (the joiner
    // agent, discovery, install/uninstall) must work from any folder.
    const NEEDS_ROOT: &[&str] = &[
        "launch", "panel", "host", "vars", "verify", "pad", "stop",
    ];
    // Joining and the agent still have to find the appid, so they need the install too
    // unless they are handed a raw UDP endpoint.
    let needs_steam = (cmd == "join" || cmd == "agent")
        && !has(&args, "--loopback")
        && flag(&args, "--transport").as_deref() != Some("udp");
    let root = match netcfg::find_game_root(flag_path(&args, "--root")) {
        Ok(r) => r,
        Err(e) => {
            if NEEDS_ROOT.contains(&cmd.as_str()) || needs_steam {
                match ask_root(None) {
                    Some(p) => p,
                    None => {
                        eprintln!("{e}");
                        if wait_at_end {
                            press_enter();
                        }
                        fast_exit(2);
                    }
                }
            } else {
                PathBuf::new()
            }
        }
    };

    // Double-clicked and never told where the game is: confirm it once, even when the exe
    // found the folder by walking up from itself, so a first run is never a silent guess.
    // Enter keeps what it found, so this costs one keystroke.
    let root = if wait_at_end && netcfg::saved_root().is_none() {
        ask_root(Some(&root)).unwrap_or(root)
    } else {
        root
    };

    let result = match cmd.as_str() {
        "root" => match args.get(1).map(|a| a.as_str()) {
            Some(p) if !p.starts_with("--") => match netcfg::save_root(std::path::Path::new(p)) {
                Ok(abs) => {
                    println!("game folder set to {}", abs.display());
                    println!("no arguments are needed from now on");
                    Ok(())
                }
                Err(e) => Err(e),
            },
            _ => {
                // `--ask` is how you see and change the folder when the exe already sits
                // inside the install, where detection would answer without asking.
                let saved = netcfg::saved_root();
                // Steam knows where the game is; that is the default the prompt offers.
                let found = saved.clone().or_else(netcfg::steam_game_root);
                match (&saved, &found) {
                    (Some(p), _) => println!("game folder: {}", p.display()),
                    (None, Some(p)) => println!("found through Steam: {}", p.display()),
                    (None, None) => {}
                }
                if has(&args, "--ask") || saved.is_none() {
                    match ask_root(found.as_deref()) {
                        Some(_) => Ok(()),
                        None if found.is_some() => {
                            println!("  not changed: there is no console to ask on");
                            Ok(())
                        }
                        None => Err(
                            "no game folder remembered.\n       \
                             Run: ggxnet root \"C:\\path\\to\\GasGuzzlersExtreme\""
                                .into(),
                        ),
                    }
                } else {
                    println!("  change it with: ggxnet root --ask");
                    Ok(())
                }
            }
        },
        "launch" | "panel" => launcher::serve(&root),
        "stop" => {
            println!("{}", launcher::stop());
            Ok(())
        }
        "host" => run_host(&root, &args),
        "join" => run_join(&root, &args),
        "agent" => run_agent(&root, &args),
        "selftest" => match tunnel::selftest() {
            Ok(msg) => Ok(println!("{msg}")),
            Err(e) => Err(e),
        },
        // Diagnostics: isolate whether the old SDK faults on its own threads or in
        // response to our polling.
        "steamidle" => match steam::Steam::init(None, &root) {
            Ok(_s) => {
                println!("idle: no API calls for 10s");
                std::thread::sleep(std::time::Duration::from_secs(10));
                println!("idle: survived");
                Ok(())
            }
            Err(e) => Err(e),
        },
        "steampoll" => match steam::Steam::init(None, &root) {
            Ok(s) => {
                println!("poll: 20 Hz for 10s");
                for i in 0..200u32 {
                    let _ = s.poll();
                    if i % 20 == 0 {
                        println!("poll: t={}s", i / 20);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                println!("poll: survived");
                Ok(())
            }
            Err(e) => Err(e),
        },
        "reach" => {
            let port = server_port(&root, &args);
            let r = reach::probe(port);
            for line in r.lines(port) {
                println!("{line}");
            }
            match r.join_address(port) {
                Some(a) => {
                    println!("join address {a} - an invite carrying this needs nothing at the other end");
                    println!("invite carries {}", connect_line(&a));
                }
                None => println!("join address none - {}", r.advice()),
            }
            Ok(())
        }
        "presence" => (|| -> Result<(), String> {
            let s = steam::Steam::init(None, &root)?;
            match flag(&args, "--set") {
                Some(addr) => {
                    let line = connect_line(&addr);
                    s.set_presence("connect", &line)?;
                    s.set_presence("status", &format!("Hosting {addr}"))?;
                    println!("[presence] Steam Join Game now sends '{line}'");
                }
                None => {
                    s.clear_presence("connect")?;
                    println!("[presence] Steam Join Game cleared");
                }
            }
            // The Steam client publishes presence asynchronously; stay alive briefly
            // so the value is on the account's record before this process exits.
            let secs: u64 = flag(&args, "--seconds").and_then(|v| v.parse().ok()).unwrap_or(3);
            let until = std::time::Instant::now() + std::time::Duration::from_secs(secs);
            while std::time::Instant::now() < until {
                s.callbacks();
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Ok(())
        })(),
        "verify" => cmd_verify(&root),
        "pad" => cmd_pad(&root, &args),
        "vars" => {
            println!("settings file: {}", netcfg::config_path(&root).display());
            println!("template:      {}", netcfg::template_path(&root).display());
            println!("edit these in the game's launcher: ggxnet launch");
            for g in netcfg::GROUPS {
                println!("\n== {} ==\n{}", g.title, g.blurb);
                for f in g.fields {
                    println!(
                        "  {:<32} {:<7} {}",
                        f.name,
                        netcfg::kind_note(f.kind),
                        f.label
                    );
                    if !f.help.is_empty() {
                        println!("      {}", f.help);
                    }
                }
            }
            Ok(())
        }
        "friends" => match steam::Steam::init(None, &root) {
            Ok(s) => match s.friends() {
              Ok(list) => {
                let hosting = list.iter().filter(|f| f.app == steam::GAME_APPID).count();
                println!("{} friend(s); {} in GasGuzzlers Extreme now", list.len(), hosting);
                for f in &list {
                    let tag = if f.app == steam::GAME_APPID {
                        "   <-- in game, joinable"
                    } else if f.app != 0 {
                        "   (in another game)"
                    } else {
                        ""
                    };
                    println!("  {:<20} {}{}", f.name, f.id, tag);
                }
                Ok(())
              }
              Err(e) => Err(e),
            },
            Err(e) => Err(e),
        },
        "steamid" => match steam::Steam::init(None, &root) {
            Ok(s) => {
                println!("Steam OK - SteamID64 {}", s.steam_id());
                println!("{}", s.probe());
                use std::io::Write;
                let _ = std::io::stdout().flush();
                Ok(())
            }
            Err(e) => Err(e),
        },
        "pack" => cmd_pack(),
        "--help" | "-h" | "help" => {
            println!("ggxnet                                   no arguments: the double-click menu");
            println!("  launch                                 the game's server launcher + tunnel");
            println!("  host [--server-port 3555]               host-side tunnel only");
            println!("  join --auto | join --peer <steamid64>  join as a client");
            println!("  agent --install [--start] | --uninstall");
            println!("  stop                                   stop server/launcher left running");
            println!("  root [DIR] | pack | vars | verify | pad | selftest | steamid | friends");
            Ok(())
        }
        other => Err(format!("unknown command {other:?} (try --help)")),
    };

    if let Err(e) = result {
        eprintln!("error: {e}");
        if wait_at_end {
            press_enter();
        }
        fast_exit(1);
    }
    if wait_at_end {
        press_enter();
    }
    fast_exit(0);
}

/// One line from the console, or `None` when there is nothing to read from. Every
/// interactive path goes through this, so a pipe, a script or a scheduler never blocks.
fn read_line(prompt: &str) -> Option<String> {
    use std::io::Write;
    if !console_attached() {
        return None;
    }
    print!("{prompt}");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    match std::io::stdin().read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(line),
    }
}

/// A double-click used to close on an error before anyone could read it.
fn press_enter() {
    let _ = read_line("\nPress Enter to close this window.");
}

fn menu_header() {
    println!();
    println!("  GGXNet - GasGuzzlers Extreme multiplayer");
    println!("  ----------------------------------------");
    println!("  1) Host a game");
    println!("  2) Join a friend's game");
    println!("  3) Joiner only: set up the agent so Join Game in Steam works");
    println!("     (only needed when the host's router would not open a port)");
    println!("  4) Tell it where the game is installed");
    println!("  5) Stop a server that is still running");
    println!("  q) Quit");
    println!();
    println!("  Option 3 is for the guest, never the host: a host only needs this menu.");
}

/// What a double-click gets: the four things someone would otherwise need the command
/// line for. Returns the arguments to run with, or `None` to quit.
fn menu() -> Option<Vec<String>> {
    menu_header();
    loop {
        let choice = read_line("\nChoice [1]: ")?;
        match choice.trim() {
            "" | "1" => return Some(vec!["launch".into()]),
            "2" => return Some(vec!["join".into(), "--auto".into()]),
            "3" => {
                return Some(vec!["agent".into(), "--install".into(), "--start".into()])
            }
            "4" => {
                // Setting the folder is not an action to end on: come back to the menu.
                let current = netcfg::saved_root();
                ask_root(current.as_deref());
                menu_header();
            }
            "5" => return Some(vec!["stop".into()]),
            "q" | "Q" => return None,
            other => println!("  not a choice: {other}"),
        }
    }
}

/// First run, or an install that moved: ask once and remember the answer. With a
/// `current` folder, Enter keeps it instead of cancelling.
///
/// This must never trap anyone: it accepts the usual near-misses (a pasted path in
/// quotes, or `Bin64` itself), says why a path was rejected, and gives up after three
/// tries instead of asking forever.
fn ask_root(current: Option<&std::path::Path>) -> Option<PathBuf> {
    if !console_attached() {
        return None;
    }
    println!();
    println!("Where is GasGuzzlers Extreme installed?");
    println!("  In Steam: right click the game -> Manage -> Browse local files");
    println!("  That folder holds Bin64 and GasGuzzlers.exe - not Bin64 itself.");
    if let Some(c) = current {
        println!("  now: {}", c.display());
    }
    let prompt = if current.is_some() {
        "\nFolder path (Enter keeps the current one, q cancels): "
    } else {
        "\nFolder path (Enter skips, q cancels): "
    };
    for _ in 0..3 {
        let line = match read_line(prompt) {
            Some(l) => l,
            None => return current.map(|c| c.to_path_buf()),
        };
        let typed = line.trim().trim_matches('"');
        if typed.is_empty() {
            return current.map(|c| c.to_path_buf());
        }
        if typed.eq_ignore_ascii_case("q") {
            return None;
        }
        // Pointing at Bin64 is the usual miss, and its parent is the install.
        let mut path = std::path::PathBuf::from(typed);
        let is_bin64 = path
            .file_name()
            .map(|n| n.eq_ignore_ascii_case("bin64"))
            .unwrap_or(false);
        if is_bin64 {
            if let Some(parent) = path.parent() {
                path = parent.to_path_buf();
            }
        }
        match netcfg::save_root(&path) {
            Ok(saved) => {
                println!("game folder set to {} - not asked again", saved.display());
                return Some(saved);
            }
            Err(e) => println!("  {e}"),
        }
    }
    println!("  giving up - fix it later with: ggxnet root \"C:\\path\\to\\GasGuzzlersExtreme\"");
    current.map(|c| c.to_path_buf())
}

/// Is this process attached to a real console? Prompts check it so nothing interactive
/// can hang a pipe, a script or the verify harness.
fn console_attached() -> bool {
    const STD_INPUT_HANDLE: u32 = -10i32 as u32;
    unsafe {
        let h = GetStdHandle(STD_INPUT_HANDLE);
        if h == 0 || h == -1 {
            return false;
        }
        let mut mode = 0u32;
        GetConsoleMode(h, &mut mode) != 0
    }
}

/// End the process without running CRT atexit hooks or DLL detach handlers.
/// The old Steamworks DLL faults in its own `DllMain(PROCESS_DETACH)` while its
/// client threads are still alive, which would turn a clean run into a crash on
/// exit. Everything has already been flushed by the caller.
fn fast_exit(code: i32) -> ! {
    use std::io::Write;
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    unsafe {
        TerminateProcess(GetCurrentProcess(), code as u32);
    }
    std::process::exit(code)
}

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcess() -> isize;
    fn TerminateProcess(handle: isize, code: u32) -> i32;
    fn GetStdHandle(which: u32) -> isize;
    fn GetConsoleMode(handle: isize, mode: *mut u32) -> i32;
    fn SetConsoleCtrlHandler(handler: Option<unsafe extern "system" fn(u32) -> i32>, add: i32) -> i32;
}

unsafe extern "system" fn on_console_event(_kind: u32) -> i32 {
    // Exit before any DLL detach handler runs; Steam's old DLL faults there.
    TerminateProcess(GetCurrentProcess(), 0);
    1
}

/// Ctrl+C / window close must not run the Steam DLL's detach path.
fn install_console_guard() {
    unsafe {
        SetConsoleCtrlHandler(Some(on_console_event), 1);
    }
}

fn flag(args: &[String], key: &str) -> Option<String> {
    let i = args.iter().position(|a| a == key)?;
    args.get(i + 1).cloned()
}

fn flag_path(args: &[String], key: &str) -> Option<PathBuf> {
    flag(args, key).map(PathBuf::from)
}

fn has(args: &[String], key: &str) -> bool {
    args.iter().any(|a| a == key)
}

fn server_port(root: &std::path::Path, args: &[String]) -> u16 {
    if let Some(p) = flag(args, "--server-port").and_then(|v| v.parse().ok()) {
        return p;
    }
    let (_, vars) = netcfg::read_config(root).unwrap_or_default();
    vars.get("DedicatedServerPort")
        .and_then(|(_, v)| v.trim().parse().ok())
        .unwrap_or(3555)
}

fn transport_of(args: &[String]) -> String {
    if let Some(t) = flag(args, "--transport") {
        return t;
    }
    if has(args, "--loopback") {
        return "loopback".into();
    }
    "steam".into()
}

fn build_link(root: &std::path::Path, args: &[String]) -> Result<Arc<dyn tunnel::Link>, String> {
    match transport_of(args).as_str() {
        "loopback" => {
            let l: Arc<dyn tunnel::Link> = tunnel::Net::new().endpoint(1);
            Ok(l)
        }
        "udp" => {
            let link = if has(args, "--connect") {
                let remote: SocketAddr = flag(args, "--connect")
                    .unwrap()
                    .parse()
                    .map_err(|_| "--connect must be ip:port")?;
                udplink::UdpLink::join(remote)
            } else {
                let bind: SocketAddr = flag(args, "--bind")
                    .unwrap_or_else(|| "127.0.0.1:0".into())
                    .parse()
                    .map_err(|_| "--bind must be ip:port")?;
                udplink::UdpLink::host(bind)
            }
            .map_err(|e| format!("udp link: {e}"))?;
            println!("[udp] local {}", link.local_addr().map(|a| a.to_string()).unwrap_or_default());
            Ok(Arc::new(link))
        }
        _ => {
            let s = steam::Steam::init(None, root)?;
            if std::env::var_os("GGX_NO_GUARD").is_none() {
                install_console_guard();
            }
            println!("[steam] online as {} via {}", s.steam_id(), s.backend());
            Ok(Arc::new(tunnel::SteamLink::new(s)))
        }
    }
}

/// Everything that can be proven on one machine, without a second account.
fn cmd_verify(root: &std::path::Path) -> Result<(), String> {
    use std::process::{Command, Stdio};
    use std::time::Duration;

    println!("[1/3] relay engine (in memory):");
    println!("      {}", tunnel::selftest()?);

    println!("[2/3] full tunnel across processes over real UDP sockets:");
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;

    // Stand-in for the dedicated server.
    let echo = std::net::UdpSocket::bind("127.0.0.1:47001")
        .map_err(|e| format!("cannot bind echo server on 47001: {e}"))?;
    let stop = Arc::new(AtomicBool::new(false));
    {
        let s = echo.try_clone().map_err(|e| e.to_string())?;
        let st = stop.clone();
        std::thread::spawn(move || {
            let mut b = [0u8; 2048];
            while !st.load(Ordering::Relaxed) {
                if let Ok((n, src)) = s.recv_from(&mut b) {
                    let mut out = b"echo:".to_vec();
                    out.extend_from_slice(&b[..n]);
                    let _ = s.send_to(&out, src);
                }
            }
        });
    }

    let spawn = |extra: &[&str]| -> Result<std::process::Child, String> {
        let mut c = Command::new(&exe);
        c.args(extra).arg("--root").arg(root);
        c.stdout(Stdio::null()).stderr(Stdio::null());
        c.spawn().map_err(|e| format!("spawn ggxnet: {e}"))
    };

    let host = spawn(&[
        "host", "--transport", "udp", "--bind", "127.0.0.1:47002", "--server-port", "47001",
    ]);
    let mut host = match host {
        Ok(h) => h,
        Err(e) => return Err(e),
    };
    std::thread::sleep(Duration::from_millis(400));

    let mut joins = Vec::new();
    for (i, port) in ["47003", "47004"].iter().enumerate() {
        match spawn(&[
            "join", "--transport", "udp", "--connect", "127.0.0.1:47002", "--local-port", port,
        ]) {
            Ok(j) => joins.push(j),
            Err(e) => {
                let _ = host.kill();
                for c in joins.iter_mut() {
                    let _ = c.kill();
                }
                return Err(format!("join {i}: {e}"));
                }
        }
    }
    std::thread::sleep(Duration::from_millis(500));

    let probe = |port: u16, tag: &str| -> Result<usize, String> {
        let c = std::net::UdpSocket::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        c.set_read_timeout(Some(Duration::from_secs(3))).map_err(|e| e.to_string())?;
        let msg = format!("{tag}-{}", "z".repeat(60));
        c.send_to(msg.as_bytes(), ("127.0.0.1", port)).map_err(|e| e.to_string())?;
        let mut b = [0u8; 2048];
        let (n, _) = c.recv_from(&mut b).map_err(|e| format!("no reply: {e}"))?;
        let got = String::from_utf8_lossy(&b[..n]).to_string();
        if got == format!("echo:{msg}") { Ok(n) } else { Err(format!("unexpected reply {got:?}")) }
    };

    let a = probe(47003, "A");
    let b = probe(47004, "B");

    let _ = host.kill();
    for c in joins.iter_mut() {
        let _ = c.kill();
    }
    stop.store(true, Ordering::Relaxed);
    drop(echo);

    let (a, b) = (a?, b?);
    println!("      PASS two clients reached the server through two separate join processes ({a} and {b} bytes back)");

    println!("[3/3] Steam P2P:");
    match steam::Steam::init(None, root) {
        Ok(s) => println!("      PASS init ok, {}", s.probe()),
        Err(e) => println!("      SKIP {e}"),
    }
    Ok(())
}

/// `--start`: register the autostart entry *and* run it now, so nobody has to log out for
/// the agent to take effect.
fn start_agent(exe: &std::path::Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new(exe)
        .arg("agent")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("could not start the agent: {e}"))
}

/// Rebuild what you hand to a joiner: this exe, the optional shim and JOINING.md. This is
/// the pack-joiner.cmd that used to do it, without the cmd.
fn cmd_pack() -> Result<(), String> {
    use std::fs;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe
        .parent()
        .ok_or("cannot tell which folder this exe is in")?
        .to_path_buf();
    let dist = dir.join("dist");
    let out = dist.join("GGE-P2P-Joiner");
    if dist.exists() {
        fs::remove_dir_all(&dist).map_err(|e| format!("cannot clear {}: {e}", dist.display()))?;
    }
    fs::create_dir_all(&out).map_err(|e| format!("cannot create {}: {e}", out.display()))?;

    let copy = |name: &str, to: std::path::PathBuf| -> Result<(), String> {
        let from = dir.join(name);
        if !from.exists() {
            return Ok(());
        }
        fs::copy(&from, &to)
            .map(|_| ())
            .map_err(|e| format!("cannot copy {name}: {e}"))
    };

    fs::copy(&exe, out.join("ggxnet.exe")).map_err(|e| format!("cannot copy the exe: {e}"))?;
    copy("xinput9_1_0.dll", out.join("xinput9_1_0.dll"))?;
    copy("JOINING.md", out.join("README.md"))?;

    let native = dir.join("native").join("steam_api64.dll");
    if native.exists() {
        fs::create_dir_all(out.join("native")).map_err(|e| e.to_string())?;
        fs::copy(&native, out.join("native").join("steam_api64.dll"))
            .map_err(|e| format!("cannot copy steam_api64.dll: {e}"))?;
        println!("included native\\steam_api64.dll");
    } else {
        println!("no native\\steam_api64.dll - the joiner falls back to the game's own copy");
    }

    let zip = dist.join("GGE-P2P-Joiner.zip");
    let zipped = std::process::Command::new("tar")
        .arg("-a")
        .arg("-c")
        .arg("-f")
        .arg(&zip)
        .arg("-C")
        .arg(&dist)
        .arg("GGE-P2P-Joiner")
        .status();
    println!("wrote {}", out.display());
    match zipped {
        Ok(s) if s.success() => println!("wrote {}", zip.display()),
        _ => return Err("the folder is ready but `tar` could not build the zip".into()),
    }
    Ok(())
}

fn run_host(root: &std::path::Path, args: &[String]) -> Result<(), String> {
    let port = server_port(root, args);
    let addr: SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
    let link = build_link(root, args)?;
    if let Some(public) = flag(args, "--announce") {
        let root = root.to_path_buf();
        std::thread::spawn(move || pin_presence(root, public));
    }
    println!("[host] forwarding peer traffic to the game server on {addr}");
    println!("[host] share your SteamID64 {} with friends", link.local_id());
    let stop = Arc::new(AtomicBool::new(false));
    tunnel::run_host(link, addr, stop).map_err(|e| format!("host tunnel: {e}"))
}

/// Steam's `connect` presence is the *command line* a friend's game is handed, not a
/// bare address, and this game's own format string is `+connect <ip>:<port>` - so that
/// is what gets published. A bare `ip:port` makes the Steam client treat the invite as
/// a server-browser entry it cannot identify, which is the "app id specified by server
/// is invalid" dialog.
fn connect_line(addr: &str) -> String {
    if std::env::var_os("GGX_CONNECT_DOTTED").is_some() {
        return format!("+connect {addr}");
    }
    match packed_address(addr) {
        Some(packed) => format!("+connect {packed}"),
        None => format!("+connect {addr}"),
    }
}

/// `+connect %u:%u` is the game's own format - its hosting code builds exactly that
/// string - so a packed address is what its join handler understands. That handler
/// takes the character after `+connect` and runs `sscanf("%u:%u")` over it; a dotted
/// address only yields one number, the call returns 1 instead of 2, and the handler
/// returns without connecting. A launcher hands the same string to the command line,
/// which is why it works both ways.
fn packed_address(addr: &str) -> Option<String> {
    let (host, port) = addr.rsplit_once(':')?;
    let o: Vec<u32> = host.split('.').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    if o.len() != 4 || o.iter().any(|v| *v > 255) {
        return None;
    }
    // `sockaddr_in` keeps the four octets in order and the game stores them in a
    // dword, so 152.36.183.194 is 194<<24 | 183<<16 | 36<<8 | 152.
    let packed = o[0] | o[1] << 8 | o[2] << 16 | o[3] << 24;
    Some(format!("{packed}:{port}"))
}

const PAD_INI: &str = "\
; GGXNet controller shim. Delete a line to fall back to the default.
; XInput slot the virtual pad answers on. Steam Input's virtual pad already uses 0/1
; and this game does not read it properly, so the HID pad takes 0.
; Use `auto` to take the first slot Windows leaves free instead.
index=0
; 1 = use the HID read even where XInput already reports a pad (only matters for
; index=auto). 0 = let a real XInput pad on that slot win.
prefer_hid=1
deadzone=12
; HID Y grows downwards, XInput's grows upwards.
invert_y=1
invert_ry=1
; auto|combined|left|right - what this pad's single spare axis means.
trigger_mode=auto
; 1 = write what the game is fed to pad.log in this folder.
log=0
";

/// Modern controllers: what Windows has, what the shim is doing with it, and the two
/// switches that put the shim in (or take it out of) the game folder.
fn cmd_pad(root: &std::path::Path, args: &[String]) -> Result<(), String> {
    let target = root.join("Bin64").join("xinput9_1_0.dll");
    if has(args, "--install") {
        let src = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("xinput9_1_0.dll")))
            .ok_or("cannot find the folder this tool is in")?;
        if !src.is_file() {
            return Err(format!(
                "{} is missing - build the shim with `cargo build --release` first",
                src.display()
            ));
        }
        std::fs::copy(&src, &target)
            .map_err(|e| format!("cannot write {}: {e}", target.display()))?;
        let ini = root.join("Bin64").join("pad.ini");
        if !ini.exists() {
            std::fs::write(&ini, PAD_INI)
                .map_err(|e| format!("cannot write {}: {e}", ini.display()))?;
        }
        println!("controller shim installed: {}", target.display());
        println!("settings: {}", ini.display());
        println!("nothing to configure unless a stick, trigger or slot is wrong");
    }
    if has(args, "--remove") {
        std::fs::remove_file(&target)
            .map_err(|e| format!("cannot remove {}: {e}", target.display()))?;
        println!("controller shim removed from the game folder");
    }

    println!(
        "shim: {}",
        if target.is_file() {
            "installed - the game loads it instead of the system XInput"
        } else {
            "not installed (ggxnet pad --install)"
        }
    );

    let pads = hidpad::devices();
    if pads.is_empty() {
        println!("controllers: none Windows calls a HID gamepad right now");
    } else {
        println!("controllers Windows lists as HID gamepads:");
        for (i, d) in pads.iter().enumerate() {
            println!("  [{i}] {}", d.label());
        }
    }

    if has(args, "--verbose") {
        for d in &pads {
            let axes = hidpad::axis_report(&d.path);
            println!("  {}: {}", d.name, axes.join(", "));
        }
    }

    if has(args, "--watch") {
        let reader = hidpad::start(None, 12, true, true, hidpad::TriggerMode::Auto)?;
        println!(
            "reading {:?} ({}); move the sticks and press buttons for 5 s:",
            reader.device.name, reader.layout_note
        );
        for _ in 0..50 {
            let s = reader.snapshot();
            println!(
                "  lx={:<6} ly={:<6} rx={:<6} ry={:<6} lt={:<3} rt={:<3} buttons=0x{:04x}  raw={:?}",
                s.lx, s.ly, s.rx, s.ry, s.left_trigger, s.right_trigger, s.buttons, s.raw
            );
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
    Ok(())
}

/// Keep the Steam `connect` value on `addr` for as long as the tunnel runs. The game
/// rewrites its own presence when it changes scenes, so this is re-applied rather
/// than set once. A joiner's client dials whatever is in that field.
fn pin_presence(root: PathBuf, addr: String) {
    let s = match steam::Steam::init(None, &root) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[presence] {e}");
            return;
        }
    };
    let line = connect_line(&addr);
    let status = format!("Hosting {addr}");
    match s.set_presence("connect", &line) {
        Ok(()) => println!("[presence] Steam Join Game now sends '{line}'"),
        Err(e) => {
            eprintln!("[presence] {e}");
            return;
        }
    }
    let _ = s.set_presence("status", &status);
    loop {
        std::thread::sleep(std::time::Duration::from_secs(2));
        s.callbacks();
        let _ = s.set_presence("connect", &line);
        let _ = s.set_presence("status", &status);
    }
}

/// Resolve the host from the Steam friend list: whoever is currently in GasGuzzlers
/// Extreme. Removes the need to type or share a SteamID64 at all.
fn auto_peer(root: &std::path::Path) -> Result<u64, String> {
    let s = steam::Steam::init(None, root)?;
    let peer = pick_host(&s)?;
    Ok(peer)
}

/// Whoever on the friend list is running the game right now. Shared by `--auto` and
/// the resident agent, which learns the host only when the game asks for one.
fn pick_host(s: &steam::Steam) -> Result<u64, String> {
    let list = s.friends()?;
    let hosting: Vec<&steam::Friend> =
        list.iter().filter(|f| f.app == steam::GAME_APPID).collect();
    match hosting.len() {
        1 => {
            let f = hosting[0];
            println!("[join] auto: {} is hosting", f.name);
            Ok(f.id)
        }
        0 => Err("no Steam friend is hosting GasGuzzlers Extreme right now.\n       \
                  Ask them to start the tunnel, or pass their SteamID64 with --peer."
            .into()),
        _ => {
            let mut msg = String::from("several friends are in game; pick one with --peer:\n");
            for f in &hosting {
                msg.push_str(&format!("  {:<20} {}\n", f.name, f.id));
            }
            Err(msg)
        }
    }
}

/// Resident joiner: no arguments, no window, nothing to type.
///
/// It binds the port the game expects, then waits. When the game actually tries to
/// connect — by clicking Join Game or typing the loopback address — the first packet
/// tells us something wants in, and only then do we ask Steam who is hosting. So the
/// host never has to be configured ahead of time.
/// `HKCU\...\Run` entry so the agent is simply running, with no shortcut to maintain.
#[allow(non_snake_case)]
mod run_key {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "advapi32")]
    extern "system" {
        fn RegCreateKeyExW(
            hkey: isize,
            sub: *const u16,
            reserved: u32,
            class: *const u16,
            options: u32,
            sam: u32,
            sa: *const u16,
            out: *mut isize,
            disposition: *mut u32,
        ) -> i32;
        fn RegSetValueExW(hkey: isize, name: *const u16, reserved: u32, ty: u32, data: *const u8, len: u32) -> i32;
        fn RegDeleteValueW(hkey: isize, name: *const u16) -> i32;
        fn RegCloseKey(hkey: isize) -> i32;
    }

    const HKCU: isize = -2147483647isize; // 0x80000001
    const KEY_SET_VALUE: u32 = 0x0002;
    const REG_SZ: u32 = 1;
    const SUB: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const NAME: &str = "GGEP2P";

    fn wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    pub fn set(command: &str) -> Result<(), String> {
        unsafe {
            let sub = wide(SUB);
            let mut hkey: isize = 0;
            let rc = RegCreateKeyExW(
                HKCU, sub.as_ptr(), 0, std::ptr::null(), 0, KEY_SET_VALUE,
                std::ptr::null(), &mut hkey, std::ptr::null_mut(),
            );
            if rc != 0 {
                return Err(format!("cannot open the Run key (code {rc})"));
            }
            let name = wide(NAME);
            let mut data: Vec<u8> = Vec::new();
            for u in command.encode_utf16() {
                data.extend_from_slice(&u.to_le_bytes());
            }
            data.extend_from_slice(&[0, 0]);
            let rc = RegSetValueExW(hkey, name.as_ptr(), 0, REG_SZ, data.as_ptr(), data.len() as u32);
            RegCloseKey(hkey);
            if rc != 0 {
                return Err(format!("cannot write the Run value (code {rc})"));
            }
            Ok(())
        }
    }

    pub fn remove() -> Result<(), String> {
        unsafe {
            let sub = wide(SUB);
            let mut hkey: isize = 0;
            let rc = RegCreateKeyExW(
                HKCU, sub.as_ptr(), 0, std::ptr::null(), 0, KEY_SET_VALUE,
                std::ptr::null(), &mut hkey, std::ptr::null_mut(),
            );
            if rc != 0 {
                return Err(format!("cannot open the Run key (code {rc})"));
            }
            let name = wide(NAME);
            let rc = RegDeleteValueW(hkey, name.as_ptr());
            RegCloseKey(hkey);
            if rc != 0 {
                return Err(format!("nothing to remove (code {rc})"));
            }
            Ok(())
        }
    }
}

fn run_agent(root: &std::path::Path, args: &[String]) -> Result<(), String> {
    if has(args, "--install") || has(args, "--uninstall") {
        let r = if has(args, "--install") {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            run_key::set(&format!("\"{}\" agent", exe.display())).and_then(|()| {
                if has(args, "--start") {
                    start_agent(&exe)
                } else {
                    Ok(())
                }
            })
        } else {
            run_key::remove()
        };
        return match r {
            Ok(()) => {
                println!(
                    "[agent] {}",
                    if has(args, "--install") {
                        "will start with Windows from now on"
                    } else {
                        "will no longer start with Windows"
                    }
                );
                if has(args, "--install") {
                    println!("[agent] joiner side only: the host never installs this");
                }
                if has(args, "--install") && has(args, "--start") {
                    println!("[agent] running now - Join Game in Steam works without a window");
                }
                Ok(())
            }
            Err(e) => Err(e),
        };
    }

    let port: u16 = flag(args, "--local-port").and_then(|v| v.parse().ok()).unwrap_or(3555);
    let sock = std::net::UdpSocket::bind(("127.0.0.1", port))
        .map_err(|e| format!("could not bind 127.0.0.1:{port}: {e}"))?;
    sock.set_read_timeout(Some(std::time::Duration::from_millis(250))).ok();
    println!("[agent] ready on 127.0.0.1:{port}; waiting for the game");

    let mut steam: Option<steam::Steam> = None;
    let mut buf = [0u8; 2048];
    loop {
        match sock.recv_from(&mut buf) {
            Ok((n, src)) => {
                println!("[agent] the game asked for a host (from {src})");
                if steam.is_none() {
                    match steam::Steam::init(None, root) {
                        Ok(s) => steam = Some(s),
                        Err(e) => {
                            println!("[agent] {e}");
                            continue;
                        }
                    }
                }
                match pick_host(steam.as_ref().unwrap()) {
                    Ok(peer) => {
                        let s = steam.take().unwrap();
                        println!("[steam] online as {} via {}", s.steam_id(), s.backend());
                        if std::env::var_os("GGX_NO_GUARD").is_none() {
                            install_console_guard();
                        }
                        let link: std::sync::Arc<dyn tunnel::Link> =
                            std::sync::Arc::new(tunnel::SteamLink::new(s));
                        return joinlink::serve(
                            sock,
                            link,
                            peer,
                            Some(src),
                            Some(buf[..n].to_vec()),
                            std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                        )
                        .map_err(|e| format!("agent tunnel: {e}"));
                    }
                    Err(e) => println!("[agent] {e}"),
                }
            }
            Err(ref e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut => {}
            Err(e) => return Err(e.to_string()),
        }
    }
}

fn run_join(root: &std::path::Path, args: &[String]) -> Result<(), String> {
    // Over UDP the remote is fixed by --connect, so no peer id is needed.
    let peer: u64 = if has(args, "--auto") {
        auto_peer(root)?
    } else {
        match flag(args, "--peer") {
            Some(v) => v.trim().parse().map_err(|_| "--peer must be a numeric SteamID64")?,
            None if transport_of(args) == "udp" => 1,
            None => return Err("join needs --peer <host steamid64>, or --auto".into()),
        }
    };
    let local: u16 = flag(args, "--local-port").and_then(|v| v.parse().ok()).unwrap_or(3555);
    let link = build_link(root, args)?;
    println!("[join] host peer {peer}; the game can now connect to 127.0.0.1:{local}");
    let stop = Arc::new(AtomicBool::new(false));
    joinlink::run(link, peer, local, stop).map_err(|e| format!("join tunnel: {e}"))
}

#[allow(dead_code)]
fn _touch(_: Ordering) {}
