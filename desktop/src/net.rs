use crate::media;
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use engine::packet::{Receiver, SIZE, Sender, Stats};
use quinn::{ClientConfig, Connection, Endpoint, ServerConfig};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use std::{net::SocketAddr, sync::Arc};
use subtle::ConstantTimeEq;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    time::{Duration, Instant, interval, timeout},
};
// The local agent addresses one direct RAW1 encoder. A fresh channel per
// session prevents a queued request surviving teardown or authentication.
#[derive(Default)]
pub(crate) struct Refresh {
    active: std::sync::Mutex<Option<tokio::sync::watch::Sender<Instant>>>,
}

pub(crate) static REFRESH: Refresh = Refresh {
    active: std::sync::Mutex::new(None),
};

impl Refresh {
    pub(crate) fn notify_one(&self) {
        if let Some(tx) = self.active.lock().unwrap().as_ref() {
            let _ = tx.send(Instant::now());
        }
    }

    fn subscribe(&self) -> Option<tokio::sync::watch::Receiver<Instant>> {
        let mut slot = self.active.lock().unwrap();
        if slot.as_ref().is_some_and(|tx| !tx.is_closed()) {
            return None;
        }
        let (tx, rx) = tokio::sync::watch::channel(Instant::now());
        *slot = Some(tx);
        Some(rx)
    }
}

async fn request_idr(
    command: &mut (impl tokio::io::AsyncWrite + Unpin),
    limit: &mut crate::policy::IdrLimit,
    requested: Instant,
) -> Result<()> {
    if limit.allows(requested) {
        command.write_all(b"I").await?;
        limit.written(Instant::now());
    }
    Ok(())
}
fn resume_enabled() -> bool {
    std::env::var("STREAM_RESUME").as_deref() == Ok("1")
}
const AUTH: Duration = Duration::from_secs(8);
const VERSION: &[u8] = b"STR2";
fn server(addr: SocketAddr) -> Result<(Endpoint, String, [u8; 32])> {
    server_with(
        addr,
        crate::pair::Identity::generate(crate::pair::Grants::Voice)?,
    )
}
pub(crate) fn server_with(
    addr: SocketAddr,
    id: crate::pair::Identity,
) -> Result<(Endpoint, String, [u8; 32])> {
    let invite = id.invitation();
    let secret = id.key;
    let der = CertificateDer::from(id.cert);
    let mut config =
        ServerConfig::with_single_cert(vec![der], PrivatePkcs8KeyDer::from(id.private).into())?;
    let transport = Arc::get_mut(&mut config.transport).unwrap();
    if resume_enabled() || std::env::var("STREAM_UI_VIEW").as_deref() == Ok("1") {
        transport
            .max_idle_timeout(Some(Duration::from_secs(4).try_into()?))
            .keep_alive_interval(Some(Duration::from_secs(1)));
    }
    transport
        .max_concurrent_uni_streams(0u8.into())
        .max_concurrent_bidi_streams(1u8.into())
        .datagram_send_buffer_size(128 * 1024);
    let endpoint = if addr.is_ipv6() {
        let socket = socket2::Socket::new(
            socket2::Domain::IPV6,
            socket2::Type::DGRAM,
            Some(socket2::Protocol::UDP),
        )?;
        socket.set_only_v6(true)?;
        socket.set_nonblocking(true)?;
        socket.bind(&addr.into())?;
        let std_sock: std::net::UdpSocket = socket.into();
        Endpoint::new(
            quinn::EndpointConfig::default(),
            Some(config),
            std_sock,
            quinn::default_runtime().context("runtime indisponível")?,
        )?
    } else {
        Endpoint::server(config, addr)?
    };
    Ok((endpoint, invite, secret))
}
async fn send(c: Connection, secret: [u8; 32], mode: &str) -> Result<u32> {
    send_allowed(c, secret, mode, crate::pair::Grants::Voice).await
}
pub(crate) async fn send_allowed(
    c: Connection,
    secret: [u8; 32],
    mode: &str,
    grants: crate::pair::Grants,
) -> Result<u32> {
    send_session(c, &[(secret, grants)], mode, None).await
}
fn authenticate(
    hello: &[u8; 36],
    records: &[([u8; 32], crate::pair::Grants)],
) -> Result<crate::pair::Grants> {
    ensure!(
        &hello[..4] == VERSION
            || &hello[..4] == b"MIC1"
            || &hello[..3] == b"CP1"
            || &hello[..3] == b"CP2",
        "convite inválido"
    );
    let mut grant = None;
    for (key, profile) in records {
        if bool::from(key.ct_eq(&hello[4..])) {
            ensure!(grant.is_none(), "credencial ambígua");
            grant = Some(*profile);
        }
    }
    grant.context("convite inválido")
}

fn client_stream_profile_from_env() -> Result<Option<stream_access::profile::StreamProfile>> {
    use stream_access::profile::*;
    if std::env::var("STREAM_CLIENT_PROFILE").as_deref() != Ok("1") {
        return Ok(None);
    }
    let parse_u16 = |k: &str, d: u16| -> Result<u16> {
        std::env::var(k).map_or(Ok(d), |v| Ok(v.parse::<u16>()?))
    };
    let parse_u32 = |k: &str, d: u32| -> Result<u32> {
        std::env::var(k).map_or(Ok(d), |v| Ok(v.parse::<u32>()?))
    };
    let mut flags = FLAG_LOW_LATENCY;
    if std::env::var("STREAM_CLIENT_HDR").as_deref() == Ok("1") {
        flags |= FLAG_HDR_10BIT;
    }
    if std::env::var("STREAM_CLIENT_ADAPT").as_deref() != Ok("0") {
        flags |= FLAG_ADAPTIVE;
    }
    if std::env::var("STREAM_CLIENT_MATCH_DISPLAY").as_deref() == Ok("1") {
        flags |= FLAG_MATCH_DISPLAY;
    }
    let codec = std::env::var("STREAM_CLIENT_CODEC")
        .ok()
        .map_or(CODEC_AUTO, |v| parse_codec(&v));
    let p = StreamProfile {
        width: parse_u16("STREAM_CLIENT_WIDTH", 0)?,
        height: parse_u16("STREAM_CLIENT_HEIGHT", 0)?,
        fps: parse_u16("STREAM_CLIENT_FPS", 60)?,
        kbps: parse_u32("STREAM_CLIENT_KBPS", 0)?,
        codec,
        flags,
    };
    Ok(Some(p.validate()?))
}

#[test]
fn separate_device_permissions() {
    use crate::pair::Grants::{Desktop, View};
    let keys = [([1; 32], View), ([2; 32], Desktop)];
    let mut hello = [1; 36];
    hello[..3].copy_from_slice(b"CP1");
    assert!(authenticate(&hello, &keys).unwrap() == View);
    assert!(authenticate(&hello, &keys[1..]).is_err());
    hello[4..].fill(2);
    assert!(authenticate(&hello, &keys[1..]).unwrap() == Desktop);
    assert!(authenticate(&hello, &[keys[1], keys[1]]).is_err());
    hello[0] = 0;
    assert!(authenticate(&hello, &keys).is_err());
}

