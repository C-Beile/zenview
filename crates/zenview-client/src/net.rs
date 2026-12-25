//! Client-Netzwerk: Koppeln, Sitzungsaufbau, Steuerkanal, UDP-Video-Empfang.

use crate::state::{peak_level, Shared, Stats};
use crate::sys::{Sink, VideoOut};
use crate::UserEvent;
use anyhow::Result;
use zenview_proto::control::*;
use zenview_proto::audio::{self, JitterBuffer, Packetizer};
use zenview_proto::media::{MediaCrypto, KIND_AUDIO, KIND_HELLO, KIND_MIC, KIND_VIDEO};
use zenview_proto::session::*;
use zenview_proto::video::{Reassembler, FLAG_KEY};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use winit::event_loop::EventLoopProxy;

pub use zenview_proto::clientnet::{connect, pair, resolve, Connection};

pub fn control_thread(mut rx: SecureReceiver, rtt_us: Arc<AtomicU64>, start: Instant, proxy: EventLoopProxy<UserEvent>, shared: Arc<Shared>) {
    shared.mark_host();
    loop {
        let msg = rx.recv::<HostMsg>();
        shared.mark_host();
        match msg {
            Ok(HostMsg::Pong(t)) => {
                let now = start.elapsed().as_micros() as u64;
                rtt_us.store(now.saturating_sub(t), Ordering::Relaxed);
            }
            Ok(HostMsg::CursorShape(c)) => {
                let _ = proxy.send_event(UserEvent::Cursor(c));
            }
            Ok(HostMsg::CursorVisible(v)) => {
                let _ = proxy.send_event(UserEvent::CursorVisible(v));
            }
            Ok(HostMsg::Bye(r)) => {
                let _ = proxy.send_event(UserEvent::Quit(format!("Host hat die Verbindung beendet: {r}")));
                return;
            }
            Ok(HostMsg::CursorPos { x, y }) => {
                *shared.host_cursor.lock().unwrap() = Some((x, y));
                let _ = proxy.send_event(UserEvent::HostCursor);
            }
            Ok(HostMsg::Monitors(m)) => {
                zenview_proto::monitors::save(&shared.host_name, &m);
                *shared.monitors.lock().unwrap() = m;
                let _ = proxy.send_event(UserEvent::MonitorsChanged);
            }
            Ok(HostMsg::VdisplayResult { ok, note }) => {
                *shared.vd_note.lock().unwrap() = if ok { String::new() } else { note };
                shared.vd_busy.store(false, Ordering::SeqCst);
            }
            Ok(HostMsg::Clip(p)) => {
                let text = shared.clip.lock().unwrap().remote(p);
                if let Some(t) = text.filter(|_| shared.clip_available.load(Ordering::Relaxed)) {
                    zenview_clip::set_text(&t);
                }
            }
            Ok(HostMsg::HostInfo { os, link_addr }) => {
                shared.host_is_mac.store(os == "mac", Ordering::Relaxed);
                let r = zenview_proto::store::Store::load_or_create("client").and_then(|mut s| s.set_host_info(&shared.host_name, &os, &link_addr));
                if let Err(e) = r {
                    log::warn!("Angaben des Hosts nicht gespeichert: {e}");
                }
            }
            Ok(HostMsg::Restart(why)) => {
                let _ = proxy.send_event(UserEvent::Reconnect(why));
                return;
            }
            Ok(HostMsg::Welcome(_)) => {}
            Err(e) => {
                let _ = proxy.send_event(UserEvent::Reconnect(format!("Verbindung verloren: {e}")));
                return;
            }
        }
    }
}

