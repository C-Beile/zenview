//! Webcam-Kern (plattformunabhängig, getestet): Zielformat, Umrechnung, Austauschdatei zwischen Host-App und
//! virtueller Kamera.
//!
//! Weg eines Kamerabilds: Client-Kamera → JPEG (UDP, `KIND_CAM`, wie Video in Shards) → Host decodiert → wird
//! in das feste Zielformat **1280×720 NV12** umgerechnet (Letterbox) → landet in der Austauschdatei → die
//! virtuelle Kamera (Windows-11-Media-Source im Frame Server) liest sie und liefert sie an Discord/Teams/OBS.

use std::sync::atomic::{AtomicU64, Ordering};

pub const OUT_W: u32 = 1280;
pub const OUT_H: u32 = 720;
pub const OUT_FPS: u32 = 30;
pub const NV12_BYTES: usize = (OUT_W * OUT_H * 3 / 2) as usize;

// ---------------------------------------------------------------------------
// Umrechnung

/// BGRA → NV12 (BT.709, begrenzter Bereich) in das Zielformat, mit Letterbox (schwarze Balken) und
/// bilinearer Skalierung. `src` hat `stride` Bytes pro Zeile. `out` muss `NV12_BYTES` lang sein.
pub fn bgra_to_nv12_fit(src: &[u8], w: u32, h: u32, stride: usize, out: &mut [u8]) {
    assert!(out.len() >= NV12_BYTES);
    let (ow, oh) = (OUT_W as usize, OUT_H as usize);
    let (y_plane, uv_plane) = out[..NV12_BYTES].split_at_mut(ow * oh);
    y_plane.fill(16);
    uv_plane.fill(128);
    if w == 0 || h == 0 || src.len() < stride * (h as usize - 1) + w as usize * 4 {
        return;
    }
    // Zielrechteck (gerade Maße/Position, damit Chroma sauber liegt)
    let scale = (ow as f32 / w as f32).min(oh as f32 / h as f32);
    let (dw, dh) = ((((w as f32 * scale) as usize) & !1).max(2), (((h as f32 * scale) as usize) & !1).max(2));
    let (dx, dy) = (((ow - dw) / 2) & !1, ((oh - dh) / 2) & !1);

    // Quellkoordinaten in 16.16-Festkomma
    let fx = ((w as u64) << 16) / dw as u64;
    let fy = ((h as u64) << 16) / dh as u64;
    let px = |x: usize, y: usize| -> (i32, i32, i32) {
        let o = y * stride + x * 4;
        (src[o + 2] as i32, src[o + 1] as i32, src[o] as i32)
    };
    let sample = |u: u64, v: u64| -> (i32, i32, i32) {
        // bilinear
        let (x0, y0) = ((u >> 16) as usize, (v >> 16) as usize);
        let (x1, y1) = ((x0 + 1).min(w as usize - 1), (y0 + 1).min(h as usize - 1));
        let (x0, y0) = (x0.min(w as usize - 1), y0.min(h as usize - 1));
        let (ax, ay) = (((u >> 8) & 0xFF) as i32, ((v >> 8) & 0xFF) as i32);
        let (p00, p10, p01, p11) = (px(x0, y0), px(x1, y0), px(x0, y1), px(x1, y1));
        let mix = |a: i32, b: i32, c: i32, d: i32| {
            let top = a * (256 - ax) + b * ax;
            let bot = c * (256 - ax) + d * ax;
            (top * (256 - ay) + bot * ay) >> 16
        };
        (mix(p00.0, p10.0, p01.0, p11.0), mix(p00.1, p10.1, p01.1, p11.1), mix(p00.2, p10.2, p01.2, p11.2))
    };

    for oy in 0..dh {
        let v = (oy as u64 * fy) + (fy >> 1).saturating_sub(1 << 15).min(fy);
        let row = (dy + oy) * ow + dx;
        for ox in 0..dw {
            let u = (ox as u64 * fx) + (fx >> 1).saturating_sub(1 << 15).min(fx);
            let (r, g, b) = sample(u, v);
            y_plane[row + ox] = (((47 * r + 157 * g + 16 * b + 128) >> 8) + 16).clamp(16, 235) as u8;
        }
    }
    // Chroma: je 2×2 Block mitteln (aus dem skalierten Bild neu abgetastet)
    for cy in 0..dh / 2 {
        let row = (dy / 2 + cy) * ow + dx;
        for cx in 0..dw / 2 {
            let mut acc = (0i32, 0i32, 0i32);
            for (ox, oy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let u = ((cx * 2 + ox) as u64 * fx) + (fx >> 1).saturating_sub(1 << 15).min(fx);
                let v = ((cy * 2 + oy) as u64 * fy) + (fy >> 1).saturating_sub(1 << 15).min(fy);
                let s = sample(u, v);
                acc = (acc.0 + s.0, acc.1 + s.1, acc.2 + s.2);
            }
            let (r, g, b) = (acc.0 / 4, acc.1 / 4, acc.2 / 4);
            uv_plane[row + cx * 2] = (((-26 * r - 87 * g + 112 * b + 128) >> 8) + 128).clamp(16, 240) as u8;
            uv_plane[row + cx * 2 + 1] = (((112 * r - 102 * g - 10 * b + 128) >> 8) + 128).clamp(16, 240) as u8;
        }
    }
}

