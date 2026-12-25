//! Kompletter Ablauf gegen den echten Host-Server mit der Linux-Attrappe: koppeln, verbinden, Bilder empfangen,
//! Eingaben, Zwischenablage, Einstellungen ohne Neustart, Neuaufbau bei Auflösungswechsel.
#![cfg(not(any(windows, target_os = "macos")))]

use std::net::UdpSocket;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};
use zenview_host::{platform, server};
use zenview_proto::access::{AccessController, ApprovalMode};
use zenview_proto::audio::*;
use zenview_proto::clientnet::{self, Connection};
use zenview_proto::clipboard::ClipSync;
use zenview_proto::control::*;
use zenview_proto::media::{MediaCrypto, KIND_HELLO, KIND_VIDEO};
use zenview_proto::session::{MediaKeys, Role};
use zenview_proto::settings::HostSettings;
use zenview_proto::store::Store;
use zenview_proto::video::{Reassembler, FLAG_KEY};

struct World {
    port: u16,
    client: Store,
}

impl World {
    fn connect(&self, features: u32, height: u32) -> Connection {
        let p = &self.client.peers()[0];
        let hello = ClientHello { name: "Test".into(), monitor: 0, max_fps: 60, bitrate_kbps: 20_000, target_height: height, features };
        clientnet::connect(([127, 0, 0, 1], self.port).into(), &self.client.peer_key(p).unwrap(), &self.client.keys().unwrap(), hello).unwrap()
    }
}

/// Empfängt Bilder, bis `n` da sind; liefert (Bildnummern, erstes ist Keyframe).
fn receive(c: &Connection, port: u16, n: usize) -> (Vec<u32>, bool) {
    let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
    sock.connect(("127.0.0.1", port)).unwrap();
    sock.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
    let crypto = MediaCrypto::new(&MediaKeys::derive(&c.est.handshake_hash), Role::Client);
    let (mut re, mut buf, mut ids, mut first_key) = (Reassembler::new(), [0u8; 2048], Vec::new(), None);
    let end = Instant::now() + Duration::from_secs(5);
    let mut seq = 0;
    while ids.len() < n && Instant::now() < end {
        seq += 1;
        if seq % 50 == 1 {
            sock.send(&crypto.seal(KIND_HELLO, seq, &[])).unwrap();
        }
        let Ok(len) = sock.recv(&mut buf) else { continue };
        let (kind, _, pt) = crypto.open(&buf[..len]).unwrap();
        if kind != KIND_VIDEO {
            continue;
        }
        if let Some(f) = re.push(&pt, Instant::now()).unwrap() {
            first_key.get_or_insert(f.flags & FLAG_KEY != 0);
            ids.push(u32::from_be_bytes(f.data[..4].try_into().unwrap()));
        }
    }
    (ids, first_key.unwrap_or(false))
}

