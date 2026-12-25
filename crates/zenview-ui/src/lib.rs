//! Zenview-Oberfläche: kleiner lokaler Webserver (nur 127.0.0.1) mit eingebetteter Seite.
//!
//! Schutz: zufälliges Token (nur in der URL nach `#`, wird als Header gesendet), Prüfung des
//! Host-Headers gegen DNS-Rebinding, kein CORS. Andere Programme desselben Nutzers können das
//! Token nur aus `ui.json` lesen – gegen lokale Schadsoftware im selben Konto schützt das nicht.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::Read;
use std::net::UdpSocket;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zenview_proto::access::{AccessController, ApprovalMode};
use zenview_proto::clientnet;
use zenview_proto::discover::{self, Found};
use zenview_proto::settings::{preset_of, ClientSettings, Entry, HostSettings, PRESETS};
use zenview_proto::store::Store;

pub mod reach;

const INDEX_HTML: &str = include_str!("../web/index.html");

/// Statische Dateien der Oberfläche (Pfad, Inhalt, Typ). Bewusst eingebettet: eine Datei, keine Installation.
/// Eigene Dateien (`'self'`) und Inline-Stile (für dynamisch gesetzte Farben/Breiten); Skripte nur aus eigenen Dateien.
const CSP: &str = "default-src 'self'; style-src 'self' 'unsafe-inline'; script-src 'self'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'";

const ASSETS: &[(&str, &str, &str)] = &[
    ("/css/theme.css", include_str!("../web/css/theme.css"), "text/css; charset=utf-8"),
    ("/css/app.css", include_str!("../web/css/app.css"), "text/css; charset=utf-8"),
    ("/js/theme.js", include_str!("../web/js/theme.js"), "application/javascript; charset=utf-8"),
    ("/js/core.js", include_str!("../web/js/core.js"), "application/javascript; charset=utf-8"),
    ("/js/computers.js", include_str!("../web/js/computers.js"), "application/javascript; charset=utf-8"),
    ("/js/this.js", include_str!("../web/js/this.js"), "application/javascript; charset=utf-8"),
    ("/js/virtual.js", include_str!("../web/js/virtual.js"), "application/javascript; charset=utf-8"),
    ("/js/settings.js", include_str!("../web/js/settings.js"), "application/javascript; charset=utf-8"),
    ("/js/help.js", include_str!("../web/js/help.js"), "application/javascript; charset=utf-8"),
    ("/js/main.js", include_str!("../web/js/main.js"), "application/javascript; charset=utf-8"),
];

fn asset(url: &str) -> Option<(&'static str, &'static str)> {
    ASSETS.iter().find(|(p, _, _)| *p == url).map(|(_, body, ty)| (*body, *ty))
}

