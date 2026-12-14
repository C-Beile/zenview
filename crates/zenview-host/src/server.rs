//! Host-Server: nimmt Verbindungen an (Koppeln/Sitzung), streamt einen Monitor.

use crate::banner::Banner;
use crate::gfx::{self, Acquired, Capture, CursorUpdate, ToNv12};
use crate::input::Injector;
use crate::nvenc::Encoder;
use anyhow::{anyhow, Result};
use zenview_proto::control::*;
use zenview_proto::framing::{read_preamble, Mode};
use zenview_proto::media::{MediaCrypto, KIND_HELLO, KIND_VIDEO};
use zenview_proto::pairing::{pair_responder, PeerInfo};
use zenview_proto::session::*;
use zenview_proto::store::Store;
use zenview_proto::video;
use std::net::{SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Direct3D11::{D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

pub struct Config {
    pub port: u16,
    pub parity_pct: u8,
    pub settings: zenview_proto::settings::HostSettings,
}

struct PairState {
    pin: String,
    expires: Instant,
    attempts_left: u8,
}

pub struct Server {
    store: Mutex<Store>,
    pairing: Mutex<Option<PairState>>,
    busy: AtomicBool,
    cfg: Config,
    udp: UdpSocket,
}

impl Server {
    pub fn new(store: Store, cfg: Config) -> Result<Arc<Server>> {
        let udp = {
            use socket2::{Domain, Protocol, Socket, Type};
            let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
            s.set_send_buffer_size(4 << 20).ok();
            s.set_recv_buffer_size(1 << 20).ok();
            s.bind(&SocketAddr::from(([0, 0, 0, 0], cfg.port)).into())?;
            UdpSocket::from(s)
        };
        Ok(Arc::new(Server { store: Mutex::new(store), pairing: Mutex::new(None), busy: AtomicBool::new(false), cfg, udp }))
    }

    /// Öffnet das Koppelfenster (2 Minuten, 3 Versuche) und gibt die PIN zurück.
    pub fn open_pairing(&self) -> String {
        let pin = zenview_proto::pairing::random_pin();
        *self.pairing.lock().unwrap() = Some(PairState { pin: pin.clone(), expires: Instant::now() + Duration::from_secs(120), attempts_left: 3 });
        pin
    }

    pub fn serve(self: Arc<Self>) -> Result<()> {
        let listener = TcpListener::bind(("0.0.0.0", self.cfg.port))?;
        log::info!("Warte auf Verbindungen (TCP+UDP {}) …", self.cfg.port);
        for conn in listener.incoming() {
            let Ok(stream) = conn else { continue };
            let me = self.clone();
            std::thread::spawn(move || {
                let peer = stream.peer_addr().map(|a| a.to_string()).unwrap_or_default();
                if let Err(e) = me.handle(stream) {
                    log::warn!("Verbindung von {peer} beendet: {e}");
                }
            });
        }
        Ok(())
    }

    fn handle(self: &Arc<Self>, mut stream: TcpStream) -> Result<()> {
        stream.set_read_timeout(Some(Duration::from_secs(10)))?;
        stream.set_nodelay(true)?;
        match read_preamble(&mut stream)? {
            Mode::Pair => self.handle_pair(stream),
            Mode::Session => self.handle_session(stream),
        }
    }

    fn handle_pair(&self, mut stream: TcpStream) -> Result<()> {
        let pin = {
            let mut g = self.pairing.lock().unwrap();
            match g.as_mut() {
                Some(p) if Instant::now() < p.expires && p.attempts_left > 0 => {
                    p.attempts_left -= 1;
                    p.pin.clone()
                }
                _ => return Err(anyhow!("Koppeln angefragt, aber kein Koppelfenster offen")),
            }
        };
        let (me_pub, me_name) = {
            let s = self.store.lock().unwrap();
            (s.keys()?.public, s.name().to_string())
        };
        let client = pair_responder(&mut stream, &pin, &PeerInfo { public: me_pub, name: me_name })?;
        self.store.lock().unwrap().add_peer(&client.name, &client.public, None)?;
        *self.pairing.lock().unwrap() = None; // PIN ist verbraucht
        log::info!("Gerät '{}' erfolgreich gekoppelt.", client.name);
        Ok(())
    }

    fn handle_session(self: &Arc<Self>, mut stream: TcpStream) -> Result<()> {
        if !self.cfg.settings.hosting_enabled {
            return Err(anyhow!("Hosting ist deaktiviert (Einstellung hosting_enabled)"));
        }
        let keys = self.store.lock().unwrap().keys()?;
        let est = handshake_responder(&mut stream, &keys, |p| self.store.lock().unwrap().is_paired(p))?;
        if self.busy.swap(true, Ordering::SeqCst) {
            return Err(anyhow!("bereits eine aktive Sitzung"));
        }
        let r = self.run_session(stream, est);
        self.busy.store(false, Ordering::SeqCst);
        r
    }

    fn run_session(self: &Arc<Self>, stream: TcpStream, est: Established) -> Result<()> {
        let (tx, mut rx) = split(stream, &est)?;
        let tx = Arc::new(Mutex::new(tx));
        rx.set_read_timeout(Some(Duration::from_secs(10)))?;
        let hello = match rx.recv::<ClientMsg>()? {
            ClientMsg::Hello(h) => h,
            _ => return Err(anyhow!("erwartete Hello")),
        };
        let peer_name = self.store.lock().unwrap().peers().iter().find(|p| hex_eq(&p.public, &est.peer_public)).map(|p| p.name.clone()).unwrap_or(hello.name.clone());
        log::info!("Sitzung mit '{peer_name}' (Monitor {}, {} fps, {} kbit/s)", hello.monitor, hello.max_fps, hello.bitrate_kbps);

        let monitors = gfx::enumerate_monitors()?;
        let mon = monitors.get(hello.monitor as usize).ok_or_else(|| anyhow!("Monitor {} existiert nicht", hello.monitor))?;
        let st = &self.cfg.settings;
        // Zielauflösung: nie hochskalieren, Seitenverhältnis bleibt, NV12 braucht gerade Maße.
        let (nw, nh) = (mon.width(), mon.height());
        let (w, h) = if hello.target_height >= 240 && hello.target_height < nh {
            let h = hello.target_height & !1;
            (((nw as u64 * h as u64 / nh as u64) as u32) & !1, h)
        } else {
            (nw & !1, nh & !1)
        };
        let fps = (hello.max_fps as u32).clamp(10, st.max_fps as u32);
        let bitrate = hello.bitrate_kbps.clamp(1_000, st.max_bitrate_mbps * 1000);

        let (dev, ctx) = gfx::create_device(&mon.adapter)?;
        let bgra = gfx::create_texture(&dev, mon.width(), mon.height(), DXGI_FORMAT_B8G8R8A8_UNORM, D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET)?;
        let conv = ToNv12::new(&dev, &ctx, &bgra, mon.width(), mon.height(), w, h)?;
        let encoder = Encoder::new(&dev, &conv.nv12, w, h, fps, bitrate)?;

        let welcome = Welcome {
            host_name: self.store.lock().unwrap().name().to_string(),
            monitors: monitors
                .iter()
                .map(|m| MonitorInfo { index: m.index, name: m.name.clone(), width: m.width(), height: m.height(), refresh_hz: m.refresh_hz })
                .collect(),
            stream: StreamInfo { monitor: mon.index, width: w, height: h, fps: fps as u8, bitrate_kbps: bitrate },
        };
        tx.lock().unwrap().send(&HostMsg::Welcome(welcome))?;

        let banner = Banner::show(format!("Zenview: „{peer_name}“ ist mit diesem PC verbunden"));
        let mut injector = Injector::new(mon.rect, st.allow_input, st.allow_gamepad);
        let crypto = Arc::new(MediaCrypto::new(&MediaKeys::derive(&est.handshake_hash), Role::Host));

        let stop = Arc::new(AtomicBool::new(false));
        let want_idr = Arc::new(AtomicBool::new(true));
        let client_addr: Arc<Mutex<Option<SocketAddr>>> = Arc::new(Mutex::new(None));

        // UDP-Hello-Empfang (lernt die Client-Adresse, NAT-freundlich)
        let udp_rx = {
            let sock = self.udp.try_clone()?;
            sock.set_read_timeout(Some(Duration::from_millis(200)))?;
            let (crypto, stop, addr, idr) = (crypto.clone(), stop.clone(), client_addr.clone(), want_idr.clone());
            std::thread::spawn(move || {
                let mut buf = [0u8; 2048];
                let mut last_seq = 0u64;
                while !stop.load(Ordering::Relaxed) {
                    let Ok((n, from)) = sock.recv_from(&mut buf) else { continue };
                    if let Ok((KIND_HELLO, seq, _)) = crypto.open(&buf[..n]) {
                        if seq > last_seq {
                            last_seq = seq;
                            let mut a = addr.lock().unwrap();
                            if *a != Some(from) {
                                log::info!("Client-UDP-Adresse: {from}");
                                *a = Some(from);
                                idr.store(true, Ordering::SeqCst);
                            }
                        }
                    }
                }
            })
        };

        // Video-Thread
        let video = {
            let ctx = VideoCtx {
                dev, ctx, bgra, conv, encoder,
                mon_index: mon.index, mon_size: (mon.width(), mon.height()),
                fps, parity: self.cfg.parity_pct,
                crypto: crypto.clone(), sock: self.udp.try_clone()?, addr: client_addr.clone(),
                stop: stop.clone(), want_idr: want_idr.clone(), tx: tx.clone(),
            };
            let mon = gfx::enumerate_monitors()?.swap_remove(mon.index as usize);
            std::thread::Builder::new().name("video".into()).spawn(move || {
                if let Err(e) = video_loop(ctx, mon) {
                    log::error!("Video-Thread beendet: {e:#}");
                }
            })?
        };

        // Steuerschleife
        rx.set_read_timeout(Some(Duration::from_millis(500)))?;
        let mut last_msg = Instant::now();
        let result: Result<()> = loop {
            if banner.disconnect_requested.load(Ordering::SeqCst) {
                let _ = tx.lock().unwrap().send(&HostMsg::Bye("Am Host getrennt".into()));
                break Ok(());
            }
            if video.is_finished() {
                let _ = tx.lock().unwrap().send(&HostMsg::Bye("Host-Videofehler (siehe Host-Log)".into()));
                break Err(anyhow!("Video-Thread ist beendet"));
            }
            match rx.recv::<ClientMsg>() {
                Ok(ClientMsg::Input(ev)) => {
                    last_msg = Instant::now();
                    injector.apply(&ev);
                }
                Ok(ClientMsg::RequestIdr) => {
                    last_msg = Instant::now();
                    want_idr.store(true, Ordering::SeqCst);
                }
                Ok(ClientMsg::Ping(t)) => {
                    last_msg = Instant::now();
                    tx.lock().unwrap().send(&HostMsg::Pong(t))?;
                }
                Ok(ClientMsg::Bye) => break Ok(()),
                Ok(ClientMsg::Hello(_)) => {}
                Err(zenview_proto::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                    if last_msg.elapsed() > Duration::from_secs(6) {
                        break Err(anyhow!("keine Nachricht vom Client seit 6 s"));
                    }
                }
                Err(e) => break Err(e.into()),
            }
        };

        stop.store(true, Ordering::SeqCst);
        tx.lock().unwrap().shutdown();
        let _ = video.join();
        let _ = udp_rx.join();
        injector.release_all();
        drop(banner);
        log::info!("Sitzung mit '{peer_name}' beendet.");
        result
    }
}

fn hex_eq(hex: &str, key: &[u8; 32]) -> bool {
    hex::decode(hex).map(|v| v == key).unwrap_or(false)
}

struct VideoCtx {
    dev: windows::Win32::Graphics::Direct3D11::ID3D11Device,
    ctx: windows::Win32::Graphics::Direct3D11::ID3D11DeviceContext,
    bgra: windows::Win32::Graphics::Direct3D11::ID3D11Texture2D,
    conv: ToNv12,
    encoder: Encoder,
    mon_index: u8,
    mon_size: (u32, u32),
    fps: u32,
    parity: u8,
    crypto: Arc<MediaCrypto>,
    sock: UdpSocket,
    addr: Arc<Mutex<Option<SocketAddr>>>,
    stop: Arc<AtomicBool>,
    want_idr: Arc<AtomicBool>,
    tx: Arc<Mutex<SecureSender>>,
}
unsafe impl Send for VideoCtx {}

fn video_loop(mut v: VideoCtx, mon: gfx::Monitor) -> Result<()> {
    let mut capture: Option<Capture> = None;
    let interval = Duration::from_micros(1_000_000 / v.fps as u64);
    let mut next_slot = Instant::now();
    let mut dirty = false;
    let mut captured_at = Instant::now();
    let seq = AtomicU64::new(1);
    let mut frame_id = 0u32;
    let mut have_any = false;
    let mut last_res_check = Instant::now();

    // Statistik
    let mut stat_t = Instant::now();
    let (mut stat_frames, mut stat_bytes, mut stat_enc_us) = (0u32, 0usize, 0u128);

    while !v.stop.load(Ordering::Relaxed) {
        // Duplication (neu) aufbauen, falls nötig.
        if capture.is_none() {
            match Capture::new(&mon, &v.dev) {
                Ok(c) => capture = Some(c),
                Err(e) => {
                    log::debug!("Capture noch nicht möglich: {e:#}");
                    std::thread::sleep(Duration::from_millis(250));
                    continue;
                }
            }
        }
        // Auflösung geändert? → Sitzung beenden (Etappe 1 unterstützt keinen Wechsel mitten im Stream).
        if last_res_check.elapsed() >= Duration::from_secs(1) {
            last_res_check = Instant::now();
            if let Ok(cur) = gfx::enumerate_monitors() {
              if let Some(m) = cur.get(v.mon_index as usize) {
                if (m.width(), m.height()) != v.mon_size {
                    let _ = v.tx.lock().unwrap().send(&HostMsg::Bye("Auflösung am Host wurde geändert – bitte neu verbinden".into()));
                    return Err(anyhow!("Auflösung geändert"));
                }
              }
            }
        }

        let mut cu = CursorUpdate::default();
        let cap = capture.as_mut().unwrap();
        match cap.acquire(4, &v.bgra, &v.ctx, &mut cu) {
            Acquired::Frame => {
                dirty = true;
                captured_at = Instant::now();
            }
            Acquired::Lost => {
                capture = None;
                continue;
            }
            Acquired::CursorOnly | Acquired::Timeout => {}
        }
        if let Some(s) = cu.shape {
            let _ = v.tx.lock().unwrap().send(&HostMsg::CursorShape(s));
        }
        if let Some(vis) = cu.visible {
            let _ = v.tx.lock().unwrap().send(&HostMsg::CursorVisible(vis));
        }
        if dirty {
            have_any = true;
        }

        let force = v.want_idr.load(Ordering::SeqCst);
        let now = Instant::now();
        let client = *v.addr.lock().unwrap();
        let Some(client) = client else {
            continue; // noch kein Client-UDP-Hello → nichts senden
        };
        if !((dirty || force) && have_any && now >= next_slot) {
            continue;
        }
        if force {
            v.want_idr.store(false, Ordering::SeqCst);
            if !dirty {
                captured_at = now; // statisches Bild neu senden
            }
        }

        let t0 = Instant::now();
        v.conv.convert()?;
        let enc = v.encoder.encode(force)?;
        let enc_us = t0.elapsed().as_micros();
        dirty = false;
        next_slot = (next_slot + interval).max(now);

        let host_us = captured_at.elapsed().as_micros().min(u32::MAX as u128) as u32;
        frame_id = frame_id.wrapping_add(1);
        let flags = if enc.keyframe { video::FLAG_KEY } else { 0 };
        let shards = video::packetize(frame_id, &enc.data, flags, v.mon_index, host_us, v.parity);
        for s in &shards {
            let pkt = v.crypto.seal(KIND_VIDEO, seq.fetch_add(1, Ordering::Relaxed), s);
            let _ = v.sock.send_to(&pkt, client);
        }

        stat_frames += 1;
        stat_bytes += enc.data.len();
        stat_enc_us += enc_us;
        if stat_t.elapsed() >= Duration::from_secs(2) {
            let secs = stat_t.elapsed().as_secs_f64();
            log::info!(
                "Host: {:.0} fps, {:.1} Mbit/s, Capture→Senden {:.1} ms (davon Konvertierung+NVENC {:.1} ms)",
                stat_frames as f64 / secs,
                stat_bytes as f64 * 8.0 / secs / 1e6,
                host_us as f64 / 1000.0,
                stat_enc_us as f64 / stat_frames.max(1) as f64 / 1000.0
            );
            stat_t = Instant::now();
            stat_frames = 0;
            stat_bytes = 0;
            stat_enc_us = 0;
        }
    }
    Ok(())
}
