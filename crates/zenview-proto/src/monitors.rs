//! Merkt sich die Monitorliste jedes gekoppelten Hosts (aus der letzten Verbindung), damit die
//! Oberfläche schon vor dem Verbinden zeigen kann, welche Bildschirme der Host hat.

use crate::control::MonitorInfo;
use crate::store::config_dir;
use std::collections::BTreeMap;

const FILE: &str = "host-monitors.json";

pub fn load_all() -> BTreeMap<String, Vec<MonitorInfo>> {
    std::fs::read(config_dir().join(FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn load(host: &str) -> Vec<MonitorInfo> {
    load_all().remove(host).unwrap_or_default()
}

pub fn save(host: &str, list: &[MonitorInfo]) {
    let mut all = load_all();
    all.insert(host.to_string(), list.to_vec());
    if let Ok(b) = serde_json::to_vec_pretty(&all) {
        let _ = std::fs::write(config_dir().join(FILE), b);
    }
}

pub fn forget(host: &str) {
    let mut all = load_all();
    if all.remove(host).is_some() {
        if let Ok(b) = serde_json::to_vec_pretty(&all) {
            let _ = std::fs::write(config_dir().join(FILE), b);
        }
    }
}

// ---------------------------------------------------------------------------
// „Zuletzt verbunden“: merkt sich pro Host, wann und wie zuletzt verbunden wurde (für Ein-Klick-Verbinden).

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct Recent {
    pub at_unix: u64,
    /// Zuletzt gewählter Monitor (None = Standard aus den Einstellungen)
    pub monitor: Option<u8>,
    /// Es wurden alle Monitore auf einmal geöffnet
    pub all: bool,
}

const RECENT_FILE: &str = "recent-connections.json";

pub fn recent_all() -> BTreeMap<String, Recent> {
    std::fs::read(config_dir().join(RECENT_FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn remember(host: &str, monitor: Option<u8>, all: bool) {
    let mut r = recent_all();
    let at_unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    r.insert(host.to_string(), Recent { at_unix, monitor, all });
    if let Ok(b) = serde_json::to_vec_pretty(&r) {
        let _ = std::fs::write(config_dir().join(RECENT_FILE), b);
    }
}

pub fn forget_recent(host: &str) {
    let mut r = recent_all();
    if r.remove(host).is_some() {
        if let Ok(b) = serde_json::to_vec_pretty(&r) {
            let _ = std::fs::write(config_dir().join(RECENT_FILE), b);
        }
    }
}