/// Was die Oberfläche von der umgebenden Anwendung braucht.
pub trait Backend: Send + Sync + 'static {
    /// Kann dieser Rechner hosten (Windows oder macOS)?
    fn host_available(&self) -> bool;
    fn host_port(&self) -> u16;
    /// Öffnet ein Stream-Fenster zum gekoppelten Host `host_name`.
    /// `monitor` = Host-Monitor (Index); None = gespeicherte Einstellung.
    /// `all` = zusätzlich alle weiteren Monitore des Hosts in eigenen Fenstern öffnen.
    /// `addr` = im eigenen Netzwerk gefundene Adresse, die zuerst versucht werden soll.
    fn connect(&self, host_name: &str, monitor: Option<u8>, all: bool, addr: Option<String>) -> Result<(), String>;
    /// Bildschirme dieses PCs (nur wenn er hosten kann): [{index,name,width,height,hz,primary}]
    fn host_monitors(&self) -> Vec<Value> {
        Vec::new()
    }
    /// Ton-Übersicht für die Oberfläche: {"outputs":[Namen],"cable":Name|null}.
    fn audio_info(&self) -> Value {
        Value::Null
    }
    /// Zustand der virtuellen Kamera: {"state":"ready"|"not_installed"|"unsupported","text":…,"name":…} oder Null (nicht verfügbar).
    fn camera_info(&self) -> Value {
        Value::Null
    }
    /// Virtuelle Kamera einrichten (`true`, Administrator-Abfrage) bzw. entfernen (`false`). Blockiert bis zur Antwort.
    fn camera_setup(&self, install: bool) -> Result<(), String> {
        let _ = install;
        Err("Die virtuelle Kamera gibt es nur unter Windows.".into())
    }
    /// Zustand der virtuellen Monitore (Treiber): {"state","text","bundled","count","max","presets":[{width,height,hz}],"guests"} oder Null.
    fn vdisplay_info(&self) -> Value {
        Value::Null
    }
    /// Legt einen virtuellen Monitor an (der Host-Besitzer hat in der Oberfläche geklickt – keine weitere Nachfrage).
    fn vdisplay_add(&self, width: u32, height: u32, hz: u32) -> Result<(), String> {
        let _ = (width, height, hz);
        Err("Virtuelle Monitore gibt es nur unter Windows.".into())
    }
    /// Entfernt einen virtuellen Monitor: `Some(n)` = der n-te (0 = erster der Liste in `vdisplay_info.displays`), `None` = der zuletzt angelegte.
    fn vdisplay_remove(&self, index: Option<usize>) -> Result<(), String> {
        let _ = index;
        Err("Virtuelle Monitore gibt es nur unter Windows.".into())
    }
    /// Einmalige Einrichtung (Administrator-Abfrage) bzw. Entfernen der Zusatzkomponenten `"camera"` / `"vdisplay"`.
    fn admin_setup(&self, components: &[String], install: bool) -> Result<(), String> {
        let _ = (components, install);
        Err("Die Einrichtung gibt es nur unter Windows.".into())
    }
    /// Nur macOS: (Bildschirmaufnahme erlaubt, Steuern erlaubt). `None` = hier nicht nötig.
    fn permissions(&self) -> Option<(bool, bool)> {
        None
    }
    /// Fragt nach einer Erlaubnis (`"screen"` / `"control"`) und öffnet die passende Systemeinstellung.
    fn request_permission(&self, which: &str) {
        let _ = which;
    }
    /// Beendet die Anwendung und startet sie neu.
    fn restart(&self) {}
    /// Holt das Programmfenster nach vorn (falls die Anwendung ein eigenes hat).
    fn show_window(&self) {}
    /// Beendet die ganze Anwendung.
    fn quit(&self);
    /// Erreichbarkeit aus dem Internet (UPnP/CGNAT/Tailscale), falls die Anwendung sie ermittelt.
    fn reach(&self) -> Option<Arc<reach::Reach>> {
        None
    }
    /// Zustand des Zenview-Netzes: {"address","online","relay"} oder None, wenn deaktiviert.
    fn link_info(&self) -> Option<Value> {
        None
    }
    /// Fehler beim Start des Host-Servers (z. B. Port belegt); None = läuft oder nicht verfügbar.
    fn host_error(&self) -> Option<String> {
        None
    }
    fn version(&self) -> String {
        env!("CARGO_PKG_VERSION").to_string()
    }
}

pub struct Ui {
    access: Arc<AccessController>,
    client: Mutex<Store>,
    backend: Arc<dyn Backend>,
    token: String,
    port: u16,
    lan: Arc<Mutex<Lan>>,
    /// Stand von client.json, den wir im Speicher haben
    client_seen: Mutex<Option<std::time::SystemTime>>,
}

/// Im eigenen Netzwerk gefundene Hosts; gesucht wird nur, solange die Oberfläche offen ist.
#[derive(Default)]
struct Lan {
    found: Vec<(Instant, Found)>,
    last_scan: Option<Instant>,
    busy: bool,
}

pub struct Running {
    pub port: u16,
    pub token: String,
    pub ui: Arc<Ui>,
}

impl Running {
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/#{}", self.port, self.token)
    }
}

