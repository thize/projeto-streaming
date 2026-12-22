//! LAN rooms share a single advertised endpoint. Only a complete, matching
//! client hello consumes a reservation. Legacy CLI rooms keep distinct ports.
use super::{AUTH, Duration, Endpoint, SocketAddr, timeout};
use crate::pair::Identity;
use anyhow::{Context, Result, ensure};
use subtle::ConstantTimeEq;
use tokio::{sync::oneshot, task::JoinSet};

pub(super) struct Hello {
    pub link: quinn::Connection,
    pub send: quinn::SendStream,
    pub recv: quinn::RecvStream,
    pub header: [u8; 36],
}
async fn read(incoming: quinn::Incoming) -> Result<Hello> {
    timeout(AUTH, async {
        let link = incoming.await?;
        let (send, mut recv) = link.accept_bi().await?;
        let mut header = [0; 36];
        recv.read_exact(&mut header).await?;
        ensure!(
            &header[..3] == b"CP1" || matches!(&header[..4], b"STR2" | b"MIC1"),
            "cliente incompatível"
        );
        Ok(Hello {
            link,
            send,
            recv,
            header,
        })
    })
    .await?
}

pub(super) struct Listener {
    endpoint: Endpoint,
    shared: Option<oneshot::Receiver<Hello>>,
}
impl Listener {
    pub fn address(&self) -> Result<SocketAddr> {
        Ok(self.endpoint.local_addr()?)
    }
    pub async fn accept(&mut self, key: &[u8; 32]) -> Result<Hello> {
        let hello = if let Some(rx) = self.shared.take() {
            timeout(Duration::from_secs(120), rx).await??
        } else {
            let incoming = timeout(Duration::from_secs(120), self.endpoint.accept())
                .await?
                .context("porta encerrada")?;
            read(incoming).await?
        };
        ensure!(
            bool::from(key.ct_eq(&hello.header[4..])),
            "autenticação recusada"
        );
        Ok(hello)
    }
}

#[derive(Default)]
pub(super) struct Reservations {
    common: Option<(Endpoint, Vec<u8>)>,
    pending: Vec<([u8; 32], oneshot::Sender<Hello>)>,
}
impl Reservations {
    pub fn bind(&mut self, mut addr: SocketAddr, index: usize, id: Identity) -> Result<Listener> {
        if std::env::var("STREAM_ROOM_LAN").as_deref() != Ok("1") {
            if addr.port() != 0 {
                addr.set_port(
                    addr.port()
                        .checked_add(index as u16)
                        .context("porta inválida")?,
                );
            }
            let (endpoint, _, _) = crate::net::server_with(addr, id)?;
            return Ok(Listener {
                endpoint,
                shared: None,
            });
        }
        ensure!(
            (crate::nearby::routable(addr) || addr.ip().is_unspecified()) && addr.port() == 4343,
            "use um endereço IPv4 ou IPv6 válido na porta 4343"
        );
        let key = id.key;
        ensure!(
            self.pending.iter().all(|(k, _)| k != &key),
            "vínculo repetido"
        );
        let endpoint = if let Some((ep, cert)) = &self.common {
            ensure!(id.cert == *cert, "vínculos de computadores diferentes");
            ep.clone()
        } else {
            let cert = id.cert.clone();
            let (ep, _, _) = crate::net::server_with(addr, id)?;
            self.common = Some((ep.clone(), cert));
            ep
        };
        let (tx, rx) = oneshot::channel();
        self.pending.push((key, tx));
        Ok(Listener {
            endpoint,
            shared: Some(rx),
        })
    }
    pub async fn start(self, addr: SocketAddr) -> Result<JoinSet<()>> {
        let mut jobs = JoinSet::new();
        if let Some((ep, cert)) = self.common {
            let socket = tokio::net::UdpSocket::bind(SocketAddr::new(addr.ip(), 4344)).await?;
            jobs.spawn(async move {
                if let Err(e) = crate::nearby::advertise(
                    &socket,
                    addr,
                    &cert,
                    std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
                    std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                    std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                    crate::nearby::local_hostname(),
                )
                .await
                {
                    eprintln!("descoberta interrompida — {e}");
                }
            });
            jobs.spawn(dispatch(ep, self.pending));
        }
        Ok(jobs)
    }
}
async fn dispatch(ep: Endpoint, mut pending: Vec<([u8; 32], oneshot::Sender<Hello>)>) {
    let mut attempts = JoinSet::new();
    loop {
        pending.retain(|(_, tx)| !tx.is_closed());
        if pending.is_empty() {
            break;
        }
        tokio::select! {
            request=ep.accept(), if attempts.len()<8=>{
                let Some(request)=request else{break};
                if crate::nearby::routable(request.remote_address()) {
                    attempts.spawn(read(request));
                }else{request.refuse();}
            }
            result=attempts.join_next(),if !attempts.is_empty()=>{
                let Some(Ok(Ok(hello)))=result else{continue};
                let mut found=None;
                for (index,(key,_)) in pending.iter().enumerate(){
                    if bool::from(key.ct_eq(&hello.header[4..])){found=Some(index);}
                }
                if let Some(index)=found{
                    let (_,tx)=pending.swap_remove(index);
                    let _=tx.send(hello);
                }else{hello.link.close(1u32.into(),b"unauthorized");}
            }
        }
    }
}
