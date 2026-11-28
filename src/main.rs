//! GGXNet - GasGuzzlers Extreme: Steam P2P tunnel + dedicated-server settings panel.
//!
//!   ggxnet panel  [--root DIR] [--port 8099]   open the settings panel
//!   ggxnet host   [--steam|--loopback] [--server-port 3555]
//!   ggxnet join   --peer <steamid64> [--local-port 3555] [--steam]
//!   ggxnet selftest                            verify the relay end to end
//!   ggxnet vars                                list every editable server rule
//!   ggxnet steamid                             check Steam and print your ID

mod joinlink;
mod netcfg;
mod panel;
mod steam;
mod tunnel;
mod udplink;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().cloned().unwrap_or_else(|| "panel".into());

    let root = match netcfg::find_game_root(flag_path(&args, "--root")) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };

    let result = match cmd.as_str() {
        "panel" => {
            let port: u16 = flag(&args, "--port").and_then(|v| v.parse().ok()).unwrap_or(8099);
            panel::prepare(&root);
            if !has(&args, "--no-open") {
                panel::open_browser(&format!("http://127.0.0.1:{port}/"));
            }
            panel::serve(root.clone(), port)
        }
        "host" => run_host(&root, &args),
        "join" => run_join(&root, &args),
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
        "verify" => cmd_verify(&root),
        "vars" => {
            for g in netcfg::GROUPS {
                println!("\n== {} ==", g.title);
                for f in g.fields {
                    println!("  {:<34} {}", f.name, f.label);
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
        "--help" | "-h" | "help" => {
            println!("ggxnet panel | host | join --peer <id> | selftest | vars | steamid");
            Ok(())
        }
        other => Err(format!("unknown command {other:?} (try --help)")),
    };

    if let Err(e) = result {
        eprintln!("error: {e}");
        fast_exit(1);
    }
    fast_exit(0);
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

fn run_host(root: &std::path::Path, args: &[String]) -> Result<(), String> {
    let port = server_port(root, args);
    let addr: SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
    let allow: Vec<u64> = flag(args, "--allow")
        .map(|s| s.split(',').filter_map(|x| x.trim().parse().ok()).collect())
        .unwrap_or_default();
    let link = build_link(root, args)?;
    println!("[host] forwarding peer traffic to the game server on {addr}");
    println!("[host] share your SteamID64 {} with friends", link.local_id());
    if !allow.is_empty() {
        println!("[host] pre-authorised {} peer(s)", allow.len());
    }
    let stop = Arc::new(AtomicBool::new(false));
    tunnel::run_host(link, addr, allow, stop).map_err(|e| format!("host tunnel: {e}"))
}

/// Resolve the host from the Steam friend list: whoever is currently in GasGuzzlers
/// Extreme. Removes the need to type or share a SteamID64 at all.
fn auto_peer(root: &std::path::Path) -> Result<u64, String> {
    let s = steam::Steam::init(None, root)?;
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
