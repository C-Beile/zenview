//! Zenview-Client (Windows): zeigt einen Host-Monitor in einem Fenster und sendet Eingaben.
#![cfg_attr(not(windows), allow(unused))]

pub mod convert;
pub mod dash_layout;
pub mod handoff;
pub mod immersive;
pub mod state;

// Gemeinsam für beide Systeme mit Stream-Fenster
#[cfg(any(windows, target_os = "macos"))]
mod dash_state;
#[cfg(any(windows, target_os = "macos"))]
mod gamepad;
#[cfg(any(windows, target_os = "macos"))]
mod net;

// Windows
#[cfg(windows)]
mod camera;
#[cfg(windows)]
mod dashboard;
#[cfg(windows)]
mod decode;
#[cfg(windows)]
mod gdi;
#[cfg(windows)]
mod kbhook;
#[cfg(windows)]
mod peer;
#[cfg(windows)]
mod popout;
#[cfg(windows)]
mod registry;
#[cfg(windows)]
mod render;
#[cfg(windows)]
#[path = "sys_win.rs"]
mod sys;

// macOS (die beiden Unix-Teile laufen auch auf Linux als Test)
#[cfg(target_os = "macos")]
#[path = "camera_none.rs"]
mod camera;
#[cfg(target_os = "macos")]
#[path = "dashboard_mac.rs"]
mod dashboard;
#[cfg(target_os = "macos")]
#[path = "kbhook_mac.rs"]
mod kbhook;
#[cfg(unix)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[path = "peer_unix.rs"]
mod peer;
#[cfg(target_os = "macos")]
#[path = "popout_none.rs"]
mod popout;
#[cfg(unix)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[path = "registry_unix.rs"]
mod registry;
#[cfg(target_os = "macos")]
#[path = "sys_mac.rs"]
mod sys;

/// Aktionen aus dem Dashboard an das Hauptfenster.
#[cfg(any(windows, target_os = "macos"))]
#[derive(Clone, Copy, Debug)]
pub enum DashAction {
    Fullscreen,
    Disconnect,
    OpenAll,
    /// Panel wurde geöffnet (Maus freigeben)
    Opened,
    InputChanged,
    /// Host-Monitor n in einem zusätzlichen Fenster öffnen
    OpenMonitor(u8),
    /// Bild-Einstellungen übernehmen: dieses Fenster verbindet mit neuen Werten neu
    Relaunch { fps: u8, bitrate: u32, height: u32 },
    AddVirtual,
    RemoveVirtual,
    /// Immersiv wurde im Dashboard umgeschaltet
    ImmersiveChanged,
    /// Dashboard wurde eingeklappt (Immersiv: Maus wieder fangen)
    Closed,
}

#[cfg(any(windows, target_os = "macos"))]
pub enum UserEvent {
    Title(String),
    Cursor(zenview_proto::control::CursorShape),
    CursorVisible(bool),
    Quit(String),
    /// Verbindung verloren oder Neuaufbau gewünscht: selbst wieder verbinden (falls eingestellt)
    Reconnect(String),
    /// Erstes Bild wurde dargestellt: Fenster zeigen, Start-Animation ausblenden.
    FirstFrame,
    Dash(DashAction),
    /// Neue Mausposition des Hosts (für den Wechsel zwischen Fenstern)
    HostCursor,
    /// Ein anderes Fenster übergibt uns die Maus
    TakeOver,
    /// Monitorliste des Hosts hat sich geändert (virtuelle Monitore)
    MonitorsChanged,
    /// Immersiv: eine vom Tastatur-Hook abgefangene Taste (Windows-Taste, Alt+Tab …)
    HookKey(crate::kbhook::HookKey),
}

/// Einstieg der Kommandozeile (auch von zenview.exe für das Stream-Fenster genutzt).
#[cfg(any(windows, target_os = "macos"))]
pub fn run_cli() -> anyhow::Result<()> {
    zenview_proto::theme::load();
    app::run()
}

#[cfg(any(windows, target_os = "macos"))]
mod app {
    use super::*;
    use crate::convert::{letterbox, Rest};
    use anyhow::{anyhow, bail, Result};
    use crate::dash_state::DashInfo;
    use crate::dashboard::Dashboard;
    use crate::popout::Popout;
    use crate::state::{plan_rect, Shared};
    use crate::{handoff, peer};
    use crate::sys;
    use zenview_proto::audio::{JitterBuffer, FEATURE_AUDIO, FEATURE_CAM, FEATURE_CLIP, FEATURE_HOST_INFO, FEATURE_MIC, FEATURE_RESTART, FEATURE_VDISPLAY};
    use zenview_proto::control::{ClientHello, ClientMsg, InputEvent};
    use zenview_proto::media::MediaCrypto;
    use zenview_proto::session::{MediaKeys, Role};
    use zenview_proto::store::Store;
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc::{channel, Sender};
    use std::sync::{Arc, Mutex};
    use std::time::Instant;
    use winit::application::ApplicationHandler;
    use winit::dpi::{PhysicalPosition, PhysicalSize};
    use winit::event::*;
    use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
    use winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
    use winit::window::{CursorGrabMode, CustomCursor, Fullscreen, Window, WindowId};

