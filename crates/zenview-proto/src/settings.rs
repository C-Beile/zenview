//! Einstellungen für Client und Host (JSON im Konfigordner, ohne Admin, portabel).
//! Ungültige Werte werden beim Setzen abgelehnt bzw. beim Laden auf den erlaubten Bereich begrenzt.

use crate::store::config_dir;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

fn parse_bool(v: &str) -> Result<bool> {
    match v.to_ascii_lowercase().as_str() {
        "1" | "true" | "an" | "ein" | "on" | "ja" | "yes" => Ok(true),
        "0" | "false" | "aus" | "off" | "nein" | "no" => Ok(false),
        _ => Err(Error::Config(format!("'{v}' ist kein Ja/Nein-Wert (an/aus)"))),
    }
}

/// Gerätename aus der Eingabe: „(Standard)“ bzw. leer = Standardgerät.
fn device_name(v: &str) -> String {
    let v = v.trim();
    if v == "(Standard)" { String::new() } else { v.chars().take(120).collect() }
}

fn parse_num<T: std::str::FromStr + PartialOrd + std::fmt::Display>(v: &str, min: T, max: T) -> Result<T> {
    let n: T = v.parse().map_err(|_| Error::Config(format!("'{v}' ist keine gültige Zahl")))?;
    if n < min || n > max {
        return Err(Error::Config(format!("Wert {n} außerhalb von {min}..{max}")));
    }
    Ok(n)
}

pub struct Entry {
    pub key: &'static str,
    pub value: String,
    pub help: &'static str,
}

fn load_file<T: for<'a> Deserialize<'a> + Default>(name: &str) -> Result<T> {
    let p = config_dir().join(name);
    if !p.exists() {
        return Ok(T::default());
    }
    serde_json::from_slice(&std::fs::read(&p)?).map_err(|e| Error::Config(format!("{}: {e}", p.display())))
}

fn save_file<T: Serialize>(name: &str, v: &T) -> Result<()> {
    let dir = config_dir();
    std::fs::create_dir_all(&dir)?;
    let p = dir.join(name);
    let tmp = p.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(v).map_err(|e| Error::Config(e.to_string()))?)?;
    std::fs::rename(&tmp, &p)?;
    Ok(())
}

/// Qualitätsstufe: ein Klick statt drei Zahlen (Bildrate, Bandbreite, Auflösung).
pub struct Preset {
    pub key: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    pub fps: u8,
    pub bitrate_mbps: u32,
    /// 0 = Originalauflösung
    pub height: u32,
}

pub const PRESETS: [Preset; 3] = [
    Preset { key: "sparsam", label: "Sparsam", hint: "für WLAN und unterwegs", fps: 60, bitrate_mbps: 10, height: 720 },
    Preset { key: "ausgewogen", label: "Ausgewogen", hint: "passt fast immer", fps: 60, bitrate_mbps: 30, height: 0 },
    Preset { key: "beste", label: "Beste", hint: "Heimnetz mit Kabel", fps: 120, bitrate_mbps: 60, height: 0 },
];

pub fn preset_of(fps: u8, bitrate_mbps: u32, height: u32) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| (p.fps, p.bitrate_mbps, p.height) == (fps, bitrate_mbps, height))
}

// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct ClientSettings {
    /// Welcher Host-Monitor gestreamt wird.
    pub monitor: u8,
    pub fps: u8,
    /// Maximale Bandbreite in Mbit/s.
    pub bitrate_mbps: u32,
    /// 0 = native Host-Auflösung, sonst Zielhöhe in Pixeln (Host skaliert, z. B. 1080).
    pub resolution_height: u32,
    pub vsync: bool,
    pub fullscreen: bool,
    /// Maus beim Verbinden sofort fangen (Immersive-/Spielmodus).
    pub capture_mouse_on_connect: bool,
    /// Immersiv: Maus bleibt im Fenster gefangen (wechselt nur per Übergabe zwischen Monitor-Fenstern)
    /// und Windows-Taste, Alt+Tab, Alt+Esc, Strg+Esc, Alt+F4 gehen an den Host statt an diesen PC.
    pub immersive: bool,
    /// Text-Zwischenablage mit dem Host abgleichen.
    pub clipboard: bool,
    /// Nach einem Verbindungsabbruch automatisch neu verbinden.
    pub reconnect: bool,
    /// Nur Mac: Cmd wirkt am Host wie Strg (Cmd+C kopiert), Ctrl wie die Windows-Taste.
    pub cmd_as_ctrl: bool,
    /// Latenz-/FPS-Anzeige in der Titelzeile.
    pub show_stats: bool,
    /// Ton des Hosts hier abspielen.
    pub audio: bool,
    /// Lautstärke 0..100.
    pub volume: u8,
    /// Mein Mikrofon an den Host senden. Standardmäßig aus (Privatsphäre): erst bewusst einschalten.
    pub mic: bool,
    /// Mikrofon-Gerät (Teil des Namens); leer = Standardmikrofon.
    pub mic_device: String,
    /// Ausgabegerät für den Host-Ton (Teil des Namens); leer = Standard-Lautsprecher.
    pub audio_device: String,
    /// Meine Webcam an den Host senden (erscheint dort als Kamera). Standardmäßig aus.
    pub camera: bool,
    /// Kamera (Teil des Namens); leer = erste Kamera.
    pub camera_device: String,
}

