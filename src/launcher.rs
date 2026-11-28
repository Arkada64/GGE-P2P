//! Hosting through the game's own launcher.
//!
//! `Bin64\GGDedicatedServerLauncher.exe` is the official place to choose rules: server
//! name, password, laps, port, master-server registration. It writes the dedicated
//! server's config and starts `GGDedicatedServer.exe` detached, so this module opens it
//! and then attaches to whatever server appears - which UDP port that server bound, a
//! router mapping for it, the invite Steam hands to a friend's Join Game, and the tunnel
//! that carries joiners.
//!
//! The tunnel is the one thing that cannot simply follow the server. It holds a Steam
//! client session under the game's app id, and Steam then reports the game as already
//! running, so on the same machine the host could not start GasGuzzlers at all. It is
//! therefore only up while the host's own game is up, which is also the only time an
//! invite means anything: the presence it pins is what friends' Steam sees.

use std::ffi::c_void;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use crate::netcfg;
use crate::reach;
use crate::steam::GAME_APPID;

const LAUNCHER: &str = "GGDedicatedServerLauncher.exe";
const SERVER: &str = "GGDedicatedServer.exe";
const GAME: &str = "GasGuzzlers.exe";
const POLL: Duration = Duration::from_millis(900);
/// How long "no server, no launcher" has to last before this stops hosting.
const QUIET_TICKS: u32 = 15;

/// The processes this window is responsible for. The launcher hands the server to
/// Windows and walks away, so without this a server outlives everything that started it.
static OWNED_SERVER: AtomicU32 = AtomicU32::new(0);
static OWNED_TUNNEL: AtomicU32 = AtomicU32::new(0);

pub fn serve(root: &Path) -> Result<(), String> {
    let bin = root.join("Bin64");
    let launcher = bin.join(LAUNCHER);
    if !launcher.is_file() {
        return Err(format!("missing {}", launcher.display()));
    }
    // Started outside Steam the server has to be told which app it is, or its Steam
    // context never initialises and it shuts itself down after a couple of minutes.
    ensure_appid(&bin);

    install_ctrl_handler();

    // A server that is already up owns the port, so a second one can only fail to bind
    // and die. Carry the one that is running instead of adding another.
    let mut owned: Option<u32> = None;
    let fresh;
    let mut ui = match find_process(SERVER) {
        Some(pid) => {
            fresh = false;
            println!("[host] a server is already running (PID {pid}) - carrying that one");
            println!("  stop it first if you want to start over: ggxnet stop");
            None
        }
        None => {
            fresh = true;
            println!("Opening the GasGuzzlers server launcher.");
            println!("  Set the rules there and press Start.");
            println!("  Leave this window open: it carries joiners while your game is open.");
            Some(
                Command::new(&launcher)
                    .current_dir(&bin)
                    .spawn()
                    .map_err(|e| format!("could not open the launcher: {e}"))?,
            )
        }
    };

    let mut tunnel: Option<Child> = None;
    let mut quiet = 0u32;
    let mut seen = false;
    loop {
        // A tunnel that died on its own (Steam not signed in, for instance) is dropped
        // and retried rather than reported as running.
        let died = match tunnel.as_mut() {
            Some(c) => matches!(c.try_wait(), Ok(Some(_))),
            None => false,
        };
        if died {
            tunnel = None;
            clear_presence();
            println!("[host] tunnel exited; retrying while the game stays open");
        }

        let server = find_process(SERVER);
        let game = find_process(GAME);
        if fresh && owned.is_none() {
            if let Some(pid) = server {
                owned = Some(pid);
                OWNED_SERVER.store(pid, Ordering::SeqCst);
            }
        }

        match (server, game) {
            (None, _) => stop_tunnel(&mut tunnel, "server stopped - tunnel closed, invite withdrawn"),
            (Some(pid), Some(_)) if tunnel.is_none() => match start_tunnel(root, pid) {
                Ok(t) => tunnel = Some(t),
                Err(e) => eprintln!("[host] {e}"),
            },
            (Some(_), None) => {
                stop_tunnel(&mut tunnel, "game closed - invite withdrawn, Steam Play is free")
            }
            _ => {}
        }

        if server.is_some() && !seen {
            seen = true;
            println!(
                "[host] dedicated server detected - start GasGuzzlers and the invite goes live"
            );
        }
        if server.is_none() {
            seen = false;
        }

        // The launcher closes itself once the server is up (it reports an ArxControl
        // failure and exits; the server it spawned keeps running), so its exit alone
        // means nothing. Stay as long as a server exists, and only stop after a quiet
        // spell with neither.
        let launcher_gone = match ui.as_mut() {
            Some(child) => matches!(child.try_wait(), Ok(Some(_))),
            None => true,
        };
        quiet = if server.is_none() { quiet + 1 } else { 0 };
        if launcher_gone && quiet >= QUIET_TICKS {
            break;
        }
        std::thread::sleep(POLL);
    }
    stop_tunnel(&mut tunnel, "stopped");
    OWNED_TUNNEL.store(0, Ordering::SeqCst);
    if let Some(pid) = owned.take() {
        if terminate(pid) {
            println!("[host] server stopped - nothing left running in the background");
        }
        OWNED_SERVER.store(0, Ordering::SeqCst);
    }
    Ok(())
}