    const HELP: &str = "Zenview Client\n\n\
        zenview-client pair <host[:port]> <PIN>      Host koppeln (am Host: zenview-host --pair)\n\
        zenview-client devices                        gekoppelte Hosts anzeigen\n\
        zenview-client unpair <name>                  Host entfernen\n\
        zenview-client connect <name|host[:port]> [--monitor N] [--fps N] [--bitrate Mbit/s]\n\
                               [--resolution native|<Höhe>] [--vsync] [--fullscreen] [--capture-mouse]\n\
                               [--immersive] [--secondary] [--slot N] [--no-anim]\n\
        zenview-client settings                  Einstellungen anzeigen\n\
        zenview-client settings set <schlüssel> <wert>   Einstellung ändern (Flags überschreiben sie nur einmalig)\n\
        zenview-client settings reset            auf Standard zurücksetzen\n\n\
        Tastenkürzel im Stream-Fenster:\n\
          Strg+Alt+M  Maus fangen/lösen (Spielmodus, relative Mausbewegung); im Immersiv-Modus: Immersiv verlassen\n\
          Strg+Alt+I  Immersiv an/aus (Maus gefangen, Windows-Taste/Alt+Tab/Alt+F4 gehen an den Host)\n\
          Strg+Alt+F  Vollbild\n\
          Strg+Alt+D  Dashboard fest ein-/ausklappen (auch: Maus an den oberen Fensterrand)\n\
          Strg+Alt+S  Ton stumm/laut\n\
          Strg+Alt+K  Mein Mikrofon an/aus\n\
          Strg+Alt+V  Meine Kamera an/aus (erscheint am Host als \"Zenview Kamera\")\n\
          Strg+Alt+1…9  Host-Monitor n zusätzlich in einem neuen Fenster öffnen\n\
          Strg+Alt+Q  dieses Fenster trennen";

    pub fn run() -> Result<()> {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
        let mut store = Store::load_or_create("client")?;

        match args.first().map(String::as_str) {
            Some("pair") => {
                let (addr, pin) = (args.get(1).ok_or_else(|| anyhow!("{HELP}"))?, args.get(2).ok_or_else(|| anyhow!("{HELP}"))?);
                let name = net::pair(addr, pin, &mut store)?;
                println!("Gekoppelt mit '{name}'. Verbinden mit:  zenview-client connect \"{name}\"");
                Ok(())
            }
            Some("devices") => {
                println!("Dieses Gerät: {}", store.name());
                for p in store.peers() {
                    println!("  {}  {}", p.name, p.addr.as_deref().unwrap_or("(keine Adresse)"));
                }
                Ok(())
            }
            Some("unpair") => {
                let n = args.get(1).ok_or_else(|| anyhow!("{HELP}"))?;
                println!("{}", if store.remove_peer(n)? { "Entfernt." } else { "Nicht gefunden." });
                Ok(())
            }
            Some("settings") => {
                use zenview_proto::settings::{print_entries, ClientSettings};
                let mut st = ClientSettings::load()?;
                match args.get(1).map(String::as_str) {
                    Some("set") => {
                        let (Some(k), Some(v)) = (args.get(2), args.get(3)) else { bail!("settings set <schlüssel> <wert>") };
                        st.set(k, v)?;
                        st.save()?;
                        println!("Gespeichert: {k} = {v}");
                    }
                    Some("reset") => {
                        ClientSettings::default().save()?;
                        println!("Einstellungen zurückgesetzt.");
                    }
                    _ => {
                        println!("Client-Einstellungen ({}):", zenview_proto::store::config_dir().join("client-settings.json").display());
                        print_entries(&st.entries());
                    }
                }
                Ok(())
            }
            Some("connect") => {
                use zenview_proto::settings::ClientSettings;
                let target = args.get(1).ok_or_else(|| anyhow!("{HELP}"))?.clone();
                // Gespeicherte Einstellungen, einmalig überschreibbar per Flag.
                let mut st = ClientSettings::load()?;
                for (flag, key) in [("--monitor", "monitor"), ("--fps", "fps"), ("--bitrate", "bitrate_mbps"), ("--resolution", "resolution_height")] {
                    if let Some(v) = value(flag) {
                        st.set(key, &v)?;
                    }
                }
                for (flag, key) in [("--vsync", "vsync"), ("--fullscreen", "fullscreen"), ("--capture-mouse", "capture_mouse_on_connect"), ("--immersive", "immersive")] {
                    if args.iter().any(|a| a == flag) {
                        st.set(key, "an")?;
                    }
                }
                let rect = value("--rect").and_then(|v| {
                    let p: Vec<i32> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                    (p.len() == 4).then(|| (p[0], p[1], p[2], p[3]))
                });
                let opts = Opts { secondary: args.iter().any(|a| a == "--secondary"), slot: value("--slot").and_then(|v| v.parse().ok()).unwrap_or(0), anim: !args.iter().any(|a| a == "--no-anim"), replace: args.iter().any(|a| a == "--replace"), retry: args.iter().any(|a| a == "--retry"), rect };
                connect_and_run(store, &target, st, opts)
            }
            _ => {
                println!("{HELP}");
                Ok(())
            }
        }
    }

    /// Start-Optionen eines Fensters.
    struct Opts {
        /// Zusatzfenster: kein Ton, kein Mikrofon, kein Gamepad (das macht das Hauptfenster).
        secondary: bool,
        /// Position in der Fenster-Treppe (0 = mittig)
        slot: usize,
        /// Start-Animation
        anim: bool,
        /// Löst ein altes Fenster desselben Monitors ab (wartet, bis es weg ist)
        replace: bool,
        /// Nach einem Abbruch: bis zu einer Minute lang immer wieder versuchen
        retry: bool,
        /// Fensterlage (links, oben, rechts, unten) statt der automatischen Treppe
        rect: Option<(i32, i32, i32, i32)>,
    }

