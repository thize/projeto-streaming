// Optional channel for the nearby launcher only. No data in discovery or pairing.
// Frame types are also permission bits. Preview uses fixed BGRA, app video is bounded JPEG.
use anyhow::{Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use tokio::sync::mpsc::Receiver;

pub const TEXT: u8 = 1;
pub const CAMERA: u8 = 2;
pub const SCREEN: u8 = 4;
pub const VIRTUAL: u8 = 8;
pub const LIBRARY: u8 = 16;
pub const CLIP_BIN: u8 = 32;
const FRAME: usize = 160 * 90 * 4;
pub fn flags() -> u8 {
    let on = |name| std::env::var(name).as_deref() == Ok("1");
    u8::from(on("STREAM_CLIPBOARD"))
        | (u8::from(on("STREAM_PREVIEW")) * CAMERA)
        | (u8::from(on("STREAM_CAMERA_APPS")) * VIRTUAL)
        | (u8::from(on("STREAM_LIBRARY")) * LIBRARY)
        | (u8::from(on("STREAM_SELECTED_SCREEN")) * SCREEN)
}
pub fn negotiate(request: u8, allowed: u8) -> Result<u8> {
    ensure!(request & !31 == 0);
    ensure!(
        request & SCREEN == 0 || allowed & SCREEN != 0,
        "monitor não selecionado"
    );
    Ok(request & allowed)
}
fn valid(kind: u8, size: usize, mask: u8, receiving_host: bool) -> bool {
    let required = if kind == CLIP_BIN { TEXT } else { kind };
    mask & required != 0
        && match kind {
            LIBRARY if receiving_host => size == 1,
            LIBRARY => (2..=4096).contains(&size),
            TEXT => (1..=16384).contains(&size),
            CLIP_BIN => (2..=crate::clipboard::MAX_CLIP_BIN).contains(&size),
            VIRTUAL => receiving_host && (4..=65535).contains(&size),
            CAMERA => receiving_host && size == FRAME,
            _ => false,
        }
}
fn library_command(data: &[u8]) -> bool {
    matches!(data, [0..=23 | 32..=55])
}
fn content(kind: u8, data: &[u8]) -> bool {
    if kind == CLIP_BIN {
        return crate::clipboard::is_valid_wire(data);
    }
    kind != TEXT || (!data.contains(&0) && std::str::from_utf8(data).is_ok())
}
/// The lines the interface sends. One reader for the whole process: a session that takes over from
/// another goes on from the line where that one stopped.
pub fn lines() -> &'static tokio::sync::Mutex<Receiver<String>> {
    use std::io::BufRead;
    static LINES: std::sync::OnceLock<tokio::sync::Mutex<Receiver<String>>> =
        std::sync::OnceLock::new();
    LINES.get_or_init(|| {
        let (tx, rx) = tokio::sync::mpsc::channel(3);
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                if line == "quit" {
                    crate::leave::ask();
                } else if tx.blocking_send(line).is_err() {
                    break;
                }
            }
        });
        tokio::sync::Mutex::new(rx)
    })
}
pub async fn channel(
    c: &quinn::Connection,
    host: bool,
    mask: u8,
    commands: Option<&mut Receiver<String>>,
) -> Result<()> {
    if mask & (TEXT | CAMERA | VIRTUAL | LIBRARY) == 0 {
        return std::future::pending().await;
    }
    if let Some(path) = (host && mask & LIBRARY != 0).then(catalog_path).flatten() {
        let catalog = shared_catalog(&path).await?;
        return channel_with_catalog(c, mask, commands, catalog, |line| println!("{line}")).await;
    }
    let (mut tx, mut rx) = if host {
        c.accept_bi().await?
    } else {
        c.open_bi().await?
    };
    let _ = tx.set_priority(-10);
    if host {
        let mut magic = [0; 4];
        rx.read_exact(&mut magic).await?;
        ensure!(&magic == b"EXT1");
    } else {
        tx.write_all(b"EXT1").await?
    }
    exchange(tx, rx, host, mask, commands, |line| println!("{line}")).await
}

type CatalogState = (Vec<usize>, Vec<usize>);
type CatalogCache = std::sync::Mutex<
    Option<(
        std::path::PathBuf,
        std::sync::Arc<tokio::sync::Mutex<HostCatalog>>,
    )>,
>;

static HOST_CATALOG: std::sync::OnceLock<CatalogCache> = std::sync::OnceLock::new();

fn catalog_path() -> Option<std::path::PathBuf> {
    (flags() & LIBRARY != 0)
        .then(|| std::env::var_os("STREAM_CATALOG_FILE"))
        .flatten()
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
}

pub(crate) fn host_catalog_configured() -> bool {
    catalog_path().is_some()
}

pub(crate) async fn preload_catalog() -> Result<()> {
    if let Some(path) = catalog_path() {
        shared_catalog(&path).await?;
    }
    Ok(())
}

async fn shared_catalog(
    path: &std::path::Path,
) -> Result<std::sync::Arc<tokio::sync::Mutex<HostCatalog>>> {
    let key = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let cache = HOST_CATALOG.get_or_init(|| std::sync::Mutex::new(None));
    {
        let guard = cache.lock().unwrap();
        if let Some((cached, handle)) = guard.as_ref()
            && cached == &key
        {
            return Ok(handle.clone());
        }
    }
    let handle = std::sync::Arc::new(tokio::sync::Mutex::new(HostCatalog::load(path)?));
    let mut guard = cache.lock().unwrap();
    if let Some((cached, existing)) = guard.as_ref()
        && cached == &key
    {
        return Ok(existing.clone());
    }
    *guard = Some((key, handle.clone()));
    Ok(handle)
}

pub(crate) struct HostCatalog {
    library: crate::agent::Library,
    names: Vec<String>,
}

impl HostCatalog {
    pub(crate) fn load(path: &std::path::Path) -> Result<Self> {
        Ok(Self::from_library(crate::agent::Library::load(path)?))
    }

    pub(crate) fn from_library(library: crate::agent::Library) -> Self {
        let names = library.published_ids();
        Self { library, names }
    }

    pub(crate) fn names_json(&self) -> Result<String> {
        Ok(serde_json::to_string(&self.names)?)
    }

