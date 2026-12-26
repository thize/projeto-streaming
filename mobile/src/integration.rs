use super::*;
use std::cell::Cell;

#[tokio::test]
async fn desktop_input_opus_text_and_shutdown() -> Result<()> {
    check("127.0.0.1:0", true, false).await
}
#[tokio::test]
async fn ipv6_input_opus_text_and_shutdown() -> Result<()> {
    check("[::1]:0", true, false).await
}
#[tokio::test]
async fn denied_catalog_does_not_send_commands() -> Result<()> {
    check("127.0.0.1:0", false, false).await
}

#[test]
fn catalog_abi_indices() {
    // SAFETY: this test owns the newly allocated Session until the queue is checked.
    let mut session = unsafe { Box::from_raw(stream_new()) };
    let mut outgoing = session.outgoing.lock().unwrap().take().unwrap();
    for i in 0..=u8::MAX {
        // SAFETY: neither call retains the pointer.
        unsafe {
            assert_eq!(stream_launch(&mut *session, i), i32::from(i < 24));
            assert_eq!(stream_close_app(&mut *session, i), i32::from(i < 24));
        }
        if i < 24 {
            assert_eq!(outgoing.try_recv().unwrap(), (16, vec![i]));
            assert_eq!(outgoing.try_recv().unwrap(), (16, vec![i + 32]));
        }
        assert!(outgoing.is_empty());
    }
}

#[tokio::test]
async fn revoke_queued_sensors_but_preserve_text_and_input() -> Result<()> {
    check("127.0.0.1:0", false, true).await
}

#[test]
fn capture_revocation_is_independent_and_session_local() {
    // SAFETY: All pointers refer to local values that outlive each synchronous call.
    unsafe {
        let owned = Box::from_raw(stream_new());
        let ptr = std::ptr::from_ref(&*owned).cast_mut();
        let pixels = [42; 57600];
        let samples = [1; 240];
        stream_revoke_capture(ptr, 1);
        stream_voice(ptr, samples.as_ptr());
        assert_eq!(owned.voice.capacity(), 12);
        assert_eq!(stream_preview(ptr, pixels.as_ptr(), 57600), 1);
        stream_revoke_capture(ptr, 2);
        assert_eq!(stream_preview(ptr, pixels.as_ptr(), 57600), 0);
        assert!(!owned.control.allowed(MICROPHONE));
        let fresh = Box::from_raw(stream_new());
        let next = std::ptr::from_ref(&*fresh).cast_mut();
        stream_revoke_capture(next, 2);
        stream_voice(next, samples.as_ptr());
        assert_eq!(fresh.voice.capacity(), 11);
        assert_eq!(stream_preview(next, pixels.as_ptr(), 57600), 0);
    }
}

