//! First access with the password set on the computer.
use super::*;

const INFO: &[u8] = b"STREAM-INFO-1";
const BINDING: &[u8] = stream_access::PW_EXPORTER_LABEL;

/// How this phone appears in the list of devices of the computer.
#[derive(Clone, Default)]
pub(crate) struct Device {
    name: String,
    /// 32 hexadecimal digits kept by the app, so that a new access replaces the old one.
    id: Option<String>,
}
impl Device {
    pub(crate) fn new(name: &str, id: &str) -> Self {
        let mut clean = String::new();
        for c in name.trim().chars().filter(|c| !c.is_control()) {
            if clean.len() + c.len_utf8() > 48 {
                break;
            }
            clean.push(c);
        }
        let valid = id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit());
        Self {
            name: clean,
            id: valid.then(|| id.to_ascii_lowercase()),
        }
    }
}

struct Info {
    has_password: bool,
    device_ids: bool,
}
fn parse(answer: &[u8]) -> Option<Info> {
    let fields: serde_json::Value = serde_json::from_slice(answer.strip_prefix(INFO)?).ok()?;
    Some(Info {
        has_password: fields.get("has_password")?.as_bool()?,
        device_ids: fields.get("v")?.as_u64()? >= 4,
    })
}
async fn info(addr: SocketAddr) -> Option<Info> {
    let socket = UdpSocket::bind(bind_for(addr)).await.ok()?;
    socket.connect((addr.ip(), 4344)).await.ok()?;
    let mut buf = [0; 1200];
    for _ in 0..3 {
        socket.send(INFO).await.ok()?;
        if let Ok(Ok(n)) = timeout(Duration::from_millis(600), socket.recv(&mut buf)).await
            && let Some(info) = parse(&buf[..n])
        {
            return Some(info);
        }
    }
    None
}

/// A computer with a permanent password registers this phone and this returns the credential.
/// One that shares by password only lets it watch: the password itself opens each session.
pub(crate) async fn enter(
    addr: SocketAddr,
    password: &str,
    device: &Device,
    emit: &Emit<'_>,
) -> Result<String> {
    ensure!(
        stream_access::valid_host_password(password),
        "A senha tem de 4 a 128 caracteres, sem espaços nas pontas."
    );
    let response = lookup(addr).await?;
    match info(addr).await {
        Some(info) if info.has_password => {
            let (_ep, c) = dial(addr, response[1..].to_vec())
                .await
                .context("Conexão recusada. Confira o endereço e a porta UDP 4343.")?;
            register(&c, &response[1..], password, device, info.device_ids, emit).await
        }
        _ if stream_access::valid(password) => Ok(format!("pw:{password}")),
        _ => anyhow::bail!(
            "O computador está sem senha permanente. Defina uma no Stream do computador ou conecte sem senha."
        ),
    }
}

async fn read<const N: usize>(rx: &mut quinn::RecvStream) -> Result<[u8; N]> {
    let mut data = [0; N];
    timeout(Duration::from_secs(10), rx.read_exact(&mut data))
        .await
        .context("O computador não respondeu a tempo")?
        .context("O computador encerrou o pedido")?;
    Ok(data)
}