#[derive(Debug)]
pub struct AuthRevoked;

impl std::fmt::Display for AuthRevoked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("pareamento revogado pelo host")
    }
}

impl std::error::Error for AuthRevoked {}

pub(crate) async fn send_session(
    c: Connection,
    records: &[([u8; 32], crate::pair::Grants)],
    mode: &str,
    commands: Option<&mut tokio::sync::mpsc::Receiver<String>>,
) -> Result<u32> {
    let (ctrl, mut auth) = timeout(AUTH, c.accept_bi()).await??;
    let mut hello = [0; 36];
    timeout(AUTH, auth.read_exact(&mut hello)).await??;
    send_session_with_hello(
        c,
        ctrl,
        auth,
        hello,
        records,
        mode,
        commands,
        #[cfg(debug_assertions)]
        None,
    )
    .await
}

#[cfg(debug_assertions)]
pub(crate) enum DemoChannel<'a> {
    Catalog(&'a mut crate::extras::DemoCatalog),
    Text,
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn send_session_with_hello(
    c: Connection,
    mut ctrl: quinn::SendStream,
    mut auth: quinn::RecvStream,
    hello: [u8; 36],
    records: &[([u8; 32], crate::pair::Grants)],
    mode: &str,
    commands: Option<&mut tokio::sync::mpsc::Receiver<String>>,
    #[cfg(debug_assertions)] demo: Option<DemoChannel<'_>>,
) -> Result<u32> {
    #[cfg(debug_assertions)]
    let demo_mask = match &demo {
        Some(DemoChannel::Catalog(_)) => crate::extras::LIBRARY,
        Some(DemoChannel::Text) => crate::extras::TEXT,
        None => 0,
    };
    #[cfg(not(debug_assertions))]
    let demo_mask = 0;
    let fixture = demo_mask != 0;
    let grants = match authenticate(&hello, records) {
        Ok(g) => g,
        Err(err) => {
            if !fixture
                && (&hello[..4] == VERSION
                    || &hello[..4] == b"MIC1"
                    || &hello[..3] == b"CP1"
                    || &hello[..3] == b"CP2")
            {
                let _ = ctrl.write_all(b"REV0").await;
                let _ = ctrl.finish();
                let _ = timeout(Duration::from_millis(500), ctrl.stopped()).await;
            }
            return Err(err);
        }
    };
    let client_profile = if &hello[..3] == b"CP2" {
        let mut raw_profile = [0u8; 16];
        timeout(AUTH, auth.read_exact(&mut raw_profile)).await??;
        Some(stream_access::profile::StreamProfile::decode(&raw_profile)?)
    } else {
        None
    };
    ensure!(c.max_datagram_size().unwrap_or(0) >= SIZE + 11);

    let desktop = mode == "desktop" && grants == crate::pair::Grants::Desktop;
    let view_only = grants == crate::pair::Grants::View;
    ensure!(
        !fixture
            || (mode == "demo"
                && view_only
                && commands.is_none()
                && c.remote_address().ip().is_loopback())
    );
    // DTP1 is required by the mobile catalog. In the fixture only the wire
    // handshake changes. Desktop input devices remain disabled.
    let ordered_protocol = desktop || demo_mask == crate::extras::LIBRARY;
    #[cfg(windows)]
    let mut game = if desktop || (mode == "desktop" && grants == crate::pair::Grants::Mouse) {
        crate::controls::Game::desktop()?
    } else {
        crate::controls::Game::new(mode != "demo" && grants.input())
    };
    #[cfg(windows)]
    let touch = (&hello[..3] == b"CP1" || &hello[..3] == b"CP2")
        && hello[3] & 128 != 0
        && std::env::var("STREAM_TOUCH").as_deref() == Ok("1");
    #[cfg(windows)]
    let ink = (&hello[..3] == b"CP1" || &hello[..3] == b"CP2")
        && hello[3] & 32 != 0
        && std::env::var("STREAM_PEN").as_deref() == Ok("1");
    #[cfg(windows)]
    let mut pads = crate::gamepads::Pads::new(
        false,
        std::env::var("STREAM_GAME_PID")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0),
        mode != "demo" && grants.input(),
    );
    #[cfg(windows)]
    if desktop {
        pads.enable_desktop();
    }
    #[cfg(target_os = "macos")]
    let mut mac_input =
        crate::apple::Input::session(mode != "demo" && (grants.input() || desktop)).await?;
    let mut watchdog = interval(Duration::from_millis(20));

    let caps = &hello[..3] == b"CP1" || &hello[..3] == b"CP2";
    let wants_mic = if caps {
        hello[3] & 8 != 0
    } else {
        &hello[..4] == b"MIC1"
    };
    let (encoder, ten) =
        media::selection_for_client(mode, if caps { hello[3] } else { 3 }, client_profile);
    let mkv = encoder.starts_with("av1_");
    let reliable = std::env::var("STREAM_RELIABLE").as_deref() == Ok("1");
    let raw = media::raw_video(mode)
        && !(caps && hello[3] & 64 != 0)
        && !ten
        && client_profile.is_none_or(|p| p.height == 0)
        && std::env::var("STREAM_SOURCE_PQ").as_deref() != Ok("1")
        && encoder.ends_with("_nvenc");
    let fast = raw || reliable && media::fast_ts(mode);
    let rtp_enabled = std::env::var("STREAM_RTP").as_deref() == Ok("1") && !reliable && !mkv;
    if rtp_enabled {
        ensure!(
            c.max_datagram_size().unwrap_or(0) >= engine::rtp::MAX,
            "MTU insuficiente para RTP1"
        )
    }
    let mut rtp = engine::rtp::Sender::new(rand::random(), rand::random(), rand::random());
    let epoch = Instant::now();
    let header = match (reliable, mkv) {
        (false, false) if rtp_enabled => b"RTP1",
        (true, _) if raw => b"RAW1",
        (true, false) if fast => b"RAU1",
        (true, true) => b"RMK1",
        (true, false) => b"RTS1",
        (false, true) => b"MKV1",
        _ => VERSION,
    };
    if ordered_protocol {
        c.set_max_concurrent_uni_streams(1u8.into());
        ctrl.write_all(b"DTP1").await?;
    }
    ctrl.write_all(header).await?;
    #[cfg(windows)]
    if commands.is_some() && crate::extras::flags() & crate::extras::SCREEN != 0 {
        ensure!(std::env::var_os("STREAM_DISPLAY_KEY").is_some());
        crate::display::capture_target().inspect_err(|_| println!("screen-unavailable"))?;
    }
    let microphone = wants_mic
        && !view_only
        && (grants.microphone() || commands.is_some())
        && mode != "demo"
        && std::env::var_os("STREAM_MIC_RETURN").is_some();
    if wants_mic {
        ctrl.write_all(&[u8::from(microphone)]).await?;
    }
    let mut ready = [0; 1];
    timeout(AUTH, auth.read_exact(&mut ready)).await??;
    // An optional channel refused by a host without a command pipe must
    // not prevent authentication and playback of the base session.
    let extras = if ready == [3] {
        let mut request = [0];
        timeout(AUTH, auth.read_exact(&mut request)).await??;
        let accepted = crate::extras::negotiate(
            request[0],
            if fixture {
                demo_mask
            } else if view_only {
                0
            } else if commands.is_none() {
                if desktop && crate::extras::host_catalog_configured() {
                    crate::extras::LIBRARY
                } else {
                    0
                }
            } else {
                crate::extras::flags()
            },
        )?;
        if accepted
            & (crate::extras::TEXT
                | crate::extras::CAMERA
                | crate::extras::VIRTUAL
                | crate::extras::LIBRARY)
            != 0
        {
            c.set_max_concurrent_bi_streams(2u8.into());
        }
        ctrl.write_all(&[accepted]).await?;
        accepted
    } else {
        ensure!(ready == [2], "player não confirmou a sessão");
        0
    };
    let mut ordered = if ordered_protocol {
        Some(timeout(AUTH, c.accept_uni()).await??)
    } else {
        None
    };
    let mut packet = [0u8; 24];
    let mut input_used = 0;
    if desktop {
        println!("streaming-desktop {}", c.remote_address().ip());
    }
    if view_only && commands.is_some() {
        println!("viewing {}", c.remote_address().ip());
    }
    if grants == crate::pair::Grants::Mouse {
        println!("streaming {}", c.remote_address().ip());
    }
    let mut audio = crate::audio::Audio::start(
        crate::audio::Route::Direct(c.clone()),
        true,
        mode != "demo" && !(cfg!(target_os = "linux") && mode == "portal"),
        microphone,
        caps && hello[3] & 16 != 0,
    )
    .inspect_err(|_| {
        if commands.is_some() {
            println!("audio-unavailable");
        }
    })?;
    if commands.is_some() && microphone {
        println!("voice-ready");
    }
    let host_max_fps = std::env::var("STREAM_MAX_FPS")
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
        .map_or(144, |v| v.clamp(15, 144));
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut video_req = if let Some(p) = client_profile {
        let req_fps = if p.fps == 0 { 60 } else { u32::from(p.fps) }.clamp(15, host_max_fps);
        media::VideoRequest {
            max_width: p.width,
            max_height: p.height,
            fps: Some(req_fps),
            adapt: p.adaptive(),
            match_display: p.match_display(),
            display_matched: false,
        }
    } else {
        media::VideoRequest::default()
    };
    #[cfg(windows)]
    let client_display_mode = client_profile
        .filter(|p| p.match_display() && p.width > 0 && p.height > 0)
        .map(|p| format!("{}x{}@{}", p.width, p.height, video_req.fps.unwrap_or(60)));
    #[cfg(windows)]
    let mut display = crate::display::Session::begin_with(mode, client_display_mode.as_deref())
        .inspect_err(|_| {
            if commands.is_some() {
                println!("display-unavailable");
            }
        })?;
    #[cfg(windows)]
    {
        video_req.display_matched = display.matched_mode();
    }
    let budget = std::env::var("STREAM_MAX_KBPS").map_or(Ok(0), |v| v.parse::<u32>())?;
    ensure!(
        budget == 0 || (500..=200000).contains(&budget),
        "limite inválido"
    );
    let requested = if let Some(p) = client_profile {
        let host_max_kbps = std::env::var("STREAM_HOST_MAX_KBPS")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
            .filter(|&v| v > 0)
            .unwrap_or(100_000)
            .clamp(500, 100_000);
        p.effective_kbps().min(host_max_kbps).clamp(500, 100_000)
    } else {
        std::env::var("STREAM_KBPS").map_or(Ok(6000), |v| v.parse::<u32>())?
    };
    ensure!((500..=100000).contains(&requested), "bitrate inválido");
    let parity = if reliable {
        0
    } else {
        match std::env::var("STREAM_FEC").as_deref() {
            Ok("1") => 1,
            Ok("2" | "auto") => 2,
            _ => 0,
        }
    };
    let audio_reserve = if std::env::var("STREAM_SURROUND").as_deref() == Ok("1") {
        512
    } else if mode == "demo"
        || std::env::var("STREAM_LOOPBACK").as_deref() == Ok("1")
        || std::env::var_os("STREAM_AUDIO").is_some()
    {
        224
    } else {
        0
    };
    let target = crate::policy::video_rate(requested, budget, parity, audio_reserve);
    ensure!(
        target >= 500,
        "orçamento insuficiente para vídeo a 500 kbps, áudio e reparos"
    );
    if target != requested {
        eprintln!("encoder_kbps={target} motivo=orçamento de rede");
    }
    if let Some(p) = client_profile
        && commands.is_some()
    {
        let reported_fps = video_req.fps.unwrap_or(60);
        println!(
            "session-profile {}x{} {}fps {}kbps {}",
            p.width, p.height, reported_fps, target, encoder
        );
    }
    // Status is scoped to this connection. Old TS viewers ignore unknown datagrams.
    let report_quality = reliable && caps && hello[3] & 64 != 0;
    let mut report_seq = 0u32;
    let (_quality_tx, quality_rx) = tokio::sync::watch::channel(stream_access::quality::Target {
        kbps: target,
        reason: stream_access::quality::Reason::Initial,
    });
    let (mut child, _capture) = media::source(
        mode,
        encoder,
        ten,
        raw,
        &crate::audio::Route::Direct(c.clone()),
        target,
        &video_req,
        #[cfg(target_os = "macos")]
        media::MacSource::Direct(_quality_tx),
    )?;
    let mut pipe = child.stdout.take().unwrap();
    let mut stream = if reliable {
        Some(c.open_uni().await?)
    } else {
        None
    };
    let mut tx = Sender::default();
    let mut cache = crate::policy::Cache::default();
    #[cfg(windows)]
    let _timer = crate::policy::Precision::start(budget);
    let mut pacer = crate::policy::Pacer::new(budget, Instant::now());
    pacer.start(&c);
    let budget_epoch = Instant::now();
    let immediate = fast || std::env::var("STREAM_PUSH").as_deref() == Ok("1");
    let mut buf = vec![
        0;
        if reliable && immediate && budget == 0 {
            16384
        } else {
            SIZE
        }
    ];
    let mut sent_bytes = 0u64;
    let mut filled = 0;
    let induce = mode == "demo" && std::env::var("STREAM_DROP").as_deref() == Ok("1");
    let policy = std::env::var("STREAM_FEC").unwrap_or_default();
    let mut fec: u8 = match policy.as_str() {
        "2" => 2,
        "1" => 1,
        _ => 0,
    };
    let mut feedback = Instant::now();
    let direct = raw && std::env::var_os("STREAM_ENGINE_KEY").is_none();
    let adaptive = direct && std::env::var("STREAM_ADAPT").as_deref() == Ok("1");
    let mut rate = crate::adaptive::Rate::new(target)?;
    let mut command = child.stdin.take();
    let mut idr = crate::policy::IdrLimit::default();
    let mut refresh = if direct && command.is_some() {
        REFRESH.subscribe()
    } else {
        None
    };
    let (requests, mut nacks) = tokio::sync::mpsc::channel::<bytes::Bytes>(64);
    let priority = async {
        loop {
            tokio::select! {
                size=async{ordered.as_mut().unwrap().read(&mut packet[input_used..]).await},if ordered.is_some()=>{
                    input_used+=size?.context("entrada encerrada")?;
                    if input_used==packet.len(){
                        if fixture { input_used=0; continue; }
                        #[cfg(windows)] game.ordered(&packet);
                        #[cfg(target_os="macos")]
                        if let Some(input)=mac_input.as_mut(){input.deliver(&packet).await?;}
                        input_used=0;
                    }
                }
                _=watchdog.tick()=>{
                    #[cfg(windows)] display.check()?;
                    #[cfg(windows)] game.expire();
                    #[cfg(windows)] pads.tick(&c,None)?;
                }
                Some(requested)=async {
                    let rx = refresh.as_mut()?;
                    rx.changed().await.ok()?;
                    Some(*rx.borrow_and_update())
                },if refresh.is_some()=>{
                    if let Some(ch)=command.as_mut(){
                        request_idr(ch, &mut idr, requested).await?;
                    }
                }
                data=c.read_datagram()=>{
                    let d=data?;
                    if d.len()==4{let _=requests.try_send(d);continue}
                    if d.len()==17 && d[4]==12 {
                        if let Some((kbps,why))=rate.observe(&d,c.rtt(),Instant::now()) && adaptive && let Some(ch)=command.as_mut(){
                            ch.write_all(format!("B{kbps:06}\n").as_bytes()).await?;
                            let why = crate::adaptive::description(why);
                            eprintln!("adapt_kbps={kbps} motivo={why}");
                        }
                        continue
                    }
                    if fixture {continue}
                    audio.receive(&d);
                    #[cfg(target_os="macos")]
                    if !desktop && let Some(input)=mac_input.as_mut(){input.deliver(&d).await?;}
                    #[cfg(windows)] if !desktop && (d.get(4)!=Some(&15)||touch){game.receive(if d.len()==24 && d[4]==10 && !ink{&d[..18]}else{&d});}
                    #[cfg(windows)] pads.receive(&d)?;
                }
            }
        }
        #[allow(unreachable_code)]
        Ok::<(), anyhow::Error>(())
    };
    let mut policy_tick = interval(Duration::from_secs(1));
    let mut feedback_state = crate::policy::Feedback::default();
    let mut losses = c.stats().path.lost_packets;
    let media = async {
        loop {
            tokio::select! {
                _ = policy_tick.tick() => {
                    if report_quality {
                        let status = (*quality_rx.borrow()).packet(report_seq);
                        // Never evict queued audio or hold up the media path for status.
                        if c.datagram_send_buffer_space() >= status.len() {
                            let _ = c.send_datagram(bytes::Bytes::copy_from_slice(&status));
                        }
                        report_seq = report_seq.wrapping_add(1);
                    }
                    if policy=="auto" && feedback.elapsed()>=Duration::from_secs(1){
                        let lost=c.stats().path.lost_packets;
                        let requests=feedback_state.requests;
                        if feedback_state.observe(lost.saturating_sub(losses)>5){
                            fec=feedback_state.level;
                            eprintln!("Paridades {fec}, pedidos {requests}, perdas QUIC {}",lost.saturating_sub(losses));
                        }
                        losses=lost;feedback=Instant::now();
                    }
                }
                Some(d) = nacks.recv() => {
                    pacer.sample(&c);
                    if let Some(p)=cache.repair(&d,Instant::now(),c.rtt()) && pacer.admit(p.len(),Instant::now()) {
                        feedback_state.requests+=1;c.send_datagram(p)?;
                    }
                }
                n = pipe.read(&mut buf[filled..]) => {
                    let n = n?;
                    filled += n;
                    if filled == buf.len() || (immediate || n == 0) && filled > 0 {
                        ensure!(tx.count<u32::MAX-10,"limite da geração de vídeo");
                        if let Some(s)=stream.as_mut(){
                            pacer.wait(filled,&c).await;
                            timeout(Duration::from_secs(2),s.write_all(&buf[..filled])).await.context("prazo de envio do vídeo")??;
                            sent_bytes+=filled as u64;
                            tx.count=u32::try_from(sent_bytes.div_ceil(SIZE as u64))?;
                            filled=0;
                            if n==0 {break}
                            continue;
                        }
                        let id = tx.count;
                        for p in tx.encode_level(&buf[..filled], fec) {
                            let data=p[4]==0;
                            let bytes:bytes::Bytes=if rtp_enabled{rtp.wrap(&p,epoch.elapsed().as_micros() as u64).into()}else{p.into()};
                            pacer.wait(bytes.len(),&c).await;
                            if data {cache.insert(id,bytes.clone(),Instant::now());}
                            else {cache.reveal_tail(Instant::now());}
                            if !(induce && id % 53 == 3 && data) {
                                timeout(Duration::from_millis(500), c.send_datagram_wait(bytes)).await??;
                            }
                        }
                        filled = 0;
                    }
                    if n == 0 { break; }
                }
            }
        }
        Ok::<(), anyhow::Error>(())
    };
    let side_channel = async {
        #[cfg(debug_assertions)]
        if let Some(DemoChannel::Catalog(catalog)) = demo {
            return catalog.channel(&c, extras).await;
        }
        crate::extras::channel(&c, true, extras, commands).await
    };
    // Keep EXT1 alive through the video FIN and its acknowledgement. Dropping
    // its streams here would race the final access unit in the mobile viewer.
    tokio::pin!(side_channel);
    let result = tokio::select! {
        r=media=>r, r=priority=>r,
        r=&mut side_channel=>r,
    };
    drop(refresh);
    #[cfg(target_os = "macos")]
    if let Some(input) = mac_input {
        input.release().await?;
    }
    if result.is_err()
        && tx.count > 0
        && matches!(c.close_reason(),Some(quinn::ConnectionError::ApplicationClosed(ref close))
            if close.error_code == 0u32.into() && close.reason.as_ref() == b"viewer left")
    {
        // A user-initiated viewer departure ends capture immediately. There
        // is no receiver left for the normal end-of-stream acknowledgement.
        child.kill().await?;
        return Ok(tx.count);
    }
    result?;
    #[cfg(windows)]
    drop(game);
    #[cfg(windows)]
    drop(pads);
    ensure!(
        child.wait().await?.success() && tx.count > 0,
        "falha de captura ou codificação"
    );
    if let Some(mut s) = stream {
        s.finish()?;
        timeout(AUTH, s.stopped())
            .await
            .context("prazo de confirmação do fluxo de vídeo")??;
    }
    cache.reveal_tail(Instant::now());
    ctrl.write_all(&tx.count.to_be_bytes()).await?;
    ctrl.finish()?;
    let mut ack = [0];
    timeout(AUTH, async {
        loop {
            tokio::select! {
                res = auth.read_exact(&mut ack) => { res?; break; }
                d = c.read_datagram() => {
                    let d = d?;
                    pacer.sample(&c);
                    if let Some(p)=cache.repair(&d,Instant::now(),c.rtt()) && pacer.admit(p.len(),Instant::now()) {
                    c.send_datagram(p)?;
                    }
                }
            }
        }
        Ok::<_,anyhow::Error>(())
    }).await.context("prazo de confirmação final do player")??;
    if budget != 0 {
        let kbps =
            crate::policy::Pacer::wire(&c) * 8 / budget_epoch.elapsed().as_millis().max(1) as u64;
        eprintln!("wire_kbps={kbps} budget_kbps={budget}");
    }
    ensure!(ack == [1]);
    Ok(tx.count)
}
fn interrupted(e: &anyhow::Error) -> bool {
    e.chain().any(|cause| {
        matches!(
            cause.downcast_ref::<quinn::ConnectionError>(),
            Some(
                quinn::ConnectionError::TimedOut
                    | quinn::ConnectionError::Reset
                    | quinn::ConnectionError::ConnectionClosed(_)
            )
        ) || cause.is::<tokio::time::error::Elapsed>()
    })
}
pub async fn resume(addr: SocketAddr, key: &str, verify: bool) -> Result<Stats> {
    resume_with_status(addr, key, verify, |_| {}).await
}
pub async fn resume_with_status(
    addr: SocketAddr,
    key: &str,
    verify: bool,
    status: impl Fn(&str),
) -> Result<Stats> {
    for generation in 0..4 {
        eprintln!("client_generation={generation}");
        match client_with_status(addr, key, verify, false, &status).await {
            Err(e) if resume_enabled() && generation < 3 && interrupted(&e) => {
                tokio::time::sleep(Duration::from_millis(350)).await
            }
            r => return r,
        }
    }
    anyhow::bail!("limite de retomadas")
}
pub async fn paired_host(addr: SocketAddr, mode: &str, id: &str) -> Result<()> {
    let vault = crate::pair::Vault::local()?;
    let identity = vault.host(id)?;
    let grants = identity.grants;
    let (ep, _, key) = server_with(addr, identity)?;
    println!("Paired {} / {}", ep.local_addr()?, mode);
    let run = async {
        for generation in 0..4 {
            let window = Duration::from_secs(if generation == 0 { 120 } else { 25 });
            let connection = timeout(window, ep.accept())
                .await?
                .context("host encerrado")?
                .await?;
            eprintln!("host_generation={generation}");
            match send_allowed(connection, key, mode, grants).await {
                Ok(_) => return Ok(()),
                Err(e) if resume_enabled() && generation < 3 && interrupted(&e) => continue,
                Err(e) => return Err(e),
            }
        }
        anyhow::bail!("limite de retomadas")
    };
    tokio::pin!(run);
    let mut check = interval(Duration::from_secs(1));
    loop {
        tokio::select! {
            result=&mut run=>return result,
            _=check.tick()=>{let record=vault.host(id)?;
                ensure!(bool::from(record.key.ct_eq(&key)) && record.grants==grants,"pareamento revogado");
            }
        }
    }
}
#[cfg(debug_assertions)]
async fn demo_catalog(addr: SocketAddr) -> Result<()> {
    ensure!(addr.ip().is_loopback(), "demo-catalog exige loopback");
    let sessions = std::env::var("STREAM_DEMO_SESSIONS").map_or(Ok(1), |v| v.parse::<u8>())?;
    ensure!((1..=3).contains(&sessions), "use de uma a três sessões");
    let view = crate::pair::Grants::View;
    let (ep, invite, key) = server_with(addr, crate::pair::Identity::generate(view)?)?;
    println!(
        "Host {} / demo-catalog. Convite local para {sessions} sessão(ões):\n{invite}",
        ep.local_addr()?
    );
    let mut catalog = crate::extras::DemoCatalog::default();
    for _ in 0..sessions {
        let incoming = timeout(Duration::from_secs(120), ep.accept())
            .await?
            .context("host encerrado")?;
        ensure!(incoming.remote_address().ip().is_loopback());
        let c = timeout(AUTH, incoming).await??;
        let (ctrl, mut auth) = timeout(AUTH, c.accept_bi()).await??;
        let mut hello = [0; 36];
        timeout(AUTH, auth.read_exact(&mut hello)).await??;
        let count = send_session_with_hello(
            c,
            ctrl,
            auth,
            hello,
            &[(key, view)],
            "demo",
            None,
            Some(DemoChannel::Catalog(&mut catalog)),
        )
        .await?;
        println!("{count} blocos enviados");
    }
    Ok(())
}

