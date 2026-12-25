//! Zugriffssteuerung am Host: Freunde, ihre Geräte, Einladungen, Freigaben, Sitzungsregeln.
//!
//! Regeln:
//! - Nur Geräte, die über eine **persönliche Einladung** (PIN für genau einen Freund) gekoppelt und
//!   vom Host freigegeben wurden, dürfen verbinden – und nur unter dem Namen ihres Besitzers.
//! - Pro Freund gilt eine Höchstzahl an Geräten; ein Gerät kann nur einem Freund gehören.
//! - Freunde und einzelne Geräte lassen sich sperren oder entfernen; eine laufende Sitzung wird dann beendet.
//! - Es gibt höchstens eine aktive Sitzung. Jeder weitere Versuch erfährt, wer gerade verbunden ist.

use crate::pairing::PeerInfo;
use crate::store::{now_unix, valid_label, FriendPolicy, Store};
use crate::{Error, Result};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ApprovalMode {
    /// Freigaben werden automatisch erteilt (Konsolenbetrieb, wo der Bediener die PIN selbst erzeugt hat).
    Auto,
    /// Freigaben müssen am Host bestätigt werden (Oberfläche).
    Ask,
}

struct Invite {
    friend: String,
    pin: String,
    expires: Instant,
    attempts_left: u8,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Debug)]
#[serde(rename_all = "lowercase")]
pub enum PendingKind {
    Pair,
    Connect,
}

struct Pending {
    id: u64,
    kind: PendingKind,
    friend: String,
    device: String,
    created: Instant,
    decision: Option<bool>,
}

/// Ein offenes Stream-Fenster (eine Sitzung für einen Monitor).
struct WindowEntry {
    id: u64,
    monitor: u8,
    kicked: Arc<AtomicBool>,
}

/// Gerade verbundenes Gerät mit seinen offenen Fenstern (ein Fenster pro Host-Monitor).
struct SessionState {
    friend: String,
    device: String,
    public: String,
    since: Instant,
    windows: Vec<WindowEntry>,
    next_window: u64,
}

/// Unter diesem Namen stehen die eigenen Geräte des Besitzers.
pub const OWNER: &str = "Ich";

/// Höchstzahl gleichzeitiger Fenster eines Geräts.
pub const MAX_WINDOWS: usize = 8;

struct State {
    invite: Option<Invite>,
    pending: Vec<Pending>,
    next_id: u64,
    session: Option<SessionState>,
    ui_seen: Option<Instant>,
    events: std::collections::VecDeque<(u64, String)>,
}

pub struct AccessController {
    store: Mutex<Store>,
    st: Mutex<State>,
    cv: Condvar,
    mode: Mutex<ApprovalMode>,
    approval_timeout: Duration,
    hosting: AtomicBool,
}

/// Ergebnis einer erfolgreichen Zugriffsprüfung.
#[derive(Clone, Debug)]
pub struct Authorized {
    pub friend: String,
    pub device: String,
    pub public: String,
    pub allow_input: bool,
    pub allow_gamepad: bool,
}

pub struct SessionGuard {
    ac: Arc<AccessController>,
    id: u64,
    pub kicked: Arc<AtomicBool>,
}

impl Drop for SessionGuard {
    fn drop(&mut self) {
        let mut st = self.ac.st.lock().unwrap();
        if let Some(s) = &mut st.session {
            s.windows.retain(|w| w.id != self.id);
            if s.windows.is_empty() {
                st.session = None;
            }
        }
    }
}

// ---- Ansichten für die Oberfläche -----------------------------------------------------------

#[derive(Serialize, Clone, Debug)]
pub struct DeviceView {
    pub name: String,
    pub id: String, // öffentlicher Schlüssel (hex)
    pub blocked: bool,
    pub added_unix: u64,
    pub last_seen_unix: u64,
    pub online: bool,
}

#[derive(Serialize, Clone, Debug)]
pub struct FriendView {
    pub name: String,
    pub allow_input: bool,
    pub allow_gamepad: bool,
    pub ask_each_time: bool,
    pub blocked: bool,
    pub max_devices: u8,
    pub devices: Vec<DeviceView>,
}

#[derive(Serialize, Clone, Debug)]
pub struct InviteView {
    pub friend: String,
    pub pin: String,
    pub expires_in_s: u64,
    pub attempts_left: u8,
}