/// The client side of `PWP1` and `PWP2`. The password never leaves the phone.
pub(crate) async fn register(
    c: &Connection,
    cert: &[u8],
    password: &str,
    device: &Device,
    device_ids: bool,
    emit: &Emit<'_>,
) -> Result<String> {
    let (state, message) = stream_access::spake2_pw_start_client(password)?;
    let id = device.id.as_deref().filter(|_| device_ids);
    let mut intro = if id.is_some() { *b"PWP2" } else { *b"PWP1" }.to_vec();
    intro.push(device.name.len() as u8);
    intro.extend_from_slice(device.name.as_bytes());
    if let Some(id) = id {
        intro.push(id.len() as u8);
        intro.extend_from_slice(id.as_bytes());
    }
    intro.extend_from_slice(&(message.len() as u16).to_be_bytes());
    intro.extend_from_slice(&message);
    let (mut tx, mut rx) = c.open_bi().await?;
    tx.write_all(&intro).await?;

    match read::<1>(&mut rx).await?[0] {
        1 => {}
        0 => anyhow::bail!("O computador está sem senha permanente."),
        3 => anyhow::bail!("O computador chegou ao limite de 16 aparelhos."),
        b'B' => anyhow::bail!("O computador já está em uma sessão com outro aparelho."),
        _ => anyhow::bail!("O computador recusou o acesso por senha."),
    }
    let length = usize::from(u16::from_be_bytes(read(&mut rx).await?));
    ensure!((1..=64).contains(&length), "Resposta inválida");
    let mut answer = vec![0; length];
    timeout(WAIT, rx.read_exact(&mut answer)).await??;
    let key = state
        .finish(&answer)
        .map_err(|_| anyhow::anyhow!("Resposta inválida"))?;
    let binding = stream_access::export_binding(c, BINDING)?;
    tx.write_all(&stream_access::pair_tag(&key, b"client", &binding))
        .await?;
    ensure!(
        read(&mut rx).await? == [1],
        "Senha incorreta. Use a senha permanente definida no Stream do computador."
    );
    // The computer proves that it knows the password too, before anything is saved.
    ensure!(
        stream_access::verify_pair_tag(&key, b"server", &binding, &read(&mut rx).await?),
        "O computador não comprovou a senha"
    );
    let secret: [u8; 32] = read(&mut rx).await?;
    let token = format!("{}.{}", B64.encode(cert), B64.encode(secret));
    ensure!(emit(3, token.as_bytes()), "Falha ao guardar o vínculo");
    tx.write_all(&[1]).await?;
    ensure!(&read(&mut rx).await? == b"OK", "Resposta inválida");
    c.close(0u32.into(), b"paired");
    Ok(token)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const SECRET: [u8; 32] = [7; 32];
    const ID: &str = "0123456789ABCDEF0123456789abcdef";

    struct Outcome {
        result: Result<String>,
        saved: Option<String>,
        intro: Vec<u8>,
        confirmed: bool,
        cert: Vec<u8>,
    }

    /// `refusal`: the first byte of the computer, instead of going on. `honest`: false sends a wrong proof.
    async fn attempt(
        typed: &str,
        real: &str,
        device: &Device,
        device_ids: bool,
        refusal: Option<&'static [u8]>,
        honest: bool,
    ) -> Result<Outcome> {
        let id = rcgen::generate_simple_self_signed(vec!["stream.local".into()])?;
        let cert = id.cert.der().clone();
        let server = Endpoint::server(
            quinn::ServerConfig::with_single_cert(
                vec![cert.clone()],
                rustls::pki_types::PrivatePkcs8KeyDer::from(id.key_pair.serialize_der()).into(),
            )?,
            "127.0.0.1:0".parse()?,
        )?;
        let addr = server.local_addr()?;
        let saved = RefCell::new(None);
        let emit = |kind: i32, data: &[u8]| {
            assert_eq!(kind, 3);
            *saved.borrow_mut() = Some(String::from_utf8(data.to_vec()).unwrap());
            true
        };
        let host = async {
            let c = server.accept().await.unwrap().await?;
            let (mut tx, mut rx) = c.accept_bi().await?;
            let mut intro = read::<5>(&mut rx).await?.to_vec();
            let mut name = vec![0; usize::from(intro[4])];
            rx.read_exact(&mut name).await?;
            intro.extend(name);
            if intro.starts_with(b"PWP2") {
                intro.extend(read::<33>(&mut rx).await?);
            }
            let mut message = vec![0; usize::from(u16::from_be_bytes(read(&mut rx).await?))];
            rx.read_exact(&mut message).await?;
            if let Some(refusal) = refusal {
                tx.write_all(refusal).await?;
                c.closed().await;
                return Ok((intro, false));
            }
            let (answer, key) = stream_access::spake2_pw_host_step(real, &message)?;
            let binding = stream_access::export_binding(&c, BINDING)?;
            tx.write_all(&[1]).await?;
            tx.write_all(&(answer.len() as u16).to_be_bytes()).await?;
            tx.write_all(&answer).await?;
            let proof = read(&mut rx).await?;
            if honest && !stream_access::verify_pair_tag(&key, b"client", &binding, &proof) {
                tx.write_all(&[0]).await?;
                c.closed().await;
                return Ok((intro, false));
            }
            tx.write_all(&[1]).await?;
            tx.write_all(&stream_access::pair_tag(&key, b"server", &binding))
                .await?;
            tx.write_all(&SECRET).await?;
            let confirmed = read::<1>(&mut rx).await.is_ok_and(|ack| ack == [1]);
            if confirmed {
                tx.write_all(b"OK").await?;
                c.closed().await;
            }
            Ok::<_, anyhow::Error>((intro, confirmed))
        };
        let client = async {
            let (_ep, c) = dial(addr, cert.to_vec()).await?;
            let result = register(&c, &cert, typed, device, device_ids, &emit).await;
            c.close(0u32.into(), b"done");
            Ok::<_, anyhow::Error>(result)
        };
        let (host, client) = timeout(WAIT, async { tokio::join!(host, client) }).await?;
        let (intro, confirmed) = host?;
        Ok(Outcome {
            result: client?,
            saved: saved.into_inner(),
            intro,
            confirmed,
            cert: cert.to_vec(),
        })
    }

    #[tokio::test]
    async fn short_password_registers_and_saves_before_confirming() -> Result<()> {
        let phone = Device::new(" iPhone de Zé\n", ID);
        let done = attempt("çé 1", "çé 1", &phone, true, None, true).await?;
        let token = done.result?;
        assert_eq!(
            token,
            format!("{}.{}", B64.encode(&done.cert), B64.encode(SECRET))
        );
        assert_eq!(done.saved, Some(token));
        assert!(done.confirmed);
        let name = "iPhone de Zé";
        let mut intro = b"PWP2".to_vec();
        intro.push(name.len() as u8);
        intro.extend(name.as_bytes());
        intro.push(32);
        intro.extend(ID.to_ascii_lowercase().as_bytes());
        assert_eq!(done.intro, intro);
        Ok(())
    }

    #[tokio::test]
    async fn older_computer_or_missing_id_uses_the_first_format() -> Result<()> {
        for (device, device_ids) in [
            (Device::new("iPhone", ID), false),
            (Device::new("iPhone", "short"), true),
        ] {
            let done = attempt("1234", "1234", &device, device_ids, None, true).await?;
            assert!(done.result.is_ok());
            assert_eq!(done.intro, b"PWP1\x06iPhone");
        }
        Ok(())
    }

    #[tokio::test]
    async fn wrong_password_or_false_computer_saves_nothing() -> Result<()> {
        let device = Device::default();
        let wrong = attempt("1234", "4321", &device, true, None, true).await?;
        assert!(
            wrong
                .result
                .unwrap_err()
                .to_string()
                .contains("Senha incorreta")
        );
        assert!(wrong.saved.is_none() && !wrong.confirmed);
        // It accepts any password but cannot prove that it knows this one.
        let fake = attempt("1234", "4321", &device, true, None, false).await?;
        assert!(
            fake.result
                .unwrap_err()
                .to_string()
                .contains("não comprovou")
        );
        assert!(fake.saved.is_none() && !fake.confirmed);
        Ok(())
    }

    #[tokio::test]
    async fn refusals_say_why() -> Result<()> {
        for (answer, reason) in [
            (&b"\0"[..], "sem senha"),
            (b"\x03", "16 aparelhos"),
            (b"BSY0", "outro aparelho"),
            (b"\x02", "recusou"),
        ] {
            let done =
                attempt("1234", "1234", &Device::default(), true, Some(answer), true).await?;
            let text = done.result.unwrap_err().to_string();
            assert!(text.contains(reason), "{text}");
            assert!(done.saved.is_none());
        }
        Ok(())
    }

    #[test]
    fn computer_information_and_device() {
        let answer = |json: &str| parse(&[INFO, json.as_bytes()].concat());
        let now =
            answer(r#"{"name":"PC \"v\":1","has_password":true,"v":4,"busy":false}"#).unwrap();
        assert!(now.has_password && now.device_ids);
        let old = answer(r#"{"name":"PC","has_password":false,"v":3}"#).unwrap();
        assert!(!old.has_password && !old.device_ids);
        assert!(answer("{}").is_none() && answer("").is_none() && parse(b"other").is_none());
        let long = Device::new(&"é".repeat(40), &"g".repeat(32));
        assert!(long.name.len() == 48 && long.id.is_none());
    }
}