#[cfg(debug_assertions)]
async fn demo_text(addr: SocketAddr) -> Result<()> {
    ensure!(addr.ip().is_loopback(), "demo-text exige loopback");
    let view = crate::pair::Grants::View;
    let (ep, invite, key) = server_with(addr, crate::pair::Identity::generate(view)?)?;
    println!(
        "Host {} / demo-text. Convite local de uso único:\n{invite}",
        ep.local_addr()?
    );
    let incoming = timeout(Duration::from_secs(120), ep.accept())
        .await?
        .context("host encerrado")?;
    ensure!(incoming.remote_address().ip().is_loopback());
    let c = timeout(AUTH, incoming).await??;
    let (ctrl, mut auth) = timeout(AUTH, c.accept_bi()).await??;
    let mut hello = [0; 36];
    timeout(AUTH, auth.read_exact(&mut hello)).await??;
    let count = send_session_with_hello(
        c,
        ctrl,
        auth,
        hello,
        &[(key, view)],
        "demo",
        None,
        Some(DemoChannel::Text),
    )
    .await?;
    println!("{count} blocos enviados");
    Ok(())
}

pub async fn host(addr: SocketAddr, mode: &str) -> Result<()> {
    #[cfg(debug_assertions)]
    if mode == "demo-text" {
        return demo_text(addr).await;
    }
    #[cfg(debug_assertions)]
    if mode == "demo-catalog" {
        return demo_catalog(addr).await;
    }
    // Reject unknown sources before binding a socket or issuing an invitation.
    ensure!(
        matches!(mode, "demo" | "desktop" | "window")
            || (cfg!(target_os = "linux") && mode == "portal"),
        "fonte indisponível"
    );
    let (ep, invite, key) = server(addr)?;
    println!(
        "Host {} / {}. Convite privado válido por 120 s, uso único:\n{}",
        ep.local_addr()?,
        mode,
        invite
    );
    let c = timeout(Duration::from_secs(120), ep.accept())
        .await?
        .context("host encerrado")?
        .await?;
    let count = if (cfg!(target_os = "linux") && mode == "portal")
        || std::env::var("STREAM_UI_VIEW").as_deref() == Ok("1")
    {
        println!("connecting");
        send_allowed(c, key, mode, crate::pair::Grants::View).await?
    } else {
        send(c, key, mode).await?
    };
    println!("{count} blocos enviados");
    Ok(())
}
pub async fn client(addr: SocketAddr, invite: &str, headless: bool) -> Result<Stats> {
    client_with_status(addr, invite, headless, false, |_| {}).await
}
pub(crate) async fn client_with_status(
    addr: SocketAddr,
    invite: &str,
    headless: bool,
    nearby: bool,
    status: impl Fn(&str),
) -> Result<Stats> {
    status("code");
    ensure!(invite.len() <= 4096);
    use crate::health::{Session, Stage};
    let mut health = Session::start("client", Stage::Authenticate);
    let password = invite.trim().strip_prefix("pw:");
    let (cert, mut key) = if password.is_some() {
        (crate::nearby::lookup(addr).await?.1, Vec::new())
    } else {
        let (cert, key) = invite.trim().split_once('.').context("convite inválido")?;
        let key = B64.decode(key)?;
        ensure!(key.len() == 32);
        (B64.decode(cert)?, key)
    };
    let mut roots = rustls::RootCertStore::empty();
    roots.add(CertificateDer::from(cert))?;
    let mut ep = Endpoint::client(
        if addr.is_ipv4() {
            "0.0.0.0:0"
        } else {
            "[::]:0"
        }
        .parse()?,
    )?;
    ep.set_default_client_config(ClientConfig::with_root_certificates(Arc::new(roots))?);
    status("connecting");
    let connection = timeout(AUTH, ep.connect(addr, "stream.local")?).await?;
    if let Err(quinn::ConnectionError::TransportError(error)) = &connection {
        use rustls::AlertDescription::{
            BadCertificate, CertificateExpired, DecryptError, UnknownCA,
        };
        if [BadCertificate, UnknownCA, DecryptError, CertificateExpired]
            .into_iter()
            .any(|alert| error.code == quinn::TransportErrorCode::crypto(alert.into()))
        {
            status("certificate");
        }
    }
    let c = connection?;
    status("auth");
    if let Some(pass) = password {
        key = stream_access::guest(&c, pass, false).await?.to_vec();
    }
    let (mut auth, mut ctrl) = c.open_bi().await?;
    let want_mic =
        password.is_none() && !headless && std::env::var("STREAM_MIC").as_deref() == Ok("1");
    let client_profile = if nearby && !headless && password.is_none() {
        client_stream_profile_from_env()?
    } else {
        None
    };
    let magic = if let Some(cap) = media::capabilities() {
        let prefix = if client_profile.is_some() {
            *b"CP2"
        } else {
            *b"CP1"
        };
        [
            prefix[0],
            prefix[1],
            prefix[2],
            cap | (u8::from(want_mic) << 3),
        ]
    } else if client_profile.is_some() {
        [b'C', b'P', b'2', u8::from(want_mic) << 3]
    } else if want_mic {
        *b"MIC1"
    } else {
        *b"STR2"
    };
    auth.write_all(&magic).await?;
    auth.write_all(&key).await?;
    if let Some(p) = client_profile {
        auth.write_all(&p.encode()).await?;
    }
    let mut ok = [0; 4];
    timeout(AUTH, ctrl.read_exact(&mut ok)).await??;
    if &ok == b"REV0" {
        status("revoked");
        return Err(AuthRevoked.into());
    }
    let desktop = &ok == b"DTP1";
    if desktop {
        ensure!(
            nearby && !headless,
            "controle completo requer acesso pareado pelo launcher"
        );
        timeout(AUTH, ctrl.read_exact(&mut ok)).await??;
        status("desktop");
    }
    let shared = &ok == b"OBS1";
    ensure!(!desktop || !shared);
    if shared && nearby && !headless && crate::extras::flags() & crate::extras::SCREEN != 0 {
        status("negotiating");
        anyhow::bail!("sala compartilhada não confirma a tela selecionada");
    }
    if nearby && !desktop && !shared {
        status("mouse-only");
    }
    let reliable = matches!(&ok, b"OBS1" | b"RTS1" | b"RMK1" | b"RAU1" | b"RAW1");
    let mut rtp = engine::rtp::Receiver::default();
    let rtp_enabled = &ok == b"RTP1";
    ensure!(rtp_enabled || reliable || ok == VERSION || &ok == b"MKV1");
    status("authenticated");
    let mut permission = [0];
    if want_mic {
        timeout(AUTH, ctrl.read_exact(&mut permission)).await??;
        if permission != [1] {
            eprintln!("microfone não autorizado pelo host")
        }
    }
    let microphone = want_mic && permission == [1];
    health.stage(Stage::Audio);
    let mut audio = crate::audio::Audio::start(
        crate::audio::Route::Direct(c.clone()),
        false,
        !headless,
        microphone,
        false,
    )?;
    health.stage(Stage::Player);
    #[cfg(target_os = "macos")]
    let (feedback, output) =
        if desktop && !headless && std::env::var("STREAM_RUMBLE").as_deref() != Ok("0") {
            let (a, b) = std::os::unix::net::UnixDatagram::pair()?;
            a.set_nonblocking(true)?;
            (Some(a), Some(b))
        } else {
            (None, None)
        };
    #[cfg(target_os = "macos")]
    let (stats_tx, stats_rx) = if !headless && std::env::var("STREAM_NATIVE").as_deref() == Ok("1")
    {
        let (a, b) = std::os::unix::net::UnixDatagram::pair()?;
        a.set_nonblocking(true)?;
        (Some(a), Some(b))
    } else {
        (None, None)
    };
    let mut player = media::sink(
        headless,
        matches!(&ok, b"MKV1" | b"RMK1"),
        &ok == b"RAU1",
        &ok == b"RAW1",
        microphone,
        desktop,
        #[cfg(target_os = "macos")]
        media::MacSockets {
            feedback: output,
            telemetry: stats_rx,
        },
    )?;
    #[cfg(windows)]
    if !headless
        && std::env::var("STREAM_NATIVE").as_deref() == Ok("1")
        && std::env::var("STREAM_WAIT_VIDEO").as_deref() != Ok("0")
        && let Some(readiness) = player.stdout.as_mut()
    {
        let mut signal = [0u8];
        timeout(AUTH, readiness.read_exact(&mut signal)).await??;
        ensure!(signal == *b"R", "GPU não confirmou a inicialização");
    }
    if want_mic {
        status(if microphone { "mic-on" } else { "mic-denied" });
    }
    let _presence = if headless {
        None
    } else {
        crate::session_state::register(addr)
            .inspect_err(|e| eprintln!("presença indisponível {e}"))
            .ok()
    };
    #[cfg(windows)]
    let mut pad = crate::controls::Controller::new(player.id().unwrap_or(0), !headless);
    #[cfg(windows)]
    let mut pads = crate::gamepads::Pads::new(true, player.id().unwrap_or(0), !headless);
    #[cfg(windows)]
    if desktop && !headless {
        pads.enable_desktop();
    }
    let mut controls = player.stdout.take();
    let mut state = [0u8; 24];
    let mut have = 0;
    let mut input = player.stdin.take().unwrap();
    // O player pode bloquear o pipe durante a abertura da janela e a sincronização.
    // Não suspender a leitura dos datagramas nem o relógio de reparos nesse período.
    let (frames, mut pending) = tokio::sync::mpsc::channel::<Vec<u8>>(1024);
    let writer = tokio::spawn(async move {
        while let Some(block) = pending.recv().await {
            timeout(Duration::from_secs(3), input.write_all(&block)).await??;
        }
        Ok::<_, anyhow::Error>(())
    });
    let start = Instant::now();
    let mut tick = interval(Duration::from_millis(3));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut r = Receiver::default();
    let requested = if nearby
        && !headless
        && !shared
        && std::env::var("STREAM_NEARBY_EXTRAS").as_deref() == Ok("1")
    {
        crate::extras::flags()
    } else {
        0
    };
    let extras = if requested != 0 {
        status("negotiating");
        auth.write_all(&[3, requested]).await?;
        let mut response = [0];
        timeout(AUTH, ctrl.read_exact(&mut response)).await??;
        ensure!(response[0] & !requested == 0 && requested & 4 == response[0] & 4);
        status(&format!("accepted {}", response[0]));
        response[0]
    } else {
        auth.write_all(&[2]).await?;
        0
    };
    let channel = crate::extras::channel(&c, false, extras, None);
    tokio::pin!(channel);
    let mut ordered = if desktop {
        let mut stream = timeout(AUTH, c.open_uni()).await??;
        stream.write_all(&[0; 24]).await?;
        Some(stream)
    } else {
        None
    };
    status("connected");
    let mut role = if shared {
        let (mut reply, mut roles) = timeout(AUTH, c.accept_bi()).await??;
        let mut first = [0u8; 16];
        timeout(AUTH, roles.read_exact(&mut first)).await??;
        ensure!(first == [0; 16], "sala exige entrada como observador");
        reply.write_all(&first).await?;
        if nearby && !headless {
            status("room-observer");
        }
        Some((reply, roles))
    } else {
        None
    };
    let mut ticket = shared.then_some([0u8; 16]);
    let mut incoming = [0u8; 16];
    let mut received = 0;
    let mut video = if reliable {
        Some(timeout(AUTH, c.accept_uni()).await??)
    } else {
        None
    };
    let mut video_buf = [0; 16384];
    let mut end = None;
    health.stage(Stage::Receive);
    let mut report = 1000;
    #[cfg(target_os = "macos")]
    let (mut last_report_ms, mut last_bytes) = (0u64, 0u64);
    let mut sequence = 0u32;
    let mut heard = false;
    let done = async {
        let mut count = [0; 4];
        ctrl.read_exact(&mut count).await.map(|_| count)
    };
    tokio::pin!(done);
    loop {
        tokio::select! {
            exit=player.wait()=>{
                let exit=exit?;
                if (nearby || std::env::var("STREAM_UI_VIEW").as_deref() == Ok("1"))
                    && exit.success()
                {
                    // The endpoint must outlive the close packet on short-lived runtimes.
                    status("player-closed");
                    ep.close(0u32.into(),b"viewer left");
                    let _=timeout(Duration::from_millis(350),ep.wait_idle()).await;
                    health.success();
                    return Ok(r.stats);
                }
                anyhow::bail!("player encerrado {exit}")
            }
            result=&mut channel=>{result?; anyhow::bail!("canal encerrado")},
            grant=async{role.as_mut().unwrap().1.read(&mut incoming[received..]).await},if role.is_some()=>{
                let Some(n)=grant? else{
                    role=None;ticket=Some([0;16]);
                    if nearby && !headless {status("room-observer");}
                    continue
                };
                received+=n;
                if received==16{
                    if ticket!=Some(incoming){
                        eprintln!("controle_ativo={}",incoming!=[0;16]);
                        if nearby && !headless {status(if incoming==[0;16] {"room-observer"}else{"room-control"});}
                    }
                    ticket=Some(incoming);received=0;
                    role.as_mut().unwrap().0.write_all(&incoming).await?;
                }
            }
            d = c.read_datagram() => {
                let d = d?;
                #[cfg(target_os="macos")]
                if d.len()==8 && d[4]==8 && d[5]<4 && desktop {
                    if let Some(socket)=feedback.as_ref(){let _=socket.send(&d[5..]);}
                    continue
                }
                #[cfg(windows)] if d.get(4)==Some(&8){pads.receive(&d)?;continue}
                if matches!(d.get(4),Some(2|13|14)) {
                    if !heard && !headless && std::env::var("STREAM_LISTEN").as_deref()==Ok("1") {
                        status("sound-received");
                        heard = true;
                    }
                    audio.receive(&d)
                }
                else if rtp_enabled {if let Some(shard)=rtp.unwrap(&d){r.push(shard)}}
                else if !reliable {r.push(&d)}
            }
            read=async{controls.as_mut().unwrap().read(&mut state[have..]).await},if controls.is_some()=>{
                let n=read?;
                if n==0{controls=None}else{
                    have+=n;
                    if have==state.len(){
                        if state[4]==10 {audio.mute(state[17]!=0);}
                        if let Some(channel)=ordered.as_mut(){
                            match state[4] {
                                7=>c.send_datagram(bytes::Bytes::copy_from_slice(&state[..19]))?,
                                10|16|17=>timeout(Duration::from_millis(500),channel.write_all(&state)).await??,
                                15=>{},
                                _=>anyhow::bail!("evento de desktop inválido"),
                            }
                        }else{
                            ensure!(matches!(state[4],10|15),"evento local inválido");
                            crate::room::input(&c,ticket,&state)?;
                        }
                        have=0;
                    }
                }
            }
            chunk=async {video.as_mut().unwrap().read(&mut video_buf).await},if video.is_some()=>{
                if let Some(n)=chunk?{
                    frames.try_send(video_buf[..n].to_vec()).context("player sobrecarregado")?;
                    r.stats.bytes+=n as u64;
                    r.stats.delivered=r.stats.bytes.div_ceil(SIZE as u64)as u32;
                }else{video=None;}
            }
            v = &mut done, if end.is_none() && video.is_none() => {
                ok = v?;
                if reliable{ensure!(r.stats.delivered==u32::from_be_bytes(ok));break;}
                r.finish(u32::from_be_bytes(ok));
                end = Some(Instant::now());
            }
            _ = tick.tick() => {
                #[cfg(windows)]
                pads.tick(&c,ticket)?;
                #[cfg(windows)]
                if let Some(packet) = pad.poll() { crate::room::input(&c,ticket,&packet)?; }
            }
        }
        let now = start.elapsed().as_millis() as u64;
        let force = end.is_some_and(|t| {
            t.elapsed() >= Duration::from_millis(500)
                || r.stats.delivered + r.stats.lost >= u32::from_be_bytes(ok)
        });
        if force {
            r.finish(u32::from_be_bytes(ok))
        }
        let (out, nack) = r.drain(now, force);
        if let Some(id) = nack {
            c.send_datagram(id.to_be_bytes().to_vec().into())?;
        }
        if !out.is_empty() {
            for block in out.chunks(SIZE) {
                frames
                    .try_send(block.to_vec())
                    .context("Player sem capacidade para acompanhar a transmissão")?;
            }
        }
        if now >= report {
            sequence = sequence.wrapping_add(1);
            c.send_datagram(crate::adaptive::feedback(sequence, &r.stats))?;
            #[cfg(target_os = "macos")]
            if let Some(socket) = stats_tx.as_ref() {
                let dt_ms = now.saturating_sub(last_report_ms).max(1);
                let delta_bytes = r.stats.bytes.saturating_sub(last_bytes);
                let kbps = (delta_bytes.saturating_mul(8) / dt_ms).min(u32::MAX as u64) as u32;
                last_report_ms = now;
                last_bytes = r.stats.bytes;
                let rtt_us = c.rtt().as_micros().min(u32::MAX as u128) as u32;
                let mut payload = [0u8; 28];
                payload[0..4].copy_from_slice(&rtt_us.to_be_bytes());
                payload[4..8].copy_from_slice(&kbps.to_be_bytes());
                payload[8..12].copy_from_slice(&r.stats.delivered.to_be_bytes());
                payload[12..16].copy_from_slice(&r.stats.lost.to_be_bytes());
                payload[16..20].copy_from_slice(&r.stats.recovered.to_be_bytes());
                payload[20..24].copy_from_slice(&r.stats.nacks.to_be_bytes());
                payload[24..28].copy_from_slice(&r.stats.late.to_be_bytes());
                let _ = socket.send(&payload);
            }
            eprintln!("{} ms RTT {:?} {:?}", now, c.rtt(), r.stats);
            report = now + 1000
        }
        if force {
            break;
        }
    }
    if rtp_enabled {
        eprintln!(
            "RTP1 duplicates={} reordered={}",
            rtp.duplicates, rtp.reordered
        )
    }
    health.stage(Stage::Shutdown);
    drop(frames);
    writer.await??;
    ensure!(
        timeout(AUTH, player.wait())
            .await
            .context("prazo para drenar o player")??
            .success(),
        "decodificação falhou"
    );
    auth.write_all(&[1]).await?;
    auth.finish()?;
    let _ = timeout(Duration::from_millis(500), auth.stopped()).await;
    health.success();
    Ok(r.stats)
}
pub async fn check() -> Result<()> {
    let (ep, invite, key) = server("127.0.0.1:0".parse()?)?;
    let addr = ep.local_addr()?;
    let server = async { send(ep.accept().await.unwrap().await?, key, "demo").await };
    let (sent, stats) = timeout(Duration::from_secs(30), async {
        tokio::try_join!(server, client(addr, &invite, true))
    })
    .await??;
    println!("{}", serde_json::to_string(&stats)?);
    ensure!(stats.delivered == sent && stats.bytes > 0 && stats.lost == 0);
    Ok(())
}