#[derive(Serialize, Clone, Debug)]
pub struct PendingView {
    pub id: u64,
    pub kind: PendingKind,
    pub friend: String,
    pub device: String,
    pub age_s: u64,
}

#[derive(Serialize, Clone, Debug)]
pub struct SessionView {
    pub friend: String,
    pub device: String,
    pub seconds: u64,
    /// Anzahl offener Stream-Fenster dieses Geräts.
    pub windows: usize,
}

#[derive(Serialize, Clone, Debug)]
pub struct Snapshot {
    pub host_name: String,
    pub hosting_enabled: bool,
    pub device_bound: bool,
    pub friends: Vec<FriendView>,
    pub invite: Option<InviteView>,
    pub pending: Vec<PendingView>,
    pub session: Option<SessionView>,
    /// letzte Ereignisse (Unix-Zeit, Text), neueste zuletzt
    pub events: Vec<(u64, String)>,
}

impl AccessController {
    pub fn new(store: Store, mode: ApprovalMode) -> Arc<AccessController> {
        Self::with_timeout(store, mode, Duration::from_secs(90))
    }

    pub fn with_timeout(store: Store, mode: ApprovalMode, approval_timeout: Duration) -> Arc<AccessController> {
        Arc::new(AccessController {
            store: Mutex::new(store),
            st: Mutex::new(State { invite: None, pending: vec![], next_id: 1, session: None, ui_seen: None, events: Default::default() }),
            cv: Condvar::new(),
            mode: Mutex::new(mode),
            approval_timeout,
            hosting: AtomicBool::new(true),
        })
    }

    pub fn mode(&self) -> ApprovalMode {
        *self.mode.lock().unwrap()
    }

    pub fn set_mode(&self, m: ApprovalMode) {
        *self.mode.lock().unwrap() = m;
    }

    /// Hosting an/aus: bei „aus“ werden alle Sitzungen abgelehnt.
    pub fn hosting_enabled(&self) -> bool {
        self.hosting.load(Ordering::SeqCst)
    }

    pub fn set_hosting_enabled(&self, on: bool) {
        self.hosting.store(on, Ordering::SeqCst);
        if !on {
            self.kick_active();
        }
    }

    pub fn host_name(&self) -> String {
        self.store.lock().unwrap().name().to_string()
    }

    pub fn keys(&self) -> Result<crate::session::Keys> {
        self.store.lock().unwrap().keys()
    }

    /// Die Oberfläche meldet sich regelmäßig; ohne Oberfläche gibt es niemanden für Rückfragen.
    pub fn touch_ui(&self) {
        self.st.lock().unwrap().ui_seen = Some(Instant::now());
    }

    // ---- Einladungen / Koppeln -------------------------------------------------------------

    /// Erzeugt eine persönliche Einladung für `friend` (legt den Freund bei Bedarf an).
    pub fn create_invite(&self, friend: &str, ttl: Duration) -> Result<InviteView> {
        if !valid_label(friend) {
            return Err(Error::Config("ungültiger Name (1–32 Zeichen, keine Steuerzeichen)".into()));
        }
        let friend = friend.trim();
        if friend == OWNER {
            let mut store = self.store.lock().unwrap();
            if store.friend(OWNER).is_none() {
                store.ensure_friend(OWNER)?;
                store.update_friend(OWNER, |f| f.max_devices = 10)?;
            }
        }
        {
            let store = self.store.lock().unwrap();
            if let Some(f) = store.friend(friend) {
                if f.blocked {
                    return Err(Error::Config(format!("{} ist gesperrt – erst entsperren", f.name)));
                }
                if store.devices_of(&f.name).len() >= f.max_devices as usize {
                    return Err(Error::Config(format!("{} hat bereits {} Geräte (Höchstzahl). Entferne eins oder erhöhe die Grenze.", f.name, f.max_devices)));
                }
            }
        }
        self.store.lock().unwrap().ensure_friend(friend)?;
        let name = self.store.lock().unwrap().friend(friend).map(|f| f.name.clone()).unwrap_or_else(|| friend.to_string());
        let pin = crate::pairing::random_pin();
        let mut st = self.st.lock().unwrap();
        st.invite = Some(Invite { friend: name.clone(), pin: pin.clone(), expires: Instant::now() + ttl, attempts_left: 3 });
        Ok(InviteView { friend: name, pin, expires_in_s: ttl.as_secs(), attempts_left: 3 })
    }