    pub(crate) fn snapshot(&mut self, result: &str, index: i32) -> (String, CatalogState) {
        self.library.refresh_running();
        let mut running = Vec::new();
        let mut owned = Vec::new();
        for (i, id) in self.names.iter().enumerate() {
            if self.library.is_running(id) {
                running.push(i);
                if self.library.allows_stop(id) {
                    owned.push(i);
                }
            }
        }
        let msg = serde_json::json!({
            "v": 1,
            "running": running,
            "owned": owned,
            "result": result,
            "index": index,
        })
        .to_string();
        (msg, (running, owned))
    }

    pub(crate) fn command(&mut self, byte: u8) -> Option<(String, CatalogState)> {
        if !library_command(&[byte]) {
            return None;
        }
        let index = usize::from(byte % 32);
        let id = self.names.get(index)?.clone();
        self.library.refresh_running();
        let result = if byte < 32 {
            match self.library.launch_or_resume(&id) {
                Ok((_, true)) => "resumed",
                Ok((_, false)) => "opened",
                Err(_) => "failed",
            }
        } else if !self.library.allows_stop(&id) {
            "denied"
        } else if !self.library.is_running(&id) {
            "unavailable"
        } else if self.library.stop(&id).is_ok() {
            "closed"
        } else {
            "failed"
        };
        Some(self.snapshot(result, index as i32))
    }

    #[cfg(test)]
    fn set_test_args(&mut self, id: &str, args: &[&str]) {
        self.library.set_test_args(id, args);
    }

    #[cfg(test)]
    fn pid(&self, id: &str) -> Option<u32> {
        self.library.pid(id)
    }
}

async fn channel_with_catalog(
    c: &quinn::Connection,
    mask: u8,
    commands: Option<&mut Receiver<String>>,
    catalog: std::sync::Arc<tokio::sync::Mutex<HostCatalog>>,
    emit: impl Fn(String),
) -> Result<()> {
    let (tx, mut rx) = c.accept_bi().await?;
    let _ = tx.set_priority(-10);
    let mut magic = [0; 4];
    rx.read_exact(&mut magic).await?;
    ensure!(&magic == b"EXT1");
    let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::channel::<String>(16);
    let (lib_tx, mut lib_rx) = tokio::sync::mpsc::channel::<String>(16);
    let wire = exchange(tx, rx, true, mask, Some(&mut cmd_rx), |event| {
        if event.starts_with("extras ") {
            emit(event.clone());
            let _ = lib_tx.try_send(event);
        } else if event.starts_with("extra 16 ") {
            let _ = lib_tx.try_send(event);
        } else {
            emit(event);
        }
    });
    let forward = async {
        if let Some(lines) = commands {
            while let Some(line) = lines.recv().await {
                if line.split_ascii_whitespace().nth(1) == Some("16") {
                    continue;
                }
                if cmd_tx.send(line).await.is_err() {
                    return Ok(());
                }
            }
            anyhow::bail!("interface encerrada")
        }
        std::future::pending::<Result<()>>().await
    };
    let manager = async {
        let hello = lib_rx
            .recv()
            .await
            .ok_or_else(|| anyhow::anyhow!("catálogo encerrado"))?;
        let nonce = hello
            .strip_prefix("extras ")
            .and_then(|s| s.split_once(' '))
            .map(|(_, nonce)| nonce.to_owned())
            .ok_or_else(|| anyhow::anyhow!("máscara inválida"))?;
        let frame = |data: &str| format!("{nonce} 16 {}", B64.encode(data));
        let (names_msg, state_msg, mut last_state) = {
            let mut guard = catalog.lock().await;
            let names_msg = guard.names_json()?;
            let (state_msg, state) = guard.snapshot("state", -1);
            (names_msg, state_msg, state)
        };
        cmd_tx.send(frame(&names_msg)).await?;
        cmd_tx.send(frame(&state_msg)).await?;
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(1));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        tick.tick().await;
        loop {
            tokio::select! {
                event = lib_rx.recv() => {
                    let event = event.ok_or_else(|| anyhow::anyhow!("catálogo encerrado"))?;
                    if let Some(value) = event.strip_prefix("extra 16 ") {
                        let data = B64.decode(value)?;
                        if let [byte] = data.as_slice() {
                            let reply = catalog.lock().await.command(*byte);
                            if let Some((msg, state)) = reply {
                                last_state = state;
                                cmd_tx.send(frame(&msg)).await?;
                            }
                        }
                    }
                }
                _ = tick.tick() => {
                    let (msg, state) = catalog.lock().await.snapshot("state", -1);
                    if state != last_state {
                        last_state = state;
                        cmd_tx.send(frame(&msg)).await?;
                    }
                }
            }
        }
    };
    tokio::select! { r = wire => r, r = forward => r, r = manager => r }
}

async fn exchange(
    mut tx: quinn::SendStream,
    mut rx: quinn::RecvStream,
    host: bool,
    mask: u8,
    commands: Option<&mut Receiver<String>>,
    emit: impl Fn(String),
) -> Result<()> {
    let nonce = rand::random::<u64>();
    emit(format!("extras {mask} {nonce}"));
    let send = async {
        let mut local;
        let lines = match commands {
            Some(lines) => lines,
            None => {
                local = lines().lock().await;
                &mut *local
            }
        };
        let prefix = format!("{nonce} ");
        while let Some(line) = lines.recv().await {
            let Some((k, s)) = line.strip_prefix(&prefix).and_then(|s| s.split_once(' ')) else {
                continue;
            };
            let kind = k.parse::<u8>()?;
            let data = B64.decode(s)?;
            if !valid(kind, data.len(), mask, !host)
                || !content(kind, &data)
                || (!host && kind == LIBRARY && !library_command(&data))
            {
                continue;
            }
            tx.write_all(&[kind]).await?;
            if kind == CLIP_BIN {
                tx.write_all(&(data.len() as u32).to_be_bytes()).await?;
            } else {
                tx.write_all(&(data.len() as u16).to_be_bytes()).await?;
            }
            tx.write_all(&data).await?;
        }
        anyhow::bail!("interface encerrada")
    };
    let receive = async {
        let mut last = [None; 33];
        loop {
            let mut kind_buf = [0u8; 1];
            rx.read_exact(&mut kind_buf).await?;
            let kind = kind_buf[0];
            let size = if kind == CLIP_BIN {
                let mut len4 = [0u8; 4];
                rx.read_exact(&mut len4).await?;
                u32::from_be_bytes(len4) as usize
            } else {
                let mut len2 = [0u8; 2];
                rx.read_exact(&mut len2).await?;
                u16::from_be_bytes(len2) as usize
            };
            ensure!(valid(kind, size, mask, host));
            let mut data = vec![0; size];
            rx.read_exact(&mut data).await?;
            ensure!(content(kind, &data));
            if host && kind == LIBRARY && !library_command(&data) {
                continue;
            }
            let stamp = &mut last[kind as usize];
            if let Some(previous) = *stamp {
                let spacing =
                    std::time::Duration::from_millis(if kind == CAMERA { 200 } else { 50 });
                if let Some(wait) =
                    spacing.checked_sub(std::time::Instant::now().duration_since(previous))
                {
                    if !matches!(kind, LIBRARY | TEXT | CLIP_BIN) {
                        continue;
                    }
                    // Preserve ordered text, rich clipboard and catalog messages, even in a burst.
                    tokio::time::sleep(wait).await;
                }
            }
            *stamp = Some(std::time::Instant::now());
            emit(format!("extra {kind} {}", B64.encode(data)));
        }
    };
    tokio::select! {r=send=>r,r=receive=>r}
}
#[cfg(debug_assertions)]
#[derive(Default)]
pub(crate) struct DemoCatalog {
    opened: bool,
}

