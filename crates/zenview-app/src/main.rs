//! zenview – die portable Anwendung: Oberfläche + Host + Stream-Client in einer Datei.
//!
//! * ohne Argumente: startet (oder öffnet) die Oberfläche; Hosten läuft im Hintergrund mit
//! * `connect <Host>`: Stream-Fenster (wird von der Oberfläche als Unterprozess gestartet)
//! * Linux: nur Oberfläche zum Testen (Hosten/Streamen gibt es nur unter Windows)
#![cfg_attr(windows, windows_subsystem = "windows")]

use serde::{Deserialize, Serialize};
use std::io::Write;
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use zenview_proto::access::{AccessController, ApprovalMode};
use zenview_proto::settings::HostSettings;
use zenview_proto::store::{config_dir, Store};

/// Zwischenspeicher für die Treiber-Abfrage der Oberfläche (sie fragt jede Sekunde).
#[cfg(windows)]
static VDISPLAY_CACHE: Mutex<Option<(std::time::Instant, serde_json::Value)>> = Mutex::new(None);

#[derive(Serialize, Deserialize)]
struct UiInfo {
    port: u16,
    token: String,
    pid: u32,
}

fn ui_json() -> PathBuf {
    config_dir().join("ui.json")
}

/// Zeigt einen Fehler dem Nutzer (die App hat keine Konsole).
fn show_error(msg: &str) {
    log::error!("{msg}");
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
        let w = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
        let (t, m) = (w("Zenview"), w(msg));
        unsafe {
            MessageBoxW(None, PCWSTR(m.as_ptr()), PCWSTR(t.as_ptr()), MB_OK | MB_ICONERROR);
        }
    }
    #[cfg(not(windows))]
    eprintln!("{msg}");
}

fn init_logging() {
    let mut b = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info,iroh=warn,iroh_relay=warn,noq=warn,tracing=warn,netwatch=warn,portmapper=warn,swarm_discovery=warn,hickory_resolver=warn,hickory_proto=warn"));
    b.format_timestamp_millis();
    let _ = std::fs::create_dir_all(config_dir());
    let path = config_dir().join("zenview.log");
    if std::fs::metadata(&path).map(|m| m.len() > 2_000_000).unwrap_or(false) {
        let _ = std::fs::rename(&path, config_dir().join("zenview.old.log"));
    }
    if let Ok(f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        b.target(env_logger::Target::Pipe(Box::new(f)));
    }
    let _ = b.try_init();
}

struct AppBackend {
    port: u16,
    host_error: Arc<Mutex<Option<String>>>,
    host: bool,
    quit_tx: Sender<()>,
    reach: Option<Arc<zenview_ui::reach::Reach>>,
    link: Arc<Mutex<Option<Arc<zenview_link::Link>>>>,
    #[cfg(windows)]
    monitor_cache: Mutex<(std::time::Instant, Vec<serde_json::Value>)>,
}

