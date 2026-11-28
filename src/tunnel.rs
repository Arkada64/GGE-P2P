//! Datagram tunnel: bridges the game's UDP traffic onto a peer-to-peer link.
//!
//! Role `host`  : reaches the local dedicated server (127.0.0.1:DedicatedServerPort)
//!                and fans the traffic out to one local UDP socket per remote peer,
//!                so the ENet server keeps a separate connection per player.
//! Role `join`  : listens on 127.0.0.1:<local-port> and forwards everything to the
//!                host peer, which is what the in-game "CONNECT TO IP" dialog uses.

use std::collections::HashMap;
use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::steam::PeerId;

/// A bidirectional datagram link that addresses individual peers.
pub trait Link: Send + Sync {
    fn send(&self, peer: PeerId, data: &[u8]) -> io::Result<()>;
    /// Non-blocking poll; `None` when nothing is queued.
    fn poll(&self) -> Option<(PeerId, Vec<u8>)>;
    fn name(&self) -> &'static str;
    fn local_id(&self) -> PeerId;
    fn pump(&self) {}
    /// Pre-authorise a peer's session. No-op for links that need no handshake.
    fn accept(&self, _peer: PeerId) {}
}

// ---------------------------------------------------------------- loopback

/// In-memory hub used by the self-test: many endpoints, addressed by peer id.
pub struct Net {
    inboxes: Mutex<HashMap<PeerId, Vec<(PeerId, Vec<u8>)>>>,
}

impl Net {
    pub fn new() -> Arc<Net> {
        Arc::new(Net { inboxes: Mutex::new(HashMap::new()) })
    }

    pub fn endpoint(self: &Arc<Self>, id: PeerId) -> Arc<Loopback> {
        self.inboxes.lock().unwrap().entry(id).or_default();
        Arc::new(Loopback { me: id, net: self.clone() })
    }
}

pub struct Loopback {
    me: PeerId,
    net: Arc<Net>,
}

impl Link for Loopback {
    fn send(&self, peer: PeerId, data: &[u8]) -> io::Result<()> {
        let mut boxes = self.net.inboxes.lock().unwrap();
        match boxes.get_mut(&peer) {
            Some(q) => q.push((self.me, data.to_vec())),
            None => return Err(io::Error::new(io::ErrorKind::NotFound, "no such peer")),
        }
        Ok(())
    }

    fn poll(&self) -> Option<(PeerId, Vec<u8>)> {
        let mut boxes = self.net.inboxes.lock().unwrap();
        let q = boxes.get_mut(&self.me)?;
        if q.is_empty() {
            None
        } else {
            Some(q.remove(0))
        }
    }

    fn name(&self) -> &'static str {
        "loopback"
    }

    fn local_id(&self) -> PeerId {
        self.me
    }
}

// ------------------------------------------------------------------- steam

pub struct SteamLink {
    steam: crate::steam::Steam,
}

impl SteamLink {
    pub fn new(steam: crate::steam::Steam) -> Self {
        SteamLink { steam }
    }
}

impl Link for SteamLink {
    fn send(&self, peer: PeerId, data: &[u8]) -> io::Result<()> {
        self.steam.send(peer, data).map_err(|e| io::Error::new(io::ErrorKind::Other, e))
    }

    fn poll(&self) -> Option<(PeerId, Vec<u8>)> {
        self.steam.poll()
    }

    fn name(&self) -> &'static str {
        "steam"
    }

    fn local_id(&self) -> PeerId {
        self.steam.steam_id()
    }

    fn accept(&self, peer: PeerId) {
        self.steam.accept(peer);
    }

    fn pump(&self) {
        // Enabled when the SDK build can take it; the game's 2013 DLL faults inside
        // RunCallbacks, so there we fall back to explicit session acceptance.
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let on = *ON.get_or_init(|| {
            self.steam.callbacks_safe() || std::env::var_os("GGX_STEAM_CALLBACKS").is_some()
        });
        if on {
            self.steam.callbacks();
        }
    }
}

// ------------------------------------------------------------------ tunnels

