//! **Zenview Kamera** – virtuelle Kamera als Media-Foundation-Quelle (Windows 11).
//!
//! Diese DLL wird vom Windows-„Frame Server“ (Dienst „Windows Camera Frame Server“, Konto LocalService) geladen, wenn
//! `zenview.exe` mit `MFCreateVirtualCamera` die Kamera „Zenview Kamera“ anlegt. Sie liefert 1280×720-NV12-Bilder mit
//! 30 fps, die sie aus der Austauschdatei `%ProgramData%\Zenview\vcam.frame` liest (dort legt der Host die vom Client
//! empfangenen Kamerabilder ab). Gibt es kein frisches Bild, zeigt sie eine dunkle „Kein Signal“-Fläche.
//!
//! Aufbau nach dem öffentlichen Microsoft-Beispiel „VirtualCameraMediaSource“ (MIT-Lizenz, nur als Referenz gelesen,
//! hier komplett neu in Rust geschrieben): Klassenfabrik → `IMFActivate` → Quelle (`IMFMediaSourceEx`) → ein Stream
//! (`IMFMediaStream2`). Die Bilder werden von einem eigenen 30-fps-Takt ausgeliefert (ein Bild je angeforderter „Token“).

#![cfg(windows)]
#![allow(non_snake_case, clippy::missing_safety_doc)]

#[allow(dead_code)]
#[path = "../../zenview-proto/src/camera.rs"]
mod camera;
#[allow(dead_code)]
#[path = "../../zenview-cam/src/mapfile.rs"]
mod mapfile;

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Media::KernelStreaming::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::VT_I8;

/// `{C5D0F2A1-6B3E-4A7D-8C19-2E4F6A8B0D13}` – muss zu `zenview_cam::SOURCE_CLSID` passen (Test).
pub const CLSID_ZENVIEW_CAMERA: GUID = GUID::from_u128(0xC5D0F2A1_6B3E_4A7D_8C19_2E4F6A8B0D13);
const STREAM_ID: u32 = 0;
const FRAME_DURATION_100NS: i64 = 333_333;
const MAX_PENDING: usize = 32;
const STALE_MS: u64 = 3000;

fn err(hr: HRESULT) -> Error {
    Error::from(hr)
}
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}
fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}
fn pv_i64(v: i64) -> PROPVARIANT {
    // SAFETY: PROPVARIANT ist reine Daten; VT_I8 + hVal ist die dokumentierte Belegung für int64.
    unsafe {
        let mut p: PROPVARIANT = std::mem::zeroed();
        let inner = &mut *p.Anonymous.Anonymous;
        inner.vt = VT_I8;
        inner.Anonymous.hVal = v;
        p
    }
}

// ───────────────────────── Bildquelle (Austauschdatei) ─────────────────────────

struct FrameSource {
    map: Option<mapfile::Mapped>,
    reader: Option<camera::FrameReader>,
    path: std::path::PathBuf,
    idle: Vec<u8>,
    keeper: camera::FrameKeeper,
    last_try: Option<Instant>,
}

impl FrameSource {
    fn new() -> FrameSource {
        let path = match std::env::var_os("ZENVIEW_VCAM_FILE") {
            Some(p) => p.into(),
            None => std::path::PathBuf::from(std::env::var_os("ProgramData").unwrap_or_else(|| "C:\\ProgramData".into()))
                .join("Zenview")
                .join(camera::FILE_NAME),
        };
        let mut idle = vec![0u8; camera::NV12_BYTES];
        camera::fill_idle(&mut idle);
        FrameSource { map: None, reader: None, path, idle, keeper: camera::FrameKeeper::new(), last_try: None }
    }

    /// Aktuelles Bild (NV12, 1280×720) oder die „Kein Signal“-Fläche.
    fn frame(&mut self) -> &[u8] {
        if self.reader.is_none() && self.last_try.map(|t| t.elapsed() > Duration::from_secs(1)).unwrap_or(true) {
            self.last_try = Some(Instant::now());
            if let Ok(m) = mapfile::Mapped::open(&self.path, false, camera::FILE_BYTES) {
                // SAFETY: Abbild ist FILE_BYTES groß und lebt in `self.map` genauso lange wie der Leser.
                self.reader = Some(unsafe { camera::FrameReader::new(m.ptr()) });
                self.map = Some(m);
            }
        }
        // Der Keeper behält das letzte vollständige Bild, wenn ein Leseversuch scheitert (kein Aufblitzen von „Kein Signal“).
        let have = match &self.reader {
            Some(r) => self.keeper.frame(r, now_ms(), STALE_MS).is_some(),
            None => false,
        };
        if have {
            self.keeper.last()
        } else {
            &self.idle
        }
    }
}

