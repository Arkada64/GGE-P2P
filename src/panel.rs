//! Local settings panel: a tiny HTTP server that renders the dedicated-server
//! rules and can start the server and the tunnel. Bound to 127.0.0.1 only.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::netcfg::{self, Field, Kind, GROUPS, VOTE_FIELDS};
use crate::reach;
use crate::steam;

struct App {
    root: PathBuf,
    server: Mutex<Option<Child>>,
    tunnel: Mutex<Option<Child>>,
    /// Result of the last reachability attempt, so the page can show the invite
    /// address without probing the router on every reload.
    reach: Mutex<Option<reach::Report>>,
    /// Set while Go live is armed: the supervisor starts the tunnel when the game
    /// appears and stops it again when the game closes.
    arm: Mutex<Option<Arm>>,
}

struct Arm {
    announce: Option<String>,
    stop: Arc<AtomicBool>,
}

fn peers_path(root: &Path) -> PathBuf {
    root.join("GGXNet").join("players.txt")
}

fn peers(root: &Path) -> String {
    std::fs::read_to_string(peers_path(root)).unwrap_or_default().replace('\r', "")
}

pub fn serve(root: PathBuf, port: u16) -> Result<(), String> {
    let listener = TcpListener::bind(("127.0.0.1", port))
        .map_err(|e| format!("cannot bind 127.0.0.1:{port}: {e}"))?;
    let url = format!("http://127.0.0.1:{port}/");
    println!("GGXNet panel ready: {url}");
    println!("Press Ctrl+C to stop.");

    match steam::local_steam_id64() {
        Some(id) => println!("Steam account {id}"),
        None => println!("Steam account not found (is Steam running and signed in?)"),
    }

    let app = Arc::new(App {
        root,
        server: Mutex::new(None),
        tunnel: Mutex::new(None),
        reach: Mutex::new(None),
        arm: Mutex::new(None),
    });

    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let app = app.clone();
        std::thread::spawn(move || {
            let _ = handle(app, stream);
        });
    }
    Ok(())
}