    pub fn cancel_invite(&self) {
        self.st.lock().unwrap().invite = None;
    }

    /// Wird beim Eingang einer Koppelanfrage aufgerufen: liefert die gültige PIN und zählt den Versuch.
    pub fn begin_pairing_attempt(&self) -> Result<String> {
        let mut st = self.st.lock().unwrap();
        let inv = st.invite.as_mut().ok_or_else(|| Error::Protocol("keine offene Einladung".into()))?;
        if Instant::now() >= inv.expires {
            st.invite = None;
            return Err(Error::Protocol("Einladung abgelaufen".into()));
        }
        inv.attempts_left = inv.attempts_left.saturating_sub(1);
        let pin = inv.pin.clone();
        if inv.attempts_left == 0 {
            // Letzter Versuch: nach diesem Versuch (egal wie er ausgeht) ist die PIN verbraucht.
            st.invite.as_mut().unwrap().expires = Instant::now() + Duration::from_secs(10);
        }
        Ok(pin)
    }

    /// Nach richtiger PIN: Freigabe einholen und Gerät unter dem eingeladenen Freund registrieren.
    pub fn approve_pairing(&self, peer: &PeerInfo) -> bool {
        self.approve_pairing_why(peer).is_ok()
    }

    /// Wie `approve_pairing`, nennt aber den Grund der Ablehnung (geht an den Client und ins Ereignisprotokoll).
    pub fn approve_pairing_why(&self, peer: &PeerInfo) -> std::result::Result<(), String> {
        let r = self.approve_inner(peer);
        match &r {
            Ok(()) => self.event(format!("Gerät „{}“ gekoppelt", peer.name)),
            Err(why) => self.event(format!("Koppeln von „{}“ abgelehnt: {why}", peer.name)),
        }
        r
    }

    /// Ereignisprotokoll für die Oberfläche (letzte 8 Einträge).
    pub fn event(&self, msg: String) {
        log::info!("{msg}");
        let mut st = self.st.lock().unwrap();
        st.events.push_back((crate::store::now_unix(), msg));
        while st.events.len() > 8 {
            st.events.pop_front();
        }
    }

    fn approve_inner(&self, peer: &PeerInfo) -> std::result::Result<(), String> {
        let friend = match self.st.lock().unwrap().invite.as_ref() {
            Some(i) => i.friend.clone(),
            None => return Err("keine offene Einladung".into()),
        };
        if !valid_label(&peer.name) {
            return Err("ungültiger Gerätename".into());
        }
        {
            // Grenzen erneut prüfen (zwischen Einladung und Koppeln kann sich etwas geändert haben).
            let store = self.store.lock().unwrap();
            let Some(f) = store.friend(&friend) else { return Err("Freund existiert nicht mehr".into()) };
            let known = store.find_by_public(&peer.public).is_some();
            if f.blocked {
                return Err("Freund ist gesperrt".into());
            }
            if !known && store.devices_of(&f.name).len() >= f.max_devices as usize {
                return Err("Gerätelimit dieses Freundes erreicht".into());
            }
        }
        // Eigene Geräte: die PIN steht nur hier auf dem Bildschirm und wird von derselben Person eingetippt – das genügt.
        // Einladungen für andere werden verschickt und deshalb zusätzlich bestätigt.
        let ask = *self.mode.lock().unwrap() == ApprovalMode::Ask && !friend.eq_ignore_ascii_case(OWNER);
        if ask && !self.wait_for_decision(PendingKind::Pair, &friend, &peer.name) {
            return Err("am Host nicht zugelassen (keine Bestätigung innerhalb von 90 Sekunden oder abgelehnt)".into());
        }
        let r = self.store.lock().unwrap().add_device(&friend, &peer.name, &peer.public);
        match r {
            Ok(()) => {
                self.st.lock().unwrap().invite = None; // PIN ist verbraucht
                Ok(())
            }
            Err(e) => Err(e.to_string()),
        }
    }

    // ---- Sitzungen -------------------------------------------------------------------------