// ───────────────────────── Stream ─────────────────────────

struct StreamInner {
    parent: Option<IMFMediaSource>,
    state: MF_STREAM_STATE,
    shutdown: bool,
    allocator: Option<IMFVideoSampleAllocator>,
    pending: VecDeque<Option<IUnknown>>,
    frames: FrameSource,
}

struct Shared {
    queue: IMFMediaEventQueue,
    desc: IMFStreamDescriptor,
    media_type: IMFMediaType,
    attrs: IMFAttributes,
    inner: Mutex<StreamInner>,
}
// SAFETY: Media-Foundation-Objekte (Ereigniswarteschlange, Deskriptoren, Allocator) sind thread-sicher (MTA);
// der veränderliche Zustand liegt hinter `inner`.
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}

impl Shared {
    fn queue_var(&self, met: MF_EVENT_TYPE, value: Option<&PROPVARIANT>) -> Result<()> {
        unsafe {
            self.queue.QueueEventParamVar(
                met.0 as u32,
                &GUID::zeroed(),
                S_OK,
                value.map(|v| v as *const PROPVARIANT).unwrap_or(std::ptr::null()),
            )
        }
    }

    /// Ein Bild für einen angeforderten Token erzeugen und in die Warteschlange stellen.
    fn make_sample(&self, inner: &mut StreamInner, token: Option<IUnknown>) -> Result<()> {
        let alloc = inner.allocator.clone().ok_or_else(|| err(E_POINTER))?;
        let (w, h) = (camera::OUT_W as usize, camera::OUT_H as usize);
        unsafe {
            let sample = alloc.AllocateSample()?;
            let buffer = sample.GetBufferByIndex(0)?;
            let b2: IMF2DBuffer2 = buffer.cast()?;
            let (mut scan0, mut pitch, mut start, mut len) = (std::ptr::null_mut::<u8>(), 0i32, std::ptr::null_mut::<u8>(), 0u32);
            b2.Lock2DSize(MF2DBuffer_LockFlags_Write, &mut scan0, &mut pitch, &mut start, &mut len)?;
            let result = (|| -> Result<()> {
                let p = pitch as isize;
                if scan0.is_null() || p < w as isize {
                    return Err(err(MF_E_BUFFERTOOSMALL));
                }
                let p = p as usize;
                // Der Puffer reicht von `start` bis `start+len`; die erste Zeile liegt bei `scan0`.
                let need = p * h * 3 / 2;
                let avail = len as usize - (scan0 as usize).saturating_sub(start as usize).min(len as usize);
                if avail < need {
                    return Err(err(MF_E_BUFFERTOOSMALL));
                }
                let src = inner.frames.frame();
                for y in 0..h {
                    std::ptr::copy_nonoverlapping(src.as_ptr().add(y * w), scan0.add(y * p), w);
                }
                let uv = scan0.add(p * h);
                for y in 0..h / 2 {
                    std::ptr::copy_nonoverlapping(src.as_ptr().add(w * h + y * w), uv.add(y * p), w);
                }
                Ok(())
            })();
            let _ = b2.Unlock2D();
            result?;
            sample.SetSampleTime(MFGetSystemTime())?;
            sample.SetSampleDuration(FRAME_DURATION_100NS)?;
            if let Some(t) = &token {
                sample.SetUnknown(&MFSampleExtension_Token, t)?;
            }
            self.queue.QueueEventParamUnk(MEMediaSample.0 as u32, &GUID::zeroed(), S_OK, &sample)?;
        }
        Ok(())
    }

    /// Ein Takt: höchstens ein Bild ausliefern.
    fn tick(&self) {
        let mut inner = lock(&self.inner);
        if inner.shutdown || inner.state != MF_STREAM_STATE_RUNNING {
            return;
        }
        let Some(token) = inner.pending.pop_front() else { return };
        let _ = self.make_sample(&mut inner, token);
    }
}

struct Pacer {
    stop: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<()>,
}

#[implement(IMFMediaStream2)]
struct Stream {
    shared: Arc<Shared>,
    pacer: Mutex<Option<Pacer>>,
}