/// Startet den Webserver in eigenen Threads. `port` 0 = beliebiger freier Port.
pub fn start(access: Arc<AccessController>, client: Store, backend: Arc<dyn Backend>, port: u16) -> Result<Running, String> {
    let server = tiny_http::Server::http(("127.0.0.1", port)).map_err(|e| format!("UI-Server: {e}"))?;
    let port = server.server_addr().to_ip().map(|a| a.port()).ok_or("UI-Server: keine Adresse")?;
    let token = {
        use rand::RngCore;
        let mut b = [0u8; 24];
        rand::rngs::OsRng.fill_bytes(&mut b);
        hex::encode(b)
    };
    let ui = Arc::new(Ui { access, client: Mutex::new(client), backend, token: token.clone(), port, lan: Default::default(), client_seen: Default::default() });
    let server = Arc::new(server);
    {
        let (ui, server) = (ui.clone(), server.clone());
        std::thread::Builder::new()
            .name("ui-http".into())
            .spawn(move || {
                for req in server.incoming_requests() {
                    let ui = ui.clone();
                    // Jede Anfrage in eigenem Thread: Koppeln/Verbinden kann lange blockieren.
                    std::thread::spawn(move || ui.handle(req));
                }
            })
            .map_err(|e| e.to_string())?;
    }
    Ok(Running { port, token, ui })
}