impl Default for ClientSettings {
    fn default() -> Self {
        ClientSettings { monitor: 0, fps: 60, bitrate_mbps: 30, resolution_height: 0, vsync: false, fullscreen: false, capture_mouse_on_connect: false, immersive: false, clipboard: true, reconnect: true, cmd_as_ctrl: false, show_stats: true, audio: true, volume: 100, mic: false, mic_device: String::new(), audio_device: String::new(), camera: false, camera_device: String::new() }
    }
}

impl ClientSettings {
    const FILE: &'static str = "client-settings.json";

    pub fn load() -> Result<Self> {
        let mut s: Self = load_file(Self::FILE)?;
        s.sanitize();
        Ok(s)
    }
    pub fn save(&self) -> Result<()> {
        save_file(Self::FILE, self)
    }
    pub fn sanitize(&mut self) {
        self.fps = self.fps.clamp(10, 144);
        self.bitrate_mbps = self.bitrate_mbps.clamp(1, 200);
        self.volume = self.volume.min(100);
        if self.resolution_height != 0 {
            self.resolution_height = self.resolution_height.clamp(240, 4320);
        }
    }

    pub fn set(&mut self, key: &str, v: &str) -> Result<()> {
        match key {
            "monitor" => self.monitor = parse_num(v, 0, 15)?,
            "fps" => self.fps = parse_num(v, 10, 144)?,
            "bitrate_mbps" => self.bitrate_mbps = parse_num(v, 1, 200)?,
            "resolution_height" => {
                self.resolution_height = if matches!(v, "native" | "host" | "0") { 0 } else { parse_num(v, 240, 4320)? }
            }
            "vsync" => self.vsync = parse_bool(v)?,
            "fullscreen" => self.fullscreen = parse_bool(v)?,
            "capture_mouse_on_connect" => self.capture_mouse_on_connect = parse_bool(v)?,
            "immersive" => self.immersive = parse_bool(v)?,
            "preset" => {
                let p = PRESETS.iter().find(|p| p.key == v).ok_or_else(|| Error::Config("preset: sparsam, ausgewogen oder beste".into()))?;
                (self.fps, self.bitrate_mbps, self.resolution_height) = (p.fps, p.bitrate_mbps, p.height);
            }
            "clipboard" => self.clipboard = parse_bool(v)?,
            "reconnect" => self.reconnect = parse_bool(v)?,
            "cmd_as_ctrl" => self.cmd_as_ctrl = parse_bool(v)?,
            "show_stats" => self.show_stats = parse_bool(v)?,
            "audio" => self.audio = parse_bool(v)?,
            "volume" => self.volume = parse_num(v, 0, 100)?,
            "mic" => self.mic = parse_bool(v)?,
            "mic_device" => self.mic_device = device_name(v),
            "audio_device" => self.audio_device = device_name(v),
            "camera" => self.camera = parse_bool(v)?,
            "camera_device" => self.camera_device = device_name(v),
            _ => return Err(Error::Config(format!("unbekannte Einstellung '{key}'"))),
        }
        Ok(())
    }

