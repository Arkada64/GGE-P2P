//! Make the game's UDP port dialable from the internet, so a Steam invite works
//! with nothing installed on the joiner's side.
//!
//! Work order:
//!
//!   1. LAN address and default gateway (Winsock trick + `GetBestRoute`).
//!   2. SSDP discovery of the router, read its description, ask for the WAN
//!      address, then add a UDP port mapping through `WANIPConnection`.
//!   3. If the router speaks no UPnP, try NAT-PMP (RFC 6886) on the gateway.
//!   4. Ask STUN what the internet actually sees, so a double NAT shows up as a
//!      warning instead of an address that silently never connects.
//!
//! Plain std plus three Winsock-era calls. No crates.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

const SSDP_ADDR: (&str, u16) = ("239.255.255.250", 1900);
const STUN_SERVERS: [(&str, u16); 2] = [("stun.l.google.com", 19302), ("stun1.l.google.com", 19302)];
const NATPMP_PORT: u16 = 5351;

pub struct Report {
    pub lan_ip: Option<Ipv4Addr>,
    pub gateway: Option<Ipv4Addr>,
    /// What the router says the internet-facing address is.
    pub wan_ip: Option<IpAddr>,
    /// What STUN actually saw. Different from `wan_ip` means double NAT.
    pub public_ip: Option<IpAddr>,
    pub mapped: bool,
    /// STUN was asked from the very port an invite would point at, and the internet
    /// reported that port back. This is the difference between "the router said yes"
    /// and "a stranger can actually reach it".
    pub verified: bool,
    pub method: Option<&'static str>,
    pub notes: Vec<String>,
}

impl Report {
    /// The address to put in the Steam invite, if a stranger could dial it.
    pub fn join_address(&self, port: u16) -> Option<String> {
        if !self.mapped {
            return None;
        }
        if self.verified {
            if let Some(p) = self.public_ip {
                return Some(format!("{p}:{port}"));
            }
        }
        let ip = match (self.wan_ip, self.public_ip) {
            (Some(w), Some(p)) if w != p => return None,
            (_, Some(p)) => p,
            (Some(w), None) => w,
            (None, None) => return None,
        };
        if is_private(&ip) {
            return None;
        }
        Some(format!("{ip}:{port}"))
    }

    pub fn advice(&self) -> String {
        if let Some(ip) = self.wan_ip {
            if let Some(p) = self.public_ip {
                if ip != p {
                    return format!(
                        "your router's WAN address is {ip} but the internet sees {p}, so you are behind \
                         a second NAT (CGNAT). No port mapping can fix that: friends need the join kit."
                    );
                }
            }
        }
        if !self.mapped {
            return "could not ask your router to open the port. Friends need the join kit, \
                    or forward UDP yourself."
                .into();
        }
        "the port is open but no public address could be confirmed; test with a friend.".into()
    }

    pub fn lines(&self, port: u16) -> Vec<String> {
        let mut out = Vec::new();
        out.push(format!(
            "LAN          {}",
            self.lan_ip.map(|i| i.to_string()).unwrap_or_else(|| "unknown".into())
        ));
        out.push(format!(
            "router       {}",
            self.gateway.map(|i| i.to_string()).unwrap_or_else(|| "unknown".into())
        ));
        out.push(format!(
            "router WAN   {}",
            self.wan_ip.map(|i| i.to_string()).unwrap_or_else(|| "unknown".into())
        ));
        out.push(format!(
            "internet sees {}",
            self.public_ip.map(|i| i.to_string()).unwrap_or_else(|| "unknown".into())
        ));
        out.push(format!(
            "port mapping {}",
            match (self.mapped, self.method) {
                (true, Some(m)) => format!("added via {m}"),
                (true, None) => "added".into(),
                (false, _) => "not added".into(),
            }
        ));
        out.push(format!(
            "port {port} reachable from the internet: {}",
            if self.verified { "yes" } else { "unconfirmed" }
        ));
        for n in &self.notes {
            out.push(format!("note         {n}"));
        }
        out
    }
}

