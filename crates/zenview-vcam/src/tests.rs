//! Treibt die Kamera-Quelle genau so an, wie es der Frame Server tut (Klassenfabrik → Activate → Quelle → Stream),
//! nur ohne Windows-11-Kameradienst: prüft Ereignisse, Takt, Bildinhalt, Token und „Kein Signal“.

use super::*;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

fn wait_event(gen: &IMFMediaEventGenerator, timeout: Duration) -> Option<IMFMediaEvent> {
    let t0 = Instant::now();
    loop {
        if let Ok(e) = unsafe { gen.GetEvent(MF_EVENT_FLAG_NO_WAIT) } {
            return Some(e);
        }
        if t0.elapsed() > timeout {
            return None;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn wait_for(gen: &IMFMediaEventGenerator, met: MF_EVENT_TYPE, timeout: Duration) -> Option<IMFMediaEvent> {
    let t0 = Instant::now();
    while t0.elapsed() < timeout {
        let e = wait_event(gen, timeout.saturating_sub(t0.elapsed()))?;
        if unsafe { e.GetType().unwrap_or(0) } == met.0 as u32 {
            return Some(e);
        }
    }
    None
}

/// Der IUnknown-Wert eines Ereignisses (VT_UNKNOWN).
fn event_unknown(e: &IMFMediaEvent) -> IUnknown {
    unsafe {
        let v = e.GetValue().expect("Ereigniswert");
        let inner = &*v.Anonymous.Anonymous;
        let unk: &Option<IUnknown> = &inner.Anonymous.punkVal;
        unk.clone().expect("kein IUnknown im Ereignis")
    }
}

#[test]
fn clsid_matches_registration_string() {
    let g = CLSID_ZENVIEW_CAMERA;
    let s = format!("{{{:?}}}", g).to_uppercase();
    assert_eq!(s, zenview_cam::SOURCE_CLSID.to_uppercase());
}

#[test]
fn source_delivers_paced_frames_from_exchange_file() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_FULL).expect("MFStartup");

        // Austauschdatei mit einfarbigem Testbild
        let dir = std::env::temp_dir().join(format!("zenview-vcam-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(camera::FILE_NAME);
        std::env::set_var("ZENVIEW_VCAM_FILE", &path);
        let map = mapfile::Mapped::open(&path, true, camera::FILE_BYTES).expect("Datei");
        let mut writer = camera::FrameWriter::new(map.ptr());
        let (w, h) = (camera::OUT_W as usize, camera::OUT_H as usize);
        let mut nv = vec![100u8; camera::NV12_BYTES];
        for uv in nv[w * h..].chunks_mut(2) {
            uv[0] = 60;
            uv[1] = 200;
        }
        writer.publish(&nv, now_ms());

        // Wie der Frame Server: Klassenfabrik → IMFActivate → Quelle
        let mut raw = std::ptr::null_mut();
        assert_eq!(DllGetClassObject(&CLSID_ZENVIEW_CAMERA, &IClassFactory::IID, &mut raw), S_OK);
        let factory = IClassFactory::from_raw(raw);
        let act: IMFActivate = factory.CreateInstance(None::<&IUnknown>).expect("CreateInstance");
        let src: IMFMediaSource = act.ActivateObject().expect("ActivateObject");
        let ex: IMFMediaSourceEx = src.cast().expect("IMFMediaSourceEx");
        assert_ne!(src.GetCharacteristics().unwrap() & MFMEDIASOURCE_IS_LIVE.0 as u32, 0);
        let sa = ex.GetStreamAttributes(0).expect("Stream-Attribute");
        assert_eq!(sa.GetUINT32(&MF_DEVICESTREAM_FRAMESERVER_SHARED).unwrap(), 1);
        assert_eq!(sa.GetGUID(&MF_DEVICESTREAM_STREAM_CATEGORY).unwrap(), PINNAME_VIDEO_CAPTURE);
        assert!(ex.GetSourceAttributes().is_ok());

        // Allocator wie vom Frame Server bereitgestellt
        let ctl: IMFSampleAllocatorControl = src.cast().expect("IMFSampleAllocatorControl");
        let (mut input, mut usage) = (9u32, MFSampleAllocatorUsage(0));
        ctl.GetAllocatorUsage(0, &mut input, &mut usage).expect("GetAllocatorUsage");
        assert_eq!((input, usage), (0, MFSampleAllocatorUsage_UsesProvidedAllocator));
        let mut raw = std::ptr::null_mut();
        MFCreateVideoSampleAllocatorEx(&IMFVideoSampleAllocator::IID, &mut raw).expect("Allocator");
        let alloc = IMFVideoSampleAllocator::from_raw(raw);
        ctl.SetDefaultAllocator(0, &alloc).expect("SetDefaultAllocator");

        // Start
        let pd = src.CreatePresentationDescriptor().expect("PD");
        let start = pv_i64(0);
        src.Start(&pd, std::ptr::null(), &start).expect("Start");
        let gen: IMFMediaEventGenerator = src.cast().unwrap();
        let ev = wait_for(&gen, MENewStream, Duration::from_secs(2)).expect("MENewStream");
        let stream: IMFMediaStream = event_unknown(&ev).cast().expect("Stream");
        assert!(wait_for(&gen, MESourceStarted, Duration::from_secs(2)).is_some(), "MESourceStarted");
        let sgen: IMFMediaEventGenerator = stream.cast().unwrap();
        assert!(wait_for(&sgen, MEStreamStarted, Duration::from_secs(2)).is_some(), "MEStreamStarted");

        // Ein Bild mit Token: Inhalt und Token prüfen
        let mut a: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut a, 1).unwrap();
        let token: IUnknown = a.unwrap().cast().unwrap();
        stream.RequestSample(&token).expect("RequestSample");
        let ev = wait_for(&sgen, MEMediaSample, Duration::from_secs(2)).expect("MEMediaSample");
        let sample: IMFSample = event_unknown(&ev).cast().expect("Sample");
        let got: IUnknown = sample.GetUnknown(&MFSampleExtension_Token).expect("Token am Bild");
        assert_eq!(got.as_raw(), token.as_raw(), "gleicher Token");
        assert_eq!(sample.GetSampleDuration().unwrap(), FRAME_DURATION_100NS);
        let check = |sample: &IMFSample, y: u8, u: u8, v: u8| {
            let b2: IMF2DBuffer2 = sample.GetBufferByIndex(0).unwrap().cast().unwrap();
            let (mut s0, mut pitch, mut st, mut len) = (std::ptr::null_mut(), 0i32, std::ptr::null_mut(), 0u32);
            b2.Lock2DSize(MF2DBuffer_LockFlags_Read, &mut s0, &mut pitch, &mut st, &mut len).unwrap();
            let p = pitch as usize;
            let (y0, y_last) = (*s0, *s0.add((h - 1) * p + w - 1));
            let (u0, v0) = (*s0.add(p * h), *s0.add(p * h + 1));
            let (u_last, v_last) = (*s0.add(p * h + (h / 2 - 1) * p + w - 2), *s0.add(p * h + (h / 2 - 1) * p + w - 1));
            b2.Unlock2D().unwrap();
            assert_eq!((y0, y_last, u0, v0, u_last, v_last), (y, y, u, v, u, v), "Bildinhalt (Y,U,V)");
        };
        check(&sample, 100, 60, 200);

        // Takt: 10 weitere Bilder dürfen nicht schneller als ~30 fps kommen (nicht sofort alle)
        let t0 = Instant::now();
        for _ in 0..10 {
            stream.RequestSample(None::<&IUnknown>).unwrap();
        }
        for _ in 0..10 {
            assert!(wait_for(&sgen, MEMediaSample, Duration::from_secs(3)).is_some(), "Bild fehlt");
        }
        let took = t0.elapsed();
        println!("10 Bilder in {took:?}");
        assert!(took >= Duration::from_millis(200), "Takt zu schnell: {took:?}");
        assert!(took < Duration::from_millis(1500), "Takt zu langsam: {took:?}");

        // Übertragung beendet → „Kein Signal“
        writer.deactivate();
        stream.RequestSample(None::<&IUnknown>).unwrap();
        let ev = wait_for(&sgen, MEMediaSample, Duration::from_secs(2)).expect("Leerbild");
        let sample: IMFSample = event_unknown(&ev).cast().unwrap();
        let mut idle = vec![0u8; camera::NV12_BYTES];
        camera::fill_idle(&mut idle);
        check(&sample, idle[0], idle[w * h], idle[w * h + 1]);

        // Stop / Shutdown
        src.Stop().expect("Stop");
        assert!(wait_for(&sgen, MEStreamStopped, Duration::from_secs(2)).is_some(), "MEStreamStopped");
        assert!(wait_for(&gen, MESourceStopped, Duration::from_secs(2)).is_some(), "MESourceStopped");
        assert!(src.Pause().is_err());
        src.Shutdown().expect("Shutdown");
        assert!(src.CreatePresentationDescriptor().is_err());
        drop(map);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
