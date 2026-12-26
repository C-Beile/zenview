//! Aufbau des Dashboards als reine Rechnung: welche Elemente es gibt, wo sie sitzen und was ein Klick auslöst.
//! Kein Windows-Code – dadurch auf Linux testbar. Gezeichnet wird in `paint.rs`.

use zenview_proto::settings::{preset_of, PRESETS};

/// Rechteck (links, oben, rechts, unten)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct R {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

impl R {
    pub fn new(l: i32, t: i32, r: i32, b: i32) -> R {
        R { l, t, r, b }
    }
    pub fn w(&self) -> i32 {
        self.r - self.l
    }
    pub fn h(&self) -> i32 {
        self.b - self.t
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.l && x < self.r && y >= self.t && y < self.b
    }
}

/// Was ein Element auslöst.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Close,
    ToggleSound,
    ToggleMic,
    ToggleCam,
    ToggleInput,
    ToggleImmersive,
    Fullscreen,
    /// Lautstärke-Regler (Wert ergibt sich aus der Klickposition)
    Volume,
    /// Qualitätsstufe (Index in `settings::PRESETS`); das Fenster verbindet dafür kurz neu
    Quality(u8),
    OpenMonitor(u8),
    OpenAll,
    AddVirtual,
    RemoveVirtual,
    Disconnect,
}

/// Symbol einer Kachel; jede Plattform nimmt dafür ihre eigene Symbolschrift.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    None,
    Sound,
    SoundOff,
    Mic,
    Camera,
    Keyboard,
    Eye,
    Lock,
    Fullscreen,
}

impl Icon {
    /// Segoe MDL2 Assets (Windows)
    pub fn segoe(self) -> &'static str {
        match self {
            Icon::None => "",
            Icon::Sound => "\u{E767}",
            Icon::SoundOff => "\u{E74F}",
            Icon::Mic => "\u{E720}",
            Icon::Camera => "\u{E722}",
            Icon::Keyboard => "\u{E765}",
            Icon::Eye => "\u{E7B3}",
            Icon::Lock => "\u{E72E}",
            Icon::Fullscreen => "\u{E740}",
        }
    }
    /// SF Symbols (macOS)
    pub fn sf_symbol(self) -> &'static str {
        match self {
            Icon::None => "",
            Icon::Sound => "speaker.wave.2.fill",
            Icon::SoundOff => "speaker.slash.fill",
            Icon::Mic => "mic.fill",
            Icon::Camera => "video.fill",
            Icon::Keyboard => "keyboard",
            Icon::Eye => "eye",
            Icon::Lock => "lock.fill",
            Icon::Fullscreen => "arrow.up.left.and.arrow.down.right",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Überschrift eines Abschnitts
    Heading,
    /// Große Schaltfläche mit Symbol (Ton, Mikro …)
    Tile,
    /// Kleine Auswahl-Schaltfläche (30 / 60 / 120 …)
    Chip,
    /// Regler
    Slider,
    /// Hauptschaltfläche
    Button,
    /// Gefährliche Schaltfläche (Trennen)
    Danger,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub rect: R,
    pub kind: Kind,
    pub action: Action,
    pub label: String,
    pub sub: String,
    pub icon: Icon,
    /// Ausgewählt / an
    pub on: bool,
    /// Klickbar
    pub enabled: bool,
    /// 0..1 für Regler und Pegel, sonst < 0
    pub value: f32,
}

impl Item {
    fn new(rect: R, kind: Kind, action: Action, label: impl Into<String>) -> Item {
        Item { rect, kind, action, label: label.into(), sub: String::new(), icon: Icon::None, on: false, enabled: true, value: -1.0 }
    }
}

/// Alles, was das Dashboard über den Zustand wissen muss (vom Fenster gefüllt).
#[derive(Clone, Debug, Default)]
pub struct View {
    pub host: String,
    pub live: bool,
    pub fps: f32,
    pub latency_ms: f32,
    pub mbps: f32,
    pub primary: bool,
    pub audio_available: bool,
    pub muted: bool,
    pub volume: u8,
    pub out_level: f32,
    pub mic_available: bool,
    pub mic_on: bool,
    pub mic_level: f32,
    pub mic_error: String,
    pub cam_available: bool,
    pub cam_on: bool,
    pub cam_error: String,
    pub input_on: bool,
    pub immersive: bool,
    /// Aktuelle (laufende) Bild-Einstellungen
    pub cur_fps: u8,
    pub cur_bitrate: u32,
    pub cur_height: u32,
    /// (Index, Kurzname, Breite×Höhe, offen, virtuell)
    pub monitors: Vec<MonView>,
    /// Darf der Gast virtuelle Monitore anlegen?
    pub vdisplay: bool,
    pub vdisplay_note: String,
}