#[test]
fn whole_session() {
    let dir = tempfile::tempdir().unwrap();
    std::env::set_var("ZENVIEW_DIR", dir.path());
    let port = UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let access = AccessController::new(Store::load_or_create("host").unwrap(), ApprovalMode::Auto);
    let srv = server::Server::new(access.clone(), server::Config { port, parity_override: None, settings: HostSettings::default(), link_addr: Some(std::sync::Arc::new(|| Some(format!("zv:{}", "b".repeat(64))))) }).unwrap();
    std::thread::spawn(move || srv.serve().unwrap());
    std::thread::sleep(Duration::from_millis(100));

    let inv = access.create_invite("Ich", Duration::from_secs(60)).unwrap();
    let mut client = Store::load_or_create("client").unwrap();
    clientnet::pair(&format!("127.0.0.1:{port}"), &inv.pin, &mut client).unwrap();
    let w = World { port, client };

    // --- Alte Clients ohne die neuen Funktionen bekommen auch nichts davon ---
    let c = w.connect(0, 0);
    assert_eq!(c.welcome.features & (FEATURE_CLIP | FEATURE_AUDIO), 0);
    assert_eq!((c.welcome.stream.width, c.welcome.stream.height), (1920, 1080));
    assert!(c.welcome.note.is_empty() || !c.welcome.note.contains("irtuelle"), "{}", c.welcome.note);
    let (ids, key) = receive(&c, port, 20);
    assert_eq!(ids.len(), 20, "Bilder kommen an");
    assert!(key, "das erste Bild muss ein Keyframe sein");
    c.tx.lock().unwrap().send(&ClientMsg::Bye).unwrap();
    drop(c);

    // --- Neue Sitzung: kleiner, mit Zwischenablage; Eingaben kommen an ---
    let c = w.connect(FEATURE_CLIP | FEATURE_RESTART | FEATURE_HOST_INFO, 720);
    assert_eq!((c.welcome.stream.width, c.welcome.stream.height), (1280, 720));
    assert_ne!(c.welcome.features & FEATURE_CLIP, 0);
    let Connection { tx, mut rx, .. } = c;
    let (mtx, mrx) = channel::<HostMsg>();
    std::thread::spawn(move || {
        while let Ok(m) = rx.recv::<HostMsg>() {
            if mtx.send(m).is_err() {
                return;
            }
        }
    });
    let keep = tx.clone();
    std::thread::spawn(move || while keep.lock().unwrap().send(&ClientMsg::Ping(1)).is_ok() { std::thread::sleep(Duration::from_millis(300)) });
    let wait_for = |what: &str, f: &mut dyn FnMut(HostMsg) -> bool| {
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end {
            if let Ok(m) = mrx.recv_timeout(Duration::from_millis(100)) {
                if f(m) {
                    return;
                }
            }
        }
        panic!("nicht eingetroffen: {what}");
    };

    wait_for("Netz-Adresse", &mut |m| matches!(m, HostMsg::HostInfo { os, link_addr } if os == "linux" && link_addr.starts_with("zv:")));

    let key = InputEvent::Key { scancode: 0x5B, extended: true, down: true };
    tx.lock().unwrap().send(&ClientMsg::Input(key.clone())).unwrap();
    let end = Instant::now() + Duration::from_secs(2);
    while !platform::INPUTS.lock().unwrap().contains(&key) {
        assert!(Instant::now() < end, "Eingabe nicht angekommen");
        std::thread::sleep(Duration::from_millis(10));
    }

    // Client → Host: langer Text in mehreren Stücken; darf nicht als Echo zurückkommen
    let mut sync = ClipSync::default();
    let long = "Grüße vom Client ".repeat(5000);
    for p in sync.local(&long) {
        tx.lock().unwrap().send(&ClientMsg::Clip(p)).unwrap();
    }
    let end = Instant::now() + Duration::from_secs(2);
    while zenview_clip::text().as_deref() != Some(long.as_str()) {
        assert!(Instant::now() < end, "Zwischenablage am Host nicht gesetzt");
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(500));
    // Host → Client
    zenview_clip::set_text("vom Host kopiert");
    let mut got = Vec::new();
    wait_for("Zwischenablage vom Host", &mut |m| {
        if let HostMsg::Clip(p) = m {
            got.extend(sync.remote(p));
        }
        !got.is_empty()
    });
    assert_eq!(got, vec!["vom Host kopiert".to_string()], "genau dieser Text, kein Echo");

    // --- Auflösung ändert sich → der Client soll sich neu verbinden ---
    *platform::SIZE.lock().unwrap() = (2560, 1440);
    wait_for("Neuaufbau", &mut |m| matches!(m, HostMsg::Restart(_)));
    std::thread::sleep(Duration::from_millis(900));

    // --- Einstellungen wirken ohne Neustart des Hosts (bis v0.1.14 ein Fehler) ---
    let mut hs = HostSettings::default();
    hs.allow_clipboard = false;
    hs.max_fps = 30;
    hs.save().unwrap();
    let c = w.connect(FEATURE_CLIP, 0);
    assert_eq!((c.welcome.stream.width, c.welcome.stream.height, c.welcome.stream.fps), (2560, 1440, 30));
    assert_eq!(c.welcome.features & FEATURE_CLIP, 0, "Zwischenablage am Host ausgeschaltet");
}
