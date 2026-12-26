mod input;
mod opus_ts;
mod password;
mod rfd;
mod ts;
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use quinn::{ClientConfig, Connection, Endpoint};
use std::{
    ffi::{CStr, c_char, c_void},
    net::{Ipv4Addr, SocketAddr},
    sync::{Arc, OnceLock},
    time::Duration,
};
use tokio::{
    net::UdpSocket,
    sync::{Notify, mpsc},
    time::{MissedTickBehavior, interval, timeout},
};
const WAIT: Duration = Duration::from_secs(6);
const SEARCH: &[u8] = b"STREAM-NEARBY-1";
const HELLO: &[u8] = b"STREAM-CERT-1";
const OVERFLOW: &str = "Os comandos acumularam sem sair do aparelho. Teclas e botões foram soltos e a sessão foi encerrada.";
type Event = extern "C" fn(*mut c_void, i32, *const u8, i32) -> i32;
type Emit<'a> = dyn Fn(i32, &[u8]) -> bool + 'a;
type Voice = [i16; 240];
type Extra = (u8, Vec<u8>);
const MICROPHONE: u8 = 1;
const CAMERA: u8 = 2;

#[derive(Default)]
struct Control {
    stop: Notify,
    revoked: std::sync::atomic::AtomicU8,
    keys: std::sync::Mutex<input::Keys>,
    profile: std::sync::Mutex<Option<StreamProfile>>,
    device: std::sync::Mutex<password::Device>,
    keyframe: Notify,
}
impl Control {
    fn allowed(&self, sensor: u8) -> bool {
        self.revoked.load(std::sync::atomic::Ordering::Acquire) & sensor == 0
    }
}

