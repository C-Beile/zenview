//! Nahtloser Wechsel der Maus zwischen den Monitor-Fenstern.
//!
//! Hintergrund: Im „Maus fangen“-Modus (Spielmodus) kann der Zeiger das Fenster nicht verlassen. Schiebt man ihn
//! am Host über den Rand auf den nächsten Monitor, bliebe man im ersten Fenster „gefangen“. Der Host meldet deshalb
//! seine Mausposition; steht sie im Bereich eines anderen Monitors, übergibt dieses Fenster die Maus an das Fenster
//! dieses Monitors (Fokus + Fangen), oder öffnet es, falls noch keins da ist.
//!
//! Dieses Modul ist reine Rechnung (ohne Windows-Aufrufe) und auf Linux getestet.

/// Ein Host-Monitor auf dem Desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mon {
    pub index: u8,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Mon {
    pub fn contains(&self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

/// Welcher Monitor enthält den Punkt?
pub fn monitor_at(mons: &[Mon], px: i32, py: i32) -> Option<u8> {
    mons.iter().find(|m| m.contains(px, py)).map(|m| m.index)
}

/// Normalisierte Position (0..1) des Desktop-Punkts innerhalb des Monitors.
pub fn normalize(m: &Mon, px: i32, py: i32) -> (f32, f32) {
    let nx = ((px - m.x) as f32 / m.w.max(1) as f32).clamp(0.0, 1.0);
    let ny = ((py - m.y) as f32 / m.h.max(1) as f32).clamp(0.0, 1.0);
    (nx, ny)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// nichts tun
    Stay,
    /// Maus an das (offene) Fenster dieses Monitors übergeben
    Handoff(u8),
    /// Für diesen Monitor gibt es noch kein Fenster: öffnen
    Open(u8),
}

/// Entscheidet anhand der Host-Mausposition, ob dieses Fenster die Maus abgeben soll.
/// Entprellt: der Zeiger muss `NEEDED` Meldungen hintereinander im anderen Monitor stehen, und nach einer
/// Übergabe/Öffnung gibt es eine kurze Sperre.
pub struct Decider {
    pub own: u8,
    candidate: Option<u8>,
    count: u32,
    blocked_until_ms: u64,
    open_blocked_until_ms: u64,
}

impl Decider {
    pub const NEEDED: u32 = 2;
    pub const HANDOFF_COOLDOWN_MS: u64 = 500;
    pub const OPEN_COOLDOWN_MS: u64 = 6000;

    pub fn new(own: u8) -> Decider {
        Decider { own, candidate: None, count: 0, blocked_until_ms: 0, open_blocked_until_ms: 0 }
    }

    /// `captured`: nur dann ist ein Wechsel nötig (sonst führt der normale Mauszeiger über die Fenstergrenze).
    pub fn feed(&mut self, now_ms: u64, pos: (i32, i32), mons: &[Mon], captured: bool, is_open: impl Fn(u8) -> bool) -> Step {
        if !captured || now_ms < self.blocked_until_ms {
            self.candidate = None;
            self.count = 0;
            return Step::Stay;
        }
        let Some(at) = monitor_at(mons, pos.0, pos.1) else {
            self.candidate = None;
            self.count = 0;
            return Step::Stay;
        };
        if at == self.own {
            self.candidate = None;
            self.count = 0;
            return Step::Stay;
        }
        if self.candidate == Some(at) {
            self.count += 1;
        } else {
            self.candidate = Some(at);
            self.count = 1;
        }
        if self.count < Self::NEEDED {
            return Step::Stay;
        }
        if is_open(at) {
            self.blocked_until_ms = now_ms + Self::HANDOFF_COOLDOWN_MS;
            self.candidate = None;
            self.count = 0;
            Step::Handoff(at)
        } else if now_ms >= self.open_blocked_until_ms {
            self.open_blocked_until_ms = now_ms + Self::OPEN_COOLDOWN_MS;
            Step::Open(at)
        } else {
            Step::Stay
        }
    }

    /// Dieses Fenster hat die Maus gerade übernommen: kurz nichts zurückgeben (sonst Pingpong).
    pub fn took_over(&mut self, now_ms: u64) {
        self.blocked_until_ms = now_ms + Self::HANDOFF_COOLDOWN_MS;
        self.candidate = None;
        self.count = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mons() -> Vec<Mon> {
        vec![Mon { index: 0, x: 0, y: 0, w: 1920, h: 1080 }, Mon { index: 1, x: 1920, y: 0, w: 1920, h: 1080 }, Mon { index: 2, x: -1280, y: 100, w: 1280, h: 720 }]
    }

    #[test]
    fn finds_monitor_including_negative_origin() {
        let m = mons();
        assert_eq!(monitor_at(&m, 10, 10), Some(0));
        assert_eq!(monitor_at(&m, 1920, 500), Some(1));
        assert_eq!(monitor_at(&m, -5, 200), Some(2));
        assert_eq!(monitor_at(&m, -5, 50), None, "Lücke oberhalb des kleineren Monitors");
        assert_eq!(monitor_at(&m, 5000, 5), None);
    }

    #[test]
    fn normalize_is_relative_and_clamped() {
        let m = mons();
        assert_eq!(normalize(&m[1], 1920 + 960, 540), (0.5, 0.5));
        assert_eq!(normalize(&m[0], -50, 5000), (0.0, 1.0));
    }

    #[test]
    fn hands_off_after_two_samples_when_window_is_open() {
        let m = mons();
        let mut d = Decider::new(0);
        assert_eq!(d.feed(0, (1930, 500), &m, true, |_| true), Step::Stay, "erste Meldung: noch warten");
        assert_eq!(d.feed(33, (1935, 500), &m, true, |_| true), Step::Handoff(1));
    }

    #[test]
    fn nothing_happens_when_not_captured_or_inside_own_monitor() {
        let m = mons();
        let mut d = Decider::new(0);
        for t in 0..10 {
            assert_eq!(d.feed(t * 33, (2000, 500), &m, false, |_| true), Step::Stay);
            assert_eq!(d.feed(t * 33, (100, 500), &m, true, |_| true), Step::Stay);
        }
    }

    #[test]
    fn border_flicker_does_not_trigger() {
        let m = mons();
        let mut d = Decider::new(0);
        for t in 0..20u64 {
            let x = if t % 2 == 0 { 1925 } else { 1910 };
            assert_eq!(d.feed(t * 33, (x, 500), &m, true, |_| true), Step::Stay, "t={t}");
        }
    }

    #[test]
    fn cooldown_prevents_ping_pong() {
        let m = mons();
        let mut d = Decider::new(0);
        d.feed(0, (2000, 500), &m, true, |_| true);
        assert_eq!(d.feed(33, (2000, 500), &m, true, |_| true), Step::Handoff(1));
        // gleich danach steht der Zeiger (noch) im anderen Monitor: keine zweite Übergabe
        assert_eq!(d.feed(66, (2000, 500), &m, true, |_| true), Step::Stay);
        assert_eq!(d.feed(99, (2000, 500), &m, true, |_| true), Step::Stay);
        // nach der Sperre wieder möglich
        d.feed(700, (2000, 500), &m, true, |_| true);
        assert_eq!(d.feed(733, (2000, 500), &m, true, |_| true), Step::Handoff(1));
    }

    #[test]
    fn opens_missing_window_once_per_cooldown() {
        let m = mons();
        let mut d = Decider::new(0);
        d.feed(0, (2000, 500), &m, true, |_| false);
        assert_eq!(d.feed(33, (2000, 500), &m, true, |_| false), Step::Open(1));
        for t in 2..50u64 {
            assert_eq!(d.feed(t * 33, (2000, 500), &m, true, |_| false), Step::Stay, "nicht dauernd neue Fenster öffnen");
        }
        // Fenster ist da → Übergabe
        assert_eq!(d.feed(1700, (2000, 500), &m, true, |_| true), Step::Handoff(1));
    }

    #[test]
    fn taking_over_blocks_immediate_return() {
        let m = mons();
        let mut d = Decider::new(1);
        d.took_over(1000);
        d.feed(1100, (100, 500), &m, true, |_| true);
        assert_eq!(d.feed(1133, (100, 500), &m, true, |_| true), Step::Stay);
    }
}
