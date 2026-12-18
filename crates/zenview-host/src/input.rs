//! Eingabe-Injektion am Host: Tastatur/Maus per SendInput, Gamepad per ViGEm.

use zenview_proto::control::{GamepadState, InputEvent, MouseButton};
use std::collections::HashSet;
use windows::Win32::Foundation::RECT;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN};

pub struct Injector {
    /// Gestreamter Monitor auf dem virtuellen Desktop.
    monitor: RECT,
    keys: HashSet<(u16, bool)>,
    buttons: HashSet<u8>,
    pads: [Option<vigem_client::Xbox360Wired<std::sync::Arc<vigem_client::Client>>>; 4],
    vigem: Option<std::sync::Arc<vigem_client::Client>>,
    vigem_failed: bool,
    allow_input: bool,
    /// Vom Host in der Leiste gesperrt (zusätzlich zu den Rechten des Freundes).
    blocked: bool,
    allow_gamepad: bool,
}

fn send(inputs: &[INPUT]) {
    unsafe {
        SendInput(inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

fn mouse(dx: i32, dy: i32, data: i32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dy, mouseData: data as u32, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    }
}

fn key(scancode: u16, extended: bool, down: bool) -> INPUT {
    let mut flags = KEYEVENTF_SCANCODE;
    if extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if !down {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(0), wScan: scancode, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    }
}

fn button_flags(b: MouseButton, down: bool) -> (MOUSE_EVENT_FLAGS, i32) {
    match (b, down) {
        (MouseButton::Left, true) => (MOUSEEVENTF_LEFTDOWN, 0),
        (MouseButton::Left, false) => (MOUSEEVENTF_LEFTUP, 0),
        (MouseButton::Right, true) => (MOUSEEVENTF_RIGHTDOWN, 0),
        (MouseButton::Right, false) => (MOUSEEVENTF_RIGHTUP, 0),
        (MouseButton::Middle, true) => (MOUSEEVENTF_MIDDLEDOWN, 0),
        (MouseButton::Middle, false) => (MOUSEEVENTF_MIDDLEUP, 0),
        (MouseButton::X1, true) => (MOUSEEVENTF_XDOWN, 1),
        (MouseButton::X1, false) => (MOUSEEVENTF_XUP, 1),
        (MouseButton::X2, true) => (MOUSEEVENTF_XDOWN, 2),
        (MouseButton::X2, false) => (MOUSEEVENTF_XUP, 2),
    }
}

fn button_id(b: MouseButton) -> u8 {
    match b {
        MouseButton::Left => 0,
        MouseButton::Right => 1,
        MouseButton::Middle => 2,
        MouseButton::X1 => 3,
        MouseButton::X2 => 4,
    }
}

fn button_from_id(i: u8) -> MouseButton {
    [MouseButton::Left, MouseButton::Right, MouseButton::Middle, MouseButton::X1, MouseButton::X2][i as usize]
}

impl Injector {
    pub fn new(monitor: RECT, allow_input: bool, allow_gamepad: bool) -> Self {
        Injector { allow_input, blocked: false, allow_gamepad, monitor, keys: HashSet::new(), buttons: HashSet::new(), pads: Default::default(), vigem: None, vigem_failed: false }
    }

    pub fn set_blocked(&mut self, b: bool) {
        self.blocked = b;
    }

    pub fn apply(&mut self, ev: &InputEvent) {
        if self.blocked && !matches!(ev, InputEvent::ReleaseAll) {
            return;
        }
        let is_pad = matches!(ev, InputEvent::Gamepad(_));
        if (is_pad && !self.allow_gamepad) || (!is_pad && !matches!(ev, InputEvent::ReleaseAll) && !self.allow_input) {
            return; // vom Host gesperrt (Nur-Zuschauen bzw. kein Gamepad)
        }
        match ev {
            InputEvent::MouseAbs { x, y } => {
                let (x, y) = (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
                let w = (self.monitor.right - self.monitor.left) as f32;
                let h = (self.monitor.bottom - self.monitor.top) as f32;
                let px = self.monitor.left as f32 + x * (w - 1.0);
                let py = self.monitor.top as f32 + y * (h - 1.0);
                let (vx, vy, vw, vh) = unsafe {
                    (
                        GetSystemMetrics(SM_XVIRTUALSCREEN),
                        GetSystemMetrics(SM_YVIRTUALSCREEN),
                        GetSystemMetrics(SM_CXVIRTUALSCREEN).max(2),
                        GetSystemMetrics(SM_CYVIRTUALSCREEN).max(2),
                    )
                };
                let nx = (((px - vx as f32) * 65535.0) / (vw - 1) as f32).round() as i32;
                let ny = (((py - vy as f32) * 65535.0) / (vh - 1) as f32).round() as i32;
                send(&[mouse(nx, ny, 0, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK)]);
            }
            InputEvent::MouseRel { dx, dy } => send(&[mouse(*dx, *dy, 0, MOUSEEVENTF_MOVE)]),
            InputEvent::MouseButton { button, down } => {
                let (f, d) = button_flags(*button, *down);
                if *down {
                    self.buttons.insert(button_id(*button));
                } else {
                    self.buttons.remove(&button_id(*button));
                }
                send(&[mouse(0, 0, d, f)]);
            }
            InputEvent::Wheel { dx, dy } => {
                if *dy != 0 {
                    send(&[mouse(0, 0, *dy, MOUSEEVENTF_WHEEL)]);
                }
                if *dx != 0 {
                    send(&[mouse(0, 0, *dx, MOUSEEVENTF_HWHEEL)]);
                }
            }
            InputEvent::Key { scancode, extended, down } => {
                if *down {
                    self.keys.insert((*scancode, *extended));
                } else {
                    self.keys.remove(&(*scancode, *extended));
                }
                send(&[key(*scancode, *extended, *down)]);
            }
            InputEvent::Gamepad(s) => self.gamepad(s),
            InputEvent::ReleaseAll => self.release_all(),
        }
    }

    /// Lässt alle gedrückten Tasten/Maustasten los (Verbindungsende, Fokusverlust).
    pub fn release_all(&mut self) {
        let keys: Vec<_> = self.keys.drain().collect();
        for (sc, ext) in keys {
            send(&[key(sc, ext, false)]);
        }
        let buttons: Vec<_> = self.buttons.drain().collect();
        for b in buttons {
            let (f, d) = button_flags(button_from_id(b), false);
            send(&[mouse(0, 0, d, f)]);
        }
    }

    fn gamepad(&mut self, s: &GamepadState) {
        let i = s.index as usize;
        if i >= self.pads.len() || self.vigem_failed {
            return;
        }
        if self.vigem.is_none() {
            match vigem_client::Client::connect() {
                Ok(c) => self.vigem = Some(std::sync::Arc::new(c)),
                Err(e) => {
                    log::warn!("Gamepad nicht verfügbar: ViGEmBus-Treiber fehlt? ({e:?}) – Gamepad-Eingaben werden ignoriert.");
                    self.vigem_failed = true;
                    return;
                }
            }
        }
        if self.pads[i].is_none() {
            let mut t = vigem_client::Xbox360Wired::new(self.vigem.clone().unwrap(), vigem_client::TargetId::XBOX360_WIRED);
            if let Err(e) = t.plugin().and_then(|_| t.wait_ready()) {
                log::warn!("Virtuelles Gamepad konnte nicht erstellt werden: {e:?}");
                self.vigem_failed = true;
                return;
            }
            log::info!("Virtuelles Xbox-360-Gamepad {i} eingesteckt");
            self.pads[i] = Some(t);
        }
        let g = vigem_client::XGamepad {
            buttons: vigem_client::XButtons { raw: s.buttons },
            left_trigger: s.left_trigger,
            right_trigger: s.right_trigger,
            thumb_lx: s.lx,
            thumb_ly: s.ly,
            thumb_rx: s.rx,
            thumb_ry: s.ry,
        };
        if let Some(t) = self.pads[i].as_mut() {
            let _ = t.update(&g);
        }
    }
}

impl Drop for Injector {
    fn drop(&mut self) {
        self.release_all();
    }
}