pub struct Session {
    text: mpsc::Sender<Extra>,
    outgoing: std::sync::Mutex<Option<mpsc::Receiver<Extra>>>,
    voice: mpsc::Sender<Voice>,
    capture: std::sync::Mutex<Option<mpsc::Receiver<Voice>>>,
    control: Control,
    input: input::Sender,
    rx: std::sync::Mutex<Option<input::Receiver>>,
}
use stream_access::{
    lan::{bind_for, destination, local},
    profile::{FLAG_ADAPTIVE, FLAG_FRAME_DATAGRAM, FLAG_LOW_LATENCY, StreamProfile},
    sequence::Arrival,
};
/// Full HD at 60, automatic rate.
fn default_profile() -> StreamProfile {
    StreamProfile {
        width: 1920,
        height: 1080,
        flags: FLAG_ADAPTIVE | FLAG_LOW_LATENCY | FLAG_FRAME_DATAGRAM,
        ..Default::default()
    }
}
fn chosen_profile(width: u16, height: u16, fps: u16, kbps: u32) -> StreamProfile {
    StreamProfile {
        width,
        height,
        fps,
        kbps,
        ..default_profile()
    }
    .validate()
    .unwrap_or_else(|_| default_profile())
}
/// The next word of the host, or why it refused this session.
async fn greeting(ctrl: &mut quinn::RecvStream) -> Result<[u8; 4]> {
    let mut word = [0; 4];
    timeout(WAIT, ctrl.read_exact(&mut word)).await??;
    let refusal = match &word {
        b"REV0" => "O computador removeu este aparelho. Conecte de novo com um código.",
        b"CAP0" => "O Mac está sem permissão de Gravação de Tela.",
        b"ACC0" => "O Mac está sem permissão de Acessibilidade para ser controlado.",
        b"ENC0" => "O computador não conseguiu capturar a tela.",
        b"BSY0" => "O computador já está em uma sessão com outro aparelho.",
        b"DSP0" => "O monitor escolhido não está disponível no computador.",
        b"LIM0" => "O computador chegou ao limite de 16 aparelhos.",
        _ => return Ok(word),
    };
    anyhow::bail!(refusal)
}
/// The parts of the desktop client transport that matter to receive video in datagrams.
fn transport() -> quinn::TransportConfig {
    let mut transport = quinn::TransportConfig::default();
    let mut bbr = quinn::congestion::BbrConfig::default();
    bbr.initial_window(512 * 1024);
    transport.congestion_controller_factory(Arc::new(bbr));
    transport.initial_mtu(1200);
    transport.min_mtu(1200);
    let mut mtu = quinn::MtuDiscoveryConfig::default();
    mtu.upper_bound(1400);
    transport.mtu_discovery_config(Some(mtu));
    transport.datagram_receive_buffer_size(Some(2 * 1024 * 1024));
    transport.keep_alive_interval(Some(Duration::from_secs(1)));
    transport
}
async fn discover(emit: &Emit<'_>) -> Result<()> {
    let socket = UdpSocket::bind("0.0.0.0:0").await?;
    socket.set_broadcast(true)?;
    let mut found = std::collections::HashSet::new();
    let mut buf = [0; 100];
    for _ in 0..2 {
        socket.send_to(SEARCH, (Ipv4Addr::BROADCAST, 4344)).await?;
        let _ = timeout(Duration::from_millis(650), async {
            while let Ok((n, peer)) = socket.recv_from(&mut buf).await {
                if let SocketAddr::V4(a) = peer
                    && local(peer)
                    && a.port() == 4344
                    && &buf[..n] == SEARCH
                    && found.insert(*a.ip())
                {
                    emit(1, a.ip().to_string().as_bytes());
                    if found.len() >= 128 {
                        break;
                    }
                }
            }
        })
        .await;
    }
    Ok(())
}
async fn dial(addr: SocketAddr, cert: Vec<u8>) -> Result<(Endpoint, Connection)> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert.into())?;
    let mut ep = Endpoint::client(bind_for(addr))?;
    let mut config = ClientConfig::with_root_certificates(Arc::new(roots))?;
    config.transport_config(Arc::new(transport()));
    ep.set_default_client_config(config);
    let c = timeout(WAIT, ep.connect(addr, "stream.local")?).await??;
    Ok((ep, c))
}
async fn lookup(addr: SocketAddr) -> Result<Vec<u8>> {
    ensure!(addr.port() == 4343);

    let s = UdpSocket::bind(bind_for(addr)).await?;
    s.connect((addr.ip(), 4344)).await?;
    let mut buf = [0; 1200];
    for _ in 0..3 {
        s.send(HELLO).await?;
        let Ok(Ok(n)) = timeout(Duration::from_millis(600), s.recv(&mut buf)).await else {
            continue;
        };
        let response = buf[..n].strip_prefix(HELLO).context("Resposta inválida")?;
        ensure!(response.len() > 1 && response[0] <= 1);
        return Ok(response.to_vec());
    }
    anyhow::bail!(
        "Sem resposta. Confira o IP, a rede e o compartilhamento. De fora de casa, o roteador precisa encaminhar UDP 4343 e 4344."
    )
}
async fn pair(addr: SocketAddr, emit: &Emit<'_>) -> Result<String> {
    let response = lookup(addr).await?;
    let cert = &response[1..];
    let (_ep, c) = dial(addr, cert.to_vec()).await?;
    let (mut tx, mut rx) = c.open_bi().await?;
    tx.write_all(b"JOIN").await?;
    let mut code = [0; 4];
    c.export_keying_material(&mut code, b"EXPORTER-stream-pair-v1", b"")
        .map_err(|_| anyhow::anyhow!("Canal indisponível"))?;
    emit(
        2,
        format!("{:06}", u32::from_be_bytes(code) % 1_000_000).as_bytes(),
    );
    let mut key = [0; 32];
    timeout(Duration::from_secs(60), rx.read_exact(&mut key))
        .await
        .context("Pedido expirado")?
        .context("Pedido recusado ou encerrado")?;
    let token = format!("{}.{}", B64.encode(cert), B64.encode(key));
    ensure!(emit(3, token.as_bytes()), "Falha ao guardar o vínculo");
    tx.write_all(&[1]).await?;
    let mut ok = [0; 2];
    timeout(WAIT, rx.read_exact(&mut ok)).await??;
    ensure!(&ok == b"OK");
    c.close(0u32.into(), b"paired");
    Ok(token)
}
fn valid_text(data: &[u8]) -> bool {
    (1..=16384).contains(&data.len()) && !data.contains(&0) && std::str::from_utf8(data).is_ok()
}
async fn exchange(
    c: &Connection,
    mut outgoing: mpsc::Receiver<Extra>,
    allowed: u8,
    control: &Control,
    emit: &Emit<'_>,
) -> Result<()> {
    if allowed == 0 {
        return std::future::pending().await;
    }
    let (mut tx, mut rx) = timeout(WAIT, c.open_bi()).await??;
    tx.write_all(b"EXT1").await?;
    let send = async {
        while let Some((kind, data)) = outgoing.recv().await {
            if allowed & kind == 0 || (matches!(kind, 2 | 8) && !control.allowed(CAMERA)) {
                continue;
            }
            tx.write_all(&[kind]).await?;
            tx.write_all(&(data.len() as u16).to_be_bytes()).await?;
            tx.write_all(&data).await?;
        }
        Ok::<(), anyhow::Error>(())
    };
    let receive = async {
        loop {
            let mut header = [0; 3];
            rx.read_exact(&mut header).await?;
            let n = u16::from_be_bytes([header[1], header[2]]) as usize;
            ensure!(
                allowed & header[0] != 0
                    && match header[0] {
                        1 => (1..=16384).contains(&n),
                        16 => (2..=4096).contains(&n),
                        _ => false,
                    }
            );
            let mut text = vec![0; n];
            timeout(WAIT, rx.read_exact(&mut text)).await??;
            ensure!(valid_text(&text));
            emit(if header[0] == 1 { 14 } else { 18 }, &text);
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    tokio::select! {r=send=>r,r=receive=>r}
}
async fn run(
    address: &str,
    saved: &str,
    input: input::Receiver,
    voice: mpsc::Receiver<Voice>,
    outgoing: mpsc::Receiver<Extra>,
    control: &Control,
    emit: &Emit<'_>,
) -> Result<()> {
    // Keep the endpoint alive long enough for the authenticated close to leave
    // this short-lived Tokio runtime, even when a media stream is blocked.
    let live = LiveSession {
        control,
        endpoint: OnceLock::new(),
        media: OnceLock::new(),
    };
    let overflow = input.overflow();
    let active = exchange_media(address, saved, input, voice, outgoing, &live, emit);
    tokio::pin!(active);
    tokio::select! {
        biased;
        _ = control.stop.notified() => {
            if let Some(ep) = live.endpoint.get() {
                ep.close(0u32.into(), b"viewer left");
                let _ = timeout(Duration::from_millis(350),ep.wait_idle()).await;
            }
            Ok(())
        }
        _ = overflow.wait() => {
            // Give the session a moment to release. A writer stuck behind a dead link must
            // not hide the reason: closing also makes the computer let go of everything.
            let _ = timeout(Duration::from_millis(350), &mut active).await;
            if let Some(ep) = live.endpoint.get() {
                ep.close(0u32.into(), b"input overflow");
                let _ = timeout(Duration::from_millis(350),ep.wait_idle()).await;
            }
            anyhow::bail!(OVERFLOW)
        }
        result = &mut active => {
            if result.is_err() && retryable(live.media.get().and_then(quinn::Connection::close_reason)) {
                emit(23, b"retry");
            }
            result
        },
    }
}
struct LiveSession<'a> {
    control: &'a Control,
    endpoint: OnceLock<Endpoint>,
    media: OnceLock<quinn::Connection>,
}

fn retryable(reason: Option<quinn::ConnectionError>) -> bool {
    matches!(
        reason,
        Some(quinn::ConnectionError::TimedOut | quinn::ConnectionError::Reset)
    )
}

/// A packet as the computer expects it: in a shared room the ticket goes first.
fn ticketed(ticket: Option<&[u8; 16]>, p: &[u8; 24]) -> Vec<u8> {
    let mut packet = Vec::with_capacity(40);
    packet.extend_from_slice(ticket.map_or(&[], |t| &t[..]));
    packet.extend_from_slice(p);
    packet
}

async fn exchange_media(
    address: &str,
    saved: &str,
    mut input: input::Receiver,
    mut voice: mpsc::Receiver<Voice>,
    outgoing: mpsc::Receiver<Extra>,
    live: &LiveSession<'_>,
    emit: &Emit<'_>,
) -> Result<()> {
    if address.is_empty() {
        return discover(emit).await;
    }
    let addr = destination(address).context("Use um endereço IPv4 ou IPv6 válido")?;
    let token = if saved.is_empty() {
        pair(addr, emit).await?
    } else if let Some(typed) = saved.strip_prefix("hp:") {
        let device = live.control.device.lock().unwrap().clone();
        password::enter(addr, typed, &device, emit).await?
    } else {
        saved.to_owned()
    };
    ensure!(token.len() <= 4096);
    let password = token.strip_prefix("pw:");
    let (cert, mut key) = if password.is_some() {
        (lookup(addr).await?[1..].to_vec(), Vec::new())
    } else {
        let (cert, key) = token.split_once('.').context("Convite inválido")?;
        let key = B64.decode(key)?;
        ensure!(key.len() == 32);
        (B64.decode(cert)?, key)
    };
    let (ep, c) = dial(addr, cert)
        .await
        .context("Conexão recusada. Confira a identidade e o endereço do computador.")?;
    let _ = live.endpoint.set(ep);
    if let Some(pass) = password {
        key = stream_access::guest(&c, pass, false)
            .await
            .context("Senha incorreta ou expirada. Confira no computador se o acesso por senha está ativo.")?
            .to_vec();
    }
    let (mut auth, mut ctrl) = c.open_bi().await?;
    let mic = password.is_none() && live.control.allowed(MICROPHONE) && emit(10, b"");
    // Bit 6 requests TS. Clients can independently opt into HEVC Main.
    let hevc = emit(21, b"");
    // Guests keep CP1: only a paired device chooses the picture.
    let profile = password.is_none().then(|| {
        let chosen = *live.control.profile.lock().unwrap();
        chosen.unwrap_or_else(default_profile)
    });
    let version = if profile.is_some() { b'2' } else { b'1' };
    let caps = 64 | (u8::from(mic) << 3) | u8::from(hevc);
    auth.write_all(&[b'C', b'P', version, caps]).await?;
    auth.write_all(&key).await?;
    if let Some(profile) = profile {
        auth.write_all(&profile.encode()).await?;
    }
    let mut header = greeting(&mut ctrl).await?;
    // A Mac without the Accessibility permission shows its screen but takes no input.
    let view_only = &header == b"VNW1";
    if view_only {
        header = greeting(&mut ctrl).await?;
    }
    let desktop = &header == b"DTP1";
    if desktop {
        header = greeting(&mut ctrl).await?;
    }
    let shared = &header == b"OBS1";
    ensure!(
        !shared || (!desktop && password.is_none()),
        "Sala exige vínculo"
    );
    let rfd = profile.is_some() && &header == b"RFD1";
    ensure!(
        rfd || matches!(&header, b"RTS1" | b"RAU1" | b"OBS1"),
        "Ative STREAM_RELIABLE=1 no host"
    );
    let mut encoder = if mic {
        let mut accepted = [0];
        timeout(WAIT, ctrl.read_exact(&mut accepted)).await??;
        if accepted == [1] && !shared && live.control.allowed(MICROPHONE) {
            emit(11, b"on");
            Some(opus::Encoder::new(
                48000,
                opus::Channels::Mono,
                opus::Application::Voip,
            )?)
        } else {
            emit(11, b"off");
            None
        }
    } else {
        None
    };
    let camera = live.control.allowed(CAMERA) && emit(15, b"");
    let requested = if shared || password.is_some() {
        0
    } else {
        u8::from(emit(12, b""))
            | (10 * u8::from(camera))
            | (16 * u8::from(desktop && emit(16, b"")))
    };
    let accepted = if requested != 0 {
        auth.write_all(&[3, requested]).await?;
        let mut mask = [0];
        timeout(WAIT, ctrl.read_exact(&mut mask)).await??;
        ensure!(mask[0] & !requested == 0);
        for (bit, event) in [(1, 13), (10, 17), (16, 19)] {
            if requested & bit != 0 {
                emit(
                    event,
                    if mask[0] & bit != 0 && (bit != 10 || live.control.allowed(CAMERA)) {
                        b"on"
                    } else {
                        b"off"
                    },
                );
            }
        }
        mask[0]
    } else {
        auth.write_all(&[2]).await?;
        0
    };
    let text = exchange(&c, outgoing, accepted, live.control, emit);
    tokio::pin!(text);
    let mut ordered = if desktop {
        let mut tx = c.open_uni().await?;
        tx.write_all(&[0; 24]).await?;
        Some(tx)
    } else {
        None
    };
    let mut roles = if shared {
        let (mut replies, mut grants) = timeout(WAIT, c.accept_bi()).await??;
        let mut first = [0; 16];
        timeout(WAIT, grants.read_exact(&mut first)).await??;
        ensure!(first == [0; 16], "A sala precisa iniciar em observação");
        replies.write_all(&first).await?;
        Some((replies, grants))
    } else {
        None
    };
    let mut ticket = [0; 16];
    let mut incoming = [0; 16];
    let mut offset = 0;
    emit(
        4,
        if shared || view_only {
            b"Observador"
        } else if desktop {
            b"Desktop"
        } else {
            b"Tela"
        },
    );
    let _ = live.media.set(c.clone());
    let mut video = if rfd {
        None
    } else {
        Some(timeout(Duration::from_secs(15), c.accept_uni()).await??)
    };
    let mut frames = rfd.then(rfd::Video::new);
    // RFD1 has no video stream to close: the host ends by sending how many frames it sent.
    let mut done = Box::pin(async {
        let mut count = [0; 4];
        ctrl.read_exact(&mut count)
            .await
            .map(|_| u32::from_be_bytes(count))
    });
    let mut total = None;
    let mut buf = [0; 32768];
    let mut ts = ts::Demux::default();
    let play = |pcm: &[i16]| {
        // Both mobile targets use native little-endian signed PCM.
        let bytes =
            unsafe { std::slice::from_raw_parts(pcm.as_ptr().cast(), std::mem::size_of_val(pcm)) };
        emit(6, bytes);
    };
    let mut audio = opus::Decoder::new(48000, opus::Channels::Stereo)?;
    let mut samples = [0i16; 11520];
    let mut sound = stream_access::sequence::Sequence::default();
    let mut stats = interval(Duration::from_secs(1));
    let mut beat = interval(input::KEEPALIVE);
    beat.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut seq = 0u32;
    let mut sample_start = std::time::Instant::now();
    let mut video_bytes = 0u64;
    let mut quality = stream_access::quality::Receiver::default();
    let mut mic_seq = 0u32;
    let mut held = 0u8;
    let mut pointer = [0u8; 24];
    let mut mouse = input::Pointer::default();
    let mut rest = input::Rest::default();
    // The phone only reports changes; repeats and keep-alives are timed here.
    let mut pads = stream_access::pad::Sender::default();
    loop {
        if !shared || ticket != [0; 16] {
            for state in pads.poll(std::time::Instant::now()) {
                let mut packet = Vec::with_capacity(35);
                if shared {
                    packet.extend_from_slice(&ticket);
                }
                packet.extend_from_slice(&state);
                c.send_datagram(packet.into())?;
            }
        }
        let repeat = pads.wake();
        let wake = frames.as_ref().map(rfd::Video::wake);
        let again = mouse.deadline();
        let hold = rest.deadline();
        tokio::select! {
            ()=async{tokio::time::sleep_until(again.unwrap().into()).await},if again.is_some()=>{
                if let Some(mut p)=mouse.take() {
                    seq=seq.wrapping_add(1);p[..4].copy_from_slice(&seq.to_be_bytes());
                    let _=c.send_datagram(p.to_vec().into());
                    rest.sent(&p,std::time::Instant::now());
                }
            }
            ()=async{tokio::time::sleep_until(hold.unwrap().into()).await},if hold.is_some()&&(!shared||ticket!=[0;16])=>{
                let now=std::time::Instant::now();
                let alive=live.control.keys.lock().unwrap().fresh(now);
                if let Some(mut p)=rest.repeat(alive,now) {
                    seq=seq.wrapping_add(1);p[..4].copy_from_slice(&seq.to_be_bytes());
                    let _=c.send_datagram(ticketed(shared.then_some(&ticket),&p).into());
                    rest.sent(&p,now);
                }
            }
            ()=async{tokio::time::sleep_until(wake.unwrap()).await},if wake.is_some()=>{}
            count=&mut done,if rfd&&total.is_none()=>{total=Some(count?);}
            ()=live.control.keyframe.notified(),if rfd&&total.is_none()=>{
                if let Some(frames)=frames.as_mut() { frames.lost_place(&c); }
            }
            ()=async{tokio::time::sleep_until(repeat.unwrap().into()).await},if repeat.is_some()&&(!shared||ticket!=[0;16])=>{}
            grant=async{roles.as_mut().unwrap().1.read(&mut incoming[offset..]).await},if roles.is_some()=>{
                if let Some(n)=grant? {
                    offset+=n;
                    if offset<16 {continue}
                    timeout(WAIT,roles.as_mut().unwrap().0.write_all(&incoming)).await??;
                    ticket=incoming;
                    offset=0;
                } else {
                    roles=None;
                    ticket=[0;16];
                }
                // Discard snapshots queued before the host transferred control.
                input.clear();
                live.control.keys.lock().unwrap().release();
                held=0;
                rest.clear();
                pads.restart();
                emit(22,if ticket==[0;16]{b"Observador"}else{b"Controle"});
            }
            result=&mut text=>{result?;anyhow::bail!("Canal de texto encerrado")}
            n=async{video.as_mut().unwrap().read(&mut buf).await},if video.is_some()=>{
                let Some(n)=n? else{break};
                video_bytes+=n as u64;
                ts.push(&buf[..n],|f|{emit(5,f);},play)?;
            }
            d=c.read_datagram()=>{
                let d=d?;
                if frames.as_mut().is_some_and(|frames| frames.datagram(&d, emit)) {
                } else if let Some(target) = quality.accept(&d) {
                    emit(24, target.event().as_bytes());
                } else if d.len() == 8 && d[4] == 8 && d[5] < 4 {
                    emit(25, &d[5..]);
                } else if (6..=1100).contains(&d.len()) && d[4]==2
                    && sound.accept(u32::from_be_bytes(d[..4].try_into()?)) != Arrival::Late
                    && let Ok(n)=audio.decode(&d[5..],&mut samples,false){
                    play(&samples[..n*2]);
                }
            }
            Some(pcm)=voice.recv(),if encoder.is_some()=>{
                if !live.control.allowed(MICROPHONE) { continue; }
                let mut packet=[0;1100];
                packet[..4].copy_from_slice(&mic_seq.to_be_bytes());
                packet[4]=3;
                let len=encoder.as_mut().unwrap().encode(&pcm,&mut packet[5..])?;
                if !live.control.allowed(MICROPHONE) { continue; }
                c.send_datagram(packet[..5+len].to_vec().into())?;
                mic_seq=mic_seq.wrapping_add(1);
            }
            next=input.recv()=>{
                let Some(mut p)=next else {
                    seq=seq.wrapping_add(1);
                    if let Some(tx)=ordered.as_mut() {
                        let mut release=[0;24];release[..4].copy_from_slice(&seq.to_be_bytes());release[4]=16;release[5]=2;
                        timeout(WAIT,tx.write_all(&release)).await??;
                        // Closing discards unacknowledged data.
                        tx.finish()?;
                        let _=timeout(Duration::from_millis(250),tx.stopped()).await;
                    } else if pointer[4]==10 && (!shared||ticket!=[0;16]) {
                        pointer[..4].copy_from_slice(&seq.to_be_bytes());pointer[5]=0;pointer[15]=0;
                        let mut packet=if shared {ticket.to_vec()} else {Vec::new()};
                        packet.extend_from_slice(&pointer);
                        c.send_datagram(packet.into())?;
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                    anyhow::bail!(OVERFLOW)
                };
                if p[4] == 10 {
                    pointer=p;
                }
                if p[4] == 7 {
                    pads.set(usize::from(p[5]), p[6..19].try_into()?);
                    continue;
                }
                let now=std::time::Instant::now();
                if p[4]==10 && (!shared||ticket!=[0;16]) && let Some(mut old)=rest.before(&p,now) {
                    seq=seq.wrapping_add(1);old[..4].copy_from_slice(&seq.to_be_bytes());
                    let _=c.send_datagram(ticketed(shared.then_some(&ticket),&old).into());
                }
                seq=seq.wrapping_add(1);p[..4].copy_from_slice(&seq.to_be_bytes());
                if shared {
                    if ticket!=[0;16] && p[4]==10 {
                        c.send_datagram(ticketed(Some(&ticket),&p).into())?;
                        rest.sent(&p,now);
                    }
                } else if let Some(tx)=ordered.as_mut(){
                    // The computer releases everything, so the next snapshot presses again.
                    if p[4]==16 && p[5]==2 {held=0;mouse.cancel();rest.clear();}
                    // Windows desktop mode separates scan codes from pointer snapshots.
                    if p[4]==10 {
                        for (i,key) in [17,30,31,32,57,18,33].into_iter().enumerate(){
                            if (held^p[5]) & (1<<i)!=0 {
                                let mut keypress=[0;24];keypress[4]=16;keypress[5]=(p[5]>>i)&1;keypress[6]=key;
                                timeout(WAIT,tx.write_all(&keypress)).await??;
                            }
                        }
                        held=p[5];
                        if held!=0 {
                            let mut keep=[0;24];keep[4]=16;keep[5]=3;
                            timeout(WAIT,tx.write_all(&keep)).await??;
                        }
                    }
                    // The computer only scrolls for a pointer it heard from a moment ago, and a remote
                    // control or a resting finger may have been quiet for longer than that.
                    if p[4]==17 {
                        let mut here=pointer;
                        here[..4].copy_from_slice(&seq.to_be_bytes());here[4]=10;here[14]=1;
                        mouse.send(&mut here,now);
                        timeout(WAIT,tx.write_all(&here)).await??;
                        rest.sent(&here,now);
                        seq=seq.wrapping_add(1);p[..4].copy_from_slice(&seq.to_be_bytes());
                    }
                    let mut ordered=true;
                    if p[4]==10 {
                        ordered=mouse.send(&mut p,now);
                        // A stalled stream does not hold the movement back.
                        let _=c.send_datagram(p.to_vec().into());
                        rest.sent(&p,now);
                    }
                    if ordered {timeout(WAIT,tx.write_all(&p)).await??;}
                }
                else if p[4]==10 {c.send_datagram(p.to_vec().into())?;rest.sent(&p,now);}
            }
            _=beat.tick(),if ordered.is_some()=>{
                let due=live.control.keys.lock().unwrap().due(held,std::time::Instant::now());
                if due && let Some(tx)=ordered.as_mut() {
                    let mut keep=[0;24];keep[4]=16;keep[5]=3;
                    // Like the desktop client: the datagram gets past a stalled stream,
                    // the stream gets past a lost datagram.
                    let _=c.send_datagram(keep.to_vec().into());
                    timeout(WAIT,tx.write_all(&keep)).await??;
                }
            }
            _=stats.tick()=>{
                emit(7,c.rtt().as_millis().to_string().as_bytes());
                if sound.received>0 {emit(26,sound.summary().as_bytes());}
                if let Some(frames)=frames.as_mut() { video_bytes+=frames.take_bytes(); }
                let ms=sample_start.elapsed().as_millis();
                if ms>=500 {
                    let kbps=u128::from(video_bytes)*8/ms;
                    emit(20,format!("{kbps} kbps").as_bytes());
                    sample_start=std::time::Instant::now();
                    video_bytes=0;
                }
            }
        }
        if let Some(frames) = frames.as_mut()
            && frames.turn(&c, total, emit)?
        {
            break;
        }
    }
    drop(done);
    if !rfd {
        ts.finish(|f| {
            emit(5, f);
        })?;
        timeout(WAIT, ctrl.read_exact(&mut header)).await??;
    }
    auth.write_all(&[1]).await?;
    auth.finish()?;
    let _ = timeout(Duration::from_millis(500), auth.stopped()).await;
    Ok(())
}
#[unsafe(no_mangle)]
pub extern "C" fn stream_new() -> *mut Session {
    let (input, rx) = input::channel();
    let (voice, capture) = mpsc::channel(12);
    let (text, outgoing) = mpsc::channel(4);
    Box::into_raw(Box::new(Session {
        text,
        outgoing: std::sync::Mutex::new(Some(outgoing)),
        voice,
        capture: std::sync::Mutex::new(Some(capture)),
        control: Control::default(),
        input,
        rx: std::sync::Mutex::new(Some(rx)),
    }))
}
/// # Safety
/// All pointers must stay valid for this call. Strings must be NUL terminated.
/// The synchronous callback must copy its data before returning.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stream_run(
    ptr: *mut Session,
    address: *const c_char,
    saved: *const c_char,
    context: *mut c_void,
    event: Event,
) {
    let s = unsafe { &*ptr };
    let emit = |kind, data: &[u8]| event(context, kind, data.as_ptr(), data.len() as i32) == 1;
    let result = (|| -> Result<()> {
        let address = unsafe { CStr::from_ptr(address) }.to_str()?;
        let saved = unsafe { CStr::from_ptr(saved) }.to_str()?;
        let input = s.rx.lock().unwrap().take().context("Sessão já iniciada")?;
        let capture = s
            .capture
            .lock()
            .unwrap()
            .take()
            .context("Áudio indisponível")?;
        let outgoing = s
            .outgoing
            .lock()
            .unwrap()
            .take()
            .context("Texto indisponível")?;
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                run(address, saved, input, capture, outgoing, &s.control, &emit).await
            })
    })();
    if let Err(e) = result {
        emit(8, e.to_string().as_bytes());
    }
}
/// Choose the picture, before `stream_run`. Width or height 0 asks for the size of the computer
/// and `kbps` 0 for the automatic rate. Without this call, or with an invalid value, the session
/// asks for 1920x1080 at 60 fps.
///
/// # Safety
/// Pointer must refer to a live session until this call returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stream_profile(
    ptr: *mut Session,
    width: u16,
    height: u16,
    fps: u16,
    kbps: u32,
) {
    if ptr.is_null() {
        return;
    }
    let s = unsafe { &*ptr };
    *s.control.profile.lock().unwrap() = Some(chosen_profile(width, height, fps, kbps));
}
/// Say how this device appears on the computer, before `stream_run`. `id` has 32 hexadecimal digits
/// kept by the app: a new access with the password replaces the previous one of the same device.
///
/// # Safety
/// Pointer must refer to a live session and the strings must be NUL terminated until this call returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stream_device(ptr: *mut Session, name: *const c_char, id: *const c_char) {
    if ptr.is_null() || name.is_null() || id.is_null() {
        return;
    }
    let (name, id) = unsafe { (CStr::from_ptr(name), CStr::from_ptr(id)) };
    let device = password::Device::new(&name.to_string_lossy(), &id.to_string_lossy());
    *unsafe { &*ptr }.control.device.lock().unwrap() = device;
}
/// The app dropped pictures or its decoder started over: ask the computer for a keyframe.
/// Does nothing while the video comes in a reliable stream.
///
/// # Safety
/// Pointer must refer to a live session until this call returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stream_keyframe(ptr: *mut Session) {
    if ptr.is_null() {
        return;
    }
    unsafe { &*ptr }.control.keyframe.notify_one();
}
/// # Safety
/// Pointer must refer to a live session.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stream_input(
    ptr: *mut Session,
    x: i32,
    y: i32,
    buttons: u8,
    keys: u8,
    absolute: u8,
) {
    let mut p = [0; 24];
    p[4] = 10;
    p[5] = keys & 127;
    p[6..10].copy_from_slice(&x.to_be_bytes());
    p[10..14].copy_from_slice(&y.to_be_bytes());
    p[14] = 1;
    p[15] = buttons & 3;
    p[16] = absolute & 1;
    let s = unsafe { &*ptr };
    // A full queue ends the session from inside, with the reason.
    let _ = s.input.push(p);
}

