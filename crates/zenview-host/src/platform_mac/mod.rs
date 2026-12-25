//! macOS: ScreenCaptureKit → VideoToolbox (H.264), Eingaben über CoreGraphics-Ereignisse.
//!
//! Braucht zwei Erlaubnisse des Benutzers (einmalig, ohne Adminrechte der App): „Bildschirmaufnahme“ zum Sehen
//! und „Bedienungshilfen“ zum Steuern. Virtuelle Monitore und die virtuelle Kamera gibt es hier nicht.

mod banner;
mod cursor;
mod encode;
mod input;

pub use banner::{current, request_disconnect, set_input_blocked, Banner, Guest};
pub use input::{can_control, Injector};

use crate::{CursorUpdate, Encoded, VideoParams};
use anyhow::{anyhow, Result};
use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFString, CGPoint, CGRect};
use objc2_core_graphics::*;
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_core_video::{kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange, CVImageBuffer};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use zenview_proto::control::MonitorInfo;
use zenview_sck::sck::*;

/// H.264 (und die Hardware der meisten Macs) endet bei 4096 Pixeln Breite.
const MAX_WIDTH: u32 = 3840;
const MAX_HEIGHT: u32 = 2160;

fn display_ids() -> Vec<u32> {
    let mut ids = [0u32; 16];
    let mut n = 0u32;
    unsafe {
        CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut n);
        if n == 0 {
            CGGetOnlineDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut n);
        }
    }
    ids[..n as usize].iter().copied().filter(|id| CGDisplayMirrorsDisplay(*id) == 0).collect()
}

/// Lage und Größe in Punkten („sieht aus wie“), denn in Punkten rechnet macOS auch den Mauszeiger.
pub fn monitors() -> Result<Vec<MonitorInfo>> {
    let list = display_ids()
        .into_iter()
        .enumerate()
        .map(|(i, id)| {
            let r: CGRect = CGDisplayBounds(id);
            let hz = CGDisplayMode::refresh_rate(CGDisplayCopyDisplayMode(id).as_deref()).round() as u32;
            let name = if CGDisplayIsBuiltin(id) { "Eingebautes Display".to_string() } else { format!("Monitor {}", i + 1) };
            MonitorInfo { index: i as u8, name, width: r.size.width as u32, height: r.size.height as u32, refresh_hz: if hz == 0 { 60 } else { hz }, x: r.origin.x as i32, y: r.origin.y as i32, virt: false }
        })
        .collect();
    Ok(list)
}

/// Echte Pixel (Retina), begrenzt auf das, was der Encoder schafft.
pub fn capture_size(m: &MonitorInfo) -> (u32, u32) {
    let mode = display_ids().get(m.index as usize).and_then(|id| CGDisplayCopyDisplayMode(*id));
    let (mut w, mut h) = (CGDisplayMode::pixel_width(mode.as_deref()) as u32, CGDisplayMode::pixel_height(mode.as_deref()) as u32);
    if w == 0 || h == 0 {
        (w, h) = (m.width, m.height);
    }
    let k = (MAX_WIDTH as f64 / w as f64).min(MAX_HEIGHT as f64 / h as f64).min(1.0);
    ((w as f64 * k) as u32 & !1, (h as f64 * k) as u32 & !1)
}

pub fn cursor_pos() -> Option<(i32, i32)> {
    let p: CGPoint = CGEvent::location(CGEvent::new(None).as_deref());
    Some((p.x as i32, p.y as i32))
}

/// Neuestes Bild der Aufnahme; ältere werden überschrieben (wir wollen immer das aktuellste).
struct Frame(CFRetained<CVImageBuffer>, Instant);
// Der Pixelpuffer ist nach der Übergabe unveränderlich und wird atomar gezählt.
unsafe impl Send for Frame {}
type Slot = Arc<(Mutex<Option<Frame>>, Condvar)>;

pub struct VideoSource {
    stream: zenview_sck::Stream,
    slot: Slot,
    enc: encode::Encoder,
    /// Letztes Bild: bei stehendem Bildschirm liefert macOS nichts Neues, ein Keyframe braucht es trotzdem.
    last: Option<Frame>,
    cursor: cursor::Watcher,
}

/// Enthält der Puffer wirklich ein neues Bild (und nicht nur „nichts passiert“)?
fn is_complete(buf: &CMSampleBuffer) -> bool {
    let Some(list) = (unsafe { buf.sample_attachments_array(false) }) else { return true };
    if list.count() == 0 {
        return true;
    }
    unsafe {
        let dict = list.value_at_index(0) as *const CFDictionary;
        let Some(dict) = dict.as_ref() else { return true };
        let key: &CFString = &*(SCStreamFrameInfoStatus as *const SCStreamFrameInfo as *const CFString);
        let v = dict.value((key as *const CFString).cast()) as *const CFNumber;
        v.as_ref().and_then(|n| n.as_i64()).map(|s| s == SCFrameStatus::Complete.0 as i64).unwrap_or(true)
    }
}

