//! Stream-Dashboard am Mac: eine Ansicht über dem Bild, gezeichnet mit AppKit. Aufbau (`dash_layout`) und Logik
//! (`dash_state`) sind dieselben wie unter Windows.

use crate::dash_layout::{self as lay, Action, Icon, Item, Kind, Layout, R};
use crate::dash_state::{activate, save_volume, set_volume, view, Dash};
pub use crate::dash_state::DashInfo;
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{NSDictionary, NSRunLoop, NSRunLoopCommonModes, NSString, NSTimer};
use std::cell::{Cell, RefCell};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use zenview_proto::theme::{self, Rgb, BAD, OK, TEXT, WARN};

struct Ivars {
    d: Arc<Dash>,
    timer: RefCell<Option<Retained<NSTimer>>>,
    last_draw: Cell<Option<Instant>>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "ZenviewDashboardView"]
    #[ivars = Ivars]
    struct Panel;

    impl Panel {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _e: Option<&NSEvent>) -> bool {
            true
        }
        #[unsafe(method(resetCursorRects))]
        fn reset_cursor_rects(&self) {
            self.addCursorRect_cursor(self.bounds(), &NSCursor::arrowCursor());
        }
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _r: CGRect) {
            self.paint();
        }
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, e: &NSEvent) {
            let (x, y) = self.point(e);
            let d = &self.ivars().d;
            if self.opened() {
                let l = self.layout_items();
                if let Some(it) = lay::hit(&l, x, y).map(|i| &l.items[i]) {
                    if it.action == Action::Volume && it.enabled {
                        d.inner.lock().unwrap().drag = true;
                        set_volume(d, lay::slider_value(it.rect, x));
                    }
                }
            }
        }
        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, e: &NSEvent) {
            let (x, _) = self.point(e);
            let d = &self.ivars().d;
            if d.inner.lock().unwrap().drag {
                if let Some(sl) = self.layout_items().items.iter().find(|i| i.action == Action::Volume) {
                    set_volume(d, lay::slider_value(sl.rect, x));
                }
            }
        }
        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, e: &NSEvent) {
            let (x, y) = self.point(e);
            let d = &self.ivars().d;
            if std::mem::replace(&mut d.inner.lock().unwrap().drag, false) {
                save_volume(d);
            } else if !self.opened() {
                d.set_open(true);
            } else {
                let l = self.layout_items();
                if let Some(i) = lay::hit(&l, x, y) {
                    if l.items[i].enabled {
                        activate(d, l.items[i].action, i);
                    }
                }
            }
            self.setNeedsDisplay(true);
        }
        #[unsafe(method(rightMouseUp:))]
        fn right_mouse_up(&self, _e: &NSEvent) {
            self.ivars().d.set_open(false);
        }
        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, e: &NSEvent) {
            let d = &self.ivars().d;
            let sh = &d.info.shared;
            let dy = e.scrollingDeltaY();
            if self.opened() && sh.primary && sh.audio_available && dy != 0.0 {
                let cur = if sh.muted.load(Ordering::Relaxed) { 0 } else { sh.volume.load(Ordering::Relaxed) };
                let v = if e.hasPreciseScrollingDeltas() { (cur as f64 + dy.clamp(-4.0, 4.0)).clamp(0.0, 100.0) as u8 } else { lay::wheel_volume(cur, dy as i32) };
                set_volume(d, v);
                save_volume(d);
            }
        }
    }
);