/// Queue the state of a virtual Xbox 360 gamepad (packet type 7) for `slot < 4`.
/// `attached == 0` unplugs it from the host and ignores the other fields. Report changes only:
/// the session repeats held controls, releases and keep-alives by itself.
/// Returns 1 if queued, 0 if invalid, full, or disconnected.
///
/// # Safety
/// Pointer must refer to a live session until this call returns.
#[allow(clippy::too_many_arguments)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stream_gamepad(
    ptr: *mut Session,
    slot: u8,
    attached: u8,
    buttons: u16,
    lt: u8,
    rt: u8,
    lx: i16,
    ly: i16,
    rx: i16,
    ry: i16,
) -> i32 {
    if ptr.is_null() || slot >= 4 {
        return 0;
    }
    let mut p = [0u8; 24];
    p[4] = 7;
    p[5] = slot;
    if attached != 0 {
        p[6] = 1;
        p[7..9].copy_from_slice(&buttons.to_be_bytes());
        p[9] = lt;
        p[10] = rt;
        p[11..13].copy_from_slice(&lx.to_be_bytes());
        p[13..15].copy_from_slice(&ly.to_be_bytes());
        p[15..17].copy_from_slice(&rx.to_be_bytes());
        p[17..19].copy_from_slice(&ry.to_be_bytes());
    }
    let s = unsafe { &*ptr };
    i32::from(s.input.push(p).is_ok())
}

