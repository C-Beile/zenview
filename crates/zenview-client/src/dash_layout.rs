//! Aufbau des Dashboards als reine Rechnung: welche Elemente es gibt, wo sie sitzen und was ein Klick auslöst.
//! Kein Windows-Code – dadurch auf Linux testbar. Gezeichnet wird in `paint.rs`.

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
    SetFps(u8),
    SetBitrate(u32),
    SetHeight(u32),
    /// Bild-Einstellungen übernehmen (Fenster verbindet neu)
    Apply,
    OpenMonitor(u8),
    OpenAll,
    AddVirtual,
    RemoveVirtual,
    Disconnect,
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
    pub icon: &'static str,
    /// Ausgewählt / an
    pub on: bool,
    /// Klickbar
    pub enabled: bool,
    /// 0..1 für Regler und Pegel, sonst < 0
    pub value: f32,
}

impl Item {
    fn new(rect: R, kind: Kind, action: Action, label: impl Into<String>) -> Item {
        Item { rect, kind, action, label: label.into(), sub: String::new(), icon: "", on: false, enabled: true, value: -1.0 }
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
    /// Gewählte (noch nicht übernommene) Bild-Einstellungen
    pub new_fps: u8,
    pub new_bitrate: u32,
    pub new_height: u32,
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

pub const FPS_CHOICES: [u8; 4] = [30, 60, 90, 120];
pub const BITRATE_CHOICES: [u32; 5] = [10, 20, 30, 50, 80];
pub const HEIGHT_CHOICES: [u32; 5] = [0, 720, 1080, 1440, 2160];

pub fn height_label(h: u32) -> String {
    if h == 0 {
        "Original".to_string()
    } else {
        format!("{h}p")
    }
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
    let tiles = row(pad, y, inner, px(64.0), 3, gap);
    let (snd, mic, cam) = (&tiles[0], &tiles[1], &tiles[2]);
    let mut t = Item::new(*snd, Kind::Tile, Action::ToggleSound, "Ton");
    t.icon = if v.muted { "\u{E74F}" } else { "\u{E767}" };
    t.on = v.audio_available && !v.muted;
    t.enabled = v.primary && v.audio_available;
    t.sub = if !v.primary { "Hauptfenster".into() } else if !v.audio_available { "nicht da".into() } else if v.muted { "stumm".into() } else { format!("{} %", v.volume) };
    t.value = if t.on { v.out_level } else { -1.0 };
    items.push(t);
    let mut t = Item::new(*mic, Kind::Tile, Action::ToggleMic, "Mikro");
    t.icon = "\u{E720}";
    t.on = v.mic_on;
    t.enabled = v.primary && v.mic_available;
    t.sub = if !v.primary { "Hauptfenster".into() } else if !v.mic_available { "Host: aus".into() } else if v.mic_on { "sendet".into() } else if !v.mic_error.is_empty() { "Fehler".into() } else { "aus".into() };
    t.value = if v.mic_on { v.mic_level } else { -1.0 };
    items.push(t);
    let mut t = Item::new(*cam, Kind::Tile, Action::ToggleCam, "Kamera");
    t.icon = "\u{E722}";
    t.on = v.cam_on;
    t.enabled = v.primary && v.cam_available;
    t.sub = if !v.primary { "Hauptfenster".into() } else if !v.cam_available { "Host: aus".into() } else if v.cam_on { "sendet".into() } else if !v.cam_error.is_empty() { "Fehler".into() } else { "aus".into() };
    items.push(t);
    y += px(64.0) + gap;

    // Zweite Reihe: Tastatur & Maus
    let tiles = row(pad, y, inner, px(64.0), 3, gap);
    let (inp, imm, full) = (&tiles[0], &tiles[1], &tiles[2]);
    let mut t = Item::new(*inp, Kind::Tile, Action::ToggleInput, if v.input_on { "Steuern" } else { "Zusehen" });
    t.icon = if v.input_on { "\u{E765}" } else { "\u{E7B3}" };
    t.on = v.input_on;
    t.sub = if v.input_on { "Maus & Tasten".into() } else { "keine Eingabe".into() };
    items.push(t);
    let mut t = Item::new(*imm, Kind::Tile, Action::ToggleImmersive, "Immersiv");
    t.icon = "\u{E72E}";
    t.on = v.immersive && v.input_on;
    t.enabled = v.input_on;
    t.sub = if !v.input_on { "nur beim Steuern".into() } else if v.immersive { "Win-Taste → Host".into() } else { "aus".into() };
    items.push(t);
    let mut t = Item::new(*full, Kind::Tile, Action::Fullscreen, "Vollbild");
    t.icon = "\u{E740}";
    t.sub = "Strg+Alt+F".into();
    items.push(t);
    y += px(64.0) + px(18.0);

    // Lautstärke
    let mut hd = Item::new(R::new(pad, y, w - pad, y + px(20.0)), Kind::Heading, Action::None, "Lautstärke");
    hd.sub = if v.primary && v.audio_available { format!("{} %", if v.muted { 0 } else { v.volume }) } else { String::new() };
    items.push(hd);
    y += px(24.0);
    let mut sl = Item::new(R::new(pad, y, w - pad, y + px(26.0)), Kind::Slider, Action::Volume, "");
    sl.enabled = v.primary && v.audio_available;
    sl.value = if v.muted { 0.0 } else { v.volume as f32 / 100.0 };
    items.push(sl);
    y += px(26.0) + px(18.0);

    // Bild
    items.push(Item::new(R::new(pad, y, w - pad, y + px(20.0)), Kind::Heading, Action::None, "Bild"));
    y += px(24.0);
    let label_w = px(84.0);
    let mut choice_row = |y: &mut i32, label: &str, chips: Vec<(String, Action, bool)>| {
        let mut lbl = Item::new(R::new(pad, *y, pad + label_w, *y + px(28.0)), Kind::Heading, Action::None, label);
        lbl.sub = String::new();
        items.push(lbl);
        let rs = row(pad + label_w, *y, inner - label_w, px(28.0), chips.len(), px(6.0));
        for (r, (text, act, on)) in rs.into_iter().zip(chips) {
            let mut c = Item::new(r, Kind::Chip, act, text);
            c.on = on;
            items.push(c);
        }
        *y += px(28.0) + px(8.0);
    };
    choice_row(&mut y, "Bildrate", FPS_CHOICES.iter().map(|f| (f.to_string(), Action::SetFps(*f), v.new_fps == *f)).collect());
    choice_row(&mut y, "Bandbreite", BITRATE_CHOICES.iter().map(|b| (format!("{b}"), Action::SetBitrate(*b), v.new_bitrate == *b)).collect());
    choice_row(&mut y, "Auflösung", HEIGHT_CHOICES.iter().map(|h| (height_label(*h), Action::SetHeight(*h), v.new_height == *h)).collect());
    let changed = (v.new_fps, v.new_bitrate, v.new_height) != (v.cur_fps, v.cur_bitrate, v.cur_height);
    if changed {
        let mut b = Item::new(R::new(pad, y, w - pad, y + px(32.0)), Kind::Button, Action::Apply, "Übernehmen");
        b.sub = "Das Fenster verbindet dafür kurz neu".into();
        items.push(b);
        y += px(32.0) + px(8.0);
    }
    y += px(10.0);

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
    let bs = row(pad, y, inner, px(34.0), 2, gap);
    let mut b = Item::new(bs[0], Kind::Button, Action::OpenAll, "Alle Monitore öffnen");
    b.enabled = open_all_needed;
    items.push(b);
    items.push(Item::new(bs[1], Kind::Danger, Action::Disconnect, "Trennen"));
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
            new_fps: 60,
            new_bitrate: 30,
            new_height: 0,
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
        v.new_fps = 120;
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
    fn apply_button_only_when_changed() {
        let mut v = view();
        assert!(!build(&v, 900, 1.0).items.iter().any(|i| i.action == Action::Apply));
        v.new_bitrate = 50;
        assert!(build(&v, 900, 1.0).items.iter().any(|i| i.action == Action::Apply));
        v.new_bitrate = 30;
        v.new_height = 1080;
        assert!(build(&v, 900, 1.0).items.iter().any(|i| i.action == Action::Apply));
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
    fn disabled_tiles_for_secondary_windows() {
        let mut v = view();
        v.primary = false;
        let l = build(&v, 900, 1.0);
        for a in [Action::ToggleSound, Action::ToggleMic, Action::ToggleCam, Action::Volume] {
            assert!(!l.items.iter().find(|i| i.action == a).unwrap().enabled, "{a:?}");
        }
        assert!(l.items.iter().find(|i| i.action == Action::ToggleInput).unwrap().enabled);
    }
}
