//! Lokaler Speicher: eigene Identität (X25519), gekoppelte Geräte und – am Host – Freunde
//! mit ihren Geräten und Rechten.
//!
//! Der private Schlüssel wird unter Windows mit DPAPI an Gerät und Benutzerkonto gebunden
//! (siehe `protect`). Alles liegt portabel neben der EXE bzw. im Benutzerprofil, nie mit Admin.

use crate::session::Keys;
use crate::{Error, Result};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub fn now_unix() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct StoredPeer {
    pub name: String,
    pub public: String, // hex
    /// Zuletzt verwendete Adresse (nur Client: Host-Adresse "ip:port").
    pub addr: Option<String>,
    /// Adresse im Zenview-Netz, vom Host selbst mitgeteilt (nur Client): funktioniert auch von unterwegs.
    #[serde(default)]
    pub link_addr: Option<String>,
    /// Betriebssystem des Hosts („windows“, „mac“), falls bekannt (nur Client).
    #[serde(default)]
    pub os: String,
    /// Besitzer des Geräts (nur Host). Leer beim Client.
    #[serde(default)]
    pub friend: String,
    /// Gerät gesperrt (nur Host).
    #[serde(default)]
    pub blocked: bool,
    #[serde(default)]
    pub added_unix: u64,
    #[serde(default)]
    pub last_seen_unix: u64,
}

/// Rechte und Grenzen eines Freundes (nur Host).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct FriendPolicy {
    pub name: String,
    pub allow_input: bool,
    pub allow_gamepad: bool,
    /// Bei jedem Verbindungsaufbau am Host nachfragen.
    pub ask_each_time: bool,
    pub blocked: bool,
    /// Höchstzahl gekoppelter Geräte dieses Freundes.
    pub max_devices: u8,
}

impl Default for FriendPolicy {
    fn default() -> Self {
        FriendPolicy { name: String::new(), allow_input: true, allow_gamepad: true, ask_each_time: false, blocked: false, max_devices: 2 }
    }
}

#[derive(Serialize, Deserialize)]
struct StoreData {
    name: String,
    /// "dpapi:<base64>" (gebunden) oder Hex (nur wo DPAPI fehlt).
    private: String,
    public: String, // hex
    peers: Vec<StoredPeer>,
    #[serde(default)]
    friends: Vec<FriendPolicy>,
}

pub struct Store {
    path: PathBuf,
    data: StoreData,
    /// Wurde der Schlüssel per DPAPI gebunden?
    pub device_bound: bool,
}

/// Konfigurationsordner. Reihenfolge:
/// 1. `ZENVIEW_DIR` (Umgebungsvariable),
/// 2. portabel: Ordner `zenview-data` neben der EXE, sofern beschreibbar,
/// 3. Fallback: `%APPDATA%\Zenview` bzw. `~/.config/zenview`.
///
/// Es sind nie Administratorrechte nötig.
pub fn config_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("ZENVIEW_DIR") {
        return PathBuf::from(d);
    }
    // macOS: nie in das Programmpaket (.app) schreiben, sondern an den dafür vorgesehenen Ort.
    #[cfg(target_os = "macos")]
    if let Some(h) = std::env::var_os("HOME") {
        return PathBuf::from(h).join("Library/Application Support/Zenview");
    }
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.join("zenview-data"))) {
        if std::fs::create_dir_all(&dir).is_ok() {
            let probe = dir.join(".write-test");
            if std::fs::write(&probe, b"").is_ok() {
                let _ = std::fs::remove_file(&probe);
                return dir;
            }
        }
    }
    if let Some(d) = std::env::var_os("APPDATA") {
        return PathBuf::from(d).join("Zenview");
    }
    if let Some(h) = std::env::var_os("HOME") {
        return PathBuf::from(h).join(".config").join("zenview");
    }
    PathBuf::from(".")
}

pub fn default_device_name() -> String {
    let run = |cmd: &str, args: &[&str]| {
        let out = std::process::Command::new(cmd).args(args).output().ok()?;
        let s = String::from_utf8(out.stdout).ok()?.trim().chars().take(32).collect::<String>();
        (out.status.success() && valid_label(&s)).then_some(s)
    };
    if let Ok(n) = std::env::var("COMPUTERNAME") {
        return n;
    }
    let found = if cfg!(target_os = "macos") { run("/usr/sbin/scutil", &["--get", "ComputerName"]) } else { None };
    found.or_else(|| std::env::var("HOSTNAME").ok()).or_else(|| if cfg!(windows) { None } else { run("hostname", &[]) }).unwrap_or_else(|| "Unbenanntes Gerät".into())
}