/// Queue a Set 1 keyboard scancode event (packet type 16) for desktop (`DTP1`) sessions.
/// `scan` must be `1..=0x7E`; `extended != 0` sets the `E0` bit (`0x80`).
/// Returns 1 if queued, 0 if invalid, full, or disconnected.
///
/// # Safety
/// Pointer must refer to a live session until this call returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stream_key_scancode(
    ptr: *mut Session,
    scan: u16,
    extended: u8,
    pressed: u8,
) -> i32 {
    if ptr.is_null() || scan == 0 || scan > 0x7E {
        return 0;
    }
    let mut p = [0u8; 24];
    p[4] = 16;
    p[5] = u8::from(pressed != 0);
    p[6] = (scan as u8) | if extended != 0 { 0x80 } else { 0 };
    let s = unsafe { &*ptr };
    let mut keys = s.control.keys.lock().unwrap();
    match s.input.push(p) {
        Ok(()) => {
            keys.set(p[6], pressed != 0, std::time::Instant::now());
            1
        }
        Err(_) => {
            // The overflowing session releases on the computer by itself.
            keys.release();
            0
        }
    }
}

/// Queue a turn of the mouse wheel (packet type 17) for desktop (`DTP1`) sessions; dropped on others.
/// 120 is one notch. Positive `vertical` scrolls up and positive `horizontal` scrolls right.
/// Returns 1 if queued, 0 if there is nothing to scroll or the session refused it.
///
/// # Safety
/// Pointer must refer to a live session until this call returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stream_scroll(ptr: *mut Session, vertical: i16, horizontal: i16) -> i32 {
    if ptr.is_null() || (vertical, horizontal) == (0, 0) {
        return 0;
    }
    let mut p = [0u8; 24];
    p[4] = 17;
    p[5..7].copy_from_slice(&vertical.clamp(-2400, 2400).to_be_bytes());
    p[7..9].copy_from_slice(&horizontal.clamp(-2400, 2400).to_be_bytes());
    i32::from(unsafe { &*ptr }.input.push(p).is_ok())
}

