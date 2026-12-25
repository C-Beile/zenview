//! Steuernachrichten (über den verschlüsselten TCP-Kanal, postcard-serialisiert).

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct ClientHello {
    pub name: String,
    /// Index des gewünschten Host-Monitors.
    pub monitor: u8,
    pub max_fps: u8,
    pub bitrate_kbps: u32,
    /// 0 = native Auflösung, sonst gewünschte Höhe (der Host skaliert, nie hochskalieren).
    pub target_height: u32,
    /// Gewünschte Zusatzfunktionen (`audio::FEATURE_*`): dieses Fenster soll Ton empfangen / Mikrofon senden.
    pub features: u32,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct MonitorInfo {
    pub index: u8,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
    /// Position des Monitors auf dem Host-Desktop (linke obere Ecke, Pixel; kann negativ sein).
    #[serde(default)]
    pub x: i32,
    #[serde(default)]
    pub y: i32,
    /// Virtueller Monitor (Zenview-Treiber für virtuelle Bildschirme)
    #[serde(default)]
    pub virt: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct StreamInfo {
    pub monitor: u8,
    pub width: u32,
    pub height: u32,
    pub fps: u8,
    pub bitrate_kbps: u32,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Welcome {
    pub host_name: String,
    pub monitors: Vec<MonitorInfo>,
    pub stream: StreamInfo,
    /// Was der Host für dieses Fenster tatsächlich tut (`audio::FEATURE_*`): Ton wird gesendet / Mikrofon wird angenommen.
    pub features: u32,
    /// Falls der Host eine gewünschte Funktion nicht anbietet: kurzer Grund für die Anzeige (leer = alles gut).
    pub note: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    X1,
    X2,
}

/// Zustand eines Xbox-360-kompatiblen Gamepads (XUSB-Layout).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GamepadState {
    pub index: u8,
    /// XUSB-Buttonmaske (DPAD, START, BACK, Thumbs, Schultertasten, A/B/X/Y).
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub lx: i16,
    pub ly: i16,
    pub rx: i16,
    pub ry: i16,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub enum InputEvent {
    /// Absolute Position, normalisiert 0..1 innerhalb des gestreamten Monitors.
    MouseAbs { x: f32, y: f32 },
    /// Relative Bewegung (Spielmodus mit gefangener Maus).
    MouseRel { dx: i32, dy: i32 },
    MouseButton { button: MouseButton, down: bool },
    /// Rad in Einheiten von 1/120 Raststufe (Windows-WHEEL_DELTA).
    Wheel { dx: i32, dy: i32 },
    /// Hardware-Scancode (Set 1), `extended` = E0-Präfix.
    Key { scancode: u16, extended: bool, down: bool },
    Gamepad(GamepadState),
    /// Alle gedrückten Tasten/Buttons loslassen (z. B. bei Fokusverlust).
    ReleaseAll,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct CursorShape {
    pub width: u32,
    pub height: u32,
    pub hot_x: u32,
    pub hot_y: u32,
    /// BGRA, nicht vormultipliziert, width*height*4 Bytes.
    pub bgra: Vec<u8>,
}

/// Ein Stück Text aus der Zwischenablage (siehe `clipboard`).
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct ClipPart {
    pub first: bool,
    pub last: bool,
    pub data: Vec<u8>,
}

// Inhalt der Zwischenablage nie versehentlich ins Log schreiben.
impl std::fmt::Debug for ClipPart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ClipPart({} Bytes)", self.data.len())
    }
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum ClientMsg {
    Hello(ClientHello),
    Input(InputEvent),
    /// Client hat Bilder verloren und braucht ein neues Keyframe.
    RequestIdr,
    Ping(u64),
    /// Einen virtuellen Monitor anlegen (der Host muss das erlaubt/bestätigt haben).
    VdisplayAdd { width: u32, height: u32, hz: u32 },
    /// Den zuletzt angelegten virtuellen Monitor entfernen.
    VdisplayRemove,
    Bye,
    /// Zwischenablage (nur, wenn `FEATURE_CLIP` ausgehandelt ist). Neue Nachrichten immer hinten anfügen.
    Clip(ClipPart),
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub enum HostMsg {
    Welcome(Welcome),
    Pong(u64),
    CursorShape(CursorShape),
    CursorVisible(bool),
    /// Position des Host-Mauszeigers auf dem Desktop (Pixel) – für den nahtlosen Wechsel zwischen Fenstern.
    CursorPos { x: i32, y: i32 },
    /// Neue Monitorliste (nach Anlegen/Entfernen virtueller Monitore).
    Monitors(Vec<MonitorInfo>),
    /// Antwort auf `VdisplayAdd`/`VdisplayRemove`: ok oder Grund der Ablehnung.
    VdisplayResult { ok: bool, note: String },
    Bye(String),
    /// Zwischenablage (nur, wenn `FEATURE_CLIP` ausgehandelt ist).
    Clip(ClipPart),
    /// Der Stream muss neu aufgebaut werden (z. B. Auflösung geändert): der Client verbindet sich selbst neu.
    /// Nur, wenn der Client `FEATURE_RESTART` gewünscht hat, sonst `Bye`.
    Restart(String),
    /// Nur mit `FEATURE_HOST_INFO`: Betriebssystem des Hosts („windows“/„mac“) und seine Adresse im
    /// Zenview-Netz („zv:…“, leer = keine).
    HostInfo { os: String, link_addr: String },
}
