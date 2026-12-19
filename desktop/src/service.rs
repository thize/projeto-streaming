//! Per-user foreground service. The operator and the interactive agent use separate processes.
use anyhow::{Context, Result, ensure};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::{
    fs::File,
    io::{Read, Write},
    net::SocketAddr,
    path::{Path, PathBuf},
    process::Stdio,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::windows::named_pipe::{ClientOptions, ServerOptions},
    time::{Duration, timeout},
};
type Key = [u8; 32];

fn dir() -> Result<PathBuf> {
    Ok(
        PathBuf::from(std::env::var_os("LOCALAPPDATA").context("diretório local indisponível")?)
            .join("stream/service"),
    )
}
fn name(secret: &Key) -> String {
    use sha2::Digest;
    format!(r"\\.\pipe\stream-{:x}", Sha256::digest(secret))
}
fn proof(key: &Key, role: u8, client: &Key, host: &Key) -> Key {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).unwrap();
    mac.update(&[role]);
    mac.update(client);
    mac.update(host);
    mac.finalize().into_bytes().into()
}
async fn authenticate<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(
    s: &mut S,
    key: &Key,
    server: bool,
) -> Result<()> {
    use subtle::ConstantTimeEq;
    let local: Key = rand::random();
    s.write_all(&local).await?;
    let mut remote = [0; 32];
    s.read_exact(&mut remote).await?;
    let (client, host) = if server {
        (&remote, &local)
    } else {
        (&local, &remote)
    };
    s.write_all(&proof(key, u8::from(server), client, host))
        .await?;
    let mut reply = [0; 32];
    s.read_exact(&mut reply).await?;
    ensure!(
        bool::from(reply.ct_eq(&proof(key, u8::from(!server), client, host))),
        "operador não autenticado"
    );
    Ok(())
}
pub async fn run(addr: SocketAddr, catalog: Option<&Path>) -> Result<()> {
    let folder = dir()?;
    std::fs::create_dir_all(&folder)?;
    let lock = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(folder.join("instance"))?;
    lock.try_lock().context("serviço ativo")?;
    let key: Key = rand::random();
    let mut pipe = ServerOptions::new()
        .first_pipe_instance(true)
        .reject_remote_clients(true)
        .max_instances(1)
        .create(name(&key))?;
    let protected = crate::pair::seal(&key, true)?;
    let mut file = File::create(folder.join("operator.bin"))?;
    file.write_all(&protected)?;
    file.sync_all()?;
    drop(file);
    // No display, device, registry or startup changes on service launch.
    println!("service ready");
    loop {
        pipe.connect().await?;
        let mut link = &mut pipe;
        let result = async {
            timeout(Duration::from_secs(3), authenticate(&mut link, &key, true)).await??;
            let mut cmd = tokio::process::Command::new(std::env::current_exe()?);
            cmd.arg("agent").arg(addr.to_string());
            if let Some(path) = catalog {
                cmd.arg(path);
            }
            let mut agent = cmd
                .kill_on_drop(true)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?;
            let mut input = agent.stdin.take().unwrap();
            let mut output = agent.stdout.take().unwrap();
            let (mut reader, mut writer) = tokio::io::split(link);
            tokio::select! {
                _=tokio::io::copy(&mut reader,&mut input)=>{},
                _=tokio::io::copy(&mut output,&mut writer)=>{},
            }
            drop(input);
            if timeout(Duration::from_secs(3), agent.wait()).await.is_err() {
                agent.kill().await?
            }
            Ok::<(), anyhow::Error>(())
        }
        .await;
        if result.is_err() {
            eprintln!("conexão local encerrada")
        }
        let _ = pipe.disconnect();
    }
}
pub async fn operator() -> Result<()> {
    let mut blob = Vec::new();
    File::open(dir()?.join("operator.bin"))?
        .take(16385)
        .read_to_end(&mut blob)?;
    let key: Key = crate::pair::seal(&blob, false)?
        .try_into()
        .map_err(|_| anyhow::anyhow!("registro inválido"))?;
    let mut link = ClientOptions::new().open(name(&key))?;
    timeout(Duration::from_secs(3), authenticate(&mut link, &key, false)).await??;
    let (mut reader, mut writer) = tokio::io::split(link);
    let (tx, mut rx) = tokio::sync::mpsc::channel(8);
    std::thread::spawn(move || {
        use std::io::BufRead;
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if line.len() <= 256 && tx.blocking_send(line).is_err() {
                break;
            }
        }
    });
    let mut buf = [0; 4096];
    loop {
        tokio::select! {
            n=reader.read(&mut buf)=>{
                let Ok(n)=n else{break};
                if n==0{break}
                let mut stdout=std::io::stdout().lock();
                stdout.write_all(&buf[..n])?;stdout.flush()?;
            }
            line=rx.recv()=>{
                let Some(line)=line else{break};
                writer.write_all(line.as_bytes()).await?;
                writer.write_all(b"\n").await?;
            }
        }
    }
    Ok(())
}
#[tokio::test]
async fn rejects_different_operator() {
    let (mut a, mut b) = tokio::io::duplex(128);
    let (x, y) = tokio::join!(
        authenticate(&mut a, &[0; 32], true),
        authenticate(&mut b, &[1; 32], false)
    );
    assert!(x.is_err() && y.is_err());
}