#[derive(Clone, Debug, Default)]
pub struct MonView {
    pub index: u8,
    pub name: String,
    pub size: String,
    pub open: bool,
    pub virt: bool,
}

pub struct Layout {
    pub w: i32,
    pub h: i32,
    pub items: Vec<Item>,
    /// Bereich der Kopfzeile (Statusanzeige)
    pub head: R,
}

/// Panelbreite für ein Videofenster der Breite `video_w` (Pixel, bereits skaliert).
pub fn panel_width(video_w: i32, s: f32) -> i32 {
    let px = |v: f32| (v * s).round() as i32;
    (video_w - px(24.0)).clamp(px(320.0), px(540.0))
}

/// Verteilt `n` gleich breite Felder auf die Breite `w` ab `l` mit Abstand `gap`.
fn row(l: i32, t: i32, w: i32, h: i32, n: usize, gap: i32) -> Vec<R> {
    let n = n.max(1) as i32;
    let cw = (w - gap * (n - 1)) / n;
    (0..n).map(|i| R::new(l + i * (cw + gap), t, l + i * (cw + gap) + cw, t + h)).collect()
}

pub fn build(v: &View, video_w: i32, s: f32) -> Layout {
    let px = |x: f32| (x * s).round() as i32;
    let w = panel_width(video_w, s);
    let pad = px(16.0);
    let gap = px(8.0);
    let inner = w - 2 * pad;
    let mut items = Vec::new();
    let mut y = pad;

    // Kopf: Status links, Schließen rechts
    let head = R::new(pad, y, w - pad - px(34.0), y + px(30.0));
    let mut close = Item::new(R::new(w - pad - px(30.0), y, w - pad, y + px(30.0)), Kind::Chip, Action::Close, "✕");
    close.sub = "Schließen".into();
    items.push(close);
    y += px(30.0) + px(14.0);

    // Schnellschalter
    // Ton/Mikro/Kamera gehören zum Hauptfenster; die Kamera erscheint nur, wenn der Host sie anbietet.
    if v.primary {
        let tiles = row(pad, y, inner, px(64.0), if v.cam_available { 3 } else { 2 }, gap);
        let mut t = Item::new(tiles[0], Kind::Tile, Action::ToggleSound, "Ton");
        t.icon = if v.muted { Icon::SoundOff } else { Icon::Sound };
        t.on = v.audio_available && !v.muted;
        t.enabled = v.audio_available;
        t.sub = if !v.audio_available { "nicht da".into() } else if v.muted { "stumm".into() } else { format!("{} %", v.volume) };
        t.value = if t.on { v.out_level } else { -1.0 };
        items.push(t);
        let mut t = Item::new(tiles[1], Kind::Tile, Action::ToggleMic, "Mikrofon");
        t.icon = Icon::Mic;
        t.on = v.mic_on;
        t.enabled = v.mic_available;
        t.sub = if !v.mic_available { "am Host aus".into() } else if v.mic_on { "sendet".into() } else if !v.mic_error.is_empty() { "Fehler".into() } else { "aus".into() };
        t.value = if v.mic_on { v.mic_level } else { -1.0 };
        items.push(t);
        if v.cam_available {
            let mut t = Item::new(tiles[2], Kind::Tile, Action::ToggleCam, "Kamera");
            t.icon = Icon::Camera;
            t.on = v.cam_on;
            t.sub = if v.cam_on { "sendet".into() } else if !v.cam_error.is_empty() { "Fehler".into() } else { "aus".into() };
            items.push(t);
        }
        y += px(64.0) + gap;
    }

    // Zweite Reihe: Tastatur & Maus
    let tiles = row(pad, y, inner, px(64.0), 3, gap);
    let (inp, imm, full) = (&tiles[0], &tiles[1], &tiles[2]);
    let mut t = Item::new(*inp, Kind::Tile, Action::ToggleInput, if v.input_on { "Steuern" } else { "Zusehen" });
    t.icon = if v.input_on { Icon::Keyboard } else { Icon::Eye };
    t.on = v.input_on;
    t.sub = if v.input_on { "Maus & Tasten".into() } else { "keine Eingabe".into() };
    items.push(t);
    let mut t = Item::new(*imm, Kind::Tile, Action::ToggleImmersive, "Immersiv");
    t.icon = Icon::Lock;
    t.on = v.immersive && v.input_on;
    t.enabled = v.input_on;
    t.sub = if !v.input_on { "nur beim Steuern".into() } else if v.immersive { "Win-Taste → Host".into() } else { "aus".into() };
    items.push(t);
    let mut t = Item::new(*full, Kind::Tile, Action::Fullscreen, "Vollbild");
    t.icon = Icon::Fullscreen;
    t.sub = if cfg!(target_os = "macos") { "Ctrl+⌥+F".into() } else { "Strg+Alt+F".into() };
    items.push(t);
    y += px(64.0) + px(18.0);

    // Lautstärke
    if v.primary && v.audio_available {
        let mut hd = Item::new(R::new(pad, y, w - pad, y + px(20.0)), Kind::Heading, Action::None, "Lautstärke");
        hd.sub = format!("{} %", if v.muted { 0 } else { v.volume });
        items.push(hd);
        y += px(24.0);
        let mut sl = Item::new(R::new(pad, y, w - pad, y + px(26.0)), Kind::Slider, Action::Volume, "");
        sl.value = if v.muted { 0.0 } else { v.volume as f32 / 100.0 };
        items.push(sl);
        y += px(26.0) + px(18.0);
    }

    // Qualität: eine Wahl statt vieler Zahlen (Feineinstellung in den Optionen der App)
    let cur = preset_of(v.cur_fps, v.cur_bitrate, v.cur_height).map(|p| p.key);
    let mut hd = Item::new(R::new(pad, y, w - pad, y + px(20.0)), Kind::Heading, Action::None, "Qualität");
    if cur.is_none() {
        hd.sub = format!("eigene: {} fps · {} Mbit/s · {}", v.cur_fps, v.cur_bitrate, if v.cur_height == 0 { "Original".to_string() } else { format!("{}p", v.cur_height) });
    }
    items.push(hd);
    y += px(24.0);
    for (i, r) in row(pad, y, inner, px(46.0), PRESETS.len(), gap).into_iter().enumerate() {
        let p = &PRESETS[i];
        let mut c = Item::new(r, Kind::Chip, Action::Quality(i as u8), p.label);
        c.sub = p.hint.into();
        c.on = cur == Some(p.key);
        c.enabled = !c.on;
        items.push(c);
    }
    y += px(46.0) + px(18.0);

    // Monitore
    items.push(Item::new(R::new(pad, y, w - pad, y + px(20.0)), Kind::Heading, Action::None, "Monitore"));
    y += px(24.0);
    let per_row = if inner > px(420.0) { 3 } else { 2 };
    let mut chips: Vec<Item> = Vec::new();
    for m in &v.monitors {
        let mut c = Item::new(R::ZERO, Kind::Chip, Action::OpenMonitor(m.index), format!("{} {}", if m.virt { "Virtuell" } else { "Monitor" }, m.index + 1));
        c.sub = m.size.clone();
        c.on = m.open;
        c.enabled = !m.open;
        chips.push(c);
    }
    if v.vdisplay {
        let mut c = Item::new(R::ZERO, Kind::Chip, Action::AddVirtual, "＋ Virtuell");
        c.sub = "1920×1080 anlegen".into();
        chips.push(c);
        if v.monitors.iter().any(|m| m.virt) {
            let mut c = Item::new(R::ZERO, Kind::Chip, Action::RemoveVirtual, "－ Virtuell");
            c.sub = "letzten entfernen".into();
            chips.push(c);
        }
    }
    if chips.is_empty() {
        chips.push(Item::new(R::ZERO, Kind::Chip, Action::None, "—"));
    }
    let mut i = 0;
    while i < chips.len() {
        let n = per_row.min(chips.len() - i);
        let rs = row(pad, y, inner, px(46.0), per_row, px(6.0));
        for k in 0..n {
            let mut c = chips[i + k].clone();
            c.rect = rs[k];
            items.push(c);
        }
        i += n;
        y += px(46.0) + px(6.0);
    }
    if !v.vdisplay_note.is_empty() {
        let mut n = Item::new(R::new(pad, y, w - pad, y + px(20.0)), Kind::Heading, Action::None, "");
        n.sub = v.vdisplay_note.clone();
        items.push(n);
        y += px(22.0);
    }
    y += px(10.0);

    // Fuß: Trennen + Alle öffnen
    let open_all_needed = v.monitors.iter().any(|m| !m.open);
    let bs = row(pad, y, inner, px(34.0), if open_all_needed { 2 } else { 1 }, gap);
    if open_all_needed {
        items.push(Item::new(bs[0], Kind::Button, Action::OpenAll, "Alle Monitore öffnen"));
    }
    items.push(Item::new(*bs.last().unwrap(), Kind::Danger, Action::Disconnect, "Trennen"));
    y += px(34.0) + pad;

    Layout { w, h: y, items, head }
}