fn handle(app: Arc<App>, mut s: TcpStream) -> std::io::Result<()> {
    let mut head = Vec::new();
    let mut buf = [0u8; 1024];
    loop {
        let n = s.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        head.extend_from_slice(&buf[..n]);
        if head.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
        if head.len() > 64 * 1024 {
            return Ok(());
        }
    }
    let text = String::from_utf8_lossy(&head).to_string();
    let (head_part, rest) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let mut lines = head_part.lines();
    let req = lines.next().unwrap_or("");
    let mut it = req.split_whitespace();
    let method = it.next().unwrap_or("GET");
    let target = it.next().unwrap_or("/");
    let mut content_len = 0usize;
    for l in lines {
        if let Some(v) = l.to_ascii_lowercase().strip_prefix("content-length:") {
            content_len = v.trim().parse().unwrap_or(0);
        }
    }

    let mut body = rest.to_string();
    while body.len() < content_len {
        let n = s.read(&mut buf)?;
        if n == 0 {
            break;
        }
        body.push_str(&String::from_utf8_lossy(&buf[..n]));
        if body.len() >= content_len {
            break;
        }
    }

    let (_path, query) = match target.split_once('?') {
        Some((p, q)) => (p, q),
        None => (target, ""),
    };

    if method == "POST" {
        let form = parse_form(&body);
        let then = form.get("then").cloned().unwrap_or_default();
        if let Some(p) = form.get("Peers") {
            let _ = std::fs::create_dir_all(app.root.join("GGXNet"));
            let _ = std::fs::write(peers_path(&app.root), p);
        }
        let mut updates = BTreeMap::new();
        for f in all_fields() {
            match f.kind {
                Kind::Check => {
                    updates.insert(f.name.to_string(), if form.contains_key(f.name) { "1".into() } else { "0".into() });
                }
                // "Use this DLC" is on when the stored DoNotUse flag is absent.
                Kind::CheckOff => {
                    updates.insert(f.name.to_string(), if form.contains_key(f.name) { "0".into() } else { "1".into() });
                }
                _ => {
                    if let Some(v) = form.get(f.name) {
                        updates.insert(f.name.to_string(), v.clone());
                    }
                }
            }
        }
        // The dedicated server holds its rules in memory and writes them back to this
        // file when it exits, so it has to be stopped before the file changes. That
        // includes a server this panel did not spawn: it would otherwise keep running
        // with the old rules and overwrite the save the next time it quit, which looks
        // exactly like settings that will not stick.
        let port = server_port(&app);
        let was_running = stop_servers(&app);
        let msg = match netcfg::save_config(&app.root, &updates) {
            Ok(_) if was_running => {
                wait_port_free(port, 8000);
                let started = start_server(&app);
                format!("Saved and restarted. {started}")
            }
            Ok(_) => "Saved.".to_string(),
            Err(e) => e,
        };
        match then.as_str() {
            "server" => {
                let m = start_server(&app);
                redirect(&mut s, &format!("/?note={}", urlencode(&m)))?;
                return Ok(());
            }
            "tunnel" => {
                let m = start_tunnel(&app, None);
                redirect(&mut s, &format!("/?note={}", urlencode(&m)))?;
                return Ok(());
            }
            "go" => {
                let port = server_port(&app);
                // Ask the router first: the tunnel needs to know what to advertise.
                let report = reach::probe(port);
                let announce = report.join_address(port);
                let a = start_server(&app);

                // The tunnel holds a Steam client session under the game's app id, and
                // Steam then reports the game as already running - its Play button stops
                // working. So it is only started while the game itself is up, which is
                // also the only time an invite makes sense.
                let stop = Arc::new(AtomicBool::new(false));
                if let Some(old) = app.arm.lock().unwrap().take() {
                    old.stop.store(true, Ordering::Relaxed);
                }
                *app.arm.lock().unwrap() = Some(Arm { announce: announce.clone(), stop: stop.clone() });
                let sup = app.clone();
                std::thread::spawn(move || supervise(sup, stop));

                let msg = match &announce {
                    Some(addr) => format!(
                        "{a} Invite address {addr}. Open the game and connect to 127.0.0.1; \
                         the invite goes live as soon as the game is running."
                    ),
                    None => format!("{a} {}", report.advice()),
                };
                *app.reach.lock().unwrap() = Some(report);
                redirect(&mut s, &format!("/?note={}", urlencode(&msg)))?;
                return Ok(());
            }
            "stop" => {
                if let Some(a) = app.arm.lock().unwrap().take() {
                    a.stop.store(true, Ordering::Relaxed);
                }
                stop_all(&app);
                *app.reach.lock().unwrap() = None;
                clear_presence();
                redirect(&mut s, "/?note=Stopped%20the%20server%20and%20tunnel.")?;
                return Ok(());
            }
            _ => {
                redirect(&mut s, &format!("/?note={}", urlencode(&msg)))?;
                return Ok(());
            }
        }
    }

    let note = query_param(query, "note").unwrap_or_default();
    let trace = std::env::var_os("GGX_TRACE").is_some();
    if trace {
        eprintln!("[panel] rendering {method} {target}");
    }
    let html = render(&app, &note);
    if trace {
        eprintln!("[panel] rendered {} bytes", html.len());
    }
    let resp = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{}",
        html.len(),
        html
    );
    s.write_all(resp.as_bytes())
}

fn redirect(s: &mut TcpStream, to: &str) -> std::io::Result<()> {
    let resp = format!("HTTP/1.1 303 See Other\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    s.write_all(resp.as_bytes())
}

fn parse_form(body: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for pair in body.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        out.insert(urldecode(k), urldecode(v));
    }
    out
}

fn query_param(q: &str, key: &str) -> Option<String> {
    parse_form(q).get(key).cloned()
}

fn urldecode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < b.len() => {
                let hex = std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(v) => {
                        out.push(v);
                        i += 3;
                    }
                    Err(_) => {
                        out.push(b[i]);
                        i += 1;
                    }
                }
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn all_fields() -> Vec<&'static Field> {
    let mut v = Vec::new();
    for g in GROUPS {
        v.extend(g.fields.iter());
    }
    v.extend(VOTE_FIELDS.iter());
    v
}

