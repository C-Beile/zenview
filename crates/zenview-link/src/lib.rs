//! Zenview-Netz: erreicht einen Host über NAT/CGNAT, ohne Portfreigabe und ohne VPN.
//!
//! Aufbau: Jeder Zenview-Host bekommt eine feste Adresse = öffentlicher Schlüssel (`zv:<id>`).
//! Die Verbindung läuft über QUIC (iroh): Hole-Punching, wenn möglich; sonst über Relay-Server.
//! Relays sehen nur verschlüsselte Pakete – darüber liegt zusätzlich Zenviews eigenes Noise-Protokoll.
//!
//! Der Rest von Zenview bleibt unverändert: Eine lokale „Brücke“ übersetzt zwischen den bekannten
//! TCP-/UDP-Sockets auf 127.0.0.1 und der QUIC-Verbindung (Steuerkanal = QUIC-Stream, Video = Datagramme).

use bytes::Bytes;
use iroh::endpoint::{presets, Connection};
use iroh::{Endpoint, EndpointAddr, EndpointId, RelayMode, SecretKey};
use iroh_base::TransportAddr;
use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::runtime::Runtime;
use tokio::sync::Mutex as AsyncMutex;

pub const ALPN: &[u8] = b"zenview/1";
pub const PREFIX: &str = "zv:";
const MAX_INCOMING: usize = 8;

#[derive(Clone, Debug, Default)]
pub struct LinkOptions {
    /// Relay-Server und Adress-Suche: false = nur direkte Verbindungen (z. B. im selben LAN).
    pub use_relays: bool,
    /// Eigener Relay-Server (URL); leer = Standard-Relays.
    pub relay_url: String,
    /// Direkt auf diese Adresse lauschen (nur Tests), sonst zufälliger Port.
    pub bind: Option<SocketAddr>,
}

pub struct Link {
    rt: Arc<Runtime>,
    endpoint: Endpoint,
    id: EndpointId,
    bridges: Mutex<HashMap<String, SocketAddr>>,
}

/// Lädt oder erzeugt den dauerhaften Schlüssel (an Gerät und Benutzerkonto gebunden, wo möglich).
pub fn load_or_create_secret(dir: &Path, name: &str) -> Result<[u8; 32], String> {
    let path = dir.join(name);
    if let Ok(s) = std::fs::read_to_string(&path) {
        if let Ok((k, _)) = zenview_proto::store::decode_private(s.trim()) {
            return Ok(k);
        }
    }
    let mut k = [0u8; 32];
    rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut k);
    let (enc, _) = zenview_proto::store::encode_private(&k);
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    std::fs::write(&path, enc).map_err(|e| e.to_string())?;
    Ok(k)
}

pub fn ephemeral_secret() -> [u8; 32] {
    let mut k = [0u8; 32];
    rand::RngCore::fill_bytes(&mut rand::rngs::OsRng, &mut k);
    k
}

/// Zerlegt `zv:<id>[@ip:port,ip:port]` bzw. eine nackte ID.
pub fn parse_target(s: &str) -> Result<(EndpointId, Vec<SocketAddr>), String> {
    let s = s.trim();
    let s = s.strip_prefix(PREFIX).unwrap_or(s);
    let (id, hints) = s.split_once('@').unwrap_or((s, ""));
    let id: EndpointId = id.trim().parse().map_err(|_| "Das ist keine gültige Zenview-Netz-Adresse (zv:…)".to_string())?;
    let mut addrs = Vec::new();
    for h in hints.split(',').filter(|h| !h.trim().is_empty()) {
        addrs.push(h.trim().parse().map_err(|_| format!("ungültige Direktadresse '{h}'"))?);
    }
    Ok((id, addrs))
}