impl Stream {
    fn create(attrs_src: Option<&IMFAttributes>) -> Result<ComObject<Stream>> {
        let _ = attrs_src;
        unsafe {
            let mt = MFCreateMediaType()?;
            mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
            mt.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            mt.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
            mt.SetUINT64(&MF_MT_FRAME_SIZE, ((camera::OUT_W as u64) << 32) | camera::OUT_H as u64)?;
            mt.SetUINT64(&MF_MT_FRAME_RATE, ((camera::OUT_FPS as u64) << 32) | 1)?;
            mt.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1)?;
            mt.SetUINT32(&MF_MT_AVG_BITRATE, (camera::NV12_BYTES as u32).saturating_mul(8 * camera::OUT_FPS))?;

            let mut a: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut a, 10)?;
            let attrs = a.ok_or_else(|| err(E_POINTER))?;
            set_stream_attrs(&attrs)?;

            let desc = MFCreateStreamDescriptor(STREAM_ID, &[Some(mt.clone())])?;
            desc.GetMediaTypeHandler()?.SetCurrentMediaType(&mt)?;
            set_stream_attrs(&desc.cast::<IMFAttributes>()?)?;

            let queue = MFCreateEventQueue()?;
            let shared = Arc::new(Shared {
                queue,
                desc,
                media_type: mt,
                attrs,
                inner: Mutex::new(StreamInner {
                    parent: None,
                    state: MF_STREAM_STATE_STOPPED,
                    shutdown: false,
                    allocator: None,
                    pending: VecDeque::new(),
                    frames: FrameSource::new(),
                }),
            });
            Ok(ComObject::new(Stream { shared, pacer: Mutex::new(None) }))
        }
    }

    fn set_parent(&self, parent: IMFMediaSource) {
        lock(&self.shared.inner).parent = Some(parent);
    }

    fn set_allocator(&self, a: IMFVideoSampleAllocator) -> Result<()> {
        let mut inner = lock(&self.shared.inner);
        if inner.state == MF_STREAM_STATE_RUNNING {
            return Err(err(MF_E_INVALIDREQUEST));
        }
        inner.allocator = Some(a);
        Ok(())
    }

    fn start(&self, send_event: bool) -> Result<()> {
        let sh = &self.shared;
        {
            let mut inner = lock(&sh.inner);
            if inner.shutdown {
                return Err(err(MF_E_SHUTDOWN));
            }
            if inner.state != MF_STREAM_STATE_RUNNING {
                unsafe {
                    if inner.allocator.is_none() {
                        let mut raw: *mut c_void = std::ptr::null_mut();
                        MFCreateVideoSampleAllocatorEx(&IMFVideoSampleAllocator::IID, &mut raw)?;
                        inner.allocator = Some(IMFVideoSampleAllocator::from_raw(raw));
                    }
                    let alloc = inner.allocator.clone().ok_or_else(|| err(E_POINTER))?;
                    alloc.InitializeSampleAllocator(10, &sh.media_type)?;
                }
            }
            if send_event {
                sh.queue_var(MEStreamStarted, None)?;
            }
            inner.state = MF_STREAM_STATE_RUNNING;
        }
        let mut pacer = lock(&self.pacer);
        if pacer.is_none() {
            let stop = Arc::new(AtomicBool::new(false));
            let (s2, sh2) = (stop.clone(), sh.clone());
            let thread = std::thread::Builder::new()
                .name("zenview-vcam-pacer".into())
                .spawn(move || {
                    let step = Duration::from_micros(1_000_000 / camera::OUT_FPS as u64);
                    let mut next = Instant::now() + step;
                    while !s2.load(Ordering::Relaxed) {
                        let now = Instant::now();
                        if now < next {
                            std::thread::sleep((next - now).min(Duration::from_millis(5)));
                            continue;
                        }
                        next += step;
                        if next + step < now {
                            next = now + step; // weit zurückgefallen → nicht aufholen
                        }
                        sh2.tick();
                    }
                })
                .map_err(|_| err(E_FAIL))?;
            *pacer = Some(Pacer { stop, thread });
        }
        Ok(())
    }

    fn stop(&self, send_event: bool) -> Result<()> {
        let pacer = lock(&self.pacer).take();
        if let Some(p) = pacer {
            p.stop.store(true, Ordering::Relaxed);
            let _ = p.thread.join();
        }
        let sh = &self.shared;
        let mut inner = lock(&sh.inner);
        inner.state = MF_STREAM_STATE_STOPPED;
        inner.pending.clear();
        if let Some(a) = &inner.allocator {
            unsafe {
                let _ = a.UninitializeSampleAllocator();
            }
        }
        if send_event && !inner.shutdown {
            sh.queue_var(MEStreamStopped, None)?;
        }
        Ok(())
    }

    fn shutdown(&self) {
        let _ = self.stop(false);
        let mut inner = lock(&self.shared.inner);
        inner.shutdown = true;
        inner.parent = None; // Zyklus Quelle ↔ Stream auflösen
        inner.allocator = None;
        unsafe {
            let _ = self.shared.queue.Shutdown();
        }
    }
}

