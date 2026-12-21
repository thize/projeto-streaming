//! A separate encoder, bounded queue and QUIC endpoint for each paired viewer.
//! This mode never instantiates input devices or opens a system audio route.
use super::{AUTH, Event, Grants, Route, Vault, admission, attendee, media};
use super::{Listener, Reservations};
use anyhow::{Context, Result, ensure};
use bytes::Bytes;
use std::{io::BufRead, net::SocketAddr};
use tokio::{
    io::AsyncReadExt,
    sync::mpsc,
    task::JoinSet,
    time::{Duration, interval, timeout},
};

#[derive(Clone, Copy, PartialEq, Eq)]
struct App {
    pid: i32,
    born: (u64, u64),
}
impl App {
    fn lookup(pid: i32) -> Result<Self> {
        ensure!(pid > 1, "PID inválido");
        let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::uninit();
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
        // SAFETY: the kernel writes at most size bytes to the matching BSD structure.
        let n = unsafe {
            libc::proc_pidinfo(
                pid,
                libc::PROC_PIDTBSDINFO,
                0,
                info.as_mut_ptr().cast(),
                size,
            )
        };
        ensure!(n == size, "aplicativo indisponível");
        // SAFETY: the full structure was returned.
        let data = unsafe { info.assume_init() };
        ensure!(data.pbi_pid == pid as u32);
        Ok(Self {
            pid,
            born: (data.pbi_start_tvsec, data.pbi_start_tvusec),
        })
    }
    fn check(self) -> Result<()> {
        ensure!(Self::lookup(self.pid)? == self, "aplicativo alterado");
        Ok(())
    }
}
struct Slot {
    name: String,
    app: Option<App>,
    index: usize,
    key: [u8; 32],
    grants: Grants,
}
impl Slot {
    async fn authorize(&self) -> Result<()> {
        let name = self.name.clone();
        let identity = timeout(
            AUTH,
            tokio::task::spawn_blocking(move || Vault::local()?.host(&name)),
        )
        .await???;
        ensure!(
            self.key == identity.key && self.grants == identity.grants,
            "vínculo revogado"
        );
        if let Some(app) = self.app {
            app.check()?;
        }
        Ok(())
    }
    async fn send(&self, ep: Listener, rate: u32) -> Result<()> {
        let (tx, mut events) = mpsc::channel(4);
        let connection = attendee(self.index, ep, self.key, tx);
        tokio::pin!(connection);
        let peer = tokio::select! {
            result=&mut connection=>return result,
            event=events.recv()=>match event {
                Some((_,Event::Join(peer)))=>peer,
                _=>anyhow::bail!("entrada inválida"),
            }
        };
        // Ignore any control traffic. No path from this room can send a grant.
        drop(events);
        self.authorize().await?;
        let mode = if self.app.is_some() {
            "desktop"
        } else {
            "demo"
        };
        let selector = self.app.map_or(self.index as u32, |app| app.pid as u32);
        let (encoder, _) = media::selection(mode, 0);
        let (mut child, _capture) = media::source(
            mode,
            encoder,
            false,
            false,
            &Route::Direct(peer.link.clone()),
            rate,
            &media::VideoRequest::default(),
            media::MacSource::Isolated(selector),
        )?;
        let mut pipe = child.stdout.take().context("sem saída do encoder")?;
        println!("joined {}", self.name);
        let mut buf = [0; 16384];
        let mut audit = interval(Duration::from_secs(1));
        let producer = async {
            loop {
                tokio::select! {
                    _=audit.tick()=>self.authorize().await?,
                    n=pipe.read(&mut buf)=>{
                        let n=n?;
                        if n==0 { ensure!(child.wait().await?.success(),"falha no encoder");break; }
                        if let Some(app)=self.app {app.check()?;}
                        timeout(Duration::from_secs(1),peer.queue.send(Bytes::copy_from_slice(&buf[..n])))
                            .await.context("receptor lento")?.context("receptor desconectado")?;
                    }
                }
            }
            Ok::<(), anyhow::Error>(())
        };
        tokio::select! {
            result=&mut connection=>return result,
            result=producer=>{
                if let Err(error)=result {
                    peer.link.close(1u32.into(),b"source unavailable");
                    return Err(error)
                }
            }
        }
        drop(peer);
        timeout(AUTH, connection).await?
    }
}

