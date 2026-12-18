//! Zenview-Client (Windows): zeigt einen Host-Monitor in einem Fenster und sendet Eingaben.
#![cfg_attr(not(windows), allow(unused))]

pub mod convert;
pub mod state;
pub mod dash_layout;
#[cfg(windows)]
mod decode;
#[cfg(windows)]
mod gdi;
#[cfg(windows)]
mod popout;
#[cfg(windows)]
mod gamepad;
#[cfg(windows)]
mod net;
#[cfg(windows)]
mod camera;
#[cfg(windows)]
mod render;

#[cfg(windows)]
mod dashboard;
#[cfg(windows)]
mod registry;

/// Aktionen aus dem Dashboard an das Hauptfenster.
#[cfg(windows)]
#[derive(Clone, Copy, Debug)]
pub enum DashAction {
    Fullscreen,
    Disconnect,
    OpenAll,
    /// Panel wurde geöffnet (Maus freigeben)
    Opened,
    InputChanged,
}

#[cfg(windows)]
pub enum UserEvent {
    Title(String),
    Cursor(zenview_proto::control::CursorShape),
    CursorVisible(bool),
    Quit(String),
    /// Erstes Bild wurde dargestellt: Fenster zeigen, Start-Animation ausblenden.
    FirstFrame,
    Dash(DashAction),
}

/// Einstieg der Kommandozeile (auch von zenview.exe für das Stream-Fenster genutzt).
#[cfg(windows)]
pub fn run_cli() -> anyhow::Result<()> {
    app::run()
}

#[cfg(windows)]
mod app {
    use super::*;
    use crate::render::{letterbox, Renderer};
    use anyhow::{anyhow, bail, Result};
    use crate::dashboard::{DashInfo, Dashboard};
    use crate::popout::Popout;
    use crate::state::{plan_rect, Shared};
    use zenview_proto::audio::{JitterBuffer, FEATURE_AUDIO, FEATURE_CAM, FEATURE_MIC};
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
    use winit::platform::scancode::PhysicalKeyExtScancode;
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use winit::window::{CursorGrabMode, CustomCursor, Fullscreen, Window, WindowId};

