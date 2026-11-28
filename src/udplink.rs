//! Direct UDP link between two ggxnet processes.
//!
//! This carries the same datagrams a Steam peer would, over plain sockets, so the
//! whole tunnel can be exercised on a single machine (or across the internet when
//! one side has a reachable address). It is also the fallback transport if Steam
//! P2P turns out to be unavailable for this app id.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use crate::steam::PeerId;
use crate::tunnel::Link;

pub struct UdpLink {
    sock: UdpSocket,
    /// Set on the join side: every datagram goes to this address.
    remote: Option<SocketAddr>,
    /// Host side: peer id -> where that peer lives.
    peers: Mutex<HashMap<PeerId, SocketAddr>>,
    next: AtomicU64,
}

fn id_for(addr: &SocketAddr) -> PeerId {
    // Stable pseudo-id per source address, tagged high so it never collides with a
    // real SteamID64 range (which is far below 2^63).
    let mut h = std::collections::hash_map::DefaultHasher::new();
    addr.hash(&mut h);
    (1u64 << 63) | (h.finish() & 0x7fff_ffff_ffff_ffff)
}

impl UdpLink {
    pub fn host(bind: SocketAddr) -> io::Result<UdpLink> {
        let sock = UdpSocket::bind(bind)?;
        sock.set_nonblocking(true)?;
        Ok(UdpLink { sock, remote: None, peers: Mutex::new(HashMap::new()), next: AtomicU64::new(1) })
    }

    pub fn join(remote: SocketAddr) -> io::Result<UdpLink> {
        let sock = UdpSocket::bind(("127.0.0.1", 0))?;
        sock.set_nonblocking(true)?;
        Ok(UdpLink { sock, remote: Some(remote), peers: Mutex::new(HashMap::new()), next: AtomicU64::new(1) })
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.sock.local_addr()
    }
}

impl Link for UdpLink {
    fn send(&self, peer: PeerId, data: &[u8]) -> io::Result<()> {
        let dest = match self.remote {
            Some(r) => r,
            None => match self.peers.lock().unwrap().get(&peer) {
                Some(a) => *a,
                None => return Err(io::Error::new(io::ErrorKind::NotFound, "unknown peer")),
            },
        };
        self.sock.send_to(data, dest)?;
        Ok(())
    }

    fn poll(&self) -> Option<(PeerId, Vec<u8>)> {
        let mut buf = [0u8; 2048];
        match self.sock.recv_from(&mut buf) {
            Ok((n, src)) => {
                let id = match self.remote {
                    Some(_) => 1,
                    None => {
                        let mut peers = self.peers.lock().unwrap();
                        if let Some((id, _)) = peers.iter().find(|(_, a)| **a == src) {
                            *id
                        } else {
                            let id = id_for(&src) ^ self.next.fetch_add(1, Ordering::Relaxed);
                            peers.insert(id, src);
                            id
                        }
                    }
                };
                Some((id, buf[..n].to_vec()))
            }
            Err(_) => None,
        }
    }

    fn name(&self) -> &'static str {
        "udp"
    }

    fn local_id(&self) -> PeerId {
        self.sock.local_addr().ok().map(|a| id_for(&a)).unwrap_or(0)
    }
}
