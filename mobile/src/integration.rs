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
    let (keys, rx) = mpsc::channel(4);
    let (mic, voice) = mpsc::channel(4);
    // SAFETY: the test owns the session and keeps its sender alive throughout run.
    let mut session = unsafe { Box::from_raw(stream_new()) };
    let outgoing = session.outgoing.lock().unwrap().take().unwrap();
    let mut down = [0; 24];
    down[4] = 10;
    down[5] = 1;
    down[14] = 1;
    keys.send(down).await?;
    down[5] = 0;
    keys.send(down).await?;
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
        assert_eq!(request, [3, 19]);
        ctrl.write_all(&[if library { 19 } else { 3 }]).await?;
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
        mpsc::channel(1).1,
        mpsc::channel(1).1,
        mpsc::channel(1).1,
        &stop,
        &|_, _| false,
    );
    timeout(WAIT, async { tokio::try_join!(host, client) }).await??;
    Ok(())
}
