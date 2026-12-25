//! Host-Server: nimmt Verbindungen an (Koppeln/Sitzung), streamt einen Monitor.

use crate::camhub::{self, CamHub, CamLease};
use crate::platform::{self, Awake, Banner, Injector, VideoSource};
use crate::{CursorUpdate, VideoParams};
use anyhow::{anyhow, Context, Result};
use std::net::{SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zenview_proto::access::AccessController;
use zenview_proto::audio::{self, JitterBuffer, Packetizer, FEATURE_AUDIO, FEATURE_CAM, FEATURE_CLIP, FEATURE_HOST_INFO, FEATURE_MIC, FEATURE_RESTART, FEATURE_VDISPLAY};
use zenview_proto::clipboard::ClipSync;
use zenview_proto::control::*;
use zenview_proto::hostnet::{self, Accepted, Admitted};
use zenview_proto::media::{MediaCrypto, KIND_AUDIO, KIND_CAM, KIND_HELLO, KIND_MIC, KIND_VIDEO};
use zenview_proto::session::*;
use zenview_proto::settings::HostSettings;
use zenview_proto::video;

struct Prepared {
    monitors: Vec<MonitorInfo>,
    idx: usize,
    params: VideoParams,
    source: VideoSource,
}

pub struct Config {
    pub port: u16,
    /// Überschreibt die Einstellung `fec_percent` (Kommandozeile).
    pub parity_override: Option<u8>,
    pub settings: HostSettings,
    /// Liefert die eigene Adresse im Zenview-Netz, sobald bekannt (geht an gekoppelte Clients).
    pub link_addr: Option<LinkAddr>,
}

pub type LinkAddr = Arc<dyn Fn() -> Option<String> + Send + Sync>;

/// Pro Sitzung am gemeinsamen UDP-Socket: wer sind wir, wohin senden wir, was wurde angefordert.
struct UdpSession {
    crypto: Arc<MediaCrypto>,
    addr: Mutex<Option<SocketAddr>>,
    want_idr: AtomicBool,
    last_seq: AtomicU64,
    /// Ziel für das Mikrofon des Clients (nur gesetzt, wenn der Host es annimmt).
    mic: Mutex<Option<Arc<Mutex<JitterBuffer>>>>,
    /// Kamerabilder des Clients (nur gesetzt, wenn die Kamera ausgehandelt wurde).
    cam: Mutex<Option<CamRx>>,
}

/// Zusammensetzen der Kamera-JPEGs aus den Shards + Zugang zur virtuellen Kamera.
struct CamRx {
    re: video::Reassembler,
    lease: CamLease,
    last_expire: Instant,
}

/// Räumt beim Verlassen von `run_session` immer auf (auch bei Fehlern): UDP-Zuordnung und Host-Leiste.
struct SessionCleanup {
    srv: Arc<Server>,
    usess: Arc<UdpSession>,
}

impl Drop for SessionCleanup {
    fn drop(&mut self) {
        self.srv.udp_sessions.lock().unwrap().retain(|x| !Arc::ptr_eq(x, &self.usess));
        self.srv.banner_release();
    }
}

pub struct Server {
    access: Arc<AccessController>,
    cfg: Config,
    udp: UdpSocket,
    /// Alle laufenden Sitzungen (mehrere Fenster) – der Verteiler ordnet eingehende Pakete per Session-ID zu.
    udp_sessions: Mutex<Vec<Arc<UdpSession>>>,
    /// Geteilte Host-Leiste: eine für alle Fenster, solange mindestens eines offen ist.
    banner: Mutex<(usize, Option<Arc<Banner>>)>,
    /// Die virtuelle Kamera („Zenview Kamera“), geteilt von allen Sitzungen.
    cam: Arc<CamHub>,
}

impl Server {
    pub fn new(access: Arc<AccessController>, cfg: Config) -> Result<Arc<Server>> {
        let udp = {
            use socket2::{Domain, Protocol, Socket, Type};
            let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
            s.set_send_buffer_size(4 << 20).ok();
            s.set_recv_buffer_size(1 << 20).ok();
            s.bind(&SocketAddr::from(([0, 0, 0, 0], cfg.port)).into())?;
            UdpSocket::from(s)
        };
        access.set_hosting_enabled(cfg.settings.hosting_enabled);
        Ok(Arc::new(Server { access, cfg, udp, udp_sessions: Mutex::new(Vec::new()), banner: Mutex::new((0, None)), cam: Arc::new(CamHub::default()) }))
    }

    /// Ein Empfangs-Thread für alle Sitzungen: liest Pakete vom gemeinsamen UDP-Socket und ordnet sie über die
    /// Session-ID (Bytes 1..5) der richtigen Sitzung zu. So stören sich mehrere Fenster nicht.
    fn spawn_udp_dispatcher(self: &Arc<Self>) -> Result<()> {
        let sock = self.udp.try_clone()?;
        sock.set_read_timeout(Some(Duration::from_millis(500)))?;
        let me = self.clone();
        std::thread::Builder::new().name("udp-dispatch".into()).spawn(move || {
            let mut buf = [0u8; 2048];
            loop {
                let Ok((n, from)) = sock.recv_from(&mut buf) else { continue };
                if n < zenview_proto::media::HEADER + zenview_proto::media::TAG {
                    continue;
                }
                let sid = u32::from_be_bytes(buf[1..5].try_into().unwrap());
                let sess = me.udp_sessions.lock().unwrap().iter().find(|s| s.crypto.session_id == sid).cloned();
                let Some(sess) = sess else { continue };
                match sess.crypto.open(&buf[..n]) {
                    Ok((KIND_HELLO, seq, _)) => {
                        if seq > sess.last_seq.load(Ordering::Relaxed) {
                            sess.last_seq.store(seq, Ordering::Relaxed);
                            let mut a = sess.addr.lock().unwrap();
                            if *a != Some(from) {
                                log::info!("Client-UDP-Adresse: {from}");
                                *a = Some(from);
                                sess.want_idr.store(true, Ordering::SeqCst);
                            }
                        }
                    }
                    Ok((KIND_MIC, seq, pt)) => {
                        let sink = sess.mic.lock().unwrap().clone();
                        if let (Some(sink), Some(samples)) = (sink, audio::bytes_to_samples(&pt)) {
                            sink.lock().unwrap().push(seq.saturating_sub(audio::SEQ_BASE), &samples);
                        }
                    }
                    Ok((KIND_CAM, _seq, pt)) => {
                        let mut g = sess.cam.lock().unwrap();
                        if let Some(c) = g.as_mut() {
                            let now = Instant::now();
                            if let Ok(Some(frame)) = c.re.push(&pt, now) {
                                c.lease.push(frame.data);
                            }
                            if c.last_expire.elapsed() > Duration::from_millis(500) {
                                c.last_expire = now;
                                c.re.expire(now, Duration::from_millis(400));
                            }
                        }
                    }
                    _ => {}
                }
            }
        })?;
        Ok(())
    }

    fn banner_acquire(&self, who: String) -> Arc<Banner> {
        let mut b = self.banner.lock().unwrap();
        b.0 += 1;
        if let Some(x) = &b.1 {
            return x.clone();
        }
        let n = Arc::new(Banner::show(who));
        b.1 = Some(n.clone());
        n
    }

    fn banner_release(&self) {
        let mut b = self.banner.lock().unwrap();
        b.0 = b.0.saturating_sub(1);
        if b.0 == 0 {
            b.1 = None; // letzte Referenz → Leiste verschwindet
        }
    }

    pub fn serve(self: Arc<Self>) -> Result<()> {
        self.spawn_udp_dispatcher()?;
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

    fn handle(self: &Arc<Self>, stream: TcpStream) -> Result<()> {
        match hostnet::accept(stream, &self.access)? {
            Accepted::Paired(name) => {
                log::info!("Gerät '{name}' erfolgreich gekoppelt.");
                Ok(())
            }
            Accepted::Session(stream, est) => self.run_session(stream, est),
        }
    }

    /// Aktuelle Einstellungen: Änderungen in der Oberfläche gelten ab der nächsten Verbindung, ohne Neustart.
    fn settings(&self) -> HostSettings {
        HostSettings::load().unwrap_or_else(|_| self.cfg.settings.clone())
    }

    fn prepare(&self, hello: &ClientHello, st: &HostSettings) -> Result<Prepared> {
        log::info!("Schritt: Monitore ermitteln");
        let monitors = platform::monitors().context("Monitore konnten nicht ermittelt werden")?;
        if monitors.is_empty() {
            return Err(anyhow!("Es wurde kein Monitor gefunden"));
        }
        let idx = hello.monitor as usize;
        let mon = monitors.get(idx).ok_or_else(|| anyhow!("Monitor {} existiert nicht (vorhanden: {})", idx + 1, monitors.len()))?;
        log::info!("Monitor {idx}: {} {}x{} @ {} Hz", mon.name, mon.width, mon.height, mon.refresh_hz);
        let (width, height) = target_size(platform::capture_size(mon), hello.target_height);
        let params = VideoParams { width, height, fps: (hello.max_fps as u32).clamp(10, st.max_fps as u32), bitrate_kbps: hello.bitrate_kbps.clamp(1_000, st.max_bitrate_mbps * 1000) };
        let source = VideoSource::open(mon, params)?;
        log::info!("Aufbau fertig");
        Ok(Prepared { monitors, idx, params, source })
    }

    fn run_session(self: &Arc<Self>, stream: TcpStream, est: Established) -> Result<()> {
        let (tx, mut rx) = split(stream, &est)?;
        let tx = Arc::new(Mutex::new(tx));
        rx.set_read_timeout(Some(Duration::from_secs(10)))?;

        // Zugriffsprüfung (ggf. mit Rückfrage am Host) und Sitzungsplatz.
        let Admitted { hello, auth, guard } = {
            let mut t = tx.lock().unwrap();
            hostnet::admit(&self.access, &mut t, &mut rx, &est)?
        };
        let peer_name = format!("{} ({})", auth.friend, auth.device);
        log::info!("Sitzung mit '{peer_name}' (Monitor {}, {} fps, {} kbit/s)", hello.monitor, hello.max_fps, hello.bitrate_kbps);

        // Aufbau von Capture/Konverter/Encoder. Schlägt ein Schritt fehl, erfährt der Client den Grund
        // (statt nur „keine Antwort“), und der Host protokolliert ihn.
        let settings = self.settings();
        let st = &settings;
        // Schlafenden Bildschirm wecken und wach halten, solange jemand verbunden ist.
        let _awake = Awake::new(true);
        let Prepared { monitors, idx, params, source } = match self.prepare(&hello, st) {
            Ok(p) => p,
            Err(e) => {
                let msg = format!("{e:#}");
                self.access.event(format!("Sitzung mit {peer_name} konnte nicht starten: {msg}"));
                let _ = tx.lock().unwrap().send(&HostMsg::Bye(format!("Host-Fehler: {msg}")));
                return Err(e);
            }
        };
        let mon = &monitors[idx];
        let VideoParams { width: w, height: h, fps, bitrate_kbps: bitrate } = params;

        // Ton / Mikrofon: nur, was der Client wünscht UND der Host erlaubt (und technisch möglich ist).
        let mut feats = 0u32;
        let mut notes: Vec<String> = platform::control_note().into_iter().collect();
        if hello.features & FEATURE_AUDIO != 0 {
            if st.allow_audio {
                feats |= FEATURE_AUDIO;
            } else {
                notes.push("Ton ist am Host ausgeschaltet".into());
            }
        }
        let mut mic_dev: Option<String> = None;
        if hello.features & FEATURE_MIC != 0 {
            if !st.allow_mic {
                notes.push("Mikrofon ist am Host ausgeschaltet".into());
            } else {
                let outs = zenview_audio::list_devices(zenview_audio::Flow::Render);
                let dev = if st.mic_output.is_empty() { zenview_audio::pick_virtual_cable(&outs).cloned() } else { outs.iter().find(|n| n.to_lowercase().contains(&st.mic_output.to_lowercase())).cloned() };
                match dev {
                    Some(d) => {
                        feats |= FEATURE_MIC;
                        mic_dev = Some(d);
                    }
                    None => notes.push("Am Host fehlt ein virtuelles Audiokabel, das als Mikrofon dient".into()),
                }
            }
        }
        let mut cam_lease: Option<CamLease> = None;
        if hello.features & FEATURE_CAM != 0 {
            if !st.allow_camera {
                notes.push("Kamera ist am Host ausgeschaltet".into());
            } else {
                match camhub::availability().and_then(|()| self.cam.acquire()) {
                    Ok(lease) => {
                        feats |= FEATURE_CAM;
                        cam_lease = Some(lease);
                    }
                    Err(why) => notes.push(why),
                }
            }
        }
        match crate::vdisplay::offered(&st.vdisplay) {
            Ok(()) => feats |= FEATURE_VDISPLAY,
            // Nur erwähnen, wenn der Host es eingeschaltet hat, aber etwas fehlt – "aus" ist eine bewusste Wahl.
            Err(why) if st.vdisplay != "aus" && !why.is_empty() => notes.push(why),
            Err(_) => {}
        }
        if hello.features & FEATURE_CLIP != 0 && st.allow_clipboard {
            feats |= FEATURE_CLIP;
        }
        let can_restart = hello.features & FEATURE_RESTART != 0;
        let welcome = Welcome {
            host_name: self.access.host_name(),
            monitors: monitors.clone(),
            stream: StreamInfo { monitor: mon.index, width: w, height: h, fps: fps as u8, bitrate_kbps: bitrate },
            features: feats,
            note: notes.join("; "),
        };
        log::info!("Schritt: Welcome senden ({w}x{h} @ {fps} fps, {bitrate} kbit/s)");
        tx.lock().unwrap().send(&HostMsg::Welcome(welcome))?;
        if hello.features & FEATURE_HOST_INFO != 0 {
            let link_addr = self.cfg.link_addr.as_ref().and_then(|f| f()).unwrap_or_default();
            tx.lock().unwrap().send(&HostMsg::HostInfo { os: zenview_proto::discover::os_name().into(), link_addr })?;
        }

        let banner = self.banner_acquire(peer_name.clone());
        let mut injector = Injector::new(mon, st.allow_input && auth.allow_input, st.allow_gamepad && auth.allow_gamepad);
        let crypto = Arc::new(MediaCrypto::new(&MediaKeys::derive(&est.handshake_hash), Role::Host));

        let stop = Arc::new(AtomicBool::new(false));
        // Bricht der Aufbau irgendwo per `?` ab, müssen Ton-/Video-Threads trotzdem enden.
        struct StopOnDrop(Arc<AtomicBool>);
        impl Drop for StopOnDrop {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let _stop_guard = StopOnDrop(stop.clone());
        let usess = Arc::new(UdpSession { crypto: crypto.clone(), addr: Mutex::new(None), want_idr: AtomicBool::new(true), last_seq: AtomicU64::new(0), mic: Mutex::new(None), cam: Mutex::new(None) });
        self.udp_sessions.lock().unwrap().push(usess.clone());
        let _cleanup = SessionCleanup { srv: self.clone(), usess: usess.clone() };

        // Kamera: die virtuelle „Zenview Kamera“ existiert, solange diese Sitzung läuft (Bilder kommen erst, wenn der Client sie einschaltet)
        if let Some(lease) = cam_lease {
            self.access.event(format!("Kamera von {peer_name} steht als „Zenview Kamera“ bereit"));
            *usess.cam.lock().unwrap() = Some(CamRx { re: video::Reassembler::new(), lease, last_expire: Instant::now() });
        }

        // Ton-Threads
        let mut audio_threads: Vec<std::thread::JoinHandle<()>> = Vec::new();
        if feats & FEATURE_AUDIO != 0 {
            let (stop, usess, crypto) = (stop.clone(), usess.clone(), crypto.clone());
            let sock = self.udp.try_clone()?;
            audio_threads.push(std::thread::Builder::new().name("audio-out".into()).spawn(move || {
                let mut pk = Packetizer::default();
                let mut seq = audio::SEQ_BASE;
                let res = zenview_audio::capture(true, "", &|| stop.load(Ordering::Relaxed), &mut |samples| {
                    for p in pk.push(samples) {
                        seq += 1;
                        let to = *usess.addr.lock().unwrap();
                        if let Some(to) = to {
                            let _ = sock.send_to(&crypto.seal(KIND_AUDIO, seq, &p), to);
                        }
                    }
                });
                if let Err(e) = res {
                    log::warn!("Ton-Übertragung beendet: {e:#}");
                }
            })?);
        }
        if let Some(dev) = mic_dev {
            let jitter = Arc::new(Mutex::new(JitterBuffer::new(30, 120)));
            *usess.mic.lock().unwrap() = Some(jitter.clone());
            self.access.event(format!("Mikrofon von {peer_name} wird auf '{dev}' ausgegeben"));
            let stop = stop.clone();
            audio_threads.push(std::thread::Builder::new().name("mic-in".into()).spawn(move || {
                let vol = std::sync::atomic::AtomicU8::new(100);
                if let Err(e) = zenview_audio::render(&dev, true, &|| stop.load(Ordering::Relaxed), &jitter, &vol) {
                    log::warn!("Mikrofon-Ausgabe beendet: {e:#}");
                }
            })?);
        }

        // Mauszeiger-Position an den Client melden (für den nahtlosen Wechsel zwischen Monitor-Fenstern)
        {
            let (stop, tx) = (stop.clone(), tx.clone());
            audio_threads.push(std::thread::Builder::new().name("cursor-pos".into()).spawn(move || {
                let mut last = (i32::MIN, i32::MIN);
                while !stop.load(Ordering::Relaxed) {
                    if let Some(p) = platform::cursor_pos() {
                        if p != last {
                            last = p;
                            if tx.lock().unwrap().send(&HostMsg::CursorPos { x: p.0, y: p.1 }).is_err() {
                                break;
                            }
                        }
                    }
                    std::thread::sleep(Duration::from_millis(33));
                }
            })?);
        }

        // Zwischenablage: Änderungen am Host an den Client schicken (Empfang in der Steuerschleife)
        let clip = Arc::new(Mutex::new(ClipSync::default()));
        if feats & FEATURE_CLIP != 0 {
            let (stop, tx, clip) = (stop.clone(), tx.clone(), clip.clone());
            audio_threads.push(std::thread::Builder::new().name("clipboard".into()).spawn(move || {
                zenview_clip::watch(&clip, &|| stop.load(Ordering::Relaxed), &|| true, &mut |p| tx.lock().unwrap().send(&HostMsg::Clip(p)).is_ok());
            })?);
        }

        // Video-Thread
        let video = {
            let ctx = VideoCtx {
                source, mon: mon.clone(), parity: self.cfg.parity_override.unwrap_or(st.fec_percent),
                crypto: crypto.clone(), sock: self.udp.try_clone()?, usess: usess.clone(),
                stop: stop.clone(), tx: tx.clone(), can_restart,
            };
            std::thread::Builder::new().name("video".into()).spawn(move || {
                if let Err(e) = video_loop(ctx) {
                    log::error!("Video-Thread beendet: {e:#}");
                }
            })?
        };

        // Steuerschleife
        rx.set_read_timeout(Some(Duration::from_millis(500)))?;
        let mut last_msg = Instant::now();
        let started = Instant::now();
        let mut was_blocked = false;
        let result: Result<()> = loop {
            // „Eingaben sperren“ in der Leiste: gedrückte Tasten/Tasten sofort loslassen, danach alles ignorieren.
            let blocked = banner.input_blocked();
            if blocked != was_blocked {
                was_blocked = blocked;
                if blocked {
                    injector.release_all();
                }
                injector.set_blocked(blocked);
                log::info!("Eingaben des Gastes {}", if blocked { "gesperrt (Host)" } else { "wieder freigegeben" });
            }
            if guard.kicked.load(Ordering::SeqCst) || banner.disconnect_requested.load(Ordering::SeqCst) {
                let _ = tx.lock().unwrap().send(&HostMsg::Bye("Vom Host getrennt".into()));
                break Ok(());
            }
            if video.is_finished() {
                // Lief schon eine Weile (Treiber neu gestartet, Bildschirm abgezogen …)? Dann hilft meist ein neuer Aufbau.
                // Scheitert es gleich zu Beginn, würde das nur endlos wiederholt.
                let why = "Bildübertragung am Host abgebrochen (siehe dessen Protokoll)".to_string();
                let msg = if can_restart && started.elapsed() > Duration::from_secs(10) { HostMsg::Restart(why) } else { HostMsg::Bye(why) };
                let _ = tx.lock().unwrap().send(&msg);
                break Err(anyhow!("Video-Thread ist beendet"));
            }
            match rx.recv::<ClientMsg>() {
                Ok(ClientMsg::Input(ev)) => {
                    last_msg = Instant::now();
                    injector.apply(&ev);
                }
                Ok(ClientMsg::RequestIdr) => {
                    last_msg = Instant::now();
                    usess.want_idr.store(true, Ordering::SeqCst);
                }
                Ok(ClientMsg::Ping(t)) => {
                    last_msg = Instant::now();
                    tx.lock().unwrap().send(&HostMsg::Pong(t))?;
                }
                Ok(ClientMsg::VdisplayAdd { width, height, hz }) => {
                    last_msg = Instant::now();
                    if feats & FEATURE_VDISPLAY != 0 {
                        crate::vdisplay::spawn(st.vdisplay.clone(), peer_name.clone(), crate::vdisplay::Req::Add(zenview_vdd::Mode { width, height, hz }), self.access.clone(), tx.clone());
                    } else {
                        tx.lock().unwrap().send(&HostMsg::VdisplayResult { ok: false, note: "Der Host bietet keine virtuellen Monitore an".into() })?;
                    }
                }
                Ok(ClientMsg::VdisplayRemove) => {
                    last_msg = Instant::now();
                    if feats & FEATURE_VDISPLAY != 0 {
                        crate::vdisplay::spawn(st.vdisplay.clone(), peer_name.clone(), crate::vdisplay::Req::Remove, self.access.clone(), tx.clone());
                    } else {
                        tx.lock().unwrap().send(&HostMsg::VdisplayResult { ok: false, note: "Der Host bietet keine virtuellen Monitore an".into() })?;
                    }
                }
                Ok(ClientMsg::Clip(p)) => {
                    last_msg = Instant::now();
                    if feats & FEATURE_CLIP != 0 {
                        let text = clip.lock().unwrap().remote(p);
                        if let Some(t) = text {
                            zenview_clip::set_text(&t);
                        }
                    }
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
        for t in audio_threads {
            let _ = t.join();
        }
        injector.release_all();
        drop(banner);
        drop(guard);
        log::info!("Sitzung mit '{peer_name}' beendet.");
        result
    }
}

/// Zielauflösung: nie hochskalieren, Seitenverhältnis bleibt, NV12 braucht gerade Maße.
fn target_size((nw, nh): (u32, u32), want_h: u32) -> (u32, u32) {
    if want_h >= 240 && want_h < nh {
        let h = want_h & !1;
        (((nw as u64 * h as u64 / nh as u64) as u32) & !1, h)
    } else {
        (nw & !1, nh & !1)
    }
}

/// Eine Steuernachricht fasst 65 kB; übergroße Zeiger (Bedienungshilfen, 4K) werden verkleinert statt verworfen.
fn fit_cursor(mut c: CursorShape) -> CursorShape {
    while c.width * c.height * 4 > 60_000 {
        let (w, h) = (c.width / 2, c.height / 2);
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let i = ((y * 2 * c.width + x * 2) * 4) as usize;
                out.extend_from_slice(&c.bgra[i..i + 4]);
            }
        }
        c = CursorShape { width: w, height: h, hot_x: c.hot_x / 2, hot_y: c.hot_y / 2, bgra: out };
    }
    c
}

struct VideoCtx {
    source: VideoSource,
    mon: MonitorInfo,
    parity: u8,
    crypto: Arc<MediaCrypto>,
    sock: UdpSocket,
    usess: Arc<UdpSession>,
    stop: Arc<AtomicBool>,
    tx: Arc<Mutex<SecureSender>>,
    can_restart: bool,
}

fn video_loop(mut v: VideoCtx) -> Result<()> {
    let mut seq = 0u64;
    let mut frame_id = 0u32;
    let mut last_res_check = Instant::now();

    // Statistik
    let mut stat_t = Instant::now();
    let (mut stat_frames, mut stat_bytes, mut stat_enc_us) = (0u32, 0usize, 0u64);

    while !v.stop.load(Ordering::Relaxed) {
        // Auflösung geändert? → Stream neu aufbauen (der Client verbindet sich selbst neu).
        if last_res_check.elapsed() >= Duration::from_secs(1) {
            last_res_check = Instant::now();
            if let Some(m) = platform::monitors().ok().and_then(|l| l.into_iter().find(|m| m.index == v.mon.index)) {
                if (m.width, m.height) != (v.mon.width, v.mon.height) {
                    let msg = if v.can_restart { HostMsg::Restart("Auflösung am Host geändert".into()) } else { HostMsg::Bye("Auflösung am Host wurde geändert – bitte neu verbinden".into()) };
                    let _ = v.tx.lock().unwrap().send(&msg);
                    std::thread::sleep(Duration::from_millis(300)); // dem Client Zeit geben, die Nachricht zu lesen
                    return Err(anyhow!("Auflösung geändert"));
                }
            }
        }

        let mut cu = CursorUpdate::default();
        let force = v.usess.want_idr.load(Ordering::SeqCst);
        let client = *v.usess.addr.lock().unwrap();
        // Vor dem Codieren zurücksetzen: eine Anforderung, die währenddessen eintrifft, darf nicht verloren gehen.
        if force && client.is_some() {
            v.usess.want_idr.store(false, Ordering::SeqCst);
        }
        let enc = v.source.poll(client.is_some(), force, &mut cu)?;
        if let Some(s) = cu.shape {
            let _ = v.tx.lock().unwrap().send(&HostMsg::CursorShape(fit_cursor(s)));
        }
        if let Some(vis) = cu.visible {
            let _ = v.tx.lock().unwrap().send(&HostMsg::CursorVisible(vis));
        }
        let (Some(enc), Some(client)) = (enc, client) else {
            if force {
                v.usess.want_idr.store(true, Ordering::SeqCst); // noch nicht erledigt
            }
            continue;
        };

        let host_us = enc.captured_at.elapsed().as_micros().min(u32::MAX as u128) as u32;
        frame_id = frame_id.wrapping_add(1);
        let flags = if enc.keyframe { video::FLAG_KEY } else { 0 };
        for s in &video::packetize(frame_id, &enc.data, flags, v.mon.index, host_us, v.parity) {
            seq += 1;
            let _ = v.sock.send_to(&v.crypto.seal(KIND_VIDEO, seq, s), client);
        }

        stat_frames += 1;
        stat_bytes += enc.data.len();
        stat_enc_us += enc.encode_us as u64;
        if stat_t.elapsed() >= Duration::from_secs(5) {
            let secs = stat_t.elapsed().as_secs_f64();
            log::info!(
                "Host: {:.0} fps, {:.1} Mbit/s, Aufnahme→Senden {:.1} ms (davon Codieren {:.1} ms)",
                stat_frames as f64 / secs,
                stat_bytes as f64 * 8.0 / secs / 1e6,
                host_us as f64 / 1000.0,
                stat_enc_us as f64 / stat_frames.max(1) as f64 / 1000.0
            );
            stat_t = Instant::now();
            (stat_frames, stat_bytes, stat_enc_us) = (0, 0, 0);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_size_never_upscales_and_is_even() {
        assert_eq!(target_size((1920, 1080), 0), (1920, 1080));
        assert_eq!(target_size((1920, 1080), 720), (1280, 720));
        assert_eq!(target_size((1920, 1080), 2160), (1920, 1080));
        assert_eq!(target_size((3024, 1965), 1080), (1662, 1080));
        assert_eq!(target_size((1367, 769), 0), (1366, 768));
    }

    #[test]
    fn huge_cursor_fits_into_one_message() {
        let c = fit_cursor(CursorShape { width: 256, height: 256, hot_x: 100, hot_y: 20, bgra: vec![9; 256 * 256 * 4] });
        assert_eq!((c.width, c.height, c.hot_x, c.hot_y, c.bgra.len()), (64, 64, 25, 5, 64 * 64 * 4));
        let small = fit_cursor(CursorShape { width: 32, height: 32, hot_x: 1, hot_y: 2, bgra: vec![9; 4096] });
        assert_eq!((small.width, small.hot_x), (32, 1));
    }
}
