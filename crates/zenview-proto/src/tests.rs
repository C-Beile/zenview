//! Integrationstests über echte Loopback-Sockets: Koppeln, Sitzung, Medienkanal.

use crate::control::*;
use crate::framing::{read_preamble, write_preamble, Mode};
use crate::media::*;
use crate::pairing::*;
use crate::session::*;
use std::net::{TcpListener, TcpStream};
use std::thread;

fn pair_once(host_pin: &str, client_pin: &str) -> (crate::Result<PeerInfo>, crate::Result<PeerInfo>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let host_pin = host_pin.to_string();
    let t = thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        assert_eq!(read_preamble(&mut s).unwrap(), Mode::Pair);
        pair_responder(&mut s, &host_pin, &PeerInfo { public: [1; 32], name: "Host".into() }, |_| Ok(()))
    });
    let mut c = TcpStream::connect(addr).unwrap();
    write_preamble(&mut c, Mode::Pair).unwrap();
    let client = pair_initiator(&mut c, client_pin, &PeerInfo { public: [2; 32], name: "Client".into() });
    (client, t.join().unwrap())
}

#[test]
fn pairing_with_correct_pin() {
    let (c, h) = pair_once("123456", "123456");
    let host_seen_by_client = c.unwrap();
    let client_seen_by_host = h.unwrap();
    assert_eq!(host_seen_by_client.name, "Host");
    assert_eq!(host_seen_by_client.public, [1; 32]);
    assert_eq!(client_seen_by_host.name, "Client");
    assert_eq!(client_seen_by_host.public, [2; 32]);
}

#[test]
fn pairing_with_wrong_pin_fails_on_both_sides() {
    let (c, h) = pair_once("123456", "654321");
    let msg = c.unwrap_err().to_string();
    assert!(msg.contains("Falsche PIN"), "{msg}");
    assert!(h.is_err());
}

#[test]
fn pairing_refusal_reason_reaches_client() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let t = thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        read_preamble(&mut s).unwrap();
        pair_responder(&mut s, "123456", &PeerInfo { public: [1; 32], name: "Host".into() }, |_| Err("nicht zugelassen".into()))
    });
    let mut c = TcpStream::connect(addr).unwrap();
    write_preamble(&mut c, Mode::Pair).unwrap();
    let e = pair_initiator(&mut c, "123456", &PeerInfo { public: [2; 32], name: "Client".into() }).unwrap_err().to_string();
    assert!(e.contains("nicht zugelassen"), "{e}");
    assert!(t.join().unwrap().is_err());
}

#[test]
fn pairing_without_invite_tells_client_why() {
    use crate::access::{AccessController, ApprovalMode};
    let dir = std::env::temp_dir().join(format!("zv-noinv-{}", std::process::id()));
    let ac = AccessController::new(crate::store::Store::load_or_create_in(&dir, "host").unwrap(), ApprovalMode::Auto);
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let t = thread::spawn(move || crate::hostnet::accept(l.accept().unwrap().0, &ac).err().map(|e| e.to_string()));
    let mut c = TcpStream::connect(addr).unwrap();
    write_preamble(&mut c, Mode::Pair).unwrap();
    let e = pair_initiator(&mut c, "123456", &PeerInfo { public: [2; 32], name: "C".into() }).unwrap_err().to_string();
    assert!(e.contains("keine offene Einladung"), "{e}");
    assert!(t.join().unwrap().is_some());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn session_control_and_media() {
    let host = generate_keys().unwrap();
    let client = generate_keys().unwrap();
    let (host_pub, client_pub) = (host.public, client.public);

    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let h = thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        assert_eq!(read_preamble(&mut s).unwrap(), Mode::Session);
        let est = handshake_responder(&mut s, &host, |p| *p == client_pub).unwrap();
        let (mut tx, mut rx) = split(s, &est).unwrap();
        let msg: ClientMsg = rx.recv().unwrap();
        assert!(matches!(msg, ClientMsg::Ping(42)));
        tx.send(&HostMsg::Pong(42)).unwrap();
        let ev: ClientMsg = rx.recv().unwrap();
        assert!(matches!(ev, ClientMsg::Input(InputEvent::Key { scancode: 0x1E, extended: false, down: true })));
        MediaKeys::derive(&est.handshake_hash).session_id
    });

    let mut s = TcpStream::connect(addr).unwrap();
    write_preamble(&mut s, Mode::Session).unwrap();
    let est = handshake_initiator(&mut s, &client, &host_pub).unwrap();
    let (mut tx, mut rx) = split(s, &est).unwrap();
    tx.send(&ClientMsg::Ping(42)).unwrap();
    assert!(matches!(rx.recv::<HostMsg>().unwrap(), HostMsg::Pong(42)));
    tx.send(&ClientMsg::Input(InputEvent::Key { scancode: 0x1E, extended: false, down: true })).unwrap();
    let sid_host = h.join().unwrap();
    assert_eq!(sid_host, MediaKeys::derive(&est.handshake_hash).session_id);
}

