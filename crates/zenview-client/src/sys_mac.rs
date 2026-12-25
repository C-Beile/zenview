//! macOS-Teil des Stream-Fensters: Bild über AVSampleBufferDisplayLayer (decodiert in Hardware und zeigt sofort an),
//! Tastencodes, Bildschirmdaten.
// `sampleBufferRenderer` als Ersatz gibt es erst ab macOS 14; wir unterstützen ab 13.
#![allow(deprecated)]

use anyhow::{anyhow, bail, Result};
use objc2::rc::{autoreleasepool, Retained};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSScreen, NSView};
use objc2_av_foundation::{AVLayerVideoGravityResizeAspect, AVQueuedSampleBufferRenderingStatus, AVSampleBufferDisplayLayer};
use objc2_core_foundation::{CFBoolean, CFMutableDictionary, CFRetained, CFString, CFType, CGPoint, CGRect, CGSize};
use objc2_core_graphics::CGColor;
use objc2_core_media::*;
use objc2_quartz_core::{CAAutoresizingMask, CATransaction};
use std::ptr::{null, null_mut, NonNull};
use winit::event_loop::EventLoopBuilder;
use winit::keyboard::{NativeKeyCode, PhysicalKey};
use winit::platform::macos::EventLoopBuilderExtMacOS;
use winit::platform::scancode::PhysicalKeyExtScancode;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;
use zenview_proto::{h264, keys};

pub const META_KEY: &str = "Cmd-Taste";

pub fn init_process() {}

pub fn configure_event_loop<T>(b: &mut EventLoopBuilder<T>) {
    // Ohne das Standardmenü: sonst würden Cmd+Q, Cmd+H … hier wirken statt am Host.
    b.with_default_menu(false).with_activate_ignoring_other_apps(true);
}

pub fn screen_info() -> (f32, (i32, i32)) {
    let Some(s) = MainThreadMarker::new().and_then(NSScreen::mainScreen) else { return (1.0, (1440, 900)) };
    let k = s.backingScaleFactor();
    let f = s.frame().size;
    (k as f32, ((f.width * k) as i32, (f.height * k) as i32))
}

/// Zeiger auf die NSView des Fensters
pub fn window_id(w: &Window) -> Result<isize> {
    match w.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::AppKit(h)) => Ok(h.ns_view.as_ptr() as isize),
        _ => Err(anyhow!("kein AppKit-Fenster")),
    }
}

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn LMGetKbdType() -> u8;
    fn KBGetLayoutType(kind: i16) -> u32;
}

/// Taste → (Scancode, erweitert). `cmd_as_ctrl`: Cmd wirkt am Host wie Strg.
pub fn scancode(key: PhysicalKey, cmd_as_ctrl: bool) -> Option<(u16, bool)> {
    let vk = match key {
        // Die Taste links neben der 1 kennt winit auf ISO-Tastaturen nur als Rohcode.
        PhysicalKey::Unidentified(NativeKeyCode::MacOS(v)) => v,
        k => k.to_scancode()? as u16,
    };
    let iso = unsafe { KBGetLayoutType(LMGetKbdType() as i16) == u32::from_be_bytes(*b"ISO ") };
    let k = keys::mac_to_scancode(vk, iso)?;
    Some(if cmd_as_ctrl { keys::swap_cmd_ctrl(k) } else { k })
}

/// Scrollen (physische Pixel) → Einheiten von 1/120 Raste.
pub fn wheel_units_per_pixel(scale: f64) -> f64 {
    2.0 / scale.max(1.0)
}

/// Anzeigeebene im Fenster. AVSampleBufferDisplayLayer darf von einem Hintergrund-Thread gefüttert werden.
#[derive(Clone)]
pub struct VideoOut(Retained<AVSampleBufferDisplayLayer>);
unsafe impl Send for VideoOut {}
unsafe impl Sync for VideoOut {}

fn rect(w: u32, h: u32, scale: f64) -> CGRect {
    CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(w as f64 / scale, h as f64 / scale))
}

impl VideoOut {
    pub fn new(w: &Window, _stream: (u32, u32), size: (u32, u32), _vsync: bool) -> Result<VideoOut> {
        unsafe {
            let view = &*(window_id(w)? as *const NSView);
            view.setWantsLayer(true);
            let root = view.layer().ok_or_else(|| anyhow!("Fenster ohne Grafikebene"))?;
            let black = CGColor::new_generic_gray(0.0, 1.0);
            root.setBackgroundColor(Some(&black));
            let l = AVSampleBufferDisplayLayer::new();
            if let Some(g) = AVLayerVideoGravityResizeAspect {
                l.setVideoGravity(g);
            }
            l.setFrame(rect(size.0, size.1, w.scale_factor()));
            l.setAutoresizingMask(CAAutoresizingMask::LayerWidthSizable | CAAutoresizingMask::LayerHeightSizable);
            l.setZPosition(-1.0); // hinter dem Dashboard
            l.setBackgroundColor(Some(&black));
            root.addSublayer(&l);
            Ok(VideoOut(l))
        }
    }