#[tokio::test]
async fn wrong_invite_is_rejected_before_capture() {
    let (ep, invite, mut key) = server("127.0.0.1:0".parse().unwrap()).unwrap();
    key[0] ^= 1;
    let addr = ep.local_addr().unwrap();
    let server = async { send(ep.accept().await.unwrap().await.unwrap(), key, "invalid").await };
    let (a, b) = tokio::join!(server, client(addr, &invite, true));
    assert_eq!(a.unwrap_err().to_string(), "convite inválido");
    assert!(b.is_err());
}

#[tokio::test]
async fn invitation_cannot_enable_desktop_input() -> Result<()> {
    let (ep, invite, _) = server("127.0.0.1:0".parse()?)?;
    let addr = ep.local_addr()?;
    let host = async {
        let c = ep.accept().await.unwrap().await?;
        let (mut tx, mut rx) = c.accept_bi().await?;
        rx.read_exact(&mut [0; 36]).await?;
        tx.write_all(b"DTP1STR2").await?;
        c.closed().await;
        Ok::<_, anyhow::Error>(())
    };
    let (sent, result) = timeout(AUTH, async {
        tokio::join!(host, client(addr, &invite, false))
    })
    .await?;
    sent?;
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("requer acesso pareado")
    );
    Ok(())
}