pub fn probe(port: u16) -> Report {
    let lan_ip = local_ipv4();
    let gateway = default_gateway();
    let mut notes = Vec::new();
    let mut mapped = false;
    let mut method = None;
    let mut wan_ip: Option<IpAddr> = None;

    let mut igd = None;
    match ssdp_locations() {
        Ok(locs) if !locs.is_empty() => {
            for loc in &locs {
                match igd_from_location(loc) {
                    Ok(d) => {
                        igd = Some(d);
                        break;
                    }
                    Err(e) => notes.push(format!("router at {loc}: {e}")),
                }
            }
        }
        Ok(_) => notes.push("no UPnP router answered the discovery".into()),
        Err(e) => notes.push(format!("UPnP discovery: {e}")),
    }

    if let Some(igd) = &igd {
        match igd.external_ip() {
            Ok(ip) => wan_ip = Some(ip),
            Err(e) => notes.push(format!("router would not report its WAN address: {e}")),
        }
        match igd.add_mapping(port, lan_ip) {
            Ok(()) => {
                mapped = true;
                method = Some("UPnP");
            }
            Err(e) => notes.push(format!("UPnP mapping: {e}")),
        }
    }

    if !mapped {
        if let Some(gw) = gateway {
            match natpmp_map(gw, port) {
                Ok(ip) => {
                    mapped = true;
                    method = Some("NAT-PMP");
                    if wan_ip.is_none() {
                        wan_ip = ip;
                    }
                }
                Err(e) => notes.push(format!("NAT-PMP: {e}")),
            }
        }
    }

    // Only worth a lookup when the router did not answer, or to spot double NAT.
    let mut public_ip = stun_public_ip();

    // Definitive check: ask STUN from the exact port an invite would point at. If the
    // internet hands that port back, the mapping is real and dialable. Skipped when
    // the game server already owns the port.
    let mut verified = false;
    if mapped {
        if let Some(m) = stun_from_port(port) {
            if m.port() == port && !is_private(&m.ip()) {
                verified = true;
                public_ip = Some(m.ip());
            } else {
                notes.push(format!(
                    "the internet sees this machine on port {} instead of {port}; something else may \
                     be mapping that port",
                    m.port()
                ));
            }
        }
    }

    Report { lan_ip, gateway, wan_ip, public_ip, mapped, verified, method, notes }
}

/// Ask a router we already mapped a port on to remove it again.
#[allow(dead_code)]
pub fn unmap(port: u16) {
    if let Ok(locs) = ssdp_locations() {
        for loc in locs {
            if let Ok(igd) = igd_from_location(&loc) {
                let _ = igd.delete_mapping(port);
                return;
            }
        }
    }
}

// ---------------------------------------------------------------- local network

/// The address this machine would use to reach the internet. Connecting a UDP
/// socket sends nothing, it only makes the routing table pick a source address.
fn local_ipv4() -> Option<Ipv4Addr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect(("8.8.8.8", 80)).ok()?;
    match s.local_addr().ok()?.ip() {
        IpAddr::V4(v4) if !v4.is_unspecified() => Some(v4),
        _ => None,
    }
}

#[repr(C)]
#[derive(Default)]
struct MibIpForwardRow {
    dest: u32,
    mask: u32,
    policy: u32,
    next_hop: u32,
    if_index: u32,
    kind: u32,
    proto: u32,
    age: u32,
    next_hop_as: u32,
    metric1: u32,
    metric2: u32,
    metric3: u32,
    metric4: u32,
    metric5: u32,
}

fn default_gateway() -> Option<Ipv4Addr> {
    #[link(name = "iphlpapi")]
    extern "system" {
        fn GetBestRoute(dest: u32, source: u32, row: *mut MibIpForwardRow) -> u32;
    }
    let mut row = MibIpForwardRow::default();
    // 8.8.8.8, already in network byte order.
    let rc = unsafe { GetBestRoute(0x0808_0808, 0, &mut row) };
    if rc != 0 || row.next_hop == 0 {
        return None;
    }
    // The forwarding table stores the address in network byte order, so the DWORD
    // reads back byte-swapped on x86.
    Some(Ipv4Addr::from(row.next_hop.to_le_bytes()))
}

pub fn is_private(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_private() || v4.is_loopback() || v4.is_link_local() || is_cgnat(v4)
        }
        IpAddr::V6(v6) => v6.is_loopback(),
    }
}

fn is_cgnat(v4: &Ipv4Addr) -> bool {
    let o = v4.octets();
    o[0] == 100 && (64..128).contains(&o[1])
}

// ------------------------------------------------------------------------- SSDP

