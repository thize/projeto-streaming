//! One H.264 source for a closed set of paired observers. Control grants are
//! ordered on a separate QUIC stream and fenced by a new random value per switch.
#[cfg(target_os = "macos")]
pub mod isolated;
use crate::{
    audio::{Audio, Route},
    media,
    pair::{Grants, Vault},
};
use anyhow::{Result, ensure};
use bytes::Bytes;
use quinn::{Connection, Endpoint};
use std::{
    io::BufRead,
    net::SocketAddr,
    sync::{Arc, RwLock},
};
mod listener;
use listener::{Listener, Reservations};
use subtle::ConstantTimeEq;
use tokio::{
    io::AsyncReadExt,
    sync::{mpsc, watch},
    task::JoinSet,
    time::{Duration, Instant, interval, timeout},
};
type Token = [u8; 16];
const NONE: Token = [0; 16];
const AUTH: Duration = Duration::from_secs(8);
pub fn input(c: &Connection, ticket: Option<Token>, packet: &[u8]) -> Result<()> {
    match ticket {
        None => c.send_datagram(Bytes::copy_from_slice(packet))?,
        Some(NONE) => {}
        Some(token) => {
            let mut bytes = Vec::with_capacity(16 + packet.len());
            bytes.extend_from_slice(&token);
            bytes.extend_from_slice(packet);
            c.send_datagram(bytes.into())?;
        }
    }
    Ok(())
}
// Join at a random access unit with program tables. FFmpeg's first video PID
// is 0x100 and the default PMT PID is 0x1000. Only buffer two 188-byte packets.
#[derive(Default)]
struct Bootstrap {
    pat: Option<Bytes>,
    pmt: Option<Bytes>,
}
impl Bootstrap {
    fn find(&mut self, block: &Bytes) -> Option<Bytes> {
        let mut start = None;
        for (i, p) in block.as_chunks::<188>().0.iter().enumerate() {
            if p[0] != 0x47 || p[1] & 0x40 == 0 {
                continue;
            }
            let index = i * 188;
            match (p[1] & 31, p[2]) {
                (0, 0) => {
                    self.pat = Some(block.slice(index..index + 188));
                    self.pmt = None;
                }
                (16, 0) => self.pmt = Some(block.slice(index..index + 188)),
                (1, 0) if start.is_none() && p[3] & 0x20 != 0 && p[4] > 0 && p[5] & 0x40 != 0 => {
                    if let (Some(pat), Some(pmt)) = (&self.pat, &self.pmt) {
                        let mut data = Vec::with_capacity(block.len() - index + 376);
                        data.extend_from_slice(pat);
                        data.extend_from_slice(pmt);
                        data.extend_from_slice(&block[index..]);
                        start = Some(Bytes::from(data));
                    }
                }
                _ => {}
            }
        }
        start
    }
}
struct Peer {
    link: Connection,
    role: watch::Sender<Token>,
    queue: mpsc::Sender<Bytes>,
    started: bool,
    touch: bool,
    ink: bool,
}
enum Event {
    Join(Peer),
    Ack(Token),
    Input(Bytes),
    Leave,
}
type Events = mpsc::Sender<(usize, Event)>;
async fn attendee(slot: usize, mut ep: Listener, key: [u8; 32], events: Events) -> Result<()> {
    let listener::Hello {
        link: c,
        mut send,
        mut recv,
        header: buf,
    } = ep.accept(&key).await?;
    let caps = &buf[..3] == b"CP1";
    send.write_all(b"OBS1").await?;
    if &buf[..4] == b"MIC1" || caps && buf[3] & 8 != 0 {
        send.write_all(&[0]).await?
    }
    let mut ready = [0];
    timeout(AUTH, recv.read_exact(&mut ready)).await??;
    ensure!(ready == [2]);
    let (mut grants, mut replies) = c.open_bi().await?;
    grants.write_all(&NONE).await?;
    let mut response = NONE;
    timeout(AUTH, replies.read_exact(&mut response)).await??;
    ensure!(response == NONE);
    let (role, mut changes) = watch::channel(NONE);
    let (queue, mut blocks) = mpsc::channel::<Bytes>(32);
    let mut video = c.open_uni().await?;
    let peer = Peer {
        link: c.clone(),
        role,
        queue,
        started: false,
        touch: caps && buf[3] & 128 != 0 && std::env::var("STREAM_TOUCH").as_deref() == Ok("1"),
        ink: caps && buf[3] & 32 != 0 && std::env::var("STREAM_PEN").as_deref() == Ok("1"),
    };
    events
        .send((slot, Event::Join(peer)))
        .await
        .map_err(|_| anyhow::anyhow!("sala fechada"))?;
    let roles = async {
        while changes.changed().await.is_ok() {
            let token = *changes.borrow_and_update();
            grants.write_all(&token).await?;
            let mut ack = NONE;
            timeout(Duration::from_secs(2), replies.read_exact(&mut ack)).await??;
            ensure!(ack == token);
            if token != NONE && events.send((slot, Event::Ack(token))).await.is_err() {
                break;
            }
        }
        std::future::pending::<Result<()>>().await
    };
    let inputs = async {
        loop {
            let data = c.read_datagram().await?;
            if matches!(data.len(), 31 | 35 | 40) {
                let _ = events.try_send((slot, Event::Input(data)));
            }
        }
        #[allow(unreachable_code)]
        Ok::<(), anyhow::Error>(())
    };
    let forward = async {
        let mut total = 0u64;
        while let Some(block) = blocks.recv().await {
            timeout(Duration::from_secs(1), video.write_all(&block)).await??;
            total += block.len() as u64;
        }
        video.finish()?;
        timeout(AUTH, video.stopped()).await??;
        let count = u32::try_from(total.div_ceil(engine::packet::SIZE as u64))?;
        send.write_all(&count.to_be_bytes()).await?;
        send.finish()?;
        timeout(AUTH, recv.read_exact(&mut ready)).await??;
        ensure!(ready == [1]);
        Ok(())
    };
    tokio::select! {r=roles=>r,r=inputs=>r,r=forward=>r}
}
#[derive(Default)]
struct Seat {
    holder: Option<usize>,
    waiting: Option<(usize, Instant)>,
    previous: Option<usize>,
    token: Token,
}
impl Seat {
    fn change(&mut self, next: Option<usize>, peers: &[Option<Peer>]) {
        let previous = self.holder.take().or(self.previous.take());
        self.waiting = None;
        self.token = NONE;
        for peer in peers.iter().flatten() {
            peer.role.send_replace(NONE);
        }
        if let Some(i) = next
            && let Some(peer) = &peers[i]
        {
            self.token = rand::random();
            if self.token == NONE {
                return;
            }
            self.previous = previous.filter(|p| *p != i);
            self.waiting = Some((i, Instant::now()));
            peer.role.send_replace(self.token);
        } else {
            println!("observer-only");
        }
    }
    fn confirm(&mut self, slot: usize, token: Token) -> bool {
        if self.waiting.is_some_and(|(n, _)| n == slot) && self.token == token && token != NONE {
            self.holder = Some(slot);
            self.waiting = None;
            self.previous = None;
            true
        } else {
            false
        }
    }
    fn accepts(&self, slot: usize, data: &[u8]) -> bool {
        self.holder == Some(slot) && data.len() >= 16 && bool::from(self.token.ct_eq(&data[..16]))
    }
}
struct Control {
    #[cfg(any(windows, target_os = "linux"))]
    game: crate::controls::Game,
    #[cfg(any(windows, target_os = "linux"))]
    pads: crate::gamepads::Pads,
    #[cfg(target_os = "macos")]
    mac: Option<crate::apple::Input>,
}
impl Control {
    fn open(_live: bool) -> Result<Self> {
        Ok(Self {
            #[cfg(any(windows, target_os = "linux"))]
            game: crate::controls::Game::new(_live),
            #[cfg(any(windows, target_os = "linux"))]
            pads: crate::gamepads::Pads::new(
                false,
                std::env::var("STREAM_GAME_PID")
                    .ok()
                    .and_then(|p| p.parse().ok())
                    .unwrap_or(0),
                _live,
            ),
            #[cfg(target_os = "macos")]
            mac: crate::apple::Input::new(_live)?,
        })
    }
    async fn receive(&mut self, _data: &[u8]) -> Result<()> {
        #[cfg(any(windows, target_os = "linux"))]
        {
            self.game.receive(_data);
            self.pads.receive(_data)?;
        }
        #[cfg(target_os = "macos")]
        if let Some(mac) = self.mac.as_mut() {
            mac.deliver(_data).await?;
        }
        Ok(())
    }
    fn tick(&mut self, _c: &Connection) -> Result<()> {
        #[cfg(any(windows, target_os = "linux"))]
        {
            self.game.expire();
            self.pads.tick(_c, None)?;
        }
        Ok(())
    }
}
struct Feed {
    _audio: Audio,
    _capture: Option<tokio::process::Child>,
    child: tokio::process::Child,
    video: tokio::process::ChildStdout,
    #[cfg(windows)]
    display: crate::display::Session,
}
impl Feed {
    fn open(mode: &str, route: Route, rate: u32) -> Result<Self> {
        let (encoder, _) = media::selection(mode, 0);
        ensure!(
            encoder.starts_with("h264_") || encoder == "libx264",
            "sala requer H.264"
        );
        #[cfg(windows)]
        let display = crate::display::Session::begin(mode)?;
        let audio = Audio::start(
            route.clone(),
            true,
            mode != "demo",
            false,
            false,
            std::sync::Arc::new(|service| println!("{}", crate::audio::host_event(service))),
        );
        let (mut child, capture) = media::source(
            mode,
            encoder,
            false,
            false,
            &route,
            rate,
            &media::VideoRequest {
                pes_length: true,
                ..media::VideoRequest::default()
            },
            #[cfg(target_os = "macos")]
            media::MacSource::Shared,
        )?;
        let video = child.stdout.take().unwrap();
        println!("source-ready");
        Ok(Self {
            _audio: audio,
            _capture: capture,
            child,
            video,
            #[cfg(windows)]
            display,
        })
    }
}
// Reserve headroom for control, audio and transport on every admitted connection.
fn admission(slots: usize, video: u32, limit: u32) -> Result<usize> {
    ensure!((500..=100000).contains(&video));
    if limit == 0 {
        return Ok(slots);
    }
    let per_peer = (video + 224) * 100;
    let capacity = (u64::from(limit) * 88 / u64::from(per_peer)) as usize;
    ensure!(capacity >= 1, "orçamento insuficiente para uma conexão");
    Ok(capacity.min(slots))
}