fn col(c: Rgb, a: f64) -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(c.0 as f64 / 255.0, c.1 as f64 / 255.0, c.2 as f64 / 255.0, a)
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t.clamp(0.0, 1.0)).round() as u8;
    (m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

fn cg(r: R) -> CGRect {
    CGRect::new(CGPoint::new(r.l as f64, r.t as f64), CGSize::new(r.w() as f64, r.h() as f64))
}

fn round(r: CGRect, radius: f64, c: &NSColor) {
    c.setFill();
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(r, radius, radius).fill();
}

fn dot(x: f64, y: f64, rad: f64, c: &NSColor) {
    round(CGRect::new(CGPoint::new(x - rad, y - rad), CGSize::new(rad * 2.0, rad * 2.0)), rad, c);
}

#[derive(Clone, Copy, PartialEq)]
enum Align {
    Left,
    Center,
    Right,
}

/// Einzeiliger Text, senkrecht mittig im Rechteck, bei Platzmangel mit „…“ gekürzt.
fn text(s: &str, r: CGRect, size: f64, bold: bool, c: &NSColor, align: Align) {
    if s.is_empty() || r.size.width <= 2.0 {
        return;
    }
    let font = NSFont::systemFontOfSize_weight(size, if bold { unsafe { NSFontWeightSemibold } } else { unsafe { NSFontWeightRegular } });
    let p = NSMutableParagraphStyle::new();
    p.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    p.setAlignment(match align {
        Align::Left => NSTextAlignment::Left,
        Align::Center => NSTextAlignment::Center,
        Align::Right => NSTextAlignment::Right,
    });
    let attrs = unsafe {
        NSDictionary::from_slices(&[NSFontAttributeName, NSForegroundColorAttributeName, NSParagraphStyleAttributeName], &[AsRef::<AnyObject>::as_ref(&*font), AsRef::<AnyObject>::as_ref(c), AsRef::<AnyObject>::as_ref(&*p)])
    };
    let s = NSString::from_str(s);
    unsafe {
        let h = s.sizeWithAttributes(Some(&attrs)).height;
        let r = CGRect::new(CGPoint::new(r.origin.x, r.origin.y + (r.size.height - h) / 2.0), CGSize::new(r.size.width, h));
        s.drawInRect_withAttributes(r, Some(&attrs));
    }
}

fn icon(i: Icon, at: CGPoint, size: f64, c: &NSColor) {
    let Some(img) = NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(i.sf_symbol()), None) else { return };
    let conf = NSImageSymbolConfiguration::configurationWithPointSize_weight(size, unsafe { NSFontWeightRegular })
        .configurationByApplyingConfiguration(&NSImageSymbolConfiguration::configurationWithHierarchicalColor(c));
    let img = img.imageWithSymbolConfiguration(&conf).unwrap_or(img);
    let s = img.size();
    unsafe {
        img.drawInRect_fromRect_operation_fraction_respectFlipped_hints(CGRect::new(at, s), CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(0.0, 0.0)), NSCompositingOperation::SourceOver, 1.0, true, None);
    }
}

const CAPSULE: (f64, f64) = (160.0, 28.0);

impl Panel {
    fn point(&self, e: &NSEvent) -> (i32, i32) {
        let p = self.convertPoint_fromView(e.locationInWindow(), None);
        (p.x as i32, p.y as i32)
    }

    fn opened(&self) -> bool {
        self.ivars().d.inner.lock().unwrap().open >= 0.5
    }

    fn layout_items(&self) -> Layout {
        let w = unsafe { self.superview() }.map(|v| v.bounds().size.width).unwrap_or(900.0);
        lay::build(&view(&self.ivars().d), w as i32, 1.0)
    }

    /// Alle 1/60 s: Größe und Lage nachführen; neu zeichnen nur, wenn sich etwas bewegt oder Zahlen veraltet sind.
    fn tick(&self) {
        let d = &self.ivars().d;
        let (Some(win), Some(sup)) = (self.window(), unsafe { self.superview() }) else { return };
        if d.stop.load(Ordering::SeqCst) {
            return;
        }
        let m = self.convertPoint_fromView(win.mouseLocationOutsideOfEventStream(), None);
        let b = self.bounds();
        let inside = m.x >= 0.0 && m.y >= 0.0 && m.x < b.size.width && m.y < b.size.height;
        let was = d.inner.lock().unwrap().open;
        let open = d.step(inside);
        {
            let hit = (inside && open >= 0.5).then(|| lay::hit(&self.layout_items(), m.x as i32, m.y as i32)).flatten();
            let mut g = d.inner.lock().unwrap();
            if g.hover != hit || g.capsule_hover != (inside && open < 0.5) {
                g.hover = hit;
                g.capsule_hover = inside && open < 0.5;
                self.setNeedsDisplay(true);
            }
        }
        let (gw, gh) = if open > 0.01 {
            let l = self.layout_items();
            (l.w as f64, l.h as f64)
        } else {
            CAPSULE
        };
        let e = 1.0 - (1.0 - open as f64).powi(3);
        let (w, h) = ((CAPSULE.0 + (gw - CAPSULE.0) * e).round(), (CAPSULE.1 + (gh - CAPSULE.1) * e).round());
        let s = sup.bounds().size;
        let x = ((s.width - w) / 2.0).round();
        let y = if sup.isFlipped() { 10.0 } else { s.height - h - 10.0 };
        let f = CGRect::new(CGPoint::new(x, y), CGSize::new(w, h));
        if self.frame() != f {
            self.setFrame(f);
            win.invalidateCursorRectsForView(self);
            self.setNeedsDisplay(true);
        }
        let due = self.ivars().last_draw.get().map(|t| t.elapsed() > Duration::from_millis(if open > 0.5 { 60 } else { 400 })).unwrap_or(true);
        if was != open || due {
            self.setAlphaValue(0.72 + 0.26 * e);
            self.setNeedsDisplay(true);
        }
    }

