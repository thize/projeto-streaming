// Linux desktop integration. Never pass a credential through argv or the environment.
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use std::{
    io::Write,
    process::{Command, Stdio},
};

fn command(op: &str, reference: &[u8]) -> Result<Command> {
    ensure!(reference.len() == 32);
    let mut command = Command::new("secret-tool");
    command.arg(op);
    if op == "store" {
        command.arg("--label=Stream — dispositivo autorizado");
    }
    command.args([
        "application",
        "local.stream.desktop",
        "record",
        &B64.encode(reference),
    ]);
    command.stderr(Stdio::null()).stdin(Stdio::null());
    Ok(command)
}

/// secret-tool takes a value that starts with a dash for an option and refuses it.
fn fresh_reference() -> [u8; 32] {
    loop {
        let reference = rand::random::<[u8; 32]>();
        if !B64.encode(reference).starts_with('-') {
            return reference;
        }
    }
}

pub fn store(bytes: &[u8]) -> Result<Vec<u8>> {
    ensure!((1..=16384).contains(&bytes.len()));
    let reference = fresh_reference();
    let mut child = command("store", &reference)?
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Instale libsecret-tools e habilite o cofre da sessão")?;
    let sent = child
        .stdin
        .take()
        .unwrap()
        .write_all(B64.encode(bytes).as_bytes());
    let out = child.wait_with_output()?;
    if sent.is_err() || !out.status.success() {
        let reason = String::from_utf8_lossy(&out.stderr);
        crate::session_log::warn(
            "secret",
            &format!("store {}: {}", out.status, reason.trim()),
        );
        bail!("Não foi possível salvar a credencial");
    }
    Ok(reference.to_vec())
}
pub fn load(reference: &[u8]) -> Result<Vec<u8>> {
    let out = command("lookup", reference)?.output()?;
    ensure!(
        out.status.success() && out.stdout.len() <= 22000,
        "Credencial indisponível"
    );
    Ok(B64.decode(std::str::from_utf8(&out.stdout)?.trim())?)
}
pub fn delete(reference: &[u8]) -> Result<()> {
    ensure!(
        command("clear", reference)?.status()?.success(),
        "Não foi possível apagar a credencial"
    );
    Ok(())
}
pub fn capture(display: &str, fps: u32, vaapi: bool) -> Result<Vec<String>> {
    // x11grab must never open a network display by default.
    let suffix = display
        .strip_prefix(':')
        .context("Defina DISPLAY para uma tela X11 local")?;
    ensure!(
        suffix.len() <= 12
            && suffix.split('.').count() <= 2
            && suffix
                .split('.')
                .all(|s| !s.is_empty() && s.bytes().all(|v| v.is_ascii_digit()))
    );
    let mut args = Vec::new();
    if vaapi {
        args.extend(["-vaapi_device".to_owned(), "/dev/dri/renderD128".to_owned()]);
    }
    args.extend(
        [
            "-f",
            "x11grab",
            "-draw_mouse",
            "1",
            "-framerate",
            &fps.to_string(),
            "-i",
            display,
        ]
        .map(String::from),
    );
    if vaapi {
        args.extend(["-vf".to_owned(), "format=nv12,hwupload".to_owned()]);
    }
    Ok(args)
}
#[test]
fn local_display_and_opaque_reference() {
    assert!(capture("remote:0", 60, false).is_err());
    assert!(
        capture(":0.0", 60, true)
            .unwrap()
            .contains(&"format=nv12,hwupload".to_string())
    );
    assert!(capture(":0", 30, false).is_ok());
    assert!(command("lookup", &[1; 31]).is_err());
    assert!(command("store", &[2; 32]).is_ok());
}

#[test]
fn a_reference_is_never_taken_for_an_option() {
    assert!((0..2000).all(|_| !B64.encode(fresh_reference()).starts_with('-')));
}

