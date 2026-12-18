//! Webcam des Clients → Host: nimmt auf, wandelt in JPEG und schickt die Bilder verschlüsselt (wie Video in Shards).
//! Läuft nur im Hauptfenster und nur, solange der Nutzer die Kamera eingeschaltet hat – beim Ausschalten wird die
//! Kamera sofort freigegeben (die Kamera-LED geht aus).

use crate::state::Shared;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use zenview_proto::media::{MediaCrypto, KIND_CAM, SEQ_BASE_CAM};
use zenview_proto::video::{self, FLAG_KEY};

/// Zielhöhe der Aufnahme: genug für ein scharfes Bild in Teams/Discord, aber auch über das Internet tragbar.
const CAPTURE_HEIGHT: u32 = 540;
/// Höchstens so viele Bilder pro Sekunde senden.
const MAX_FPS: u32 = 20;
const JPEG_QUALITY: f32 = 0.72;
const PARITY_PCT: u8 = 10;

pub fn cam_thread(shared: Arc<Shared>, crypto: MediaCrypto, device: String) {
    let mut seq = SEQ_BASE_CAM;
    let mut frame_id = 0u32;
    while !shared.stopped() {
        if !shared.cam_on.load(Ordering::Relaxed) {
            shared.cam_fps.store(0, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }
        let Some(sock) = shared.sock.lock().unwrap().as_ref().and_then(|s| s.try_clone().ok()) else {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        shared.cam_error.lock().unwrap().clear();
        let min_gap = Duration::from_micros(1_000_000 / MAX_FPS as u64);
        let mut last_sent = Instant::now() - min_gap;
        let (mut win, mut sent) = (Instant::now(), 0u32);
        let res = zenview_cam::capture::run_capture(&device, CAPTURE_HEIGHT, &|| shared.stopped() || !shared.cam_on.load(Ordering::Relaxed), &mut |bgra, w, h, stride| {
            if last_sent.elapsed() < min_gap {
                return;
            }
            last_sent = Instant::now();
            match zenview_cam::jpeg::encode_bgra(bgra, w, h, stride, JPEG_QUALITY) {
                Ok(jpeg) => {
                    frame_id = frame_id.wrapping_add(1);
                    for shard in video::packetize(frame_id, &jpeg, FLAG_KEY, 0, 0, PARITY_PCT) {
                        seq += 1;
                        let _ = sock.send(&crypto.seal(KIND_CAM, seq, &shard));
                    }
                    sent += 1;
                }
                Err(e) => log::warn!("Kamerabild nicht zu JPEG: {e:#}"),
            }
            if win.elapsed() >= Duration::from_secs(1) {
                shared.cam_fps.store((sent as f32 / win.elapsed().as_secs_f32()).round() as u32, Ordering::Relaxed);
                win = Instant::now();
                sent = 0;
            }
        });
        shared.cam_fps.store(0, Ordering::Relaxed);
        if let Err(e) = res {
            log::warn!("Kamera: {e:#}");
            let msg = format!("{e:#}");
            let short = if msg.contains("keine Kamera") { "Keine Kamera gefunden" } else if msg.contains("belegt") { "Kamera ist belegt" } else { "Kamera nicht nutzbar" };
            *shared.cam_error.lock().unwrap() = short.into();
            shared.cam_on.store(false, Ordering::Relaxed);
        }
    }
}