    pub fn resize(&self, w: u32, h: u32, scale: f64) {
        CATransaction::begin();
        CATransaction::setDisableActions(true); // ohne Nachzieh-Animation
        self.0.setFrame(rect(w, h, scale));
        CATransaction::commit();
    }
}

pub struct Sink {
    out: VideoOut,
    params: Vec<Vec<u8>>,
    fmt: Option<CFRetained<CMFormatDescription>>,
}

impl Sink {
    pub fn new(out: VideoOut, _stream: (u32, u32)) -> Result<Sink> {
        Ok(Sink { out, params: Vec::new(), fmt: None })
    }

    pub fn flush(&mut self) {
        unsafe { self.out.0.flush() };
    }

    pub fn show(&mut self, data: &[u8]) -> Result<Option<Result<()>>> {
        autoreleasepool(|_| {
            let nals = h264::split_annexb(data);
            let params: Vec<Vec<u8>> = nals.iter().filter(|n| matches!(h264::nal_type(n), h264::NAL_SPS | h264::NAL_PPS)).map(|n| n.to_vec()).collect();
            if params.len() >= 2 && (params != self.params || self.fmt.is_none()) {
                self.fmt = Some(format_of(&params)?);
                self.params = params;
            }
            let Some(fmt) = &self.fmt else { bail!("noch keine Bildparameter (SPS/PPS)") };
            let key = nals.iter().any(|n| h264::nal_type(n) == h264::NAL_IDR);
            let avcc = h264::to_avcc(nals.iter().copied().filter(|n| matches!(h264::nal_type(n), 1..=5)));
            if avcc.is_empty() {
                return Ok(None);
            }
            unsafe {
                if self.out.0.status() == AVQueuedSampleBufferRenderingStatus::Failed || self.out.0.requiresFlushToResumeDecoding() {
                    let why = self.out.0.error().map(|e| e.localizedDescription().to_string()).unwrap_or_default();
                    self.out.0.flush();
                    if !key {
                        bail!("Anzeige zurückgesetzt {why}");
                    }
                }
                let s = sample(&avcc, fmt, key)?;
                self.out.0.enqueueSampleBuffer(&s);
            }
            Ok(Some(Ok(())))
        })
    }
}

fn format_of(params: &[Vec<u8>]) -> Result<CFRetained<CMFormatDescription>> {
    let ptrs: Vec<NonNull<u8>> = params.iter().map(|p| NonNull::from(&p[0])).collect();
    let sizes: Vec<usize> = params.iter().map(|p| p.len()).collect();
    let mut out: *const CMFormatDescription = null();
    let st = unsafe { CMVideoFormatDescriptionCreateFromH264ParameterSets(None, params.len(), NonNull::from(&ptrs[0]), NonNull::from(&sizes[0]), 4, NonNull::from(&mut out)) };
    match NonNull::new(out as *mut CMFormatDescription) {
        Some(p) if st == 0 => Ok(unsafe { CFRetained::from_raw(p) }),
        _ => bail!("Bildparameter unbrauchbar (Fehler {st})"),
    }
}

/// Verpackt ein Bild so, dass die Ebene es ohne Zeitplan sofort anzeigt.
unsafe fn sample(avcc: &[u8], fmt: &CMFormatDescription, key: bool) -> Result<CFRetained<CMSampleBuffer>> {
    let mut raw: *mut CMBlockBuffer = null_mut();
    let st = CMBlockBuffer::create_with_memory_block(None, null_mut(), avcc.len(), None, null(), 0, avcc.len(), kCMBlockBufferAssureMemoryNowFlag, NonNull::from(&mut raw));
    let block = match NonNull::new(raw) {
        Some(b) if st == 0 => CFRetained::from_raw(b),
        _ => bail!("kein Speicher für das Bild (Fehler {st})"),
    };
    let st = CMBlockBuffer::replace_data_bytes(NonNull::from(&avcc[0]).cast(), &block, 0, avcc.len());
    if st != 0 {
        bail!("Bilddaten nicht kopierbar (Fehler {st})");
    }
    let mut raw: *mut CMSampleBuffer = null_mut();
    let size = avcc.len();
    let st = CMSampleBuffer::create_ready(None, Some(&block), Some(fmt), 1, 0, null(), 1, &size, NonNull::from(&mut raw));
    let s = match NonNull::new(raw) {
        Some(b) if st == 0 => CFRetained::from_raw(b),
        _ => bail!("Bildpaket nicht erstellbar (Fehler {st})"),
    };
    if let Some(list) = s.sample_attachments_array(true) {
        if list.count() > 0 {
            let d = &*(list.value_at_index(0) as *const CFMutableDictionary<CFString, CFType>);
            d.set(kCMSampleAttachmentKey_DisplayImmediately, CFBoolean::new(true).as_ref());
            if !key {
                d.set(kCMSampleAttachmentKey_NotSync, CFBoolean::new(true).as_ref());
            }
        }
    }
    Ok(s)
}
