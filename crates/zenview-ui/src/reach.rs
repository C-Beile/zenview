//! Erreichbarkeit aus dem Internet: UPnP-Portfreigabe im Router, CGNAT-Erkennung, Tailscale-Adresse.
//!
//! Ehrlich: Das funktioniert nur, wenn der Router UPnP erlaubt und der Anschluss eine eigene öffentliche
//! IPv4 hat. Hinter CGNAT/DS-Lite hilft nur ein VPN (z. B. Tailscale). Ungetestet an echten Routern.

use igd_next::{search_gateway, PortMappingProtocol, SearchOptions};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Debug, Default)]
struct State {
    /// "idle" | "searching" | "ok" | "no_gateway" | "failed"
    upnp: String,
    detail: String,
    external_ip: Option<String>,
    public_ip_lookup: Option<String>,
}

pub struct Reach {
    port: u16,
    st: Mutex<State>,
    stop: AtomicBool,
    gw: Mutex<Option<igd_next::Gateway>>,
}

fn is_private(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_unspecified()
}

/// 100.64.0.0/10 – gemeinsamer Adressraum von Providern (CGNAT) und von Tailscale.
fn is_cgnat_range(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 100 && (o[1] & 0xC0) == 0x40
}

fn route_addr(target: &str) -> Option<IpAddr> {
    // UDP „connect“ sendet nichts, wählt aber die Schnittstelle, über die das Ziel erreichbar wäre.
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect(target).ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_unspecified()).then_some(ip)
}

pub fn lan_ip() -> Option<Ipv4Addr> {
    match route_addr("192.0.2.1:9")? {
        IpAddr::V4(v) if !is_cgnat_range(v) => Some(v),
        _ => None,
    }
}

/// Eigene Tailscale-Adresse, falls Tailscale läuft (Route nach 100.100.100.100 läuft über dessen Adapter).
pub fn tailscale_ip() -> Option<Ipv4Addr> {
    match route_addr("100.100.100.100:9")? {
        IpAddr::V4(v) if is_cgnat_range(v) => Some(v),
        _ => None,
    }
}

impl Reach {
    pub fn new(port: u16) -> Arc<Reach> {
        Arc::new(Reach { port, st: Mutex::new(State { upnp: "idle".into(), ..Default::default() }), stop: AtomicBool::new(false), gw: Mutex::new(None) })
    }

    /// Sucht den Router und gibt TCP+UDP `port` frei; erneuert die Freigabe regelmäßig. Läuft im Hintergrund.
    pub fn start(self: &Arc<Self>) {
        let me = self.clone();
        std::thread::Builder::new()
            .name("upnp".into())
            .spawn(move || {
                while !me.stop.load(Ordering::Relaxed) {
                    me.map_once();
                    for _ in 0..(20 * 60) {
                        if me.stop.load(Ordering::Relaxed) {
                            return;
                        }
                        std::thread::sleep(Duration::from_secs(1));
                    }
                }
            })
            .ok();
    }

    /// Einmaliger neuer Versuch (Knopf in der Oberfläche).
    pub fn start_once(&self) {
        self.map_once();
    }

    fn set(&self, upnp: &str, detail: impl Into<String>, ext: Option<String>) {
        let mut s = self.st.lock().unwrap();
        s.upnp = upnp.into();
        s.detail = detail.into();
        if ext.is_some() {
            s.external_ip = ext;
        }
    }

    fn map_once(&self) {
        self.set("searching", "Suche Router (UPnP) …", None);
        let gw = match search_gateway({
            let mut o = SearchOptions::default();
            o.timeout = Some(Duration::from_secs(4));
            o
        }) {
            Ok(g) => g,
            Err(e) => {
                self.set("no_gateway", format!("Kein UPnP-Router gefunden ({e}). UPnP im Router aktivieren oder Port {} manuell weiterleiten oder Tailscale nutzen.", self.port), None);
                return;
            }
        };
        let Some(lan) = lan_ip() else {
            self.set("failed", "Lokale Adresse nicht ermittelbar", None);
            return;
        };
        let local = SocketAddr::from((lan, self.port));
        let mut err = None;
        for proto in [PortMappingProtocol::TCP, PortMappingProtocol::UDP] {
            // Manche Router lehnen „unbegrenzt“ (0) ab – dann 2 Stunden; wir erneuern alle 20 Minuten.
            let r = gw.add_port(proto, self.port, local, 7200, "Zenview").or_else(|_| gw.add_port(proto, self.port, local, 0, "Zenview"));
            if let Err(e) = r {
                err = Some(format!("{proto:?}: {e}"));
            }
        }
        let ext = gw.get_external_ip().ok().map(|i| i.to_string());
        if let Some(e) = err {
            self.set("failed", format!("Router verweigert die Portfreigabe ({e}). Port {} manuell weiterleiten oder Tailscale nutzen.", self.port), ext);
        } else {
            self.set("ok", format!("Port {} (TCP+UDP) im Router freigegeben", self.port), ext);
            *self.gw.lock().unwrap() = Some(gw);
        }
    }