    const HELP: &str = "Zenview Client\n\n\
        zenview-client pair <host[:port]> <PIN>      Host koppeln (am Host: zenview-host --pair)\n\
        zenview-client devices                        gekoppelte Hosts anzeigen\n\
        zenview-client unpair <name>                  Host entfernen\n\
        zenview-client connect <name|host[:port]> [--monitor N] [--fps N] [--bitrate Mbit/s]\n\
                               [--resolution native|<Höhe>] [--vsync] [--fullscreen] [--capture-mouse]\n\
                               [--secondary] [--slot N] [--no-anim]\n\
        zenview-client settings                  Einstellungen anzeigen\n\
        zenview-client settings set <schlüssel> <wert>   Einstellung ändern (Flags überschreiben sie nur einmalig)\n\
        zenview-client settings reset            auf Standard zurücksetzen\n\n\
        Tastenkürzel im Stream-Fenster:\n\
          Strg+Alt+M  Maus fangen/lösen (Spielmodus, relative Mausbewegung)\n\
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
                for (flag, key) in [("--vsync", "vsync"), ("--fullscreen", "fullscreen"), ("--capture-mouse", "capture_mouse_on_connect")] {
                    if args.iter().any(|a| a == flag) {
                        st.set(key, "an")?;
                    }
                }
                let opts = Opts { secondary: args.iter().any(|a| a == "--secondary"), slot: value("--slot").and_then(|v| v.parse().ok()).unwrap_or(0), anim: !args.iter().any(|a| a == "--no-anim") };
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
    }

    fn screen_info() -> (f32, (i32, i32)) {
        use windows::Win32::UI::HiDpi::GetDpiForSystem;
        use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
        unsafe {
            let dpi = GetDpiForSystem();
            let scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };
            (scale, (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)))
        }
    }

    fn connect_and_run(store: Store, target: &str, cfg: zenview_proto::settings::ClientSettings, opts: Opts) -> Result<()> {
        // Ziel bestimmen: Name oder Adresse eines gekoppelten Hosts.
        let peer = store
            .find_by_name(target)
            .or_else(|| store.peers().iter().find(|p| p.addr.as_deref() == Some(target) || p.addr.as_deref().map(|a| a.split(':').next()) == Some(Some(target))))
            .ok_or_else(|| anyhow!("'{target}' ist nicht gekoppelt. Zuerst: zenview-client pair <host> <PIN>"))?
            .clone();

        // Pro Monitor nur ein Fenster: ist er schon offen, nichts doppelt starten.
        let Some(claim) = registry::claim(&peer.name, cfg.monitor) else {
            println!("Monitor {} von '{}' ist schon in einem Fenster geöffnet.", cfg.monitor, peer.name);
            return Ok(());
        };

        // Damit Fenstermaße und Mausposition stimmen, vor allem anderen DPI-bewusst werden.
        unsafe {
            use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let (scale, screen) = screen_info();
        // Seitenverhältnis: aus dem zuletzt gesehenen Host-Monitor, sonst 16:9 (nur für die Animation).
        let guess_aspect = zenview_proto::monitors::load(&peer.name).iter().find(|m| m.index == cfg.monitor).map(|m| m.width as f32 / m.height.max(1) as f32).unwrap_or(16.0 / 9.0);
        let popout = opts.anim.then(|| Popout::start(peer.name.clone(), plan_rect(opts.slot, guess_aspect, scale, screen)));

        let addr = match net::resolve(peer.addr.as_deref().ok_or_else(|| anyhow!("keine Adresse gespeichert"))?) {
            Ok(a) => a,
            Err(e) => {
                popout.as_ref().map(|p| p.abort());
                return Err(e.into());
            }
        };
        let host_pub = store.peer_key(&peer)?;
        let keys = store.keys()?;

        println!("Verbinde mit '{}' ({addr}) …", peer.name);
        let mut features = 0;
        if !opts.secondary {
            if cfg.audio {
                features |= FEATURE_AUDIO;
            }
            features |= FEATURE_MIC;
            features |= FEATURE_CAM;
        }
        let hello = ClientHello { name: store.name().to_string(), monitor: cfg.monitor, max_fps: cfg.fps, bitrate_kbps: cfg.bitrate_mbps * 1000, target_height: cfg.resolution_height, features };
        let conn = match net::connect(addr, &host_pub, &keys, hello) {
            Ok(c) => c,
            Err(e) => {
                popout.as_ref().map(|p| p.abort());
                std::thread::sleep(std::time::Duration::from_millis(250)); // Animation zu Ende laufen lassen
                return Err(e.into());
            }
        };
        let s = conn.welcome.stream.clone();
        // Für die Oberfläche merken, welche Bildschirme dieser Host hat.
        zenview_proto::monitors::save(&peer.name, &conn.welcome.monitors);
        println!("Verbunden. Host-Monitore:");
        for m in &conn.welcome.monitors {
            println!("  [{}] {}  {}x{} @ {} Hz{}", m.index, m.name, m.width, m.height, m.refresh_hz, if m.index == s.monitor { "   ← wird gestreamt" } else { "" });
        }

        let event_loop = EventLoop::<UserEvent>::with_user_event().build()?;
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
        renderer: Option<Arc<Mutex<Renderer>>>,
        input: Option<Sender<InputEvent>>,
        tx: Option<Arc<Mutex<zenview_proto::session::SecureSender>>>,
        stream: (u32, u32),
        stream_monitor: u8,
        monitors: Vec<(u8, String)>,
        win_size: (u32, u32),
        mods: ModifiersState,
        captured: bool,
        pressed: HashSet<(u16, bool)>,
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
            let shared = Arc::new(Shared::new(host_name.clone(), via_link, primary, audio_available, mic_available, conn.welcome.note.clone(), cfg.volume, cfg.mic).with_camera(cam_available, cfg.camera));
            let jitter = audio_available.then(|| Arc::new(Mutex::new(JitterBuffer::new(if via_link { 45 } else { 25 }, 160))));
            let monitors = conn.welcome.monitors.iter().map(|m| (m.index, m.name.clone())).collect();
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
                renderer: None,
                input: None,
                tx: None,
                stream,
                stream_monitor,
                monitors,
                win_size: (1, 1),
                mods: ModifiersState::empty(),
                captured: false,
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
            self.dashboard = None; // beendet das Dashboard-Fenster
            if let Some(tx) = &self.tx {
                let mut t = tx.lock().unwrap();
                let _ = t.send(&ClientMsg::Bye);
                t.shutdown();
            }
            el.exit();
        }

        /// Öffnet einen weiteren Host-Monitor in einem zusätzlichen Fenster (eigener Prozess, eigene Sitzung).
        fn open_monitor(&self, n: u8) -> bool {
            if n == self.stream_monitor || registry::is_open(&self.host_name, n) {
                return false;
            }
            spawn_window(&self.host_name, n, self.monitors.iter().filter(|(i, _)| *i == self.stream_monitor || registry::is_open(&self.host_name, *i)).count())
        }

        fn open_all(&self) {
            let missing: Vec<u8> = self.monitors.iter().map(|(i, _)| *i).filter(|i| *i != self.stream_monitor && !registry::is_open(&self.host_name, *i)).collect();
            let host = self.host_name.clone();
            let base = self.monitors.len() - missing.len();
            std::thread::spawn(move || {
                for (k, n) in missing.into_iter().enumerate() {
                    spawn_window(&host, n, base + k);
                    // Nacheinander „aufploppen“ lassen, nicht alles im selben Moment
                    std::thread::sleep(std::time::Duration::from_millis(260));
                }
            });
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

        fn toggle_fullscreen(&self) {
            if let Some(w) = &self.window {
                let fs = if w.fullscreen().is_some() { None } else { Some(Fullscreen::Borderless(None)) };
                w.set_fullscreen(fs);
            }
        }

        fn normalized(&self, p: PhysicalPosition<f64>) -> (f32, f32) {
            let r = letterbox(self.stream, self.win_size);
            let (w, h) = ((r.right - r.left).max(1) as f64, (r.bottom - r.top).max(1) as f64);
            let x = ((p.x - r.left as f64) / w).clamp(0.0, 1.0);
            let y = ((p.y - r.top as f64) / h).clamp(0.0, 1.0);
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
            let (l, t, r, b) = plan_rect(self.opts.slot, sw as f32 / sh.max(1) as f32, scale, screen);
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

            let hwnd = match window.window_handle().map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Win32(h)) => windows::Win32::Foundation::HWND(h.hwnd.get() as *mut _),
                _ => return self.shutdown(el, Some("kein Win32-Fensterhandle".into())),
            };
            let renderer = (|| -> Result<Renderer> {
                let (dev, ctx) = render::create_device()?;
                Renderer::new(dev, ctx, hwnd, self.stream, self.win_size, self.cfg.vsync)
            })();
            let renderer = match renderer {
                Ok(r) => Arc::new(Mutex::new(r)),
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
                move || net::control_thread(rx, rtt, start, proxy)
            });
            std::thread::spawn({
                let (tx, shared) = (tx.clone(), shared.clone());
                move || net::ping_thread(tx, start, shared)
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
                        renderer: renderer.clone(),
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
            self.renderer = Some(renderer);
            self.window = Some(window);
            self.dashboard = Some(Dashboard::start(DashInfo {
                shared: self.shared.clone(),
                proxy: self.proxy.clone(),
                video: hwnd.0 as isize,
                host: self.host_name.clone(),
                monitors: self.monitors.clone(),
                current: self.stream_monitor,
            }));
            if self.cfg.fullscreen {
                if let Some(w) = &self.window {
                    w.set_fullscreen(Some(Fullscreen::Borderless(None)));
                }
            }
            if self.cfg.capture_mouse_on_connect {
                self.set_capture(true);
            }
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
                    }
                },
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
            }
        }

        fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, ev: WindowEvent) {
            match ev {
                WindowEvent::CloseRequested => self.shutdown(el, None),
                WindowEvent::Resized(s) => {
                    self.win_size = (s.width, s.height);
                    if let Some(r) = &self.renderer {
                        if let Err(e) = r.lock().unwrap().resize(s.width, s.height) {
                            log::warn!("Resize: {e:#}");
                        }
                    }
                }
                WindowEvent::Focused(false) => {
                    self.pressed.clear();
                    self.send(InputEvent::ReleaseAll);
                    if self.captured {
                        self.set_capture(false);
                    }
                }
                WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
                WindowEvent::KeyboardInput { event, .. } => {
                    let down = event.state == ElementState::Pressed;
                    let PhysicalKey::Code(code) = event.physical_key else { return };
                    if down && self.mods.control_key() && self.mods.alt_key() {
                        let sh = self.shared.clone();
                        let handled = match code {
                            KeyCode::KeyM => {
                                let on = !self.captured;
                                self.set_capture(on);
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
                    let Some(sc) = code.to_scancode() else { return };
                    let (scancode, extended) = ((sc & 0xFF) as u16, sc & 0xE000 == 0xE000);
                    if down {
                        self.pressed.insert((scancode, extended));
                    } else {
                        self.pressed.remove(&(scancode, extended));
                    }
                    self.send(InputEvent::Key { scancode, extended, down });
                }
                WindowEvent::CursorMoved { position, .. } if !self.captured => {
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
                    let (dx, dy) = match delta {
                        MouseScrollDelta::LineDelta(x, y) => ((x * 120.0) as i32, (y * 120.0) as i32),
                        MouseScrollDelta::PixelDelta(p) => ((p.x * 3.0) as i32, (p.y * 3.0) as i32),
                    };
                    self.send(InputEvent::Wheel { dx, dy });
                }
                _ => {}
            }
        }

        fn device_event(&mut self, _el: &ActiveEventLoop, _id: DeviceId, ev: DeviceEvent) {
            if let DeviceEvent::MouseMotion { delta } = ev {
                if self.captured {
                    self.send(InputEvent::MouseRel { dx: delta.0 as i32, dy: delta.1 as i32 });
                }
            }
        }
    }

    #[allow(dead_code)]
    fn _unused() -> Result<()> {
        bail!("")
    }
}
