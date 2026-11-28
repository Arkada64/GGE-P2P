//! Join-side tunnel: binds a loopback UDP port and forwards it to the host peer.
//!
//! Kept separate from `run_join` in tunnel.rs so the socket handling can stay in a
//! single thread: the game only ever has one talker and blocking on two sources in
//! sequence adds avoidable latency.
//!
//! `serve` exists for the resident agent: it may already own the socket and hold the
//! game's first datagram before it knows who the host is, so binding and the loop are
//! separate steps.

use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crate::steam::PeerId;
use crate::tunnel::Link;

pub fn run(link: Arc<dyn Link>, host_peer: PeerId, local_port: u16, stop: Arc<AtomicBool>) -> io::Result<()> {
    let sock = UdpSocket::bind(("127.0.0.1", local_port))?;
    serve(sock, link, host_peer, None, None, stop)
}

/// Forward between `sock` and the host peer. `game`/`pending` carry a datagram that
/// arrived before the link existed, so the first packet is not thrown away.
pub fn serve(
    sock: UdpSocket,
    link: Arc<dyn Link>,
    host_peer: PeerId,
    mut game: Option<SocketAddr>,
    pending: Option<Vec<u8>>,
    stop: Arc<AtomicBool>,
) -> io::Result<()> {
    // A small blocking timeout keeps the loop at a sane cadence: the old Steam SDK
    // does not like being polled thousands of times a second.
    sock.set_read_timeout(Some(Duration::from_millis(5)))?;

    if let Some(p) = pending {
        if let Err(e) = link.send(host_peer, &p) {
            eprintln!("[join] send failed: {e}");
        }
    }

    // Steam callbacks are pumped inline: the old SDK faults when RunCallbacks is
    // driven from a thread other than the one that ran SteamAPI_Init.
    let mut buf = [0u8; 2048];
    let trace = std::env::var_os("GGX_TRACE").is_some();
    let mut it: u64 = 0;

    while !stop.load(Ordering::Relaxed) {
        it += 1;
        if trace && it < 8 {
            eprintln!("[join] iter {it}");
        }
        link.pump();
        if trace && it < 8 {
            eprintln!("[join] pumped");
        }

        // Peer -> game
        let mut received = false;
        while let Some((_peer, data)) = link.poll() {
            if let Some(g) = game {
                let _ = sock.send_to(&data, g);
            }
            received = true;
        }
        if trace && it < 8 {
            eprintln!("[join] polled");
        }

        // Game -> peer
        match sock.recv_from(&mut buf) {
            Ok((n, src)) => {
                game = Some(src);
                if let Err(e) = link.send(host_peer, &buf[..n]) {
                    eprintln!("[join] send failed: {e}");
                }
            }
            Err(ref e)
                if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::TimedOut => {}
            Err(e) => return Err(e),
        }

        if !received {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    Ok(())
}