    /// Schnelle Vorprüfung während des Handshakes (darf nicht blockieren).
    pub fn is_known_active(&self, public: &[u8; 32]) -> bool {
        let store = self.store.lock().unwrap();
        match store.find_by_public(public) {
            Some(p) if !p.blocked && !p.friend.is_empty() => store.friend(&p.friend).map(|f| !f.blocked).unwrap_or(false),
            _ => false,
        }
    }

    /// Vollständige Prüfung inkl. Rückfrage am Host („bei jeder Verbindung fragen“).
    pub fn authorize_session(&self, public: &[u8; 32]) -> std::result::Result<Authorized, String> {
        let (friend, device, policy) = {
            let store = self.store.lock().unwrap();
            let p = store.find_by_public(public).ok_or("Gerät ist nicht gekoppelt")?;
            if p.blocked {
                return Err("Gerät ist gesperrt".into());
            }
            let f = store.friend(&p.friend).ok_or("Freund existiert nicht mehr")?;
            if f.blocked {
                return Err(format!("{} ist gesperrt", f.name));
            }
            (f.name.clone(), p.name.clone(), f.clone())
        };
        if policy.ask_each_time && !self.wait_for_decision(PendingKind::Connect, &friend, &device) {
            return Err("Der Host hat die Verbindung nicht erlaubt".into());
        }
        self.store.lock().unwrap().touch_seen(public);
        Ok(Authorized { friend, device, public: hex::encode(public), allow_input: policy.allow_input, allow_gamepad: policy.allow_gamepad })
    }