/// Kill a process this tool started. Nothing here needs elevation: they are our own
/// children's siblings, owned by the same user.
fn terminate(pid: u32) -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
        fn TerminateProcess(handle: isize, code: u32) -> i32;
        fn CloseHandle(handle: isize) -> i32;
    }
    const PROCESS_TERMINATE: u32 = 0x0001;
    unsafe {
        let handle = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if handle == 0 {
            return false;
        }
        let ok = TerminateProcess(handle, 1) != 0;
        CloseHandle(handle);
        ok
    }
}

/// Closing the black window, or Ctrl-C in it, is how people stop hosting. Windows does
/// not take the detached server along, so take it down here on the way out.
fn install_ctrl_handler() {
    #[link(name = "kernel32")]
    extern "system" {
        fn SetConsoleCtrlHandler(
            handler: Option<unsafe extern "system" fn(u32) -> i32>,
            add: i32,
        ) -> i32;
    }

    unsafe extern "system" fn on_ctrl(_event: u32) -> i32 {
        let server = OWNED_SERVER.swap(0, Ordering::SeqCst);
        if server != 0 {
            terminate(server);
        }
        let tunnel = OWNED_TUNNEL.swap(0, Ordering::SeqCst);
        if tunnel != 0 {
            terminate(tunnel);
        }
        0
    }

    unsafe {
        SetConsoleCtrlHandler(Some(on_ctrl), 1);
    }
}

/// `ggxnet stop`: clear out hosting processes left behind by an earlier run.
///
/// The launcher starts the server detached, so closing the launcher, this window or a
/// crash all leave it running, holding the port. This is the way back to a clean slate.
pub fn stop() -> String {
    let mut done = Vec::new();
    for image in [SERVER, LAUNCHER] {
        if let Some(pid) = find_process(image) {
            if terminate(pid) {
                done.push(format!("stopped {image} (PID {pid})"));
            } else {
                done.push(format!("could not stop {image} (PID {pid})"));
            }
        }
    }
    if done.is_empty() {
        "nothing to stop: no server or launcher is running".to_string()
    } else {
        done.join("\n")
    }
}

fn start_tunnel(root: &Path, server_pid: u32) -> Result<Child, String> {
    // The server binds its port a moment after the process appears.
    std::thread::sleep(Duration::from_millis(600));
    let port = server_port(root, server_pid);
    let report = reach::probe(port);
    let announce = report.join_address(port);
    match &announce {
        Some(addr) => println!("[host] server on port {port}; invite address {addr}"),
        None => println!("[host] server on port {port}. {}", report.advice()),
    }
    let child = spawn_tunnel(root, port, announce.as_deref())?;
    OWNED_TUNNEL.store(child.id(), Ordering::SeqCst);
    println!("[host] tunnel up - friends can join while your game is open");
    Ok(child)
}

fn stop_tunnel(slot: &mut Option<Child>, why: &str) {
    if let Some(mut c) = slot.take() {
        let _ = c.kill();
        let _ = c.wait();
        clear_presence();
        println!("[host] {why}");
    }
}

/// The port the server actually bound. The launcher's "Port" field is only a hint: read
/// it from the config and from Windows, and trust Windows first.
fn server_port(root: &Path, pid: u32) -> u16 {
    let configured = netcfg::read_config(root).ok().and_then(|(_, vars)| {
        vars.get("DedicatedServerPort")
            .and_then(|(_, v)| v.trim().parse::<u16>().ok())
    });
    let bound = udp_ports(pid);
    if let Some(c) = configured {
        if bound.is_empty() || bound.contains(&c) {
            return c;
        }
    }
    bound.first().copied().or(configured).unwrap_or(3555)
}

