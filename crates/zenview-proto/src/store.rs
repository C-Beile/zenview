//! Lokaler Speicher: eigene Identität (X25519) und Liste gekoppelter Geräte.
//!
//! Hinweis: Der private Schlüssel liegt aktuell unverschlüsselt in einer Datei im
//! Benutzerprofil (Etappe 1). Schutz per Windows-DPAPI ist für die UI-Etappe geplant.

use crate::session::Keys;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct StoredPeer {
    pub name: String,
    pub public: String, // hex
    /// Zuletzt verwendete Adresse (nur Client: Host-Adresse "ip:port").
    pub addr: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct StoreData {
    name: String,
    private: String, // hex
    public: String,  // hex
    peers: Vec<StoredPeer>,
}

pub struct Store {
    path: PathBuf,
    data: StoreData,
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
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "Unbenanntes Gerät".into())
}

fn to32(s: &str) -> Result<[u8; 32]> {
    let v = hex::decode(s).map_err(|e| Error::Config(e.to_string()))?;
    v.try_into().map_err(|_| Error::Config("Schlüssel hat falsche Länge".into()))
}

impl Store {
    /// `role` ist "host" oder "client" (getrennte Dateien, damit beide auf einem PC testbar sind).
    pub fn load_or_create(role: &str) -> Result<Store> {
        let dir = config_dir();
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(format!("{role}.json"));
        if path.exists() {
            let data: StoreData = serde_json::from_slice(&std::fs::read(&path)?)
                .map_err(|e| Error::Config(format!("{}: {e}", path.display())))?;
            return Ok(Store { path, data });
        }
        let k = crate::session::generate_keys()?;
        let store = Store {
            path,
            data: StoreData {
                name: default_device_name(),
                private: hex::encode(k.private),
                public: hex::encode(k.public),
                peers: vec![],
            },
        };
        store.save()?;
        Ok(store)
    }

    pub fn save(&self) -> Result<()> {
        let tmp = self.path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&self.data).map_err(|e| Error::Config(e.to_string()))?)?;
        std::fs::rename(&tmp, &self.path)?;
        Ok(())
    }

    pub fn name(&self) -> &str {
        &self.data.name
    }

    pub fn keys(&self) -> Result<Keys> {
        Ok(Keys { private: to32(&self.data.private)?, public: to32(&self.data.public)? })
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

    /// Fügt ein Gerät hinzu bzw. aktualisiert Name/Adresse bei gleichem Schlüssel.
    pub fn add_peer(&mut self, name: &str, public: &[u8; 32], addr: Option<String>) -> Result<()> {
        let h = hex::encode(public);
        if let Some(p) = self.data.peers.iter_mut().find(|p| p.public == h) {
            p.name = name.to_string();
            if addr.is_some() {
                p.addr = addr;
            }
        } else {
            self.data.peers.push(StoredPeer { name: name.to_string(), public: h, addr });
        }
        self.save()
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
}