/// Einfarbiges „Kein Signal“-Bild (dunkles Grau) im Zielformat.
pub fn fill_idle(out: &mut [u8]) {
    let (y, uv) = out[..NV12_BYTES].split_at_mut((OUT_W * OUT_H) as usize);
    y.fill(30);
    uv.fill(128);
}

// ---------------------------------------------------------------------------
// Austauschdatei (Speicherabbild, vom Host geschrieben, von der virtuellen Kamera gelesen)
//
// Kopf (64 Bytes): magic u32 | version u32 | width u32 | height u32 | seq u64 | ts_ms u64 | flags u32 | rest 0
// Danach NV12-Daten. `seq` ist ungerade, solange geschrieben wird (Seqlock): Leser wiederholen dann.

pub const MAGIC: u32 = 0x4D43_565A; // "ZVCM"
pub const VERSION: u32 = 1;
pub const HEADER_BYTES: usize = 64;
pub const FILE_BYTES: usize = HEADER_BYTES + NV12_BYTES;
pub const FLAG_ACTIVE: u32 = 1;
const OFF_SEQ: usize = 16;
const OFF_TS: usize = 24;
const OFF_FLAGS: usize = 32;

/// Dateiname der Austauschdatei (im gemeinsamen Ordner `%ProgramData%\Zenview`).
pub const FILE_NAME: &str = "vcam.frame";

/// Schreibseite. `base` muss auf `FILE_BYTES` gültigen, beschreibbaren Speicher zeigen, der so lange lebt wie `self`.
pub struct FrameWriter {
    base: *mut u8,
    seq: u64,
}
unsafe impl Send for FrameWriter {}

impl FrameWriter {
    /// # Safety
    /// `base` zeigt auf mindestens `FILE_BYTES` gültige Bytes (8-Byte-ausgerichtet).
    pub unsafe fn new(base: *mut u8) -> FrameWriter {
        let mut w = FrameWriter { base, seq: 0 };
        std::ptr::write_unaligned(base as *mut u32, MAGIC);
        std::ptr::write_unaligned(base.add(4) as *mut u32, VERSION);
        std::ptr::write_unaligned(base.add(8) as *mut u32, OUT_W);
        std::ptr::write_unaligned(base.add(12) as *mut u32, OUT_H);
        w.set_flags(0);
        w
    }