fn set_stream_attrs(a: &IMFAttributes) -> Result<()> {
    unsafe {
        a.SetGUID(&MF_DEVICESTREAM_STREAM_CATEGORY, &PINNAME_VIDEO_CAPTURE)?;
        a.SetUINT32(&MF_DEVICESTREAM_STREAM_ID, STREAM_ID)?;
        a.SetUINT32(&MF_DEVICESTREAM_FRAMESERVER_SHARED, 1)?;
        a.SetUINT32(&MF_DEVICESTREAM_ATTRIBUTE_FRAMESOURCE_TYPES, MFFrameSourceTypes_Color.0 as u32)?;
    }
    Ok(())
}

macro_rules! event_generator {
    ($ty:ident, |$s:ident| $queue:expr) => {
        impl IMFMediaEventGenerator_Impl for $ty {
            fn GetEvent(&self, flags: MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS) -> Result<IMFMediaEvent> {
                let $s = self;
                let q: IMFMediaEventQueue = $queue.clone(); // nicht während des Wartens sperren
                unsafe { q.GetEvent(flags.0 as u32) }
            }
            fn BeginGetEvent(&self, callback: Ref<'_, IMFAsyncCallback>, state: Ref<'_, IUnknown>) -> Result<()> {
                let $s = self;
                unsafe { $queue.BeginGetEvent(callback.as_ref(), state.as_ref()) }
            }
            fn EndGetEvent(&self, result: Ref<'_, IMFAsyncResult>) -> Result<IMFMediaEvent> {
                let $s = self;
                unsafe { $queue.EndGetEvent(result.as_ref()) }
            }
            fn QueueEvent(&self, met: u32, ext: *const GUID, hr: HRESULT, value: *const PROPVARIANT) -> Result<()> {
                let $s = self;
                unsafe { $queue.QueueEventParamVar(met, ext, hr, value) }
            }
        }
    };
}

event_generator!(Stream_Impl, |s| s.shared.queue);

impl IMFMediaStream_Impl for Stream_Impl {
    fn GetMediaSource(&self) -> Result<IMFMediaSource> {
        let inner = lock(&self.shared.inner);
        if inner.shutdown {
            return Err(err(MF_E_SHUTDOWN));
        }
        inner.parent.clone().ok_or_else(|| err(E_UNEXPECTED))
    }

    fn GetStreamDescriptor(&self) -> Result<IMFStreamDescriptor> {
        let inner = lock(&self.shared.inner);
        if inner.shutdown {
            return Err(err(MF_E_SHUTDOWN));
        }
        Ok(self.shared.desc.clone())
    }

    fn RequestSample(&self, token: Ref<'_, IUnknown>) -> Result<()> {
        let mut inner = lock(&self.shared.inner);
        if inner.shutdown {
            return Err(err(MF_E_SHUTDOWN));
        }
        if inner.state != MF_STREAM_STATE_RUNNING {
            return Err(err(MF_E_INVALIDREQUEST));
        }
        if inner.pending.len() >= MAX_PENDING {
            inner.pending.pop_front();
        }
        inner.pending.push_back(token.cloned());
        Ok(())
    }
}

impl IMFMediaStream2_Impl for Stream_Impl {
    fn SetStreamState(&self, value: MF_STREAM_STATE) -> Result<()> {
        let cur = lock(&self.shared.inner).state;
        if cur == value {
            return Ok(());
        }
        if value == MF_STREAM_STATE_PAUSED {
            if cur != MF_STREAM_STATE_RUNNING {
                return Err(err(MF_E_INVALID_STATE_TRANSITION));
            }
            lock(&self.shared.inner).state = MF_STREAM_STATE_PAUSED;
            Ok(())
        } else if value == MF_STREAM_STATE_RUNNING {
            self.start(false)
        } else if value == MF_STREAM_STATE_STOPPED {
            self.stop(false)
        } else {
            Err(err(E_INVALIDARG))
        }
    }

    fn GetStreamState(&self) -> Result<MF_STREAM_STATE> {
        Ok(lock(&self.shared.inner).state)
    }
}

// ───────────────────────── Quelle ─────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
enum SourceState {
    Stopped,
    Started,
    Shutdown,
}

