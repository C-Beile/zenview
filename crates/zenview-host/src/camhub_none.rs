//! Ohne virtuelle Kamera (alles außer Windows 11): gleiche Schnittstelle wie `camhub`, lehnt immer ab.
use std::sync::Arc;

#[derive(Default)]
pub struct CamHub;
pub struct CamLease;

pub fn availability() -> Result<(), String> {
    Err("Kamera: an diesem Host nicht verfügbar".into())
}

impl CamHub {
    pub fn acquire(self: &Arc<Self>) -> Result<CamLease, String> {
        availability().map(|_| CamLease)
    }
}

impl CamLease {
    pub fn push(&self, _jpeg: Vec<u8>) {}
}