    fn atomic(&self, off: usize) -> &AtomicU64 {
        // SAFETY: Vorbedingung von `new`; Offsets sind 8-Byte-ausgerichtet
        unsafe { AtomicU64::from_ptr(self.base.add(off) as *mut u64) }
    }

    fn set_flags(&mut self, f: u32) {
        unsafe { std::ptr::write_volatile(self.base.add(OFF_FLAGS) as *mut u32, f) };
    }

    /// Neues Bild veröffentlichen (`nv12` = `NV12_BYTES`).
    pub fn publish(&mut self, nv12: &[u8], now_ms: u64) {
        assert_eq!(nv12.len(), NV12_BYTES);
        self.seq += 1; // ungerade = Schreiben läuft
        self.atomic(OFF_SEQ).store(self.seq, Ordering::SeqCst);
        unsafe { std::ptr::copy_nonoverlapping(nv12.as_ptr(), self.base.add(HEADER_BYTES), NV12_BYTES) };
        self.atomic(OFF_TS).store(now_ms, Ordering::SeqCst);
        self.set_flags(FLAG_ACTIVE);
        self.seq += 1;
        self.atomic(OFF_SEQ).store(self.seq, Ordering::SeqCst);
    }

    /// Übertragung beendet: Leser zeigen „kein Signal“.
    pub fn deactivate(&mut self) {
        self.set_flags(0);
        self.seq += 2;
        self.atomic(OFF_SEQ).store(self.seq, Ordering::SeqCst);
    }
}

/// Leseseite.
pub struct FrameReader {
    base: *const u8,
}
unsafe impl Send for FrameReader {}

pub struct ReadFrame {
    pub seq: u64,
    pub ts_ms: u64,
}

impl FrameReader {
    /// # Safety
    /// `base` zeigt auf mindestens `FILE_BYTES` lesbare Bytes (8-Byte-ausgerichtet).
    pub unsafe fn new(base: *const u8) -> FrameReader {
        FrameReader { base }
    }

    fn atomic(&self, off: usize) -> &AtomicU64 {
        unsafe { AtomicU64::from_ptr(self.base.add(off) as *mut u64) }
    }

    /// Kopf lesen, ohne Bilddaten zu kopieren: (seq, ts_ms, aktiv). `None`, wenn die Datei ungültig ist oder gerade
    /// geschrieben wird.
    pub fn peek(&self) -> Option<(u64, u64, bool)> {
        unsafe {
            if std::ptr::read_volatile(self.base as *const u32) != MAGIC || std::ptr::read_volatile(self.base.add(4) as *const u32) != VERSION {
                return None;
            }
            let s1 = self.atomic(OFF_SEQ).load(Ordering::SeqCst);
            if s1 == 0 || s1 % 2 == 1 {
                return None;
            }
            let flags = std::ptr::read_volatile(self.base.add(OFF_FLAGS) as *const u32);
            let ts = self.atomic(OFF_TS).load(Ordering::SeqCst);
            if self.atomic(OFF_SEQ).load(Ordering::SeqCst) != s1 {
                return None;
            }
            Some((s1, ts, flags & FLAG_ACTIVE != 0))
        }
    }