#[implement(IMFMediaSourceEx, IMFGetService, IKsControl, IMFSampleAllocatorControl)]
struct Source {
    queue: IMFMediaEventQueue,
    attrs: IMFAttributes,
    pd: IMFPresentationDescriptor,
    stream: ComObject<Stream>,
    state: Mutex<SourceState>,
}

impl Source {
    fn create(activate_attrs: Option<&IMFAttributes>) -> Result<IMFMediaSourceEx> {
        unsafe {
            let stream = Stream::create(None)?;
            let mut a: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut a, 4)?;
            let attrs = a.ok_or_else(|| err(E_POINTER))?;
            if let Some(src) = activate_attrs {
                let _ = src.CopyAllItems(&attrs);
            }
            // Profile-Sammlung (das „Legacy“-Profil ist Pflicht, damit auch einfache Programme die Kamera nutzen können)
            let _ = (|| -> Result<()> {
                let coll = MFCreateSensorProfileCollection()?;
                let prof = MFCreateSensorProfile(&KSCAMERAPROFILE_Legacy, 0, None)?;
                prof.AddProfileFilter(STREAM_ID, w!("((RES==;FRT<=30,1;SUT==))"))?;
                coll.AddProfile(&prof)?;
                attrs.SetUnknown(&MF_DEVICEMFT_SENSORPROFILE_COLLECTION, &coll)?;
                Ok(())
            })();

            let pd = MFCreatePresentationDescriptor(Some(&[Some(stream.shared.desc.clone())]))?;
            pd.SelectStream(0)?;
            let queue = MFCreateEventQueue()?;
            let src = ComObject::new(Source { queue, attrs, pd, stream: stream.clone(), state: Mutex::new(SourceState::Stopped) });
            let iface: IMFMediaSourceEx = src.to_interface();
            stream.set_parent(iface.cast::<IMFMediaSource>()?);
            Ok(iface)
        }
    }
}

event_generator!(Source_Impl, |s| s.queue);

impl IMFMediaSource_Impl for Source_Impl {
    fn GetCharacteristics(&self) -> Result<u32> {
        if *lock(&self.state) == SourceState::Shutdown {
            return Err(err(MF_E_SHUTDOWN));
        }
        Ok(MFMEDIASOURCE_IS_LIVE.0 as u32)
    }

    fn CreatePresentationDescriptor(&self) -> Result<IMFPresentationDescriptor> {
        if *lock(&self.state) == SourceState::Shutdown {
            return Err(err(MF_E_SHUTDOWN));
        }
        unsafe { self.pd.Clone() }
    }

    fn Start(&self, pd: Ref<'_, IMFPresentationDescriptor>, time_format: *const GUID, _start: *const PROPVARIANT) -> Result<()> {
        let mut state = lock(&self.state);
        if *state == SourceState::Shutdown {
            return Err(err(MF_E_SHUTDOWN));
        }
        let pd = pd.ok()?;
        if !time_format.is_null() && unsafe { *time_format } != GUID::zeroed() {
            return Err(err(MF_E_UNSUPPORTED_TIME_FORMAT));
        }
        unsafe {
            let (mut selected, mut sd) = (BOOL(0), None);
            // Wir haben genau einen Stream (Index 0).
            if pd.GetStreamDescriptorCount()? < 1 {
                return Err(err(E_INVALIDARG));
            }
            pd.GetStreamDescriptorByIndex(0, &mut selected, &mut sd)?;
            let mut prev = BOOL(0);
            let _ = self.pd.GetStreamDescriptorByIndex(0, &mut prev, &mut None);
            let was_selected = prev.as_bool();
            let started_at = pv_i64(MFGetSystemTime());
            if selected.as_bool() {
                let _ = self.pd.SelectStream(0);
                let unk: IUnknown = self.stream.to_interface::<IMFMediaStream2>().cast()?;
                let met = if was_selected && *state == SourceState::Started { MEUpdatedStream } else { MENewStream };
                self.queue.QueueEventParamUnk(met.0 as u32, &GUID::zeroed(), S_OK, &unk)?;
                self.stream.start(true)?;
            } else {
                let _ = self.pd.DeselectStream(0);
                self.stream.stop(false)?;
            }
            self.queue.QueueEventParamVar(MESourceStarted.0 as u32, &GUID::zeroed(), S_OK, &started_at)?;
        }
        *state = SourceState::Started;
        Ok(())
    }