type Resp = (u16, String, &'static str);

fn err(code: u16, msg: impl Into<String>) -> Resp {
    (code, json!({ "error": msg.into() }).to_string(), "application/json")
}

fn ok(v: Value) -> Resp {
    (200, v.to_string(), "application/json")
}

#[derive(Serialize)]
struct EntryView {
    key: &'static str,
    value: String,
    help: &'static str,
}

fn entries(e: Vec<Entry>) -> Vec<EntryView> {
    e.into_iter().map(|e| EntryView { key: e.key, value: e.value, help: e.help }).collect()
}

/// Lokale Adressen, unter denen Freunde diesen Host erreichen können (grobe Schätzung).
fn local_addresses() -> Vec<String> {
    let mut v = Vec::new();
    // „Verbinden“ eines UDP-Sockets sendet nichts, liefert aber die bevorzugte lokale Adresse.
    if let Ok(s) = UdpSocket::bind("0.0.0.0:0") {
        if s.connect("192.0.2.1:9").is_ok() {
            if let Ok(a) = s.local_addr() {
                if !a.ip().is_unspecified() {
                    v.push(a.ip().to_string());
                }
            }
        }
    }
    v
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Body {
    name: String,
    friend: String,
    id: String,
    addr: String,
    pin: String,
    key: String,
    value: String,
    flag: Option<bool>,
    number: Option<u64>,
    allow: bool,
    ttl_s: Option<u64>,
    monitor: Option<u8>,
    all: bool,
    components: Option<Vec<String>>,
    width: Option<u32>,
    height: Option<u32>,
    hz: Option<u32>,
}

impl Ui {
    fn handle(&self, mut req: tiny_http::Request) {
        let method = req.method().clone();
        let url = req.url().split('?').next().unwrap_or("").to_string();
        let get = |n: &'static str| req.headers().iter().find(|h| h.field.equiv(n)).map(|h| h.value.as_str().to_string());
        let (host_hdr, token_hdr) = (get("Host"), get("X-Zenview-Token"));

        // Host-Header: nur Loopback mit unserem Port (Schutz vor DNS-Rebinding).
        let host_ok = host_hdr.map(|h| h == format!("127.0.0.1:{}", self.port) || h == format!("localhost:{}", self.port)).unwrap_or(false);
        let resp: Resp = if !host_ok {
            err(403, "falscher Host")
        } else if method == tiny_http::Method::Get && (url == "/" || url == "/index.html") {
            (200, INDEX_HTML.to_string(), "text/html; charset=utf-8")
        } else if method == tiny_http::Method::Get && asset(&url).is_some() {
            let (body, ty) = asset(&url).unwrap();
            (200, body.to_string(), ty)
        } else if !url.starts_with("/api/") {
            err(404, "nicht gefunden")
        } else if token_hdr.as_deref() != Some(self.token.as_str()) {
            err(401, "Token fehlt oder ist falsch – Fenster neu über Zenview öffnen")
        } else {
            let mut raw = String::new();
            let _ = req.as_reader().take(64 * 1024).read_to_string(&mut raw);
            match serde_json::from_str::<Body>(if raw.trim().is_empty() { "{}" } else { &raw }) {
                Ok(b) => {
                    self.access.touch_ui();
                    match self.route(&method, &url, b) {
                        Ok(v) => ok(v),
                        Err(e) => err(400, e),
                    }
                }
                Err(e) => err(400, format!("ungültige Anfrage: {e}")),
            }
        };
        let mut r = tiny_http::Response::from_string(resp.1).with_status_code(resp.0);
        for (k, v) in [("Content-Type", resp.2), ("Cache-Control", "no-store"), ("X-Content-Type-Options", "nosniff"), ("Referrer-Policy", "no-referrer"), ("Content-Security-Policy", CSP)] {
            r.add_header(tiny_http::Header::from_bytes(k.as_bytes(), v.as_bytes()).unwrap());
        }
        let _ = req.respond(r);
    }

    fn route(&self, method: &tiny_http::Method, url: &str, b: Body) -> Result<Value, String> {
        let post = *method == tiny_http::Method::Post;
        let e = |e: zenview_proto::Error| match e {
            zenview_proto::Error::Config(m) | zenview_proto::Error::Protocol(m) => m,
            other => other.to_string(),
        };
        match (post, url) {
            (false, "/api/state") => Ok(self.state()),
            (true, "/api/invite") => {
                let ttl = Duration::from_secs(b.ttl_s.unwrap_or(120).clamp(30, 900));
                // Ohne Namen: ein eigenes Gerät des Besitzers
                let who = if b.friend.trim().is_empty() { zenview_proto::access::OWNER } else { &b.friend };
                self.access.create_invite(who, ttl).map_err(e)?;
                Ok(json!({}))
            }
            (true, "/api/invite/cancel") => {
                self.access.cancel_invite();
                Ok(json!({}))
            }
            (true, "/api/decide") => {
                if self.access.decide(b.number.unwrap_or(0), b.allow) {
                    Ok(json!({}))
                } else {
                    Err("Anfrage nicht mehr offen".into())
                }
            }
            (true, "/api/kick") => Ok(json!({ "kicked": self.access.kick_active() })),
            (true, "/api/friend") => {
                self.access
                    .update_friend(&b.friend, |f| {
                        if let Some(v) = b.flag {
                            match b.key.as_str() {
                                "allow_input" => f.allow_input = v,
                                "allow_gamepad" => f.allow_gamepad = v,
                                "ask_each_time" => f.ask_each_time = v,
                                "blocked" => f.blocked = v,
                                _ => {}
                            }
                        }
                        if b.key == "max_devices" {
                            if let Some(n) = b.number {
                                f.max_devices = n.clamp(1, 10) as u8;
                            }
                        }
                    })
                    .map_err(e)?;
                if b.key == "blocked" && b.flag == Some(true) {
                    // Gesperrte Freunde fliegen sofort raus, falls sie gerade verbunden sind.
                    if self.access.snapshot().session.map(|s| s.friend == b.friend).unwrap_or(false) {
                        self.access.kick_active();
                    }
                }
                Ok(json!({}))
            }
            (true, "/api/friend/remove") => {
                self.access.remove_friend(&b.friend).map_err(e)?;
                Ok(json!({}))
            }
            (true, "/api/device/block") => {
                let was_active = self.access.snapshot().friends.iter().flat_map(|f| f.devices.iter()).any(|d| d.id == b.id && d.online);
                if !self.access.set_device_blocked(&b.id, b.flag.unwrap_or(true)).map_err(e)? {
                    return Err("Gerät nicht gefunden".into());
                }
                if was_active && b.flag.unwrap_or(true) {
                    self.access.kick_active();
                }
                Ok(json!({}))
            }
            (true, "/api/device/remove") => {
                let was_active = self.access.snapshot().friends.iter().flat_map(|f| f.devices.iter()).any(|d| d.id == b.id && d.online);
                if !self.access.remove_device(&b.id).map_err(e)? {
                    return Err("Gerät nicht gefunden".into());
                }
                if was_active {
                    self.access.kick_active();
                }
                Ok(json!({}))
            }
            (true, "/api/host/rename") => {
                self.access.rename_host(&b.name).map_err(e)?;
                Ok(json!({}))
            }
            (true, "/api/host/enable") => {
                let on = b.flag.unwrap_or(true);
                self.access.set_hosting_enabled(on);
                let mut s = HostSettings::load().map_err(e)?;
                s.hosting_enabled = on;
                s.save().map_err(e)?;
                Ok(json!({}))
            }
            (true, "/api/settings/host") => {
                let mut s = HostSettings::load().map_err(e)?;
                s.set(&b.key, &b.value).map_err(e)?;
                s.save().map_err(e)?;
                match b.key.as_str() {
                    "hosting_enabled" => self.access.set_hosting_enabled(s.hosting_enabled),
                    "confirm_new_devices" => self.access.set_mode(if s.confirm_new_devices { ApprovalMode::Ask } else { ApprovalMode::Auto }),
                    _ => {}
                }
                Ok(json!({}))
            }
            (true, "/api/settings/client") => {
                let mut s = ClientSettings::load().map_err(e)?;
                s.set(&b.key, &b.value).map_err(e)?;
                s.save().map_err(e)?;
                Ok(json!({}))
            }
            (true, "/api/settings/client/reset") => {
                ClientSettings::default().save().map_err(e)?;
                Ok(json!({}))
            }
            (true, "/api/client/rename") => {
                self.reload_client();
                self.client.lock().unwrap().set_name(&b.name).map_err(e)?;
                Ok(json!({}))
            }
            (true, "/api/client/pair") => {
                // Frischer Store von der Platte: die Sperre darf nicht während des (langen) Koppelns gehalten werden.
                let mut fresh = Store::load_or_create("client").map_err(e)?;
                let host = clientnet::pair(&b.addr, &b.pin, &mut fresh).map_err(e)?;
                *self.client.lock().unwrap() = fresh;
                self.lan.lock().unwrap().last_scan = None;
                Ok(json!({ "host": host }))
            }
            (true, "/api/client/forget") => {
                self.reload_client();
                let removed = self.client.lock().unwrap().remove_peer(&b.name).map_err(e)?;
                if removed {
                    zenview_proto::monitors::forget(&b.name);
                    zenview_proto::monitors::forget_recent(&b.name);
                    Ok(json!({}))
                } else {
                    Err("Host nicht gefunden".into())
                }
            }
            (true, "/api/client/connect") => {
                let id = {
                    let c = self.client.lock().unwrap();
                    let p = c.find_by_name(&b.name).ok_or("Computer nicht gefunden")?;
                    c.peer_key(p).map(|k| discover::host_id(&k)).unwrap_or_default()
                };
                let addr = self.lan.lock().unwrap().found.iter().find(|(_, f)| f.id == id).map(|(_, f)| f.addr.clone());
                self.backend.connect(&b.name, b.monitor, b.all, addr)?;
                zenview_proto::monitors::remember(&b.name, b.monitor, b.all);
                Ok(json!({}))
            }
            (true, "/api/reach/lookup") => {
                let r = self.backend.reach().ok_or("nicht verfügbar")?;
                Ok(json!({ "ip": r.lookup_public_ip()? }))
            }
            (true, "/api/reach/retry") => {
                let r = self.backend.reach().ok_or("nicht verfügbar")?;
                std::thread::spawn(move || r.start_once());
                Ok(json!({}))
            }
            (true, "/api/camera/setup") => {
                let install = b.flag.unwrap_or(true);
                self.backend.camera_setup(install)?;
                Ok(json!({}))
            }
            (true, "/api/setup") => {
                let comps = b.components.clone().unwrap_or_default();
                if comps.is_empty() || comps.iter().any(|c| c != "camera" && c != "vdisplay") {
                    return Err("unbekannte Komponente".into());
                }
                self.backend.admin_setup(&comps, b.flag.unwrap_or(true))?;
                Ok(json!({}))
            }
            (true, "/api/vdisplay/add") => {
                let (w, h, hz) = (b.width.unwrap_or(1920), b.height.unwrap_or(1080), b.hz.unwrap_or(60));
                self.backend.vdisplay_add(w, h, hz)?;
                Ok(json!({}))
            }
            (true, "/api/theme") => {
                // Akzentfarbe (beliebig); die Antwort enthält die lesbar gemachte Farbe
                let c = zenview_proto::theme::set_accent(&b.value)?;
                Ok(json!({ "accent": zenview_proto::theme::hex(c) }))
            }
            (true, "/api/vdisplay/remove") => {
                self.backend.vdisplay_remove(b.monitor.map(|m| m as usize))?;
                Ok(json!({}))
            }
            (true, "/api/permission") => {
                self.backend.request_permission(&b.key);
                Ok(json!({}))
            }
            (true, "/api/show") => {
                self.backend.show_window();
                Ok(json!({}))
            }
            (true, "/api/restart") => {
                let be = self.backend.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(200));
                    be.restart();
                });
                Ok(json!({}))
            }
            (true, "/api/quit") => {
                let be = self.backend.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(200));
                    be.quit();
                });
                Ok(json!({}))
            }
            _ => Err("unbekannter Aufruf".into()),
        }
    }

    /// Stream-Fenster (eigene Prozesse) ergänzen die Datei, z. B. um die Netz-Adresse eines Hosts.
    fn reload_client_if_changed(&self) {
        let now = std::fs::metadata(zenview_proto::store::config_dir().join("client.json")).and_then(|m| m.modified()).ok();
        let mut seen = self.client_seen.lock().unwrap();
        if now.is_some() && *seen != now {
            *seen = now;
            drop(seen);
            self.reload_client();
        }
    }

    fn reload_client(&self) {
        if let Ok(s) = Store::load_or_create("client") {
            *self.client.lock().unwrap() = s;
        }
    }

    /// Stößt bei Bedarf eine neue Suche im Netzwerk an und liefert, was in den letzten 15 s geantwortet hat (ohne uns selbst).
    fn lan(&self) -> Vec<Found> {
        let mut g = self.lan.lock().unwrap();
        g.found.retain(|(t, _)| t.elapsed() < Duration::from_secs(15));
        if !g.busy && g.last_scan.map(|t| t.elapsed() > Duration::from_secs(4)).unwrap_or(true) {
            g.busy = true;
            g.last_scan = Some(Instant::now());
            let lan = self.lan.clone();
            let own = self.access.keys().map(|k| discover::host_id(&k.public)).unwrap_or_default();
            std::thread::spawn(move || {
                let list = discover::scan(Duration::from_millis(800));
                let mut g = lan.lock().unwrap();
                for f in list.into_iter().filter(|f| f.id != own) {
                    g.found.retain(|(_, x)| x.id != f.id);
                    g.found.push((Instant::now(), f));
                }
                g.busy = false;
            });
        }
        let mut v: Vec<Found> = g.found.iter().map(|(_, f)| f.clone()).collect();
        v.sort_by(|a, b| a.name.cmp(&b.name));
        v
    }

    fn state(&self) -> Value {
        self.reload_client_if_changed();
        let snap = self.access.snapshot();
        let lan = self.lan();
        let client = self.client.lock().unwrap();
        let ids: Vec<String> = client.peers().iter().map(|p| client.peer_key(p).map(|k| discover::host_id(&k)).unwrap_or_default()).collect();
        let recent = zenview_proto::monitors::recent_all();
        let mut hosts: Vec<Value> = client
            .peers()
            .iter()
            .zip(&ids)
            .map(|(p, id)| {
                let near = lan.iter().find(|f| f.id == *id);
                let mons = zenview_proto::monitors::load(&p.name);
                json!({ "name": p.name, "addr": p.addr, "last_seen_unix": p.last_seen_unix, "monitors": mons, "recent": recent.get(&p.name), "near": near.is_some(), "os": near.map(|f| f.os.clone()).unwrap_or_else(|| p.os.clone()), "anywhere": p.link_addr.is_some() || p.addr.as_deref().map(clientnet::is_link_address).unwrap_or(false) })
            })
            .collect();
        // Zuletzt benutzter Host zuerst
        hosts.sort_by_key(|h| std::cmp::Reverse(h["recent"]["at_unix"].as_u64().unwrap_or(0)));
        let cs = ClientSettings::load().unwrap_or_default();
        let hs = HostSettings::load().unwrap_or_default();
        json!({
            "version": self.backend.version(),
            "platform": discover::os_name(),
            "permissions": self.backend.permissions().map(|(screen, control)| json!({ "screen": screen, "control": control })),
            "lan": lan.iter().filter(|f| !ids.contains(&f.id)).collect::<Vec<_>>(),
            "preset": preset_of(cs.fps, cs.bitrate_mbps, cs.resolution_height).map(|p| p.key),
            "presets": PRESETS.iter().map(|p| json!({ "key": p.key, "label": p.label, "hint": p.hint })).collect::<Vec<_>>(),
            "host_available": self.backend.host_available(),
            "host_port": self.backend.host_port(),
            "addresses": local_addresses(),
            "reach": self.backend.reach().map(|r| r.snapshot()),
            "link": self.backend.link_info(),
            "host_error": self.backend.host_error(),
            "host": snap,
            "host_monitors": self.backend.host_monitors(),
            "audio": self.backend.audio_info(),
            "camera": self.backend.camera_info(),
            "vdisplay": self.backend.vdisplay_info(),
            "accent": zenview_proto::theme::hex(zenview_proto::theme::accent_color()),
            "client": { "name": client.name(), "hosts": hosts },
            "client_settings": entries(cs.entries()),
            "host_settings": entries(hs.entries()),
            "config_dir": zenview_proto::store::config_dir().display().to_string(),
            "mode_ask": self.access.mode() == ApprovalMode::Ask,
        })
    }
}

