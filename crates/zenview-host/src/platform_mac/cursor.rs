//! Aussehen des Mauszeigers beobachten und als BGRA-Bild an den Client geben.

use crate::CursorUpdate;
use objc2::rc::autoreleasepool;
use objc2_app_kit::NSCursor;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::*;
use std::time::{Duration, Instant};
use zenview_proto::control::CursorShape;

#[derive(Default)]
pub struct Watcher {
    last: Option<Instant>,
    shown: Option<(u32, u32, Vec<u8>)>,
}

impl Watcher {
    pub fn poll(&mut self, cu: &mut CursorUpdate) {
        if self.last.map(|t| t.elapsed() < Duration::from_millis(80)).unwrap_or(false) {
            return;
        }
        self.last = Some(Instant::now());
        let Some(s) = autoreleasepool(|_| current()) else { return };
        if self.shown.as_ref().map(|(x, y, px)| (*x, *y) == (s.hot_x, s.hot_y) && *px == s.bgra).unwrap_or(false) {
            return;
        }
        self.shown = Some((s.hot_x, s.hot_y, s.bgra.clone()));
        cu.shape = Some(s);
    }
}

fn current() -> Option<CursorShape> {
    #[allow(deprecated)]
    let c = NSCursor::currentSystemCursor()?;
    let (img, hot) = (c.image(), c.hotSpot());
    let size = img.size();
    let (w, h) = (size.width.ceil() as u32, size.height.ceil() as u32);
    if w == 0 || h == 0 || w > 256 || h > 256 {
        return None;
    }
    let cg = unsafe { img.CGImageForProposedRect_context_hints(std::ptr::null_mut(), None, None) }?;
    let mut px = vec![0u8; (w * h * 4) as usize];
    let info = CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0;
    {
        let cs = CGColorSpace::new_device_rgb()?;
        let ctx = unsafe { CGBitmapContextCreate(px.as_mut_ptr().cast(), w as usize, h as usize, 8, w as usize * 4, Some(&cs), info) }?;
        CGContext::draw_image(Some(&ctx), CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(w as f64, h as f64)), Some(&cg));
    }
    // Das Protokoll erwartet nicht vormultiplizierte Farben.
    for p in px.chunks_exact_mut(4) {
        let a = p[3] as u32;
        if a > 0 && a < 255 {
            for c in &mut p[..3] {
                *c = (*c as u32 * 255 / a).min(255) as u8;
            }
        }
    }
    Some(CursorShape { width: w, height: h, hot_x: (hot.x.max(0.0) as u32).min(w - 1), hot_y: (hot.y.max(0.0) as u32).min(h - 1), bgra: px })
}
