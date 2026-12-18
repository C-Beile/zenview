//! Virtuelle Kamera am Host: ein Thread besitzt die „Zenview Kamera“, solange mindestens eine Sitzung sie braucht.
//! Sitzungen reichen empfangene JPEG-Bilder hinein (`CamLease::push`), der Thread dekodiert und veröffentlicht sie.

use std::sync::mpsc::{sync_channel, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;
use zenview_cam::vcam::{self, Status, VirtualCamera};

enum Msg {
    Frame(Vec<u8>),
    Quit,
}

#[derive(Default)]
pub struct CamHub {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    users: usize,
    tx: Option<SyncSender<Msg>>,
    thread: Option<JoinHandle<()>>,
}

/// Kann der Host jetzt eine virtuelle Kamera anbieten? `Err` = Grund für den Client-Hinweis.
pub fn availability() -> Result<(), String> {
    match vcam::status() {
        Status::Ready => Ok(()),
        Status::Unsupported => Err("Kamera: braucht Windows 11 am Host".into()),
        Status::NotInstalled => Err("Kamera: am Host einmalig einrichten (Zenview → Host → Kamera)".into()),
    }
}

impl CamHub {
    /// Kamera für eine Sitzung anfordern (startet sie, wenn sie die erste ist). `Err` = kurzer Grund für den Client;
    /// Windows kann das Anlegen ablehnen, auch wenn die Einrichtung vollständig ist – dann gibt es keine Kamera.
    pub fn acquire(self: &Arc<Self>) -> Result<CamLease, String> {
        let mut g = self.inner.lock().unwrap();
        if g.tx.is_none() {
            let (tx, rx) = sync_channel::<Msg>(4);
            let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
            let th = std::thread::Builder::new().name("vcam".into()).spawn(move || {
                let mut cam = match VirtualCamera::start() {
                    Ok(c) => {
                        let _ = ready_tx.send(Ok(()));
                        Some(c)
                    }
                    Err(e) => {
                        log::warn!("Virtuelle Kamera startet nicht: {e:#}");
                        let _ = ready_tx.send(Err(format!("{e:#}")));
                        return;
                    }
                };
                let mut shown = 0u64;
                loop {
                    match rx.recv_timeout(Duration::from_secs(1)) {
                        Ok(Msg::Frame(jpeg)) => {
                            if let Some(c) = cam.as_mut() {
                                match c.publish_jpeg(&jpeg) {
                                    Ok(()) => {
                                        shown += 1;
                                        if shown == 1 {
                                            log::info!("erstes Kamerabild vom Client angezeigt");
                                        }
                                    }
                                    Err(e) => log::debug!("Kamerabild verworfen: {e:#}"),
                                }
                            }
                        }
                        Ok(Msg::Quit) | Err(RecvTimeoutError::Disconnected) => break,
                        Err(RecvTimeoutError::Timeout) => {}
                    }
                }
                drop(cam); // Kamera aus dem System entfernen
            });
            let th = th.map_err(|e| format!("Kamera-Thread: {e}"))?;
            match ready_rx.recv_timeout(Duration::from_secs(8)) {
                Ok(Ok(())) => {
                    g.tx = Some(tx);
                    g.thread = Some(th);
                }
                Ok(Err(why)) => {
                    let _ = th.join();
                    return Err(short_reason(&why));
                }
                Err(_) => {
                    let _ = tx.send(Msg::Quit);
                    return Err("Kamera: Windows antwortet nicht".into());
                }
            }
        }
        g.users += 1;
        Ok(CamLease { hub: self.clone(), tx: g.tx.clone() })
    }
}

fn short_reason(why: &str) -> String {
    if why.contains("0x80070005") {
        "Kamera: Windows verweigert das Anlegen der virtuellen Kamera (Zugriff verweigert, Details im Host-Log)".into()
    } else {
        "Kamera: virtuelle Kamera konnte nicht gestartet werden (Details im Host-Log)".into()
    }
}

pub struct CamLease {
    hub: Arc<CamHub>,
    tx: Option<SyncSender<Msg>>,
}

impl CamLease {
    /// Neues Bild (JPEG). Ist der Thread beschäftigt, wird das Bild verworfen (Live-Bild: neuere sind wichtiger).
    pub fn push(&self, jpeg: Vec<u8>) {
        if let Some(tx) = &self.tx {
            if let Err(TrySendError::Disconnected(_)) = tx.try_send(Msg::Frame(jpeg)) {
                log::debug!("Kamera-Thread beendet");
            }
        }
    }
}

impl Drop for CamLease {
    fn drop(&mut self) {
        let thread = {
            let mut g = self.hub.inner.lock().unwrap();
            g.users = g.users.saturating_sub(1);
            if g.users > 0 {
                return;
            }
            if let Some(tx) = g.tx.take() {
                let _ = tx.send(Msg::Quit);
            }
            g.thread.take()
        };
        if let Some(t) = thread {
            let _ = t.join();
        }
    }
}