    /// Entfernt die Freigaben wieder (beim Beenden).
    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(gw) = self.gw.lock().unwrap().take() {
            for proto in [PortMappingProtocol::TCP, PortMappingProtocol::UDP] {
                let _ = gw.remove_port(proto, self.port);
            }
        }
    }

    /// Öffentliche IP über einen Webdienst – nur auf ausdrücklichen Klick des Nutzers (verrät sie dem Dienst).
    pub fn lookup_public_ip(&self) -> Result<String, String> {
        let addr = ("api.ipify.org", 80).to_socket_addrs().map_err(|e| format!("Dienst nicht erreichbar: {e}"))?.next().ok_or("Dienst nicht erreichbar")?;
        let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(5)).map_err(|e| format!("Dienst nicht erreichbar: {e}"))?;
        s.set_read_timeout(Some(Duration::from_secs(5))).ok();
        s.write_all(b"GET / HTTP/1.0\r\nHost: api.ipify.org\r\nUser-Agent: zenview\r\n\r\n").map_err(|e| e.to_string())?;
        let mut out = String::new();
        s.read_to_string(&mut out).map_err(|e| e.to_string())?;
        let ip = out.rsplit("\r\n\r\n").next().unwrap_or("").trim().to_string();
        ip.parse::<Ipv4Addr>().map_err(|_| "unerwartete Antwort".to_string())?;
        self.st.lock().unwrap().public_ip_lookup = Some(ip.clone());
        Ok(ip)
    }

    pub fn snapshot(&self) -> Value {
        let s = self.st.lock().unwrap().clone();
        let ext_ip: Option<Ipv4Addr> = s.external_ip.as_deref().and_then(|v| v.parse().ok());
        // Hinter CGNAT meldet der Router eine private/100.64er-Adresse als „externe“ IP.
        let cgnat = ext_ip.map(|i| is_private(i) || is_cgnat_range(i)).unwrap_or(false);
        let public = if cgnat { None } else { ext_ip.map(|i| i.to_string()).or(s.public_ip_lookup.clone()) };
        json!({
            "upnp": s.upnp,
            "detail": s.detail,
            "external_ip": s.external_ip,
            "public_ip": public,
            "cgnat": cgnat,
            "lan_ip": lan_ip().map(|i| i.to_string()),
            "tailscale_ip": tailscale_ip().map(|i| i.to_string()),
            "port": self.port,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        assert!(is_cgnat_range("100.64.0.1".parse().unwrap()));
        assert!(is_cgnat_range("100.101.2.3".parse().unwrap()));
        assert!(!is_cgnat_range("100.63.255.255".parse().unwrap()));
        assert!(!is_cgnat_range("100.128.0.1".parse().unwrap()));
        assert!(is_private("192.168.1.1".parse().unwrap()));
        assert!(!is_private("84.1.2.3".parse().unwrap()));
    }

    #[test]
    fn cgnat_detected_from_router_external_ip() {
        let r = Reach::new(47990);
        r.set("ok", "x", Some("100.72.1.9".into()));
        let v = r.snapshot();
        assert_eq!(v["cgnat"], true);
        assert!(v["public_ip"].is_null());
        r.set("ok", "x", Some("10.0.0.5".into()));
        assert_eq!(r.snapshot()["cgnat"], true);
        r.set("ok", "x", Some("84.1.2.3".into()));
        let v = r.snapshot();
        assert_eq!(v["cgnat"], false);
        assert_eq!(v["public_ip"], "84.1.2.3");
    }
}