/// Report that the interface is alive and in focus (`focused != 0`), from its own thread and
/// at least every 150 ms. Held keys are kept down only while these reports keep coming.
/// `focused == 0` (focus lost, paused, leaving) releases every key and button at once.
///
/// # Safety
/// Pointer must refer to a live session until this call returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stream_input_alive(ptr: *mut Session, focused: u8) {
    if ptr.is_null() {
        return;
    }
    let s = unsafe { &*ptr };
    let mut keys = s.control.keys.lock().unwrap();
    if focused != 0 {
        keys.alive(std::time::Instant::now());
    } else if keys.release() {
        let mut p = [0u8; 24];
        p[4] = 16;
        p[5] = 2;
        let _ = s.input.push(p);
    }
}
/// # Safety
/// Pointer must refer to a live session.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stream_stop(ptr: *mut Session) {
    unsafe { &*ptr }.control.stop.notify_one()
}
/// # Safety
/// Caller must exclusively own the pointer returned by stream_new.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stream_free(ptr: *mut Session) {
    drop(unsafe { Box::from_raw(ptr) })
}

/// Revoke capture until a new session is created. Ignore unknown bits.
/// The sender also checks the mask before consuming queued sensor data.
/// Already submitted packets and partially written frames remain in flight.
///
/// # Safety
/// A live session must be held until this call returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stream_revoke_capture(ptr: *mut Session, mask: u8) {
    unsafe { &*ptr }.control.revoked.fetch_or(
        mask & (MICROPHONE | CAMERA),
        std::sync::atomic::Ordering::AcqRel,
    );
}

