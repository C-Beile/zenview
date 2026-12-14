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
        pair_responder(&mut s, &host_pin, &PeerInfo { public: [1; 32], name: "Host".into() })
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
    assert!(c.is_err());
    assert!(h.is_err());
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