    fn Stop(&self) -> Result<()> {
        let mut state = lock(&self.state);
        if *state == SourceState::Shutdown {
            return Err(err(MF_E_SHUTDOWN));
        }
        if *state != SourceState::Started {
            return Err(err(MF_E_INVALID_STATE_TRANSITION));
        }
        *state = SourceState::Stopped;
        let t = pv_i64(unsafe { MFGetSystemTime() });
        self.stream.stop(true)?;
        unsafe { self.queue.QueueEventParamVar(MESourceStopped.0 as u32, &GUID::zeroed(), S_OK, &t) }
    }

    fn Pause(&self) -> Result<()> {
        Err(err(MF_E_INVALID_STATE_TRANSITION))
    }

    fn Shutdown(&self) -> Result<()> {
        *lock(&self.state) = SourceState::Shutdown;
        self.stream.shutdown();
        unsafe {
            let _ = self.queue.Shutdown();
        }
        Ok(())
    }
}

impl IMFMediaSourceEx_Impl for Source_Impl {
    fn GetSourceAttributes(&self) -> Result<IMFAttributes> {
        Ok(self.attrs.clone())
    }

    fn GetStreamAttributes(&self, id: u32) -> Result<IMFAttributes> {
        if id != STREAM_ID {
            return Err(err(MF_E_NOT_FOUND));
        }
        Ok(self.stream.shared.attrs.clone())
    }

    fn SetD3DManager(&self, _manager: Ref<'_, IUnknown>) -> Result<()> {
        Ok(())
    }
}

impl IMFGetService_Impl for Source_Impl {
    fn GetService(&self, _service: *const GUID, _riid: *const GUID, _out: *mut *mut c_void) -> Result<()> {
        Err(err(MF_E_UNSUPPORTED_SERVICE))
    }
}

fn set_not_found() -> Error {
    err(HRESULT(0x8007_0492u32 as i32)) // HRESULT_FROM_WIN32(ERROR_SET_NOT_FOUND)
}

impl IKsControl_Impl for Source_Impl {
    fn KsProperty(&self, _p: *const KSIDENTIFIER, _pl: u32, _d: *mut c_void, _dl: u32, _br: *mut u32) -> Result<()> {
        Err(set_not_found())
    }
    fn KsMethod(&self, _m: *const KSIDENTIFIER, _ml: u32, _d: *mut c_void, _dl: u32, _br: *mut u32) -> Result<()> {
        Err(set_not_found())
    }
    fn KsEvent(&self, _e: *const KSIDENTIFIER, _el: u32, _d: *mut c_void, _dl: u32, _br: *mut u32) -> Result<()> {
        Err(set_not_found())
    }
}

impl IMFSampleAllocatorControl_Impl for Source_Impl {
    fn SetDefaultAllocator(&self, output_stream: u32, allocator: Ref<'_, IUnknown>) -> Result<()> {
        if output_stream != STREAM_ID {
            return Err(err(MF_E_NOT_FOUND));
        }
        let a: IMFVideoSampleAllocator = allocator.ok()?.cast()?;
        self.stream.set_allocator(a)
    }

    fn GetAllocatorUsage(&self, output_stream: u32, input_stream: *mut u32, usage: *mut MFSampleAllocatorUsage) -> Result<()> {
        if input_stream.is_null() || usage.is_null() {
            return Err(err(E_POINTER));
        }
        if output_stream != STREAM_ID {
            return Err(err(MF_E_NOT_FOUND));
        }
        unsafe {
            *input_stream = output_stream;
            *usage = MFSampleAllocatorUsage_UsesProvidedAllocator;
        }
        Ok(())
    }
}

// ───────────────────────── Aktivierung (die registrierte COM-Klasse) ─────────────────────────

#[implement(IMFActivate)]
struct Activate {
    attrs: IMFAttributes,
}

impl Activate {
    fn create() -> Result<IMFActivate> {
        unsafe {
            let mut a: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut a, 4)?;
            Ok(Activate { attrs: a.ok_or_else(|| err(E_POINTER))? }.into())
        }
    }
}

impl IMFActivate_Impl for Activate_Impl {
    fn ActivateObject(&self, riid: *const GUID, ppv: *mut *mut c_void) -> Result<()> {
        if ppv.is_null() || riid.is_null() {
            return Err(err(E_POINTER));
        }
        unsafe {
            *ppv = std::ptr::null_mut();
            let src = Source::create(Some(&self.attrs))?;
            src.query(riid, ppv).ok()
        }
    }
    fn ShutdownObject(&self) -> Result<()> {
        Ok(())
    }
    fn DetachObject(&self) -> Result<()> {
        Ok(())
    }
}

