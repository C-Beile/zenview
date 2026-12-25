//! Ohne virtuelle Monitore (alles außer Windows): gleiche Schnittstelle wie `vdisplay`, lehnt immer ab.
use std::sync::{Arc, Mutex};
use zenview_proto::access::AccessController;
use zenview_proto::control::HostMsg;
use zenview_proto::session::SecureSender;

#[derive(Clone, Copy, Debug)]
pub enum Req {
    Add(zenview_vdd::Mode),
    Remove,
}

pub fn offered(_setting: &str) -> Result<(), String> {
    Err(String::new()) // bewusst ohne Hinweis: hier gibt es das einfach nicht
}

pub fn spawn(_setting: String, _peer: String, _req: Req, _access: Arc<AccessController>, tx: Arc<Mutex<SecureSender>>) {
    let _ = tx.lock().unwrap().send(&HostMsg::VdisplayResult { ok: false, note: "Virtuelle Monitore gibt es nur bei Windows-Hosts".into() });
}