    fn connect_and_run(store: Store, target: &str, cfg: zenview_proto::settings::ClientSettings, opts: Opts) -> Result<()> {
        // Ziel bestimmen: Name oder Adresse eines gekoppelten Hosts.
        let peer = store
            .find_by_name(target)
            .or_else(|| store.peers().iter().find(|p| p.addr.as_deref() == Some(target) || p.addr.as_deref().map(|a| a.split(':').next()) == Some(Some(target))))
            .ok_or_else(|| anyhow!("'{target}' ist nicht gekoppelt. Zuerst: zenview-client pair <host> <PIN>"))?
            .clone();

        // Pro Monitor nur ein Fenster: ist er schon offen, nichts doppelt starten.
        let claimed = if opts.replace {
            // Neustart des eigenen Fensters: kurz warten, bis das alte Fenster den Monitor freigibt.
            let mut c = None;
            for _ in 0..80 {
                c = registry::claim(&peer.name, cfg.monitor);
                if c.is_some() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            c
        } else {
            registry::claim(&peer.name, cfg.monitor)
        };
        let Some(claim) = claimed else {
            println!("Monitor {} von '{}' ist schon in einem Fenster geöffnet.", cfg.monitor, peer.name);
            return Ok(());
        };

        sys::init_process();
        let (scale, screen) = sys::screen_info();
        // Seitenverhältnis: aus dem zuletzt gesehenen Host-Monitor, sonst 16:9 (nur für die Animation).
        let guess_aspect = zenview_proto::monitors::load(&peer.name).iter().find(|m| m.index == cfg.monitor).map(|m| m.width as f32 / m.height.max(1) as f32).unwrap_or(16.0 / 9.0);
        let popout = opts.anim.then(|| Popout::start(peer.name.clone(), opts.rect.unwrap_or_else(|| plan_rect(opts.slot, guess_aspect, scale, screen))));

        let host_pub = store.peer_key(&peer)?;
        let keys = store.keys()?;

        println!("Verbinde mit '{}' …", peer.name);
        let mut features = FEATURE_RESTART;
        if !opts.secondary {
            if cfg.audio {
                features |= FEATURE_AUDIO;
            }
            features |= FEATURE_MIC;
            if cfg!(windows) {
                features |= FEATURE_CAM;
            }
            features |= FEATURE_HOST_INFO;
            if cfg.clipboard {
                features |= FEATURE_CLIP;
            }
        }
        let hello = ClientHello { name: store.name().to_string(), monitor: cfg.monitor, max_fps: cfg.fps, bitrate_kbps: cfg.bitrate_mbps * 1000, target_height: cfg.resolution_height, features };
        // Im eigenen Netz gefundene Adresse zuerst (schneller, und stimmt auch nach einem IP-Wechsel), sonst die gespeicherte.
        let addrs: Vec<String> = std::env::var("ZENVIEW_HOST_ADDR").ok().into_iter().chain(Store::addresses(&peer)).collect();
        let try_all = || -> Result<net::Connection> {
            let mut last = anyhow!("keine Adresse gespeichert");
            for a in &addrs {
                match net::resolve(a).and_then(|sa| net::connect(sa, &host_pub, &keys, hello.clone())) {
                    Ok(c) => return Ok(c),
                    // Der Host hat geantwortet und will nicht: nicht über eine andere Adresse noch einmal fragen.
                    Err(e) if e.to_string().contains("Host lehnt ab") => return Err(e.into()),
                    Err(e) => last = e.into(),
                }
            }
            Err(last)
        };
        let since = Instant::now();
        let conn = loop {
            match try_all() {
                Ok(c) => break c,
                Err(e) if opts.retry && since.elapsed().as_secs() < 60 && !e.to_string().contains("Host lehnt ab") => {
                    log::info!("Neu verbinden: {e:#}");
                    std::thread::sleep(std::time::Duration::from_secs(2));
                }
                Err(e) => {
                    if let Some(p) = &popout {
                        p.abort();
                    }
                    std::thread::sleep(std::time::Duration::from_millis(250)); // Animation zu Ende laufen lassen
                    return Err(e);
                }
            }
        };
        let s = conn.welcome.stream.clone();
        // Für die Oberfläche merken, welche Bildschirme dieser Host hat.
        zenview_proto::monitors::save(&peer.name, &conn.welcome.monitors);
        println!("Verbunden. Host-Monitore:");
        for m in &conn.welcome.monitors {
            println!("  [{}] {}  {}x{} @ {} Hz{}", m.index, m.name, m.width, m.height, m.refresh_hz, if m.index == s.monitor { "   ← wird gestreamt" } else { "" });
        }

        let mut builder = EventLoop::<UserEvent>::with_user_event();
        sys::configure_event_loop(&mut builder);
        let event_loop = builder.build()?;
        event_loop.set_control_flow(ControlFlow::Wait);
        let proxy = event_loop.create_proxy();
        let via_link = peer.addr.as_deref().map(|a| a.starts_with("zv:")).unwrap_or(false);
        let mut app = App::new(conn, peer.name.clone(), proxy, cfg, opts, via_link, popout, claim, (scale, screen));
        event_loop.run_app(&mut app)?;
        match app.exit_reason.take() {
            Some(r) => println!("{r}"),
            None => println!("Getrennt."),
        }
        Ok(())
    }

    struct App {
        conn: Option<net::Connection>,
        host_name: String,
        proxy: EventLoopProxy<UserEvent>,
        cfg: zenview_proto::settings::ClientSettings,
        opts: Opts,
        shared: Arc<Shared>,
        jitter: Option<Arc<Mutex<JitterBuffer>>>,
        popout: Option<Popout>,
        dashboard: Option<Dashboard>,
        _claim: registry::Claim,
        scale_screen: (f32, (i32, i32)),
        shown: bool,
        window: Option<Window>,
        video: Option<sys::VideoOut>,
        input: Option<Sender<InputEvent>>,
        tx: Option<Arc<Mutex<zenview_proto::session::SecureSender>>>,
        stream: (u32, u32),
        stream_monitor: u8,
        decider: handoff::Decider,
        started: Instant,
        win_size: (u32, u32),
        mods: ModifiersState,
        captured: bool,
        /// Immersiv-Modus aktiv (Maus gefangen, Windows-Taste zum Host)
        immersive: bool,
        /// Fenster hat den Tastaturfokus
        focused: bool,
        pressed: HashSet<(u16, bool)>,
        move_rest: Rest,
        wheel_rest: Rest,
        exit_reason: Option<String>,
    }

    impl App {
        #[allow(clippy::too_many_arguments)]
        fn new(conn: net::Connection, host_name: String, proxy: EventLoopProxy<UserEvent>, cfg: zenview_proto::settings::ClientSettings, opts: Opts, via_link: bool, popout: Option<Popout>, claim: registry::Claim, scale_screen: (f32, (i32, i32))) -> App {
            let stream = (conn.welcome.stream.width, conn.welcome.stream.height);
            let stream_monitor = conn.welcome.stream.monitor;
            let feats = conn.welcome.features;
            let primary = !opts.secondary;
            let audio_available = primary && cfg.audio && feats & FEATURE_AUDIO != 0;
            let mic_available = primary && feats & FEATURE_MIC != 0;
            let cam_available = primary && feats & FEATURE_CAM != 0;
            let shared = Arc::new(
                Shared::new(host_name.clone(), via_link, primary, audio_available, mic_available, conn.welcome.note.clone(), cfg.volume, cfg.mic)
                    .with_camera(cam_available, cfg.camera)
                    .with_monitors(conn.welcome.monitors.clone(), feats & FEATURE_VDISPLAY != 0),
            );
            shared.immersive.store(cfg.immersive, Ordering::SeqCst);
            let immersive = cfg.immersive;
            shared.clip_available.store(primary && feats & FEATURE_CLIP != 0, Ordering::SeqCst);
            let jitter = audio_available.then(|| Arc::new(Mutex::new(JitterBuffer::new(if via_link { 45 } else { 25 }, 160))));
            App {
                conn: Some(conn),
                host_name,
                proxy,
                cfg,
                opts,
                shared,
                jitter,
                popout,
                dashboard: None,
                _claim: claim,
                scale_screen,
                shown: false,
                window: None,
                video: None,
                move_rest: Rest::default(),
                wheel_rest: Rest::default(),
                input: None,
                tx: None,
                stream,
                stream_monitor,
                decider: handoff::Decider::new(stream_monitor),
                started: Instant::now(),
                win_size: (1, 1),
                mods: ModifiersState::empty(),
                captured: false,
                immersive,
                focused: false,
                pressed: HashSet::new(),
                exit_reason: None,
            }
        }

        fn send(&self, ev: InputEvent) {
            if let Some(i) = &self.input {
                let _ = i.send(ev);
            }
        }

        fn shutdown(&mut self, el: &ActiveEventLoop, reason: Option<String>) {
            if self.exit_reason.is_none() {
                self.exit_reason = reason;
            }
            self.shared.stop.store(true, Ordering::SeqCst);
            if let Some(p) = &self.popout {
                p.abort();
            }
            kbhook::uninstall();
            self.dashboard = None; // beendet das Dashboard-Fenster
            if let Some(tx) = &self.tx {
                let mut t = tx.lock().unwrap();
                let _ = t.send(&ClientMsg::Bye);
                t.shutdown();
            }
            el.exit();
        }

        fn monitor_ids(&self) -> Vec<u8> {
            self.shared.monitors.lock().unwrap().iter().map(|m| m.index).collect()
        }

        /// Öffnet einen weiteren Host-Monitor in einem zusätzlichen Fenster (eigener Prozess, eigene Sitzung).
        fn open_monitor(&self, n: u8) -> bool {
            if n == self.stream_monitor || registry::is_open(&self.host_name, n) {
                return false;
            }
            let ids = self.monitor_ids();
            if !ids.contains(&n) {
                return false;
            }
            spawn_window(&self.host_name, n, ids.iter().filter(|i| **i == self.stream_monitor || registry::is_open(&self.host_name, **i)).count())
        }

        fn open_all(&self) {
            let ids = self.monitor_ids();
            let missing: Vec<u8> = ids.iter().copied().filter(|i| *i != self.stream_monitor && !registry::is_open(&self.host_name, *i)).collect();
            let host = self.host_name.clone();
            let base = ids.len() - missing.len();
            std::thread::spawn(move || {
                for (k, n) in missing.into_iter().enumerate() {
                    spawn_window(&host, n, base + k);
                    // Nacheinander „aufploppen“ lassen, nicht alles im selben Moment
                    std::thread::sleep(std::time::Duration::from_millis(260));
                }
            });
        }

        /// Tastatur-Hook genau dann an, wenn Immersiv an, Fenster im Fokus und Steuern (nicht Zusehen) aktiv ist.
        fn sync_hook(&mut self) {
            let want = self.immersive && self.focused && self.shared.input_on.load(Ordering::SeqCst);
            if want && !kbhook::is_installed() {
                let proxy = self.proxy.clone();
                if let Err(e) = kbhook::install(move |k| {
                    let _ = proxy.send_event(UserEvent::HookKey(k));
                }) {
                    log::warn!("Immersiv: Tastatur-Hook nicht möglich: {e} – {} wirkt dann weiter auf diesem Computer", sys::META_KEY);
                }
            } else if !want && kbhook::is_installed() {
                kbhook::uninstall();
            }
        }

        /// Immersiv ein-/ausschalten (Dashboard, Strg+Alt+I, Einstellung) und überall übernehmen.
        fn apply_immersive(&mut self, on: bool) {
            self.immersive = on;
            self.shared.immersive.store(on, Ordering::SeqCst);
            self.pressed.clear();
            self.send(InputEvent::ReleaseAll);
            if on {
                if self.focused && !self.dash_open() {
                    self.set_capture(true);
                }
            } else if self.captured {
                self.set_capture(false);
            }
            self.sync_hook();
        }

        /// Einstellung speichern, damit auch andere Fenster dieses Hosts beim Fokus-Wechsel mitziehen.
        fn set_immersive_everywhere(&self, on: bool) {
            if let Ok(mut st) = zenview_proto::settings::ClientSettings::load() {
                let _ = st.set("immersive", if on { "an" } else { "aus" });
                let _ = st.save();
            }
        }

        fn dash_open(&self) -> bool {
            self.dashboard.as_ref().map(|d| d.is_open()).unwrap_or(false)
        }

        fn set_capture(&mut self, on: bool) {
            let Some(w) = &self.window else { return };
            if on {
                if w.set_cursor_grab(CursorGrabMode::Confined).or_else(|_| w.set_cursor_grab(CursorGrabMode::Locked)).is_ok() {
                    w.set_cursor_visible(false);
                    self.captured = true;
                }
            } else {
                let _ = w.set_cursor_grab(CursorGrabMode::None);
                w.set_cursor_visible(true);
                self.captured = false;
            }
        }

        /// Dieses Fenster mit neuer Qualität neu starten (gleiche Lage, ohne Start-Animation).
        fn relaunch(&mut self, el: &ActiveEventLoop, fps: u8, bitrate: u32, height: u32) {
            if let Ok(mut st) = zenview_proto::settings::ClientSettings::load() {
                (st.fps, st.bitrate_mbps, st.resolution_height) = (fps, bitrate, height);
                let _ = st.save();
            }
            (self.cfg.fps, self.cfg.bitrate_mbps, self.cfg.resolution_height) = (fps, bitrate, height);
            self.respawn(el, "--no-anim", "Verbinde mit neuer Qualität neu …");
        }

        /// Verbindung weg oder Bildschirm am Host geändert: neues Fenster an derselben Stelle verbindet sich selbst neu.
        fn reconnect(&mut self, el: &ActiveEventLoop, why: String) {
            if self.exit_reason.is_some() || self.shared.stopped() {
                return;
            }
            log::info!("{why} – verbinde neu: {}", self.cfg.reconnect);
            if self.cfg.reconnect {
                self.respawn(el, "--retry", &why);
            } else {
                self.shutdown(el, Some(why));
            }
        }

        fn respawn(&mut self, el: &ActiveEventLoop, how: &str, why: &str) {
            let Ok(exe) = std::env::current_exe() else { return };
            let mut cmd = std::process::Command::new(exe);
            let c = &self.cfg;
            cmd.arg("connect").arg(&self.host_name).arg("--monitor").arg(self.stream_monitor.to_string());
            cmd.arg("--fps").arg(c.fps.to_string()).arg("--bitrate").arg(c.bitrate_mbps.to_string());
            cmd.arg("--resolution").arg(if c.resolution_height == 0 { "native".to_string() } else { c.resolution_height.to_string() });
            cmd.arg(how).arg("--replace");
            if self.opts.secondary {
                cmd.arg("--secondary").arg("--slot").arg(self.opts.slot.to_string());
            }
            if let Some(w) = &self.window {
                if let (Ok(p), s) = (w.outer_position(), w.inner_size()) {
                    cmd.arg("--rect").arg(format!("{},{},{},{}", p.x, p.y, p.x + s.width as i32, p.y + s.height as i32));
                }
                if w.fullscreen().is_some() {
                    cmd.arg("--fullscreen");
                }
            }
            if self.captured {
                cmd.arg("--capture-mouse");
            }
            if self.immersive {
                cmd.arg("--immersive");
            }
            if cmd.spawn().is_ok() {
                self.shutdown(el, Some(why.to_string()));
            }
        }

        /// Virtuellen Monitor beim Host anfordern (er erlaubt/bestätigt das); Standard: Auflösung des gezeigten Monitors.
        fn request_virtual(&self, add: bool) {
            let msg = if add {
                // Standard: Full HD @ 60 Hz (nicht die Größe des gestreamten Monitors)
                ClientMsg::VdisplayAdd { width: 1920, height: 1080, hz: 60 }
            } else {
                ClientMsg::VdisplayRemove
            };
            if let Some(tx) = &self.tx {
                if tx.lock().unwrap().send(&msg).is_err() {
                    self.shared.vd_busy.store(false, Ordering::SeqCst);
                }
            }
        }

        /// Neue Hostmaus-Position: im „Maus fangen“-Modus ggf. an das Fenster des Nachbarmonitors übergeben.
        fn on_host_cursor(&mut self) {
            if !self.captured {
                return;
            }
            let Some(pos) = *self.shared.host_cursor.lock().unwrap() else { return };
            let mons: Vec<handoff::Mon> = self.shared.monitors.lock().unwrap().iter().map(|m| handoff::Mon { index: m.index, x: m.x, y: m.y, w: m.width as i32, h: m.height as i32 }).collect();
            let host = self.host_name.clone();
            let now = self.started.elapsed().as_millis() as u64;
            match self.decider.feed(now, pos, &mons, true, |n| registry::is_open(&host, n)) {
                handoff::Step::Stay => {}
                handoff::Step::Handoff(n) => {
                    if !peer::hand_to(&self.host_name, n) {
                        log::info!("Mausübergabe an Monitor {n}: Fenster nicht erreichbar");
                    }
                }
                handoff::Step::Open(n) => {
                    log::info!("Maus erreicht Monitor {n}: öffne dessen Fenster");
                    self.open_monitor(n);
                }
            }
        }

        /// Ein anderes Fenster übergibt die Maus: Fokus, Zeiger an die passende Stelle setzen, fangen.
        fn take_over(&mut self) {
            let now = self.started.elapsed().as_millis() as u64;
            self.decider.took_over(now);
            let Some(w) = &self.window else { return };
            w.focus_window();
            let pos = *self.shared.host_cursor.lock().unwrap();
            let mon = self.shared.monitors.lock().unwrap().iter().find(|m| m.index == self.stream_monitor).cloned();
            if let (Some((px, py)), Some(m)) = (pos, mon) {
                let (nx, ny) = handoff::normalize(&handoff::Mon { index: m.index, x: m.x, y: m.y, w: m.width as i32, h: m.height as i32 }, px, py);
                let (l, t, r, b) = letterbox(self.stream, self.win_size);
                let x = l as f64 + nx as f64 * (r - l) as f64;
                let y = t as f64 + ny as f64 * (b - t) as f64;
                let _ = w.set_cursor_position(PhysicalPosition::new(x, y));
            }
            self.set_capture(true);
        }

        fn toggle_fullscreen(&self) {
            if let Some(w) = &self.window {
                let fs = if w.fullscreen().is_some() { None } else { Some(Fullscreen::Borderless(None)) };
                w.set_fullscreen(fs);
            }
        }

        fn normalized(&self, p: PhysicalPosition<f64>) -> (f32, f32) {
            let (l, t, r, b) = letterbox(self.stream, self.win_size);
            let x = ((p.x - l as f64) / (r - l).max(1) as f64).clamp(0.0, 1.0);
            let y = ((p.y - t as f64) / (b - t).max(1) as f64).clamp(0.0, 1.0);
            (x as f32, y as f32)
        }

        /// Zeigt das Fenster (nach dem ersten Bild) und blendet die Start-Karte aus.
        fn reveal(&mut self) {
            if self.shown {
                return;
            }
            self.shown = true;
            if let Some(w) = &self.window {
                w.set_visible(true);
                w.focus_window();
            }
            if let Some(p) = &self.popout {
                p.finish();
            }
        }
    }

    /// Startet ein weiteres Fenster als eigenen Prozess.
    fn spawn_window(host: &str, monitor: u8, slot: usize) -> bool {
        let Ok(exe) = std::env::current_exe() else { return false };
        std::process::Command::new(exe)
            .arg("connect")
            .arg(host)
            .arg("--monitor")
            .arg(monitor.to_string())
            .arg("--secondary")
            .arg("--slot")
            .arg(slot.to_string())
            .spawn()
            .is_ok()
    }

    impl ApplicationHandler<UserEvent> for App {
        fn resumed(&mut self, el: &ActiveEventLoop) {
            if self.window.is_some() {
                return;
            }
            let Some(conn) = self.conn.take() else { return };
            let (sw, sh) = self.stream;
            let (scale, screen) = self.scale_screen;
            let (l, t, r, b) = self.opts.rect.unwrap_or_else(|| plan_rect(self.opts.slot, sw as f32 / sh.max(1) as f32, scale, screen));
            let mut attrs = Window::default_attributes()
                .with_title(format!("Zenview – {}", self.host_name))
                .with_position(PhysicalPosition::new(l, t))
                .with_inner_size(PhysicalSize::new((r - l) as u32, (b - t) as u32));
            if self.popout.is_some() {
                attrs = attrs.with_visible(false); // erscheint, sobald das erste Bild da ist
            }
            let window = match el.create_window(attrs) {
                Ok(w) => w,
                Err(e) => return self.shutdown(el, Some(format!("Fenster konnte nicht erstellt werden: {e}"))),
            };
            let size = window.inner_size();
            self.win_size = (size.width, size.height);

            let setup = sys::window_id(&window).and_then(|id| Ok((id, sys::VideoOut::new(&window, self.stream, self.win_size, self.cfg.vsync)?)));
            let (win_id, video) = match setup {
                Ok(x) => x,
                Err(e) => return self.shutdown(el, Some(format!("Grafik-Initialisierung fehlgeschlagen: {e:#}"))),
            };

            let start = Instant::now();
            let rtt = Arc::new(AtomicU64::new(0));
            let keys = MediaKeys::derive(&conn.est.handshake_hash);
            let crypto = MediaCrypto::new(&keys, Role::Client);
            let tx = conn.tx.clone();
            let shared = self.shared.clone();

            let (in_tx, in_rx) = channel::<InputEvent>();
            std::thread::spawn({
                let (tx, shared) = (tx.clone(), shared.clone());
                move || net::input_thread(in_rx, tx, shared)
            });
            std::thread::spawn({
                let (rtt, proxy) = (rtt.clone(), self.proxy.clone());
                let rx = conn.rx;
                let shared = shared.clone();
                move || net::control_thread(rx, rtt, start, proxy, shared)
            });
            std::thread::spawn({
                let (tx, shared, proxy) = (tx.clone(), shared.clone(), self.proxy.clone());
                move || net::ping_thread(tx, start, shared, proxy)
            });
            if !self.opts.secondary {
                std::thread::spawn({
                    let (o, shared) = (in_tx.clone(), shared.clone());
                    move || gamepad::run(o, shared)
                });
                // Mikrofon-Thread läuft immer (tut nichts, solange das Mikro aus ist) → Schalter wirkt sofort.
                if self.shared.mic_available {
                    let (shared, dev) = (shared.clone(), self.cfg.mic_device.clone());
                    let mic_crypto = MediaCrypto::new(&keys, Role::Client);
                    std::thread::spawn(move || net::mic_thread(shared, mic_crypto, dev));
                }
                // Kamera-Thread ebenso: ruht, solange die Kamera aus ist.
                if self.shared.cam_available {
                    let (shared, dev) = (shared.clone(), self.cfg.camera_device.clone());
                    let cam_crypto = MediaCrypto::new(&keys, Role::Client);
                    std::thread::spawn(move || camera::cam_thread(shared, cam_crypto, dev));
                }
                if self.shared.clip_available.load(Ordering::SeqCst) {
                    let (shared, tx) = (shared.clone(), tx.clone());
                    std::thread::spawn(move || {
                        // Nur senden, solange dieses Fenster im Vordergrund ist: was du sonst kopierst, bleibt hier.
                        zenview_clip::watch(&shared.clip, &|| shared.stopped(), &|| shared.focused.load(Ordering::Relaxed), &mut |p| tx.lock().unwrap().send(&ClientMsg::Clip(p)).is_ok());
                    });
                }
                if let Some(j) = &self.jitter {
                    let (shared, j, dev) = (shared.clone(), j.clone(), self.cfg.audio_device.clone());
                    std::thread::spawn(move || net::audio_thread(shared, j, dev));
                }
            }
            std::thread::Builder::new()
                .name("video".into())
                .spawn({
                    let a = net::VideoArgs {
                        host: conn.host_addr,
                        crypto,
                        tx: tx.clone(),
                        out: video.clone(),
                        stream: self.stream,
                        shared: shared.clone(),
                        jitter: self.jitter.clone(),
                        rtt_us: rtt,
                        proxy: self.proxy.clone(),
                        host_name: self.host_name.clone(),
                        show_stats: self.cfg.show_stats,
                    };
                    move || net::video_thread(a)
                })
                .ok();

            self.tx = Some(tx);
            self.input = Some(in_tx);
            self.video = Some(video);
            self.window = Some(window);
            self.dashboard = Some(Dashboard::start(DashInfo {
                shared: self.shared.clone(),
                proxy: self.proxy.clone(),
                video: win_id,
                host: self.host_name.clone(),
                current: self.stream_monitor,
                fps: self.cfg.fps,
                bitrate_mbps: self.cfg.bitrate_mbps,
                height: self.cfg.resolution_height,
            }));
            // Peer-Verbindung: andere Fenster desselben Hosts können uns die Maus übergeben.
            if let Some(mut slot) = peer::Slot::publish(&self.host_name, self.stream_monitor, win_id) {
                let (proxy, shared) = (self.proxy.clone(), self.shared.clone());
                std::thread::Builder::new()
                    .name("peer".into())
                    .spawn(move || {
                        while !shared.stopped() {
                            if slot.taken() {
                                let _ = proxy.send_event(UserEvent::TakeOver);
                            }
                            std::thread::sleep(std::time::Duration::from_millis(8));
                        }
                    })
                    .ok();
            }
            if self.cfg.fullscreen {
                if let Some(w) = &self.window {
                    w.set_fullscreen(Some(Fullscreen::Borderless(None)));
                }
            }
            if self.cfg.capture_mouse_on_connect || self.immersive {
                self.set_capture(true);
            }
            self.focused = self.window.as_ref().map(|w| w.has_focus()).unwrap_or(false);
            self.shared.focused.store(self.focused, Ordering::SeqCst);
            self.sync_hook();
            // Falls nie ein Bild kommt: Fenster trotzdem zeigen (mit Fehlermeldung im Titel), nicht ewig die Karte.
            let proxy = self.proxy.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(8));
                let _ = proxy.send_event(UserEvent::FirstFrame);
            });
            if self.popout.is_none() {
                self.reveal();
            }
        }

        fn user_event(&mut self, el: &ActiveEventLoop, ev: UserEvent) {
            match ev {
                UserEvent::Title(t) => {
                    if let Some(w) = &self.window {
                        w.set_title(&t);
                    }
                }
                UserEvent::FirstFrame => self.reveal(),
                UserEvent::Dash(a) => match a {
                    DashAction::Fullscreen => self.toggle_fullscreen(),
                    DashAction::Disconnect => self.shutdown(el, None),
                    DashAction::OpenAll => self.open_all(),
                    DashAction::Opened => {
                        if self.captured {
                            self.set_capture(false);
                        }
                    }
                    DashAction::InputChanged => {
                        self.pressed.clear();
                        self.send(InputEvent::ReleaseAll);
                        self.sync_hook();
                    }
                    DashAction::ImmersiveChanged => {
                        let on = self.shared.immersive.load(Ordering::SeqCst);
                        self.apply_immersive(on);
                    }
                    DashAction::Closed => {
                        if self.immersive && self.focused && !self.captured && self.shared.input_on.load(Ordering::SeqCst) {
                            self.set_capture(true);
                        }
                    }
                    DashAction::OpenMonitor(n) => {
                        self.open_monitor(n);
                    }
                    DashAction::Relaunch { fps, bitrate, height } => self.relaunch(el, fps, bitrate, height),
                    DashAction::AddVirtual => self.request_virtual(true),
                    DashAction::RemoveVirtual => self.request_virtual(false),
                },
                UserEvent::HostCursor => self.on_host_cursor(),
                UserEvent::TakeOver => self.take_over(),
                UserEvent::MonitorsChanged => {}
                UserEvent::HookKey(k) => {
                    if self.shared.input_on.load(Ordering::SeqCst) {
                        if k.down {
                            self.pressed.insert((k.scancode, k.extended));
                        } else {
                            self.pressed.remove(&(k.scancode, k.extended));
                        }
                        self.send(InputEvent::Key { scancode: k.scancode, extended: k.extended, down: k.down });
                    }
                }
                UserEvent::Cursor(c) => {
                    let mut rgba = c.bgra.clone();
                    for px in rgba.chunks_exact_mut(4) {
                        px.swap(0, 2);
                    }
                    if let Ok(src) = CustomCursor::from_rgba(rgba, c.width as u16, c.height as u16, c.hot_x as u16, c.hot_y as u16) {
                        let cursor = el.create_custom_cursor(src);
                        if let Some(w) = &self.window {
                            w.set_cursor(cursor);
                        }
                    }
                }
                UserEvent::CursorVisible(v) => {
                    if let Some(w) = &self.window {
                        w.set_cursor_visible(v && !self.captured);
                    }
                }
                UserEvent::Quit(r) => self.shutdown(el, Some(r)),
                UserEvent::Reconnect(r) => self.reconnect(el, r),
            }
        }

        fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, ev: WindowEvent) {
            match ev {
                WindowEvent::CloseRequested => self.shutdown(el, None),
                WindowEvent::Resized(s) => {
                    self.win_size = (s.width, s.height);
                    if let (Some(v), Some(w)) = (&self.video, &self.window) {
                        v.resize(s.width, s.height, w.scale_factor());
                    }
                }
                WindowEvent::Focused(true) => {
                    self.focused = true;
                    self.shared.focused.store(true, Ordering::SeqCst);
                    // Einstellung kann inzwischen in einem anderen Fenster/Dashboard geändert worden sein.
                    if let Ok(st) = zenview_proto::settings::ClientSettings::load() {
                        if st.immersive != self.immersive {
                            self.immersive = st.immersive;
                            self.shared.immersive.store(st.immersive, Ordering::SeqCst);
                        }
                    }
                    if self.immersive && !self.captured && !self.dash_open() {
                        self.set_capture(true);
                    }
                    self.sync_hook();
                }
                WindowEvent::Focused(false) => {
                    self.focused = false;
                    self.shared.focused.store(false, Ordering::SeqCst);
                    self.sync_hook();
                    self.pressed.clear();
                    self.send(InputEvent::ReleaseAll);
                    if self.captured {
                        self.set_capture(false);
                    }
                }
                WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
                WindowEvent::KeyboardInput { event, .. } => {
                    let down = event.state == ElementState::Pressed;
                    let hotkey = match event.physical_key {
                        PhysicalKey::Code(c) if down && self.mods.control_key() && self.mods.alt_key() => Some(c),
                        _ => None,
                    };
                    if let Some(code) = hotkey {
                        let sh = self.shared.clone();
                        let handled = match code {
                            KeyCode::KeyM => {
                                if self.immersive {
                                    // Notausgang: Immersiv verlassen und Maus freigeben
                                    self.set_immersive_everywhere(false);
                                    self.apply_immersive(false);
                                } else {
                                    let on = !self.captured;
                                    self.set_capture(on);
                                }
                                true
                            }
                            KeyCode::KeyI => {
                                let on = !self.immersive;
                                self.set_immersive_everywhere(on);
                                self.apply_immersive(on);
                                true
                            }
                            KeyCode::KeyF => {
                                self.toggle_fullscreen();
                                true
                            }
                            KeyCode::KeyD => {
                                if let Some(d) = &self.dashboard {
                                    d.toggle_pin();
                                }
                                true
                            }
                            KeyCode::KeyS => {
                                if sh.audio_available {
                                    sh.muted.store(!sh.muted.load(Ordering::SeqCst), Ordering::SeqCst);
                                }
                                true
                            }
                            KeyCode::KeyK => {
                                if sh.mic_available {
                                    sh.mic_error.lock().unwrap().clear();
                                    sh.mic_on.store(!sh.mic_on.load(Ordering::SeqCst), Ordering::SeqCst);
                                }
                                true
                            }
                            KeyCode::KeyV => {
                                if sh.cam_available {
                                    sh.cam_error.lock().unwrap().clear();
                                    sh.cam_on.store(!sh.cam_on.load(Ordering::SeqCst), Ordering::SeqCst);
                                }
                                true
                            }
                            KeyCode::KeyQ => {
                                self.shutdown(el, None);
                                return;
                            }
                            // Strg+Alt+1…9: Host-Monitor n zusätzlich in einem neuen Fenster öffnen.
                            KeyCode::Digit1 | KeyCode::Digit2 | KeyCode::Digit3 | KeyCode::Digit4 | KeyCode::Digit5 | KeyCode::Digit6 | KeyCode::Digit7 | KeyCode::Digit8 | KeyCode::Digit9 => {
                                let n = match code {
                                    KeyCode::Digit1 => 0,
                                    KeyCode::Digit2 => 1,
                                    KeyCode::Digit3 => 2,
                                    KeyCode::Digit4 => 3,
                                    KeyCode::Digit5 => 4,
                                    KeyCode::Digit6 => 5,
                                    KeyCode::Digit7 => 6,
                                    KeyCode::Digit8 => 7,
                                    _ => 8,
                                };
                                self.open_monitor(n);
                                true
                            }
                            _ => false,
                        };
                        if handled {
                            // Strg/Alt sind am Host evtl. schon gedrückt → alles loslassen.
                            self.pressed.clear();
                            self.send(InputEvent::ReleaseAll);
                            return;
                        }
                    }
                    let Some((scancode, extended)) = sys::scancode(event.physical_key, self.cfg.cmd_as_ctrl && !self.shared.host_is_mac.load(Ordering::Relaxed)) else { return };
                    if down {
                        self.pressed.insert((scancode, extended));
                    } else {
                        self.pressed.remove(&(scancode, extended));
                    }
                    self.send(InputEvent::Key { scancode, extended, down });
                }
                WindowEvent::CursorMoved { position, .. } if !self.captured && !self.dashboard.as_ref().map(|d| d.covers(position.x, position.y)).unwrap_or(false) => {
                    let (x, y) = self.normalized(position);
                    self.send(InputEvent::MouseAbs { x, y });
                }
                WindowEvent::MouseInput { state, button, .. } => {
                    let b = match button {
                        winit::event::MouseButton::Left => zenview_proto::control::MouseButton::Left,
                        winit::event::MouseButton::Right => zenview_proto::control::MouseButton::Right,
                        winit::event::MouseButton::Middle => zenview_proto::control::MouseButton::Middle,
                        winit::event::MouseButton::Back => zenview_proto::control::MouseButton::X1,
                        winit::event::MouseButton::Forward => zenview_proto::control::MouseButton::X2,
                        _ => return,
                    };
                    self.send(InputEvent::MouseButton { button: b, down: state == ElementState::Pressed });
                }
                WindowEvent::MouseWheel { delta, .. } => {
                    // winit: +x heißt „Inhalt nach rechts“; das Protokoll (wie Windows): +x heißt „nach rechts scrollen“.
                    let (x, y) = match delta {
                        MouseScrollDelta::LineDelta(x, y) => (-x as f64 * 120.0, y as f64 * 120.0),
                        MouseScrollDelta::PixelDelta(p) => {
                            let k = sys::wheel_units_per_pixel(self.window.as_ref().map(|w| w.scale_factor()).unwrap_or(1.0));
                            (-p.x * k, p.y * k)
                        }
                    };
                    if let Some((dx, dy)) = self.wheel_rest.add(x, y) {
                        self.send(InputEvent::Wheel { dx, dy });
                    }
                }
                _ => {}
            }
        }

        fn device_event(&mut self, _el: &ActiveEventLoop, _id: DeviceId, ev: DeviceEvent) {
            if let DeviceEvent::MouseMotion { delta } = ev {
                if self.captured {
                    if let Some((dx, dy)) = self.move_rest.add(delta.0, delta.1) {
                        self.send(InputEvent::MouseRel { dx, dy });
                    }
                }
            }
        }
    }
}