// Use only the node and restricted remote returned by the same portal session.
// There is deliberately no X11 fallback when selection is refused or revoked.
fn pipewire_args(node: u32, fps: u32) -> Result<Vec<String>> {
    ensure!(node != u32::MAX && (15..=144).contains(&fps));
    Ok([
        "-q",
        "pipewiresrc",
        "fd=0",
        &format!("path={node}"),
        "do-timestamp=true",
        "!",
        "queue",
        "max-size-buffers=2",
        "leaky=downstream",
        "!",
        "videoconvert",
        "!",
        "videorate",
        "!",
        &format!("video/x-raw,format=I420,framerate={fps}/1"),
        "!",
        "y4menc",
        "!",
        "fdsink",
        "fd=1",
        "sync=false",
    ]
    .map(String::from)
    .into())
}

#[cfg(target_os = "linux")]
mod portal {
    use super::*;
    use ashpd::desktop::{
        PersistMode,
        screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType},
    };
    use futures_util::StreamExt;
    use std::{cell::RefCell, net::SocketAddr, os::fd::OwnedFd};
    use tokio::process::{Child, Command as AsyncCommand};

    tokio::task_local! {
        static SOURCE: RefCell<Option<(OwnedFd,u32)>>;
    }

    pub async fn host(addr: SocketAddr) -> Result<()> {
        let proxy = Screencast::new()
            .await
            .context("Portal de captura indisponível")?;
        let session = proxy.create_session(Default::default()).await?;
        let mut closed = session.receive_closed().await?;
        let mut options = SelectSourcesOptions::default()
            .set_sources(SourceType::Monitor | SourceType::Window)
            .set_multiple(false)
            .set_persist_mode(PersistMode::DoNot);
        if proxy
            .available_cursor_modes()
            .await?
            .contains(CursorMode::Embedded)
        {
            options = options.set_cursor_mode(CursorMode::Embedded);
        }
        proxy.select_sources(&session, options).await?.response()?;
        let response = proxy
            .start(&session, None, Default::default())
            .await?
            .response()?;
        let [stream] = response.streams() else {
            anyhow::bail!("Selecione uma janela ou monitor")
        };
        let node = stream.pipe_wire_node_id();
        let fd = proxy
            .open_pipe_wire_remote(&session, Default::default())
            .await?;
        let result = tokio::select! {
            biased;
            _=closed.next()=>anyhow::bail!("Compartilhamento encerrado pelo portal"),
            result=SOURCE.scope(RefCell::new(Some((fd,node))),crate::net::host(addr,"portal"))=>result,
        };
        session.close().await?;
        result
    }

    pub fn connect(encoder: &mut AsyncCommand, fps: u32, vaapi: bool) -> Result<Child> {
        let (fd, node) = SOURCE
            .try_with(|s| s.borrow_mut().take())
            .ok()
            .flatten()
            .context("Selecione a tela com stream host portal antes de capturar")?;
        let (reader, writer) = std::io::pipe()?;
        let capture = AsyncCommand::new("gst-launch-1.0")
            .stdin(Stdio::from(fd))
            .stdout(writer)
            .args(pipewire_args(node, fps)?)
            .kill_on_drop(true)
            .spawn()
            .context("Instale GStreamer com PipeWire e y4menc")?;
        encoder.stdin(reader);
        if vaapi {
            encoder.args(["-vaapi_device", "/dev/dri/renderD128"]);
        }
        encoder.args(["-f", "yuv4mpegpipe", "-i", "pipe:0"]);
        if vaapi {
            encoder.args(["-vf", "format=nv12,hwupload"]);
        }
        Ok(capture)
    }
}
#[cfg(target_os = "linux")]
pub use portal::{connect, host};

#[test]
fn portal_pipeline_has_no_global_source() {
    let args = pipewire_args(137, 60).unwrap();
    assert!(args.iter().any(|a| a == "fd=0"));
    assert!(args.iter().any(|a| a == "path=137"));
    assert!(
        args.iter()
            .any(|a| a == "video/x-raw,format=I420,framerate=60/1")
    );
    assert!(pipewire_args(u32::MAX, 60).is_err());
    assert!(pipewire_args(1, 0).is_err());
}