impl R {
    pub const ZERO: R = R { l: 0, t: 0, r: 0, b: 0 };
}

/// Welches (klickbare) Element liegt unter (x, y)?
pub fn hit(l: &Layout, x: i32, y: i32) -> Option<usize> {
    l.items.iter().position(|it| it.action != Action::None && it.rect.contains(x, y))
}

/// Reglerwert 0..=100 aus der Klickposition (Randbereiche rasten auf 0 / 100 ein).
pub fn slider_value(r: R, x: i32) -> u8 {
    let pad = (r.h() / 2).max(1);
    let (a, b) = (r.l + pad, r.r - pad);
    if b <= a {
        return 0;
    }
    let t = ((x - a) as f32 / (b - a) as f32).clamp(0.0, 1.0);
    (t * 100.0).round() as u8
}

/// Nächster Schritt des Mausrads: ±5 %.
pub fn wheel_volume(cur: u8, delta: i32) -> u8 {
    let step = if delta > 0 { 5i32 } else { -5i32 };
    (cur as i32 + step).clamp(0, 100) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> View {
        View {
            host: "PC".into(),
            live: true,
            primary: true,
            audio_available: true,
            mic_available: true,
            cam_available: true,
            input_on: true,
            immersive: false,
            volume: 60,
            cur_fps: 60,
            cur_bitrate: 30,
            cur_height: 0,
            monitors: vec![
                MonView { index: 0, name: "A".into(), size: "1920×1080".into(), open: true, virt: false },
                MonView { index: 1, name: "B".into(), size: "1920×1080".into(), open: false, virt: false },
            ],
            vdisplay: true,
            ..View::default()
        }
    }

    #[test]
    fn everything_fits_inside_the_panel() {
        for vw in [300, 420, 900, 2500] {
            for s in [1.0, 1.5, 2.0] {
                let l = build(&view(), vw, s);
                for it in &l.items {
                    assert!(it.rect.l >= 0 && it.rect.r <= l.w && it.rect.t >= 0 && it.rect.b <= l.h, "{vw}/{s}: {:?}", it);
                    assert!(it.rect.w() > 0 && it.rect.h() > 0, "{:?}", it);
                }
            }
        }
    }

    #[test]
    fn no_clickable_items_overlap() {
        let mut v = view();
        v.cur_fps = 120;
        v.monitors.push(MonView { index: 2, name: "V".into(), size: "1920×1080".into(), open: false, virt: true });
        let l = build(&v, 900, 1.0);
        let c: Vec<_> = l.items.iter().filter(|i| i.action != Action::None).collect();
        for (i, a) in c.iter().enumerate() {
            for b in &c[i + 1..] {
                let (x, y) = (a.rect.l.max(b.rect.l), a.rect.t.max(b.rect.t));
                let (x2, y2) = (a.rect.r.min(b.rect.r), a.rect.b.min(b.rect.b));
                assert!(x >= x2 || y >= y2, "{:?} überlappt {:?}", a, b);
            }
        }
    }

    #[test]
    fn quality_shows_the_running_preset_or_custom_values() {
        let on = |v: &View| build(v, 900, 1.0).items.iter().filter(|i| matches!(i.action, Action::Quality(_)) && i.on).map(|i| i.label.clone()).collect::<Vec<_>>();
        let mut v = view();
        assert_eq!(on(&v), vec!["Ausgewogen".to_string()]);
        v.cur_bitrate = 44;
        assert!(on(&v).is_empty());
        assert!(build(&v, 900, 1.0).items.iter().any(|i| i.label == "Qualität" && i.sub.contains("44 Mbit/s")), "eigene Werte werden genannt");
    }

    #[test]
    fn virtual_chips_follow_host_permission() {
        let mut v = view();
        assert!(build(&v, 900, 1.0).items.iter().any(|i| i.action == Action::AddVirtual));
        assert!(!build(&v, 900, 1.0).items.iter().any(|i| i.action == Action::RemoveVirtual), "nichts zu entfernen");
        v.monitors.push(MonView { index: 2, name: "V".into(), size: "1280×720".into(), open: false, virt: true });
        assert!(build(&v, 900, 1.0).items.iter().any(|i| i.action == Action::RemoveVirtual));
        v.vdisplay = false;
        v.vdisplay_note = "Host erlaubt keine virtuellen Monitore".into();
        let l = build(&v, 900, 1.0);
        assert!(!l.items.iter().any(|i| i.action == Action::AddVirtual || i.action == Action::RemoveVirtual));
    }

    #[test]
    fn hit_finds_items_and_ignores_labels() {
        let l = build(&view(), 900, 1.0);
        let close = l.items.iter().position(|i| i.action == Action::Close).unwrap();
        let r = l.items[close].rect;
        assert_eq!(hit(&l, (r.l + r.r) / 2, (r.t + r.b) / 2), Some(close));
        assert_eq!(hit(&l, -5, -5), None);
        let h = l.items.iter().find(|i| i.kind == Kind::Heading).unwrap();
        assert_eq!(hit(&l, h.rect.l + 1, h.rect.t + 1), None);
    }

    #[test]
    fn slider_maps_position_to_percent() {
        let r = R::new(0, 0, 200, 20);
        assert_eq!(slider_value(r, -50), 0);
        assert_eq!(slider_value(r, 5), 0);
        assert_eq!(slider_value(r, 100), 50);
        assert_eq!(slider_value(r, 195), 100);
        assert_eq!(slider_value(r, 900), 100);
        let mut last = 0;
        for x in 0..200 {
            let v = slider_value(r, x);
            assert!(v >= last);
            last = v;
        }
    }

    #[test]
    fn immersive_tile_exists_and_follows_input() {
        let mut v = view();
        let l = build(&v, 900, 1.0);
        let t = l.items.iter().find(|i| i.action == Action::ToggleImmersive).unwrap();
        assert!(t.enabled && !t.on);
        v.immersive = true;
        let l = build(&v, 900, 1.0);
        assert!(l.items.iter().find(|i| i.action == Action::ToggleImmersive).unwrap().on);
        v.input_on = false;
        let l = build(&v, 900, 1.0);
        let t = l.items.iter().find(|i| i.action == Action::ToggleImmersive).unwrap();
        assert!(!t.enabled && !t.on, "beim Zusehen gibt es nichts Immersives");
    }

    #[test]
    fn wheel_steps_and_clamps() {
        assert_eq!(wheel_volume(50, 120), 55);
        assert_eq!(wheel_volume(50, -120), 45);
        assert_eq!(wheel_volume(98, 120), 100);
        assert_eq!(wheel_volume(2, -120), 0);
    }

    #[test]
    fn panel_shows_only_what_exists() {
        let has = |v: &View, a: Action| build(v, 900, 1.0).items.iter().any(|i| i.action == a);
        let mut v = view();
        v.cam_available = false; // z. B. Mac als Host
        assert!(!has(&v, Action::ToggleCam) && has(&v, Action::ToggleSound));
        v.primary = false;
        for a in [Action::ToggleSound, Action::ToggleMic, Action::ToggleCam, Action::Volume] {
            assert!(!has(&v, a), "{a:?} gehört nur ins Hauptfenster");
        }
        assert!(has(&v, Action::ToggleInput) && has(&v, Action::Disconnect));
    }
}