/// `IMFAttributes` von `IMFActivate` an das innere Attribut-Objekt weiterreichen.
macro_rules! vt {
    ($s:expr) => {
        Interface::vtable(&$s.attrs)
    };
}
impl IMFAttributes_Impl for Activate_Impl {
    fn GetItem(&self, k: *const GUID, v: *mut PROPVARIANT) -> Result<()> {
        unsafe { (vt!(self).GetItem)(self.attrs.as_raw(), k, v).ok() }
    }
    fn GetItemType(&self, k: *const GUID) -> Result<MF_ATTRIBUTE_TYPE> {
        unsafe {
            let mut t = MF_ATTRIBUTE_TYPE(0);
            (vt!(self).GetItemType)(self.attrs.as_raw(), k, &mut t).ok()?;
            Ok(t)
        }
    }
    fn CompareItem(&self, k: *const GUID, v: *const PROPVARIANT) -> Result<BOOL> {
        unsafe {
            let mut r = BOOL(0);
            (vt!(self).CompareItem)(self.attrs.as_raw(), k, v, &mut r).ok()?;
            Ok(r)
        }
    }
    fn Compare(&self, theirs: Ref<'_, IMFAttributes>, ty: MF_ATTRIBUTES_MATCH_TYPE) -> Result<BOOL> {
        unsafe {
            let mut r = BOOL(0);
            let raw: *mut c_void = std::mem::transmute_copy(&theirs);
            (vt!(self).Compare)(self.attrs.as_raw(), raw, ty, &mut r).ok()?;
            Ok(r)
        }
    }
    fn GetUINT32(&self, k: *const GUID) -> Result<u32> {
        unsafe {
            let mut v = 0;
            (vt!(self).GetUINT32)(self.attrs.as_raw(), k, &mut v).ok()?;
            Ok(v)
        }
    }
    fn GetUINT64(&self, k: *const GUID) -> Result<u64> {
        unsafe {
            let mut v = 0;
            (vt!(self).GetUINT64)(self.attrs.as_raw(), k, &mut v).ok()?;
            Ok(v)
        }
    }
    fn GetDouble(&self, k: *const GUID) -> Result<f64> {
        unsafe {
            let mut v = 0.0;
            (vt!(self).GetDouble)(self.attrs.as_raw(), k, &mut v).ok()?;
            Ok(v)
        }
    }
    fn GetGUID(&self, k: *const GUID) -> Result<GUID> {
        unsafe {
            let mut v = GUID::zeroed();
            (vt!(self).GetGUID)(self.attrs.as_raw(), k, &mut v).ok()?;
            Ok(v)
        }
    }
    fn GetStringLength(&self, k: *const GUID) -> Result<u32> {
        unsafe {
            let mut v = 0;
            (vt!(self).GetStringLength)(self.attrs.as_raw(), k, &mut v).ok()?;
            Ok(v)
        }
    }
    fn GetString(&self, k: *const GUID, buf: PWSTR, len: u32, out_len: *mut u32) -> Result<()> {
        unsafe { (vt!(self).GetString)(self.attrs.as_raw(), k, buf, len, out_len).ok() }
    }
    fn GetAllocatedString(&self, k: *const GUID, s: *mut PWSTR, len: *mut u32) -> Result<()> {
        unsafe { (vt!(self).GetAllocatedString)(self.attrs.as_raw(), k, s, len).ok() }
    }
    fn GetBlobSize(&self, k: *const GUID) -> Result<u32> {
        unsafe {
            let mut v = 0;
            (vt!(self).GetBlobSize)(self.attrs.as_raw(), k, &mut v).ok()?;
            Ok(v)
        }
    }
    fn GetBlob(&self, k: *const GUID, buf: *mut u8, len: u32, out: *mut u32) -> Result<()> {
        unsafe { (vt!(self).GetBlob)(self.attrs.as_raw(), k, buf, len, out).ok() }
    }
    fn GetAllocatedBlob(&self, k: *const GUID, buf: *mut *mut u8, len: *mut u32) -> Result<()> {
        unsafe { (vt!(self).GetAllocatedBlob)(self.attrs.as_raw(), k, buf, len).ok() }
    }
    fn GetUnknown(&self, k: *const GUID, riid: *const GUID, ppv: *mut *mut c_void) -> Result<()> {
        unsafe { (vt!(self).GetUnknown)(self.attrs.as_raw(), k, riid, ppv).ok() }
    }
    fn SetItem(&self, k: *const GUID, v: *const PROPVARIANT) -> Result<()> {
        unsafe { (vt!(self).SetItem)(self.attrs.as_raw(), k, v).ok() }
    }
    fn DeleteItem(&self, k: *const GUID) -> Result<()> {
        unsafe { (vt!(self).DeleteItem)(self.attrs.as_raw(), k).ok() }
    }
    fn DeleteAllItems(&self) -> Result<()> {
        unsafe { (vt!(self).DeleteAllItems)(self.attrs.as_raw()).ok() }
    }
    fn SetUINT32(&self, k: *const GUID, v: u32) -> Result<()> {
        unsafe { (vt!(self).SetUINT32)(self.attrs.as_raw(), k, v).ok() }
    }
    fn SetUINT64(&self, k: *const GUID, v: u64) -> Result<()> {
        unsafe { (vt!(self).SetUINT64)(self.attrs.as_raw(), k, v).ok() }
    }
    fn SetDouble(&self, k: *const GUID, v: f64) -> Result<()> {
        unsafe { (vt!(self).SetDouble)(self.attrs.as_raw(), k, v).ok() }
    }
    fn SetGUID(&self, k: *const GUID, v: *const GUID) -> Result<()> {
        unsafe { (vt!(self).SetGUID)(self.attrs.as_raw(), k, v).ok() }
    }
    fn SetString(&self, k: *const GUID, v: &PCWSTR) -> Result<()> {
        unsafe { (vt!(self).SetString)(self.attrs.as_raw(), k, *v).ok() }
    }
    fn SetBlob(&self, k: *const GUID, buf: *const u8, len: u32) -> Result<()> {
        unsafe { (vt!(self).SetBlob)(self.attrs.as_raw(), k, buf, len).ok() }
    }
    fn SetUnknown(&self, k: *const GUID, unk: Ref<'_, IUnknown>) -> Result<()> {
        unsafe {
            let raw: *mut c_void = std::mem::transmute_copy(&unk);
            (vt!(self).SetUnknown)(self.attrs.as_raw(), k, raw).ok()
        }
    }
    fn LockStore(&self) -> Result<()> {
        unsafe { (vt!(self).LockStore)(self.attrs.as_raw()).ok() }
    }
    fn UnlockStore(&self) -> Result<()> {
        unsafe { (vt!(self).UnlockStore)(self.attrs.as_raw()).ok() }
    }
    fn GetCount(&self) -> Result<u32> {
        unsafe {
            let mut v = 0;
            (vt!(self).GetCount)(self.attrs.as_raw(), &mut v).ok()?;
            Ok(v)
        }
    }
    fn GetItemByIndex(&self, i: u32, k: *mut GUID, v: *mut PROPVARIANT) -> Result<()> {
        unsafe { (vt!(self).GetItemByIndex)(self.attrs.as_raw(), i, k, v).ok() }
    }
    fn CopyAllItems(&self, dest: Ref<'_, IMFAttributes>) -> Result<()> {
        unsafe {
            let raw: *mut c_void = std::mem::transmute_copy(&dest);
            (vt!(self).CopyAllItems)(self.attrs.as_raw(), raw).ok()
        }
    }
}

