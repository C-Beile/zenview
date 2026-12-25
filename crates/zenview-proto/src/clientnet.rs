//! Client-Netzwerk (plattformunabhängig): Adresse auflösen, koppeln, Sitzung aufbauen.

use crate::control::*;
use crate::framing::{write_preamble, Mode};
use crate::pairing::{pair_initiator, PeerInfo};
use crate::session::*;
use crate::store::Store;
use crate::{Error, Result};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::time::Duration;

type LinkResolver = Box<dyn Fn(&str) -> std::result::Result<SocketAddr, String> + Send + Sync>;
static LINK_RESOLVER: std::sync::OnceLock<LinkResolver> = std::sync::OnceLock::new();

/// Hängt das Zenview-Netz (Adressen „zv:…“) ein. Wird einmal pro Prozess gesetzt.
pub fn set_link_resolver(r: LinkResolver) {
    let _ = LINK_RESOLVER.set(r);
}

/// Ist das eine Adresse des Zenview-Netzes (statt Host:Port)?
pub fn is_link_address(a: &str) -> bool {
    let a = a.trim();
    a.starts_with("zv:") || (a.len() == 64 && a.bytes().all(|b| b.is_ascii_hexdigit()))
}

pub fn resolve(addr: &str) -> Result<SocketAddr> {
    let a = addr.trim();
    if is_link_address(a) {
        let r = LINK_RESOLVER.get().ok_or_else(|| Error::Config("Das Zenview-Netz ist in dieser Anwendung nicht aktiviert".into()))?;
        return r(a).map_err(Error::Config);
    }
    let with_port = if a.contains(':') && !a.ends_with(']') { a.to_string() } else { format!("{a}:{}", crate::DEFAULT_PORT) };
    with_port
        .to_socket_addrs()
        .map_err(|e| Error::Config(format!("Adresse '{a}' nicht auflösbar: {e}")))?
        .next()
        .ok_or_else(|| Error::Config(format!("Adresse '{a}' nicht auflösbar")))
}

/// Koppelt mit einem Host (PIN aus der persönlichen Einladung). Gibt den Namen des Hosts zurück.
pub fn pair(addr: &str, pin: &str, store: &mut Store) -> Result<String> {
    let pin = pin.trim();
    if pin.len() != 6 || !pin.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Error::Config("Die PIN besteht aus 6 Ziffern".into()));
    }
    let sa = resolve(addr)?;
    let mut s = TcpStream::connect_timeout(&sa, Duration::from_secs(5))
        .map_err(|e| Error::Config(format!("Verbindung zu {sa} fehlgeschlagen: {e}. Läuft Zenview am Host? Ist der Port in der Firewall freigegeben?")))?;
    // Der Host fragt ggf. nach, ob er das neue Gerät zulässt (bis ~90 s).
    s.set_read_timeout(Some(Duration::from_secs(110)))?;
    write_preamble(&mut s, Mode::Pair)?;
    let me = PeerInfo { public: store.keys()?.public, name: store.name().to_string() };
    let host = pair_initiator(&mut s, pin, &me)?;
    // Original-Adresse speichern (bei zv:… ändert sich der lokale Port bei jedem Start).
    store.add_peer(&host.name, &host.public, Some(addr.trim().to_string()))
}

pub struct Connection {
    pub tx: Arc<Mutex<SecureSender>>,
    pub rx: SecureReceiver,
    pub welcome: Welcome,
    pub est: Established,
    pub host_addr: SocketAddr,
}

pub fn connect(addr: SocketAddr, host_pub: &[u8; 32], keys: &Keys, hello: ClientHello) -> Result<Connection> {
    // Im eigenen Netz antwortet ein Host sofort oder gar nicht (dann schnell die nächste Adresse versuchen).
    let wait = if crate::discover::is_local(addr.ip()) { 2 } else { 5 };
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(wait))
        .map_err(|e| Error::Config(format!("Verbindung zu {addr} fehlgeschlagen: {e}. Läuft Zenview am Host? Firewall?")))?;
    s.set_read_timeout(Some(Duration::from_secs(20)))?;
    write_preamble(&mut s, Mode::Session)?;
    let est = handshake_initiator(&mut s, keys, host_pub)
        .map_err(|_| Error::Protocol("Der Host kennt dieses Gerät nicht oder hat es gesperrt. Neu koppeln?".into()))?;
    let (mut tx, mut rx) = split(s, &est)?;
    tx.send(&ClientMsg::Hello(hello))?;
    // Der Host fragt ggf. nach, ob er die Verbindung zulässt (bis ~90 s).
    rx.set_read_timeout(Some(Duration::from_secs(110)))?;
    match rx.recv::<HostMsg>().map_err(|_| Error::Protocol("keine Antwort vom Host".into()))? {
        HostMsg::Welcome(w) => {
            rx.set_read_timeout(None)?;
            Ok(Connection { tx: Arc::new(Mutex::new(tx)), rx, welcome: w, est, host_addr: addr })
        }
        HostMsg::Bye(r) => Err(Error::Protocol(format!("Host lehnt ab: {r}"))),
        _ => Err(Error::Protocol("unerwartete Antwort".into())),
    }
}