fn to32(s: &str) -> Result<[u8; 32]> {
    let v = hex::decode(s).map_err(|e| Error::Config(e.to_string()))?;
    v.try_into().map_err(|_| Error::Config("Schlüssel hat falsche Länge".into()))
}

/// Namen von Freunden und Geräten: sichtbar, 1–32 Zeichen, keine Steuerzeichen.
pub fn valid_label(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty() && t.chars().count() <= 32 && !t.chars().any(|c| c.is_control())
}

pub fn encode_private(raw: &[u8; 32]) -> (String, bool) {
    match crate::protect::protect(raw) {
        Ok(b) => (format!("dpapi:{}", B64.encode(b)), true),
        Err(_) => (hex::encode(raw), false),
    }
}

pub fn decode_private(s: &str) -> Result<([u8; 32], bool)> {
    if let Some(b) = s.strip_prefix("dpapi:") {
        let blob = B64.decode(b).map_err(|e| Error::Config(e.to_string()))?;
        let raw = crate::protect::unprotect(&blob)?;
        let arr: [u8; 32] = raw.try_into().map_err(|_| Error::Config("Schlüssel hat falsche Länge".into()))?;
        Ok((arr, true))
    } else {
        Ok((to32(s)?, false))
    }
}

impl Store {
    /// `role` ist "host" oder "client" (getrennte Dateien, damit beide auf einem PC testbar sind).
    pub fn load_or_create(role: &str) -> Result<Store> {
        Self::load_or_create_in(&config_dir(), role)
    }