    fn paint(&self) {
        let d = &self.ivars().d;
        self.ivars().last_draw.set(Some(Instant::now()));
        let (open, hover, flash, drag, hot) = {
            let g = d.inner.lock().unwrap();
            (g.open, g.hover, g.flash.clone(), g.drag, g.capsule_hover)
        };
        let v = view(d);
        let b = self.bounds();
        round(b, 14.0, &col(theme::border(), 1.0));
        round(CGRect::new(CGPoint::new(1.0, 1.0), CGSize::new(b.size.width - 2.0, b.size.height - 2.0)), 13.0, &col(theme::surface(), 1.0));
        let live = if v.live { OK } else { WARN };
        if open < 0.5 {
            let a = 1.0 - open as f64 / 0.5;
            let cy = b.size.height / 2.0;
            dot(16.0, cy, 4.0, &col(live, a.max(0.3)));
            let label = if v.live { format!("{:.0} fps · {:.0} ms", v.fps, v.latency_ms) } else { "verbinde …".to_string() };
            let c = col(if hot { TEXT } else { theme::muted() }, a);
            text(&label, CGRect::new(CGPoint::new(28.0, 0.0), CGSize::new(b.size.width - 50.0, b.size.height)), 12.5, true, &c, Align::Left);
            text("▾", CGRect::new(CGPoint::new(b.size.width - 26.0, 0.0), CGSize::new(18.0, b.size.height)), 12.0, false, &c, Align::Center);
            return;
        }
        let a = ((open as f64 - 0.5) / 0.5).clamp(0.0, 1.0);
        let l = self.layout_items();
        let h = cg(l.head);
        dot(h.origin.x + 5.0, h.origin.y + h.size.height / 2.0, 4.0, &col(live, a));
        let title = if v.live { v.host.clone() } else { format!("Warte auf Bild von {} …", v.host) };
        text(&title, CGRect::new(CGPoint::new(h.origin.x + 18.0, h.origin.y), CGSize::new(h.size.width - 200.0, h.size.height)), 15.0, true, &col(TEXT, a), Align::Left);
        let stats = format!("{:.0} fps · {:.0} ms · {:.1} Mbit/s", v.fps, v.latency_ms, v.mbps);
        text(&stats, CGRect::new(CGPoint::new(h.origin.x + h.size.width - 210.0, h.origin.y), CGSize::new(206.0, h.size.height)), 12.0, false, &col(theme::muted(), a), Align::Right);
        for (i, it) in l.items.iter().enumerate() {
            let pressed = flash.iter().any(|(k, at)| *k == i && at.elapsed() < Duration::from_millis(180));
            paint_item(it, a, hover == Some(i) && it.enabled, pressed, drag);
        }
    }
}