#[test]
fn unpaired_client_is_rejected() {
    let host = generate_keys().unwrap();
    let stranger = generate_keys().unwrap();
    let host_pub = host.public;
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let h = thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        read_preamble(&mut s).unwrap();
        handshake_responder(&mut s, &host, |_| false).map(|_| ())
    });
    let mut s = TcpStream::connect(addr).unwrap();
    write_preamble(&mut s, Mode::Session).unwrap();
    assert!(handshake_initiator(&mut s, &stranger, &host_pub).is_err());
    assert!(matches!(h.join().unwrap(), Err(crate::Error::NotPaired)));
}

#[test]
fn wrong_host_key_is_rejected() {
    // Client erwartet einen anderen Host-Schlüssel (Man-in-the-Middle): Handshake muss scheitern.
    let real_host = generate_keys().unwrap();
    let client = generate_keys().unwrap();
    let expected = generate_keys().unwrap().public;
    let cp = client.public;
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let h = thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        read_preamble(&mut s).unwrap();
        let _ = handshake_responder(&mut s, &real_host, |p| *p == cp);
    });
    let mut s = TcpStream::connect(addr).unwrap();
    write_preamble(&mut s, Mode::Session).unwrap();
    assert!(handshake_initiator(&mut s, &client, &expected).is_err());
    let _ = h.join();
}

#[test]
fn media_packets_authenticate() {
    let hash = [9u8; 32];
    let keys = MediaKeys::derive(&hash);
    let host = MediaCrypto::new(&keys, Role::Host);
    let client = MediaCrypto::new(&keys, Role::Client);

    let pkt = host.seal(KIND_VIDEO, 77, b"hallo video");
    let (kind, seq, pt) = client.open(&pkt).unwrap();
    assert_eq!((kind, seq, pt.as_slice()), (KIND_VIDEO, 77, &b"hallo video"[..]));

    // Manipulation (Header oder Nutzdaten) muss auffallen.
    let mut bad = pkt.clone();
    bad[HEADER + 1] ^= 1;
    assert!(client.open(&bad).is_err());
    let mut bad = pkt.clone();
    bad[0] = KIND_HELLO;
    assert!(client.open(&bad).is_err());
    // Falsche Richtung: Host kann eigene Pakete nicht als eingehend lesen.
    assert!(host.open(&pkt).is_err());
    // Fremde Session.
    let other = MediaCrypto::new(&MediaKeys::derive(&[1u8; 32]), Role::Client);
    assert!(other.open(&pkt).is_err());
}

#[test]
fn store_roundtrip() {
    let dir = std::env::temp_dir().join(format!("zv-test-{}", std::process::id()));
    std::env::set_var("ZENVIEW_DIR", &dir);
    let mut s = crate::store::Store::load_or_create("client").unwrap();
    let k = s.keys().unwrap();
    s.add_peer("Spiele-PC", &[7; 32], Some("192.168.0.5:47990".into())).unwrap();
    let s2 = crate::store::Store::load_or_create("client").unwrap();
    assert_eq!(s2.keys().unwrap().public, k.public);
    assert!(s2.is_paired(&[7; 32]));
    assert!(!s2.is_paired(&[8; 32]));
    assert_eq!(s2.find_by_name("spiele-pc").unwrap().addr.as_deref(), Some("192.168.0.5:47990"));
    let _ = std::fs::remove_dir_all(dir);
}