async fn check(bind: &str, library: bool, revoke: bool) -> Result<()> {
    const LIST: &[u8] = br#"["Demo"]"#;
    const OPENED: &[u8] = br#"{"v":1,"running":[0],"owned":[0],"result":"opened","index":0}"#;
    let id = rcgen::generate_simple_self_signed(vec!["stream.local".into()])?;
    let cert = id.cert.der().clone();
    let token = format!("{}.{}", B64.encode(&cert), B64.encode([42; 32]));
    let server = Endpoint::server(
        quinn::ServerConfig::with_single_cert(
            vec![cert],
            rustls::pki_types::PrivatePkcs8KeyDer::from(id.key_pair.serialize_der()).into(),
        )?,
        bind.parse()?,
    )?;
    let addr = server.local_addr()?.to_string();
    let (keys, rx) = input::channel();
    let (mic, voice) = mpsc::channel(4);
    // SAFETY: the test owns the session and keeps its sender alive throughout run.
    let mut session = unsafe { Box::from_raw(stream_new()) };
    let outgoing = session.outgoing.lock().unwrap().take().unwrap();
    let mut down = [0; 24];
    down[4] = 10;
    down[5] = 1;
    down[14] = 1;
    assert!(keys.push(down).is_ok());
    down[5] = 0;
    assert!(keys.push(down).is_ok());
    mic.send([0; 240]).await?;
    session.text.send((1, b"hello".to_vec())).await?;
    if !revoke {
        // SAFETY: both calls borrow the live session synchronously.
        unsafe {
            assert_eq!(stream_launch(&mut *session, 0), 1);
            assert_eq!(stream_close_app(&mut *session, 0), 1);
        }
    }
    session.text.send((2, vec![42; 57600])).await?;
    if revoke {
        session.text.send((1, b"next".to_vec())).await?;
    }
    let ptr = std::ptr::from_ref(&*session).cast_mut();
    let received = Cell::new(0);
    let emit = |kind: i32, data: &[u8]| {
        match kind {
            4 => {
                assert_eq!(data, b"Desktop");
                if revoke {
                    // SAFETY: run borrows the same live session until the callback returns.
                    unsafe {
                        stream_revoke_capture(ptr, 3);
                    }
                }
            }
            6 => {
                assert_eq!(data.len(), 960);
                received.set(received.get() | 1)
            }
            14 => {
                assert_eq!(data, b"world");
                received.set(received.get() | 2)
            }
            18 => {
                assert!(library);
                let state = received.get();
                match state & 12 {
                    0 => {
                        assert_eq!(data, LIST);
                        received.set(state | 4);
                    }
                    4 => {
                        assert_eq!(data, OPENED);
                        received.set(state | 8);
                    }
                    _ => panic!("duplicate catalog event"),
                }
            }
            19 => {
                assert_eq!(data, if library { &b"on"[..] } else { &b"off"[..] });
                received.set(received.get() | 16);
            }
            11 | 13 | 17 => assert_eq!(data, b"on"),
            _ => {}
        }
        matches!(kind, 10 | 12 | 15 | 16)
    };
    let host = async {
        let c = server.accept().await.unwrap().await?;
        let (mut ctrl, mut auth) = c.accept_bi().await?;
        let mut hello = [0; 52];
        auth.read_exact(&mut hello).await?;
        assert_eq!(&hello[..4], b"CP2H");
        assert_eq!(&hello[4..36], &[42; 32]);
        ctrl.write_all(b"DTP1RTS1\x01").await?;
        let mut request = [0; 2];
        auth.read_exact(&mut request).await?;
        assert_eq!(request, [3, 27]);
        ctrl.write_all(&[if library { 27 } else { 11 }]).await?;
        let mut ordered = c.accept_uni().await?;
        ordered.read_exact(&mut [0; 24]).await?;
        let mut video = c.open_uni().await?;
        let mut p = [0; 188];
        p[..8].copy_from_slice(&[71, 65, 0, 16, 0, 0, 1, 224]);
        video.write_all(&p).await?;
        let (mut tx, mut rx) = c.accept_bi().await?;
        let mut msg = [0; 12];
        rx.read_exact(&mut msg).await?;
        assert_eq!(&msg, b"EXT1\x01\x00\x05hello");
        tx.write_all(b"\x01\x00\x05world").await?;
        if library {
            let mut frames = Vec::new();
            for json in [LIST, OPENED] {
                frames.push(16);
                frames.extend_from_slice(&(json.len() as u16).to_be_bytes());
                frames.extend_from_slice(json);
            }
            tx.write_all(&frames).await?;
            let mut commands = [0; 8];
            rx.read_exact(&mut commands).await?;
            assert_eq!(commands, [16, 0, 1, 0, 16, 0, 1, 32]);
        }
        // The camera frame must immediately follow the text when access is denied.
        let mut header = [0; 3];
        rx.read_exact(&mut header).await?;
        if revoke {
            assert_eq!(header, [1, 0, 4]);
            let mut next = [0; 4];
            rx.read_exact(&mut next).await?;
            assert_eq!(&next, b"next");
        } else {
            assert_eq!(header, [2, 225, 0]);
            let mut frame = vec![0; 57600];
            rx.read_exact(&mut frame).await?;
            assert!(frame.iter().all(|b| *b == 42));
        }
        let mut buf = vec![0; 1100];
        buf[4] = 2;
        let n = opus::Encoder::new(48000, opus::Channels::Stereo, opus::Application::LowDelay)?
            .encode(&[0; 480], &mut buf[5..])?;
        buf.truncate(5 + n);
        c.send_datagram(buf.into())?;
        if revoke {
            assert!(
                timeout(Duration::from_millis(150), microphone(&c))
                    .await
                    .is_err()
            );
        } else {
            let voice = microphone(&c).await?;
            let mut pcm = [0; 240];
            assert_eq!(
                opus::Decoder::new(48000, opus::Channels::Mono)?.decode(
                    &voice[5..],
                    &mut pcm,
                    false
                )?,
                240
            );
        }
        // The second pointer packet changes only a key, so it travels by datagram alone.
        let mut reports = [0; 96];
        ordered.read_exact(&mut reports).await?;
        assert_eq!(&reports[4..7], &[16, 1, 17]);
        assert_eq!(&reports[76..79], &[16, 0, 17]);
        while received.get() != if library { 31 } else { 19 } {
            tokio::task::yield_now().await
        }
        video.finish()?;
        ctrl.write_all(&1u32.to_be_bytes()).await?;
        assert_eq!(auth.read_to_end(1).await?, [1]);
        Ok::<_, anyhow::Error>(())
    };
    timeout(WAIT, async {
        tokio::try_join!(
            host,
            run(&addr, &token, rx, voice, outgoing, &session.control, &emit)
        )
    })
    .await??;
    Ok(())
}

#[tokio::test]
async fn cancel_notifies_host_before_runtime_exits() -> Result<()> {
    let id = rcgen::generate_simple_self_signed(vec!["stream.local".into()])?;
    let cert = id.cert.der().clone();
    let token = format!("{}.{}", B64.encode(&cert), B64.encode([37; 32]));
    let server = Endpoint::server(
        quinn::ServerConfig::with_single_cert(
            vec![cert],
            rustls::pki_types::PrivatePkcs8KeyDer::from(id.key_pair.serialize_der()).into(),
        )?,
        "127.0.0.1:0".parse()?,
    )?;
    let addr = server.local_addr()?.to_string();
    let stop = Control::default();
    let host = async {
        let c = server.accept().await.unwrap().await?;
        let (_ctrl, mut auth) = c.accept_bi().await?;
        let mut hello = [0; 52];
        auth.read_exact(&mut hello).await?;
        assert_eq!(&hello[4..36], &[37; 32]);
        // The client is waiting for a server reply. Leaving must interrupt that wait.
        stop.stop.notify_one();
        let reason = timeout(Duration::from_secs(1), c.closed()).await?;
        assert!(
            matches!(reason,quinn::ConnectionError::ApplicationClosed(ref close)
            if close.error_code == 0u32.into() && close.reason.as_ref() == b"viewer left")
        );
        Ok::<_, anyhow::Error>(())
    };
    let client = run(
        &addr,
        &token,
        input::channel().1,
        mpsc::channel(1).1,
        mpsc::channel(1).1,
        &stop,
        &|_, _| false,
    );
    timeout(WAIT, async { tokio::try_join!(host, client) }).await??;
    Ok(())
}

