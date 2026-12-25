//! Systeme ohne Ton-Anbindung (Linux): gleiche Schnittstelle, meldet sauber „nicht verfügbar“.
use crate::Flow;
use anyhow::{bail, Result};
use std::sync::atomic::AtomicU8;
use std::sync::Mutex;
use zenview_proto::audio::JitterBuffer;

pub fn list_devices(_flow: Flow) -> Vec<String> {
    Vec::new()
}

pub fn capture(_loopback: bool, _device: &str, _stop: &dyn Fn() -> bool, _on_samples: &mut dyn FnMut(&[i16])) -> Result<()> {
    bail!("Ton gibt es auf diesem System nicht")
}

pub fn render(_device: &str, _exact: bool, _stop: &dyn Fn() -> bool, _jitter: &Mutex<JitterBuffer>, _volume: &AtomicU8) -> Result<()> {
    bail!("Ton gibt es auf diesem System nicht")
}
