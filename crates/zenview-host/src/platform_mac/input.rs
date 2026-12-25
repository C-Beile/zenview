//! Eingaben des Gastes ausführen (CGEvent). Braucht die Erlaubnis „Bedienungshilfen“, sonst verwirft macOS alles.

use objc2_core_foundation::{CFRetained, CGPoint, CGRect};
use objc2_core_graphics::*;
use std::collections::HashSet;
use std::time::{Duration, Instant};
use zenview_proto::control::{InputEvent, MonitorInfo, MouseButton};
use zenview_proto::keys::scancode_to_mac;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> bool;
}
#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn LMGetKbdType() -> u8;
    fn KBGetLayoutType(kind: i16) -> u32;
}

pub fn can_control() -> bool {
    unsafe { AXIsProcessTrusted() }
}

/// Hat der Mac eine ISO-Tastatur (z. B. deutsch)?
fn iso_keyboard() -> bool {
    unsafe { KBGetLayoutType(LMGetKbdType() as i16) == u32::from_be_bytes(*b"ISO ") }
}

const CAPS: u64 = 0x1_0000;

/// Umschalttaste → (Sammelbit, gerätespezifisches Bit)
fn modifier(vk: u16) -> Option<(u64, u64)> {
    Some(match vk {
        0x38 => (0x2_0000, 0x02),
        0x3C => (0x2_0000, 0x04),
        0x3B => (0x4_0000, 0x01),
        0x3E => (0x4_0000, 0x2000),
        0x3A => (0x8_0000, 0x20),
        0x3D => (0x8_0000, 0x40),
        0x37 => (0x10_0000, 0x08),
        0x36 => (0x10_0000, 0x10),
        _ => return None,
    })
}

/// Zusatzbits, die echte Tastaturen bei diesen Tasten mitschicken (Pfeile, F-Tasten, Ziffernblock).
fn key_class(vk: u16) -> u64 {
    match vk {
        0x7B..=0x7E => 0xA0_0000,
        0x73 | 0x74 | 0x75 | 0x77 | 0x79 | 0x72 => 0x80_0000,
        0x7A | 0x78 | 0x63 | 0x76 | 0x60 | 0x61 | 0x62 | 0x64 | 0x65 | 0x6D | 0x67 | 0x6F | 0x69 | 0x6B | 0x71 => 0x80_0000,
        0x41 | 0x43 | 0x45 | 0x47 | 0x4B | 0x4C | 0x4E | 0x51..=0x59 | 0x5B | 0x5C => 0x20_0000,
        _ => 0,
    }
}

pub struct Injector {
    allow_input: bool,
    blocked: bool,
    mon: MonitorInfo,
    src: Option<CFRetained<CGEventSource>>,
    iso: bool,
    keys: HashSet<u16>,
    caps: bool,
    buttons: Vec<MouseButton>,
    /// Letzter Klick (Taste, Zeit, Ort, Anzahl) – macOS will Doppelklicks ausdrücklich gezählt haben.
    click: Option<(MouseButton, Instant, CGPoint, i64)>,
    scroll: (f64, f64),
    warned: bool,
}
unsafe impl Send for Injector {}

fn number(b: MouseButton) -> u32 {
    match b {
        MouseButton::Left => 0,
        MouseButton::Right => 1,
        MouseButton::Middle => 2,
        MouseButton::X1 => 3,
        MouseButton::X2 => 4,
    }
}

impl Injector {
    /// Gamepads gibt es am Mac-Host nicht (dafür wäre ein Treiber mit Apple-Freigabe nötig).
    pub fn new(m: &MonitorInfo, allow_input: bool, _allow_gamepad: bool) -> Injector {
        Injector {
            allow_input,
            blocked: false,
            mon: m.clone(),
            src: CGEventSource::new(CGEventSourceStateID::HIDSystemState),
            iso: iso_keyboard(),
            keys: HashSet::new(),
            caps: false,
            buttons: Vec::new(),
            click: None,
            scroll: (0.0, 0.0),
            warned: false,
        }
    }

    pub fn set_blocked(&mut self, b: bool) {
        self.blocked = b;
    }

    fn flags(&self) -> u64 {
        let f = self.keys.iter().filter_map(|k| modifier(*k)).fold(0, |a, (x, y)| a | x | y);
        f | if self.caps { CAPS } else { 0 } | 0x100
    }