fn ssdp_locations() -> Result<Vec<String>, String> {
    let sock = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    sock.set_read_timeout(Some(Duration::from_millis(250))).ok();
    sock.set_write_timeout(Some(Duration::from_millis(500))).ok();

    for st in [
        "urn:schemas-upnp-org:device:InternetGatewayDevice:1",
        "urn:schemas-upnp-org:service:WANIPConnection:1",
        "urn:schemas-upnp-org:device:InternetGatewayDevice:2",
    ] {
        let msg = format!(
            "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 1\r\nST: {st}\r\n\r\n"
        );
        // A missing router is not an error: multicast goes nowhere.
        let _ = sock.send_to(msg.as_bytes(), SSDP_ADDR);
    }

    let mut found: Vec<String> = Vec::new();
    let mut buf = [0u8; 2048];
    let deadline = Instant::now() + Duration::from_millis(1200);
    while Instant::now() < deadline {
        match sock.recv_from(&mut buf) {
            Ok((n, _)) => {
                let text = String::from_utf8_lossy(&buf[..n]).to_string();
                for line in text.lines() {
                    let Some((k, v)) = line.split_once(':') else { continue };
                    if k.trim().eq_ignore_ascii_case("location") {
                        let loc = v.trim().to_string();
                        if !loc.is_empty() && !found.contains(&loc) {
                            found.push(loc);
                        }
                    }
                }
            }
            Err(_) => break,
        }
    }
    Ok(found)
}

// ------------------------------------------------------------------ UPnP / SOAP

struct Igd {
    host: String,
    port: u16,
    control: String,
    service: String,
}

fn split_http(url: &str) -> Result<(String, u16, String), String> {
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("HTTP://"))
        .ok_or_else(|| format!("not an http url: {url}"))?;
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse::<u16>().map_err(|_| "bad port")?),
        None => (authority.to_string(), 80),
    };
    Ok((host, port, path.to_string()))
}

fn igd_from_location(location: &str) -> Result<Igd, String> {
    let (host, port, path) = split_http(location)?;
    let req = format!("GET {path} HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\n\r\n");
    let (code, xml) = http(&host, port, &req)?;
    if code != 200 {
        return Err(format!("description returned HTTP {code}"));
    }
    for kind in ["WANIPConnection", "WANPPPConnection"] {
        let Some(block) = service_block(&xml, kind) else { continue };
        let Some(control) = tag(block, "controlURL") else { continue };
        let service = tag(block, "serviceType")
            .unwrap_or_else(|| format!("urn:schemas-upnp-org:service:{kind}:1"));
        let control = resolve_url(location, control.trim());
        return Ok(Igd { host, port, control, service });
    }
    Err("no WAN connection service in the description".into())
}

fn resolve_url(base: &str, link: &str) -> String {
    if link.starts_with("http://") {
        let Ok((h, p, path)) = split_http(link) else { return link.to_string() };
        let _ = (h, p);
        return path;
    }
    let path = base
        .strip_prefix("http://")
        .and_then(|rest| rest.find('/').map(|i| &rest[i..]))
        .unwrap_or("/");
    // Relative links are resolved against the description's directory, which is
    // how every consumer IGD in the wild does it.
    if link.starts_with('/') {
        link.to_string()
    } else {
        format!("{}/{}", path.trim_end_matches('/'), link.trim_start_matches('/'))
    }
}

impl Igd {
    fn soap(&self, action: &str, inner: &str) -> Result<(u16, String), String> {
        let body = format!(
            "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" \
             s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{action} \
             xmlns:u=\"{svc}\">{inner}</u:{action}></s:Body></s:Envelope>",
            svc = self.service
        );
        let req = format!(
            "POST {path} HTTP/1.1\r\nHost: {host}:{port}\r\nContent-Type: text/xml; charset=\"utf-8\"\r\n\
             SOAPAction: \"{svc}#{action}\"\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n{body}",
            path = self.control,
            host = self.host,
            port = self.port,
            svc = self.service,
            len = body.len(),
            body = body
        );
        http(&self.host, self.port, &req)
    }

    fn external_ip(&self) -> Result<IpAddr, String> {
        let (code, text) = self.soap("GetExternalIPAddress", "")?;
        if code != 200 {
            return Err(soap_error(&text).unwrap_or_else(|| format!("HTTP {code}")));
        }
        tag(&text, "NewExternalIPAddress")
            .ok_or_else(|| "no address in the reply".to_string())?
            .trim()
            .parse()
            .map_err(|_| "router returned an unparsable address".to_string())
    }

