//! Client-Netzwerk: Koppeln, Sitzungsaufbau, Steuerkanal, UDP-Video-Empfang.

use crate::decode::{self, Decoder};
use crate::render::Renderer;
use crate::UserEvent;
use anyhow::{anyhow, bail, Context, Result};
use zenview_proto::control::*;
use zenview_proto::framing::{write_preamble, Mode};
use zenview_proto::media::{MediaCrypto, KIND_HELLO, KIND_VIDEO};
use zenview_proto::pairing::{pair_initiator, PeerInfo};
use zenview_proto::session::*;
use zenview_proto::store::Store;
use zenview_proto::video::{Reassembler, FLAG_KEY};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use winit::event_loop::EventLoopProxy;

pub fn resolve(addr: &str) -> Result<SocketAddr> {
    let with_port = if addr.contains(':') { addr.to_string() } else { format!("{addr}:{}", zenview_proto::DEFAULT_PORT) };
    with_port.to_socket_addrs()?.next().ok_or_else(|| anyhow!("Adresse '{addr}' nicht auflösbar"))
}

pub fn pair(addr: &str, pin: &str, store: &mut Store) -> Result<String> {
    let sa = resolve(addr)?;
    let mut s = TcpStream::connect_timeout(&sa, Duration::from_secs(5)).with_context(|| format!("Verbindung zu {sa} fehlgeschlagen (Host läuft? Firewall?)"))?;
    s.set_read_timeout(Some(Duration::from_secs(15)))?;
    write_preamble(&mut s, Mode::Pair)?;
    let me = PeerInfo { public: store.keys()?.public, name: store.name().to_string() };
    let host = pair_initiator(&mut s, pin, &me)?;
    store.add_peer(&host.name, &host.public, Some(sa.to_string()))?;
    Ok(host.name)
}

pub struct Connection {
    pub tx: Arc<Mutex<SecureSender>>,
    pub rx: SecureReceiver,
    pub welcome: Welcome,
    pub est: Established,
    pub host_addr: SocketAddr,
}

pub fn connect(addr: SocketAddr, host_pub: &[u8; 32], keys: &Keys, hello: ClientHello) -> Result<Connection> {
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(5)).with_context(|| format!("Verbindung zu {addr} fehlgeschlagen (Host läuft? Firewall?)"))?;
    s.set_read_timeout(Some(Duration::from_secs(10)))?;
    write_preamble(&mut s, Mode::Session)?;
    let est = handshake_initiator(&mut s, keys, host_pub).context("Handshake fehlgeschlagen (Host kennt dieses Gerät nicht? Erneut koppeln)")?;
    let (mut tx, mut rx) = split(s, &est)?;
    tx.send(&ClientMsg::Hello(hello))?;
    match rx.recv::<HostMsg>().context("keine Antwort vom Host")? {
        HostMsg::Welcome(w) => {
            rx.set_read_timeout(None)?;
            Ok(Connection { tx: Arc::new(Mutex::new(tx)), rx, welcome: w, est, host_addr: addr })
        }
        HostMsg::Bye(r) => bail!("Host lehnt ab: {r}"),
        _ => bail!("unerwartete Antwort"),
    }
}

/// Empfängt Steuernachrichten vom Host.
pub fn control_thread(mut rx: SecureReceiver, rtt_us: Arc<AtomicU64>, start: Instant, proxy: EventLoopProxy<UserEvent>) {
    loop {
        match rx.recv::<HostMsg>() {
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
            Ok(HostMsg::Welcome(_)) => {}
            Err(e) => {
                let _ = proxy.send_event(UserEvent::Quit(format!("Verbindung verloren: {e}")));
                return;
            }
        }
    }
}

pub fn ping_thread(tx: Arc<Mutex<SecureSender>>, start: Instant, stop: Arc<AtomicBool>) {
    while !stop.load(Ordering::Relaxed) {
        let t = start.elapsed().as_micros() as u64;
        if tx.lock().unwrap().send(&ClientMsg::Ping(t)).is_err() {
            return;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

pub struct VideoArgs {
    pub host: SocketAddr,
    pub crypto: MediaCrypto,
    pub tx: Arc<Mutex<SecureSender>>,
    pub renderer: Arc<Mutex<Renderer>>,
    pub stream: (u32, u32),
    pub stop: Arc<AtomicBool>,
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
    decode::init_thread()?;
    let dev = a.renderer.lock().unwrap().dev.clone();
    let mut decoder = Decoder::new(&dev, a.stream.0, a.stream.1)?;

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

    let request_idr = |last: &mut Instant| {
        if last.elapsed() > Duration::from_millis(100) {
            *last = Instant::now();
            let _ = a.tx.lock().unwrap().send(&ClientMsg::RequestIdr);
        }
    };

    while !a.stop.load(Ordering::Relaxed) {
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
                let Ok((KIND_VIDEO, _seq, shard)) = a.crypto.open(&buf[..n]) else { continue };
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
                    let _ = decoder.flush();
                    need_key = false;
                }
                match decoder.decode(&frame.data) {
                    Ok(list) => {
                        if let Some(last) = list.last() {
                            let mut r = a.renderer.lock().unwrap();
                            if let Err(e) = r.present(last) {
                                log::warn!("Present: {e:#}");
                            }
                        }
                        if !list.is_empty() {
                            frames += 1;
                            bytes += frame.data.len();
                            host_us += frame.host_us as u64;
                            client_us += frame.first_seen.elapsed().as_micros() as u64;
                        }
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
            let title = format!(
                "Zenview – {} · {:.0} fps · {:.1} Mbit/s · Host {:.1} ms · Netz ≈{:.1} ms · Client {:.1} ms · Σ ≈{:.1} ms · verloren {}  [Strg+Alt+M Maus fangen · +F Vollbild · +Q Trennen]",
                a.host_name, frames as f64 / secs, bytes as f64 * 8.0 / secs / 1e6, h, rtt / 2.0, c, h + rtt / 2.0 + c, dropped
            );
            if a.show_stats {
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
pub fn input_thread(rx: std::sync::mpsc::Receiver<InputEvent>, tx: Arc<Mutex<SecureSender>>) {
    let send = |ev: InputEvent| tx.lock().unwrap().send(&ClientMsg::Input(ev)).is_ok();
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