    fn post(&self, ev: Option<CFRetained<CGEvent>>, extra: u64) {
        let Some(ev) = ev else { return };
        CGEvent::set_flags(Some(&ev), CGEventFlags(self.flags() | extra));
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&ev));
    }

    fn key(&mut self, vk: u16, down: bool) {
        if vk == 0x39 {
            // Feststelltaste: künstliche Ereignisse schalten sie nicht um, deshalb merken wir uns den Zustand selbst.
            if down && !self.keys.contains(&vk) {
                self.caps = !self.caps;
            }
        }
        let repeat = down && self.keys.contains(&vk);
        if repeat && modifier(vk).is_some() {
            return;
        }
        if down {
            self.keys.insert(vk);
        } else {
            self.keys.remove(&vk);
        }
        let ev = CGEvent::new_keyboard_event(self.src.as_deref(), vk, down);
        if repeat {
            CGEvent::set_integer_value_field(ev.as_deref(), CGEventField::KeyboardEventAutorepeat, 1);
        }
        self.post(ev, key_class(vk));
    }

    fn mouse_move(&self, to: CGPoint, delta: (i64, i64)) {
        let (kind, btn) = match self.buttons.last() {
            Some(MouseButton::Left) => (CGEventType::LeftMouseDragged, 0),
            Some(MouseButton::Right) => (CGEventType::RightMouseDragged, 1),
            Some(b) => (CGEventType::OtherMouseDragged, number(*b)),
            None => (CGEventType::MouseMoved, 0),
        };
        let ev = CGEvent::new_mouse_event(self.src.as_deref(), kind, to, CGMouseButton(btn));
        CGEvent::set_integer_value_field(ev.as_deref(), CGEventField::MouseEventDeltaX, delta.0);
        CGEvent::set_integer_value_field(ev.as_deref(), CGEventField::MouseEventDeltaY, delta.1);
        self.post(ev, 0);
    }

    fn here() -> CGPoint {
        CGEvent::location(CGEvent::new(None).as_deref())
    }

    fn button(&mut self, b: MouseButton, down: bool) {
        let at = Self::here();
        let n = match self.click {
            Some((lb, t, p, n)) if lb == b && t.elapsed() < Duration::from_millis(500) && (p.x - at.x).abs() < 5.0 && (p.y - at.y).abs() < 5.0 => if down { n + 1 } else { n },
            Some((lb, _, _, n)) if lb == b && !down => n,
            _ => 1,
        };
        if down {
            self.click = Some((b, Instant::now(), at, n));
            self.buttons.retain(|x| *x != b);
            self.buttons.push(b);
        } else {
            self.buttons.retain(|x| *x != b);
        }
        let kind = match (b, down) {
            (MouseButton::Left, true) => CGEventType::LeftMouseDown,
            (MouseButton::Left, false) => CGEventType::LeftMouseUp,
            (MouseButton::Right, true) => CGEventType::RightMouseDown,
            (MouseButton::Right, false) => CGEventType::RightMouseUp,
            (_, true) => CGEventType::OtherMouseDown,
            (_, false) => CGEventType::OtherMouseUp,
        };
        let ev = CGEvent::new_mouse_event(self.src.as_deref(), kind, at, CGMouseButton(number(b)));
        CGEvent::set_integer_value_field(ev.as_deref(), CGEventField::MouseEventClickState, n);
        self.post(ev, 0);
    }

    pub fn apply(&mut self, ev: &InputEvent) {
        if matches!(ev, InputEvent::ReleaseAll) {
            return self.release_all();
        }
        if self.blocked || !self.allow_input {
            return;
        }
        if !self.warned && !can_control() {
            self.warned = true;
            log::warn!("Steuern nicht möglich: macOS erlaubt es Zenview noch nicht (Systemeinstellungen → Datenschutz & Sicherheit → Bedienungshilfen)");
        }
        match ev {
            InputEvent::MouseAbs { x, y } => {
                let m = &self.mon;
                let to = CGPoint::new(m.x as f64 + x.clamp(0.0, 1.0) as f64 * (m.width as f64 - 1.0), m.y as f64 + y.clamp(0.0, 1.0) as f64 * (m.height as f64 - 1.0));
                let old = Self::here();
                self.mouse_move(to, ((to.x - old.x) as i64, (to.y - old.y) as i64));
            }
            InputEvent::MouseRel { dx, dy } => {
                let old = Self::here();
                let to = keep_on_screen(old, CGPoint::new(old.x + *dx as f64, old.y + *dy as f64));
                self.mouse_move(to, (*dx as i64, *dy as i64));
            }
            InputEvent::MouseButton { button, down } => self.button(*button, *down),
            InputEvent::Wheel { dx, dy } => {
                // Eine Raste (120) ≈ 60 Punkte; Reste aufheben, damit feines Scrollen nicht verloren geht.
                self.scroll.0 += *dx as f64 * 0.5;
                self.scroll.1 += *dy as f64 * 0.5;
                let (ix, iy) = (self.scroll.0.trunc(), self.scroll.1.trunc());
                self.scroll.0 -= ix;
                self.scroll.1 -= iy;
                if ix != 0.0 || iy != 0.0 {
                    let ev = CGEvent::new_scroll_wheel_event2(self.src.as_deref(), CGScrollEventUnit::Pixel, 2, iy as i32, -(ix as i32), 0);
                    self.post(ev, 0);
                }
            }
            InputEvent::Key { scancode, extended, down } => {
                if let Some(vk) = scancode_to_mac(*scancode, *extended, self.iso) {
                    self.key(vk, *down);
                }
            }
            InputEvent::Gamepad(_) | InputEvent::ReleaseAll => {}
        }
    }

    /// Lässt alle gedrückten Tasten/Maustasten los (Verbindungsende, Fokusverlust).
    pub fn release_all(&mut self) {
        // Umschalttasten zuletzt
        let mut keys: Vec<u16> = self.keys.iter().copied().collect();
        keys.sort_by_key(|k| modifier(*k).is_some());
        for k in keys {
            self.key(k, false);
        }
        for b in self.buttons.clone() {
            self.button(b, false);
        }
    }
}

impl Drop for Injector {
    fn drop(&mut self) {
        self.release_all();
    }
}

/// Der Zeiger darf nur dort landen, wo ein Bildschirm ist; sonst an den Rand des bisherigen.
fn keep_on_screen(old: CGPoint, to: CGPoint) -> CGPoint {
    let rects: Vec<CGRect> = super::display_ids().into_iter().map(|id| CGDisplayBounds(id)).collect();
    let inside = |r: &CGRect, p: &CGPoint| p.x >= r.origin.x && p.x < r.origin.x + r.size.width && p.y >= r.origin.y && p.y < r.origin.y + r.size.height;
    if rects.is_empty() || rects.iter().any(|r| inside(r, &to)) {
        return to;
    }
    let r = rects.iter().find(|r| inside(r, &old)).unwrap_or(&rects[0]);
    CGPoint::new(to.x.clamp(r.origin.x, r.origin.x + r.size.width - 1.0), to.y.clamp(r.origin.y, r.origin.y + r.size.height - 1.0))
}