    fn add_mapping(&self, port: u16, lan: Option<Ipv4Addr>) -> Result<(), String> {
        let ip = lan.ok_or_else(|| "no LAN address to map to".to_string())?;
        let inner = format!(
            "<NewRemoteHost></NewRemoteHost><NewExternalPort>{port}</NewExternalPort>\
             <NewProtocol>UDP</NewProtocol><NewInternalPort>{port}</NewInternalPort>\
             <NewInternalClient>{ip}</NewInternalClient><NewEnabled>1</NewEnabled>\
             <NewPortMappingDescription>GGXNet</NewPortMappingDescription>\
             <NewLeaseDuration>0</NewLeaseDuration>"
        );
        let (code, text) = self.soap("AddPortMapping", &inner)?;
        if code != 200 || text.contains("<errorCode>") {
            return Err(soap_error(&text).unwrap_or_else(|| format!("HTTP {code}")));
        }
        Ok(())
    }

    fn delete_mapping(&self, port: u16) -> Result<(), String> {
        let inner = format!(
            "<NewRemoteHost></NewRemoteHost><NewExternalPort>{port}</NewExternalPort>\
             <NewProtocol>UDP</NewProtocol>"
        );
        let (code, _) = self.soap("DeletePortMapping", &inner)?;
        if code != 200 {
            return Err(format!("HTTP {code}"));
        }
        Ok(())
    }
}

fn soap_error(text: &str) -> Option<String> {
    let desc = tag(text, "errorDescription")
        .or_else(|| tag(text, "errorCode"))?
        .trim()
        .to_string();
    Some(format!("router refused: {desc}"))
}

// -------------------------------------------------------------------- NAT-PMP

fn natpmp_map(gw: Ipv4Addr, port: u16) -> Result<Option<IpAddr>, String> {
    let sock = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    sock.set_read_timeout(Some(Duration::from_millis(700))).ok();
    let target = SocketAddr::new(IpAddr::V4(gw), NATPMP_PORT);

    let mut public = None;
    if sock.send_to(&[0u8, 0u8], target).is_ok() {
        let mut buf = [0u8; 64];
        if let Ok((n, _)) = sock.recv_from(&mut buf) {
            if n >= 12 && buf[1] == 128 && buf[2] == 0 && buf[3] == 0 {
                public = Some(IpAddr::V4(Ipv4Addr::new(buf[8], buf[9], buf[10], buf[11])));
            }
        }
    }

    // Lifetime 7200s; the panel re-runs this every time it goes live.
    let mut req = [0u8; 12];
    req[1] = 1; // map UDP
    req[4..6].copy_from_slice(&port.to_be_bytes());
    req[6..8].copy_from_slice(&port.to_be_bytes());
    req[8..12].copy_from_slice(&7200u32.to_be_bytes());
    sock.send_to(&req, target).map_err(|e| format!("send: {e}"))?;

    let mut buf = [0u8; 64];
    let (n, _) = sock.recv_from(&mut buf).map_err(|e| format!("no reply: {e}"))?;
    if n < 16 || buf[1] != 129 {
        return Err("unexpected reply".into());
    }
    let result = u16::from_be_bytes([buf[2], buf[3]]);
    if result != 0 {
        return Err(format!("result code {result}"));
    }
    Ok(public)
}

// ------------------------------------------------------------------------ STUN

fn stun_server() -> Option<SocketAddr> {
    for (host, port) in STUN_SERVERS {
        let Ok(addrs) = (host, port).to_socket_addrs() else { continue };
        if let Some(addr) = addrs.filter(|a| a.is_ipv4()).next() {
            return Some(addr);
        }
    }
    None
}

fn stun_public_ip() -> Option<IpAddr> {
    let addr = stun_server()?;
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.set_read_timeout(Some(Duration::from_millis(1200))).ok();
    stun_with(&sock, addr).map(|m| m.ip())
}

/// STUN from a specific local port, so the answer reflects that port's mapping.
fn stun_from_port(port: u16) -> Option<SocketAddr> {
    let addr = stun_server()?;
    let sock = UdpSocket::bind(("0.0.0.0", port)).ok()?;
    sock.set_read_timeout(Some(Duration::from_millis(1200))).ok();
    stun_with(&sock, addr)
}

fn stun_with(sock: &UdpSocket, addr: SocketAddr) -> Option<SocketAddr> {
    let mut req = [0u8; 20];
    req[1] = 0x01; // binding request
    req[4..8].copy_from_slice(&0x2112_A442u32.to_be_bytes());
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    req[8..20].copy_from_slice(&nanos.to_le_bytes()[..12]);
    sock.send_to(&req, addr).ok()?;

    let mut buf = [0u8; 512];
    let (n, _) = sock.recv_from(&mut buf).ok()?;
    parse_stun(&buf[..n])
}