    /// Kopiert das aktuelle Bild nach `out`. `None`, wenn die Datei ungültig ist, gerade keine Übertragung
    /// läuft oder (nach Geduld) kein konsistenter Stand gelesen werden konnte. Der Schreiber braucht für ein Bild
    /// unter einer Millisekunde; der Leser wartet deshalb bis zu etwa 20 ms, statt gleich aufzugeben
    /// (aufgegeben = „Kein Signal“-Aufblitzen im Bild).
    pub fn read(&self, out: &mut [u8]) -> Option<ReadFrame> {
        assert!(out.len() >= NV12_BYTES);
        unsafe {
            if std::ptr::read_volatile(self.base as *const u32) != MAGIC || std::ptr::read_volatile(self.base.add(4) as *const u32) != VERSION {
                return None;
            }
            for attempt in 0..100 {
                let s1 = self.atomic(OFF_SEQ).load(Ordering::SeqCst);
                if s1 == 0 {
                    return None; // noch nie geschrieben
                }
                if s1 % 2 == 1 {
                    Self::pause(attempt);
                    continue;
                }
                let flags = std::ptr::read_volatile(self.base.add(OFF_FLAGS) as *const u32);
                let ts = self.atomic(OFF_TS).load(Ordering::SeqCst);
                std::ptr::copy_nonoverlapping(self.base.add(HEADER_BYTES), out.as_mut_ptr(), NV12_BYTES);
                let s2 = self.atomic(OFF_SEQ).load(Ordering::SeqCst);
                if s1 == s2 {
                    return if flags & FLAG_ACTIVE != 0 { Some(ReadFrame { seq: s1, ts_ms: ts }) } else { None };
                }
                Self::pause(attempt);
            }
        }
        None
    }

    fn pause(attempt: u32) {
        if attempt < 4 {
            std::thread::yield_now();
        } else {
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
    }
}

/// Hält das letzte vollständige Kamerabild fest. Ein einzelner misslungener Leseversuch (Schreiber gerade mitten im
/// Bild) liefert dann das vorherige Bild statt der „Kein Signal“-Fläche – das war die Ursache für das Flackern.
pub struct FrameKeeper {
    good: Vec<u8>,
    scratch: Vec<u8>,
    seq: u64,
    ts_ms: u64,
    have: bool,
}

impl FrameKeeper {
    pub fn new() -> FrameKeeper {
        FrameKeeper { good: vec![0; NV12_BYTES], scratch: vec![0; NV12_BYTES], seq: 0, ts_ms: 0, have: false }
    }

    /// Das zuletzt von `frame` gelieferte Bild.
    pub fn last(&self) -> &[u8] {
        &self.good
    }

    /// Aktuelles Bild, wenn es eines gibt, das noch frisch ist; sonst `None` (Aufrufer zeigt „Kein Signal“).
    pub fn frame(&mut self, reader: &FrameReader, now_ms: u64, stale_ms: u64) -> Option<&[u8]> {
        match reader.peek() {
            Some((_, _, false)) => self.have = false, // Übertragung beendet
            Some((seq, ts, true)) if self.have && seq == self.seq => {
                self.ts_ms = ts; // dasselbe Bild noch einmal (kein Kopieren nötig)
            }
            _ => {
                // neues Bild oder unklarer Zustand: lesen; bei Misserfolg bleibt das letzte gute Bild stehen
                if let Some(f) = reader.read(&mut self.scratch) {
                    std::mem::swap(&mut self.good, &mut self.scratch);
                    self.seq = f.seq;
                    self.ts_ms = f.ts_ms;
                    self.have = true;
                } else if reader.peek().map(|p| !p.2).unwrap_or(false) {
                    self.have = false;
                }
            }
        }
        (self.have && is_fresh(self.ts_ms, now_ms, stale_ms)).then_some(&self.good[..])
    }
}

impl Default for FrameKeeper {
    fn default() -> Self {
        Self::new()
    }
}

/// Ist ein Bild noch „frisch“ (nicht älter als `max_age_ms`)?
pub fn is_fresh(ts_ms: u64, now_ms: u64, max_age_ms: u64) -> bool {
    now_ms.saturating_sub(ts_ms) <= max_age_ms
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: u32, h: u32, b: u8, g: u8, r: u8) -> Vec<u8> {
        (0..w * h).flat_map(|_| [b, g, r, 255]).collect()
    }