#[cfg(test)]
mod web_tests {
    use super::*;
    use zenview_proto::theme::*;

    #[test]
    fn css_palette_matches_the_shared_theme() {
        let css = asset("/css/theme.css").unwrap().0;
        for (name, c) in [("--bg", BG), ("--surface", SURFACE), ("--card", CARD), ("--card-hot", CARD_HOT), ("--line", BORDER), ("--txt", TEXT), ("--mute", MUTED), ("--accent", ACCENT), ("--accent-dim", ACCENT_DIM), ("--ok", OK), ("--warn", WARN), ("--bad", BAD)] {
            let want = format!("{name}:{}", hex(c));
            assert!(css.contains(&want), "theme.css: {want} fehlt");
        }
    }

    #[test]
    fn csp_allows_the_embedded_assets() {
        // Regression: mit „style-src 'unsafe-inline'“ allein blockiert der Browser ausgelagerte CSS/JS-Dateien (leere Oberfläche).
        assert!(CSP.contains("style-src 'self'"), "{CSP}");
        assert!(CSP.contains("script-src 'self'"), "{CSP}");
        assert!(!CSP.contains("script-src 'unsafe-inline'"));
        // Es darf kein Inline-Skript und kein Inline-Handler im Skelett stehen (würde jetzt blockiert).
        assert!(!INDEX_HTML.contains("<script>"), "Inline-Skript in index.html");
        for h in [" onclick=", " onchange=", " oninput=", " onload="] {
            assert!(!INDEX_HTML.contains(h), "Inline-Handler {h}");
        }
    }

