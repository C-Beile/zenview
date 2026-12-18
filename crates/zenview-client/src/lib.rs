//! Zenview-Client (Windows): zeigt einen Host-Monitor in einem Fenster und sendet Eingaben.
#![cfg_attr(not(windows), allow(unused))]

pub mod convert;
#[cfg(windows)]
mod decode;
#[cfg(windows)]
mod gamepad;
#[cfg(windows)]
mod net;
#[cfg(windows)]
mod render;

#[cfg(windows)]
pub enum UserEvent {
    Title(String),
    Cursor(zenview_proto::control::CursorShape),
    CursorVisible(bool),
    Quit(String),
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
    use zenview_proto::control::{ClientHello, ClientMsg, InputEvent};
    use zenview_proto::media::MediaCrypto;
    use zenview_proto::session::{MediaKeys, Role};
    use zenview_proto::store::Store;
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::mpsc::{channel, Sender};
    use std::sync::{Arc, Mutex};
    use std::time::Instant;
    use winit::application::ApplicationHandler;
    use winit::dpi::{LogicalSize, PhysicalPosition};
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
        zenview-client settings                  Einstellungen anzeigen\n\
        zenview-client settings set <schlüssel> <wert>   Einstellung ändern (Flags überschreiben sie nur einmalig)\n\
        zenview-client settings reset            auf Standard zurücksetzen\n\n\
        Tastenkürzel im Stream-Fenster:\n\
          Strg+Alt+M  Maus fangen/lösen (Spielmodus, relative Mausbewegung)\n\
          Strg+Alt+F  Vollbild\n\
          Strg+Alt+Q  Verbindung trennen";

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
                connect_and_run(store, &target, st)
            }
            _ => {
                println!("{HELP}");
                Ok(())
            }
        }
    }

    fn connect_and_run(store: Store, target: &str, cfg: zenview_proto::settings::ClientSettings) -> Result<()> {
        // Ziel bestimmen: Name oder Adresse eines gekoppelten Hosts.
        let peer = store
            .find_by_name(target)
            .or_else(|| store.peers().iter().find(|p| p.addr.as_deref() == Some(target) || p.addr.as_deref().map(|a| a.split(':').next()) == Some(Some(target))))
            .ok_or_else(|| anyhow!("'{target}' ist nicht gekoppelt. Zuerst: zenview-client pair <host> <PIN>"))?
            .clone();
        let addr = net::resolve(peer.addr.as_deref().ok_or_else(|| anyhow!("keine Adresse gespeichert"))?)?;
        let host_pub = store.peer_key(&peer)?;
        let keys = store.keys()?;

        println!("Verbinde mit '{}' ({addr}) …", peer.name);
        let conn = net::connect(addr, &host_pub, &keys, ClientHello { name: store.name().to_string(), monitor: cfg.monitor, max_fps: cfg.fps, bitrate_kbps: cfg.bitrate_mbps * 1000, target_height: cfg.resolution_height })?;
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
        let mut app = App::new(conn, peer.name.clone(), proxy, cfg);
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
        window: Option<Window>,
        renderer: Option<Arc<Mutex<Renderer>>>,
        input: Option<Sender<InputEvent>>,
        stop: Arc<AtomicBool>,
        tx: Option<Arc<Mutex<zenview_proto::session::SecureSender>>>,
        stream: (u32, u32),
        stream_monitor: u8,
        win_size: (u32, u32),
        mods: ModifiersState,
        captured: bool,
        pressed: HashSet<(u16, bool)>,
        exit_reason: Option<String>,
    }

    impl App {
        fn new(conn: net::Connection, host_name: String, proxy: EventLoopProxy<UserEvent>, cfg: zenview_proto::settings::ClientSettings) -> App {
            let stream = (conn.welcome.stream.width, conn.welcome.stream.height);
            let stream_monitor = conn.welcome.stream.monitor;
            App {
                conn: Some(conn),
                host_name,
                proxy,
                cfg,
                window: None,
                renderer: None,
                input: None,
                stop: Arc::new(AtomicBool::new(false)),
                tx: None,
                stream,
                stream_monitor,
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
            self.stop.store(true, Ordering::SeqCst);
            if let Some(tx) = &self.tx {
                let mut t = tx.lock().unwrap();
                let _ = t.send(&ClientMsg::Bye);
                t.shutdown();
            }
            el.exit();
        }

        /// Startet ein neues Stream-Fenster für einen anderen Monitor desselben Hosts.
        fn switch_monitor(&self, n: u8) -> bool {
            let Ok(exe) = std::env::current_exe() else { return false };
            std::process::Command::new(exe).arg("connect").arg(&self.host_name).arg("--monitor").arg(n.to_string()).spawn().is_ok()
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

        fn normalized(&self, p: PhysicalPosition<f64>) -> (f32, f32) {
            let r = letterbox(self.stream, self.win_size);
            let (w, h) = ((r.right - r.left).max(1) as f64, (r.bottom - r.top).max(1) as f64);
            let x = ((p.x - r.left as f64) / w).clamp(0.0, 1.0);
            let y = ((p.y - r.top as f64) / h).clamp(0.0, 1.0);
            (x as f32, y as f32)
        }
    }

    impl ApplicationHandler<UserEvent> for App {
        fn resumed(&mut self, el: &ActiveEventLoop) {
            if self.window.is_some() {
                return;
            }
            let Some(conn) = self.conn.take() else { return };
            let (sw, sh) = self.stream;
            let lw = 1280.0f64;
            let attrs = Window::default_attributes()
                .with_title(format!("Zenview – {}", self.host_name))
                .with_inner_size(LogicalSize::new(lw, lw * sh as f64 / sw as f64));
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
            let crypto = MediaCrypto::new(&MediaKeys::derive(&conn.est.handshake_hash), Role::Client);
            let tx = conn.tx.clone();

            let (in_tx, in_rx) = channel::<InputEvent>();
            std::thread::spawn({
                let tx = tx.clone();
                move || net::input_thread(in_rx, tx)
            });
            std::thread::spawn({
                let (rtt, proxy) = (rtt.clone(), self.proxy.clone());
                let rx = conn.rx;
                move || net::control_thread(rx, rtt, start, proxy)
            });
            std::thread::spawn({
                let (tx, stop) = (tx.clone(), self.stop.clone());
                move || net::ping_thread(tx, start, stop)
            });
            std::thread::spawn({
                let (o, stop) = (in_tx.clone(), self.stop.clone());
                move || gamepad::run(o, stop)
            });
            std::thread::Builder::new()
                .name("video".into())
                .spawn({
                    let a = net::VideoArgs {
                        host: conn.host_addr,
                        crypto,
                        tx: tx.clone(),
                        renderer: renderer.clone(),
                        stream: self.stream,
                        stop: self.stop.clone(),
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
            if self.cfg.fullscreen {
                if let Some(w) = &self.window {
                    w.set_fullscreen(Some(Fullscreen::Borderless(None)));
                }
            }
            if self.cfg.capture_mouse_on_connect {
                self.set_capture(true);
            }
        }

        fn user_event(&mut self, el: &ActiveEventLoop, ev: UserEvent) {
            match ev {
                UserEvent::Title(t) => {
                    if let Some(w) = &self.window {
                        w.set_title(&t);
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
                        let handled = match code {
                            KeyCode::KeyM => {
                                let on = !self.captured;
                                self.set_capture(on);
                                true
                            }
                            KeyCode::KeyF => {
                                if let Some(w) = &self.window {
                                    let fs = if w.fullscreen().is_some() { None } else { Some(Fullscreen::Borderless(None)) };
                                    w.set_fullscreen(fs);
                                }
                                true
                            }
                            KeyCode::KeyQ => {
                                self.shutdown(el, None);
                                return;
                            }
                            // Strg+Alt+1…9: anderen Host-Monitor zeigen (öffnet ein neues Fenster, das alte schließt sich).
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
                                if n != self.stream_monitor && self.switch_monitor(n) {
                                    self.shutdown(el, None);
                                }
                                return;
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