    pub fn entries(&self) -> Vec<Entry> {
        let b = |v: bool| if v { "an" } else { "aus" }.to_string();
        let d = |v: &str| if v.is_empty() { "(Standard)".to_string() } else { v.to_string() };
        vec![
            Entry { key: "monitor", value: self.monitor.to_string(), help: "Host-Monitor, der gestreamt wird (Index, siehe zenview-host --list-monitors)" },
            Entry { key: "fps", value: self.fps.to_string(), help: "Ziel-Bildrate 10..144" },
            Entry { key: "bitrate_mbps", value: self.bitrate_mbps.to_string(), help: "maximale Bandbreite in Mbit/s (1..200); höher = schärfer, aber mehr Latenz/Netzlast" },
            Entry { key: "resolution_height", value: if self.resolution_height == 0 { "native".into() } else { self.resolution_height.to_string() }, help: "Auflösung des Streams: native oder Zielhöhe (z. B. 1080, 720); der Host skaliert" },
            Entry { key: "vsync", value: b(self.vsync), help: "VSync am Client: ruhiges Bild, aber etwas mehr Latenz. Aus = Tearing erlaubt (niedrigste Latenz)" },
            Entry { key: "fullscreen", value: b(self.fullscreen), help: "im Vollbild starten" },
            Entry { key: "capture_mouse_on_connect", value: b(self.capture_mouse_on_connect), help: "Maus beim Verbinden fangen (Spielmodus, relative Bewegung)" },
            Entry { key: "immersive", value: b(self.immersive), help: "Immersiv: Maus bleibt gefangen, Windows-Taste/Alt+Tab/Alt+F4 wirken am Host statt an diesem PC. Verlassen: Strg+Alt+I oder Strg+Alt+M" },
            Entry { key: "clipboard", value: b(self.clipboard), help: "Kopierten Text zwischen beiden Computern abgleichen (nur Text, nur solange das Stream-Fenster offen ist)" },
            Entry { key: "reconnect", value: b(self.reconnect), help: "Bricht die Verbindung ab, versucht Zenview es bis zu einer Minute lang selbst erneut" },
            Entry { key: "cmd_as_ctrl", value: b(self.cmd_as_ctrl), help: "Nur am Mac: Cmd wirkt am Host wie Strg (Cmd+C kopiert), Ctrl wie die Windows-Taste" },
            Entry { key: "show_stats", value: b(self.show_stats), help: "Latenz/FPS/Bitrate in der Titelzeile anzeigen" },
            Entry { key: "audio", value: b(self.audio), help: "Ton des Host-PCs hier abspielen" },
            Entry { key: "volume", value: self.volume.to_string(), help: "Lautstärke des Host-Tons (0..100)" },
            Entry { key: "mic", value: b(self.mic), help: "Mein Mikrofon an den Host senden (aus = nichts verlässt meinen PC). Auch im Stream jederzeit mit Strg+Alt+K umschaltbar" },
            Entry { key: "mic_device", value: d(&self.mic_device), help: "Welches Mikrofon (Teil des Namens, z. B. 'Headset'); leer = Standardmikrofon" },
            Entry { key: "camera", value: b(self.camera), help: "Meine Webcam an den Host senden (dort als Kamera sichtbar). Aus = nichts verlässt meinen PC. Im Stream mit Strg+Alt+V umschaltbar" },
            Entry { key: "camera_device", value: d(&self.camera_device), help: "Welche Kamera (Teil des Namens); leer = die erste gefundene" },
            Entry { key: "audio_device", value: d(&self.audio_device), help: "Auf welchem Ausgabegerät der Host-Ton läuft (Teil des Namens); leer = Standard" },
        ]
    }
}

// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct HostSettings {
    /// Host nimmt Verbindungen an. Aus = alle Sitzungen werden abgelehnt (Koppeln bleibt möglich).
    pub hosting_enabled: bool,
    pub port: u16,
    /// Obergrenze für die vom Client gewünschte Bandbreite (Mbit/s).
    pub max_bitrate_mbps: u32,
    pub max_fps: u8,
    /// Anteil Fehlerkorrektur (FEC) in Prozent; 0 = aus.
    pub fec_percent: u8,
    /// Tastatur- und Mauseingaben des Clients zulassen (aus = nur zuschauen).
    pub allow_input: bool,
    /// Gamepad-Eingaben des Clients zulassen.
    pub allow_gamepad: bool,
    /// Neue Geräte (beim Koppeln) und Verbindungen von Freunden mit „jedes Mal fragen“ müssen am Host bestätigt werden.
    pub confirm_new_devices: bool,
    /// Port im Router automatisch per UPnP freigeben (für Verbindungen aus dem Internet).
    pub upnp: bool,
    /// Zenview-Netz: Verbindungen über NAT/CGNAT ohne Portfreigabe (Hole-Punching, Relay-Fallback).
    pub link_enabled: bool,
    /// Eigener Relay-Server (URL) statt der Standard-Relays; leer = Standard.
    pub relay_url: String,
    /// Ton dieses PCs an verbundene Clients senden.
    pub allow_audio: bool,
    /// Mikrofon des Clients annehmen und auf dem Ausgabegerät `mic_output` abspielen.
    pub allow_mic: bool,
    /// Ausgabegerät (Teil des Namens), das als „Mikrofon“ dient, z. B. der Eingang eines virtuellen Audiokabels
    /// („CABLE Input“). Leer = automatisch nach bekannten virtuellen Kabeln suchen.
    pub mic_output: String,
    /// Kamera des Clients annehmen und als virtuelle Kamera bereitstellen (Windows 11, einmalige Installation).
    pub allow_camera: bool,
    /// Gäste dürfen virtuelle Monitore anlegen: "aus", "fragen" (jedes Mal am Host bestätigen) oder "erlauben".
    /// Wirkt nur, wenn der Treiber eingerichtet ist (einmalig, Administrator, optional).
    pub vdisplay: String,
    /// Symbol im Infobereich der Taskleiste (Tray): Zenview läuft nach dem Schließen des Fensters dort weiter.
    pub tray: bool,
    /// Zenview beim Anmelden in Windows automatisch starten (Eintrag nur für deinen Benutzer, ohne Admin).
    pub autostart: bool,
    /// Beim automatischen Start kein Fenster öffnen, nur das Tray-Symbol zeigen.
    pub start_hidden: bool,
    /// Text-Zwischenablage mit verbundenen Geräten abgleichen.
    pub allow_clipboard: bool,
    /// Im eigenen Netzwerk gefunden werden (Name und Port, kein Zugang).
    pub discoverable: bool,
    /// Computer nicht schlafen lassen, solange Zenview läuft.
    pub keep_awake: bool,
}

impl Default for HostSettings {
    fn default() -> Self {
        HostSettings { allow_clipboard: true, discoverable: true, keep_awake: false, tray: true, autostart: false, start_hidden: true, vdisplay: "fragen".into(), allow_camera: true, allow_audio: true, allow_mic: true, mic_output: String::new(), hosting_enabled: true, port: crate::DEFAULT_PORT, max_bitrate_mbps: 100, max_fps: 144, fec_percent: 10, allow_input: true, allow_gamepad: true, confirm_new_devices: true, upnp: true, link_enabled: true, relay_url: String::new() }
    }
}

impl HostSettings {
    const FILE: &'static str = "host-settings.json";

    pub fn load() -> Result<Self> {
        let mut s: Self = load_file(Self::FILE)?;
        s.sanitize();
        Ok(s)
    }
    pub fn save(&self) -> Result<()> {
        save_file(Self::FILE, self)
    }
    pub fn sanitize(&mut self) {
        self.max_bitrate_mbps = self.max_bitrate_mbps.clamp(1, 200);
        self.max_fps = self.max_fps.clamp(10, 144);
        self.fec_percent = self.fec_percent.min(50);
        if !matches!(self.vdisplay.as_str(), "aus" | "fragen" | "erlauben") {
            self.vdisplay = "fragen".into();
        }
        if self.port < 1024 {
            self.port = crate::DEFAULT_PORT;
        }
    }

