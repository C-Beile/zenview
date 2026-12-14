//! Liest lokale Gamepads (gilrs, XInput/WGI) und leitet sie als Xbox-360-Zustand weiter.

use zenview_proto::control::{GamepadState, InputEvent};
use gilrs::{Axis, Button, Gilrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::Duration;

fn axis(v: f32) -> i16 {
    (v.clamp(-1.0, 1.0) * 32767.0) as i16
}

pub fn run(out: Sender<InputEvent>, stop: Arc<AtomicBool>) {
    let mut g = match Gilrs::new() {
        Ok(g) => g,
        Err(e) => {
            log::warn!("Gamepad-Erkennung nicht verfügbar: {e}");
            return;
        }
    };
    let mut last: [Option<GamepadState>; 4] = [None; 4];
    while !stop.load(Ordering::Relaxed) {
        while g.next_event().is_some() {}
        for (idx, (_, pad)) in g.gamepads().take(4).enumerate() {
            const MAP: [(Button, u16); 14] = [
                (Button::DPadUp, 0x0001),
                (Button::DPadDown, 0x0002),
                (Button::DPadLeft, 0x0004),
                (Button::DPadRight, 0x0008),
                (Button::Start, 0x0010),
                (Button::Select, 0x0020),
                (Button::LeftThumb, 0x0040),
                (Button::RightThumb, 0x0080),
                (Button::LeftTrigger, 0x0100),
                (Button::RightTrigger, 0x0200),
                (Button::South, 0x1000),
                (Button::East, 0x2000),
                (Button::West, 0x4000),
                (Button::North, 0x8000),
            ];
            let mut buttons = 0u16;
            for (b, bit) in MAP {
                if pad.is_pressed(b) {
                    buttons |= bit;
                }
            }
            let trig = |b| pad.button_data(b).map(|d| (d.value().clamp(0.0, 1.0) * 255.0) as u8).unwrap_or(0);
            let st = GamepadState {
                index: idx as u8,
                buttons,
                left_trigger: trig(Button::LeftTrigger2),
                right_trigger: trig(Button::RightTrigger2),
                lx: axis(pad.value(Axis::LeftStickX)),
                ly: axis(pad.value(Axis::LeftStickY)),
                rx: axis(pad.value(Axis::RightStickX)),
                ry: axis(pad.value(Axis::RightStickY)),
            };
            if last[idx] != Some(st) {
                last[idx] = Some(st);
                if out.send(InputEvent::Gamepad(st)).is_err() {
                    return;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(4));
    }
}