#[test]
fn gamepad_encoding_and_slot_validation() {
    // SAFETY: this test owns the newly allocated Session until dropped.
    let session = unsafe { Box::from_raw(stream_new()) };
    let mut rx = session.rx.lock().unwrap().take().unwrap();
    let ptr = std::ptr::from_ref(&*session).cast_mut();
    // SAFETY: synchronous calls with a live session pointer (or explicit null check).
    unsafe {
        assert_eq!(
            stream_gamepad(std::ptr::null_mut(), 0, 1, 0, 0, 0, 0, 0, 0, 0),
            0
        );
        for invalid in 4..=u8::MAX {
            assert_eq!(stream_gamepad(ptr, invalid, 1, 1, 2, 3, 4, 5, 6, 7), 0);
        }
        assert!(rx.is_empty());
        for slot in 0..4 {
            assert_eq!(
                stream_gamepad(ptr, slot, 1, 0x1234, 45, 67, -32768, 99, -345, 32767),
                1
            );
            let p = rx.try_recv().unwrap();
            assert_eq!(p[4], 7);
            assert_eq!(p[5], slot);
            assert_eq!(p[6], 1);
            assert_eq!(&p[7..9], &0x1234u16.to_be_bytes());
            assert_eq!(p[9], 45);
            assert_eq!(p[10], 67);
            assert_eq!(&p[11..13], &(-32768i16).to_be_bytes());
            assert_eq!(&p[13..15], &99i16.to_be_bytes());
            assert_eq!(&p[15..17], &(-345i16).to_be_bytes());
            assert_eq!(&p[17..19], &32767i16.to_be_bytes());
            // Unplugging carries nothing else.
            assert_eq!(
                stream_gamepad(ptr, slot, 0, 0x1234, 45, 67, -32768, 99, -345, 32767),
                1
            );
            let p = rx.try_recv().unwrap();
            assert_eq!(&p[4..7], &[7, slot, 0]);
            assert_eq!(&p[7..], &[0; 17]);
        }
        // Button changes are edges, so they pile up until the queue is full.
        for i in 0..128 {
            assert_eq!(stream_gamepad(ptr, 0, 1, i % 2, 0, 0, 0, 0, 0, 0), 1);
        }
        assert_eq!(stream_gamepad(ptr, 0, 1, 0, 0, 0, 0, 0, 0, 0), 0);
        drop(rx);
        assert_eq!(stream_gamepad(ptr, 0, 1, 0, 0, 0, 0, 0, 0, 0), 0);
    }
}

#[test]
fn scancode_validation_and_encoding() {
    // SAFETY: this test owns the newly allocated Session until dropped.
    let session = unsafe { Box::from_raw(stream_new()) };
    let mut rx = session.rx.lock().unwrap().take().unwrap();
    let ptr = std::ptr::from_ref(&*session).cast_mut();
    // SAFETY: synchronous calls with a live session pointer (or explicit null check).
    unsafe {
        assert_eq!(stream_key_scancode(std::ptr::null_mut(), 17, 0, 1), 0);
        for invalid in [0u16, 0x7F, 0x80, 0x100, u16::MAX] {
            assert_eq!(stream_key_scancode(ptr, invalid, 0, 1), 0);
        }
        assert!(rx.is_empty());
        assert_eq!(stream_key_scancode(ptr, 17, 0, 1), 1);
        assert_eq!(&rx.try_recv().unwrap()[4..7], &[16, 1, 17]);
        assert_eq!(stream_key_scancode(ptr, 0x5b, 1, 0), 1);
        assert_eq!(&rx.try_recv().unwrap()[4..7], &[16, 0, 0xdb]);
        assert_eq!(stream_key_scancode(ptr, 0x70, 0, 2), 1);
        assert_eq!(&rx.try_recv().unwrap()[4..7], &[16, 1, 0x70]);
        // ABNT2 slash and keypad dot.
        for scan in [0x73, 0x7E] {
            assert_eq!(stream_key_scancode(ptr, scan, 0, 1), 1);
            assert_eq!(&rx.try_recv().unwrap()[4..7], &[16, 1, scan as u8]);
        }
        drop(rx);
        assert_eq!(stream_key_scancode(ptr, 17, 0, 1), 0);
    }
}

#[test]
fn virtual_camera_bounds_consent_and_revocation() {
    // SAFETY: this test owns the newly allocated Session until dropped.
    let session = unsafe { Box::from_raw(stream_new()) };
    let mut outgoing = session.outgoing.lock().unwrap().take().unwrap();
    let ptr = std::ptr::from_ref(&*session).cast_mut();
    let small = [0xFF, 0xD8, 0xFF, 0xE0];
    let bad_header = [0x00, 0xD8, 0xFF, 0xE0];
    let mut max_jpeg = vec![0u8; 65535];
    max_jpeg[0] = 0xFF;
    max_jpeg[1] = 0xD8;
    let mut too_big = vec![0u8; 65536];
    too_big[0] = 0xFF;
    too_big[1] = 0xD8;
    // SAFETY: all slices and pointers outlive each synchronous call.
    unsafe {
        assert_eq!(
            stream_camera_virtual(std::ptr::null_mut(), small.as_ptr(), 4),
            0
        );
        assert_eq!(stream_camera_virtual(ptr, std::ptr::null(), 4), 0);
        assert_eq!(stream_camera_virtual(ptr, small.as_ptr(), 3), 0);
        assert_eq!(stream_camera_virtual(ptr, small.as_ptr(), 0), 0);
        assert_eq!(stream_camera_virtual(ptr, small.as_ptr(), -1), 0);
        assert_eq!(stream_camera_virtual(ptr, too_big.as_ptr(), 65536), 0);
        assert_eq!(stream_camera_virtual(ptr, bad_header.as_ptr(), 4), 0);
        assert!(outgoing.is_empty());

        assert_eq!(stream_camera_virtual(ptr, small.as_ptr(), 4), 1);
        assert_eq!(outgoing.try_recv().unwrap(), (8, small.to_vec()));
        assert_eq!(stream_camera_virtual(ptr, max_jpeg.as_ptr(), 65535), 1);
        let (kind, frame) = outgoing.try_recv().unwrap();
        assert_eq!(kind, 8);
        assert_eq!(frame.len(), 65535);

        stream_revoke_capture(ptr, MICROPHONE);
        assert_eq!(stream_camera_virtual(ptr, small.as_ptr(), 4), 1);
        assert_eq!(outgoing.try_recv().unwrap(), (8, small.to_vec()));

        stream_revoke_capture(ptr, CAMERA);
        assert_eq!(stream_camera_virtual(ptr, small.as_ptr(), 4), 0);
        assert!(outgoing.is_empty());
    }
}