fn start_server(app: &App) -> String {
    let mut guard = app.server.lock().unwrap();
    if let Some(c) = guard.as_mut() {
        if c.try_wait().ok().flatten().is_none() {
            return "Dedicated server is already running.".into();
        }
    }
    let bin = app.root.join("Bin64");
    let exe = bin.join("GGDedicatedServer.exe");
    if !exe.is_file() {
        return format!("Missing {}", exe.display());
    }
    // Started outside Steam, the server has to be told which app it is. Without this
    // its Steam context never initialises: no DLC check, no client auth, and it shuts
    // itself down within a couple of minutes - which players see as being kicked.
    let appid = bin.join("steam_appid.txt");
    if !appid.is_file() {
        let _ = std::fs::write(&appid, format!("{}\n", crate::steam::GAME_APPID));
    }
    use std::os::windows::process::CommandExt;
    // No console window: the panel is the only surface a player should ever see.
    match Command::new(&exe).current_dir(&bin).creation_flags(0x0800_0000).spawn() {
        Ok(c) => {
            *guard = Some(c);
            drop(guard);
            // A server that dies on startup (usually the port is still held by the one
            // just stopped) must not be reported as a successful restart.
            std::thread::sleep(std::time::Duration::from_millis(900));
            let died = {
                let mut g = app.server.lock().unwrap();
                match g.as_mut() {
                    Some(c) => c.try_wait().ok().flatten().is_some(),
                    None => true,
                }
            };
            if died {
                format!("The server exited straight away; see {}", netcfg::server_log_label())
            } else {
                "Dedicated server started.".into()
            }
        }
        Err(e) => format!("Could not start server: {e}"),
    }
}