fn paint_item(it: &Item, a: f64, hot: bool, pressed: bool, drag: bool) {
    let r = cg(it.rect);
    let base = if pressed { mix(theme::card_hot(), theme::accent(), 0.4) } else if hot { theme::card_hot() } else { theme::card() };
    let sub = |dy: f64, h: f64| CGRect::new(CGPoint::new(r.origin.x + 10.0, r.origin.y + dy), CGSize::new(r.size.width - 16.0, h));
    let txt = if it.enabled { TEXT } else { theme::muted() };
    match it.kind {
        Kind::Heading if it.label.is_empty() => text(&it.sub, r, 12.0, false, &col(WARN, a), Align::Left),
        Kind::Heading => {
            text(&it.label, r, 12.0, false, &col(theme::muted(), a), Align::Left);
            text(&it.sub, r, 12.5, true, &col(TEXT, a), Align::Right);
        }
        Kind::Tile => {
            round(r, 10.0, &col(base, a));
            let c = if !it.enabled { mix(base, theme::muted(), 0.6) } else if it.on { mix(TEXT, theme::accent(), 0.35) } else { theme::muted() };
            icon(it.icon, CGPoint::new(r.origin.x + 10.0, r.origin.y + 9.0), 15.0, &col(c, a));
            if it.value >= 0.0 {
                let t = CGRect::new(CGPoint::new(r.origin.x + 42.0, r.origin.y + 16.0), CGSize::new(r.size.width - 52.0, 5.0));
                round(t, 2.5, &col(mix(base, theme::bg(), 0.6), a));
                round(CGRect::new(t.origin, CGSize::new(t.size.width * it.value.clamp(0.0, 1.0) as f64, 5.0)), 2.5, &col(theme::accent(), a));
            }
            text(&it.label, sub(32.0, 15.0), 12.5, true, &col(txt, a), Align::Left);
            text(&it.sub, sub(46.0, 14.0), 11.0, false, &col(theme::muted(), a), Align::Left);
            if it.on {
                round(CGRect::new(CGPoint::new(r.origin.x + 10.0, r.origin.y + r.size.height - 3.0), CGSize::new(r.size.width - 20.0, 2.0)), 1.0, &col(theme::accent(), a));
            }
        }
        Kind::Chip => {
            if it.on {
                round(r, 9.0, &col(theme::accent(), a));
                round(CGRect::new(CGPoint::new(r.origin.x + 1.0, r.origin.y + 1.0), CGSize::new(r.size.width - 2.0, r.size.height - 2.0)), 8.0, &col(theme::accent_dim(), a));
            } else {
                round(r, 9.0, &col(base, a));
            }
            let c = if !it.enabled && !it.on { theme::muted() } else { TEXT };
            if it.sub.is_empty() || it.action == Action::Close {
                text(&it.label, r, 12.5, true, &col(c, a), Align::Center);
            } else {
                text(&it.label, sub(6.0, r.size.height / 2.0 - 5.0), 12.5, true, &col(c, a), Align::Center);
                text(&it.sub, sub(r.size.height / 2.0 + 1.0, r.size.height / 2.0 - 6.0), 11.0, false, &col(theme::muted(), a), Align::Center);
            }
        }
        Kind::Slider => {
            let cy = r.origin.y + r.size.height / 2.0;
            let k = r.size.height / 2.0;
            let (x0, w) = (r.origin.x + k, r.size.width - 2.0 * k);
            let x = w * it.value.clamp(0.0, 1.0) as f64;
            round(CGRect::new(CGPoint::new(x0, cy - 3.0), CGSize::new(w, 6.0)), 3.0, &col(theme::border(), a));
            round(CGRect::new(CGPoint::new(x0, cy - 3.0), CGSize::new(x, 6.0)), 3.0, &col(theme::accent(), a));
            dot(x0 + x, cy, if drag { 9.0 } else { 8.0 }, &col(TEXT, a));
        }
        Kind::Button => {
            round(r, 9.0, &col(if hot { theme::accent() } else { theme::accent_dim() }, a));
            text(&it.label, r, 12.5, true, &col(txt, a), Align::Center);
        }
        Kind::Danger => {
            round(r, 9.0, &col(mix(theme::card(), BAD, if hot { 0.55 } else { 0.3 }), a));
            text(&it.label, r, 12.5, true, &col(TEXT, a), Align::Center);
        }
    }
}

pub struct Dashboard {
    panel: Retained<Panel>,
}

impl Dashboard {
    /// Muss auf dem Haupt-Thread laufen (dort laufen alle Fenster).
    pub fn start(info: DashInfo) -> Dashboard {
        let mtm = MainThreadMarker::new().expect("Haupt-Thread");
        let sup = unsafe { &*(info.video as *const NSView) };
        let iv = Ivars { d: Dash::new(info), timer: RefCell::new(None), last_draw: Cell::new(None) };
        let panel = Panel::alloc(mtm).set_ivars(iv);
        let f = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(CAPSULE.0, CAPSULE.1));
        let panel: Retained<Panel> = unsafe { msg_send![super(panel), initWithFrame: f] };
        panel.setWantsLayer(true);
        sup.addSubview(&panel);
        let p2 = panel.clone();
        let block = RcBlock::new(move |_t: std::ptr::NonNull<NSTimer>| p2.tick());
        let timer = unsafe { NSTimer::timerWithTimeInterval_repeats_block(1.0 / 60.0, true, &block) };
        unsafe { NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
        *panel.ivars().timer.borrow_mut() = Some(timer);
        Dashboard { panel }
    }

    pub fn is_open(&self) -> bool {
        self.panel.ivars().d.is_open()
    }

    pub fn toggle_pin(&self) {
        let d = &self.panel.ivars().d;
        d.set_open(!d.is_open());
    }

    /// Liegt der Punkt (physische Pixel im Fenster, von oben links) über dem Dashboard?
    pub fn covers(&self, x: f64, y: f64) -> bool {
        let k = self.panel.window().map(|w| w.backingScaleFactor()).unwrap_or(1.0);
        let f = self.panel.frame();
        let (px, py) = (x / k, y / k);
        px >= f.origin.x && px < f.origin.x + f.size.width && (10.0..10.0 + f.size.height).contains(&py)
    }
}

impl Drop for Dashboard {
    fn drop(&mut self) {
        self.panel.ivars().d.stop.store(true, Ordering::SeqCst);
        // Der Zeitgeber hält die Ansicht fest – erst ihn lösen, dann kann sie verschwinden.
        if let Some(t) = self.panel.ivars().timer.borrow_mut().take() {
            t.invalidate();
        }
        self.panel.removeFromSuperview();
    }
}
