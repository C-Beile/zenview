//! Ende-zu-Ende-Probe der virtuellen Kamera mit **echtem Windows**: Kamera anlegen, in der Systemliste suchen, öffnen,
//! Bilder lesen. Braucht Windows 11 (bzw. Server mit gleichem Unterbau) und die vorher mit Administratorrechten
//! ausgeführte Einrichtung (`zenview vcam-install`); darum nur mit `--ignored` (die CI führt es als eigenen, optionalen Schritt aus).
#![cfg(windows)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use zenview_cam::{capture, vcam};

#[test]
#[ignore]
fn virtual_camera_end_to_end() {
    if std::env::var_os("ZENVIEW_VCAM_AUTOINSTALL").is_some() {
        println!("Einrichtung (Administrator nötig): {:?}", vcam::install_work());
    }
    let st = vcam::status();
    println!("Status: {st:?} – {}", vcam::status_text(st));
    println!("registrierte DLL: {:?}", vcam::registered_dll());
    if st != vcam::Status::Ready {
        println!("ÜBERSPRUNGEN: nicht bereit (kein Windows 11 oder nicht eingerichtet)");
        return;
    }
    // Die Kamera gehört (wie im Host) einem eigenen Thread; er speist Bilder im 30-fps-Takt ein: einfarbig rot (BGRA)
    let stop = Arc::new(AtomicBool::new(false));
    let (started_tx, started_rx) = std::sync::mpsc::channel::<Result<(), String>>();
    let feeder = {
        let stop = stop.clone();
        std::thread::spawn(move || {
            // Diagnose: mehrere Anmeldearten probieren und ausgeben, welche der Windows-Dienst akzeptiert
            let mut cam = None;
            let mut errors = Vec::new();
            for (all_users, system_lifetime, bogus_source) in [(false, false, true), (false, false, false), (true, false, false), (false, true, false), (true, true, false)] {
                let opts = vcam::StartOptions { all_users, system_lifetime, bogus_source };
                match vcam::VirtualCamera::start_with(opts) {
                    Ok(c) if bogus_source => {
                        println!("(Fehlerkennung) bogus-CLSID wurde akzeptiert");
                        drop(c);
                    }
                    Ok(c) => {
                        println!("virtuelle Kamera gestartet mit {opts:?}");
                        cam = Some(c);
                        break;
                    }
                    Err(e) => {
                        println!("start_with({opts:?}) fehlgeschlagen: {e:#}");
                        errors.push(format!("{opts:?}: {e:#}"));
                    }
                }
            }
            let mut cam = match cam {
                Some(c) => {
                    let _ = started_tx.send(Ok(()));
                    c
                }
                None => {
                    let _ = started_tx.send(Err(errors.join(" | ")));
                    return;
                }
            };
            let (w, h) = (640u32, 360u32);
            let mut px = vec![0u8; (w * h * 4) as usize];
            for p in px.chunks_mut(4) {
                p.copy_from_slice(&[0, 0, 255, 255]);
            }
            while !stop.load(Ordering::Relaxed) {
                cam.publish_bgra(&px, w, h, (w * 4) as usize);
                std::thread::sleep(Duration::from_millis(33));
            }
            drop(cam);
        })
    };

    started_rx.recv().expect("Kamera-Thread").expect("virtuelle Kamera starten");
    println!("virtuelle Kamera gestartet");

    // In der Systemliste erscheinen (kann ein paar Sekunden dauern)
    let t0 = Instant::now();
    let mut found = false;
    while t0.elapsed() < Duration::from_secs(15) {
        let list = capture::list_cameras();
        println!("Kameras: {list:?}");
        if list.iter().any(|n| n.contains(zenview_cam::CAMERA_NAME)) {
            found = true;
            break;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    let result: Result<(), String>;
    if found {
        let (mut frames, mut red, mut first_dims) = (0u32, 0u32, (0u32, 0u32));
        let t1 = Instant::now();
        let r = capture::run_capture(zenview_cam::CAMERA_NAME, 720, &|| t1.elapsed() > Duration::from_secs(4), &mut |bgra, w, h, stride| {
            frames += 1;
            if frames == 1 {
                first_dims = (w, h);
            }
            // Pixel aus der Mitte des Bildes (nicht im Letterbox-Rand)
            let o = (h as usize / 2) * stride + (w as usize / 2) * 4;
            if bgra[o + 2] > 150 && bgra[o] < 80 && bgra[o + 1] < 80 {
                red += 1;
            }
        });
        println!("Capture: {r:?} – {frames} Bilder, davon {red} rot in der Mitte, erste Größe {first_dims:?}");
        result = match r {
            Ok(()) if frames > 10 && red as f32 > frames as f32 * 0.5 => Ok(()),
            Ok(()) => Err(format!("zu wenige oder falsche Bilder: {frames} gesamt, {red} rot")),
            Err(e) => Err(format!("{e:#}")),
        };
    } else {
        result = Err("Kamera nie in der Systemliste aufgetaucht".into());
    }
    stop.store(true, Ordering::Relaxed);
    let _ = feeder.join();
    // Nach dem Entfernen muss sie wieder aus der Liste verschwinden
    std::thread::sleep(Duration::from_secs(2));
    let after = capture::list_cameras();
    println!("Kameras nach dem Entfernen: {after:?}");
    if let Err(e) = result {
        panic!("{e}");
    }
    assert!(!after.iter().any(|n| n.contains(zenview_cam::CAMERA_NAME)), "Kamera ist nach dem Beenden noch sichtbar");
}