#[tokio::test]
async fn gamepad_rumble_scancode_and_virtual_camera_revocation() -> Result<()> {
    let id = rcgen::generate_simple_self_signed(vec!["stream.local".into()])?;
    let cert = id.cert.der().clone();
    let token = format!("{}.{}", B64.encode(&cert), B64.encode([55; 32]));
    let server = Endpoint::server(
        quinn::ServerConfig::with_single_cert(
            vec![cert],
            rustls::pki_types::PrivatePkcs8KeyDer::from(id.key_pair.serialize_der()).into(),
        )?,
        "127.0.0.1:0".parse()?,
    )?;
    let addr = server.local_addr()?.to_string();
    // SAFETY: the test owns the session until run completes.
    let session = unsafe { Box::from_raw(stream_new()) };
    let rx = session.rx.lock().unwrap().take().unwrap();
    let voice = session.capture.lock().unwrap().take().unwrap();
    let outgoing = session.outgoing.lock().unwrap().take().unwrap();
    let ptr = std::ptr::from_ref(&*session).cast_mut();
    let jpeg = [0xFF, 0xD8, 0xFF, 0xE0];
    // SAFETY: session stays alive through the synchronous FFI calls and run().
    unsafe {
        assert_eq!(
            stream_gamepad(ptr, 2, 1, 0x1000, 123, 45, -32768, 99, -345, 32767),
            1
        );
        assert_eq!(stream_key_scancode(ptr, 0x5b, 1, 1), 1);
        assert_eq!(stream_key_scancode(ptr, 0x5b, 1, 0), 1);
        assert_eq!(stream_scroll(ptr, 0, 0), 0);
        assert_eq!(stream_scroll(ptr, -120, i16::MAX), 1);
        assert_eq!(stream_camera_virtual(ptr, jpeg.as_ptr(), 4), 1);
    }
    session.text.send((1, b"after".to_vec())).await?;
    let rumble_seen = Cell::new(false);
    let emit = |kind: i32, data: &[u8]| {
        match kind {
            4 => {
                assert_eq!(data, b"Desktop");
                // Revoke camera before exchange() drains the queued virtual camera frame.
                // SAFETY: run borrows the live session during this callback.
                unsafe {
                    stream_revoke_capture(ptr, CAMERA);
                }
            }
            25 => {
                assert_eq!(data, &[2, 121, 88]);
                rumble_seen.set(true);
            }
            _ => {}
        }
        matches!(kind, 12 | 15)
    };
    let host = async {
        let c = server.accept().await.unwrap().await?;
        let (mut ctrl, mut auth) = c.accept_bi().await?;
        let mut hello = [0; 52];
        auth.read_exact(&mut hello).await?;
        ctrl.write_all(b"DTP1RTS1").await?;
        let mut request = [0; 2];
        auth.read_exact(&mut request).await?;
        assert_eq!(request, [3, 11]);
        ctrl.write_all(&[11]).await?;
        let mut ordered = c.accept_uni().await?;
        ordered.read_exact(&mut [0; 24]).await?;
        let mut video = c.open_uni().await?;
        let mut p = [0; 188];
        p[..8].copy_from_slice(&[71, 65, 0, 16, 0, 0, 1, 224]);
        video.write_all(&p).await?;

        // Queued virtual camera frame (kind 8) must be discarded after CAMERA revocation;
        // the text frame queued behind it must arrive first on EXT1.
        let (_tx, mut ext_rx) = c.accept_bi().await?;
        let mut ext_msg = [0; 12];
        ext_rx.read_exact(&mut ext_msg).await?;
        assert_eq!(&ext_msg, b"EXT1\x01\x00\x05after");

        let pad = c.read_datagram().await?;
        assert_eq!(pad.len(), 19);
        assert_eq!(pad[4..7], [7, 2, 1]);
        assert_eq!(&pad[7..9], &0x1000u16.to_be_bytes());
        assert_eq!(&pad[9..11], &[123, 45]);
        assert_eq!(&pad[11..13], &(-32768i16).to_be_bytes());
        assert_eq!(&pad[13..15], &99i16.to_be_bytes());
        assert_eq!(&pad[15..17], &(-345i16).to_be_bytes());
        assert_eq!(&pad[17..19], &32767i16.to_be_bytes());
        // The phone reported it once. The session repeats it while it is held.
        let repeated = c.read_datagram().await?;
        assert_eq!(repeated[4..], pad[4..]);
        assert!(repeated[..4] > pad[..4]);

        let mut scan_pkts = [0; 48];
        ordered.read_exact(&mut scan_pkts).await?;
        assert_eq!(&scan_pkts[4..7], &[16, 1, 0xdb]);
        assert_eq!(&scan_pkts[28..31], &[16, 0, 0xdb]);

        // The wheel comes right after a snapshot of the pointer that neither moves nor presses it.
        let mut wheel = [0; 48];
        ordered.read_exact(&mut wheel).await?;
        assert_eq!(wheel[4..19], [10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0]);
        assert_eq!(wheel[28], 17);
        assert_eq!(wheel[29..31], (-120i16).to_be_bytes());
        assert_eq!(wheel[31..33], 2400i16.to_be_bytes());
        assert!(wheel[24..28] > wheel[..4]);

        c.send_datagram(vec![0, 0, 0, 0, 8, 2, 121, 88].into())?;
        while !rumble_seen.get() {
            tokio::task::yield_now().await;
        }
        video.finish()?;
        ctrl.write_all(&1u32.to_be_bytes()).await?;
        assert_eq!(auth.read_to_end(1).await?, [1]);
        Ok::<_, anyhow::Error>(())
    };
    timeout(WAIT, async {
        tokio::try_join!(
            host,
            run(&addr, &token, rx, voice, outgoing, &session.control, &emit)
        )
    })
    .await??;
    Ok(())
}