impl VideoSource {
    pub fn open(m: &MonitorInfo, p: VideoParams) -> Result<VideoSource> {
        let id = *display_ids().get(m.index as usize).ok_or_else(|| anyhow!("Bildschirm {} existiert nicht mehr", m.index + 1))?;
        log::info!("Schritt: VideoToolbox-Encoder {}x{} @ {} fps", p.width, p.height, p.fps);
        let enc = encode::Encoder::new(p)?;
        log::info!("Schritt: ScreenCaptureKit");
        let slot: Slot = Default::default();
        let s2 = slot.clone();
        let stream = zenview_sck::start(
            Some(id),
            SCStreamOutputType::Screen,
            |c| unsafe {
                c.setWidth(p.width as usize);
                c.setHeight(p.height as usize);
                c.setPixelFormat(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange);
                c.setColorMatrix(kCGDisplayStreamYCbCrMatrix_ITU_R_709_2);
                c.setColorSpaceName(kCGColorSpaceSRGB);
                c.setMinimumFrameInterval(CMTime::new(1, p.fps as i32));
                c.setShowsCursor(false); // den Zeiger zeichnet der Client selbst (ohne Verzögerung)
                c.setQueueDepth(5);
            },
            Box::new(move |buf| {
                if !is_complete(buf) {
                    return;
                }
                if let Some(img) = unsafe { buf.image_buffer() } {
                    *s2.0.lock().unwrap() = Some(Frame(img, Instant::now()));
                    s2.1.notify_one();
                }
            }),
        )
        .map_err(|e| anyhow!("{e}"))?;
        Ok(VideoSource { stream, slot, enc, last: None, cursor: cursor::Watcher::default() })
    }

    /// Wartet kurz auf ein neues Bild. `can_send` = es gibt einen Empfänger; `force` = Keyframe nötig.
    pub fn poll(&mut self, can_send: bool, force: bool, cu: &mut CursorUpdate) -> Result<Option<Encoded>> {
        self.cursor.poll(cu);
        if let Some(e) = self.stream.stopped() {
            return Err(anyhow!("macOS hat die Bildschirmaufnahme beendet: {e}"));
        }
        let new = {
            let g = self.slot.0.lock().unwrap();
            let (mut g, _) = self.slot.1.wait_timeout_while(g, Duration::from_millis(8), |f| f.is_none()).unwrap();
            g.take()
        };
        let fresh = new.is_some();
        if fresh {
            self.last = new;
        }
        if !can_send || !(fresh || force) {
            return Ok(None);
        }
        let Some(Frame(img, at)) = &self.last else { return Ok(None) };
        let t0 = Instant::now();
        let captured_at = if fresh { *at } else { t0 };
        let Some((data, keyframe)) = self.enc.encode(img, force)? else { return Ok(None) };
        Ok(Some(Encoded { data, keyframe, captured_at, encode_us: t0.elapsed().as_micros() as u32 }))
    }
}

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOPMAssertionCreateWithName(kind: &CFString, level: u32, name: &CFString, id: *mut u32) -> i32;
    fn IOPMAssertionRelease(id: u32) -> i32;
    fn IOPMAssertionDeclareUserActivity(name: &CFString, kind: u32, id: *mut u32) -> i32;
}

/// Hält Computer (und auf Wunsch Bildschirm) wach, solange der Wert lebt; weckt einen schlafenden Bildschirm.
pub struct Awake(u32);

impl Awake {
    pub fn new(display: bool) -> Awake {
        let name = CFString::from_str("Zenview");
        let kind = CFString::from_str(if display { "PreventUserIdleDisplaySleep" } else { "PreventUserIdleSystemSleep" });
        let mut id = 0;
        unsafe {
            if display {
                let mut act = 0;
                IOPMAssertionDeclareUserActivity(&name, 0, &mut act);
                for _ in 0..20 {
                    if !CGDisplayIsAsleep(CGMainDisplayID()) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
            IOPMAssertionCreateWithName(&kind, 255, &name, &mut id);
        }
        Awake(id)
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        unsafe { IOPMAssertionRelease(self.0) };
    }
}

/// Darf Zenview den Bildschirm aufnehmen? (fragt nicht nach)
pub fn can_capture() -> bool {
    CGPreflightScreenCaptureAccess()
}

/// Hinweis für den Gast, falls Steuern hier (noch) nicht geht.
pub fn control_note() -> Option<String> {
    (!can_control()).then(|| "Steuern geht noch nicht: am Mac fehlt die Erlaubnis „Bedienungshilfen“ (dort in Zenview unter „Dieser Mac“)".into())
}
