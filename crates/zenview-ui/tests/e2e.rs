//! Ende-zu-Ende-Test ohne Windows: echter Host-Listener (hostnet) + echte HTTP-API der Oberfläche
//! + Client-Netzwerkschicht. Streaming (Capture/Encoder) ist Windows-only und hier nicht dabei.

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;
use zenview_proto::access::{AccessController, ApprovalMode};
use zenview_proto::clientnet;
use zenview_proto::control::{ClientHello, HostMsg, MonitorInfo, StreamInfo, Welcome};
use zenview_proto::hostnet::{self, Accepted};
use zenview_proto::session::split;
use zenview_proto::store::Store;

struct Be;
impl zenview_ui::Backend for Be {
    fn host_available(&self) -> bool { true }
    fn host_port(&self) -> u16 { 1 }
    fn connect(&self, _: &str, _: Option<u8>, _: bool, _: Option<String>) -> Result<(), String> { Ok(()) }
    fn quit(&self) {}
}

fn http(port: u16, method: &str, path: &str, token: Option<&str>, host: Option<&str>, body: &str) -> (u16, Value) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(70))).unwrap();
    let host = host.map(String::from).unwrap_or(format!("127.0.0.1:{port}"));
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nContent-Length: {}\r\n", body.len());
    if let Some(t) = token { req += &format!("X-Zenview-Token: {t}\r\n"); }
    req += "\r\n";
    s.write_all(req.as_bytes()).unwrap();
    s.write_all(body.as_bytes()).unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    let code: u16 = out.split_whitespace().nth(1).unwrap().parse().unwrap();
    let body = out.split("\r\n\r\n").nth(1).unwrap_or("");
    (code, serde_json::from_str(body).unwrap_or(Value::Null))
}

/// Minimaler Host: nimmt Verbindungen an, koppelt, prüft Zugriff, antwortet mit Welcome.
fn spawn_host(access: Arc<AccessController>) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for c in l.incoming() {
            let (a, c) = (access.clone(), c.unwrap());
            std::thread::spawn(move || match hostnet::accept(c, &a) {
                Ok(Accepted::Session(stream, est)) => {
                    let (mut tx, mut rx) = split(stream, &est).unwrap();
                    rx.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
                    if let Ok(adm) = hostnet::admit(&a, &mut tx, &mut rx, &est) {
                        let _ = tx.send(&HostMsg::Welcome(Welcome {
                            host_name: "H".into(),
                            monitors: vec![MonitorInfo { index: 0, name: "m".into(), width: 1920, height: 1080, refresh_hz: 60, x: 0, y: 0, virt: false }],
                            stream: StreamInfo { monitor: 0, width: 1920, height: 1080, fps: 60, bitrate_kbps: 1000 },
                            features: 0,
                            note: String::new(),
                        }));
                        std::thread::sleep(Duration::from_millis(1500)); // Sitzung „läuft“
                        drop(adm);
                    }
                }
                _ => {}
            });
        }
    });
    port
}

fn hello() -> ClientHello {
    ClientHello { name: "x".into(), monitor: 0, max_fps: 60, bitrate_kbps: 1000, target_height: 0, features: 0 }
}