/// Host side: one ephemeral UDP socket per peer, all pointed at the game server.
///
/// Steam callbacks are pumped from this loop rather than a helper thread: the old
/// SDK's `RunCallbacks` faults when driven off the thread that ran `SteamAPI_Init`.
pub fn run_host(
    link: Arc<dyn Link>,
    server: SocketAddr,
    allow: Vec<PeerId>,
    stop: Arc<AtomicBool>,
) -> io::Result<()> {
    let peers: Arc<Mutex<HashMap<PeerId, Arc<UdpSocket>>>> = Arc::new(Mutex::new(HashMap::new()));
    let mut tick: u32 = 0;

    while !stop.load(Ordering::Relaxed) {
        link.pump();
        // Re-assert allowed sessions a few times a second so a peer that starts
        // after us still gets accepted without relying on Steam's callback pump.
        if tick % 50 == 0 {
            for p in &allow {
                link.accept(*p);
            }
        }
        tick = tick.wrapping_add(1);
        let Some((peer, data)) = link.poll() else {
            thread::sleep(Duration::from_millis(2));
            continue;
        };

        let sock = {
            let mut map = peers.lock().unwrap();
            if let Some(s) = map.get(&peer) {
                s.clone()
            } else {
                let s = Arc::new(UdpSocket::bind(("127.0.0.1", 0))?);
                s.set_read_timeout(Some(Duration::from_millis(200)))?;
                map.insert(peer, s.clone());

                // Replies from the game server flow back to this peer.
                let back = link.clone();
                let s2 = s.clone();
                let stop2 = stop.clone();
                thread::spawn(move || {
                    let mut buf = [0u8; 2048];
                    while !stop2.load(Ordering::Relaxed) {
                        match s2.recv_from(&mut buf) {
                            Ok((n, _)) => {
                                let _ = back.send(peer, &buf[..n]);
                            }
                            Err(ref e)
                                if e.kind() == io::ErrorKind::WouldBlock
                                    || e.kind() == io::ErrorKind::TimedOut => {}
                            Err(_) => break,
                        }
                    }
                });
                s
            }
        };
        let _ = sock.send_to(&data, server);
    }
    Ok(())
}

// ------------------------------------------------------------------ selftest

/// End-to-end proof that the relay keeps peer streams separate: two simulated
/// game clients talk to one simulated ENet server through the full tunnel pair.
pub fn selftest() -> Result<String, String> {
    let net = Net::new();
    let host_link = net.endpoint(1);
    let join_a = net.endpoint(2);
    let join_b = net.endpoint(3);

    // Simulated game server: echoes the datagram with a per-socket tag.
    let server = UdpSocket::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?;
    let server_addr = server.local_addr().map_err(|e| e.to_string())?;
    let srv_sock = Arc::new(server);
    let srv_stop = Arc::new(AtomicBool::new(false));
    {
        let s = srv_sock.clone();
        let st = srv_stop.clone();
        thread::spawn(move || {
            let mut buf = [0u8; 2048];
            while !st.load(Ordering::Relaxed) {
                if let Ok((n, src)) = s.recv_from(&mut buf) {
                    let mut out = b"echo:".to_vec();
                    out.extend_from_slice(&buf[..n]);
                    let _ = s.send_to(&out, src);
                }
            }
        });
    }

    let stop = Arc::new(AtomicBool::new(false));
    {
        let st = stop.clone();
        let link: Arc<dyn Link> = host_link.clone();
        thread::spawn(move || {
            let _ = run_host(link, server_addr, Vec::new(), st);
        });
    }

    let port_a = 48111u16;
    let port_b = 48112u16;
    {
        let st = stop.clone();
        let link: Arc<dyn Link> = join_a.clone();
        thread::spawn(move || {
            let _ = crate::joinlink::run(link, 1, port_a, st);
        });
    }
    {
        let st = stop.clone();
        let link: Arc<dyn Link> = join_b.clone();
        thread::spawn(move || {
            let _ = crate::joinlink::run(link, 1, port_b, st);
        });
    }
    thread::sleep(Duration::from_millis(300));

    let probe = |port: u16, tag: &str| -> Result<String, String> {
        let c = UdpSocket::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?;
        c.set_read_timeout(Some(Duration::from_secs(2))).map_err(|e| e.to_string())?;
        let msg = format!("{}-{}", tag, "x".repeat(40));
        c.send_to(msg.as_bytes(), ("127.0.0.1", port)).map_err(|e| e.to_string())?;
        let mut buf = [0u8; 2048];
        let (n, _) = c.recv_from(&mut buf).map_err(|e| format!("no reply: {e}"))?;
        let got = String::from_utf8_lossy(&buf[..n]).to_string();
        if got == format!("echo:{msg}") {
            Ok(got)
        } else {
            Err(format!("unexpected reply {got:?}"))
        }
    };

    let a1 = probe(port_a, "clientA");
    let b1 = probe(port_b, "clientB");
    // A big datagram exercises the reliable path (>1200 bytes on Steam).
    let big = {
        let c = UdpSocket::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?;
        c.set_read_timeout(Some(Duration::from_secs(2))).map_err(|e| e.to_string())?;
        let payload = "y".repeat(1900);
        c.send_to(payload.as_bytes(), ("127.0.0.1", port_a)).map_err(|e| e.to_string())?;
        let mut buf = [0u8; 2048];
        let (n, _) = c.recv_from(&mut buf).map_err(|e| format!("big: no reply: {e}"))?;
        n
    };

    stop.store(true, Ordering::Relaxed);
    srv_stop.store(true, Ordering::Relaxed);

    a1.map_err(|e| format!("client A: {e}"))?;
    b1.map_err(|e| format!("client B: {e}"))?;
    if big != 1900 + 5 {
        return Err(format!("big datagram round-trip mismatch ({big} bytes)"));
    }
    Ok(format!(
        "PASS  two isolated peer streams + {big}-byte datagram relayed through the tunnel"
    ))
}