/// # Safety
/// The input must contain 240 signed mono samples at 48 kHz and the session
/// must remain alive until this call returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stream_voice(ptr: *mut Session, pcm: *const i16) {
    let s = unsafe { &*ptr };
    if !s.control.allowed(MICROPHONE) {
        return;
    }
    let _ = s
        .voice
        .try_send(unsafe { pcm.cast::<Voice>().read_unaligned() });
}

/// # Safety
/// Both the session and the byte range must remain valid until return.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stream_text(ptr: *mut Session, data: *const u8, len: i32) -> i32 {
    if !(1..=16384).contains(&len) || data.is_null() {
        return 0;
    }
    let bytes = unsafe { std::slice::from_raw_parts(data, len as usize) };
    i32::from(valid_text(bytes) && unsafe { &*ptr }.text.try_send((1, bytes.to_vec())).is_ok())
}

/// # Safety
/// A live session must be held until this call returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stream_launch(ptr: *mut Session, index: u8) -> i32 {
    i32::from(index < 24 && unsafe { &*ptr }.text.try_send((16, vec![index])).is_ok())
}

/// Ask the host to confirm a graceful quit for an app it started.
/// The host independently checks ownership, identity and user approval.
///
/// # Safety
/// A live session must be held until this call returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stream_close_app(ptr: *mut Session, index: u8) -> i32 {
    i32::from(
        index < 24
            && unsafe { &*ptr }
                .text
                .try_send((16, vec![32 + index]))
                .is_ok(),
    )
}
/// # Safety
/// A live session and one 160x90 BGRA frame must remain readable until return.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stream_preview(ptr: *mut Session, data: *const u8, len: i32) -> i32 {
    if data.is_null() || len != 160 * 90 * 4 {
        return 0;
    }
    let bytes = unsafe { std::slice::from_raw_parts(data, len as usize) };
    let session = unsafe { &*ptr };
    if !session.control.allowed(CAMERA) {
        return 0;
    }
    let queue = &session.text;
    i32::from(queue.capacity() > 2 && queue.try_send((2, bytes.to_vec())).is_ok())
}

