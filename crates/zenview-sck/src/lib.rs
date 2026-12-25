//! Dünne Hülle um ScreenCaptureKit: Bildschirme auflisten und einen Mitschnitt (Bild oder Ton) starten.
#![cfg(target_os = "macos")]

use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, AnyThread, DefinedClass};
use objc2_core_media::CMSampleBuffer;
use objc2_foundation::{NSArray, NSError, NSObject, NSObjectProtocol};
pub use objc2_screen_capture_kit as sck;
use objc2_screen_capture_kit::*;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// ScreenCaptureKit-Objekte dürfen zwischen Threads wandern (Apple ruft selbst aus eigenen Warteschlangen zurück).
struct Move<T>(T);
unsafe impl<T> Send for Move<T> {}

type Callback = Box<dyn Fn(&CMSampleBuffer) + Send + Sync>;

struct Ivars {
    cb: Callback,
    kind: SCStreamOutputType,
    stopped: Arc<Mutex<Option<String>>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "ZenviewStreamOutput"]
    #[ivars = Ivars]
    struct Output;

    unsafe impl NSObjectProtocol for Output {}

    unsafe impl SCStreamOutput for Output {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn did_output(&self, _stream: &SCStream, buf: &CMSampleBuffer, kind: SCStreamOutputType) {
            if kind == self.ivars().kind {
                (self.ivars().cb)(buf);
            }
        }
    }

    unsafe impl SCStreamDelegate for Output {
        #[unsafe(method(stream:didStopWithError:))]
        fn did_stop(&self, _stream: &SCStream, e: &NSError) {
            *self.ivars().stopped.lock().unwrap() = Some(describe(e));
        }
    }
);

fn describe(e: &NSError) -> String {
    let text = e.localizedDescription();
    // -3801: Der Benutzer hat die Bildschirmaufnahme nicht erlaubt.
    if e.code() == -3801 {
        return "macOS erlaubt Zenview die Bildschirmaufnahme noch nicht (Systemeinstellungen → Datenschutz & Sicherheit → Bildschirm- & Systemaudioaufnahme)".into();
    }
    format!("{text} (Code {})", e.code())
}

fn content() -> Result<Move<Retained<SCShareableContent>>, String> {
    let (tx, rx) = channel();
    let block = RcBlock::new(move |c: *mut SCShareableContent, e: *mut NSError| {
        let r = match unsafe { Retained::retain(c) } {
            Some(c) => Ok(Move(c)),
            None => Err(unsafe { e.as_ref() }.map(describe).unwrap_or_else(|| "keine Bildschirme".into())),
        };
        let _ = tx.send(r);
    });
    unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&block) };
    rx.recv_timeout(Duration::from_secs(10)).map_err(|_| "macOS antwortet nicht (ScreenCaptureKit)".to_string())?
}

/// Laufender Mitschnitt; endet beim Fallenlassen.
pub struct Stream {
    stream: Move<Retained<SCStream>>,
    _out: Move<Retained<Output>>,
    stopped: Arc<Mutex<Option<String>>>,
}

impl Stream {
    /// Hat macOS den Mitschnitt beendet (z. B. Bildschirm abgezogen, Erlaubnis entzogen)? Dann der Grund.
    pub fn stopped(&self) -> Option<String> {
        self.stopped.lock().unwrap().clone()
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let (tx, rx) = channel();
        let done = RcBlock::new(move |_e: *mut NSError| {
            let _ = tx.send(());
        });
        unsafe { self.stream.0.stopCaptureWithCompletionHandler(Some(&done)) };
        let _ = rx.recv_timeout(Duration::from_secs(3));
    }
}

/// Startet den Mitschnitt eines Bildschirms (`None` = irgendeiner, für reinen Ton). `configure` stellt Größe, Format usw. ein.
pub fn start(display: Option<u32>, kind: SCStreamOutputType, configure: impl FnOnce(&SCStreamConfiguration), cb: Callback) -> Result<Stream, String> {
    let content = content()?.0;
    let displays = unsafe { content.displays() };
    let d = displays
        .iter()
        .find(|d| display.map(|id| unsafe { d.displayID() } == id).unwrap_or(true))
        .ok_or("Bildschirm nicht gefunden")?;
    let filter = unsafe { SCContentFilter::initWithDisplay_excludingWindows(SCContentFilter::alloc(), &d, &NSArray::new()) };
    let conf = unsafe { SCStreamConfiguration::new() };
    configure(&conf);

    let stopped = Arc::new(Mutex::new(None));
    let out = Output::alloc().set_ivars(Ivars { cb, kind, stopped: stopped.clone() });
    let out: Retained<Output> = unsafe { msg_send![super(out), init] };
    let stream = unsafe { SCStream::initWithFilter_configuration_delegate(SCStream::alloc(), &filter, &conf, Some(ProtocolObject::from_ref(&*out))) };
    let queue = DispatchQueue::new("zenview.capture", None);
    unsafe { stream.addStreamOutput_type_sampleHandlerQueue_error(ProtocolObject::from_ref(&*out), kind, Some(&queue)) }.map_err(|e| describe(&e))?;

    let (tx, rx) = channel();
    let started = RcBlock::new(move |e: *mut NSError| {
        let _ = tx.send(unsafe { e.as_ref() }.map(describe));
    });
    unsafe { stream.startCaptureWithCompletionHandler(Some(&started)) };
    match rx.recv_timeout(Duration::from_secs(10)) {
        Ok(None) => Ok(Stream { stream: Move(stream), _out: Move(out), stopped }),
        Ok(Some(e)) => Err(e),
        Err(_) => Err("macOS antwortet nicht (Aufnahme starten)".into()),
    }
}