#[cfg(all(test, debug_assertions))]
#[tokio::test]
async fn demo_catalog_is_loopback_only() -> Result<()> {
    for ip in ["0.0.0.0:0", "[::]:0", "192.0.2.1:0"] {
        assert_eq!(
            demo_text(ip.parse()?).await.unwrap_err().to_string(),
            "demo-text exige loopback"
        );
        let error = demo_catalog(ip.parse()?).await.unwrap_err();
        assert_eq!(error.to_string(), "demo-catalog exige loopback");
    }
    Ok(())
}

#[tokio::test]
async fn idr_burst_and_reconnect_do_not_replay_commands() -> Result<()> {
    let source = Refresh::default();
    source.notify_one();
    let mut first = source.subscribe().unwrap();
    assert!(!first.has_changed()?);
    assert!(source.subscribe().is_none());
    for _ in 0..1000 {
        source.notify_one();
    }
    assert!(first.has_changed()?);
    let requested = *first.borrow_and_update();
    assert!(!first.has_changed()?);
    let mut limit = crate::policy::IdrLimit::default();
    let mut encoder = Vec::new();
    request_idr(&mut encoder, &mut limit, requested).await?;
    for _ in 0..1000 {
        request_idr(&mut encoder, &mut limit, requested).await?;
    }
    assert_eq!(encoder, b"I");
    source.notify_one();
    assert!(first.has_changed()?);
    drop(first);
    source.notify_one();
    let mut next = source.subscribe().unwrap();
    assert!(!next.has_changed()?);
    source.notify_one();
    assert!(next.has_changed()?);
    let requested = *next.borrow_and_update();
    let mut next_encoder = Vec::new();
    request_idr(
        &mut next_encoder,
        &mut crate::policy::IdrLimit::default(),
        requested,
    )
    .await?;
    assert_eq!(next_encoder, b"I");
    Ok(())
}