    #[test]
    fn white_and_black_have_limited_range() {
        let mut out = vec![0u8; NV12_BYTES];
        bgra_to_nv12_fit(&solid(640, 360, 255, 255, 255), 640, 360, 640 * 4, &mut out);
        let mid = (OUT_H as usize / 2) * OUT_W as usize + OUT_W as usize / 2;
        assert!((out[mid] as i32 - 235).abs() <= 2, "Y(weiß)={}", out[mid]);
        let uv_mid = OUT_W as usize * OUT_H as usize + (OUT_H as usize / 4) * OUT_W as usize + OUT_W as usize / 2 & !1;
        assert!((out[uv_mid] as i32 - 128).abs() <= 2 && (out[uv_mid + 1] as i32 - 128).abs() <= 2);
        bgra_to_nv12_fit(&solid(640, 360, 0, 0, 0), 640, 360, 640 * 4, &mut out);
        assert!((out[mid] as i32 - 16).abs() <= 2);
    }

    #[test]
    fn red_has_high_v_and_letterbox_bars_are_black() {
        // 4:3-Quelle → links/rechts schwarze Balken
        let mut out = vec![0u8; NV12_BYTES];
        bgra_to_nv12_fit(&solid(640, 480, 0, 0, 255), 640, 480, 640 * 4, &mut out);
        let row = OUT_H as usize / 2 * OUT_W as usize;
        assert_eq!(out[row], 16, "Balken links schwarz");
        assert_eq!(out[row + OUT_W as usize - 1], 16, "Balken rechts schwarz");
        let mid = row + OUT_W as usize / 2;
        assert!(out[mid] > 40 && out[mid] < 80, "Y(rot)={}", out[mid]);
        let uv = OUT_W as usize * OUT_H as usize + (OUT_H as usize / 4) * OUT_W as usize + (OUT_W as usize / 2 & !1);
        assert!(out[uv + 1] > 200, "V(rot)={}", out[uv + 1]);
        assert!(out[uv] < 128, "U(rot)={}", out[uv]);
    }

    #[test]
    fn keeper_never_shows_idle_while_writer_runs_and_never_tears() {
        use std::sync::atomic::{AtomicBool, Ordering as O};
        use std::sync::Arc;
        let mut backing = vec![0u64; FILE_BYTES / 8 + 1];
        let base = backing.as_mut_ptr() as *mut u8;
        let addr = base as usize;
        let mut w = unsafe { FrameWriter::new(base) };
        let mut first = vec![1u8; NV12_BYTES];
        w.publish(&first, 1_000);
        let stop = Arc::new(AtomicBool::new(false));
        let st = stop.clone();
        let t = std::thread::spawn(move || {
            let mut n = 2u8;
            while !st.load(O::SeqCst) {
                first.fill(n);
                w.publish(&first, 1_000);
                n = n.wrapping_add(1).max(1);
                std::thread::sleep(std::time::Duration::from_millis(2)); // viel schneller als jede echte Kamera
            }
        });
        let reader = unsafe { FrameReader::new(addr as *const u8) };
        let mut keeper = FrameKeeper::new();
        let mut shown = 0;
        for _ in 0..600 {
            let f = keeper.frame(&reader, 1_000, 3_000).expect("kein Aufblitzen von Kein-Signal erlaubt");
            assert!(f.iter().all(|&b| b == f[0]), "zerrissenes Bild");
            shown += 1;
            std::thread::sleep(std::time::Duration::from_micros(500));
        }
        stop.store(true, O::SeqCst);
        t.join().unwrap();
        assert_eq!(shown, 600);
    }

    #[test]
    fn keeper_goes_idle_when_stale_or_inactive() {
        let mut backing = vec![0u64; FILE_BYTES / 8 + 1];
        let base = backing.as_mut_ptr() as *mut u8;
        let mut w = unsafe { FrameWriter::new(base) };
        let reader = unsafe { FrameReader::new(base as *const u8) };
        let mut k = FrameKeeper::new();
        assert!(k.frame(&reader, 0, 3000).is_none(), "noch nie geschrieben");
        w.publish(&vec![9u8; NV12_BYTES], 100);
        assert_eq!(k.frame(&reader, 200, 3000).unwrap()[0], 9);
        assert_eq!(k.frame(&reader, 300, 3000).unwrap()[0], 9, "gleiches Bild noch einmal");
        assert!(k.frame(&reader, 5000, 3000).is_none(), "zu alt");
        w.publish(&vec![7u8; NV12_BYTES], 5000);
        assert_eq!(k.frame(&reader, 5001, 3000).unwrap()[0], 7);
        w.deactivate();
        assert!(k.frame(&reader, 5002, 3000).is_none(), "Übertragung beendet");
    }