#[tokio::test]
async fn virtual_camera_delivery_over_ext1() -> Result<()> {
    let id = rcgen::generate_simple_self_signed(vec!["stream.local".into()])?;
    let cert = id.cert.der().clone();
    let token = format!("{}.{}", B64.encode(&cert), B64.encode([66; 32]));
    let server = Endpoint::server(
        quinn::ServerConfig::with_single_cert(
            vec![cert],
            rustls::pki_types::PrivatePkcs8KeyDer::from(id.key_pair.serialize_der()).into(),
        )?,
        "127.0.0.1:0".parse()?,
    )?;
    let addr = server.local_addr()?.to_string();
    // SAFETY: the test owns the session until run completes.
    let session = unsafe { Box::from_raw(stream_new()) };
    let rx = session.rx.lock().unwrap().take().unwrap();
    let voice = session.capture.lock().unwrap().take().unwrap();
    let outgoing = session.outgoing.lock().unwrap().take().unwrap();
    let ptr = std::ptr::from_ref(&*session).cast_mut();
    let jpeg = [0xFF, 0xD8, 0xFF, 0xE0];
    // SAFETY: session stays alive through the synchronous FFI call and run().
    unsafe {
        assert_eq!(stream_camera_virtual(ptr, jpeg.as_ptr(), 4), 1);
    }
    let emit = |kind: i32, _: &[u8]| kind == 15;
    let host = async {
        let c = server.accept().await.unwrap().await?;
        let (mut ctrl, mut auth) = c.accept_bi().await?;
        let mut hello = [0; 52];
        auth.read_exact(&mut hello).await?;
        ctrl.write_all(b"RTS1").await?;
        let mut request = [0; 2];
        auth.read_exact(&mut request).await?;
        assert_eq!(request, [3, 10]);
        ctrl.write_all(&[8]).await?;
        let mut video = c.open_uni().await?;
        let mut p = [0; 188];
        p[..8].copy_from_slice(&[71, 65, 0, 16, 0, 0, 1, 224]);
        video.write_all(&p).await?;

        let (_tx, mut ext_rx) = c.accept_bi().await?;
        let mut ext_msg = [0; 11];
        ext_rx.read_exact(&mut ext_msg).await?;
        assert_eq!(&ext_msg, b"EXT1\x08\x00\x04\xFF\xD8\xFF\xE0");

        video.finish()?;
        ctrl.write_all(&1u32.to_be_bytes()).await?;
        assert_eq!(auth.read_to_end(1).await?, [1]);
        Ok::<_, anyhow::Error>(())
    };
    timeout(WAIT, async {
        tokio::try_join!(
            host,
            run(&addr, &token, rx, voice, outgoing, &session.control, &emit)
        )
    })
    .await??;
    Ok(())
}

#[tokio::test]
async fn full_input_queue_releases_everything_and_reports_why() -> Result<()> {
    let id = rcgen::generate_simple_self_signed(vec!["stream.local".into()])?;
    let cert = id.cert.der().clone();
    let token = format!("{}.{}", B64.encode(&cert), B64.encode([77; 32]));
    let server = Endpoint::server(
        quinn::ServerConfig::with_single_cert(
            vec![cert],
            rustls::pki_types::PrivatePkcs8KeyDer::from(id.key_pair.serialize_der()).into(),
        )?,
        "127.0.0.1:0".parse()?,
    )?;
    let addr = server.local_addr()?.to_string();
    // SAFETY: the test owns the session until run completes.
    let session = unsafe { Box::from_raw(stream_new()) };
    let rx = session.rx.lock().unwrap().take().unwrap();
    let voice = session.capture.lock().unwrap().take().unwrap();
    let outgoing = session.outgoing.lock().unwrap().take().unwrap();
    let ptr = std::ptr::from_ref(&*session).cast_mut();
    let emit = |kind: i32, _: &[u8]| {
        if kind == 4 {
            // Fill the queue while the session cannot drain it.
            // SAFETY: run borrows the live session during this callback.
            unsafe { while stream_key_scancode(ptr, 30, 0, 1) == 1 {} }
        }
        false
    };
    let host = async {
        let c = server.accept().await.unwrap().await?;
        let (mut ctrl, mut auth) = c.accept_bi().await?;
        let mut hello = [0; 52];
        auth.read_exact(&mut hello).await?;
        ctrl.write_all(b"DTP1RTS1").await?;
        let mut ordered = c.accept_uni().await?;
        ordered.read_exact(&mut [0; 24]).await?;
        let mut video = c.open_uni().await?;
        let mut p = [0; 188];
        p[..8].copy_from_slice(&[71, 65, 0, 16, 0, 0, 1, 224]);
        video.write_all(&p).await?;
        let mut release = [0; 24];
        ordered.read_exact(&mut release).await?;
        assert_eq!(&release[4..6], &[16, 2]);
        c.closed().await;
        Ok::<_, anyhow::Error>(())
    };
    let client = async {
        let error = run(&addr, &token, rx, voice, outgoing, &session.control, &emit)
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), OVERFLOW);
        Ok::<_, anyhow::Error>(())
    };
    timeout(WAIT, async { tokio::try_join!(host, client) }).await??;
    Ok(())
}