#[cfg(debug_assertions)]
impl DemoCatalog {
    fn state(&self, result: &str, index: i32) -> String {
        let (running, owned): (&[u8], &[u8]) = if self.opened {
            (&[0, 1], &[0])
        } else {
            (&[1], &[])
        };
        serde_json::json!({"v":1,"running":running,"owned":owned,"result":result,"index":index})
            .to_string()
    }

    fn command(&mut self, byte: u8) -> String {
        let result = match byte {
            0 if self.opened => "resumed",
            0 => {
                self.opened = true;
                "opened"
            }
            32 if self.opened => {
                self.opened = false;
                "closed"
            }
            _ => "denied",
        };
        let index = i32::from(byte % 32);
        println!("catalog {result} {index}");
        self.state(result, index)
    }

    pub(crate) async fn channel(&mut self, c: &quinn::Connection, mask: u8) -> Result<()> {
        if mask == 0 {
            return std::future::pending().await;
        }
        ensure!(mask == LIBRARY && c.remote_address().ip().is_loopback());
        let (tx, mut rx) = c.accept_bi().await?;
        let mut magic = [0; 4];
        rx.read_exact(&mut magic).await?;
        ensure!(&magic == b"EXT1");
        // Run the same exchange as the desktop UI with an isolated event queue.
        // No stdin, filesystem catalog, app lookup or process control.
        let (send, mut commands) = tokio::sync::mpsc::channel(4);
        let (emit, mut events) = tokio::sync::mpsc::channel(4);
        let wire = exchange(tx, rx, true, mask, Some(&mut commands), |event| {
            let _ = emit.try_send(event);
        });
        let ui = async {
            let hello: String = events
                .recv()
                .await
                .ok_or_else(|| anyhow::anyhow!("catálogo encerrado"))?;
            let nonce = hello
                .strip_prefix("extras 16 ")
                .ok_or_else(|| anyhow::anyhow!("máscara inválida"))?;
            let frame = |data: &str| format!("{nonce} 16 {}", B64.encode(data));
            send.send(frame(r#"["Demo.app","Puzzle.app"]"#)).await?;
            send.send(frame(&self.state("state", -1))).await?;
            println!("catalog ready");
            while let Some(event) = events.recv().await {
                if let Some(value) = event.strip_prefix("extra 16 ") {
                    let data = B64.decode(value)?;
                    if let [byte] = data.as_slice() {
                        send.send(frame(&self.command(*byte))).await?;
                    }
                }
            }
            anyhow::bail!("catálogo encerrado")
        };
        tokio::select! {r=wire=>r,r=ui=>r}
    }
}

#[cfg(all(test, debug_assertions))]
#[tokio::test]
async fn demo_catalog_quic_permissions_and_ownership() -> Result<()> {
    use crate::pair::{Grants, Identity};
    use quinn::{ClientConfig, Endpoint};
    use serde_json::{Value, json};
    use tokio::time::{Duration, timeout};

    async fn frame(rx: &mut quinn::RecvStream) -> Result<Value> {
        let mut header = [0; 3];
        rx.read_exact(&mut header).await?;
        assert_eq!(header[0], LIBRARY);
        let mut data = vec![0; u16::from_be_bytes([header[1], header[2]]) as usize];
        rx.read_exact(&mut data).await?;
        Ok(serde_json::from_slice(&data)?)
    }

    let identity = Identity::generate(Grants::View)?;
    let mut roots = rustls::RootCertStore::empty();
    roots.add(identity.cert.clone().into())?;
    let (server, _, _) = crate::net::server_with("127.0.0.1:0".parse()?, identity)?;
    let mut client = Endpoint::client("127.0.0.1:0".parse()?)?;
    client.set_default_client_config(ClientConfig::with_root_certificates(roots.into())?);
    let mut catalog = DemoCatalog::default();
    timeout(Duration::from_secs(5), async {
        for round in 0..3 {
            let (pc, mobile) = tokio::try_join!(
                async { server.accept().await.unwrap().await },
                client.connect(server.local_addr()?, "stream.local")?
            )?;
            let (mut tx, mut rx) = mobile.open_bi().await?;
            tx.write_all(b"EXT1").await?;
            assert!(catalog.channel(&pc, TEXT | LIBRARY).await.is_err());
            if round == 1 {
                let unauthorized = async {
                    tokio::select! {
                        r=catalog.channel(&pc,0)=>panic!("inactive channel returned {r:?}"),
                        r=frame(&mut rx)=>panic!("unexpected catalog frame {r:?}"),
                    }
                };
                assert!(
                    timeout(Duration::from_millis(100), unauthorized)
                        .await
                        .is_err()
                );
                continue;
            }
            let verify = async {
                assert_eq!(frame(&mut rx).await?, json!(["Demo.app", "Puzzle.app"]));
                let initial = frame(&mut rx).await?;
                assert_eq!(initial["result"], "state");
                assert_eq!(
                    initial["owned"],
                    if round == 0 { json!([]) } else { json!([0]) }
                );
                let steps: &[(u8, &str, bool)] = if round == 0 {
                    &[
                        (1, "denied", false),
                        (33, "denied", false),
                        (0, "opened", true),
                    ]
                } else {
                    &[
                        (0, "resumed", true),
                        (32, "closed", false),
                        (32, "denied", false),
                    ]
                };
                for &(byte, result, open) in steps {
                    tx.write_all(&[16, 0, 1, byte]).await?;
                    let status = frame(&mut rx).await?;
                    assert_eq!(status["v"], 1);
                    assert_eq!(status["index"], byte % 32);
                    assert_eq!(status["result"], result);
                    assert_eq!(
                        status["running"],
                        if open { json!([0, 1]) } else { json!([1]) }
                    );
                    assert_eq!(status["owned"], if open { json!([0]) } else { json!([]) });
                }
                Ok::<_, anyhow::Error>(())
            };
            tokio::select! {
                r=catalog.channel(&pc,LIBRARY)=>panic!("catalog closed early {r:?}"),
                r=verify=>r?,
            }
        }
        Ok::<_, anyhow::Error>(())
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn second_stream_round_trip() -> Result<()> {
        use crate::pair::{Grants, Identity};
        use quinn::{ClientConfig, Endpoint};
        use tokio::sync::mpsc::channel;
        let identity = Identity::generate(Grants::Mouse)?;
        let mut roots = rustls::RootCertStore::empty();
        roots.add(identity.cert.clone().into())?;
        let (server, _, _) = crate::net::server_with("127.0.0.1:0".parse()?, identity)?;
        let mut client = Endpoint::client("127.0.0.1:0".parse()?)?;
        client.set_default_client_config(ClientConfig::with_root_certificates(roots.into())?);
        let test = async {
            let (pc, mac) = tokio::try_join!(
                async { server.accept().await.unwrap().await },
                client.connect(server.local_addr()?, "stream.local")?
            )?;
            let (mut auth, _ctrl) = mac.open_bi().await?;
            auth.write_all(b"test").await?;
            let _auth = pc.accept_bi().await?;
            pc.set_max_concurrent_bi_streams(2u8.into());
            let (mut sender, receiver) = mac.open_bi().await?;
            sender.write_all(b"EXT1").await?;
            let (out, mut input) = pc.accept_bi().await?;
            let mut header = [0; 4];
            input.read_exact(&mut header).await?;
            assert_eq!(&header, b"EXT1");
            // A nonconforming peer can bypass the outbound filter. Invalid
            // single-byte commands must not reach the host or end the stream.
            for byte in [24, 31, 56, 255] {
                sender.write_all(&[16, 0, 1, byte]).await?;
            }
            let (a, mut ai) = channel(4);
            let (b, mut bi) = channel(4);
            let (ha, mut host) = channel(4);
            let (mb, mut peer) = channel(4);
            let left = exchange(out, input, true, 19, Some(&mut ai), |s| {
                ha.try_send(s).unwrap()
            });
            let right = exchange(sender, receiver, false, 19, Some(&mut bi), |s| {
                mb.try_send(s).unwrap()
            });
            let verify = async {
                let h = host.recv().await.unwrap();
                let m = peer.recv().await.unwrap();
                let h = h.strip_prefix("extras 19 ").unwrap();
                let m = m.strip_prefix("extras 19 ").unwrap();
                let text = B64.encode("ação\n🔊");
                let image = B64.encode(vec![42; FRAME]);
                a.send(format!("old 1 {text}")).await?;
                a.send(format!("{h} 2 {image}")).await?;
                a.send(format!("{h} 1 {text}")).await?;
                b.send(format!("{m} 1 {text}")).await?;
                b.send(format!("{m} 2 {image}")).await?;
                assert_eq!(peer.recv().await.unwrap(), format!("extra 1 {text}"));
                assert_eq!(host.recv().await.unwrap(), format!("extra 1 {text}"));
                assert_eq!(host.recv().await.unwrap(), format!("extra 2 {image}"));
                let list = B64.encode(br#"["Demo"]"#);
                let status =
                    B64.encode(br#"{"v":1,"running":[0],"owned":[0],"result":"opened","index":0}"#);
                for msg in [&list, &status] {
                    a.send(format!("{h} 16 {msg}")).await?;
                }
                for byte in [0u8, 24, 31, 32, 56, 255, 23, 55] {
                    b.send(format!("{m} 16 {}", B64.encode([byte]))).await?;
                }
                for msg in [&list, &status] {
                    assert_eq!(peer.recv().await.unwrap(), format!("extra 16 {msg}"));
                }
                for byte in [0u8, 32, 23, 55] {
                    assert_eq!(
                        host.recv().await.unwrap(),
                        format!("extra 16 {}", B64.encode([byte]))
                    );
                }
                Ok::<_, anyhow::Error>(())
            };
            tokio::select! {r=left=>r,r=right=>r,r=verify=>r}
        };
        tokio::time::timeout(std::time::Duration::from_secs(5), test).await?
    }
    #[test]
    fn permissions() {
        for m in 0..32 {
            for r in 0..32 {
                match negotiate(r, m) {
                    Ok(bits) => assert_eq!(bits, r & m),
                    Err(_) => assert_eq!(r & !m & SCREEN, SCREEN),
                }
            }
        }
        assert!(negotiate(32, 15).is_err());
    }
    #[test]
    fn frames() {
        for b in 0..=u8::MAX {
            assert_eq!(library_command(&[b]), b < 24 || (32..56).contains(&b));
        }
        assert!(!library_command(&[]));
        assert!(!library_command(&[0, 1]));
        assert!(valid(LIBRARY, 1, 16, true));
        assert!(!valid(LIBRARY, 2, 16, true));
        assert!(!valid(LIBRARY, 1, 1, true));
        assert!(valid(LIBRARY, 4096, 16, false));
        assert!(!valid(LIBRARY, 4097, 16, false));
        assert!(valid(VIRTUAL, 65535, 8, true));
        assert!(!valid(VIRTUAL, 65536, 8, true));
        assert!(!valid(VIRTUAL, 2048, 2, true));
        assert!(!valid(VIRTUAL, 2048, 8, false));
        assert!(valid(CAMERA, FRAME, 3, true));
        assert!(!valid(CAMERA, FRAME, 3, false));
        assert!(!valid(CAMERA, FRAME - 1, 3, true));
        assert!(!valid(TEXT, 1, 2, true));
        assert!(!valid(TEXT, 16385, 1, false));
        assert!(!valid(3, 10, 3, true));
        assert!(!content(TEXT, b"a\0"));
        assert!(!content(TEXT, &[255]));
        assert!(content(TEXT, "ação".as_bytes()));
    }

    #[test]
    fn host_catalog_schema_cap_and_no_path_leak() -> Result<()> {
        let root = std::env::temp_dir().join(format!("stream-cat-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&root)?;
        let exe = std::env::current_exe()?;
        let exe_str = exe.to_string_lossy().into_owned();

        // Reject > 64 KiB file.
        let oversized = root.join("oversized.json");
        std::fs::write(&oversized, vec![b' '; 65537])?;
        assert!(HostCatalog::load(&oversized).is_err());

        // Reject > 100 entries.
        let mut too_many = serde_json::Map::new();
        for i in 0..101 {
            too_many.insert(
                format!("app-{i:03}"),
                serde_json::json!({ "program": exe_str }),
            );
        }
        let many_path = root.join("many.json");
        std::fs::write(&many_path, serde_json::to_vec(&too_many)?)?;
        assert!(HostCatalog::load(&many_path).is_err());

        // Reject unknown fields, invalid IDs, relative paths, and missing programs.
        for bad in [
            serde_json::json!({"ok": {"program": exe_str, "extra": 1}}),
            serde_json::json!({"bad id": {"program": exe_str}}),
            serde_json::json!({"rel": {"program": "relative.exe"}}),
            serde_json::json!({"missing": {"program": root.join("missing.exe").to_string_lossy()}}),
        ] {
            let p = root.join("bad.json");
            std::fs::write(&p, serde_json::to_vec(&bad)?)?;
            assert!(HostCatalog::load(&p).is_err());
        }

        #[cfg(windows)]
        {
            let non_exe = root.join("note.txt");
            std::fs::write(&non_exe, b"text")?;
            let p = root.join("non_exe.json");
            std::fs::write(
                &p,
                serde_json::to_vec(
                    &serde_json::json!({"txt": {"program": non_exe.to_string_lossy()}}),
                )?,
            )?;
            assert!(HostCatalog::load(&p).is_err());
        }

        // Valid 30-entry catalog is capped to 24 published entries (favorites first) and never leaks paths.
        let mut valid_map = serde_json::Map::new();
        for i in 0..30 {
            valid_map.insert(
                format!("game-{i:02}"),
                serde_json::json!({
                    "program": exe_str,
                    "favorite": i == 29,
                    "allow_stop": i % 2 == 0,
                }),
            );
        }
        let valid_path = root.join("valid.json");
        std::fs::write(&valid_path, serde_json::to_vec(&valid_map)?)?;
        let mut catalog = HostCatalog::load(&valid_path)?;
        assert_eq!(catalog.names.len(), 24);
        assert_eq!(catalog.names[0], "game-29");
        let names_json = catalog.names_json()?;
        let (state_json, _) = catalog.snapshot("state", -1);
        assert!(!names_json.contains(&exe_str));
        assert!(!names_json.contains('\\') && !names_json.contains('/'));
        assert!(!state_json.contains(&exe_str));

        // Out-of-range indices are ignored.
        assert!(catalog.command(24).is_none());
        assert!(catalog.command(56).is_none());
        assert!(catalog.command(255).is_none());

        std::fs::remove_dir_all(&root)?;
        Ok(())
    }

    #[tokio::test]
    async fn host_catalog_quic_launch_reconnect_resume_protect_and_close() -> Result<()> {
        use crate::pair::{Grants, Identity};
        use quinn::{ClientConfig, Endpoint};
        use serde_json::{Value, json};
        use std::process::{Command, Stdio};
        use std::sync::Arc;
        use tokio::sync::Mutex;
        use tokio::time::{Duration, timeout};

        async fn recv_library_frame(rx: &mut quinn::RecvStream) -> Result<Value> {
            let mut header = [0; 3];
            rx.read_exact(&mut header).await?;
            assert_eq!(header[0], LIBRARY);
            let mut data = vec![0; u16::from_be_bytes([header[1], header[2]]) as usize];
            rx.read_exact(&mut data).await?;
            Ok(serde_json::from_slice(&data)?)
        }

        let root = std::env::temp_dir().join(format!("stream-cat-quic-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&root)?;
        let exe = std::env::current_exe()?;
        let exe_str = exe.to_string_lossy().into_owned();
        let catalog_path = root.join("catalog.json");
        std::fs::write(
            &catalog_path,
            serde_json::to_vec(&serde_json::json!({
                "alpha": { "program": exe_str, "allow_stop": true },
                "beta": { "program": exe_str, "allow_stop": false },
            }))?,
        )?;

        let mut loaded = HostCatalog::load(&catalog_path)?;
        let child_args = ["--exact", "agent::tests::sample_child", "--ignored"];
        loaded.set_test_args("alpha", &child_args);
        loaded.set_test_args("beta", &child_args);
        let catalog = Arc::new(Mutex::new(loaded));

        // Pre-existing unowned process outside HostCatalog must remain untouched.
        let mut preexisting = Command::new(&exe)
            .args(child_args)
            .stdout(Stdio::null())
            .spawn()?;

        let identity = Identity::generate(Grants::Desktop)?;
        let mut roots = rustls::RootCertStore::empty();
        roots.add(identity.cert.clone().into())?;
        let (server, _, _) = crate::net::server_with("127.0.0.1:0".parse()?, identity)?;
        let mut client = Endpoint::client("127.0.0.1:0".parse()?)?;
        client.set_default_client_config(ClientConfig::with_root_certificates(roots.into())?);

        let result = timeout(Duration::from_secs(10), async {
            // Round 1: initial connect, reject close on pre-existing/unowned, open alpha + beta.
            let (pc1, mobile1) = tokio::try_join!(
                async { server.accept().await.unwrap().await },
                client.connect(server.local_addr()?, "stream.local")?
            )?;
            let (mut tx1, mut rx1) = mobile1.open_bi().await?;
            tx1.write_all(b"EXT1").await?;
            let host1 = channel_with_catalog(&pc1, LIBRARY, None, catalog.clone(), |_| {});
            let verify1 = async {
                let names = recv_library_frame(&mut rx1).await?;
                assert_eq!(names, json!(["alpha", "beta"]));
                assert!(!names.to_string().contains(&exe_str));
                let init = recv_library_frame(&mut rx1).await?;
                assert_eq!(init["result"], "state");
                assert_eq!(init["running"], json!([]));
                assert_eq!(init["owned"], json!([]));

                // Invalid index (5) and invalid close (37) must be ignored without closing stream.
                tx1.write_all(&[16, 0, 1, 5, 16, 0, 1, 37]).await?;
                // Close on unowned/pre-existing alpha (32) must be rejected.
                tx1.write_all(&[16, 0, 1, 32]).await?;
                let unowned = recv_library_frame(&mut rx1).await?;
                assert_eq!(unowned["result"], "unavailable");
                assert_eq!(unowned["index"], 0);
                assert!(preexisting.try_wait()?.is_none());

                // Open alpha (allow_stop = true) and beta (allow_stop = false).
                tx1.write_all(&[16, 0, 1, 0]).await?;
                let opened_a = recv_library_frame(&mut rx1).await?;
                assert_eq!(opened_a["result"], "opened");
                assert_eq!(opened_a["running"], json!([0]));
                assert_eq!(opened_a["owned"], json!([0]));

                tx1.write_all(&[16, 0, 1, 1]).await?;
                let opened_b = recv_library_frame(&mut rx1).await?;
                assert_eq!(opened_b["result"], "opened");
                assert_eq!(opened_b["running"], json!([0, 1]));
                assert_eq!(opened_b["owned"], json!([0]));
                Ok::<_, anyhow::Error>(())
            };
            tokio::select! {
                r = host1 => panic!("round 1 host ended early: {r:?}"),
                r = verify1 => r?,
            }
            drop((tx1, rx1));
            mobile1.close(0u32.into(), b"disconnect");
            pc1.close(0u32.into(), b"disconnect");

            let (alpha_pid, beta_pid) = {
                let guard = catalog.lock().await;
                (guard.pid("alpha").unwrap(), guard.pid("beta").unwrap())
            };
            assert_ne!(alpha_pid, preexisting.id());
            assert_ne!(beta_pid, preexisting.id());

            // Round 2: reconnect preserves PIDs, resumes same PID, blocks allow_stop=false, closes alpha.
            let (pc2, mobile2) = tokio::try_join!(
                async { server.accept().await.unwrap().await },
                client.connect(server.local_addr()?, "stream.local")?
            )?;
            let (mut tx2, mut rx2) = mobile2.open_bi().await?;
            tx2.write_all(b"EXT1").await?;
            let host2 = channel_with_catalog(&pc2, LIBRARY, None, catalog.clone(), |_| {});
            let verify2 = async {
                assert_eq!(
                    recv_library_frame(&mut rx2).await?,
                    json!(["alpha", "beta"])
                );
                let init = recv_library_frame(&mut rx2).await?;
                assert_eq!(init["result"], "state");
                assert_eq!(init["running"], json!([0, 1]));
                assert_eq!(init["owned"], json!([0]));

                // Resume alpha -> must reuse exact same PID.
                tx2.write_all(&[16, 0, 1, 0]).await?;
                let resumed = recv_library_frame(&mut rx2).await?;
                assert_eq!(resumed["result"], "resumed");
                assert_eq!(resumed["index"], 0);
                assert_eq!(catalog.lock().await.pid("alpha"), Some(alpha_pid));

                // Close beta (allow_stop = false) -> must be denied and keep beta PID.
                tx2.write_all(&[16, 0, 1, 33]).await?;
                let denied = recv_library_frame(&mut rx2).await?;
                assert_eq!(denied["result"], "denied");
                assert_eq!(denied["index"], 1);
                assert_eq!(denied["running"], json!([0, 1]));
                assert_eq!(catalog.lock().await.pid("beta"), Some(beta_pid));

                // Close alpha (allow_stop = true) -> must close and drop from running/owned.
                tx2.write_all(&[16, 0, 1, 32]).await?;
                let closed = recv_library_frame(&mut rx2).await?;
                assert_eq!(closed["result"], "closed");
                assert_eq!(closed["index"], 0);
                assert_eq!(closed["running"], json!([1]));
                assert_eq!(closed["owned"], json!([]));
                assert!(catalog.lock().await.pid("alpha").is_none());
                Ok::<_, anyhow::Error>(())
            };
            tokio::select! {
                r = host2 => panic!("round 2 host ended early: {r:?}"),
                r = verify2 => r?,
            }
            mobile2.close(0u32.into(), b"done");
            pc2.close(0u32.into(), b"done");
            Ok::<_, anyhow::Error>(())
        })
        .await;

        // Clean up any spawned children even if assertions failed.
        let _ = preexisting.kill();
        let _ = preexisting.wait();
        {
            catalog.lock().await.library.kill_all();
        }
        let _ = std::fs::remove_dir_all(&root);
        result?
    }

    #[cfg(windows)]
    use crate::virtual_camera as vcam;

    #[cfg(windows)]
    #[tokio::test]
    #[ignore]
    async fn obs_vcam_e2e_quic_ext1_to_directshow() -> Result<()> {
        use crate::pair::{Grants, Identity};
        use quinn::{ClientConfig, Endpoint};
        use std::sync::{
            Arc,
            atomic::{AtomicBool, AtomicU64, Ordering},
        };
        use tokio::time::Duration;

        // Build a 640x360 4-vertical-bar RGB test image and encode it as JPEG (<= 65535 bytes).
        const W: usize = 640;
        const H: usize = 360;
        let bars: [([u8; 3], &str); 4] = [
            ([235, 30, 30], "red"),
            ([30, 220, 40], "green"),
            ([35, 65, 240], "blue"),
            ([235, 235, 235], "white"),
        ];
        let mut rgb = vec![0u8; W * H * 3];
        for y in 0..H {
            for x in 0..W {
                let idx = (x * 4) / W;
                let off = (y * W + x) * 3;
                rgb[off..off + 3].copy_from_slice(&bars[idx].0);
            }
        }
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 85).encode(
            &rgb,
            W as u32,
            H as u32,
            image::ExtendedColorType::Rgb8,
        )?;
        assert!(
            (4..=65535).contains(&jpeg.len()),
            "jpeg len out of range: {}",
            jpeg.len()
        );
        assert_eq!(&jpeg[..2], &[0xff, 0xd8]);

        let identity = Identity::generate(Grants::Desktop)?;
        let mut roots = rustls::RootCertStore::empty();
        roots.add(identity.cert.clone().into())?;
        let (server, _, _) = crate::net::server_with("127.0.0.1:0".parse()?, identity)?;
        let mut client = Endpoint::client("127.0.0.1:0".parse()?)?;
        client.set_default_client_config(ClientConfig::with_root_certificates(roots.into())?);
        let (pc, mobile) = tokio::try_join!(
            async { server.accept().await.unwrap().await },
            client.connect(server.local_addr()?, "stream.local")?
        )?;

        let (mut cli_tx, _cli_rx) = mobile.open_bi().await?;
        cli_tx.write_all(b"EXT1").await?;
        let (host_tx, mut host_rx) = pc.accept_bi().await?;
        let mut magic = [0u8; 4];
        host_rx.read_exact(&mut magic).await?;
        assert_eq!(&magic, b"EXT1");

        let (_cmd_tx, mut cmd_rx) = tokio::sync::mpsc::channel::<String>(4);
        let published = Arc::new(AtomicU64::new(0));
        let exclusive_rejected = Arc::new(AtomicBool::new(false));
        let (frame_tx, frame_rx) = std::sync::mpsc::channel::<image::RgbImage>();
        let pub_clone = published.clone();
        let excl_clone = exclusive_rejected.clone();

        // Dedicated single-thread publisher owns virtual_camera::obs::Camera (just like devices.rs).
        let pub_thread = std::thread::spawn(move || {
            let mut cam: Option<vcam::obs::Camera> = None;
            while let Ok(img) = frame_rx.recv() {
                if cam.is_none() {
                    let opened = vcam::obs::Camera::open().expect("OBSVirtualCamVideo must open");
                    if vcam::obs::Camera::open().is_none() {
                        excl_clone.store(true, Ordering::SeqCst);
                    }
                    cam = Some(opened);
                }
                if let Some(c) = cam.as_mut() {
                    c.publish(&img);
                    pub_clone.fetch_add(1, Ordering::SeqCst);
                }
            }
            drop(cam);
        });

        // Host runs real extras::exchange() and forwards decoded EXT1 kind-8 frames to the publisher.
        let host_task = tokio::spawn(async move {
            let _ = exchange(
                host_tx,
                host_rx,
                true,
                VIRTUAL,
                Some(&mut cmd_rx),
                move |line| {
                    let Some(b64) = line.strip_prefix("extra 8 ") else {
                        return;
                    };
                    let Ok(bytes) = B64.decode(b64) else {
                        return;
                    };
                    let Some(img) = vcam::decode(&bytes) else {
                        return;
                    };
                    let _ = frame_tx.send(img);
                },
            )
            .await;
        });

        // Client streams 640x360 JPEG frames over EXT1 kind 8 at ~15 fps (66 ms spacing > 50 ms limit).
        let stop_sender = Arc::new(AtomicBool::new(false));
        let stop_clone = stop_sender.clone();
        let jpeg_send = jpeg.clone();
        let sender_task = tokio::spawn(async move {
            let mut sent = 0u64;
            while !stop_clone.load(Ordering::SeqCst) {
                if cli_tx.write_all(&[VIRTUAL]).await.is_err()
                    || cli_tx
                        .write_all(&(jpeg_send.len() as u16).to_be_bytes())
                        .await
                        .is_err()
                    || cli_tx.write_all(&jpeg_send).await.is_err()
                {
                    break;
                }
                sent += 1;
                tokio::time::sleep(Duration::from_millis(66)).await;
            }
            sent
        });

        // Wait until >= 3 frames are live in OBSVirtualCamVideo before opening DirectShow filter.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while published.load(Ordering::SeqCst) < 3 {
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for 3 published EXT1 kind-8 frames"
            );
            tokio::time::sleep(Duration::from_millis(25)).await;
        }

        let ff = std::path::PathBuf::from(
            "../target/ffmpeg-sdk/ffmpeg-9.1-full_build-shared/bin/ffmpeg.exe",
        );
        let ff_path = if ff.is_file() {
            ff
        } else {
            std::path::PathBuf::from(
                "target/ffmpeg-sdk/ffmpeg-9.1-full_build-shared/bin/ffmpeg.exe",
            )
        };
        let dshow = tokio::task::spawn_blocking(move || {
            std::process::Command::new(&ff_path)
                .args([
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-f",
                    "dshow",
                    "-i",
                    "video=OBS Virtual Camera",
                    "-frames:v",
                    "5",
                    "-f",
                    "rawvideo",
                    "-pix_fmt",
                    "rgb24",
                    "pipe:1",
                ])
                .output()
        })
        .await??;

        stop_sender.store(true, Ordering::SeqCst);
        let sent_frames = sender_task.await?;
        drop(_cmd_tx);
        mobile.close(0u32.into(), b"done");
        pc.close(0u32.into(), b"done");
        let _ = tokio::time::timeout(Duration::from_secs(2), host_task).await;

        // Release publisher and verify OBSVirtualCamVideo is completely gone.
        let _ = pub_thread.join();
        let published_frames = published.load(Ordering::SeqCst);
        let exclusive_lock_enforced = exclusive_rejected.load(Ordering::SeqCst);
        let clean_release = unsafe {
            use windows_sys::Win32::Foundation::CloseHandle;
            use windows_sys::Win32::System::Memory::{FILE_MAP_READ, OpenFileMappingW};
            let name: Vec<u16> = "OBSVirtualCamVideo\0".encode_utf16().collect();
            let h = OpenFileMappingW(FILE_MAP_READ, 0, name.as_ptr());
            if h.is_null() {
                true
            } else {
                CloseHandle(h);
                false
            }
        };

        let stderr_text = String::from_utf8_lossy(&dshow.stderr).trim().to_owned();
        assert!(
            dshow.status.success(),
            "ffmpeg dshow failed ({}): {stderr_text}",
            dshow.status
        );
        let expected_bytes = 5 * W * H * 3;
        assert_eq!(
            dshow.stdout.len(),
            expected_bytes,
            "unexpected dshow raw byte len: {} != {expected_bytes} (stderr: {stderr_text})",
            dshow.stdout.len()
        );

        let mut bar_results = Vec::new();
        let mut max_rgb_error: i32 = 0;
        for f_idx in 2..5 {
            let f_off = f_idx * W * H * 3;
            for (b_idx, (exp_rgb, name)) in bars.iter().enumerate() {
                let cx = b_idx * (W / 4) + W / 8;
                let cy = H / 2;
                let p = f_off + (cy * W + cx) * 3;
                let got = [dshow.stdout[p], dshow.stdout[p + 1], dshow.stdout[p + 2]];
                let err = (0..3)
                    .map(|c| (got[c] as i32 - exp_rgb[c] as i32).abs())
                    .max()
                    .unwrap();
                max_rgb_error = max_rgb_error.max(err);
                bar_results.push(serde_json::json!({
                    "frame": f_idx + 1,
                    "bar": name,
                    "expected_rgb": exp_rgb,
                    "captured_rgb": got,
                    "max_channel_error": err
                }));
            }
        }

        let report = serde_json::json!({
            "pipeline": "QUIC EXT1 kind 8 (640x360 JPEG) -> extras::exchange -> virtual_camera::decode -> OBSVirtualCamVideo -> DirectShow (OBS Virtual Camera) -> FFmpeg 9.1 dshow rgb24",
            "jpeg_bytes": jpeg.len(),
            "sent_frames": sent_frames,
            "published_frames": published_frames,
            "dshow_frames_read": 5,
            "dshow_raw_bytes": dshow.stdout.len(),
            "exclusive_lock_enforced": exclusive_lock_enforced,
            "clean_release": clean_release,
            "max_rgb_error": max_rgb_error,
            "rgb_tolerance": 16,
            "bars": bar_results,
            "dshow_stderr": stderr_text,
            "passed": exclusive_lock_enforced && clean_release && max_rgb_error <= 16
        });
        let out_path = if std::path::Path::new("../evidencias/m4").is_dir() {
            "../evidencias/m4/obs-vcam-e2e-windows.json"
        } else {
            "evidencias/m4/obs-vcam-e2e-windows.json"
        };
        std::fs::write(out_path, serde_json::to_vec_pretty(&report)?)?;
        println!("{}", serde_json::to_string_pretty(&report)?);

        assert!(
            exclusive_lock_enforced,
            "2nd OBSVirtualCamVideo writer must fail"
        );
        assert!(
            clean_release,
            "OBSVirtualCamVideo must be released after Drop"
        );
        assert!(
            max_rgb_error <= 16,
            "max_rgb_error {max_rgb_error} exceeded tolerance 16"
        );
        Ok(())
    }
}

#[cfg(test)]
mod clip_bin_tests {
    use super::*;

    #[tokio::test]
    async fn clip_bin_roundtrip_over_quic_with_4byte_length() -> Result<()> {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend(std::iter::repeat_n(0x42u8, 80_000));
        let wire = crate::clipboard::encode_png(&png).unwrap();
        assert!(wire.len() > u16::MAX as usize);
        assert!(valid(CLIP_BIN, wire.len(), TEXT, false));
        assert!(!valid(CLIP_BIN, wire.len(), CAMERA, false));
        assert!(content(CLIP_BIN, &wire));

        use crate::pair::{Grants, Identity};
        use quinn::{ClientConfig, Endpoint};

        let identity = Identity::generate(Grants::Desktop)?;
        let mut roots = rustls::RootCertStore::empty();
        roots.add(identity.cert.clone().into())?;
        let (server, _, _) = crate::net::server_with("127.0.0.1:0".parse()?, identity)?;
        let addr = server.local_addr()?;
        let mut client_ep = Endpoint::client("127.0.0.1:0".parse()?)?;
        client_ep.set_default_client_config(ClientConfig::with_root_certificates(roots.into())?);

        let (host_tx, mut host_rx) = tokio::sync::mpsc::channel::<String>(4);
        let (cli_tx, mut cli_rx) = tokio::sync::mpsc::channel::<String>(4);
        let (seen_tx, seen_rx) = tokio::sync::oneshot::channel::<Vec<u8>>();
        let seen_slot = std::sync::Arc::new(std::sync::Mutex::new(Some(seen_tx)));
        let host_task = tokio::spawn({
            let seen_slot = seen_slot.clone();
            async move {
                let conn = server.accept().await.unwrap().await?;
                let (tx, mut rx) = conn.accept_bi().await?;
                let mut magic = [0u8; 4];
                rx.read_exact(&mut magic).await?;
                assert_eq!(&magic, b"EXT1");
                exchange(tx, rx, true, TEXT, Some(&mut host_rx), |line| {
                    if let Some(b64) = line.strip_prefix("extra 32 ")
                        && let Ok(bytes) = B64.decode(b64)
                        && let Some(ch) = seen_slot.lock().unwrap().take()
                    {
                        let _ = ch.send(bytes);
                    }
                })
                .await
            }
        });
        let _ = host_tx;
        let cli_conn = client_ep.connect(addr, "stream.local")?.await?;
        let (mut tx, rx) = cli_conn.open_bi().await?;
        tx.write_all(b"EXT1").await?;
        let (nonce_tx, nonce_rx) = tokio::sync::oneshot::channel::<String>();
        let nonce_slot = std::sync::Arc::new(std::sync::Mutex::new(Some(nonce_tx)));
        let cli_task = tokio::spawn(async move {
            exchange(tx, rx, false, TEXT, Some(&mut cli_rx), |line| {
                if let Some(rest) = line.strip_prefix("extras ")
                    && let Some((_, nonce)) = rest.split_once(' ')
                    && let Some(ch) = nonce_slot.lock().unwrap().take()
                {
                    let _ = ch.send(nonce.to_owned());
                }
            })
            .await
        });
        let nonce = nonce_rx.await?;
        cli_tx
            .send(format!("{nonce} 32 {}", B64.encode(&wire)))
            .await?;
        let got = tokio::time::timeout(std::time::Duration::from_secs(5), seen_rx).await??;
        assert_eq!(got, wire);
        cli_task.abort();
        host_task.abort();
        Ok(())
    }
}