fn spawn_tunnel(root: &Path, port: u16, announce: Option<&str>) -> Result<Child, String> {
    let exe = std::env::current_exe().unwrap_or_else(|_| root.join("ggxnet.exe"));
    let dir = root.join("GGXNet");
    let _ = std::fs::create_dir_all(&dir);
    let log = dir.join("tunnel.log");
    let out = std::fs::File::create(&log).ok();

    use std::os::windows::process::CommandExt;
    let mut cmd = Command::new(&exe);
    cmd.creation_flags(0x0800_0000);
    cmd.arg("host").arg("--root").arg(root).arg("--steam");
    cmd.arg("--server-port").arg(port.to_string());
    if let Some(addr) = announce {
        cmd.arg("--announce").arg(addr);
    }
    if let Some(f) = out {
        let f2 = f.try_clone().ok();
        cmd.stdout(Stdio::from(f));
        if let Some(f2) = f2 {
            cmd.stderr(Stdio::from(f2));
        }
    }
    cmd.spawn()
        .map_err(|e| format!("could not start the tunnel: {e}"))
}

/// The invite lives in Steam's presence, not in this process, so it has to be cleared
/// explicitly or a stale "Join Game" outlives the server.
fn clear_presence() {
    let exe = std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("ggxnet.exe"));
    let _ = Command::new(exe)
        .args(["presence", "--seconds", "1"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn ensure_appid(bin: &Path) {
    let p = bin.join("steam_appid.txt");
    if !p.is_file() {
        let _ = std::fs::write(&p, format!("{GAME_APPID}\n"));
    }
}

/// First process id with this image name, from a Toolhelp snapshot: the same list Task
/// Manager shows, no handles and no elevation.
fn find_process(image: &str) -> Option<u32> {
    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> isize;
        fn Process32FirstW(snap: isize, entry: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(snap: isize, entry: *mut ProcessEntry32W) -> i32;
        fn CloseHandle(h: isize) -> i32;
    }

    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == -1 {
            return None;
        }
        let mut entry: ProcessEntry32W = std::mem::zeroed();
        entry.dw_size = std::mem::size_of::<ProcessEntry32W>() as u32;
        let mut found = None;
        let mut more = Process32FirstW(snap, &mut entry) != 0;
        while more {
            let name: String = entry
                .sz_exe_file
                .iter()
                .take_while(|c| **c != 0)
                .map(|c| *c as u8 as char)
                .collect();
            if name.eq_ignore_ascii_case(image) {
                found = Some(entry.th32_process_id);
                break;
            }
            more = Process32NextW(snap, &mut entry) != 0;
        }
        CloseHandle(snap);
        found
    }
}

/// UDP ports a process holds, from the extended UDP table. Empty when Windows will not
/// say, in which case the config value is used.
fn udp_ports(pid: u32) -> Vec<u16> {
    #[repr(C)]
    struct Row {
        addr: u32,
        port: u32,
        pid: u32,
    }

    #[link(name = "iphlpapi")]
    extern "system" {
        fn GetExtendedUdpTable(
            table: *mut c_void,
            size: *mut u32,
            order: i32,
            af: u32,
            class: u32,
            reserved: u32,
        ) -> u32;
    }

    const AF_INET: u32 = 2;
    const UDP_TABLE_OWNER_PID: u32 = 1;
    const ERROR_INSUFFICIENT_BUFFER: u32 = 122;

    unsafe {
        let mut size = 0u32;
        let rc = GetExtendedUdpTable(
            std::ptr::null_mut(),
            &mut size,
            0,
            AF_INET,
            UDP_TABLE_OWNER_PID,
            0,
        );
        if rc != ERROR_INSUFFICIENT_BUFFER || size == 0 {
            return Vec::new();
        }
        // u32 words keep the table 4-byte aligned; the first word is the row count.
        let mut words = vec![0u32; (size as usize + 3) / 4];
        let rc = GetExtendedUdpTable(
            words.as_mut_ptr() as *mut c_void,
            &mut size,
            0,
            AF_INET,
            UDP_TABLE_OWNER_PID,
            0,
        );
        if rc != 0 {
            return Vec::new();
        }
        let count = words[0] as usize;
        let rows = std::slice::from_raw_parts(words.as_ptr().add(1) as *const Row, count);
        rows.iter()
            .filter(|r| r.pid == pid)
            .map(|r| {
                let p = r.port;
                (((p & 0xff) << 8) | ((p >> 8) & 0xff)) as u16
            })
            .filter(|p| *p != 0)
            .collect()
    }
}