/// Erkennt Adressen des Zenview-Netzes („zv:…“ oder eine nackte 64-stellige Hex-ID).
pub fn is_link_address(s: &str) -> bool {
    let s = s.trim();
    s.starts_with(PREFIX) || (s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

impl Link {
    pub fn start(secret: [u8; 32], opts: LinkOptions) -> Result<Arc<Link>, String> {
        let rt = Arc::new(tokio::runtime::Builder::new_multi_thread().worker_threads(2).thread_name("zv-link").enable_all().build().map_err(|e| e.to_string())?);
        let endpoint = rt.block_on(async {
            let relay = if !opts.use_relays {
                RelayMode::Disabled
            } else if opts.relay_url.trim().is_empty() {
                RelayMode::Default
            } else {
                let u = opts.relay_url.trim().parse().map_err(|e| format!("ungültige Relay-URL: {e}"))?;
                RelayMode::custom([u])
            };
            let mut b = if opts.use_relays && opts.relay_url.trim().is_empty() { Endpoint::builder(presets::N0) } else { Endpoint::builder(presets::Minimal) };
            b = b.secret_key(SecretKey::from_bytes(&secret)).alpns(vec![ALPN.to_vec()]).relay_mode(relay);
            if let Some(a) = opts.bind {
                b = b.bind_addr(a).map_err(|e| format!("Adresse: {e}"))?;
            }
            b.bind().await.map_err(|e| format!("Zenview-Netz konnte nicht starten: {e}"))
        })?;
        let id = endpoint.id();
        log::info!("Zenview-Netz gestartet, Adresse zv:{id}");
        Ok(Arc::new(Link { rt, endpoint, id, bridges: Mutex::new(HashMap::new()) }))
    }

    pub fn id(&self) -> String {
        self.id.to_string()
    }

    pub fn address(&self) -> String {
        format!("{PREFIX}{}", self.id)
    }

    /// Direkte Adressen dieses Endpunkts (für Tests und LAN-Hinweise).
    pub fn direct_addrs(&self) -> Vec<SocketAddr> {
        self.endpoint.addr().ip_addrs().copied().collect()
    }

    /// Wartet (höchstens `timeout`), bis der Endpunkt einen Relay erreicht hat.
    pub fn wait_online(&self, timeout: Duration) -> bool {
        self.rt.block_on(async { tokio::time::timeout(timeout, self.endpoint.online()).await.is_ok() })
    }

    pub fn status(&self) -> serde_status::Status {
        let addr = self.endpoint.addr();
        let relay = addr.relay_urls().next().map(|u| u.to_string());
        let direct = addr.ip_addrs().map(|a| a.to_string()).collect();
        serde_status::Status { id: self.id(), relay, direct }
    }

    // ---- Host-Seite ------------------------------------------------------------------------

    /// Nimmt Verbindungen aus dem Zenview-Netz an und leitet sie an den lokalen Host-Server (TCP+UDP `port`) weiter.
    pub fn serve(self: &Arc<Self>, port: u16) {
        let me = self.clone();
        let active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        self.rt.spawn(async move {
            while let Some(incoming) = me.endpoint.accept().await {
                let Ok(accepting) = incoming.accept() else { continue };
                let active = active.clone();
                tokio::spawn(async move {
                    let Ok(conn) = accepting.await else { return };
                    if active.fetch_add(1, std::sync::atomic::Ordering::SeqCst) >= MAX_INCOMING {
                        active.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                        conn.close(1u32.into(), b"busy");
                        return;
                    }
                    log::info!("Zenview-Netz: Verbindung von {}", conn.remote_id());
                    host_bridge(conn, port).await;
                    active.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                });
            }
        });
    }

    // ---- Client-Seite ----------------------------------------------------------------------

    /// Baut die Verbindung zu `target` auf und gibt die lokale Adresse zurück, über die TCP und UDP
    /// dorthin laufen (gleiche Portnummer). Blockiert bis die Verbindung steht (höchstens ~25 s).
    pub fn dial(self: &Arc<Self>, target: &str) -> Result<SocketAddr, String> {
        let (id, hints) = parse_target(target)?;
        if id == self.id {
            return Err("Das ist die Adresse dieses PCs selbst".into());
        }
        let key = format!("{id}@{hints:?}");
        if let Some(a) = self.bridges.lock().unwrap().get(&key) {
            // Bestehende Brücke weiterverwenden – aber sicherstellen, dass die Verbindung lebt.
            let a = *a;
            return Ok(a);
        }
        let me = self.clone();
        let addr = self.rt.block_on(async move {
            // TCP- und UDP-Socket auf derselben Portnummer.
            let (tcp, udp) = bind_pair().await.map_err(|e| format!("lokale Brücke: {e}"))?;
            let local = tcp.local_addr().map_err(|e| e.to_string())?;
            let bridge = Arc::new(ClientBridge { endpoint: me.endpoint.clone(), id, hints, conn: AsyncMutex::new(None), udp: Arc::new(udp), last_src: Mutex::new(None) });
            // Verbindung gleich aufbauen, damit Fehler hier klar gemeldet werden.
            bridge.connection().await?;
            tokio::spawn(bridge.clone().tcp_loop(tcp));
            tokio::spawn(bridge.clone().udp_loop());
            Ok::<_, String>(local)
        })?;
        self.bridges.lock().unwrap().insert(key, addr);
        Ok(addr)
    }

    pub fn shutdown(&self) {
        let ep = self.endpoint.clone();
        self.rt.block_on(async move { ep.close().await });
    }
}

pub mod serde_status {
    #[derive(Clone, Debug)]
    pub struct Status {
        pub id: String,
        pub relay: Option<String>,
        pub direct: Vec<String>,
    }
}

async fn bind_pair() -> std::io::Result<(TcpListener, UdpSocket)> {
    for _ in 0..50 {
        let tcp = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let port = tcp.local_addr()?.port();
        if let Ok(udp) = UdpSocket::bind((Ipv4Addr::LOCALHOST, port)).await {
            return Ok((tcp, udp));
        }
    }
    Err(std::io::Error::other("kein freier Port"))
}

/// Kopiert in beide Richtungen zwischen einem QUIC-Stream und einem TCP-Socket.
async fn pipe(mut send: iroh::endpoint::SendStream, mut recv: iroh::endpoint::RecvStream, tcp: TcpStream) {
    let _ = tcp.set_nodelay(true);
    let (mut tr, mut tw) = tcp.into_split();
    let a = async {
        let _ = tokio::io::copy(&mut recv, &mut tw).await;
        let _ = tw.shutdown().await;
    };
    let b = async {
        let _ = tokio::io::copy(&mut tr, &mut send).await;
        let _ = send.finish();
    };
    tokio::join!(a, b);
}

async fn host_bridge(conn: Connection, port: u16) {
    let udp = match UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await {
        Ok(u) => Arc::new(u),
        Err(_) => return,
    };
    let host_udp: SocketAddr = (Ipv4Addr::LOCALHOST, port).into();
    // Datagramme aus dem Netz -> lokaler Host-UDP-Port
    let t1 = {
        let (conn, udp) = (conn.clone(), udp.clone());
        tokio::spawn(async move {
            while let Ok(d) = conn.read_datagram().await {
                let _ = udp.send_to(&d, host_udp).await;
            }
        })
    };
    // Antworten des Hosts -> Datagramme ins Netz
    let t2 = {
        let (conn, udp) = (conn.clone(), udp.clone());
        tokio::spawn(async move {
            let mut buf = vec![0u8; 2048];
            while let Ok((n, from)) = udp.recv_from(&mut buf).await {
                if from == host_udp {
                    let _ = conn.send_datagram(Bytes::copy_from_slice(&buf[..n]));
                }
            }
        })
    };
    // Streams -> lokaler Host-TCP-Port
    let c2 = conn.clone();
    let t3 = tokio::spawn(async move {
        while let Ok((send, recv)) = c2.accept_bi().await {
            tokio::spawn(async move {
                match TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await {
                    Ok(tcp) => pipe(send, recv, tcp).await,
                    Err(e) => {
                        // Zenview-Netz steht, aber der Host-Server dahinter läuft nicht: dem Client den Grund melden.
                        log::error!("Zenview-Netz: Host-Server auf Port {port} nicht erreichbar: {e}");
                        let msg = format!("Zenview läuft dort, aber der Host-Server ist nicht gestartet ({e}). Am Host prüfen: Meldung „Hosten ist nicht möglich“, Port belegt?");
                        let mut framed = Vec::new();
                        let mut body = zenview_proto::pairing::ERR_PREFIX.to_vec();
                        body.extend_from_slice(msg.as_bytes());
                        let _ = zenview_proto::framing::write_frame(&mut framed, &body);
                        let mut send = send;
                        let _ = send.write_all(&framed).await;
                        let _ = send.finish();
                    }
                }
            });
        }
    });
    conn.closed().await;
    t1.abort();
    t2.abort();
    t3.abort();
}

struct ClientBridge {
    endpoint: Endpoint,
    id: EndpointId,
    hints: Vec<SocketAddr>,
    conn: AsyncMutex<Option<Connection>>,
    udp: Arc<UdpSocket>,
    last_src: Mutex<Option<SocketAddr>>,
}

impl ClientBridge {
    /// Liefert die laufende Verbindung oder baut sie (neu) auf.
    async fn connection(self: &Arc<Self>) -> Result<Connection, String> {
        let mut g = self.conn.lock().await;
        if let Some(c) = g.as_ref() {
            if c.close_reason().is_none() {
                return Ok(c.clone());
            }
        }
        let addr = EndpointAddr::from_parts(self.id, self.hints.iter().map(|a| TransportAddr::Ip(*a)));
        let c = match tokio::time::timeout(Duration::from_secs(25), self.endpoint.connect(addr, ALPN)).await {
            Ok(Ok(c)) => c,
            Ok(Err(e)) => return Err(format!("Host über das Zenview-Netz nicht erreichbar: {e}. Läuft Zenview dort? Ist die Adresse richtig?")),
            Err(_) => return Err("Host über das Zenview-Netz nicht erreichbar (Zeitüberschreitung). Läuft Zenview dort und ist online?".into()),
        };
        // Datagramme vom Host -> lokaler UDP-Absender des Clients
        let (c2, me) = (c.clone(), self.clone());
        tokio::spawn(async move {
            while let Ok(d) = c2.read_datagram().await {
                let dst = *me.last_src.lock().unwrap();
                if let Some(dst) = dst {
                    let _ = me.udp.send_to(&d, dst).await;
                }
            }
        });
        *g = Some(c.clone());
        Ok(c)
    }

    async fn tcp_loop(self: Arc<Self>, listener: TcpListener) {
        while let Ok((tcp, _)) = listener.accept().await {
            let me = self.clone();
            tokio::spawn(async move {
                let Ok(conn) = me.connection().await else { return };
                if let Ok((send, recv)) = conn.open_bi().await {
                    pipe(send, recv, tcp).await;
                }
            });
        }
    }

    async fn udp_loop(self: Arc<Self>) {
        let mut buf = vec![0u8; 2048];
        while let Ok((n, from)) = self.udp.recv_from(&mut buf).await {
            *self.last_src.lock().unwrap() = Some(from);
            if let Ok(conn) = self.connection().await {
                let _ = conn.send_datagram(Bytes::copy_from_slice(&buf[..n]));
            }
        }
    }
}

// ---- Anbindung an die Client-Namensauflösung -------------------------------------------------

static GLOBAL: OnceLock<Mutex<Option<Arc<Link>>>> = OnceLock::new();

fn global() -> &'static Mutex<Option<Arc<Link>>> {
    GLOBAL.get_or_init(|| Mutex::new(None))
}

/// Setzt den Link, den „zv:…“-Adressen dieses Prozesses benutzen (z. B. den Host-Link).
pub fn set_global(link: Arc<Link>) {
    *global().lock().unwrap() = Some(link);
}

/// Sorgt dafür, dass `clientnet::resolve("zv:…")` funktioniert. Ohne gesetzten Link wird bei Bedarf
/// ein Wegwerf-Link (eigene zufällige Identität) gestartet.
///
/// `wait_for_global`: so lange auf einen noch startenden Haupt-Link warten, bevor ein Wegwerf-Link entsteht.
pub fn install_resolver(opts: LinkOptions, wait_for_global: Duration) {
    zenview_proto::clientnet::set_link_resolver(Box::new(move |target: &str| {
        let started = std::time::Instant::now();
        while global().lock().unwrap().is_none() && started.elapsed() < wait_for_global {
            std::thread::sleep(Duration::from_millis(100));
        }
        let link = {
            let mut g = global().lock().unwrap();
            if g.is_none() {
                *g = Some(Link::start(ephemeral_secret(), opts.clone())?);
            }
            g.clone().unwrap()
        };
        link.dial(target)
    }));
}