    /// Meldet den Start eines Stream-Fensters für `monitor`. Ein Gerät darf mehrere Fenster gleichzeitig
    /// öffnen (eines pro Monitor); öffnet es denselben Monitor erneut, ersetzt das neue Fenster das alte.
    /// Ein anderes Gerät wird abgewiesen, solange jemand verbunden ist.
    pub fn begin_session(self: &Arc<Self>, a: &Authorized, monitor: u8) -> std::result::Result<SessionGuard, String> {
        for _ in 0..50 {
            {
                let mut st = self.st.lock().unwrap();
                match &mut st.session {
                    None => {
                        let kicked = Arc::new(AtomicBool::new(false));
                        st.session = Some(SessionState {
                            friend: a.friend.clone(),
                            device: a.device.clone(),
                            public: a.public.clone(),
                            since: Instant::now(),
                            windows: vec![WindowEntry { id: 1, monitor, kicked: kicked.clone() }],
                            next_window: 2,
                        });
                        return Ok(SessionGuard { ac: self.clone(), id: 1, kicked });
                    }
                    Some(s) if s.public == a.public => {
                        if let Some(old) = s.windows.iter().find(|w| w.monitor == monitor) {
                            old.kicked.store(true, Ordering::SeqCst); // gleicher Monitor: ersetzen, kurz warten
                        } else if s.windows.len() >= MAX_WINDOWS {
                            return Err(format!("Zu viele Fenster gleichzeitig (höchstens {MAX_WINDOWS})"));
                        } else {
                            let kicked = Arc::new(AtomicBool::new(false));
                            let id = s.next_window;
                            s.next_window += 1;
                            s.windows.push(WindowEntry { id, monitor, kicked: kicked.clone() });
                            return Ok(SessionGuard { ac: self.clone(), id, kicked });
                        }
                    }
                    Some(s) => return Err(format!("{} ({}) ist bereits mit diesem Host verbunden", s.friend, s.device)),
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Err("Das vorherige Fenster für diesen Monitor wurde nicht rechtzeitig beendet".into())
    }

    pub fn kick_active(&self) -> bool {
        match &self.st.lock().unwrap().session {
            Some(s) => {
                s.windows.iter().for_each(|w| w.kicked.store(true, Ordering::SeqCst));
                true
            }
            None => false,
        }
    }

    fn kick_if(&self, pred: impl Fn(&SessionState) -> bool) {
        if let Some(s) = &self.st.lock().unwrap().session {
            if pred(s) {
                s.windows.iter().for_each(|w| w.kicked.store(true, Ordering::SeqCst));
            }
        }
    }

    // ---- Rückfragen ------------------------------------------------------------------------

    fn wait_for_decision(&self, kind: PendingKind, friend: &str, device: &str) -> bool {
        let mut st = self.st.lock().unwrap();
        let id = st.next_id;
        st.next_id += 1;
        st.pending.push(Pending { id, kind, friend: friend.to_string(), device: device.to_string(), created: Instant::now(), decision: None });
        let deadline = Instant::now() + self.approval_timeout;
        loop {
            if let Some(p) = st.pending.iter().find(|p| p.id == id) {
                if let Some(d) = p.decision {
                    st.pending.retain(|p| p.id != id);
                    return d;
                }
            } else {
                return false;
            }
            let now = Instant::now();
            if now >= deadline {
                st.pending.retain(|p| p.id != id);
                return false;
            }
            st = self.cv.wait_timeout(st, deadline - now).unwrap().0;
        }
    }

    pub fn decide(&self, id: u64, allow: bool) -> bool {
        let mut st = self.st.lock().unwrap();
        match st.pending.iter_mut().find(|p| p.id == id) {
            Some(p) => {
                p.decision = Some(allow);
                self.cv.notify_all();
                true
            }
            None => false,
        }
    }

    // ---- Verwaltung ------------------------------------------------------------------------

    pub fn update_friend(&self, name: &str, f: impl FnOnce(&mut FriendPolicy)) -> Result<()> {
        self.store.lock().unwrap().update_friend(name, f)?;
        if self.store.lock().unwrap().friend(name).map(|f| f.blocked).unwrap_or(false) {
            self.kick_if(|s| s.friend.eq_ignore_ascii_case(name));
        }
        Ok(())
    }

    pub fn remove_friend(&self, name: &str) -> Result<()> {
        self.kick_if(|s| s.friend.eq_ignore_ascii_case(name));
        self.store.lock().unwrap().remove_friend(name)
    }

    pub fn set_device_blocked(&self, id: &str, blocked: bool) -> Result<bool> {
        if blocked {
            self.kick_if(|s| s.public == id);
        }
        self.store.lock().unwrap().set_device_blocked(id, blocked)
    }

    pub fn remove_device(&self, id: &str) -> Result<bool> {
        self.kick_if(|s| s.public == id);
        self.store.lock().unwrap().remove_device(id)
    }

    pub fn rename_host(&self, name: &str) -> Result<()> {
        self.store.lock().unwrap().set_name(name)
    }

    pub fn snapshot(&self) -> Snapshot {
        let store = self.store.lock().unwrap();
        let st = self.st.lock().unwrap();
        let friends = store
            .friends()
            .iter()
            .map(|f| FriendView {
                name: f.name.clone(),
                allow_input: f.allow_input,
                allow_gamepad: f.allow_gamepad,
                ask_each_time: f.ask_each_time,
                blocked: f.blocked,
                max_devices: f.max_devices,
                devices: store
                    .devices_of(&f.name)
                    .iter()
                    .map(|p| DeviceView {
                        name: p.name.clone(),
                        id: p.public.clone(),
                        blocked: p.blocked,
                        added_unix: p.added_unix,
                        last_seen_unix: p.last_seen_unix,
                        online: st.session.as_ref().map(|s| s.public == p.public).unwrap_or(false),
                    })
                    .collect(),
            })
            .collect();
        let now = Instant::now();
        Snapshot {
            host_name: store.name().to_string(),
            hosting_enabled: self.hosting.load(Ordering::SeqCst),
            device_bound: store.device_bound,
            friends,
            invite: st.invite.as_ref().filter(|i| now < i.expires).map(|i| InviteView {
                friend: i.friend.clone(),
                pin: i.pin.clone(),
                expires_in_s: (i.expires - now).as_secs(),
                attempts_left: i.attempts_left,
            }),
            pending: st.pending.iter().filter(|p| p.decision.is_none()).map(|p| PendingView { id: p.id, kind: p.kind, friend: p.friend.clone(), device: p.device.clone(), age_s: p.created.elapsed().as_secs() }).collect(),
            events: st.events.iter().cloned().collect(),
            session: st.session.as_ref().map(|s| SessionView { friend: s.friend.clone(), device: s.device.clone(), seconds: s.since.elapsed().as_secs(), windows: s.windows.len() }),
        }
    }

    pub fn now(&self) -> u64 {
        now_unix()
    }
}
