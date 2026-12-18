//! Zenview-Netz lokal getestet: zwei Endpunkte im selben Prozess (ohne Relays, direkte Adresse).
//! Koppeln, Sitzungsaufbau (TCP-Steuerkanal) und UDP-Datagramme laufen durch die Brücke.
//! Echtes NAT-Hole-Punching/Relay ist hier NICHT getestet (braucht echte Netze).

use std::net::{SocketAddr, TcpListener, UdpSocket};
use std::sync::Arc;
use std::time::Duration;
use zenview_link::{Link, LinkOptions};
use zenview_proto::access::{AccessController, ApprovalMode};
use zenview_proto::clientnet;
use zenview_proto::control::{ClientHello, HostMsg, MonitorInfo, StreamInfo, Welcome};
use zenview_proto::hostnet::{self, Accepted};
use zenview_proto::session::split;
use zenview_proto::store::Store;

fn free_udp_port() -> u16 {
    UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

#[test]
fn pair_connect_and_udp_through_link() {
    let hdir = tempfile::tempdir().unwrap();
    let cdir = tempfile::tempdir().unwrap();
    let access = AccessController::new(Store::load_or_create_in(hdir.path(), "host").unwrap(), ApprovalMode::Auto);

    // „Host-Server“: TCP+UDP auf derselben lokalen Portnummer
    let tcp = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = tcp.local_addr().unwrap().port();
    let udp = UdpSocket::bind(("127.0.0.1", port)).unwrap();
    {
        let udp = udp.try_clone().unwrap();
        std::thread::spawn(move || {
            let mut buf = [0u8; 2048];
            while let Ok((n, from)) = udp.recv_from(&mut buf) {
                let mut r = b"pong:".to_vec();
                r.extend_from_slice(&buf[..n]);
                let _ = udp.send_to(&r, from);
            }
        });
    }
    {
        let access = access.clone();
        std::thread::spawn(move || {
            for c in tcp.incoming() {
                let (a, c) = (access.clone(), c.unwrap());
                std::thread::spawn(move || {
                    if let Ok(Accepted::Session(stream, est)) = hostnet::accept(c, &a) {
                        let (mut tx, mut rx) = split(stream, &est).unwrap();
                        rx.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
                        if let Ok(adm) = hostnet::admit(&a, &mut tx, &mut rx, &est) {
                            let _ = tx.send(&HostMsg::Welcome(Welcome {
                                host_name: "H".into(),
                                monitors: vec![MonitorInfo { index: 0, name: "m".into(), width: 1280, height: 720, refresh_hz: 60, x: 0, y: 0, virt: false }],
                                stream: StreamInfo { monitor: 0, width: 1280, height: 720, fps: 60, bitrate_kbps: 1000 },
                                features: 0,
                            note: String::new(),
                            }));
                            std::thread::sleep(Duration::from_secs(3));
                            drop(adm);
                        }
                    }
                });
            }
        });
    }

    // Zenview-Netz: Host-Endpunkt (feste Adresse) + Client-Endpunkt (Wegwerf)
    let hport = free_udp_port();
    let host_link = Link::start(zenview_link::ephemeral_secret(), LinkOptions { use_relays: false, relay_url: String::new(), bind: Some(SocketAddr::from(([127, 0, 0, 1], hport))) }).unwrap();
    host_link.serve(port);
    let cport = free_udp_port();
    let client_link = Link::start(zenview_link::ephemeral_secret(), LinkOptions { use_relays: false, relay_url: String::new(), bind: Some(SocketAddr::from(([127, 0, 0, 1], cport))) }).unwrap();
    zenview_link::set_global(client_link.clone());
    zenview_link::install_resolver(LinkOptions::default(), Duration::ZERO);

    let target = format!("{}@127.0.0.1:{hport}", host_link.address());
    assert!(clientnet::is_link_address(&target));

    // Falsche Adresse/unerreichbar liefert eine verständliche Fehlermeldung (kein Hänger)
    let bad = clientnet::resolve("zv:nicht-gueltig").unwrap_err().to_string();
    assert!(bad.contains("Zenview-Netz-Adresse"), "{bad}");

    // Koppeln über das Netz
    let inv = access.create_invite("Anna", Duration::from_secs(120)).unwrap();
    let mut cstore = Store::load_or_create_in(cdir.path(), "client").unwrap();
    let host_name = clientnet::pair(&target, &inv.pin, &mut cstore).expect("Koppeln über Zenview-Netz");
    assert_eq!(cstore.peers()[0].addr.as_deref(), Some(target.as_str()), "Originaladresse wird gespeichert");
    assert!(!host_name.is_empty());
    assert_eq!(access.snapshot().friends[0].devices.len(), 1);

    // Sitzung + UDP-Datagramme
    let peer = cstore.peers()[0].clone();
    let sa = clientnet::resolve(peer.addr.as_deref().unwrap()).unwrap();
    let conn = clientnet::connect(sa, &cstore.peer_key(&peer).unwrap(), &cstore.keys().unwrap(), ClientHello { name: "x".into(), monitor: 0, max_fps: 60, bitrate_kbps: 1000, target_height: 0, features: 0 }).expect("Sitzung über Zenview-Netz");
    assert_eq!(conn.welcome.stream.width, 1280);

    let u = UdpSocket::bind("127.0.0.1:0").unwrap();
    u.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    u.send_to(b"hallo", conn.host_addr).unwrap();
    let mut buf = [0u8; 100];
    let (n, _) = u.recv_from(&mut buf).expect("UDP-Antwort über das Netz");
    assert_eq!(&buf[..n], b"pong:hallo");
    // große Pakete (Videoshard-Größe) kommen an
    let big = vec![7u8; 1049];
    u.send_to(&big, conn.host_addr).unwrap();
    let mut bigbuf = vec![0u8; 2048];
    let (n, _) = u.recv_from(&mut bigbuf).expect("große Antwort");
    assert_eq!(n, 5 + 1049);
    drop(conn);
    let _: Arc<Link> = client_link;
}

#[test]
fn dead_host_server_is_reported_to_client() {
    let cdir = tempfile::tempdir().unwrap();
    // Port, auf dem niemand lauscht
    let dead = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let hport = free_udp_port();
    let host_link = Link::start(zenview_link::ephemeral_secret(), LinkOptions { use_relays: false, relay_url: String::new(), bind: Some(SocketAddr::from(([127, 0, 0, 1], hport))) }).unwrap();
    host_link.serve(dead);
    let cport = free_udp_port();
    let client_link = Link::start(zenview_link::ephemeral_secret(), LinkOptions { use_relays: false, relay_url: String::new(), bind: Some(SocketAddr::from(([127, 0, 0, 1], cport))) }).unwrap();
    let sa = client_link.dial(&format!("{}@127.0.0.1:{hport}", host_link.address())).unwrap();
    // wie clientnet::pair: Preamble senden, dann SPAKE-Nachricht, dann die erste Antwort lesen
    let mut c = std::net::TcpStream::connect(sa).unwrap();
    c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    zenview_proto::framing::write_preamble(&mut c, zenview_proto::framing::Mode::Pair).unwrap();
    let e = zenview_proto::pairing::pair_initiator(&mut c, "123456", &zenview_proto::pairing::PeerInfo { public: [3; 32], name: "C".into() }).unwrap_err().to_string();
    assert!(e.contains("Host-Server ist nicht gestartet"), "{e}");
    let _ = cdir;
}
