//! „Jemand ist verbunden“ am Mac: das Menüleisten-Symbol (Crate `zenview-mac`) zeigt den Gast an und bietet
//! „Trennen“ und „Eingaben sperren“. Zusätzlich zeigt macOS selbst seinen Aufnahme-Hinweis.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

struct Active {
    who: String,
    since: Instant,
    disconnect: Arc<AtomicBool>,
}

static ACTIVE: Mutex<Option<Active>> = Mutex::new(None);
static BLOCKED: AtomicBool = AtomicBool::new(false);

/// Wer gerade verbunden ist (für die Menüleiste).
pub struct Guest {
    pub who: String,
    pub seconds: u64,
    pub input_blocked: bool,
}

pub fn current() -> Option<Guest> {
    ACTIVE.lock().unwrap().as_ref().map(|a| Guest { who: a.who.clone(), seconds: a.since.elapsed().as_secs(), input_blocked: BLOCKED.load(Ordering::Relaxed) })
}

pub fn request_disconnect() {
    if let Some(a) = &*ACTIVE.lock().unwrap() {
        a.disconnect.store(true, Ordering::SeqCst);
    }
}

pub fn set_input_blocked(on: bool) {
    BLOCKED.store(on, Ordering::SeqCst);
}

pub struct Banner {
    pub disconnect_requested: Arc<AtomicBool>,
}

impl Banner {
    pub fn show(who: String) -> Banner {
        let flag = Arc::new(AtomicBool::new(false));
        BLOCKED.store(false, Ordering::SeqCst);
        *ACTIVE.lock().unwrap() = Some(Active { who, since: Instant::now(), disconnect: flag.clone() });
        Banner { disconnect_requested: flag }
    }

    pub fn input_blocked(&self) -> bool {
        BLOCKED.load(Ordering::Relaxed)
    }
}

impl Drop for Banner {
    fn drop(&mut self) {
        *ACTIVE.lock().unwrap() = None;
    }
}