/// Stop the server whether or not this panel started it, and wait until the process is
/// really gone. Returns whether anything was running.
fn stop_servers(app: &App) -> bool {
    let mut was_running = false;
    if let Some(mut c) = app.server.lock().unwrap().take() {
        let _ = c.kill();
        wait_child_exit(&mut c, 5000);
        was_running = true;
    }
    if find_process("GGDedicatedServer.exe").is_some() {
        was_running = true;
        for _ in 0..120 {
            kill_stray_server();
            if find_process("GGDedicatedServer.exe").is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
    was_running
}

fn wait_child_exit(c: &mut Child, ms: u64) {
    let until = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    while std::time::Instant::now() < until {
        if c.try_wait().ok().flatten().is_some() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
}

/// Windows refuses the UDP port until the old socket is released, so the restart is
/// held back until it binds - otherwise the new server dies on startup and the panel
/// silently keeps nothing running.
fn wait_port_free(port: u16, ms: u64) {
    let until = std::time::Instant::now() + std::time::Duration::from_millis(ms);
    while std::time::Instant::now() < until {
        if std::net::UdpSocket::bind(("0.0.0.0", port)).is_ok() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Arm-and-watch: the tunnel only runs while GasGuzzlers itself is running, so
/// Steam never thinks the game is up when it is not.
fn supervise(app: Arc<App>, stop: Arc<AtomicBool>) {
    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let game = game_running();
        let alive = tunnel_alive(&app);
        if stop.load(Ordering::Relaxed) {
            break;
        }
        if game && !alive {
            let announce = app
                .arm
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|a| a.announce.clone());
            let msg = start_tunnel(&app, announce.as_deref());
            println!("[panel] {msg}");
        } else if !game && alive {
            if let Some(mut c) = app.tunnel.lock().unwrap().take() {
                let _ = c.kill();
            }
            println!("[panel] game closed - tunnel stopped, invite withdrawn");
            clear_presence();
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
}

fn tunnel_alive(app: &App) -> bool {
    let mut g = app.tunnel.lock().unwrap();
    match g.as_mut() {
        Some(c) => c.try_wait().ok().flatten().is_none(),
        None => false,
    }
}

/// A stale invite outlives the process holding it, so it is cleared explicitly.
fn clear_presence() {
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("ggxnet.exe"));
    let _ = Command::new(exe)
        .args(["presence", "--seconds", "1"])
        .stdout(Stdio::null())
        .status();
}

fn game_running() -> bool {
    find_process("GasGuzzlers.exe").is_some()
}

/// First process id with this image name, from a Toolhelp snapshot. No handles, no
/// elevation, no driver: the same list Task Manager shows.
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

fn server_port(app: &App) -> u16 {
    let (_, vars) = netcfg::read_config(&app.root).unwrap_or_default();
    vars.get("DedicatedServerPort")
        .and_then(|(_, v)| v.trim().parse().ok())
        .unwrap_or(3555)
}

fn start_tunnel(app: &App, announce: Option<&str>) -> String {
    let mut guard = app.tunnel.lock().unwrap();
    if let Some(c) = guard.as_mut() {
        if c.try_wait().ok().flatten().is_none() {
            return "Tunnel is already running.".into();
        }
    }
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("ggxnet.exe"));
    let log = app.root.join("GGXNet").join("tunnel.log");
    let _ = std::fs::create_dir_all(app.root.join("GGXNet"));
    let out = std::fs::File::create(&log).ok();
    use std::os::windows::process::CommandExt;
    let mut cmd = Command::new(exe);
    cmd.creation_flags(0x0800_0000);
    cmd.arg("host").arg("--root").arg(&app.root).arg("--steam");
    if let Some(addr) = announce {
        cmd.arg("--announce").arg(addr);
    }
    let ids: Vec<String> = peers(&app.root)
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
        .collect();
    if !ids.is_empty() {
        cmd.arg("--allow").arg(ids.join(","));
    }
    if let Some(f) = out {
        let f2 = f.try_clone().ok();
        cmd.stdout(Stdio::from(f));
        if let Some(f2) = f2 {
            cmd.stderr(Stdio::from(f2));
        }
    }
    match cmd.spawn() {
        Ok(c) => {
            *guard = Some(c);
            format!("Tunnel started (log: {}).", log.display())
        }
        Err(e) => format!("Could not start tunnel: {e}"),
    }
}

fn stop_all(app: &App) {
    for slot in [&app.server, &app.tunnel] {
        if let Some(mut c) = slot.lock().unwrap().take() {
            let _ = c.kill();
        }
    }
    // A server started before this panel instance existed is not our child, so Stop
    // would otherwise leave it holding the port.
    kill_stray_server();
}

/// Terminate any `GGDedicatedServer.exe` this panel is not tracking. Match by process
/// name only for the server: the tunnel is the same executable as the panel.
fn kill_stray_server() {
    if let Some(pid) = find_process("GGDedicatedServer.exe") {
        unsafe {
            #[link(name = "kernel32")]
            extern "system" {
                fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
                fn TerminateProcess(handle: isize, code: u32) -> i32;
                fn CloseHandle(handle: isize) -> i32;
            }
            const PROCESS_TERMINATE: u32 = 0x0001;
            let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
            if h != 0 {
                TerminateProcess(h, 1);
                CloseHandle(h);
            }
        }
    }
}

fn steam_status(_app: &App) -> String {
    match steam::local_steam_id64() {
        Some(id) => format!(
            "<span class=\"ok\">Steam detected</span> &middot; your SteamID64 <code>{id}</code>"
        ),
        None => "<span class=\"bad\">Steam not detected</span><br><small>Start Steam and sign in before hosting.</small>"
            .to_string(),
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn render_field(f: &Field, vars: &netcfg::Vars) -> String {
    let cur = vars.get(f.name).map(|(_, v)| v.clone()).unwrap_or_default();
    let help = if f.help.is_empty() {
        String::new()
    } else {
        format!("<small>{}</small>", esc(f.help))
    };
    let input = match f.kind {
        Kind::Check | Kind::CheckOff => {
            let stored = cur.trim() == "1" || cur.eq_ignore_ascii_case("true");
            let on = if matches!(f.kind, Kind::CheckOff) { !stored } else { stored };
            let on = if on { " checked" } else { "" };
            format!("<label class=\"sw\"><input type=\"checkbox\" name=\"{}\"{}><span></span></label>", f.name, on)
        }
        Kind::Choice(opts) => {
            let mut o = String::new();
            for (v, label) in opts {
                let sel = if *v == cur { " selected" } else { "" };
                o.push_str(&format!("<option value=\"{}\"{}>{}</option>", v, sel, esc(label)));
            }
            format!("<select name=\"{}\">{}</select>", f.name, o)
        }
        Kind::Number => format!(
            "<input type=\"number\" step=\"any\" name=\"{}\" value=\"{}\">",
            f.name,
            esc(&cur)
        ),
        Kind::Text => format!("<input type=\"text\" name=\"{}\" value=\"{}\">", f.name, esc(&cur)),
    };
    format!(
        "<div class=\"row\"><div class=\"lbl\"><label for=\"{n}\">{l}</label>{h}</div><div class=\"ctl\">{i}</div></div>",
        n = f.name,
        l = esc(f.label),
        h = help,
        i = input
    )
}

fn render(app: &App, note: &str) -> String {
    let trace = std::env::var_os("GGX_TRACE").is_some();
    let (_, vars) = netcfg::read_config(&app.root).unwrap_or_default();
    if trace {
        eprintln!("[panel] config read: {} vars", vars.len());
    }
    let port = vars.get("DedicatedServerPort").map(|(_, v)| v.clone()).unwrap_or_else(|| "3555".into());
    let port_num: u16 = port.trim().parse().unwrap_or(3555);

    // The invite address only exists once Go live has managed to open the port.
    let join_html = match app
        .reach
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|r| r.join_address(port_num))
    {
        Some(addr) => {
            if tunnel_alive(app) {
                format!(
                    "<h2>Friends join with</h2><p class=\"addr\"><code>{}</code></p>\
                     <ol><li>They click <b>Join Game</b> next to your name in Steam.</li>\
                     <li>That is the whole thing: no files, nothing to install, nothing to type.</li></ol>\
                     <p style=\"margin:12px 0 0;color:var(--mut);font-size:13px\">Your router has the port open. \
                     If one friend still cannot connect, their own network is blocking outbound UDP.</p>",
                    esc(&addr)
                )
            } else {
                format!(
                    "<h2>Invite address</h2><p class=\"addr\"><code>{}</code></p>\
                     <p class=\"blurb\">Waiting for the game. Open GasGuzzlers Extreme and connect to \
                     <code>127.0.0.1</code>; the invite goes live the moment the game is running, and is \
                     withdrawn when you close it. Steam's Play button keeps working because nothing claims \
                     the game until then.</p>",
                    esc(&addr)
                )
            }
        }
        None => "<h2>Friends join with</h2>\
            <ol><li>They run <code>ggxnet agent</code> once - it can start with Windows.</li>\
            <li>They click <b>Join Game</b> next to your name in Steam.</li>\
            <li>If that misses: <b>Multiplayer &rarr; CONNECT TO IP &rarr; 127.0.0.1</b>.</li></ol>\
            <p style=\"margin:12px 0 0;color:var(--mut);font-size:13px\">Press <b>Go live</b> to try opening \
            your router automatically. If it cannot, the invite address stays hidden and friends need the kit.</p>"
            .to_string(),
    };

    let mut groups_html = String::new();
    groups_html.push_str(&format!(
        "<section class=\"card\"><h2>Players allowed in</h2><p class=\"blurb\">SteamID64 of each friend, comma separated. The tunnel pre-authorises these sessions.</p><div class=\"row\"><div class=\"lbl\"><label for=\"Peers\">Friend SteamIDs</label><small>Leave blank to only allow whoever sends you a packet first.</small></div><div class=\"ctl\"><input type=\"text\" name=\"Peers\" value=\"{}\"></div></div></section>",
        esc(&peers(&app.root))
    ));
    for g in GROUPS {
        let mut rows = String::new();
        for f in g.fields {
            rows.push_str(&render_field(f, &vars));
        }
        groups_html.push_str(&format!(
            "<section class=\"card\"><h2>{}</h2><p class=\"blurb\">{}</p>{}</section>",
            esc(g.title),
            esc(g.blurb),
            rows
        ));
    }
    let mut vote_rows = String::new();
    for f in VOTE_FIELDS {
        vote_rows.push_str(&render_field(f, &vars));
    }
    groups_html.push_str(&format!(
        "<section class=\"card\"><h2>Player votes</h2><p class=\"blurb\">Which changes players may put to a vote. {}</p>{}</section>",
        esc(netcfg::GAME_TYPE_NOTE),
        vote_rows
    ));

    let note_html = if note.is_empty() {
        String::new()
    } else {
        format!("<div class=\"note\">{}</div>", esc(note))
    };

    format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>GGXNet - GasGuzzlers server</title>
<style>
:root{{--bg:#12130f;--card:#1b1d17;--line:#2e3226;--tx:#e8e6dc;--mut:#9aa08c;--acc:#c8ff4d;--bad:#ff6b5e}}
*{{box-sizing:border-box}}
body{{margin:0;background:radial-gradient(1200px 600px at 20% -10%,#242a18,#0d0e0a 60%);color:var(--tx);font:15px/1.5 "Segoe UI",system-ui,sans-serif}}
header{{position:sticky;top:0;z-index:5;display:flex;gap:18px;align-items:center;justify-content:space-between;padding:14px 26px;background:#0f100c;border-bottom:1px solid var(--line)}}
h1{{font:700 20px/1.2 "Segoe UI";letter-spacing:.5px;margin:0}} h1 span{{color:var(--acc)}}
.wrap{{display:grid;grid-template-columns:1fr 340px;gap:22px;max-width:1180px;margin:22px auto;padding:0 22px 60px;align-items:start}}
.card{{background:var(--card);border:1px solid var(--line);border-radius:14px;padding:18px 20px;margin-bottom:18px}}
h2{{margin:0 0 4px;font-size:15px;text-transform:uppercase;letter-spacing:1.2px}}
.blurb{{margin:0 0 12px;color:var(--mut);font-size:13px}}
.row{{display:grid;grid-template-columns:1fr 240px;gap:14px;align-items:center;padding:9px 0;border-top:1px solid #23261d}}
.row:first-of-type{{border-top:0}}
.lbl label{{font-weight:600}} .lbl small{{display:block;color:var(--mut);font-size:12px;margin-top:2px}}
input[type=text],input[type=number],select{{width:100%;background:#101208;border:1px solid var(--line);color:var(--tx);border-radius:8px;padding:8px 10px;font:inherit}}
input:focus,select:focus{{outline:2px solid var(--acc);outline-offset:1px}}
.sw input{{display:none}}
.sw span{{display:block;width:46px;height:26px;border-radius:20px;background:#313628;position:relative;cursor:pointer;transition:.15s}}
.sw span::after{{content:"";position:absolute;top:3px;left:3px;width:20px;height:20px;border-radius:50%;background:#8e9680;transition:.15s}}
.sw input:checked+span{{background:#3f4a20}} .sw input:checked+span::after{{left:23px;background:var(--acc)}}
.actions{{display:flex;flex-wrap:wrap;gap:10px;margin-top:6px}}
button{{font:600 14px inherit;padding:10px 16px;border-radius:9px;border:1px solid var(--line);background:#22261a;color:var(--tx);cursor:pointer}}
button.primary{{background:var(--acc);color:#111;border-color:var(--acc)}}
button.danger{{background:#2a1a17;border-color:#4a2a24;color:#ffb3aa}}
button:hover{{filter:brightness(1.12)}}
.note{{background:#20301a;border:1px solid #3d5a22;color:#d8ffb0;padding:10px 14px;border-radius:10px;margin-bottom:16px}}
aside .card{{position:sticky;top:76px}}
code{{background:#0e1009;padding:2px 6px;border-radius:5px;font-family:Consolas,monospace;font-size:13px}}
.ok{{color:var(--acc);font-weight:600}} .bad{{color:var(--bad);font-weight:600}}
.addr code{{display:block;padding:10px 12px;background:#0e1009;border:1px solid #3d5a22;color:var(--acc);font-size:16px}}
ol{{padding-left:18px;margin:8px 0}} li{{margin:6px 0;font-size:13px;color:#cfd3c4}}
@media(max-width:900px){{.wrap{{grid-template-columns:1fr}}aside .card{{position:static}}}}
</style></head><body>
<header><h1>GGX<span>Net</span> &middot; GasGuzzlers Extreme</h1>
<form method="post"><button class="danger" name="then" value="stop">Stop everything</button></form></header>
<div class="wrap"><main>
{note}
<form method="post">
{groups}
<div class="card actions">
<button class="primary" name="then" value="go">Go live</button>
<button name="then" value="save">Save settings</button>
<button name="then" value="stop">Stop</button>
</div>
</form>
</main>
<aside><section class="card">
<h2>Live status</h2>
<p style="margin:6px 0 14px">{steam}</p>
{join}
<p style="margin:12px 0 0;color:var(--mut);font-size:13px">Game port <code>{port}</code>.<br>Settings file <code>{cfg}</code></p>
</section></aside></div></body></html>"#,
        note = note_html,
        groups = groups_html,
        steam = {
            if trace {
                eprintln!("[panel] steam status");
            }
            steam_status(app)
        },
        port = esc(&port),
        cfg = esc(&netcfg::config_label(&app.root)),
        join = join_html
    )
}

/// Make sure `steam_appid.txt` exists next to whatever DLL we will load.
pub fn prepare(_root: &Path) {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() {
            let p = d.join("steam_appid.txt");
            if !p.exists() {
                let _ = std::fs::write(p, "243800\n");
            }
        }
    }
}

pub fn open_browser(url: &str) {
    let _ = Command::new("cmd").args(["/C", "start", "", url]).spawn();
}

