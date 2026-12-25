//! Alles, was Zenview am Mac zu einem richtigen Programm macht: Fenster mit der Oberfläche (WKWebView),
//! Symbol in der Menüleiste (zeigt auch an, wer gerade verbunden ist), Abfragen der nötigen Erlaubnisse.
#![cfg(target_os = "macos")]

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::*;
use objc2_core_foundation::{CFBoolean, CFDictionary, CFRetained, CFString, CFType, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};
use objc2_foundation::*;
use objc2_web_kit::*;
use std::cell::{Cell, OnceCell, RefCell};
use std::sync::Arc;

/// Wer gerade verbunden ist.
pub struct Guest {
    pub who: String,
    pub input_blocked: bool,
}

/// Verbindung zur Anwendung (werden auf dem Haupt-Thread gerufen, bitte kurz halten).
pub struct Callbacks {
    pub hosting: Arc<dyn Fn() -> bool>,
    pub set_hosting: Arc<dyn Fn(bool)>,
    pub guest: Arc<dyn Fn() -> Option<Guest>>,
    pub disconnect: Arc<dyn Fn()>,
    pub set_blocked: Arc<dyn Fn(bool)>,
    pub quit: Arc<dyn Fn()>,
}

struct Ivars {
    cb: Callbacks,
    url: String,
    show_at_start: bool,
    window: OnceCell<Retained<NSWindow>>,
    status: OnceCell<Retained<NSStatusItem>>,
    /// Zuletzt gezeigter Zustand des Symbols (nur bei Änderung neu setzen)
    shown: RefCell<Option<Option<String>>>,
    quitting: Cell<bool>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ZenviewAppDelegate"]
    #[ivars = Ivars]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish(&self, _n: &NSNotification) {
            self.make_status_item();
            if self.ivars().show_at_start {
                self.show();
            }
        }
        /// Klick auf das Dock-Symbol oder erneuter Start der App
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn reopen(&self, _app: &NSApplication, _visible: bool) -> bool {
            self.show();
            true
        }
        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn terminate_after_last(&self, _app: &NSApplication) -> bool {
            false
        }
        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, _app: &NSApplication) -> NSApplicationTerminateReply {
            // Erst aufräumen (Router-Freigabe, Verbindungen); danach gibt `stop()` das Beenden frei.
            if !self.ivars().quitting.replace(true) {
                (self.ivars().cb.quit)();
            }
            NSApplicationTerminateReply::TerminateLater
        }
    }

    unsafe impl NSWindowDelegate for Delegate {
        /// Fenster zu: Zenview läuft in der Menüleiste weiter (ohne Dock-Symbol).
        #[unsafe(method(windowWillClose:))]
        fn will_close(&self, _n: &NSNotification) {
            NSApplication::sharedApplication(self.mtm()).setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        }
    }

    unsafe impl NSMenuDelegate for Delegate {
        /// Menü immer mit dem aktuellen Stand aufbauen.
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, menu: &NSMenu) {
            self.fill_menu(menu);
        }
    }

    impl Delegate {
        #[unsafe(method(zvOpen:))]
        fn on_open(&self, _s: Option<&AnyObject>) {
            self.show();
        }
        #[unsafe(method(zvHosting:))]
        fn on_hosting(&self, _s: Option<&AnyObject>) {
            (self.ivars().cb.set_hosting)(!(self.ivars().cb.hosting)());
        }
        #[unsafe(method(zvDisconnect:))]
        fn on_disconnect(&self, _s: Option<&AnyObject>) {
            (self.ivars().cb.disconnect)();
        }
        #[unsafe(method(zvBlock:))]
        fn on_block(&self, _s: Option<&AnyObject>) {
            if let Some(g) = (self.ivars().cb.guest)() {
                (self.ivars().cb.set_blocked)(!g.input_blocked);
            }
        }
        #[unsafe(method(zvTick:))]
        fn on_tick(&self, _t: &NSTimer) {
            self.update_status();
        }
    }
);

impl Delegate {
    fn show(&self) {
        let mtm = self.mtm();
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
        let w = self.ivars().window.get_or_init(|| self.make_window());
        if w.isMiniaturized() {
            w.deminiaturize(None);
        }
        w.makeKeyAndOrderFront(None);
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
    }