// ───────────────────────── Klassenfabrik + DLL-Exporte ─────────────────────────

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, outer: Ref<'_, IUnknown>, riid: *const GUID, ppv: *mut *mut c_void) -> Result<()> {
        if ppv.is_null() || riid.is_null() {
            return Err(err(E_POINTER));
        }
        unsafe {
            *ppv = std::ptr::null_mut();
        }
        if !outer.is_null() {
            return Err(err(CLASS_E_NOAGGREGATION));
        }
        let act = Activate::create()?;
        unsafe { act.query(riid, ppv).ok() }
    }

    fn LockServer(&self, _lock: BOOL) -> Result<()> {
        Ok(())
    }
}

#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(rclsid: *const GUID, riid: *const GUID, ppv: *mut *mut c_void) -> HRESULT {
    if rclsid.is_null() || riid.is_null() || ppv.is_null() {
        return E_POINTER;
    }
    *ppv = std::ptr::null_mut();
    if *rclsid != CLSID_ZENVIEW_CAMERA {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let factory: IClassFactory = Factory.into();
    factory.query(riid, ppv)
}

/// Die DLL bleibt geladen, solange der Frame Server läuft (kein Entladen → keine Threads, die in entladenen Code laufen).
#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}

#[cfg(test)]
mod tests;
