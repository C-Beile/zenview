//! Echter Test auf einem Mac (CI): Bildschirm aufnehmen, codieren, Maus bewegen, Ton mitschneiden.
//! Fehlt die Erlaubnis von macOS, wird das klar gemeldet (mit ZENVIEW_REQUIRE_MAC=1 ist es ein Fehler).
#![cfg(target_os = "macos")]

use std::time::{Duration, Instant};
use zenview_host::platform::{self, VideoSource};
use zenview_host::{CursorUpdate, VideoParams};
use zenview_proto::control::InputEvent;
use zenview_proto::h264;

fn required() -> bool {
    std::env::var("ZENVIEW_REQUIRE_MAC").is_ok()
}

#[test]
fn monitors_have_sane_sizes() {
    let l = platform::monitors().unwrap();
    println!("{l:#?}");
    for m in &l {
        let (w, h) = platform::capture_size(m);
        println!("Monitor {}: {}x{} Punkte, Aufnahme {w}x{h}", m.index, m.width, m.height);
        assert!(w >= 640 && h >= 400 && w % 2 == 0 && h % 2 == 0);
    }
    assert!(!required() || !l.is_empty());
}

#[test]
fn captures_and_encodes_the_screen() {
    let _awake = platform::Awake::new(true);
    println!("Aufnahme erlaubt: {}, Steuern erlaubt: {}", platform::can_capture(), platform::can_control());
    let Some(m) = platform::monitors().unwrap().into_iter().next() else { return println!("kein Bildschirm") };
    let (width, height) = platform::capture_size(&m);
    let mut src = match VideoSource::open(&m, VideoParams { width, height, fps: 60, bitrate_kbps: 20_000 }) {
        Ok(s) => s,
        Err(e) if !required() => return println!("übersprungen: {e:#}"),
        Err(e) => panic!("{e:#}"),
    };
    let mut inj = platform::Injector::new(&m, true, false);
    let (mut frames, mut stream, mut cu, mut us) = (0u32, Vec::new(), CursorUpdate::default(), Vec::new());
    let start = Instant::now();
    let mut n = 0;
    while start.elapsed() < Duration::from_secs(4) {
        // Etwas Bewegung auf dem Bildschirm (Zeiger wird nicht mit aufgenommen, Hover-Effekte schon)
        n += 1;
        inj.apply(&InputEvent::MouseAbs { x: (n % 100) as f32 / 100.0, y: 0.3 });
        let force = frames == 0 || frames == 20;
        if let Some(e) = src.poll(true, force, &mut cu).unwrap() {
            let nals = h264::split_annexb(&e.data);
            let types: Vec<u8> = nals.iter().map(|n| h264::nal_type(n)).collect();
            if force {
                assert!(e.keyframe, "Keyframe angefordert, bekommen: {types:?}");
                assert!(types.contains(&h264::NAL_SPS) && types.contains(&h264::NAL_PPS) && types.contains(&h264::NAL_IDR), "{types:?}");
            }
            us.push(e.encode_us);
            stream.extend(e.data);
            frames += 1;
        }
        if frames < 25 && n % 5 == 0 {
            // Auch bei stehendem Bild müssen Keyframes kommen
            src.poll(true, true, &mut cu).unwrap().map(|e| assert!(e.keyframe));
        }
    }
    us.sort();
    println!("{frames} Bilder, {} kB, Codieren im Mittel {:.1} ms", stream.len() / 1024, us.get(us.len() / 2).copied().unwrap_or(0) as f64 / 1000.0);
    println!("Mauszeiger: {:?}", cu.shape.map(|s| (s.width, s.height, s.hot_x, s.hot_y)));
    assert!(frames > 0, "kein einziges Bild");
    if let Ok(dir) = std::env::var("ZENVIEW_E2E_OUT") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(format!("{dir}/host.h264"), &stream).unwrap();
    }
}

#[test]
fn moves_the_mouse() {
    let Some(m) = platform::monitors().unwrap().into_iter().next() else { return };
    let mut inj = platform::Injector::new(&m, true, false);
    inj.apply(&InputEvent::MouseAbs { x: 0.5, y: 0.5 });
    std::thread::sleep(Duration::from_millis(200));
    let a = platform::cursor_pos().unwrap();
    inj.apply(&InputEvent::MouseRel { dx: 40, dy: -25 });
    std::thread::sleep(Duration::from_millis(200));
    let b = platform::cursor_pos().unwrap();
    println!("Steuern erlaubt: {}, Zeiger {a:?} → {b:?}", platform::can_control());
    if platform::can_control() || required() {
        assert!((b.0 - a.0 - 40).abs() <= 1 && (b.1 - a.1 + 25).abs() <= 1, "{a:?} → {b:?}");
        inj.apply(&InputEvent::MouseRel { dx: -100_000, dy: 100_000 });
        std::thread::sleep(Duration::from_millis(200));
        let c = platform::cursor_pos().unwrap();
        println!("Rand: {c:?}");
        assert!(c.0 >= m.x && c.1 < m.y + m.height as i32, "Zeiger bleibt auf dem Bildschirm");
    }
}

#[test]
fn records_system_audio() {
    let start = Instant::now();
    let mut n = 0;
    match zenview_audio::capture(true, "", &|| start.elapsed() > Duration::from_secs(2), &mut |s| n += s.len()) {
        Ok(()) => println!("Ton: {n} Samples in 2 s"),
        Err(e) => println!("Ton nicht möglich: {e:#}"),
    }
}