#[tokio::test]
async fn held_keys_are_repeated_until_focus_is_lost() -> Result<()> {
    let id = rcgen::generate_simple_self_signed(vec!["stream.local".into()])?;
    let cert = id.cert.der().clone();
    let token = format!("{}.{}", B64.encode(&cert), B64.encode([88; 32]));
    let server = Endpoint::server(
        quinn::ServerConfig::with_single_cert(
            vec![cert],
            rustls::pki_types::PrivatePkcs8KeyDer::from(id.key_pair.serialize_der()).into(),
        )?,
        "127.0.0.1:0".parse()?,
    )?;
    let addr = server.local_addr()?.to_string();
    // SAFETY: the test owns the session until run completes.
    let session = unsafe { Box::from_raw(stream_new()) };
    let rx = session.rx.lock().unwrap().take().unwrap();
    let voice = session.capture.lock().unwrap().take().unwrap();
    let outgoing = session.outgoing.lock().unwrap().take().unwrap();
    let ptr = std::ptr::from_ref(&*session).cast_mut();
    let emit = |_: i32, _: &[u8]| false;
    let host = async {
        let c = server.accept().await.unwrap().await?;
        let (mut ctrl, mut auth) = c.accept_bi().await?;
        let mut hello = [0; 52];
        auth.read_exact(&mut hello).await?;
        ctrl.write_all(b"DTP1RTS1").await?;
        let mut request = [0; 1];
        auth.read_exact(&mut request).await?;
        let mut ordered = c.accept_uni().await?;
        ordered.read_exact(&mut [0; 24]).await?;
        let mut video = c.open_uni().await?;
        let mut p = [0; 188];
        p[..8].copy_from_slice(&[71, 65, 0, 16, 0, 0, 1, 224]);
        video.write_all(&p).await?;
        let mut packet = [0; 24];
        // Nothing held: nothing is repeated.
        // SAFETY: the session outlives this future.
        unsafe { stream_input_alive(ptr, 1) };
        assert!(
            timeout(Duration::from_millis(400), ordered.read_exact(&mut packet))
                .await
                .is_err()
        );
        // SAFETY: same live session.
        unsafe { assert_eq!(stream_key_scancode(ptr, 0x2a, 0, 1), 1) };
        ordered.read_exact(&mut packet).await?;
        assert_eq!(&packet[4..7], &[16, 1, 0x2a]);
        for _ in 0..5 {
            // SAFETY: same live session; this is the interface heartbeat.
            unsafe { stream_input_alive(ptr, 1) };
            timeout(Duration::from_millis(400), ordered.read_exact(&mut packet)).await??;
            assert_eq!(&packet[4..6], &[16, 3]);
        }
        let datagram = c.read_datagram().await?;
        assert_eq!((datagram.len(), &datagram[4..6]), (24, &[16, 3][..]));
        // SAFETY: same live session.
        unsafe { stream_input_alive(ptr, 0) };
        loop {
            ordered.read_exact(&mut packet).await?;
            if packet[5] != 3 {
                break;
            }
        }
        assert_eq!(&packet[4..6], &[16, 2]);
        assert!(
            timeout(Duration::from_millis(400), ordered.read_exact(&mut packet))
                .await
                .is_err()
        );
        video.finish()?;
        ctrl.write_all(&1u32.to_be_bytes()).await?;
        assert_eq!(auth.read_to_end(1).await?, [1]);
        Ok::<_, anyhow::Error>(())
    };
    timeout(WAIT, async {
        tokio::try_join!(
            host,
            run(&addr, &token, rx, voice, outgoing, &session.control, &emit)
        )
    })
    .await??;
    Ok(())
}

/// The next client datagram with `length` bytes. Reports and requests share the channel.
async fn datagram(c: &Connection, length: usize) -> Result<Vec<u8>> {
    loop {
        let d = c.read_datagram().await?;
        if d.len() == length {
            return Ok(d.to_vec());
        }
    }
}

/// The next microphone datagram. Pointer packets share the channel.
async fn microphone(c: &Connection) -> Result<Vec<u8>> {
    loop {
        let d = c.read_datagram().await?;
        if d[4] == 3 {
            return Ok(d.to_vec());
        }
    }
}

/// What the host says before the video, and what the app shows for it.
async fn answer(words: &'static [u8]) -> Result<Option<String>> {
    let id = rcgen::generate_simple_self_signed(vec!["stream.local".into()])?;
    let cert = id.cert.der().clone();
    let token = format!("{}.{}", B64.encode(&cert), B64.encode([12; 32]));
    let server = Endpoint::server(
        quinn::ServerConfig::with_single_cert(
            vec![cert],
            rustls::pki_types::PrivatePkcs8KeyDer::from(id.key_pair.serialize_der()).into(),
        )?,
        "127.0.0.1:0".parse()?,
    )?;
    let addr = server.local_addr()?.to_string();
    // SAFETY: the test owns the session until run completes.
    let session = unsafe { Box::from_raw(stream_new()) };
    let rx = session.rx.lock().unwrap().take().unwrap();
    let voice = session.capture.lock().unwrap().take().unwrap();
    let outgoing = session.outgoing.lock().unwrap().take().unwrap();
    let role = std::cell::RefCell::new(None);
    let emit = |kind: i32, data: &[u8]| {
        if kind == 4 {
            *role.borrow_mut() = Some(String::from_utf8_lossy(data).into_owned());
            session.control.stop.notify_one();
        }
        false
    };
    let host = async {
        let c = server.accept().await.unwrap().await?;
        let (mut ctrl, mut auth) = c.accept_bi().await?;
        auth.read_exact(&mut [0; 52]).await?;
        ctrl.write_all(words).await?;
        c.closed().await;
        Ok::<_, anyhow::Error>(())
    };
    let (_, result) = timeout(WAIT, async {
        tokio::join!(
            host,
            run(&addr, &token, rx, voice, outgoing, &session.control, &emit)
        )
    })
    .await?;
    let role = role.borrow().clone();
    if role.is_none() {
        result?;
    }
    Ok(role)
}