    pub fn set(&mut self, key: &str, v: &str) -> Result<()> {
        match key {
            "hosting_enabled" => self.hosting_enabled = parse_bool(v)?,
            "port" => self.port = parse_num(v, 1024, 65535)?,
            "max_bitrate_mbps" => self.max_bitrate_mbps = parse_num(v, 1, 200)?,
            "max_fps" => self.max_fps = parse_num(v, 10, 144)?,
            "fec_percent" => self.fec_percent = parse_num(v, 0, 50)?,
            "allow_input" => self.allow_input = parse_bool(v)?,
            "allow_gamepad" => self.allow_gamepad = parse_bool(v)?,
            "confirm_new_devices" => self.confirm_new_devices = parse_bool(v)?,
            "tray" => self.tray = parse_bool(v)?,
            "autostart" => self.autostart = parse_bool(v)?,
            "start_hidden" => self.start_hidden = parse_bool(v)?,
            "upnp" => self.upnp = parse_bool(v)?,
            "link_enabled" => self.link_enabled = parse_bool(v)?,
            "allow_audio" => self.allow_audio = parse_bool(v)?,
            "allow_mic" => self.allow_mic = parse_bool(v)?,
            "allow_camera" => self.allow_camera = parse_bool(v)?,
            "allow_clipboard" => self.allow_clipboard = parse_bool(v)?,
            "discoverable" => self.discoverable = parse_bool(v)?,
            "keep_awake" => self.keep_awake = parse_bool(v)?,
            "mic_output" => self.mic_output = device_name(v),
            "vdisplay" => {
                let v = v.trim().to_lowercase();
                if !matches!(v.as_str(), "aus" | "fragen" | "erlauben") {
                    return Err(Error::Config("vdisplay: aus, fragen oder erlauben".into()));
                }
                self.vdisplay = v;
            }
            "relay_url" => {
                let v = v.trim();
                let v = if v == "(Standard)" { "" } else { v };
                if !v.is_empty() && !(v.starts_with("https://") || v.starts_with("http://")) {
                    return Err(Error::Config("relay_url muss mit https:// beginnen (oder leer sein)".into()));
                }
                self.relay_url = v.to_string();
            }
            _ => return Err(Error::Config(format!("unbekannte Einstellung '{key}'"))),
        }
        Ok(())
    }

    pub fn entries(&self) -> Vec<Entry> {
        let b = |v: bool| if v { "an" } else { "aus" }.to_string();
        vec![
            Entry { key: "tray", value: b(self.tray), help: "Symbol im Infobereich der Taskleiste: Zenview läuft nach dem Schließen des Fensters dort weiter (Klick öffnet es, Rechtsklick zeigt das Menü)" },
            Entry { key: "autostart", value: b(self.autostart), help: "Zenview beim Anmelden in Windows automatisch starten (nur für dein Benutzerkonto, ohne Admin). Vor der Anmeldung (Sperrbildschirm) startet es dadurch noch nicht" },
            Entry { key: "start_hidden", value: b(self.start_hidden), help: "Beim automatischen Start kein Fenster öffnen, nur das Tray-Symbol zeigen (nur sinnvoll mit „Tray“)" },
            Entry { key: "hosting_enabled", value: b(self.hosting_enabled), help: "Host nimmt Verbindungen an (aus = Sitzungen werden abgelehnt)" },
            Entry { key: "port", value: self.port.to_string(), help: "TCP+UDP-Port (1024..65535); Client muss denselben nutzen" },
            Entry { key: "max_bitrate_mbps", value: self.max_bitrate_mbps.to_string(), help: "Bandbreiten-Obergrenze für Clients in Mbit/s" },
            Entry { key: "max_fps", value: self.max_fps.to_string(), help: "Bildraten-Obergrenze für Clients" },
            Entry { key: "fec_percent", value: self.fec_percent.to_string(), help: "Fehlerkorrektur in % (0..50); mehr = robuster bei Paketverlust, kostet Bandbreite" },
            Entry { key: "allow_input", value: b(self.allow_input), help: "Tastatur/Maus vom Client zulassen (aus = nur zuschauen)" },
            Entry { key: "allow_gamepad", value: b(self.allow_gamepad), help: "Gamepad vom Client zulassen" },
            Entry { key: "allow_audio", value: b(self.allow_audio), help: "Ton dieses PCs an den Client senden" },
            Entry { key: "allow_clipboard", value: b(self.allow_clipboard), help: "Kopierten Text mit dem verbundenen Gerät abgleichen (nur Text; Einträge, die Passwortmanager als geheim markieren, nie)" },
            Entry { key: "discoverable", value: b(self.discoverable), help: "Im eigenen Netzwerk automatisch gefunden werden (zeigt nur Name und Port, gibt keinen Zugang)" },
            Entry { key: "keep_awake", value: b(self.keep_awake), help: "Computer nicht in den Ruhezustand gehen lassen, solange Zenview läuft (sonst ist er im Schlaf nicht erreichbar)" },
            Entry { key: "allow_camera", value: b(self.allow_camera), help: "Kamera des Clients annehmen (erscheint als virtuelle Kamera „Zenview Kamera“; nur während einer Verbindung)" },
            Entry { key: "allow_mic", value: b(self.allow_mic), help: "Mikrofon des Clients annehmen (nur wenn der Client es einschaltet)" },
            Entry { key: "vdisplay", value: self.vdisplay.clone(), help: "Gäste dürfen virtuelle Monitore anlegen: aus / fragen (jedes Mal am Host bestätigen) / erlauben. Braucht den einmalig eingerichteten Treiber" },
            Entry { key: "mic_output", value: if self.mic_output.is_empty() { "(Standard)".into() } else { self.mic_output.clone() }, help: "Ausgabegerät, das als Mikrofon dient (virtuelles Audiokabel, z. B. 'CABLE Input'); leer = automatisch suchen" },
            Entry { key: "link_enabled", value: b(self.link_enabled), help: "Zenview-Netz: Verbindungen über das Internet auch hinter CGNAT/Router ohne Portfreigabe (nutzt Relay-Server, die nur verschlüsselte Pakete sehen); wirkt nach Neustart" },
            Entry { key: "relay_url", value: if self.relay_url.is_empty() { "(Standard)".into() } else { self.relay_url.clone() }, help: "eigener Relay-Server (https://…) statt der Standard-Relays; leer lassen für Standard; nach Neustart" },
            Entry { key: "upnp", value: b(self.upnp), help: "Port beim Start automatisch im Router freigeben (UPnP), damit Freunde aus dem Internet verbinden können; wirkt nach Neustart" },
            Entry { key: "confirm_new_devices", value: b(self.confirm_new_devices), help: "neue Geräte am Host bestätigen (empfohlen). Aus = jede Einladung mit richtiger PIN wird sofort zugelassen" },
        ]
    }
}