impl zenview_ui::Backend for AppBackend {
    fn host_available(&self) -> bool {
        self.host
    }
    fn host_error(&self) -> Option<String> {
        self.host_error.lock().unwrap().clone()
    }
    fn host_port(&self) -> u16 {
        self.port
    }
    fn host_monitors(&self) -> Vec<serde_json::Value> {
        #[cfg(windows)]
        {
            // Bildschirme ändern sich selten; die Abfrage ist aber nicht ganz billig → kurz zwischenspeichern.
            let mut c = self.monitor_cache.lock().unwrap();
            if c.0.elapsed() > std::time::Duration::from_secs(4) || c.1.is_empty() {
                if let Ok(list) = zenview_host::gfx::enumerate_monitors() {
                    c.1 = list
                        .iter()
                        .map(|m| serde_json::json!({ "index": m.index, "name": m.name, "width": m.width(), "height": m.height(), "hz": m.refresh_hz, "primary": m.rect.left == 0 && m.rect.top == 0, "virt": m.virt }))
                        .collect();
                }
                c.0 = std::time::Instant::now();
            }
            c.1.clone()
        }
        #[cfg(not(windows))]
        {
            Vec::new()
        }
    }
    fn connect(&self, host_name: &str, monitor: Option<u8>, all: bool) -> Result<(), String> {
        #[cfg(windows)]
        {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let mut cmd = std::process::Command::new(&exe);
            cmd.arg("connect").arg(host_name);
            if let Some(m) = monitor {
                cmd.arg("--monitor").arg(m.to_string());
            }
            let mut child = cmd.spawn().map_err(|e| format!("Stream-Fenster konnte nicht gestartet werden: {e}"))?;
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            if all {
                // Die weiteren Monitore als Zusatzfenster, nacheinander „aufploppend“.
                let first = monitor.unwrap_or_else(|| zenview_proto::settings::ClientSettings::load().map(|s| s.monitor).unwrap_or(0));
                let others: Vec<u8> = zenview_proto::monitors::load(host_name).iter().map(|m| m.index).filter(|i| *i != first).collect();
                let host = host_name.to_string();
                std::thread::spawn(move || {
                    for (k, n) in others.into_iter().enumerate() {
                        std::thread::sleep(std::time::Duration::from_millis(900));
                        let child = std::process::Command::new(&exe).arg("connect").arg(&host).arg("--monitor").arg(n.to_string()).arg("--secondary").arg("--slot").arg((k + 1).to_string()).spawn();
                        if let Ok(mut c) = child {
                            std::thread::spawn(move || {
                                let _ = c.wait();
                            });
                        }
                    }
                });
            }
            Ok(())
        }
        #[cfg(not(windows))]
        {
            let _ = (host_name, monitor, all);
            Err("Streamen ist nur unter Windows möglich (hier läuft nur die Oberfläche zum Testen).".into())
        }
    }
    fn audio_info(&self) -> serde_json::Value {
        // Geräteliste ändert sich selten; kurz zwischenspeichern, damit die 1-s-Abfrage der Oberfläche nichts kostet.
        static CACHE: Mutex<Option<(std::time::Instant, serde_json::Value)>> = Mutex::new(None);
        let mut c = CACHE.lock().unwrap();
        if let Some((t, v)) = c.as_ref() {
            if t.elapsed() < std::time::Duration::from_secs(5) {
                return v.clone();
            }
        }
        let outs = zenview_audio::output_devices();
        let st = zenview_proto::settings::HostSettings::load().unwrap_or_default();
        let cable = if st.mic_output.is_empty() {
            zenview_audio::pick_virtual_cable(&outs).cloned()
        } else {
            outs.iter().find(|n| n.to_lowercase().contains(&st.mic_output.to_lowercase())).cloned()
        };
        // Kameraliste etwas seltener (Media-Foundation-Abfrage)
        static CAMS: Mutex<Option<(std::time::Instant, Vec<String>)>> = Mutex::new(None);
        let cams = {
            let mut cc = CAMS.lock().unwrap();
            match cc.as_ref() {
                Some((t, v)) if t.elapsed() < std::time::Duration::from_secs(15) => v.clone(),
                _ => {
                    #[cfg(windows)]
                    let v = zenview_cam::capture::list_cameras();
                    #[cfg(not(windows))]
                    let v: Vec<String> = Vec::new();
                    *cc = Some((std::time::Instant::now(), v.clone()));
                    v
                }
            }
        };
        let v = serde_json::json!({ "outputs": outs, "inputs": zenview_audio::input_devices(), "cameras": cams, "cable": cable });
        *c = Some((std::time::Instant::now(), v.clone()));
        v
    }
    fn camera_info(&self) -> serde_json::Value {
        #[cfg(windows)]
        {
            use zenview_cam::vcam::{self, Status};
            static CACHE: Mutex<Option<(std::time::Instant, serde_json::Value)>> = Mutex::new(None);
            let mut c = CACHE.lock().unwrap();
            if let Some((t, v)) = c.as_ref() {
                if t.elapsed() < std::time::Duration::from_secs(2) {
                    return v.clone();
                }
            }
            let st = vcam::status();
            let state = match st {
                Status::Ready => "ready",
                Status::NotInstalled => "not_installed",
                Status::Unsupported => "unsupported",
            };
            let v = serde_json::json!({ "state": state, "text": vcam::status_text(st), "name": zenview_cam::CAMERA_NAME });
            *c = Some((std::time::Instant::now(), v.clone()));
            v
        }
        #[cfg(not(windows))]
        serde_json::Value::Null
    }
    fn vdisplay_info(&self) -> serde_json::Value {
        #[cfg(windows)]
        {
            let mut c = VDISPLAY_CACHE.lock().unwrap();
            if let Some((t, v)) = c.as_ref() {
                if t.elapsed() < std::time::Duration::from_secs(2) {
                    return v.clone();
                }
            }
            use zenview_vdd::Status;
            let (state, text) = match zenview_vdd::status() {
                Status::Ready => ("ready", "Der Treiber ist eingerichtet und bereit.".to_string()),
                Status::NotInstalled { bundled: true } => ("not_installed", "Noch nicht eingerichtet. Einmalig nötig (Administrator-Abfrage), danach nie wieder.".to_string()),
                Status::NotInstalled { bundled: false } => ("not_installed", "Das Treiberpaket (Ordner „vdd“ neben der Zenview.exe) fehlt in diesem Download.".to_string()),
                Status::NotResponding => ("not_responding", "Der Treiber ist eingerichtet, antwortet aber nicht. Ein Neustart von Windows oder erneutes Einrichten hilft meist.".to_string()),
                Status::Unsupported => ("unsupported", "Gibt es nur unter Windows.".to_string()),
            };
            let guests = zenview_proto::settings::HostSettings::load().unwrap_or_default().vdisplay;
            let displays = if matches!(zenview_vdd::status(), Status::Ready | Status::NotResponding) { zenview_vdd::virtual_display_modes() } else { Vec::new() };
            let v = serde_json::json!({
                "state": state, "text": text, "bundled": zenview_vdd::bundle_dir().is_some(),
                "count": displays.len(), "max": zenview_vdd::MAX_VIRTUAL,
                "displays": displays.iter().enumerate().map(|(i, (name, m))| serde_json::json!({
                    "index": i, "name": name.trim_start_matches(r"\\.\"),
                    "width": m.map(|m| m.width), "height": m.map(|m| m.height), "hz": m.map(|m| m.hz),
                })).collect::<Vec<_>>(),
                "default": { "width": 1920, "height": 1080, "hz": 60 },
                "presets": zenview_vdd::PRESETS.iter().map(|m| serde_json::json!({ "width": m.width, "height": m.height, "hz": m.hz })).collect::<Vec<_>>(),
                "guests": guests,
            });
            *c = Some((std::time::Instant::now(), v.clone()));
            v
        }
        #[cfg(not(windows))]
        serde_json::Value::Null
    }
    fn vdisplay_add(&self, width: u32, height: u32, hz: u32) -> Result<(), String> {
        #[cfg(windows)]
        {
            let r = zenview_host::vdisplay::add_local(zenview_vdd::Mode { width, height, hz });
            *VDISPLAY_CACHE.lock().unwrap() = None;
            self.monitor_cache.lock().unwrap().0 = std::time::Instant::now() - std::time::Duration::from_secs(60);
            r
        }
        #[cfg(not(windows))]
        {
            let _ = (width, height, hz);
            Err("Virtuelle Monitore gibt es nur unter Windows.".into())
        }
    }
    fn vdisplay_remove(&self, index: Option<usize>) -> Result<(), String> {
        #[cfg(windows)]
        {
            let r = zenview_host::vdisplay::remove_local(index);
            *VDISPLAY_CACHE.lock().unwrap() = None;
            self.monitor_cache.lock().unwrap().0 = std::time::Instant::now() - std::time::Duration::from_secs(60);
            r
        }
        #[cfg(not(windows))]
        {
            let _ = index;
            Err("Virtuelle Monitore gibt es nur unter Windows.".into())
        }
    }
    fn admin_setup(&self, components: &[String], install: bool) -> Result<(), String> {
        #[cfg(windows)]
        {
            let arg = format!("admin-setup {} {}", if install { "install" } else { "uninstall" }, components.join(","));
            match zenview_cam::vcam::run_elevated(&arg) {
                Ok(true) => Ok(()),
                Ok(false) => Err("Die Einrichtung ist fehlgeschlagen (Details in zenview.log im Konfigurationsordner).".into()),
                Err(e) => Err(format!("{e:#}")),
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (components, install);
            Err("Die Einrichtung gibt es nur unter Windows.".into())
        }
    }
    fn camera_setup(&self, install: bool) -> Result<(), String> {
        #[cfg(windows)]
        {
            match zenview_cam::vcam::run_elevated(if install { "vcam-install" } else { "vcam-uninstall" }) {
                Ok(true) => Ok(()),
                Ok(false) => Err("Die Einrichtung ist fehlgeschlagen (Details in zenview.log im Konfigurationsordner).".into()),
                Err(e) => Err(format!("{e:#}")),
            }
        }
        #[cfg(not(windows))]
        {
            let _ = install;
            Err("Die virtuelle Kamera gibt es nur unter Windows.".into())
        }
    }
    fn reach(&self) -> Option<Arc<zenview_ui::reach::Reach>> {
        self.reach.clone()
    }
    fn link_info(&self) -> Option<serde_json::Value> {
        let g = self.link.lock().unwrap();
        let l = g.as_ref()?;
        let st = l.status();
        Some(serde_json::json!({ "address": l.address(), "online": st.relay.is_some(), "relay": st.relay }))
    }
    fn quit(&self) {
        let _ = self.quit_tx.send(());
    }
}

/// Öffnet die Oberfläche als schlankes App-Fenster (Edge/Chrome), sonst im Standardbrowser.
fn open_window(url: &str) {
    #[cfg(windows)]
    {
        // Ist die Oberfläche schon offen (auch minimiert), nur nach vorn holen statt ein zweites Fenster zu öffnen.
        if zenview_tray::focus::focus_ui_window() {
            return;
        }
        let data = config_dir().join("webview");
        let pf = [std::env::var("ProgramFiles(x86)"), std::env::var("ProgramFiles"), std::env::var("LocalAppData")];
        let rel = [r"Microsoft\Edge\Application\msedge.exe", r"Google\Chrome\Application\chrome.exe"];
        for r in rel {
            for base in pf.iter().flatten() {
                let p = PathBuf::from(base).join(r);
                if p.exists() {
                    let res = std::process::Command::new(&p)
                        .arg(format!("--app={url}"))
                        .arg(format!("--user-data-dir={}", data.display()))
                        .args(["--no-first-run", "--no-default-browser-check", "--window-size=1040,820"])
                        .spawn();
                    if res.is_ok() {
                        return;
                    }
                }
            }
        }
        let _ = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn();
    }
    #[cfg(not(windows))]
    {
        println!("Zenview-Oberfläche: {url}");
    }
}

/// Schreibt Abstürze (Panik oder Windows-Ausnahme) in zenview.log, bevor das Programm endet.
fn install_crash_log() {
    std::panic::set_hook(Box::new(|info| {
        let bt = std::backtrace::Backtrace::force_capture();
        log::error!("ABSTURZ (Panik): {info}\n{bt}");
        show_error(&format!("Zenview ist abgestürzt:\n\n{info}\n\nDetails stehen in zenview.log (Ordner zenview-data neben der EXE)."));
    }));
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Diagnostics::Debug::{SetUnhandledExceptionFilter, EXCEPTION_POINTERS};
        unsafe extern "system" fn filter(info: *const EXCEPTION_POINTERS) -> i32 {
            let rec = unsafe { &*(*info).ExceptionRecord };
            let msg = format!("ABSTURZ (Windows-Ausnahme): Code 0x{:08X} an Adresse 0x{:X}\n", rec.ExceptionCode.0 as u32, rec.ExceptionAddress as usize);
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(config_dir().join("zenview.log")) {
                let _ = f.write_all(msg.as_bytes());
            }
            0 // EXCEPTION_CONTINUE_SEARCH: Windows beendet das Programm wie gewohnt
        }
        SetUnhandledExceptionFilter(Some(filter));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    init_logging();
    zenview_proto::theme::load();
    install_crash_log();

    // Einmalige, optionale Einrichtung der Zusatzkomponenten (wird mit Administratorrechten gestartet):
    // `admin-setup install|uninstall camera,vdisplay`
    #[cfg(windows)]
    if args.first().map(String::as_str) == Some("admin-setup") {
        let install = args.get(1).map(String::as_str) == Some("install");
        let mut failed = false;
        for comp in args.get(2).map(String::as_str).unwrap_or("").split(',').filter(|c| !c.is_empty()) {
            let r = match (comp, install) {
                ("camera", true) => zenview_cam::vcam::install_work(),
                ("camera", false) => zenview_cam::vcam::uninstall_work(),
                ("vdisplay", true) => zenview_vdd::install_work(),
                ("vdisplay", false) => zenview_vdd::uninstall_work(),
                _ => Err(anyhow::anyhow!("unbekannte Komponente '{comp}'")),
            };
            match r {
                Ok(()) => log::info!("Einrichtung: {comp} {}", if install { "eingerichtet" } else { "entfernt" }),
                Err(e) => {
                    log::error!("Einrichtung: {comp} fehlgeschlagen: {e:#}");
                    failed = true;
                }
            }
        }
        std::process::exit(if failed { 1 } else { 0 });
    }

    // (Alt) Einrichtung der virtuellen Kamera allein (wird mit Administratorrechten gestartet)
    #[cfg(windows)]
    if matches!(args.first().map(String::as_str), Some("vcam-install" | "vcam-uninstall")) {
        let install = args[0] == "vcam-install";
        let r = if install { zenview_cam::vcam::install_work() } else { zenview_cam::vcam::uninstall_work() };
        match r {
            Ok(()) => {
                log::info!("virtuelle Kamera: {}", if install { "eingerichtet" } else { "entfernt" });
                return;
            }
            Err(e) => {
                log::error!("virtuelle Kamera einrichten fehlgeschlagen: {e:#}");
                std::process::exit(1);
            }
        }
    }

    // Stream-Fenster / Kommandozeilen-Client
    #[cfg(windows)]
    if matches!(args.first().map(String::as_str), Some("connect" | "pair" | "devices" | "unpair" | "settings")) {
        link_resolver(false);
        if let Err(e) = zenview_client::run_cli() {
            show_error(&format!("Verbindung fehlgeschlagen:\n\n{e:#}"));
            std::process::exit(1);
        }
        return;
    }

    if let Err(e) = run_app(&args) {
        show_error(&format!("Zenview konnte nicht starten:\n\n{e:#}"));
        std::process::exit(1);
    }
}

/// Hängt das Zenview-Netz (Adressen „zv:…“) an die Client-Namensauflösung, falls aktiviert.
fn link_resolver(wait_for_host_link: bool) {
    let hs = HostSettings::load().unwrap_or_default();
    if !hs.link_enabled {
        return;
    }
    let opts = zenview_link::LinkOptions { use_relays: true, relay_url: hs.relay_url.clone(), bind: None };
    zenview_link::install_resolver(opts, if wait_for_host_link { Duration::from_secs(20) } else { Duration::ZERO });
}

/// Erster freier Port ab `start` (TCP und UDP), damit ein belegter Standardport (z. B. durch Sunshine) nicht alles blockiert.
fn pick_port(start: u16) -> u16 {
    for p in start..start.saturating_add(10) {
        if std::net::TcpListener::bind(("0.0.0.0", p)).is_ok() && std::net::UdpSocket::bind(("0.0.0.0", p)).is_ok() {
            return p;
        }
    }
    start
}

/// Tray-Symbol und Autostart folgen den Einstellungen `tray`, `autostart`, `start_hidden`
/// (alle zwei Sekunden abgeglichen, damit Änderungen in der Oberfläche sofort wirken).
#[cfg(windows)]
fn spawn_shell_integration(url: String, access: Arc<AccessController>, quit: std::sync::mpsc::Sender<()>, started_hidden: bool) {
    let quit = Mutex::new(quit);
    let _ = std::thread::Builder::new().name("shell".into()).spawn(move || {
        let cbs = {
            let url = url.clone();
            let (a1, a2) = (access.clone(), access.clone());
            zenview_tray::Callbacks {
                open: Arc::new(move || open_window(&url)),
                hosting: Arc::new(move || a1.hosting_enabled()),
                set_hosting: Arc::new(move |on| {
                    a2.set_hosting_enabled(on);
                    if let Ok(mut s) = HostSettings::load() {
                        s.hosting_enabled = on;
                        let _ = s.save();
                    }
                }),
                quit: Arc::new(move || {
                    let _ = quit.lock().unwrap().send(());
                }),
            }
        };
        let mut tray: Option<zenview_tray::Tray> = None;
        let mut tray_failed = false;
        let mut last_autostart_err = String::new();
        loop {
            let hs = HostSettings::load().unwrap_or_default();
            if hs.tray && tray.is_none() && !tray_failed {
                tray = zenview_tray::Tray::start(cbs.clone());
                if tray.is_none() {
                    tray_failed = true;
                    log::warn!("Tray-Symbol konnte nicht angelegt werden");
                }
            } else if !hs.tray {
                tray_failed = false;
                tray = None; // Drop entfernt das Symbol
            }
            let wanted = if hs.autostart {
                std::env::current_exe().ok().map(|e| zenview_tray::run_value(&e, hs.start_hidden && hs.tray))
            } else {
                None
            };
            match zenview_tray::autostart::reconcile(wanted.as_deref()) {
                Ok(true) => log::info!("Autostart: {}", wanted.as_deref().unwrap_or("entfernt")),
                Ok(false) => {}
                Err(e) => {
                    if e != last_autostart_err {
                        log::error!("Autostart: {e}");
                        last_autostart_err = e;
                    }
                }
            }
            let _ = started_hidden;
            std::thread::sleep(Duration::from_secs(2));
        }
    });
}

fn run_app(args: &[String]) -> anyhow::Result<()> {
    let no_window = args.iter().any(|a| a == "--no-window");
    let ui_port: u16 = std::env::var("ZENVIEW_UI_PORT").ok().and_then(|v| v.parse().ok()).unwrap_or(0);

    // Läuft schon eine Instanz? Dann nur das Fenster öffnen.
    if let Ok(raw) = std::fs::read(ui_json()) {
        if let Ok(info) = serde_json::from_slice::<UiInfo>(&raw) {
            let addr: SocketAddr = ([127, 0, 0, 1], info.port).into();
            if TcpStream::connect_timeout(&addr, Duration::from_millis(500)).is_ok() {
                if !no_window {
                    open_window(&format!("http://127.0.0.1:{}/#{}", info.port, info.token));
                }
                return Ok(());
            }
        }
    }

    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let mut hs = HostSettings::load()?;
    if cfg!(windows) {
        let wanted = hs.port;
        hs.port = pick_port(wanted);
        if hs.port != wanted {
            log::warn!("Port {wanted} ist belegt, nutze stattdessen {}", hs.port);
        }
    }
    let mode = if hs.confirm_new_devices { ApprovalMode::Ask } else { ApprovalMode::Auto };
    let access = AccessController::new(Store::load_or_create("host")?, mode);
    access.set_hosting_enabled(hs.hosting_enabled);

    let (quit_tx, quit_rx) = channel::<()>();
    let tray_quit = quit_tx.clone();
    let host_ok = cfg!(windows);
    // Internet-Erreichbarkeit: Router-Freigabe per UPnP (im Hintergrund, bricht nichts, wenn es nicht geht)
    let reach = host_ok.then(|| zenview_ui::reach::Reach::new(hs.port));
    if let Some(r) = &reach {
        if hs.upnp {
            r.start();
        }
    }
    let link: Arc<Mutex<Option<Arc<zenview_link::Link>>>> = Arc::new(Mutex::new(None));
    let host_error: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let backend = Arc::new(AppBackend { port: hs.port, host_error: host_error.clone(), host: host_ok, quit_tx, reach: reach.clone(), link: link.clone(), #[cfg(windows)] monitor_cache: Mutex::new((std::time::Instant::now() - std::time::Duration::from_secs(60), Vec::new())) });
    link_resolver(true);
    if hs.link_enabled {
        // Zenview-Netz: feste Adresse dieses Hosts (Schlüssel an Gerät/Benutzer gebunden), im Hintergrund starten.
        let (link, port, relay_url) = (link.clone(), hs.port, hs.relay_url.clone());
        std::thread::Builder::new().name("link-start".into()).spawn(move || {
            let secret = match zenview_link::load_or_create_secret(&config_dir(), "link.key") {
                Ok(s) => s,
                Err(e) => return log::error!("Zenview-Netz: Schlüssel: {e}"),
            };
            match zenview_link::Link::start(secret, zenview_link::LinkOptions { use_relays: true, relay_url, bind: None }) {
                Ok(l) => {
                    zenview_link::set_global(l.clone());
                    if cfg!(windows) {
                        l.serve(port);
                    }
                    *link.lock().unwrap() = Some(l);
                }
                Err(e) => log::error!("Zenview-Netz: {e}"),
            }
        })?;
    }
    let running = zenview_ui::start(access.clone(), Store::load_or_create("client")?, backend, ui_port).map_err(|e| anyhow::anyhow!(e))?;

    std::fs::write(ui_json(), serde_json::to_vec(&UiInfo { port: running.port, token: running.token.clone(), pid: std::process::id() })?)?;
    log::info!("Oberfläche auf Port {} (Konfiguration: {})", running.port, config_dir().display());

    #[cfg(windows)]
    {
        let cfg = zenview_host::server::Config { port: hs.port, parity_pct: hs.fec_percent, settings: hs };
        match zenview_host::server::Server::new(access.clone(), cfg) {
            Ok(server) => {
                std::thread::Builder::new().name("host".into()).spawn(move || {
                    if let Err(e) = server.serve() {
                        log::error!("Host-Server beendet: {e:#}");
                    }
                })?;
            }
            Err(e) => {
                // z. B. Port belegt – Oberfläche läuft trotzdem, Verbinden geht weiter.
                log::error!("Host konnte nicht starten: {e:#}");
                *host_error.lock().unwrap() = Some(format!("{e:#}"));
                show_error(&format!("Hosten ist nicht möglich:\n\n{e:#}\n\nDie Oberfläche und das Verbinden zu anderen Hosts funktionieren weiterhin."));
            }
        }
    }
    #[cfg(not(windows))]
    let _ = &access;

    #[cfg(windows)]
    spawn_shell_integration(running.url(), access.clone(), tray_quit, no_window);
    #[cfg(not(windows))]
    let _ = tray_quit;

    if no_window {
        println!("Zenview-Oberfläche: {}", running.url());
        let _ = std::io::stdout().flush();
    } else {
        open_window(&running.url());
    }

    let _ = quit_rx.recv();
    if let Some(r) = &reach {
        r.shutdown();
    }
    let _ = std::fs::remove_file(ui_json());
    log::info!("Zenview beendet.");
    Ok(())
}
