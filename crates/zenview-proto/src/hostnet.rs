//! Host-Netzwerk (plattformunabhängig): Verbindungen annehmen, Koppeln, Zugriffsprüfung.
//! Wird vom Windows-Host genutzt und ist unter Linux testbar.

use crate::access::{AccessController, Authorized, SessionGuard};
use crate::control::{ClientHello, ClientMsg, HostMsg};
use crate::framing::{read_preamble, Mode};
use crate::pairing::{pair_responder, PeerInfo};
use crate::session::*;
use crate::{Error, Result};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::Duration;

pub enum Accepted {
    /// Ein neues Gerät wurde gekoppelt (Name des Geräts).
    Paired(String),
    /// Verschlüsselte Sitzung steht; als Nächstes `admit` aufrufen.
    Session(TcpStream, Established),
}

/// Liest die Einleitung und führt Koppeln bzw. den Sitzungs-Handshake aus.
pub fn accept(mut stream: TcpStream, access: &Arc<AccessController>) -> Result<Accepted> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    stream.set_nodelay(true)?;
    match read_preamble(&mut stream)? {
        Mode::Pair => {
            let pin = match access.begin_pairing_attempt() {
                Ok(p) => p,
                Err(e) => {
                    let why = match &e {
                        Error::Protocol(m) => m.clone(),
                        other => other.to_string(),
                    };
                    access.event(format!("Koppelversuch abgewiesen: {why}"));
                    crate::pairing::send_refusal(&mut stream, &why);
                    return Err(e);
                }
            };
            let me = PeerInfo { public: access.keys()?.public, name: access.host_name() };
            // Der Host darf bis ~90 s auf die Bestätigung des Bedieners warten.
            stream.set_read_timeout(Some(Duration::from_secs(110)))?;
            let client = pair_responder(&mut stream, &pin, &me, |peer| access.approve_pairing_why(peer))
                .map_err(|e| {
                    access.event(format!("Koppelversuch fehlgeschlagen: {e}"));
                    e
                })?;
            Ok(Accepted::Paired(client.name))
        }
        Mode::Session => {
            let keys = access.keys()?;
            let est = handshake_responder(&mut stream, &keys, |p| access.is_known_active(p))?;
            Ok(Accepted::Session(stream, est))
        }
    }
}

pub struct Admitted {
    pub hello: ClientHello,
    pub auth: Authorized,
    pub guard: SessionGuard,
}

/// Liest das Hello des Clients, prüft Zugriff (ggf. mit Rückfrage am Host) und reserviert die Sitzung.
/// Bei Ablehnung geht ein `Bye(Grund)` an den Client und ein Fehler zurück.
pub fn admit(access: &Arc<AccessController>, tx: &mut SecureSender, rx: &mut SecureReceiver, est: &Established) -> Result<Admitted> {
    let hello = match rx.recv::<ClientMsg>()? {
        ClientMsg::Hello(h) => h,
        _ => return Err(Error::Protocol("erwartete Hello".into())),
    };
    let mut reject = |reason: String| -> Error {
        access.event(format!("Verbindung abgelehnt: {reason}"));
        let _ = tx.send(&HostMsg::Bye(reason.clone()));
        Error::Protocol(format!("Sitzung abgelehnt: {reason}"))
    };
    if !access.hosting_enabled() {
        return Err(reject("Der Host nimmt gerade keine Verbindungen an".into()));
    }
    let auth = access.authorize_session(&est.peer_public).map_err(&mut reject)?;
    let guard = access.begin_session(&auth, hello.monitor).map_err(&mut reject)?;
    Ok(Admitted { hello, auth, guard })
}
