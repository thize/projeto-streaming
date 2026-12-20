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
    mask & kind != 0
        && match kind {
            LIBRARY if receiving_host => size == 1,
            LIBRARY => (2..=4096).contains(&size),
            TEXT => (1..=16384).contains(&size),
            VIRTUAL => receiving_host && (4..=65535).contains(&size),
            CAMERA => receiving_host && size == FRAME,
            _ => false,
        }
}
fn library_command(data: &[u8]) -> bool {
    matches!(data, [0..=23 | 32..=55])
}
fn content(kind: u8, data: &[u8]) -> bool {
    kind != TEXT || (!data.contains(&0) && std::str::from_utf8(data).is_ok())
}
fn input() -> Receiver<String> {
    use std::io::BufRead;
    let (tx, rx) = tokio::sync::mpsc::channel(3);
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if tx.blocking_send(line).is_err() {
                break;
            }
        }
    });
    rx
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
    let (mut tx, mut rx) = if host {
        c.accept_bi().await?
    } else {
        c.open_bi().await?
    };
    if host {
        let mut magic = [0; 4];
        rx.read_exact(&mut magic).await?;
        ensure!(&magic == b"EXT1");
    } else {
        tx.write_all(b"EXT1").await?
    }
    exchange(tx, rx, host, mask, commands, |line| println!("{line}")).await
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
                local = input();
                &mut local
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
            tx.write_all(&(data.len() as u16).to_be_bytes()).await?;
            tx.write_all(&data).await?;
        }
        anyhow::bail!("interface encerrada")
    };
    let receive = async {
        let mut last = [None; 17];
        loop {
            let mut header = [0; 3];
            rx.read_exact(&mut header).await?;
            let kind = header[0];
            let size = u16::from_be_bytes([header[1], header[2]]) as usize;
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
                    if !matches!(kind, LIBRARY | TEXT) {
                        continue;
                    }
                    // Preserve ordered text and catalog messages, even in a burst.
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
}