    #[test]
    fn no_inline_handlers_in_generated_html() {
        // Die CSP (script-src 'self') blockiert Inline-Handler; in den JS-Dateien erzeugte Knöpfe müssen data-do/Listener nutzen.
        for (p, body, _) in ASSETS {
            if p.ends_with(".js") {
                for h in ["onclick=\"", "onchange=\"", "oninput=\"", "onsubmit=\"", "onload=\"", "javascript:"] {
                    assert!(!body.contains(h), "{p} enthält {h}");
                }
            }
        }
    }

    #[test]
    fn index_references_only_embedded_assets() {
        for part in INDEX_HTML.split(['"', '\'']) {
            if part.starts_with("/css/") || part.starts_with("/js/") {
                assert!(asset(part).is_some(), "{part} ist nicht eingebettet");
            }
        }
        // und umgekehrt: jede eingebettete Datei wird auch eingebunden
        for (p, _, _) in ASSETS {
            assert!(INDEX_HTML.contains(p), "{p} wird nirgends eingebunden");
        }
    }

    #[test]
    fn no_garish_colors_left_in_the_web_ui() {
        // Die alten, knalligen Farben dürfen nicht zurückkehren.
        let all: String = ASSETS.iter().map(|(_, b, _)| *b).chain([INDEX_HTML]).collect();
        for old in ["#34e3b5", "#ff6fb1", "#ffd24a", "#8f6bff", "#52c7f5", "#ff9f55"] {
            assert!(!all.contains(old), "alte Farbe {old} gefunden");
        }
    }
}