#[tokio::test]
async fn a_mac_without_permission_shows_its_screen_and_a_busy_one_says_so() -> Result<()> {
    assert_eq!(answer(b"VNW1RFD1").await?.as_deref(), Some("Observador"));
    let busy = answer(b"BSY0").await.unwrap_err().to_string();
    assert!(busy.contains("outro aparelho"), "{busy}");
    let away = answer(b"VNW1DSP0").await.unwrap_err().to_string();
    assert!(away.contains("monitor"), "{away}");
    Ok(())
}

#[tokio::test]
async fn lost_pointer_packets_are_made_up_for() -> Result<()> {
    let id = rcgen::generate_simple_self_signed(vec!["stream.local".into()])?;
    let cert = id.cert.der().clone();
    let token = format!("{}.{}", B64.encode(&cert), B64.encode([11; 32]));
    let server = Endpoint::server(
        quinn::ServerConfig::with_single_cert(
            vec![cert],
            rustls::pki_types::PrivatePkcs8KeyDer::from(id.key_pair.serialize_der()).into(),
        )?,
        "127.0.0.1:0".parse()?,
    )?;
    let addr = server.local_addr()?.to_string();
    // SAFETY: the test owns the session until run completes.
    let session = unsafe { Box::from_raw(stream_new()) };
    let rx = session.rx.lock().unwrap().take().unwrap();
    let voice = session.capture.lock().unwrap().take().unwrap();
    let outgoing = session.outgoing.lock().unwrap().take().unwrap();
    let ptr = std::ptr::from_ref(&*session).cast_mut();
    let emit = |_: i32, _: &[u8]| false;
    // SAFETY: the session outlives every call.
    let point = |x: i32, buttons: u8| unsafe { stream_input(ptr, x, 0, buttons, 0, 0) };
    let host = async {
        let c = server.accept().await.unwrap().await?;
        let (mut ctrl, mut auth) = c.accept_bi().await?;
        let mut hello = [0; 52];
        auth.read_exact(&mut hello).await?;
        ctrl.write_all(b"DTP1RTS1").await?;
        auth.read_exact(&mut [0; 1]).await?;
        let mut ordered = c.accept_uni().await?;
        ordered.read_exact(&mut [0; 24]).await?;
        let mut video = c.open_uni().await?;
        let mut p = [0; 188];
        p[..8].copy_from_slice(&[71, 65, 0, 16, 0, 0, 1, 224]);
        video.write_all(&p).await?;
        let seq = |p: &[u8]| u32::from_be_bytes([p[0], p[1], p[2], p[3]]);
        let mut edges = engine::control::Edges::default();
        let mut click = [0; 24];
        // The datagram of the press is taken as lost: the ordered copy brings it.
        point(0, 1);
        let lost = datagram(&c, 24).await?;
        ordered.read_exact(&mut click).await?;
        assert_eq!(lost, click);
        assert!(edges.take(&click, true));
        assert_eq!(edges.held(), 1);
        // A drag keeps the button. Its first datagram is lost, the repeat corrects it.
        point(100, 1);
        let lost = datagram(&c, 24).await?;
        let again = datagram(&c, 24).await?;
        assert_eq!(seq(&again), seq(&lost) + 1);
        assert_eq!(again[4..], lost[4..]);
        assert_eq!((&again[6..10], again[15]), (&100i32.to_be_bytes()[..], 1));
        assert!(!edges.take(&again, false));
        assert_eq!(edges.held(), 1);
        assert!(
            timeout(Duration::from_millis(150), datagram(&c, 24))
                .await
                .is_err()
        );
        point(100, 0);
        ordered.read_exact(&mut click).await?;
        // Nothing but the release followed the press on the ordered channel.
        assert_eq!((seq(&click), click[15]), (seq(&again) + 1, 0));
        assert!(edges.take(&click, true));
        assert!(!edges.take(&datagram(&c, 24).await?, false));
        // After a pause the computer forgot the position. The old one goes ahead of the nudge,
        // or the nudge would only be a new starting point.
        tokio::time::sleep(Duration::from_millis(150)).await;
        let mut game = engine::control::Sources::default();
        let mut moved = 0;
        point(104, 0);
        for _ in 0..3 {
            let p = datagram(&c, 24).await?;
            let now = std::time::Instant::now();
            moved += game.receive(&p, true, now).map_or(0, |e| e.motion.dx);
        }
        assert_eq!(moved, 4);
        // A still pointer keeps its button down while the interface is there.
        // SAFETY: the session outlives the call.
        unsafe { stream_input_alive(ptr, 1) };
        point(104, 1);
        ordered.read_exact(&mut click).await?;
        for _ in 0..4 {
            let p = timeout(Duration::from_millis(120), datagram(&c, 24)).await??;
            assert_eq!((&p[6..10], p[15]), (&104i32.to_be_bytes()[..], 1));
        }
        video.finish()?;
        ctrl.write_all(&1u32.to_be_bytes()).await?;
        assert_eq!(auth.read_to_end(1).await?, [1]);
        Ok::<_, anyhow::Error>(())
    };
    timeout(WAIT, async {
        tokio::try_join!(
            host,
            run(&addr, &token, rx, voice, outgoing, &session.control, &emit)
        )
    })
    .await??;
    Ok(())
}

#[test]
fn chosen_picture_or_full_hd() {
    let chosen = chosen_profile(0, 0, 120, 20_000);
    assert_eq!(
        (chosen.width, chosen.height, chosen.fps, chosen.kbps),
        (0, 0, 120, 20_000)
    );
    assert_eq!(chosen.flags, default_profile().flags);
    for (width, height, fps, kbps) in [(100, 1080, 60, 0), (1920, 1080, 5, 0), (0, 0, 60, 1)] {
        assert_eq!(chosen_profile(width, height, fps, kbps), default_profile());
    }
    let full = default_profile();
    assert_eq!(
        (full.width, full.height, full.fps, full.kbps),
        (1920, 1080, 60, 0)
    );
}