fn parse_stun(pkt: &[u8]) -> Option<SocketAddr> {
    if pkt.len() < 20 || pkt[1] != 0x01 {
        return None;
    }
    if u32::from_be_bytes([pkt[4], pkt[5], pkt[6], pkt[7]]) != 0x2112_A442 {
        return None;
    }
    let len = u16::from_be_bytes([pkt[2], pkt[3]]) as usize;
    let end = (20 + len).min(pkt.len());
    let mut off = 20;
    while off + 4 <= end {
        let kind = u16::from_be_bytes([pkt[off], pkt[off + 1]]);
        let alen = u16::from_be_bytes([pkt[off + 2], pkt[off + 3]]) as usize;
        let body = off + 4;
        if body + alen > pkt.len() {
            return None;
        }
        match kind {
            0x0020 if alen >= 8 && pkt[body + 1] == 0x01 => {
                // XOR-MAPPED-ADDRESS
                let port = u16::from_be_bytes([pkt[body + 2], pkt[body + 3]]) ^ 0x2112;
                let ip = u32::from_be_bytes([pkt[body + 4], pkt[body + 5], pkt[body + 6], pkt[body + 7]])
                    ^ 0x2112_A442;
                return Some(SocketAddr::new(
                    IpAddr::V4(Ipv4Addr::from(ip.to_be_bytes())),
                    port,
                ));
            }
            0x0001 if alen >= 8 && pkt[body + 1] == 0x01 => {
                let port = u16::from_be_bytes([pkt[body + 2], pkt[body + 3]]);
                let ip = u32::from_be_bytes([pkt[body + 4], pkt[body + 5], pkt[body + 6], pkt[body + 7]]);
                return Some(SocketAddr::new(
                    IpAddr::V4(Ipv4Addr::from(ip.to_be_bytes())),
                    port,
                ));
            }
            _ => {}
        }
        off = body + alen + ((4 - (alen % 4)) % 4);
    }
    None
}

// ------------------------------------------------------------------- HTTP bits

fn http(host: &str, port: u16, request: &str) -> Result<(u16, String), String> {
    let mut s = TcpStream::connect((host, port))
        .map_err(|e| format!("connect {host}:{port}: {e}"))?;
    s.set_read_timeout(Some(Duration::from_millis(1500))).ok();
    s.set_write_timeout(Some(Duration::from_millis(1500))).ok();
    s.write_all(request.as_bytes()).map_err(|e| e.to_string())?;

    let mut raw = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        match s.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                raw.extend_from_slice(&buf[..n]);
                if raw.len() > 512 * 1024 {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    let text = String::from_utf8_lossy(&raw).to_string();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((text.as_str(), ""));
    let code = head
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    let chunked = head.to_ascii_lowercase().contains("transfer-encoding: chunked");
    let body = if chunked { dechunk(body.as_bytes()) } else { body.to_string() };
    Ok((code, body))
}

fn dechunk(body: &[u8]) -> String {
    let mut out: Vec<u8> = Vec::new();
    let mut rest = body;
    loop {
        let Some(nl) = rest.windows(2).position(|w| w == b"\r\n") else { break };
        let line = String::from_utf8_lossy(&rest[..nl]).to_string();
        let size_txt = line.split(';').next().unwrap_or("0").trim().to_string();
        let Ok(size) = usize::from_str_radix(&size_txt, 16) else { break };
        if size == 0 {
            break;
        }
        let start = nl + 2;
        if start + size > rest.len() {
            out.extend_from_slice(&rest[start..]);
            break;
        }
        out.extend_from_slice(&rest[start..start + size]);
        let mut next = start + size;
        while next + 1 < rest.len() && rest[next] == b'\r' {
            next += 1;
        }
        rest = &rest[next.min(rest.len())..];
    }
    String::from_utf8_lossy(&out).to_string()
}

// ------------------------------------------------------------------ XML bits

/// Text between the first `<tag ...>` and the next `</tag>`.
fn tag(xml: &str, name: &str) -> Option<String> {
    let open = format!("<{name}");
    let start = xml.find(&open)?;
    let after = xml[start..].find('>')? + start + 1;
    let close = format!("</{name}>");
    let end = xml[after..].find(&close)? + after;
    Some(xml[after..end].to_string())
}

/// The `<service>...</service>` block that mentions `kind`.
fn service_block<'a>(xml: &'a str, kind: &str) -> Option<&'a str> {
    let mut rest = xml;
    while let Some(start) = rest.find("<service>") {
        let body = &rest[start..];
        let end = body.find("</service>")? + "</service>".len();
        let block = &body[..end];
        if block.contains(kind) {
            return Some(block);
        }
        rest = &rest[start + end..];
    }
    None
}