#[test]
fn friends_use_only_their_own_devices() {
    let host_dir = tempfile::tempdir().unwrap();
    let ui_dir = tempfile::tempdir().unwrap();
    std::env::set_var("ZENVIEW_DIR", ui_dir.path());
    let access = AccessController::new(Store::load_or_create_in(host_dir.path(), "host").unwrap(), ApprovalMode::Auto);
    let host_port = spawn_host(access.clone());

    let ui_client = Store::load_or_create_in(ui_dir.path(), "client").unwrap();
    let run = zenview_ui::start(access.clone(), ui_client, Arc::new(Be), 0).unwrap();
    let (p, t) = (run.port, run.token.clone());
    let t = Some(t.as_str());

    // --- Schutz der API
    assert_eq!(http(p, "GET", "/api/state", None, None, "").0, 401);
    assert_eq!(http(p, "GET", "/api/state", Some("falsch"), None, "").0, 401);
    assert_eq!(http(p, "GET", "/api/state", t, Some("evil.example:80"), "").0, 403);
    assert_eq!(http(p, "GET", "/", None, Some("evil.example"), "").0, 403);
    assert_eq!(http(p, "GET", "/", None, None, "").0, 200);
    assert_eq!(http(p, "GET", "/api/state", t, None, "").0, 200);

    // --- Anna wird eingeladen und koppelt ihr Gerät über die API
    let (c, r) = http(p, "POST", "/api/invite", t, None, &json!({"friend":"Anna"}).to_string());
    assert_eq!(c, 200, "{r}");
    let pin = access.snapshot().invite.unwrap().pin;
    let addr = format!("127.0.0.1:{host_port}");
    let (c, r) = http(p, "POST", "/api/client/pair", t, None, &json!({"addr":addr,"pin":"000000"}).to_string());
    assert_eq!(c, 400, "falsche PIN muss scheitern: {r}");
    let (c, r) = http(p, "POST", "/api/client/pair", t, None, &json!({"addr":addr,"pin":pin}).to_string());
    assert_eq!(c, 200, "{r}");
    let snap = access.snapshot();
    assert_eq!(snap.friends.len(), 1);
    assert_eq!(snap.friends[0].devices.len(), 1);
    assert!(snap.invite.is_none(), "Einladung ist verbraucht");
    let (_, st) = http(p, "GET", "/api/state", t, None, "");
    assert_eq!(st["client"]["hosts"].as_array().unwrap().len(), 1);

    assert_eq!(st["preset"], "ausgewogen");
    assert_eq!(http(p, "POST", "/api/settings/client", t, None, &json!({"key":"preset","value":"beste"}).to_string()).0, 200);
    let (_, st) = http(p, "GET", "/api/state", t, None, "");
    assert_eq!(st["preset"], "beste");
    // Einladung ohne Namen = eigenes Gerät des Besitzers (dort sind mehr Geräte erlaubt)
    assert_eq!(http(p, "POST", "/api/invite", t, None, "{}").0, 200);
    let own = access.snapshot().friends.into_iter().find(|f| f.name == zenview_proto::access::OWNER).unwrap();
    assert_eq!(own.max_devices, 10);
    assert_eq!(http(p, "POST", "/api/friend/remove", t, None, &json!({"friend": zenview_proto::access::OWNER}).to_string()).0, 200);

    // --- Annas Gerät darf verbinden
    let c1 = Store::load_or_create_in(ui_dir.path(), "client").unwrap();
    let host_pub = c1.peer_key(&c1.peers()[0]).unwrap();
    let conn = clientnet::connect(addr.parse().unwrap(), &host_pub, &c1.keys().unwrap(), hello()).expect("Annas Gerät muss rein");
    assert_eq!(conn.welcome.host_name, "H");
    // Dasselbe Gerät verbindet sich erneut (z. B. Monitorwechsel): die neue Sitzung ersetzt die alte.
    let conn2 = clientnet::connect(addr.parse().unwrap(), &host_pub, &c1.keys().unwrap(), hello()).expect("dasselbe Gerät darf seine Sitzung ersetzen");
    assert_eq!(access.snapshot().session.as_ref().map(|s| s.device.clone()), Some(c1.name().to_string()));
    drop(conn);
    drop(conn2);
    std::thread::sleep(Duration::from_millis(1700));

    // --- Ein fremdes Gerät (nicht gekoppelt) kommt nicht rein, auch nicht mit Annas Host-Schlüssel
    let other = Store::load_or_create_in(tempfile::tempdir().unwrap().path(), "client").unwrap();
    assert!(clientnet::connect(addr.parse().unwrap(), &host_pub, &other.keys().unwrap(), hello()).is_err(), "fremdes Gerät darf nicht rein");

    // --- Zweites Gerät für Anna mit abgelaufener/leerer Einladung scheitert; Limit 1 Gerät
    let (c, _) = http(p, "POST", "/api/friend", t, None, &json!({"friend":"Anna","key":"max_devices","number":1}).to_string());
    assert_eq!(c, 200);
    let (c, r) = http(p, "POST", "/api/invite", t, None, &json!({"friend":"Anna"}).to_string());
    assert_eq!(c, 400, "Gerätelimit erreicht: {r}");

    // --- Sperren: Annas Gerät kommt nicht mehr rein
    let id = access.snapshot().friends[0].devices[0].id.clone();
    assert_eq!(http(p, "POST", "/api/device/block", t, None, &json!({"id":id,"flag":true}).to_string()).0, 200);
    assert!(clientnet::connect(addr.parse().unwrap(), &host_pub, &c1.keys().unwrap(), hello()).is_err(), "gesperrtes Gerät darf nicht rein");
    assert_eq!(http(p, "POST", "/api/device/block", t, None, &json!({"id":id,"flag":false}).to_string()).0, 200);
    let ok = clientnet::connect(addr.parse().unwrap(), &host_pub, &c1.keys().unwrap(), hello());
    assert!(ok.is_ok(), "entsperrt kommt wieder rein");
    drop(ok);
    std::thread::sleep(Duration::from_millis(1700));

    // --- Hosting aus: abgelehnt
    assert_eq!(http(p, "POST", "/api/host/enable", t, None, &json!({"flag":false}).to_string()).0, 200);
    let e = clientnet::connect(addr.parse().unwrap(), &host_pub, &c1.keys().unwrap(), hello()).err().unwrap();
    assert!(e.to_string().contains("keine Verbindungen"), "{e}");

    // --- Freund entfernen: Gerät ist weg
    assert_eq!(http(p, "POST", "/api/host/enable", t, None, &json!({"flag":true}).to_string()).0, 200);
    assert_eq!(http(p, "POST", "/api/friend/remove", t, None, &json!({"friend":"Anna"}).to_string()).0, 200);
    assert!(clientnet::connect(addr.parse().unwrap(), &host_pub, &c1.keys().unwrap(), hello()).is_err());
    assert!(access.snapshot().friends.is_empty());
}