pub fn print_entries(entries: &[Entry]) {
    for e in entries {
        println!("  {:<26} = {:<8} {}", e.key, e.value, e.help);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_and_autostart_settings() {
        let mut s = HostSettings::default();
        assert!(s.tray && !s.autostart && s.start_hidden);
        s.set("autostart", "an").unwrap();
        s.set("tray", "aus").unwrap();
        assert!(s.autostart && !s.tray);
        assert!(s.set("autostart", "vielleicht").is_err());
        let keys: Vec<_> = s.entries().iter().map(|e| e.key).collect();
        for p in &PRESETS {
            let mut c = ClientSettings::default();
            c.set("preset", p.key).unwrap();
            assert_eq!(preset_of(c.fps, c.bitrate_mbps, c.resolution_height).unwrap().key, p.key);
        }
        let d = ClientSettings::default();
        assert_eq!(preset_of(d.fps, d.bitrate_mbps, d.resolution_height).unwrap().key, "ausgewogen", "Standard ist eine der Stufen");
        for k in ["tray", "autostart", "start_hidden", "vdisplay"] {
            assert!(keys.contains(&k), "{k}");
        }
        // alte Dateien ohne die neuen Felder laden mit Standardwerten
        let old: HostSettings = serde_json::from_str(r#"{"port":47990}"#).unwrap();
        assert!(old.tray && !old.autostart);
        let mut v = HostSettings::default();
        assert!(v.set("vdisplay", "erlauben").is_ok() && v.set("vdisplay", "x").is_err());
    }

    #[test]
    fn client_set_validates() {
        let mut s = ClientSettings::default();
        s.set("fps", "120").unwrap();
        s.set("resolution_height", "1080").unwrap();
        s.set("vsync", "an").unwrap();
        assert_eq!((s.fps, s.resolution_height, s.vsync), (120, 1080, true));
        s.set("resolution_height", "native").unwrap();
        assert_eq!(s.resolution_height, 0);
        assert!(s.set("fps", "500").is_err());
        assert!(s.set("fps", "abc").is_err());
        assert!(s.set("vsync", "vielleicht").is_err());
        assert!(s.set("gibtsnicht", "1").is_err());
    }

    #[test]
    fn host_set_validates_and_sanitizes() {
        let mut s = HostSettings::default();
        s.set("port", "50000").unwrap();
        assert!(s.set("port", "80").is_err());
        s.set("allow_input", "aus").unwrap();
        assert!(!s.allow_input);
        let mut bad = HostSettings { port: 5, fec_percent: 99, max_bitrate_mbps: 0, ..Default::default() };
        bad.sanitize();
        assert_eq!((bad.port, bad.fec_percent, bad.max_bitrate_mbps), (crate::DEFAULT_PORT, 50, 1));
    }

    #[test]
    fn partial_json_uses_defaults() {
        let s: ClientSettings = serde_json::from_str(r#"{"fps": 90}"#).unwrap();
        assert_eq!(s.fps, 90);
        assert_eq!(s.bitrate_mbps, 30);
    }
}