#[tokio::test]
async fn datagram_video_recovers_reports_and_asks_for_keyframes() -> Result<()> {
    let id = rcgen::generate_simple_self_signed(vec!["stream.local".into()])?;
    let cert = id.cert.der().clone();
    let token = format!("{}.{}", B64.encode(&cert), B64.encode([99; 32]));
    let server = Endpoint::server(
        quinn::ServerConfig::with_single_cert(
            vec![cert],
            rustls::pki_types::PrivatePkcs8KeyDer::from(id.key_pair.serialize_der()).into(),
        )?,
        "127.0.0.1:0".parse()?,
    )?;
    let addr = server.local_addr()?.to_string();
    // SAFETY: the test owns the session until run completes.
    let session = unsafe { Box::from_raw(stream_new()) };
    let rx = session.rx.lock().unwrap().take().unwrap();
    let voice = session.capture.lock().unwrap().take().unwrap();
    let outgoing = session.outgoing.lock().unwrap().take().unwrap();
    let ptr = std::ptr::from_ref(&*session).cast_mut();
    // SAFETY: the session is live and not running yet.
    unsafe { stream_profile(ptr, 1280, 720, 30, 5_000) };
    let pictures = std::cell::RefCell::new(Vec::new());
    let notices = std::cell::RefCell::new(Vec::new());
    let emit = |kind: i32, data: &[u8]| {
        match kind {
            5 => pictures.borrow_mut().push(data.to_vec()),
            24 | 27 => notices
                .borrow_mut()
                .push((kind, String::from_utf8_lossy(data).into_owned())),
            _ => {}
        }
        false
    };
    let picture = |n: u8| {
        (0..5000u32)
            .map(|i| (i % 251) as u8 ^ n)
            .collect::<Vec<_>>()
    };
    let host = async {
        let c = server.accept().await.unwrap().await?;
        let (mut ctrl, mut auth) = c.accept_bi().await?;
        let mut hello = [0; 52];
        auth.read_exact(&mut hello).await?;
        assert_eq!(&hello[..4], b"CP2@");
        assert_eq!(
            StreamProfile::decode(hello[36..].try_into()?)?,
            chosen_profile(1280, 720, 30, 5_000)
        );
        ctrl.write_all(b"DTP1RFD1").await?;
        auth.read_exact(&mut [0; 1]).await?;
        let mut ordered = c.accept_uni().await?;
        ordered.read_exact(&mut [0; 24]).await?;
        let mut tx = engine::fec::FrameSender::new(15);
        // Sends frame `n`, without the shards that `lost` picks.
        let mut send = |n: u8, lost: fn(usize) -> bool| -> Result<()> {
            let key = matches!(n, 0 | 5 | 7);
            let packets = tx.encode_frame(engine::fec::CODEC_HEVC, key, &picture(n));
            for (i, packet) in packets.into_iter().enumerate() {
                if !lost(i) {
                    c.send_datagram(packet.into())?;
                }
            }
            Ok(())
        };
        let shown = async |count: usize| {
            while pictures.borrow().len() < count {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        };
        send(0, |_| false)?;
        // One data shard lost: the parity brings it back.
        send(1, |i| i == 1)?;
        send(2, |_| false)?;
        shown(3).await;
        // Before the host asks for the long report the client sends the old one.
        assert_eq!(datagram(&c, 17).await?[4], 12);
        let link = stream_access::quality::Link {
            target: stream_access::quality::Target {
                kbps: 8_000,
                reason: stream_access::quality::Reason::Initial,
            },
            maximum: 10_000,
            reports: true,
        };
        c.send_datagram(link.packet(1).to_vec().into())?;
        c.send_datagram(link.packet(2).to_vec().into())?;
        let report = stream_access::quality::Report::parse(&datagram(&c, 29).await?).unwrap();
        assert_eq!((report.useful, report.lost), (15_000, 0));
        assert!(report.raw > report.useful);
        // A whole frame lost: the client asks for a keyframe and resumes from it.
        send(3, |_| true)?;
        send(4, |_| false)?;
        let request = datagram(&c, 5).await?;
        assert_eq!(engine::fec::decode_idr_request(&request), Some(2));
        send(5, |_| false)?;
        shown(4).await;
        c.send_datagram(vec![0, 0, 0, 0, 25, 1].into())?;
        c.send_datagram(vec![0, 0, 0, 0, 25, 1].into())?;
        while notices.borrow().len() < 2 {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        send(6, |_| false)?;
        shown(5).await;
        // The app dropped pictures.
        tokio::time::sleep(Duration::from_millis(400)).await;
        while timeout(Duration::from_millis(1), datagram(&c, 5))
            .await
            .is_ok()
        {}
        // SAFETY: run borrows the live session.
        unsafe { stream_keyframe(ptr) };
        let request = datagram(&c, 5).await?;
        assert_eq!(engine::fec::decode_idr_request(&request), Some(6));
        send(7, |_| false)?;
        shown(6).await;
        ctrl.write_all(&8u32.to_be_bytes()).await?;
        assert_eq!(auth.read_to_end(1).await?, [1]);
        Ok::<_, anyhow::Error>(())
    };
    timeout(WAIT, async {
        tokio::try_join!(
            host,
            run(&addr, &token, rx, voice, outgoing, &session.control, &emit)
        )
    })
    .await??;
    let expected = [0, 1, 2, 5, 6, 7].map(picture);
    assert_eq!(*pictures.borrow(), expected);
    assert_eq!(
        *notices.borrow(),
        [
            (24, "8000 initial".to_owned()),
            (27, "on".to_owned()),
            (27, "off".to_owned())
        ]
    );
    Ok(())
}