/// Queue a virtual camera JPEG frame (EXT1 kind 8) when camera capture is allowed.
/// Accepts `4..=65535` bytes starting with the JPEG SOI marker (`FF D8`).
/// Returns 1 if queued, 0 if invalid, revoked, full, or disconnected.
///
/// # Safety
/// Pointer must refer to a live session and `jpeg` must remain readable for `length` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stream_camera_virtual(
    ptr: *mut Session,
    jpeg: *const u8,
    length: i32,
) -> i32 {
    if ptr.is_null() || jpeg.is_null() || !(4..=65535).contains(&length) {
        return 0;
    }
    let bytes = unsafe { std::slice::from_raw_parts(jpeg, length as usize) };
    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return 0;
    }
    let session = unsafe { &*ptr };
    if !session.control.allowed(CAMERA) {
        return 0;
    }
    let queue = &session.text;
    i32::from(queue.capacity() > 2 && queue.try_send((8, bytes.to_vec())).is_ok())
}

/// # Safety
/// The pointer must contain a NUL terminated UTF-8 MAC address.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn stream_wake(address: *const c_char) -> i32 {
    if address.is_null() {
        return 0;
    }
    let Ok(mac) = unsafe { CStr::from_ptr(address) }.to_str() else {
        return 0;
    };
    i32::from(stream_access::wake(mac).is_ok())
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    #[test]
    fn only_transport_interruptions_allow_retry() {
        use quinn::ConnectionError::*;
        assert!(retryable(Some(TimedOut)));
        assert!(retryable(Some(Reset)));
        assert!(!retryable(Some(LocallyClosed)));
        assert!(!retryable(None));
    }
    static CALLBACKS: AtomicUsize = AtomicUsize::new(0);
    extern "C" fn unexpected(_: *mut c_void, _: i32, _: *const u8, _: i32) -> i32 {
        CALLBACKS.fetch_add(1, Ordering::SeqCst);
        0
    }

    #[test]
    fn text_limits() {
        assert!(valid_text("acentuação".as_bytes()));
        assert!(!valid_text(&[0]));
        assert!(!valid_text(&[255]));
        assert!(!valid_text(&[65; 16385]));
    }
    #[test]
    fn cancellation_precedes_network_and_destruction() {
        for _ in 0..100 {
            let p = stream_new();
            // SAFETY: the worker is synchronous and no thread keeps the pointer.
            unsafe {
                stream_stop(p);
                stream_run(
                    p,
                    c"127.0.0.1".as_ptr(),
                    c"".as_ptr(),
                    std::ptr::null_mut(),
                    unexpected,
                );
                stream_free(p);
            }
        }
        assert_eq!(CALLBACKS.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn invalid_address_or_credential_never_opens_video() {
        for (addr, key) in [
            ("8.8.8.8", ""),
            ("127.0.0.1:0", ""),
            ("127.0.0.1", "a.a"),
            ("::", ""),
            ("2001:db8::1", ""),
        ] {
            let (_, rx) = input::channel();
            assert!(
                run(
                    addr,
                    key,
                    rx,
                    mpsc::channel(1).1,
                    mpsc::channel(1).1,
                    &Control::default(),
                    &|_, _| panic!("unexpected event")
                )
                .await
                .is_err()
            );
        }
    }
}

#[cfg(test)]
mod integration;