/// Ende-zu-Ende der Videostrecke mit Paketverlust: packetize → verschlüsseln → (Verlust,
/// Umordnung, Duplikate) → entschlüsseln → Reassembler. Gelieferte Frames müssen bitgenau
/// sein; bei 3 % Paketverlust und 10 % FEC muss der Großteil ankommen.
#[test]
fn video_path_with_loss_reorder_duplicates() {
    use crate::video::*;
    use std::time::Instant;
    let keys = MediaKeys::derive(&[5u8; 32]);
    let host = MediaCrypto::new(&keys, Role::Host);
    let client = MediaCrypto::new(&keys, Role::Client);

    let mut rng = 0x1234_5678_9abc_def0u64;
    let mut rnd = move || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    let mut re = Reassembler::new();
    let (mut sent, mut delivered, mut seq) = (0u32, 0u32, 1u64);
    for frame_id in 1..=400u32 {
        let len = 200 + (rnd() % 60_000) as usize;
        let data: Vec<u8> = (0..len).map(|i| (i as u64 ^ frame_id as u64 ^ 0x5a) as u8).collect();
        let key = frame_id % 50 == 1;
        let shards = packetize(frame_id, &data, if key { FLAG_KEY } else { 0 }, 0, 77, 10);
        sent += 1;
        let mut wire: Vec<Vec<u8>> = Vec::new();
        for s in &shards {
            let pkt = host.seal(KIND_VIDEO, seq, s);
            seq += 1;
            if rnd() % 100 < 3 {
                continue; // verloren
            }
            wire.push(pkt.clone());
            if rnd() % 100 < 2 {
                wire.push(pkt); // Duplikat
            }
        }
        // leichte Umordnung: benachbarte Pakete tauschen
        for i in (1..wire.len()).step_by(7) {
            wire.swap(i - 1, i);
        }
        for pkt in wire {
            let (kind, _s, shard) = client.open(&pkt).unwrap();
            assert_eq!(kind, KIND_VIDEO);
            if let Some(f) = re.push(&shard, Instant::now()).unwrap() {
                assert_eq!(f.data, data, "Frame {frame_id} beschädigt");
                assert_eq!(f.host_us, 77);
                delivered += 1;
            }
        }
    }
    assert!(delivered as f32 / sent as f32 > 0.85, "nur {delivered}/{sent} Frames angekommen");
    println!("Frames geliefert: {delivered}/{sent}");
}

// ---------------------------------------------------------------------------
// Zugriffssteuerung (Freunde, Geräte, Einladungen, Freigaben)

mod access_tests {
    use crate::access::*;
    use crate::pairing::PeerInfo;
    use crate::store::Store;
    use std::sync::Arc;
    use std::time::Duration;

