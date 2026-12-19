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
pub static REFRESH: tokio::sync::Notify = tokio::sync::Notify::const_new();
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
    Ok((Endpoint::server(config, addr)?, invite, secret))
}
async fn send(c: Connection, secret: [u8; 32], mode: &str) -> Result<u32> {
    send_allowed(c, secret, mode, crate::pair::Grants::Voice).await
}
async fn send_allowed(
    c: Connection,
    secret: [u8; 32],
    mode: &str,
    grants: crate::pair::Grants,
) -> Result<u32> {
    let (mut ctrl, mut auth) = timeout(AUTH, c.accept_bi()).await??;
    let mut hello = [0; 36];
    timeout(AUTH, auth.read_exact(&mut hello)).await??;
    ensure!(
        (&hello[..4] == VERSION || &hello[..4] == b"MIC1" || &hello[..3] == b"CP1")
            && bool::from(secret.ct_eq(&hello[4..])),
        "convite inválido"
    );
    ensure!(c.max_datagram_size().unwrap_or(0) >= SIZE + 11);

    #[cfg(windows)]
    let mut game = crate::controls::Game::new(mode != "demo" && grants.input());
    #[cfg(windows)]
    let touch = &hello[..3] == b"CP1"
        && hello[3] & 128 != 0
        && std::env::var("STREAM_TOUCH").as_deref() == Ok("1");
    #[cfg(windows)]
    let ink = &hello[..3] == b"CP1"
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
    #[cfg(target_os = "macos")]
    let mut mac_input = crate::apple::Input::new(mode != "demo" && grants.input())?;
    let mut watchdog = interval(Duration::from_millis(20));

    let caps = &hello[..3] == b"CP1";
    let wants_mic = if caps {
        hello[3] & 8 != 0
    } else {
        &hello[..4] == b"MIC1"
    };
    let (encoder, ten) = media::selection(mode, if caps { hello[3] } else { 3 });
    let mkv = encoder.starts_with("av1_");
    let reliable = std::env::var("STREAM_RELIABLE").as_deref() == Ok("1");
    let raw = media::raw_video(mode)
        && !(caps && hello[3] & 64 != 0)
        && !ten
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
    ctrl.write_all(header).await?;
    let microphone = wants_mic
        && grants.microphone()
        && mode != "demo"
        && std::env::var_os("STREAM_MIC_RETURN").is_some();
    if wants_mic {
        ctrl.write_all(&[u8::from(microphone)]).await?;
    }
    let mut ready = [0; 1];
    timeout(AUTH, auth.read_exact(&mut ready)).await??;
    ensure!(ready == [2], "player não confirmou a sessão");
    let mut audio = crate::audio::Audio::start(
        crate::audio::Route::Direct(c.clone()),
        true,
        mode != "demo",
        microphone,
        caps && hello[3] & 16 != 0,
    )?;
    #[cfg(windows)]
    let mut display = crate::display::Session::begin(mode)?;
    let budget = std::env::var("STREAM_MAX_KBPS").map_or(Ok(0), |v| v.parse::<u32>())?;
    ensure!(
        budget == 0 || (500..=200000).contains(&budget),
        "limite inválido"
    );
    let requested = std::env::var("STREAM_KBPS").map_or(Ok(6000), |v| v.parse::<u32>())?;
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
    let (mut child, _capture) = media::source(
        mode,
        encoder,
        ten,
        raw,
        &crate::audio::Route::Direct(c.clone()),
        target,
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
    let mut last_idr = None;
    let (requests, mut nacks) = tokio::sync::mpsc::channel::<bytes::Bytes>(64);
    let priority = async {
        loop {
            tokio::select! {
                _=watchdog.tick()=>{
                    #[cfg(windows)] display.check()?;
                    #[cfg(windows)] game.expire();
                    #[cfg(windows)] pads.tick(&c,None)?;
                }
                _=REFRESH.notified(),if direct=>{
                    if last_idr.is_none_or(|v:Instant|v.elapsed()>=Duration::from_millis(500))
                        && let Some(ch)=command.as_mut(){
                        ch.write_all(b"I").await?;
                        last_idr=Some(Instant::now());
                    }
                }
                data=c.read_datagram()=>{
                    let d=data?;
                    if d.len()==4{let _=requests.try_send(d);continue}
                    if d.len()==17 && d[4]==12 {
                        if let Some((kbps,why))=rate.observe(&d,c.rtt(),Instant::now()) && adaptive && let Some(ch)=command.as_mut(){
                            ch.write_all(format!("B{kbps:06}\n").as_bytes()).await?;
                            eprintln!("adapt_kbps={kbps} motivo={why}");
                        }
                        continue
                    }
                    audio.receive(&d);
                    #[cfg(target_os="macos")]
                    if let Some(input)=mac_input.as_mut(){input.deliver(&d).await?;}
                    #[cfg(windows)] if d.get(4)!=Some(&15)||touch{game.receive(if d.len()==24 && d[4]==10 && !ink{&d[..18]}else{&d});}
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
                            timeout(Duration::from_secs(2),s.write_all(&buf[..filled])).await??;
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
    tokio::select! {r=media=>r?,r=priority=>r?}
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
        timeout(AUTH, s.stopped()).await??;
    }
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
    }).await??;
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
    for generation in 0..4 {
        eprintln!("client_generation={generation}");
        match client(addr, key, verify).await {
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
pub async fn host(addr: SocketAddr, mode: &str) -> Result<()> {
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
    let count = if std::env::var("STREAM_UI_VIEW").as_deref() == Ok("1") {
        println!("connecting");
        send_allowed(c, key, mode, crate::pair::Grants::View).await?
    } else {
        send(c, key, mode).await?
    };
    println!("{count} blocos enviados");
    Ok(())
}
pub async fn client(addr: SocketAddr, invite: &str, headless: bool) -> Result<Stats> {
    use crate::health::{Session, Stage};
    let mut health = Session::start("client", Stage::Authenticate);
    let (cert, key) = invite.trim().split_once('.').context("convite inválido")?;
    let key = B64.decode(key)?;
    ensure!(key.len() == 32);
    let mut roots = rustls::RootCertStore::empty();
    roots.add(CertificateDer::from(B64.decode(cert)?))?;
    let mut ep = Endpoint::client(
        if addr.is_ipv4() {
            "0.0.0.0:0"
        } else {
            "[::]:0"
        }
        .parse()?,
    )?;
    ep.set_default_client_config(ClientConfig::with_root_certificates(Arc::new(roots))?);
    let c = timeout(AUTH, ep.connect(addr, "stream.local")?).await??;
    let (mut auth, mut ctrl) = c.open_bi().await?;
    let want_mic = !headless && std::env::var("STREAM_MIC").as_deref() == Ok("1");
    let magic = media::capabilities()
        .map(|m| [67, 80, 49, m | (u8::from(want_mic) << 3)])
        .unwrap_or(if want_mic { *b"MIC1" } else { *b"STR2" });
    auth.write_all(&magic).await?;
    auth.write_all(&key).await?;
    let mut ok = [0; 4];
    timeout(AUTH, ctrl.read_exact(&mut ok)).await??;
    let shared = &ok == b"OBS1";
    let reliable = matches!(&ok, b"OBS1" | b"RTS1" | b"RMK1" | b"RAU1" | b"RAW1");
    let mut rtp = engine::rtp::Receiver::default();
    let rtp_enabled = &ok == b"RTP1";
    ensure!(rtp_enabled || reliable || ok == VERSION || &ok == b"MKV1");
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
    let mut player = media::sink(
        headless,
        matches!(&ok, b"MKV1" | b"RMK1"),
        &ok == b"RAU1",
        &ok == b"RAW1",
        microphone,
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
    auth.write_all(&[2]).await?;
    let mut role = if shared {
        let (mut reply, mut roles) = timeout(AUTH, c.accept_bi()).await??;
        let mut first = [0u8; 16];
        timeout(AUTH, roles.read_exact(&mut first)).await??;
        ensure!(first == [0; 16], "sala exige entrada como observador");
        reply.write_all(&first).await?;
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
    let mut sequence = 0u32;
    let done = async {
        let mut count = [0; 4];
        ctrl.read_exact(&mut count).await.map(|_| count)
    };
    tokio::pin!(done);
    loop {
        tokio::select! {
            grant=async{role.as_mut().unwrap().1.read(&mut incoming[received..]).await},if role.is_some()=>{
                let Some(n)=grant? else{role=None;ticket=Some([0;16]);continue};
                received+=n;
                if received==16{
                    if ticket!=Some(incoming){eprintln!("controle_ativo={}",incoming!=[0;16]);}
                    ticket=Some(incoming);received=0;
                    role.as_mut().unwrap().0.write_all(&incoming).await?;
                }
            }
            d = c.read_datagram() => {
                let d = d?;
                #[cfg(windows)] if d.get(4)==Some(&8){pads.receive(&d)?;continue}
                if matches!(d.get(4),Some(2|13|14)) { audio.receive(&d) }
                else if rtp_enabled {if let Some(shard)=rtp.unwrap(&d){r.push(shard)}}
                else if !reliable {r.push(&d)}
            }
            read=async{controls.as_mut().unwrap().read(&mut state[have..]).await},if controls.is_some()=>{
                let n=read?;
                if n==0{controls=None}else{
                    have+=n;
                    if have==state.len(){
                        ensure!(matches!(state[4],10|15),"evento local inválido");
                        audio.mute(state[17]!=0);
                        crate::room::input(&c,ticket,&state)?;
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
                if let Some(status) = player.try_wait()? { anyhow::bail!("player encerrado {status}") }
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
        timeout(AUTH, player.wait()).await??.success(),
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
