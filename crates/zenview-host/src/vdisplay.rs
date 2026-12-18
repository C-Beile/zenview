//! Virtuelle Monitore auf Wunsch eines Gastes anlegen/entfernen – nur mit Erlaubnis des Hosts.
//!
//! Ablauf: Einstellung `vdisplay` ("aus" / "fragen" / "erlauben") und eingerichteter Treiber müssen passen,
//! bei "fragen" bestätigt der Host jede Anfrage in einem Fenster. Das Anlegen selbst geht über den
//! signierten Treiber (`zenview-vdd`). Das Ergebnis und die neue Monitorliste gehen an den Gast zurück.

use crate::gfx;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use zenview_proto::access::AccessController;
use zenview_proto::control::{HostMsg, MonitorInfo};
use zenview_proto::session::SecureSender;
use zenview_vdd::Mode;

#[derive(Clone, Copy, Debug)]
pub enum Req {
    Add(Mode),
    Remove,
}

static BUSY: AtomicBool = AtomicBool::new(false);

/// Kann dieser Host einem Gast virtuelle Monitore anbieten? `Err` = kurzer Grund für die Anzeige beim Gast.
pub fn offered(setting: &str) -> Result<(), String> {
    if setting == "aus" {
        return Err("Virtuelle Monitore sind am Host ausgeschaltet".into());
    }
    match zenview_vdd::status() {
        zenview_vdd::Status::Ready => Ok(()),
        zenview_vdd::Status::NotInstalled { .. } => Err("Virtuelle Monitore: Treiber ist am Host nicht eingerichtet (einmalig einrichten: am Host in Zenview unter Optionen → Virtuelle Monitore → „Jetzt einrichten“)".into()),
        zenview_vdd::Status::NotResponding => Err("Virtuelle Monitore: Treiber antwortet nicht".into()),
        zenview_vdd::Status::Unsupported => Err("Virtuelle Monitore gibt es nur unter Windows".into()),
    }
}

pub fn monitor_infos() -> Vec<MonitorInfo> {
    gfx::enumerate_monitors()
        .map(|ms| ms.iter().map(|m| MonitorInfo { index: m.index, name: m.name.clone(), width: m.width(), height: m.height(), refresh_hz: m.refresh_hz, x: m.rect.left, y: m.rect.top, virt: m.virt }).collect())
        .unwrap_or_default()
}

fn ask(peer: &str, req: Req) -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::UI::WindowsAndMessaging::*;
    let text = match req {
        Req::Add(m) => format!("„{peer}“ möchte auf diesem PC einen virtuellen Monitor anlegen ({m}).\n\nErlauben?"),
        Req::Remove => format!("„{peer}“ möchte den zuletzt angelegten virtuellen Monitor entfernen.\n\nErlauben?"),
    };
    let w: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let t: Vec<u16> = "Zenview – virtueller Monitor".encode_utf16().chain(std::iter::once(0)).collect();
    unsafe { MessageBoxW(None, PCWSTR(w.as_ptr()), PCWSTR(t.as_ptr()), MB_YESNO | MB_ICONQUESTION | MB_TOPMOST | MB_SETFOREGROUND) == IDYES }
}

fn run(setting: &str, peer: &str, req: Req, access: &AccessController) -> Result<(), String> {
    offered(setting)?;
    if setting == "fragen" && !ask(peer, req) {
        access.event(format!("Virtueller Monitor für {peer}: vom Host abgelehnt"));
        return Err("Der Host hat abgelehnt".into());
    }
    match req {
        Req::Add(m) => access.event(format!("{peer} legt einen virtuellen Monitor an ({m})")),
        Req::Remove => access.event(format!("{peer} entfernt einen virtuellen Monitor")),
    }
    change(req)
}

/// Legt einen virtuellen Monitor an, weil der Besitzer es in der Oberfläche so wollte (keine Nachfrage).
pub fn add_local(m: Mode) -> Result<(), String> {
    zenview_vdd::validate_mode(m)?;
    require_ready()?;
    change(Req::Add(m))
}

/// Entfernt den zuletzt angelegten virtuellen Monitor (Besitzer, ohne Nachfrage).
pub fn remove_local() -> Result<(), String> {
    require_ready()?;
    change(Req::Remove)
}

fn require_ready() -> Result<(), String> {
    offered("erlauben")
}

/// Der eigentliche Ablauf: Treiber einstellen, auf Windows warten, Modus setzen.
fn change(req: Req) -> Result<(), String> {
    let have = zenview_vdd::virtual_displays();
    let (_, mut modes) = zenview_vdd::current();
    match req {
        Req::Add(m) => {
            let m = zenview_vdd::validate_mode(m)?;
            if have.len() as u8 >= zenview_vdd::MAX_VIRTUAL {
                return Err(format!("Es gibt schon {} virtuelle Monitore (mehr sind nicht vorgesehen)", have.len()));
            }
            if !modes.contains(&m) {
                modes.push(m);
            }
            zenview_vdd::apply(have.len() as u8 + 1, &modes).map_err(|e| format!("{e:#}"))?;
            if !zenview_vdd::wait_for_count(have.len() + 1, std::time::Duration::from_secs(15)) {
                return Err("Der Treiber hat den Monitor nicht angelegt (siehe zenview.log)".into());
            }
            // Den neuen Monitor auf die gewünschte Auflösung stellen
            let now = zenview_vdd::virtual_displays();
            if let Some(new) = now.iter().find(|n| !have.iter().any(|h| h.eq_ignore_ascii_case(n))) {
                if let Err(e) = zenview_vdd::set_mode(new, m) {
                    log::warn!("virtueller Monitor: Modus nicht gesetzt: {e:#}");
                }
            }
        }
        Req::Remove => {
            if have.is_empty() {
                return Err("Es gibt keinen virtuellen Monitor zum Entfernen".into());
            }
            zenview_vdd::apply(have.len() as u8 - 1, &modes).map_err(|e| format!("{e:#}"))?;
            zenview_vdd::wait_for_count(have.len() - 1, std::time::Duration::from_secs(15));
        }
    }
    std::thread::sleep(std::time::Duration::from_millis(700)); // Windows ordnet die Monitore neu an
    Ok(())
}

/// Bearbeitet eine Anfrage im Hintergrund (Bestätigungsfenster darf dauern) und meldet das Ergebnis dem Gast.
pub fn spawn(setting: String, peer: String, req: Req, access: Arc<AccessController>, tx: Arc<Mutex<SecureSender>>) {
    if BUSY.swap(true, Ordering::SeqCst) {
        let _ = tx.lock().unwrap().send(&HostMsg::VdisplayResult { ok: false, note: "Es läuft schon eine Anfrage für einen virtuellen Monitor".into() });
        return;
    }
    let _ = std::thread::Builder::new().name("vdisplay".into()).spawn(move || {
        let r = run(&setting, &peer, req, &access);
        BUSY.store(false, Ordering::SeqCst);
        let mut t = tx.lock().unwrap();
        if r.is_ok() {
            let _ = t.send(&HostMsg::Monitors(monitor_infos()));
        }
        let (ok, note) = match r {
            Ok(()) => (true, String::new()),
            Err(e) => (false, e),
        };
        let _ = t.send(&HostMsg::VdisplayResult { ok, note });
    });
}
