//! Hosts im eigenen Netzwerk finden – ohne Konto, ohne Server.
//!
//! Der Client fragt per UDP-Rundruf „wer ist da?“, jeder Host antwortet nur dem Fragenden mit Name, Port und
//! einer Kennung (Hash seines öffentlichen Schlüssels). Die Antwort gibt keinen Zugang: Verbinden geht weiterhin
//! nur nach dem Koppeln, und der Schlüssel wird beim Verbinden geprüft (eine gefälschte Antwort läuft ins Leere).

use blake2::{Blake2s256, Digest};
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

pub const PORT: u16 = 47988;
const ASK: &[u8] = b"zenview?1";
const MAX_PACKET: usize = 1024;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Found {
    pub name: String,
    pub id: String,
    pub os: String,
    pub port: u16,
    /// Vom Empfänger ausgefüllt: Adresse „IP:Port“.
    #[serde(default)]
    pub addr: String,
}

/// Kurze Kennung eines Hosts (aus dem öffentlichen Schlüssel, verrät den Schlüssel selbst nicht).
pub fn host_id(public: &[u8]) -> String {
    let mut h = Blake2s256::new();
    h.update(b"zenview-discover-v1");
    h.update(public);
    hex::encode(&h.finalize()[..12])
}

/// Nur Anfragen aus privaten Netzen beantworten.
pub fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => a.is_private() || a.is_loopback() || a.is_link_local(),
        IpAddr::V6(a) => a.is_loopback(),
    }
}

/// Antwort auf ein Paket, falls es eine gültige Anfrage aus dem lokalen Netz ist: Echo der Zufallszahl + Beschreibung.
pub fn answer(pkt: &[u8], from: SocketAddr, me: &Found) -> Option<Vec<u8>> {
    if !is_local(from.ip()) || pkt.len() != ASK.len() + 8 || !pkt.starts_with(ASK) {
        return None;
    }
    let mut out = pkt[ASK.len()..].to_vec();
    out.extend(serde_json::to_vec(me).ok()?);
    (out.len() <= MAX_PACKET).then_some(out)
}

/// Beantwortet Anfragen, solange `enabled` wahr ist (blockiert; eigener Thread).
pub fn serve(port: u16, me: impl Fn() -> Option<Found>, stop: impl Fn() -> bool) -> std::io::Result<()> {
    let s = UdpSocket::bind(("0.0.0.0", port))?;
    s.set_read_timeout(Some(Duration::from_millis(500)))?;
    let mut buf = [0u8; 64];
    while !stop() {
        let Ok((n, from)) = s.recv_from(&mut buf) else { continue };
        if let Some(reply) = me().and_then(|m| answer(&buf[..n], from, &m)) {
            let _ = s.send_to(&reply, from);
        }
    }
    Ok(())
}

/// Fragt im Netzwerk nach Hosts und sammelt Antworten für `wait`.
pub fn scan(wait: Duration) -> Vec<Found> {
    // 255.255.255.255 geht nur über eine Netzwerkkarte hinaus (oft die falsche, z. B. VirtualBox oder VPN) –
    // deshalb zusätzlich jedes angeschlossene Netz einzeln ansprechen.
    let mut to = vec![Ipv4Addr::BROADCAST, Ipv4Addr::LOCALHOST];
    for i in if_addrs::get_if_addrs().unwrap_or_default() {
        if let if_addrs::IfAddr::V4(a) = i.addr {
            if !a.ip.is_loopback() {
                to.push(a.broadcast.unwrap_or_else(|| Ipv4Addr::from(u32::from(a.ip) | !u32::from(a.netmask))));
            }
        }
    }
    to.sort();
    to.dedup();
    scan_at(&to.into_iter().map(|ip| (ip, PORT).into()).collect::<Vec<_>>(), wait)
}

pub fn scan_at(targets: &[SocketAddr], wait: Duration) -> Vec<Found> {
    let mut out: Vec<Found> = Vec::new();
    let Ok(s) = UdpSocket::bind("0.0.0.0:0") else { return out };
    let _ = s.set_broadcast(true);
    let nonce: [u8; 8] = rand::random();
    let ask: Vec<u8> = ASK.iter().copied().chain(nonce).collect();
    for t in targets {
        let _ = s.send_to(&ask, t);
    }
    let end = Instant::now() + wait;
    let mut buf = [0u8; MAX_PACKET];
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() || out.len() >= 64 {
            return out;
        }
        let _ = s.set_read_timeout(Some(left.max(Duration::from_millis(1))));
        let Ok((n, from)) = s.recv_from(&mut buf) else { continue };
        if n < 8 || buf[..8] != nonce {
            continue;
        }
        let Ok(mut f) = serde_json::from_slice::<Found>(&buf[8..n]) else { continue };
        if !crate::store::valid_label(&f.name) || f.port == 0 || out.iter().any(|x| x.id == f.id) {
            continue;
        }
        f.addr = SocketAddr::new(from.ip(), f.port).to_string();
        out.push(f);
    }
}

pub fn os_name() -> &'static str {
    if cfg!(windows) { "windows" } else if cfg!(target_os = "macos") { "mac" } else { "linux" }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    fn me() -> Found {
        Found { name: "Büro-PC".into(), id: host_id(&[7; 32]), os: "windows".into(), port: 47990, addr: String::new() }
    }

    #[test]
    fn finds_a_host_on_loopback() {
        let port = UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let stop = Arc::new(AtomicBool::new(false));
        let t = std::thread::spawn({
            let stop = stop.clone();
            move || serve(port, || Some(me()), || stop.load(Ordering::SeqCst)).unwrap()
        });
        std::thread::sleep(Duration::from_millis(100));
        let l = scan_at(&[([127, 0, 0, 1], port).into()], Duration::from_millis(300));
        stop.store(true, Ordering::SeqCst);
        t.join().unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!((l[0].name.as_str(), l[0].addr.as_str()), ("Büro-PC", "127.0.0.1:47990"));
        assert_eq!(l[0].id, host_id(&[7; 32]));
        assert_ne!(host_id(&[7; 32]), host_id(&[8; 32]));
    }

    #[test]
    fn answers_only_local_well_formed_questions() {
        let mut q = ASK.to_vec();
        q.extend([1u8; 8]);
        let lan: SocketAddr = "192.168.1.5:5000".parse().unwrap();
        assert!(answer(&q, lan, &me()).is_some());
        assert!(answer(&q, "8.8.8.8:53".parse().unwrap(), &me()).is_none(), "nicht ins Internet antworten");
        assert!(answer(&q[..q.len() - 1], lan, &me()).is_none());
        assert!(answer(b"irgendwas anderes", lan, &me()).is_none());
    }
}