#[tokio::test]
async fn idr_failed_pipe_does_not_count_as_written() -> Result<()> {
    let (mut writer, reader) = tokio::io::duplex(1);
    drop(reader);
    let mut limit = crate::policy::IdrLimit::default();
    let now = Instant::now();
    assert!(request_idr(&mut writer, &mut limit, now).await.is_err());
    assert!(limit.allows(now));
    let mut encoder = Vec::new();
    request_idr(&mut encoder, &mut limit, now).await?;
    assert_eq!(encoder, b"I");
    assert!(!limit.allows(now));
    Ok(())
}

#[test]
fn cp2_authenticate_and_cp1_backward_compat() {
    use crate::pair::Grants::Desktop;
    let keys = [([7; 32], Desktop)];
    let mut cp1 = [7; 36];
    cp1[..4].copy_from_slice(&[b'C', b'P', b'1', 0]);
    assert!(authenticate(&cp1, &keys).unwrap() == Desktop);
    let mut cp2 = [7; 36];
    cp2[..4].copy_from_slice(&[b'C', b'P', b'2', 1]);
    assert!(authenticate(&cp2, &keys).unwrap() == Desktop);
    let mut bad = [7; 36];
    bad[..4].copy_from_slice(&[b'C', b'P', b'9', 0]);
    assert!(authenticate(&bad, &keys).is_err());
}