    #[test]
    fn handles_garbage_input_without_panic() {
        let mut out = vec![0u8; NV12_BYTES];
        bgra_to_nv12_fit(&[1, 2, 3], 640, 480, 2560, &mut out);
        assert!(out[..100].iter().all(|&y| y == 16));
        bgra_to_nv12_fit(&[], 0, 0, 0, &mut out);
        // winzig
        bgra_to_nv12_fit(&solid(1, 1, 9, 9, 9), 1, 1, 4, &mut out);
    }

    #[test]
    fn shared_file_roundtrip_and_inactive() {
        let mut backing = vec![0u64; FILE_BYTES / 8 + 1];
        let base = backing.as_mut_ptr() as *mut u8;
        let mut w = unsafe { FrameWriter::new(base) };
        let r = unsafe { FrameReader::new(base) };
        let mut out = vec![0u8; NV12_BYTES];
        assert!(r.read(&mut out).is_none(), "noch nichts veröffentlicht");
        let mut frame = vec![0u8; NV12_BYTES];
        frame[0] = 99;
        frame[NV12_BYTES - 1] = 77;
        w.publish(&frame, 1234);
        let got = r.read(&mut out).expect("Bild");
        assert_eq!((got.ts_ms, out[0], out[NV12_BYTES - 1]), (1234, 99, 77));
        assert_eq!(got.seq % 2, 0);
        w.publish(&frame, 1300);
        assert!(r.read(&mut out).unwrap().seq > got.seq);
        w.deactivate();
        assert!(r.read(&mut out).is_none(), "nach Ende: kein Signal");
    }

    #[test]
    fn reader_never_returns_torn_frames() {
        // Schreiber veröffentlicht Bilder mit durchgehend gleichem Byte; Leser darf nie Mischungen sehen.
        let mut backing = vec![0u64; FILE_BYTES / 8 + 1];
        let base = backing.as_mut_ptr() as usize;
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let s2 = stop.clone();
        let t = std::thread::spawn(move || {
            let mut w = unsafe { FrameWriter::new(base as *mut u8) };
            let mut n = 0u8;
            let mut f = vec![0u8; NV12_BYTES];
            while !s2.load(Ordering::Relaxed) {
                n = n.wrapping_add(1);
                f.fill(n);
                w.publish(&f, 1);
                std::thread::sleep(std::time::Duration::from_millis(1)); // wie eine Kamera: nicht dauerhaft schreiben
            }
        });
        let r = unsafe { FrameReader::new(base as *const u8) };
        let mut out = vec![0u8; NV12_BYTES];
        let mut ok = 0;
        let t0 = std::time::Instant::now();
        while ok < 200 && t0.elapsed() < std::time::Duration::from_secs(5) {
            if r.read(&mut out).is_some() {
                assert!(out.iter().all(|&b| b == out[0]), "zerrissenes Bild gelesen");
                ok += 1;
            }
        }
        stop.store(true, Ordering::Relaxed);
        t.join().unwrap();
        assert!(ok > 0, "Leser hat nie ein Bild bekommen");
    }

    #[test]
    fn freshness() {
        assert!(is_fresh(1000, 1500, 1000));
        assert!(!is_fresh(1000, 3000, 1000));
        assert!(is_fresh(2000, 1000, 1000), "Uhr springt zurück → nicht als alt werten");
    }
}
