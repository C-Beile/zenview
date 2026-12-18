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