#[test]
fn room_budget_preserves_existing_streams() {
    assert_eq!(admission(4, 6000, 0).unwrap(), 4);
    assert_eq!(admission(4, 6000, 15000).unwrap(), 2);
    assert_eq!(admission(3, 6000, 100000).unwrap(), 3);
    assert!(admission(4, 6000, 500).is_err());
    assert!(admission(4, u32::MAX, 100000).is_err());
}

fn can_control(grant: Grants, mode: &str) -> bool {
    grant.input()
        || (cfg!(target_os = "macos")
            && grant == Grants::Desktop
            && (mode == "demo" || std::env::var("STREAM_INPUT").as_deref() == Ok("1")))
}
pub async fn run(mode: &str, addr: SocketAddr, ids: &[String]) -> Result<()> {
    ensure!(
        (2..=4).contains(&ids.len()) && matches!(mode, "demo" | "desktop" | "window"),
        "informe 2 a 4 clientes pareados"
    );
    ensure!(
        std::env::var("STREAM_MAX_KBPS").unwrap_or_else(|_| "0".into()) == "0",
        "sala usa STREAM_KBPS por cliente, use STREAM_ROOM_KBPS para admissão"
    );
    let video = std::env::var("STREAM_KBPS").map_or(Ok(6000), |s| s.parse::<u32>())?;
    let limit = std::env::var("STREAM_ROOM_KBPS").map_or(Ok(0), |s| s.parse::<u32>())?;
    let capacity = admission(ids.len(), video, limit)?;
    let vault = Vault::local()?;
    let (tx, mut rx) = mpsc::channel(256);
    let (commands, mut lines) = mpsc::channel(8);
    let mut jobs = JoinSet::new();
    let mut reservations = Reservations::default();
    let mut listeners = Vec::new();
    let mut allowed = Vec::<(Grants, [u8; 32])>::new();
    for (slot, id) in ids.iter().enumerate() {
        ensure!(
            !ids[..slot].iter().any(|p| p.eq_ignore_ascii_case(id)),
            "cliente repetido"
        );
        let identity = vault.host(id)?;
        allowed.push((identity.grants, identity.key));
        let key = identity.key;
        let ep = reservations.bind(addr, slot, identity)?;
        listeners.push((ep, key));
    }
    let lan = reservations.start(addr).await?;
    for (slot, (ep, key)) in listeners.into_iter().enumerate() {
        println!("slot {} {}", ids[slot], ep.address()?);
        let sender = tx.clone();
        jobs.spawn(async move {
            let result = attendee(slot, ep, key, sender.clone()).await;
            let _ = sender.send((slot, Event::Leave)).await;
            result
        });
    }
    drop(tx);
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if line.len() <= 128 && commands.blocking_send(line).is_err() {
                break;
            }
        }
    });
    let mut peers: Vec<Option<Peer>> = (0..ids.len()).map(|_| None).collect();
    let group = Arc::new(RwLock::new(Vec::new()));
    let mut feed: Option<Feed> = None;
    let mut control: Option<Control> = None;
    let mut seat = Seat::default();
    let mut watchdog = interval(Duration::from_millis(20));
    let mut audit = interval(Duration::from_secs(1));
    let mut buffer = [0; 16384];
    let mut tail = 0;
    let mut bootstrap = Bootstrap::default();
    let mut banned = vec![false; ids.len()];
    loop {
        let mut switch = None;
        tokio::select! {
            cmd=lines.recv()=>{
                let Some(cmd)=cmd else{jobs.abort_all();break};
                match cmd.split_whitespace().collect::<Vec<_>>().as_slice(){
                    ["quit"]=>{jobs.abort_all();break},
                    ["release"]=>switch=Some(None),
                    ["grant",name]=>{
                        if let Some(slot)=ids.iter().position(|id|id.eq_ignore_ascii_case(name))
                            && can_control(allowed[slot].0,mode)&&peers[slot].is_some()&&!banned[slot]{
                            switch=Some(Some(slot));
                        }else{println!("denied");}
                    }
                    ["revoke",name]=>{
                        if let Some(slot)=ids.iter().position(|id|id.eq_ignore_ascii_case(name)){
                            banned[slot]=true;
                            if let Some(p)=peers[slot].take(){p.link.close(0u32.into(),b"revoked");}
                            println!("revoked {}",ids[slot]);
                        }
                    }
                    _=>println!("grant ID | release | revoke ID | quit")
                }
            }
            event=rx.recv()=>{
                let Some((i,event))=event else{break};
                match event{
                    Event::Join(peer)=>{
                        if banned[i]||!matches!(vault.host(&ids[i]),Ok(record) if record.key==allowed[i].1&&record.grants==allowed[i].0){
                            peer.link.close(0u32.into(),b"revoked");continue
                        }
                        if peers.iter().flatten().count()>=capacity {
                            peer.link.close(2u32.into(),b"room capacity");
                            println!("capacity {}",ids[i]);
                            continue;
                        }
                        peers[i]=Some(peer);
                        println!("joined {}",ids[i]);
                        if feed.is_none(){
                            #[cfg(target_os="linux")]
                            crate::net::linux_portal_for(mode,crate::linux_input::game_requested()).await?;
                            feed=Some(Feed::open(mode,Route::Group(group.clone()),video)?);
                        }
                    }
                    Event::Ack(token)=>{
                        if peers[i].is_some()&&seat.confirm(i,token){
                            control=Some(Control::open(mode!="demo")?);
                            println!("controller {}",ids[i]);
                        }
                    }
                    Event::Input(data)=>{
                        if let Some(p)=&peers[i]&&seat.accepts(i,&data)&&let Some(device)=control.as_mut(){
                            let input=&data[16..];
                            if input.get(4)!=Some(&15)||p.touch{device.receive(if input.len()==24&&input[4]==10&&!p.ink{&input[..18]}else{input}).await?;}
                        }
                        continue
                    }
                    Event::Leave=>{peers[i]=None;println!("left {}",ids[i]);}
                }
            }
            n=async{feed.as_mut().unwrap().video.read(&mut buffer[tail..]).await},if feed.is_some()=>{
                let count=n?;
                if count==0{
                    ensure!(feed.as_mut().unwrap().child.wait().await?.success(),"falha no encoder");
                    break
                }
                let total=count+tail;
                tail=total%188;
                let block=Bytes::copy_from_slice(&buffer[..total-tail]);
                buffer.copy_within(total-tail..total,0);
                if block.is_empty(){continue}
                let join=if peers.iter().flatten().any(|p|!p.started){bootstrap.find(&block)}else{None};
                let mut changed=false;
                for p in &mut peers{
                    let Some(peer)=p else{continue};
                    let data=if peer.started{block.clone()}else if let Some(key)=&join{
                        peer.started=true;
                        key.clone()
                    }else{continue};
                    if peer.queue.try_send(data).is_err(){
                        peer.link.close(1u32.into(),b"slow consumer");*p=None;changed=true;
                    }
                }
                if !changed{continue}
            }
            _=audit.tick()=>{
                for (slot,p) in peers.iter_mut().enumerate(){
                    if p.is_some()&&!matches!(vault.host(&ids[slot]),Ok(record) if record.key==allowed[slot].1&&record.grants==allowed[slot].0){
                        let peer=p.take().unwrap();peer.link.close(0u32.into(),b"revoked");banned[slot]=true;
                    }
                }
            }
            _=watchdog.tick()=>{
                #[cfg(windows)] if let Some(f)=feed.as_mut(){f.display.check()?;}
                if let Some(i)=seat.holder&&let Some(p)=&peers[i]&&let Some(active)=control.as_mut(){active.tick(&p.link)?;}
                if seat.waiting.is_none_or(|(_,when)|when.elapsed()<Duration::from_millis(1600)){continue}
                switch=Some(seat.previous.filter(|i|peers[*i].is_some()));
            }
        }
        if seat.holder.is_some_and(|i| peers[i].is_none())
            || seat.waiting.is_some_and(|(i, _)| peers[i].is_none())
        {
            switch = Some(seat.previous.filter(|i| peers[*i].is_some()));
        }
        if let Some(next) = switch {
            #[cfg(target_os = "macos")]
            if let Some(mac) = control.take().and_then(|old| old.mac) {
                mac.release().await?;
            }
            #[cfg(not(target_os = "macos"))]
            {
                control = None;
            }
            seat.change(next, &peers);
        }
        *group.write().unwrap() = peers.iter().flatten().map(|p| p.link.clone()).collect();
        if feed.is_some() && peers.iter().all(Option::is_none) {
            break;
        }
    }
    #[cfg(any(windows, target_os = "macos"))]
    drop(control);
    drop(feed);
    drop(peers);
    drop(rx);
    drop(lan);
    let _ = timeout(Duration::from_secs(9), async {
        while let Some(result) = jobs.join_next().await {
            if let Err(e) = result? {
                eprintln!("cliente desconectado — {e}");
            }
        }
        Ok::<(), anyhow::Error>(())
    })
    .await;
    Ok(())
}
#[test]
fn only_current_acknowledged_grant_is_accepted() {
    let mut seat = Seat {
        waiting: Some((1, Instant::now())),
        token: [7; 16],
        ..Seat::default()
    };
    assert!(!seat.accepts(1, &[7; 16]));
    assert!(!seat.confirm(0, [7; 16]));
    assert!(!seat.confirm(1, [8; 16]));
    assert!(seat.confirm(1, [7; 16]));
    assert!(seat.accepts(1, &[7; 16]));
    assert!(!seat.accepts(0, &[7; 16]));
    seat.change(None, &[]);
    assert!(!seat.accepts(1, &[7; 16]));
    assert!(!seat.confirm(1, [7; 16]));
}
#[test]
fn late_join_waits_for_tables_and_random_access() {
    let packet = |pid: u16, random: bool| {
        let mut ts = [0; 188];
        ts[0] = 0x47;
        ts[1] = 0x40 | ((pid >> 8) as u8);
        ts[2] = pid as u8;
        ts[3] = 0x30;
        ts[4] = 1;
        ts[5] = if random { 0x40 } else { 0 };
        Bytes::copy_from_slice(&ts)
    };
    let mut gate = Bootstrap::default();
    assert!(gate.find(&packet(256, true)).is_none());
    assert!(gate.find(&packet(0, false)).is_none());
    assert!(gate.find(&packet(4096, false)).is_none());
    assert!(gate.find(&packet(256, false)).is_none());
    assert!(gate.find(&packet(257, true)).is_none());
    let result = gate.find(&packet(256, true)).unwrap();
    assert_eq!(result.len(), 188 * 3);
    assert_eq!(result.slice(376..), packet(256, true));
}