    fn controller(tag: &str, mode: ApprovalMode, timeout_ms: u64) -> (Arc<AccessController>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("zv-access-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::load_or_create_in(&dir, "host").unwrap();
        (AccessController::with_timeout(store, mode, Duration::from_millis(timeout_ms)), dir)
    }

    fn peer(b: u8, name: &str) -> PeerInfo {
        PeerInfo { public: [b; 32], name: name.into() }
    }

    fn pair(ac: &Arc<AccessController>, friend: &str, p: &PeerInfo) -> bool {
        ac.create_invite(friend, Duration::from_secs(60)).unwrap();
        ac.begin_pairing_attempt().unwrap();
        ac.approve_pairing(p)
    }

    #[test]
    fn friend_can_only_use_own_registered_devices() {
        let (ac, dir) = controller("own", ApprovalMode::Auto, 500);
        assert!(pair(&ac, "Anna", &peer(1, "Annas Laptop")));
        assert!(ac.is_known_active(&[1; 32]));
        assert!(!ac.is_known_active(&[9; 32]), "unbekanntes Gerät darf nicht durch");
        let a = ac.authorize_session(&[1; 32]).unwrap();
        assert_eq!((a.friend.as_str(), a.device.as_str()), ("Anna", "Annas Laptop"));
        assert!(ac.authorize_session(&[9; 32]).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn device_limit_and_single_owner() {
        let (ac, dir) = controller("limit", ApprovalMode::Auto, 500);
        assert!(pair(&ac, "Anna", &peer(1, "Laptop")));
        assert!(pair(&ac, "Anna", &peer(2, "Handy")));
        // Standard: höchstens 2 Geräte → keine dritte Einladung möglich.
        assert!(ac.create_invite("Anna", Duration::from_secs(60)).is_err());
        // Ein Gerät, das schon Anna gehört, kann nicht Ben zugeordnet werden.
        ac.create_invite("Ben", Duration::from_secs(60)).unwrap();
        ac.begin_pairing_attempt().unwrap();
        assert!(!ac.approve_pairing(&peer(1, "Laptop")), "Gerät von Anna darf nicht zu Ben wechseln");
        let snap = ac.snapshot();
        assert_eq!(snap.friends.iter().find(|f| f.name == "Anna").unwrap().devices.len(), 2);
        assert_eq!(snap.friends.iter().find(|f| f.name == "Ben").unwrap().devices.len(), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn invite_pin_is_limited_and_single_use() {
        let (ac, dir) = controller("pin", ApprovalMode::Auto, 500);
        let inv = ac.create_invite("Anna", Duration::from_secs(60)).unwrap();
        assert_eq!(inv.pin.len(), 6);
        assert!(ac.begin_pairing_attempt().is_ok());
        assert!(ac.approve_pairing(&peer(1, "Laptop")));
        // PIN ist verbraucht
        assert!(ac.begin_pairing_attempt().is_err());
        // abgelaufene Einladung
        ac.create_invite("Ben", Duration::from_millis(1)).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        assert!(ac.begin_pairing_attempt().is_err());
        assert!(ac.snapshot().invite.is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn blocking_device_and_friend() {
        let (ac, dir) = controller("block", ApprovalMode::Auto, 500);
        assert!(pair(&ac, "Anna", &peer(1, "Laptop")));
        ac.set_device_blocked(&hex::encode([1u8; 32]), true).unwrap();
        assert!(!ac.is_known_active(&[1; 32]));
        assert!(ac.authorize_session(&[1; 32]).is_err());
        ac.set_device_blocked(&hex::encode([1u8; 32]), false).unwrap();
        assert!(ac.authorize_session(&[1; 32]).is_ok());
        ac.update_friend("Anna", |f| f.blocked = true).unwrap();
        assert!(ac.authorize_session(&[1; 32]).is_err());
        assert!(ac.create_invite("Anna", Duration::from_secs(5)).is_err());
        ac.remove_friend("Anna").unwrap();
        assert!(!ac.is_known_active(&[1; 32]));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn single_session_and_kick() {
        let (ac, dir) = controller("session", ApprovalMode::Auto, 500);
        assert!(pair(&ac, "Anna", &peer(1, "Laptop")));
        assert!(pair(&ac, "Anna", &peer(2, "Handy")));
        let a1 = ac.authorize_session(&[1; 32]).unwrap();
        let a2 = ac.authorize_session(&[2; 32]).unwrap();
        let g1 = ac.begin_session(&a1, 0).unwrap();
        let err = ac.begin_session(&a2, 0).err().unwrap();
        assert!(err.contains("Anna") && err.contains("Laptop"), "{err}");
        assert_eq!(ac.snapshot().session.unwrap().device, "Laptop");
        // Sperren des verbundenen Geräts beendet die Sitzung (Flag wird gesetzt).
        assert!(!g1.kicked.load(std::sync::atomic::Ordering::SeqCst));
        ac.set_device_blocked(&hex::encode([1u8; 32]), true).unwrap();
        assert!(g1.kicked.load(std::sync::atomic::Ordering::SeqCst));
        drop(g1);
        assert!(ac.snapshot().session.is_none());
        assert!(ac.begin_session(&a2, 0).is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn same_device_replaces_its_own_session() {
        let (ac, dir) = controller("replace", ApprovalMode::Auto, 500);
        assert!(pair(&ac, "Anna", &peer(1, "Laptop")));
        let a1 = ac.authorize_session(&[1; 32]).unwrap();
        let g1 = ac.begin_session(&a1, 0).unwrap();
        let ac2 = ac.clone();
        let a1b = a1.clone();
        // Die neue Sitzung wartet, bis die alte (nach dem Kick) freigegeben wird.
        let t = std::thread::spawn(move || ac2.begin_session(&a1b, 0).map(|g| drop(g)));
        for _ in 0..50 {
            if g1.kicked.load(std::sync::atomic::Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(g1.kicked.load(std::sync::atomic::Ordering::SeqCst), "alte Sitzung muss beendet werden");
        drop(g1);
        assert!(t.join().unwrap().is_ok(), "neue Sitzung desselben Geräts muss starten");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn one_device_can_open_one_window_per_monitor() {
        let (ac, dir) = controller("windows", ApprovalMode::Auto, 500);
        assert!(pair(&ac, "Anna", &peer(1, "Laptop")));
        assert!(pair(&ac, "Anna", &peer(2, "Handy")));
        let a1 = ac.authorize_session(&[1; 32]).unwrap();
        let a2 = ac.authorize_session(&[2; 32]).unwrap();
        let g0 = ac.begin_session(&a1, 0).unwrap();
        let g1 = ac.begin_session(&a1, 1).expect("zweiter Monitor desselben Geräts");
        assert_eq!(ac.snapshot().session.unwrap().windows, 2);
        assert!(!g0.kicked.load(std::sync::atomic::Ordering::SeqCst), "anderer Monitor wird nicht verdrängt");
        // Fremdes Gerät bleibt draußen, solange irgendein Fenster offen ist.
        assert!(ac.begin_session(&a2, 0).is_err());
        drop(g0);
        assert_eq!(ac.snapshot().session.unwrap().windows, 1);
        assert!(ac.begin_session(&a2, 0).is_err(), "noch ein Fenster offen");
        // Sperren des Geräts beendet alle Fenster.
        ac.set_device_blocked(&hex::encode([1u8; 32]), true).unwrap();
        assert!(g1.kicked.load(std::sync::atomic::Ordering::SeqCst));
        drop(g1);
        assert!(ac.snapshot().session.is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn host_must_approve_new_devices_in_ask_mode() {
        let (ac, dir) = controller("ask", ApprovalMode::Ask, 3000);
        ac.create_invite("Anna", Duration::from_secs(60)).unwrap();
        ac.begin_pairing_attempt().unwrap();
        let ac2 = ac.clone();
        let t = std::thread::spawn(move || ac2.approve_pairing(&peer(1, "Laptop")));
        // Host sieht die Anfrage und erlaubt sie.
        let id = loop {
            if let Some(p) = ac.snapshot().pending.first() {
                assert_eq!((p.friend.as_str(), p.device.as_str()), ("Anna", "Laptop"));
                break p.id;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(ac.decide(id, true));
        assert!(t.join().unwrap());
        assert!(ac.is_known_active(&[1; 32]));

        // Ablehnung
        ac.create_invite("Ben", Duration::from_secs(60)).unwrap();
        ac.begin_pairing_attempt().unwrap();
        let ac2 = ac.clone();
        let t = std::thread::spawn(move || ac2.approve_pairing(&peer(2, "PC")));
        let id = loop {
            if let Some(p) = ac.snapshot().pending.first() {
                break p.id;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        ac.decide(id, false);
        assert!(!t.join().unwrap());
        assert!(!ac.is_known_active(&[2; 32]));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn unanswered_requests_time_out_as_denied() {
        let (ac, dir) = controller("timeout", ApprovalMode::Ask, 150);
        ac.create_invite("Anna", Duration::from_secs(60)).unwrap();
        ac.begin_pairing_attempt().unwrap();
        assert!(!ac.approve_pairing(&peer(1, "Laptop")), "ohne Antwort muss abgelehnt werden");
        assert!(ac.snapshot().pending.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn ask_each_time_applies_to_connections() {
        let (ac, dir) = controller("connect", ApprovalMode::Ask, 3000);
        // Gerät direkt registrieren (ohne Rückfrage), dann "jedes Mal fragen" aktivieren.
        ac.set_mode(ApprovalMode::Auto);
        assert!(pair(&ac, "Anna", &peer(1, "Laptop")));
        ac.update_friend("Anna", |f| f.ask_each_time = true).unwrap();
        ac.set_mode(ApprovalMode::Ask);
        let ac2 = ac.clone();
        let t = std::thread::spawn(move || ac2.authorize_session(&[1; 32]));
        let id = loop {
            if let Some(p) = ac.snapshot().pending.first() {
                break p.id;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        ac.decide(id, true);
        assert!(t.join().unwrap().is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn permissions_follow_friend_policy() {
        let (ac, dir) = controller("perm", ApprovalMode::Auto, 500);
        assert!(pair(&ac, "Anna", &peer(1, "Laptop")));
        ac.update_friend("Anna", |f| {
            f.allow_input = false;
            f.allow_gamepad = false;
            f.max_devices = 99; // wird auf 10 begrenzt
        })
        .unwrap();
        let a = ac.authorize_session(&[1; 32]).unwrap();
        assert!(!a.allow_input && !a.allow_gamepad);
        assert_eq!(ac.snapshot().friends[0].max_devices, 10);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn invalid_names_rejected() {
        let (ac, dir) = controller("names", ApprovalMode::Auto, 500);
        assert!(ac.create_invite("", Duration::from_secs(5)).is_err());
        assert!(ac.create_invite("   ", Duration::from_secs(5)).is_err());
        assert!(ac.create_invite("a\nb", Duration::from_secs(5)).is_err());
        assert!(ac.create_invite(&"x".repeat(40), Duration::from_secs(5)).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn store_persists_friends_and_devices() {
        let (ac, dir) = controller("persist", ApprovalMode::Auto, 500);
        assert!(pair(&ac, "Anna", &peer(1, "Laptop")));
        drop(ac);
        let s = Store::load_or_create_in(&dir, "host").unwrap();
        assert!(s.is_paired(&[1; 32]));
        assert_eq!(s.friends().len(), 1);
        assert_eq!(s.devices_of("anna").len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