    pub fn load_or_create_in(dir: &std::path::Path, role: &str) -> Result<Store> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join(format!("{role}.json"));
        if path.exists() {
            let data: StoreData = serde_json::from_slice(&std::fs::read(&path)?).map_err(|e| Error::Config(format!("{}: {e}", path.display())))?;
            let (raw, bound) = decode_private(&data.private)?;
            let mut store = Store { path, data, device_bound: bound };
            // Alter Klartext-Schlüssel: jetzt an das Gerät binden (Migration).
            if !bound && crate::protect::available() {
                let (enc, ok) = encode_private(&raw);
                store.data.private = enc;
                store.device_bound = ok;
                store.save()?;
            }
            return Ok(store);
        }
        let k = crate::session::generate_keys()?;
        let (enc, bound) = encode_private(&k.private);
        let store = Store {
            path,
            data: StoreData { name: default_device_name(), private: enc, public: hex::encode(k.public), peers: vec![], friends: vec![] },
            device_bound: bound,
        };
        store.save()?;
        Ok(store)
    }

    pub fn save(&self) -> Result<()> {
        let tmp = self.path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&self.data).map_err(|e| Error::Config(e.to_string()))?)?;
        // Ohne DPAPI (macOS/Linux) schützt nur das Dateirecht den Schlüssel: ausschließlich für den eigenen Benutzer.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
        }
        std::fs::rename(&tmp, &self.path)?;
        Ok(())
    }

    pub fn name(&self) -> &str {
        &self.data.name
    }

    pub fn set_name(&mut self, name: &str) -> Result<()> {
        if !valid_label(name) {
            return Err(Error::Config("ungültiger Gerätename (1–32 Zeichen)".into()));
        }
        self.data.name = name.trim().to_string();
        self.save()
    }

    pub fn keys(&self) -> Result<Keys> {
        let (private, _) = decode_private(&self.data.private)?;
        Ok(Keys { private, public: to32(&self.data.public)? })
    }

    pub fn public_hex(&self) -> &str {
        &self.data.public
    }

    pub fn peers(&self) -> &[StoredPeer] {
        &self.data.peers
    }

    pub fn is_paired(&self, public: &[u8; 32]) -> bool {
        let h = hex::encode(public);
        self.data.peers.iter().any(|p| p.public == h)
    }

    pub fn find_by_name(&self, name: &str) -> Option<&StoredPeer> {
        self.data.peers.iter().find(|p| p.name.eq_ignore_ascii_case(name))
    }

    pub fn find_by_public(&self, public: &[u8; 32]) -> Option<&StoredPeer> {
        let h = hex::encode(public);
        self.data.peers.iter().find(|p| p.public == h)
    }

    /// Merkt sich, was ein Host über sich mitteilt. `true`, wenn etwas neu war.
    pub fn set_host_info(&mut self, name: &str, os: &str, addr: &str) -> Result<bool> {
        let Some(p) = self.data.peers.iter_mut().find(|p| p.name.eq_ignore_ascii_case(name)) else { return Ok(false) };
        let mut new = false;
        if matches!(os, "windows" | "mac" | "linux") && p.os != os {
            p.os = os.to_string();
            new = true;
        }
        if crate::clientnet::is_link_address(addr) && addr.len() <= 200 && p.link_addr.as_deref() != Some(addr) {
            p.link_addr = Some(addr.to_string());
            new = true;
        }
        if new {
            self.save()?;
        }
        Ok(new)
    }

    /// Alle bekannten Adressen eines Hosts, bevorzugte zuerst.
    pub fn addresses(p: &StoredPeer) -> Vec<String> {
        let mut v: Vec<String> = p.addr.iter().chain(&p.link_addr).filter(|a| !a.is_empty()).cloned().collect();
        v.dedup();
        v
    }

    /// Fügt ein Gerät hinzu bzw. aktualisiert Name/Adresse bei gleichem Schlüssel (Client-Seite).
    /// Heißt schon ein **anderer** Computer so, bekommt der neue einen Zusatz („Mac (2)“) – der Name ist hier
    /// das, worüber verbunden wird. Liefert den endgültigen Namen.
    pub fn add_peer(&mut self, name: &str, public: &[u8; 32], addr: Option<String>) -> Result<String> {
        let h = hex::encode(public);
        let taken = |n: &str| self.data.peers.iter().any(|p| p.public != h && p.name.eq_ignore_ascii_case(n));
        let name = &(1..100).map(|i| if i == 1 { name.to_string() } else { format!("{} ({i})", name.chars().take(27).collect::<String>()) }).find(|n| !taken(n)).unwrap_or_else(|| name.to_string());
        if let Some(p) = self.data.peers.iter_mut().find(|p| p.public == h) {
            p.name = name.to_string();
            if addr.is_some() {
                p.addr = addr;
            }
        } else {
            self.data.peers.push(StoredPeer { name: name.to_string(), public: h, addr, link_addr: None, os: String::new(), friend: String::new(), blocked: false, added_unix: now_unix(), last_seen_unix: 0 });
        }
        self.save()?;
        Ok(name.clone())
    }

    pub fn remove_peer(&mut self, name: &str) -> Result<bool> {
        let before = self.data.peers.len();
        self.data.peers.retain(|p| !p.name.eq_ignore_ascii_case(name));
        let removed = self.data.peers.len() != before;
        if removed {
            self.save()?;
        }
        Ok(removed)
    }

    pub fn peer_key(&self, p: &StoredPeer) -> Result<[u8; 32]> {
        to32(&p.public)
    }

    // ---- Freunde und ihre Geräte (Host) ----

    pub fn friends(&self) -> &[FriendPolicy] {
        &self.data.friends
    }

    pub fn friend(&self, name: &str) -> Option<&FriendPolicy> {
        self.data.friends.iter().find(|f| f.name.eq_ignore_ascii_case(name))
    }

    pub fn devices_of(&self, friend: &str) -> Vec<&StoredPeer> {
        self.data.peers.iter().filter(|p| p.friend.eq_ignore_ascii_case(friend)).collect()
    }

    /// Legt einen Freund an, falls er noch nicht existiert.
    pub fn ensure_friend(&mut self, name: &str) -> Result<()> {
        if !valid_label(name) {
            return Err(Error::Config("ungültiger Name (1–32 Zeichen, keine Steuerzeichen)".into()));
        }
        if self.friend(name).is_none() {
            self.data.friends.push(FriendPolicy { name: name.trim().to_string(), ..Default::default() });
            self.save()?;
        }
        Ok(())
    }

    pub fn update_friend(&mut self, name: &str, f: impl FnOnce(&mut FriendPolicy)) -> Result<()> {
        let p = self.data.friends.iter_mut().find(|x| x.name.eq_ignore_ascii_case(name)).ok_or_else(|| Error::Config("Freund nicht gefunden".into()))?;
        let keep = p.name.clone();
        f(p);
        p.name = keep;
        p.max_devices = p.max_devices.clamp(1, 10);
        self.save()
    }

    pub fn remove_friend(&mut self, name: &str) -> Result<()> {
        self.data.friends.retain(|f| !f.name.eq_ignore_ascii_case(name));
        self.data.peers.retain(|p| !p.friend.eq_ignore_ascii_case(name));
        self.save()
    }

    /// Registriert ein Gerät unter einem Freund (Host-Seite nach erfolgreichem Koppeln).
    pub fn add_device(&mut self, friend: &str, device_name: &str, public: &[u8; 32]) -> Result<()> {
        let fname = self.friend(friend).ok_or_else(|| Error::Config("Freund nicht gefunden".into()))?.name.clone();
        let h = hex::encode(public);
        if self.data.peers.iter().any(|p| p.public == h && !p.friend.eq_ignore_ascii_case(&fname)) {
            return Err(Error::Config("dieses Gerät gehört bereits einem anderen Freund".into()));
        }
        // Gleiches Gerät erneut gekoppelt: Name aktualisieren, Besitzer bleibt.
        if let Some(p) = self.data.peers.iter_mut().find(|p| p.public == h) {
            p.name = device_name.to_string();
            return self.save();
        }
        let mut name = if valid_label(device_name) { device_name.trim().to_string() } else { "Gerät".to_string() };
        let mut n = 2;
        while self.data.peers.iter().any(|p| p.friend.eq_ignore_ascii_case(&fname) && p.name.eq_ignore_ascii_case(&name)) {
            name = format!("{} ({n})", device_name.trim());
            n += 1;
        }
        self.data.peers.push(StoredPeer { name, public: h, addr: None, link_addr: None, os: String::new(), friend: fname, blocked: false, added_unix: now_unix(), last_seen_unix: 0 });
        self.save()
    }

    pub fn set_device_blocked(&mut self, public_hex: &str, blocked: bool) -> Result<bool> {
        let Some(p) = self.data.peers.iter_mut().find(|p| p.public == public_hex) else { return Ok(false) };
        p.blocked = blocked;
        self.save()?;
        Ok(true)
    }

    pub fn remove_device(&mut self, public_hex: &str) -> Result<bool> {
        let before = self.data.peers.len();
        self.data.peers.retain(|p| p.public != public_hex);
        let removed = self.data.peers.len() != before;
        if removed {
            self.save()?;
        }
        Ok(removed)
    }

    pub fn touch_seen(&mut self, public: &[u8; 32]) {
        let h = hex::encode(public);
        if let Some(p) = self.data.peers.iter_mut().find(|p| p.public == h) {
            p.last_seen_unix = now_unix();
            let _ = self.save();
        }
    }
}