pub fn ping_thread(tx: Arc<Mutex<SecureSender>>, start: Instant, shared: Arc<Shared>, proxy: EventLoopProxy<UserEvent>) {
    while !shared.stopped() {
        let t = start.elapsed().as_micros() as u64;
        if tx.lock().unwrap().send(&ClientMsg::Ping(t)).is_err() {
            return;
        }
        // WLAN weg, Host abgeschaltet: TCP merkt das erst nach langer Zeit, das Ausbleiben der Antworten sofort.
        if shared.host_silent_ms() > 6000 {
            let _ = proxy.send_event(UserEvent::Reconnect("Der Host antwortet nicht mehr".into()));
            return;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

pub struct VideoArgs {
    pub host: SocketAddr,
    pub crypto: MediaCrypto,
    pub tx: Arc<Mutex<SecureSender>>,
    pub out: VideoOut,
    pub stream: (u32, u32),
    pub shared: Arc<Shared>,
    /// Puffer für den Ton des Hosts (nur wenn der Host Ton sendet und wir ihn abspielen).
    pub jitter: Option<Arc<Mutex<JitterBuffer>>>,
    pub rtt_us: Arc<AtomicU64>,
    pub proxy: EventLoopProxy<UserEvent>,
    pub host_name: String,
    pub show_stats: bool,
}

/// Empfang → Reassemblierung → Decode → Present, alles auf einem Thread (geringste Latenz).
pub fn video_thread(a: VideoArgs) {
    if let Err(e) = video_inner(&a) {
        let _ = a.proxy.send_event(UserEvent::Quit(format!("Video-Empfang beendet: {e:#}")));
    }
}

fn video_inner(a: &VideoArgs) -> Result<()> {
    let mut sink = Sink::new(a.out.clone(), a.stream)?;

    let sock = {
        use socket2::{Domain, Protocol, Socket, Type};
        let dom = if a.host.is_ipv4() { Domain::IPV4 } else { Domain::IPV6 };
        let s = Socket::new(dom, Type::DGRAM, Some(Protocol::UDP))?;
        s.set_recv_buffer_size(4 << 20).ok();
        let bind: SocketAddr = if a.host.is_ipv4() { ([0, 0, 0, 0], 0).into() } else { "[::]:0".parse()? };
        s.bind(&bind.into())?;
        s.connect(&a.host.into())?;
        std::net::UdpSocket::from(s)
    };
    sock.set_read_timeout(Some(Duration::from_millis(20)))?;
    *a.shared.sock.lock().unwrap() = sock.try_clone().ok();

    let mut re = Reassembler::new();
    let mut buf = vec![0u8; 2048];
    let mut hello_seq = 1u64;
    let mut last_hello = Instant::now() - Duration::from_secs(1);
    let mut got_video = false;
    let mut need_key = true;
    let mut last_idr_req = Instant::now() - Duration::from_secs(1);

    let (mut frames, mut bytes, mut host_us, mut client_us) = (0u32, 0usize, 0u64, 0u64);
    let mut win_t = Instant::now();
    let mut dropped = 0u32;
    let mut present_err: Option<String> = None;
    let mut first_frame = false;

    let request_idr = |last: &mut Instant| {
        if last.elapsed() > Duration::from_millis(100) {
            *last = Instant::now();
            let _ = a.tx.lock().unwrap().send(&ClientMsg::RequestIdr);
        }
    };

    while !a.shared.stopped() {
        // Hello: bis Video ankommt alle 250 ms, danach als Keepalive jede Sekunde.
        let every = if got_video { Duration::from_secs(1) } else { Duration::from_millis(250) };
        if last_hello.elapsed() >= every {
            last_hello = Instant::now();
            let _ = sock.send(&a.crypto.seal(KIND_HELLO, hello_seq, &[]));
            hello_seq += 1;
        }

        match sock.recv(&mut buf) {
            Ok(n) => {
                let now = Instant::now();
                let (kind, seq, shard) = match a.crypto.open(&buf[..n]) {
                    Ok(x) => x,
                    Err(_) => continue,
                };
                if kind == KIND_AUDIO {
                    if let (Some(j), Some(samples)) = (&a.jitter, audio::bytes_to_samples(&shard)) {
                        a.shared.out_level.store(peak_level(&samples), Ordering::Relaxed);
                        j.lock().unwrap().push(seq.saturating_sub(audio::SEQ_BASE), &samples);
                    }
                    continue;
                }
                if kind != KIND_VIDEO {
                    continue;
                }
                got_video = true;
                let frame = match re.push(&shard, now) {
                    Ok(Some(f)) => f,
                    Ok(None) => continue,
                    Err(_) => continue,
                };
                let key = frame.flags & FLAG_KEY != 0;
                if frame.missed_before > 0 && !key {
                    need_key = true;
                    dropped += frame.missed_before;
                    request_idr(&mut last_idr_req);
                }
                if need_key {
                    if !key {
                        request_idr(&mut last_idr_req);
                        continue;
                    }
                    sink.flush();
                    need_key = false;
                }
                match sink.show(&frame.data) {
                    Ok(shown) => {
                        match shown {
                            Some(Ok(())) => {
                                present_err = None;
                                if !first_frame {
                                    first_frame = true;
                                    let _ = a.proxy.send_event(UserEvent::FirstFrame);
                                }
                                a.shared.mark_frame();
                            }
                            Some(Err(e)) => present_err = Some(format!("{e:#}")),
                            None => continue, // Decoder wartet noch auf mehr Daten
                        }
                        frames += 1;
                        bytes += frame.data.len();
                        host_us += frame.host_us as u64;
                        client_us += frame.first_seen.elapsed().as_micros() as u64;
                    }
                    Err(e) => {
                        log::warn!("Decode-Fehler: {e:#}");
                        need_key = true;
                        request_idr(&mut last_idr_req);
                    }
                }
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            // Windows meldet ICMP „Port unreachable“ als ConnectionReset; ignorieren, solange der Host noch nicht lauscht.
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(e.into()),
        }

        if re.expire(Instant::now(), Duration::from_millis(60)) > 0 {
            need_key = true;
            dropped += 1;
            request_idr(&mut last_idr_req);
        }

        if win_t.elapsed() >= Duration::from_secs(1) {
            let secs = win_t.elapsed().as_secs_f64();
            let n = frames.max(1) as f64;
            let rtt = a.rtt_us.load(Ordering::Relaxed) as f64 / 1000.0;
            let (h, c) = (host_us as f64 / n / 1000.0, client_us as f64 / n / 1000.0);
            let fps = frames as f64 / secs;
            let total = h + rtt / 2.0 + c;
            *a.shared.stats.lock().unwrap() = Stats { fps: fps as f32, mbps: (bytes as f64 * 8.0 / secs / 1e6) as f32, host_ms: h as f32, net_ms: (rtt / 2.0) as f32, client_ms: c as f32, lost: dropped };
            let title = format!("Zenview – {} · {:.0} fps · {:.0} ms", a.host_name, fps, total);
            let title = match &present_err {
                Some(e) => format!("Zenview – ⚠ Anzeigefehler: {e}"),
                None => title,
            };
            if a.show_stats || present_err.is_some() {
                let _ = a.proxy.send_event(UserEvent::Title(title));
            }
            frames = 0;
            bytes = 0;
            host_us = 0;
            client_us = 0;
            win_t = Instant::now();
        }
    }
    Ok(())
}

/// Bündelt Eingaben: aufeinanderfolgende Mausbewegungen werden zusammengefasst,
/// damit der TCP-Kanal bei hoher Mausabtastrate nicht überläuft.
pub fn input_thread(rx: std::sync::mpsc::Receiver<InputEvent>, tx: Arc<Mutex<SecureSender>>, shared: Arc<Shared>) {
    // „Nur zuschauen“: alles außer dem Loslassen wird verworfen.
    let send = |ev: InputEvent| {
        if !shared.input_on.load(Ordering::Relaxed) && !matches!(ev, InputEvent::ReleaseAll) {
            return true;
        }
        tx.lock().unwrap().send(&ClientMsg::Input(ev)).is_ok()
    };
    let mut pending: Option<InputEvent> = None;
    loop {
        let ev = match pending.take() {
            Some(e) => e,
            None => match rx.recv() {
                Ok(e) => e,
                Err(_) => return,
            },
        };
        let mut cur = ev;
        // Weitere wartende Ereignisse zusammenfassen, solange es derselbe Bewegungstyp ist.
        while let Ok(next) = rx.try_recv() {
            match (&mut cur, &next) {
                (InputEvent::MouseRel { dx, dy }, InputEvent::MouseRel { dx: nx, dy: ny }) => {
                    *dx += nx;
                    *dy += ny;
                }
                (InputEvent::MouseAbs { .. }, InputEvent::MouseAbs { .. }) => cur = next,
                (InputEvent::Wheel { dx, dy }, InputEvent::Wheel { dx: nx, dy: ny }) => {
                    *dx += nx;
                    *dy += ny;
                }
                (InputEvent::Gamepad(a), InputEvent::Gamepad(b)) if a.index == b.index => cur = next,
                _ => {
                    pending = Some(next);
                    break;
                }
            }
        }
        if !send(cur) {
            return;
        }
    }
}

/// Mikrofon: läuft nur, solange der Nutzer es eingeschaltet hat; beim Ausschalten wird das Gerät sofort freigegeben.
pub fn mic_thread(shared: Arc<Shared>, crypto: MediaCrypto, device: String) {
    let mut seq = audio::SEQ_BASE;
    while !shared.stopped() {
        if !shared.mic_on.load(Ordering::Relaxed) {
            shared.mic_level.store(0, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }
        let Some(sock) = shared.sock.lock().unwrap().as_ref().and_then(|s| s.try_clone().ok()) else {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        shared.mic_error.lock().unwrap().clear();
        let mut pk = Packetizer::default();
        let res = zenview_audio::capture(false, &device, &|| shared.stopped() || !shared.mic_on.load(Ordering::Relaxed), &mut |samples| {
            shared.mic_level.store(peak_level(samples), Ordering::Relaxed);
            for p in pk.push(samples) {
                seq += 1;
                let _ = sock.send(&crypto.seal(KIND_MIC, seq, &p));
            }
        });
        if let Err(e) = res {
            log::warn!("Mikrofon: {e:#}");
            *shared.mic_error.lock().unwrap() = "Kein Mikrofon gefunden".into();
            shared.mic_on.store(false, Ordering::Relaxed);
        }
    }
}

/// Wiedergabe des Host-Tons auf dem gewählten Ausgabegerät.
pub fn audio_thread(shared: Arc<Shared>, jitter: Arc<Mutex<JitterBuffer>>, device: String) {
    let vol = std::sync::atomic::AtomicU8::new(shared.effective_volume());
    // Lautstärke/Stummschaltung laufend übernehmen: kleine Hilfsschleife im selben Thread nicht möglich,
    // deshalb aktualisiert der Render-Callback sie aus dem geteilten Zustand.
    let stop = || {
        vol.store(shared.effective_volume(), Ordering::Relaxed);
        shared.stopped()
    };
    // Kopfhörer abgezogen, Gerät gewechselt: nach kurzer Pause erneut versuchen, statt stumm zu bleiben.
    while !shared.stopped() {
        if let Err(e) = zenview_audio::render(&device, false, &stop, &jitter, &vol) {
            log::warn!("Ton-Wiedergabe: {e:#}");
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}