    fn make_window(&self) -> Retained<NSWindow> {
        let mtm = self.mtm();
        let rect = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(980.0, 720.0));
        let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Miniaturizable | NSWindowStyleMask::Resizable;
        let w = unsafe { NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), rect, style, NSBackingStoreType::Buffered, false) };
        unsafe { w.setReleasedWhenClosed(false) };
        w.setTitle(ns_string!("Zenview"));
        w.setTitlebarAppearsTransparent(true);
        w.setMinSize(CGSize::new(560.0, 480.0));
        let conf = unsafe { WKWebViewConfiguration::new(mtm) };
        let web = unsafe { WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), rect, &conf) };
        if let Some(u) = NSURL::URLWithString(&NSString::from_str(&self.ivars().url)) {
            unsafe { web.loadRequest(&NSURLRequest::requestWithURL(&u)) };
        }
        // Titelleiste in der dunklen Grundfarbe der Oberfläche
        w.setAppearance(NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }).as_deref());
        w.setBackgroundColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(0.055, 0.051, 0.078, 1.0)));
        w.setContentView(Some(&web));
        w.setDelegate(Some(ProtocolObject::from_ref(self)));
        w.center();
        w.setFrameAutosaveName(ns_string!("ZenviewMain"));
        w
    }

    fn make_status_item(&self) {
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        let menu = NSMenu::new(self.mtm());
        menu.setDelegate(Some(ProtocolObject::from_ref(self)));
        menu.setAutoenablesItems(false);
        item.setMenu(Some(&menu));
        let _ = self.ivars().status.set(item);
        self.update_status();
        let t = unsafe { NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(0.5, self, sel!(zvTick:), None, true) };
        unsafe { NSRunLoop::mainRunLoop().addTimer_forMode(&t, NSRunLoopCommonModes) };
    }

    /// Solange jemand verbunden ist, steht sein Name sichtbar in der Menüleiste.
    fn update_status(&self) {
        let who = (self.ivars().cb.guest)().map(|g| g.who);
        if self.ivars().shown.borrow().as_ref() == Some(&who) {
            return;
        }
        let Some(b) = self.ivars().status.get().and_then(|i| i.button(self.mtm())) else { return };
        let symbol = if who.is_some() { ns_string!("eye.fill") } else { ns_string!("display") };
        let img = NSImage::imageWithSystemSymbolName_accessibilityDescription(symbol, Some(ns_string!("Zenview")));
        if let Some(i) = &img {
            i.setTemplate(true);
        }
        b.setImage(img.as_deref());
        b.setImagePosition(NSCellImagePosition::ImageLeading);
        b.setTitle(&NSString::from_str(&who.as_ref().map(|w| format!(" {w}")).unwrap_or_default()));
        *self.ivars().shown.borrow_mut() = Some(who);
    }

    fn fill_menu(&self, menu: &NSMenu) {
        let mtm = self.mtm();
        menu.removeAllItems();
        let add = |title: &str, action: Option<objc2::runtime::Sel>, on: bool| {
            let i = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(title), action, ns_string!("")) };
            unsafe { i.setTarget(Some(self)) };
            i.setEnabled(action.is_some());
            i.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
            menu.addItem(&i);
        };
        if let Some(g) = (self.ivars().cb.guest)() {
            add(&format!("Verbunden: {}", g.who), None, false);
            add("Eingaben sperren", Some(sel!(zvBlock:)), g.input_blocked);
            add("Trennen", Some(sel!(zvDisconnect:)), false);
            menu.addItem(&NSMenuItem::separatorItem(mtm));
        }
        add("Zenview öffnen", Some(sel!(zvOpen:)), false);
        add("Fernzugriff erlauben", Some(sel!(zvHosting:)), (self.ivars().cb.hosting)());
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        let q = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), ns_string!("Zenview beenden"), Some(sel!(terminate:)), ns_string!("")) };
        menu.addItem(&q);
    }
}

/// Hauptmenü: ohne „Bearbeiten“ gäbe es im Fenster kein Cmd+C/V.
fn main_menu(mtm: MainThreadMarker) -> Retained<NSMenu> {
    let bar = NSMenu::new(mtm);
    let sub = |title: &str, items: &[(&str, objc2::runtime::Sel, &str)]| {
        let m = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
        for (t, a, k) in items {
            let i = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(t), Some(*a), &NSString::from_str(k)) };
            m.addItem(&i);
        }
        let holder = NSMenuItem::new(mtm);
        holder.setSubmenu(Some(&m));
        bar.addItem(&holder);
    };
    sub("Zenview", &[("Zenview ausblenden", sel!(hide:), "h"), ("Zenview beenden", sel!(terminate:), "q")]);
    sub("Bearbeiten", &[("Widerrufen", sel!(undo:), "z"), ("Ausschneiden", sel!(cut:), "x"), ("Kopieren", sel!(copy:), "c"), ("Einsetzen", sel!(paste:), "v"), ("Alles auswählen", sel!(selectAll:), "a")]);
    sub("Fenster", &[("Schließen", sel!(performClose:), "w"), ("Im Dock ablegen", sel!(performMiniaturize:), "m")]);
    bar
}