#[cfg(test)]
mod peer_tests {
    use super::*;

    #[test]
    fn same_name_different_computer_gets_a_suffix() {
        let d = std::env::temp_dir().join(format!("zv-store-{}", std::process::id()));
        let mut s = Store::load_or_create_in(&d, "client").unwrap();
        assert_eq!(s.add_peer("MacBook", &[1; 32], Some("10.0.0.1".into())).unwrap(), "MacBook");
        assert_eq!(s.add_peer("MacBook", &[2; 32], Some("10.0.0.2".into())).unwrap(), "MacBook (2)");
        assert_eq!(s.add_peer("MacBook", &[1; 32], Some("10.0.0.9".into())).unwrap(), "MacBook", "gleicher Schlüssel = derselbe Computer");
        assert_eq!(s.peers().len(), 2);
        assert_eq!(s.find_by_name("macbook").unwrap().addr.as_deref(), Some("10.0.0.9"));

        let link = format!("zv:{}", "a".repeat(64));
        assert!(s.set_host_info("MacBook", "mac", &link).unwrap());
        assert!(!s.set_host_info("MacBook", "mac", &link).unwrap(), "unverändert");
        assert!(!s.set_host_info("MacBook", "<b>", "evil.example:1").unwrap(), "nur Bekanntes übernehmen");
        let s = Store::load_or_create_in(&d, "client").unwrap();
        assert_eq!(Store::addresses(s.find_by_name("MacBook").unwrap()), vec!["10.0.0.9".to_string(), link]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(d.join("client.json")).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}