pub async fn run(mode: &str, addr: SocketAddr, args: &[String]) -> Result<()> {
    ensure!(
        matches!(mode, "demo" | "apps") && (2..=4).contains(&args.len()),
        "use isolated demo ou apps com dois a quatro clientes"
    );
    for key in ["STREAM_LOOPBACK", "STREAM_ADAPT", "STREAM_MAX_KBPS"] {
        ensure!(
            matches!(
                std::env::var(key).as_deref(),
                Err(std::env::VarError::NotPresent) | Ok("" | "0")
            ),
            "desative {key} para sessões isoladas"
        );
    }
    let rate = std::env::var("STREAM_KBPS").map_or(Ok(6000), |s| s.parse::<u32>())?;
    let budget = std::env::var("STREAM_ROOM_KBPS").map_or(Ok(0), |s| s.parse::<u32>())?;
    ensure!(
        admission(args.len(), rate, budget)? == args.len(),
        "orçamento insuficiente para reservar todas as fontes"
    );
    let vault = Vault::local()?;
    let mut reservations = Reservations::default();
    let mut slots = Vec::<(Slot, Listener)>::new();
    for (index, arg) in args.iter().enumerate() {
        let (name, app) = if mode == "apps" {
            let (name, pid) = arg.split_once('=').context("use cliente=PID")?;
            (name, Some(App::lookup(pid.parse()?)?))
        } else {
            (arg.as_str(), None)
        };
        ensure!(
            slots.iter().all(|(s,_)| !s.name.eq_ignore_ascii_case(name) && (app.is_none() || s.app!=app)),
            "cliente ou aplicativo repetido"
        );
        let identity = vault.host(name)?;
        let grants = identity.grants;
        let key = identity.key;
        let ep = reservations.bind(addr, index, identity)?;
        slots.push((
            Slot {
                name: name.to_owned(),
                app,
                index,
                key,
                grants,
            },
            ep,
        ));
    }
    let _lan = reservations.start(addr).await?;
    let mut jobs = JoinSet::new();
    let mut handles = Vec::new();
    for (slot, ep) in slots {
        println!("slot {} {}", slot.name, ep.address()?);
        let name = slot.name.clone();
        let handle = jobs.spawn(async move {
            let result = slot.send(ep, rate).await;
            (slot.name, result)
        });
        handles.push((name, handle));
    }
    let (tx, mut commands) = mpsc::channel(8);
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if line.len() <= 128 && tx.blocking_send(line).is_err() {
                break;
            }
        }
    });
    while !jobs.is_empty() {
        tokio::select! {
            result=jobs.join_next()=>{
                match result.context("sessão ausente")? {
                    Ok((name,outcome))=>{
                        if let Err(e)=outcome {eprintln!("sessão {name} encerrada — {e}");}
                        println!("left {name}");
                    }
                    Err(e) if e.is_cancelled()=>{},
                    Err(e)=>return Err(e.into()),
                }
            }
            cmd=commands.recv()=>{
                let Some(cmd)=cmd else{break};
                match cmd.split_whitespace().collect::<Vec<_>>().as_slice(){
                    ["quit"]=>break,
                    ["revoke",name] if let Some((_,job))=handles.iter().find(|(id,h)|id.eq_ignore_ascii_case(name)&&!h.is_finished())=>{
                        job.abort();
                        println!("revoked {name}");
                    }
                    _=>println!("denied"),
                }
            }
        }
    }
    jobs.shutdown().await;
    Ok(())
}

#[test]
fn process_identity_rejects_stale_and_system_ids() {
    assert!(App::lookup(1).is_err());
    let mut app = App::lookup(std::process::id() as i32).unwrap();
    app.check().unwrap();
    app.born.0 += 1;
    assert!(app.check().is_err());
}