/// Übernimmt den Haupt-Thread, bis `stop()` gerufen wird.
pub fn run(url: String, show: bool, cb: Callbacks) {
    let mtm = MainThreadMarker::new().expect("Haupt-Thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(if show { NSApplicationActivationPolicy::Regular } else { NSApplicationActivationPolicy::Accessory });
    app.setMainMenu(Some(&main_menu(mtm)));
    let iv = Ivars { cb, url, show_at_start: show, window: OnceCell::new(), status: OnceCell::new(), shown: RefCell::new(None), quitting: Cell::new(false) };
    let d = Delegate::alloc(mtm).set_ivars(iv);
    let d: Retained<Delegate> = unsafe { msg_send![super(d), init] };
    app.setDelegate(Some(ProtocolObject::from_ref(&*d)));
    app.run();
}

/// Beendet `run` (von jedem Thread).
pub fn stop() {
    dispatch2::DispatchQueue::main().exec_async(|| {
        let app = NSApplication::sharedApplication(MainThreadMarker::new().unwrap());
        // Wartet macOS auf unser Einverständnis (Cmd+Q, Abmelden)? Dann beendet es das Programm selbst.
        app.replyToApplicationShouldTerminate(true);
        app.stop(None);
        // `stop` wirkt erst nach dem nächsten Ereignis → eins schicken
        let e = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(NSEventType::ApplicationDefined, CGPoint::new(0.0, 0.0), NSEventModifierFlags::empty(), 0.0, 0, None, 0, 0, 0);
        if let Some(e) = e {
            app.postEvent_atStart(&e, true);
        }
    });
}

/// Holt das Programmfenster nach vorn (von jedem Thread).
pub fn show_window() {
    dispatch2::DispatchQueue::main().exec_async(|| {
        let app = NSApplication::sharedApplication(MainThreadMarker::new().unwrap());
        if let Some(d) = app.delegate() {
            let _: () = unsafe { msg_send![&*d, zvOpen: None::<&AnyObject>] };
        }
    });
}

// ---------------------------------------------------------------------------
// Erlaubnisse

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: &CFDictionary) -> bool;
}

/// (Bildschirmaufnahme erlaubt, Steuern erlaubt)
pub fn permissions() -> (bool, bool) {
    (CGPreflightScreenCaptureAccess(), unsafe { AXIsProcessTrusted() })
}

fn open_settings(pane: &str) {
    let url = format!("x-apple.systempreferences:com.apple.preference.security?{pane}");
    let _ = std::process::Command::new("/usr/bin/open").arg(url).spawn();
}

/// Fragt nach der Erlaubnis und öffnet die passende Seite der Systemeinstellungen.
pub fn request_screen() {
    if !CGRequestScreenCaptureAccess() {
        open_settings("Privacy_ScreenCapture");
    }
}

pub fn request_control() {
    let key = CFString::from_str("AXTrustedCheckOptionPrompt");
    let opts: CFRetained<CFDictionary<CFString, CFType>> = CFDictionary::from_slices(&[&*key], &[CFBoolean::new(true).as_ref()]);
    if !unsafe { AXIsProcessTrustedWithOptions(opts.as_opaque()) } {
        open_settings("Privacy_Accessibility");
    }
}

/// Startet das Programm neu (nach dem Erteilen der Bildschirm-Erlaubnis verlangt macOS das).
pub fn relaunch() {
    let Ok(exe) = std::env::current_exe() else { return };
    // …/Zenview.app/Contents/MacOS/zenview → das Paket öffnen, nicht die nackte Datei
    let app = exe.ancestors().find(|p| p.extension().map(|e| e == "app").unwrap_or(false));
    let target = app.map(|a| format!("/usr/bin/open -n \"{}\"", a.display())).unwrap_or_else(|| format!("\"{}\"", exe.display()));
    // Kurz warten, bis dieses Programm beendet ist, sonst meldet sich der neue Start nur bei der alten Instanz.
    let _ = std::process::Command::new("/bin/sh").arg("-c").arg(format!("sleep 2; {target}")).spawn();
}

/// Meldungsfenster (von jedem Thread, auch ohne laufende Oberfläche).
pub fn alert(title: &str, text: &str) {
    use objc2_core_foundation::CFUserNotification;
    let (t, m) = (CFString::from_str(title), CFString::from_str(text));
    let mut resp = 0;
    unsafe { CFUserNotification::display_alert(0.0, 0, None, None, None, Some(&t), Some(&m), None, None, None, &mut resp) };
}
