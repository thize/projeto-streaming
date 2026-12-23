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
        let mut hello = [0; 36];
        auth.read_exact(&mut hello).await?;
        assert_eq!(&hello[..4], b"CP1H");
        assert_eq!(&hello[4..], &[42; 32]);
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
                timeout(Duration::from_millis(150), c.read_datagram())
                    .await
                    .is_err()
            );
        } else {
            let voice = c.read_datagram().await?;
            assert_eq!(voice[4], 3);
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
        let mut reports = [0; 120];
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
        let mut hello = [0; 36];
        auth.read_exact(&mut hello).await?;
        assert_eq!(&hello[4..], &[37; 32]);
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
        let mut hello = [0; 36];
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
        let mut hello = [0; 36];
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
        let mut hello = [0; 36];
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
        let mut hello = [0; 36];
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
