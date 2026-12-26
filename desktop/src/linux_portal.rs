//! One portal session for as long as the process shares the screen: the person chooses once, and
//! every connection gets its own PipeWire descriptor. With RemoteDesktop it also carries input.
use anyhow::{Context, Result, ensure};
use ashpd::desktop::{
    PersistMode, Session,
    remote_desktop::{Axis, DeviceType, KeyState, RemoteDesktop, SelectDevicesOptions},
    screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType},
};
use futures_util::StreamExt;
use std::{
    os::fd::OwnedFd,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
};
use tokio::sync::mpsc;

/// Input for the portal. Coordinates are 0..65535 over the shared screen.
pub enum Event {
    Key(u16, bool),
    Button(u16, bool),
    Absolute(u16, u16),
    Relative(i32, i32),
    /// Whole notches, positive up and right.
    Wheel(i32, i32),
}

struct Shared {
    node: u32,
    size: Option<(i32, i32)>,
    position: Option<(i32, i32)>,
    input: Option<mpsc::UnboundedSender<Event>>,
    /// The session was opened for control, and the system had how to ask for it.
    control: bool,
    asked: bool,
    window: bool,
    closed: Arc<AtomicBool>,
    remote: Mutex<Option<OwnedFd>>,
    fresh: mpsc::UnboundedSender<()>,
    ready: tokio::sync::Mutex<mpsc::UnboundedReceiver<()>>,
}

static CURRENT: Mutex<Option<Arc<Shared>>> = Mutex::new(None);
static OPENING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn current() -> Option<Arc<Shared>> {
    CURRENT
        .lock()
        .ok()?
        .clone()
        .filter(|s| !s.closed.load(Relaxed))
}

/// The descriptor prepared for the next capture and the node it shows.
pub fn remote() -> Result<(OwnedFd, u32)> {
    let shared = current().context("o compartilhamento pelo portal não está aberto")?;
    let fd = shared
        .remote
        .lock()
        .ok()
        .and_then(|mut fd| fd.take())
        .context("o portal não entregou a tela")?;
    Ok((fd, shared.node))
}

/// Ends the share, so the system stops showing the screen as shared.
pub fn close() {
    if let Ok(mut slot) = CURRENT.lock() {
        *slot = None;
    }
}

/// Where to send input, when the portal granted control.
pub fn input() -> Option<mpsc::UnboundedSender<Event>> {
    current()?.input.clone()
}

/// The person shared the screen and said no to the control.
pub fn refused() -> bool {
    current().is_some_and(|s| s.asked && s.input.is_none())
}

/// Size of what is shared, and whether it is a single window.
pub fn picture() -> Option<(Option<(u32, u32)>, bool)> {
    let shared = current()?;
    let size = shared
        .size
        .and_then(|(w, h)| Some((u32::try_from(w).ok()?, u32::try_from(h).ok()?)));
    Some((size, shared.window))
}

/// Position and size of the shared monitor in the desktop. A window has no position.
pub fn area() -> Option<(i32, i32, u32, u32)> {
    let shared = current()?;
    let ((x, y), (w, h)) = (shared.position?, shared.size?);
    Some((x, y, u32::try_from(w).ok()?, u32::try_from(h).ok()?))
}

/// What the portal gave to bring the last choice back without asking. It only works for this user
/// and this program, and the system can revoke it.
fn token_file() -> Option<std::path::PathBuf> {
    Some(std::path::PathBuf::from(std::env::var_os("HOME")?).join("stream/portal"))
}

fn saved_token() -> Option<String> {
    let text = std::fs::read_to_string(token_file()?).ok()?;
    let token = text.trim();
    (!token.is_empty() && token.len() <= 256).then(|| token.to_owned())
}

fn save_token(token: Option<&str>) {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    let Some(path) = token_file() else { return };
    let Some(token) = token else {
        let _ = std::fs::remove_file(path);
        return;
    };
    let write = || -> std::io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::File::options()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&path)?
            .write_all(token.as_bytes())
    };
    if let Err(e) = write() {
        eprintln!("portal_choice_not_saved: {e}");
    }
}

/// Opens the session when needed and leaves a descriptor ready. The system asks the person unless
/// `remember` finds the choice made before.
pub async fn prepare(control: bool, remember: bool) -> Result<()> {
    let _turn = OPENING.lock().await;
    // A session opened only to watch cannot gain control: the person has to be asked again.
    let shared = match current().filter(|s| s.control || !control) {
        Some(shared) => shared,
        None => {
            close();
            let shared = open(control, remember).await?;
            if let Ok(mut slot) = CURRENT.lock() {
                *slot = Some(shared.clone());
            }
            shared
        }
    };
    if shared.remote.lock().is_ok_and(|fd| fd.is_some()) {
        return Ok(());
    }
    shared
        .fresh
        .send(())
        .ok()
        .context("o portal encerrou o compartilhamento")?;
    shared
        .ready
        .lock()
        .await
        .recv()
        .await
        .context("o portal não entregou a tela")
}

enum Kind {
    Cast(Session<Screencast>),
    Control(RemoteDesktop, Session<RemoteDesktop>),
}

async fn select<T>(
    cast: &Screencast,
    session: &Session<T>,
    persist: PersistMode,
    token: Option<&str>,
) -> Result<()>
where
    T: ashpd::desktop::screencast::IsScreencastSession,
{
    let mut options = SelectSourcesOptions::default()
        .set_sources(SourceType::Monitor | SourceType::Window)
        .set_multiple(false)
        .set_persist_mode(persist)
        .set_restore_token(token);
    let modes = cast.available_cursor_modes().await?;
    // Metadata lets the capture send the pointer on its own.
    if modes.contains(CursorMode::Metadata) {
        options = options.set_cursor_mode(CursorMode::Metadata);
    } else if modes.contains(CursorMode::Embedded) {
        options = options.set_cursor_mode(CursorMode::Embedded);
    }
    cast.select_sources(session, options).await?.response()?;
    Ok(())
}

async fn open(control: bool, remember: bool) -> Result<Arc<Shared>> {
    let token = if remember { saved_token() } else { None };
    let token = token.as_deref();
    let persist = if remember {
        PersistMode::ExplicitlyRevoked
    } else {
        PersistMode::DoNot
    };
    let cast = Screencast::new()
        .await
        .context("Portal de captura indisponível")?;
    let desktop = if control {
        RemoteDesktop::new().await.ok()
    } else {
        None
    };
    let asked = desktop.is_some();
    let describe = |s: &ashpd::desktop::screencast::Stream| {
        let window = s.source_type() == Some(SourceType::Window);
        (s.pipe_wire_node_id(), s.size(), s.position(), window)
    };
    let (kind, stream, granted) = match desktop {
        Some(desktop) => {
            let session = desktop.create_session(Default::default()).await?;
            desktop
                .select_devices(
                    &session,
                    SelectDevicesOptions::default()
                        .set_devices(DeviceType::Keyboard | DeviceType::Pointer)
                        .set_persist_mode(persist)
                        .set_restore_token(token),
                )
                .await?
                .response()?;
            // With control, only the devices take the token.
            select(&cast, &session, PersistMode::DoNot, None).await?;
            let response = desktop
                .start(&session, None, Default::default())
                .await?
                .response()?;
            let [stream] = response.streams() else {
                anyhow::bail!("Selecione uma janela ou monitor")
            };
            save_token(response.restore_token());
            let stream = describe(stream);
            // The person may share the screen and refuse the control.
            let granted = response
                .devices()
                .contains(DeviceType::Keyboard | DeviceType::Pointer);
            (Kind::Control(desktop, session), stream, granted)
        }
        None => {
            let session = cast.create_session(Default::default()).await?;
            select(&cast, &session, persist, token).await?;
            let response = cast
                .start(&session, None, Default::default())
                .await?
                .response()?;
            let [stream] = response.streams() else {
                anyhow::bail!("Selecione uma janela ou monitor")
            };
            save_token(response.restore_token());
            let stream = describe(stream);
            (Kind::Cast(session), stream, false)
        }
    };
    let (node, size, position, window) = stream;
    ensure!(node != u32::MAX, "nó de captura inválido");
    let closed = Arc::new(AtomicBool::new(false));
    let (fresh, mut wanted) = mpsc::unbounded_channel();
    let (done, ready) = mpsc::unbounded_channel();
    let (input, events) = if granted {
        let (tx, rx) = mpsc::unbounded_channel();
        (Some(tx), Some(rx))
    } else {
        (None, None)
    };
    eprintln!("linux_portal=open control={}", u8::from(granted));
    let shared = Arc::new(Shared {
        node,
        size,
        position,
        input,
        control,
        asked,
        window,
        closed: closed.clone(),
        remote: Mutex::new(None),
        fresh,
        ready: tokio::sync::Mutex::new(ready),
    });
    let weak = Arc::downgrade(&shared);
    tokio::spawn(async move {
        let mut events = events;
        {
            let ended = async {
                match &kind {
                    Kind::Cast(session) => {
                        if let Ok(mut closed) = session.receive_closed().await {
                            closed.next().await;
                        }
                    }
                    Kind::Control(_, session) => {
                        if let Ok(mut closed) = session.receive_closed().await {
                            closed.next().await;
                        }
                    }
                }
            };
            tokio::pin!(ended);
            loop {
                tokio::select! {
                    _ = &mut ended => break,
                    request = wanted.recv() => {
                        if request.is_none() {
                            break;
                        }
                        let opened = match &kind {
                            Kind::Cast(session) => cast.open_pipe_wire_remote(session, Default::default()).await,
                            Kind::Control(_, session) => cast.open_pipe_wire_remote(session, Default::default()).await,
                        };
                        let Some(shared) = weak.upgrade() else { break };
                        match opened {
                            Ok(fd) => {
                                if let Ok(mut slot) = shared.remote.lock() {
                                    *slot = Some(fd);
                                }
                                let _ = done.send(());
                            }
                            Err(e) => {
                                eprintln!("portal_stopped: {e}");
                                break;
                            }
                        }
                    }
                    event = async {
                        match events.as_mut() {
                            Some(events) => events.recv().await,
                            None => std::future::pending().await,
                        }
                    } => {
                        let Some(event) = event else { break };
                        if let Kind::Control(desktop, session) = &kind
                            && let Err(e) = notify(desktop, session, node, size, event).await
                        {
                            eprintln!("portal_input_failed: {e}");
                        }
                    }
                }
            }
        }
        // Waiters of `prepare` see the channel close.
        closed.store(true, Relaxed);
        drop(done);
        match kind {
            Kind::Cast(session) => {
                let _ = session.close().await;
            }
            Kind::Control(_, session) => {
                let _ = session.close().await;
            }
        }
    });
    Ok(shared)
}

async fn notify(
    desktop: &RemoteDesktop,
    session: &Session<RemoteDesktop>,
    node: u32,
    size: Option<(i32, i32)>,
    event: Event,
) -> ashpd::Result<()> {
    let state = |down| {
        if down {
            KeyState::Pressed
        } else {
            KeyState::Released
        }
    };
    match event {
        Event::Key(code, down) => {
            desktop
                .notify_keyboard_keycode(session, i32::from(code), state(down), Default::default())
                .await
        }
        Event::Button(code, down) => {
            desktop
                .notify_pointer_button(session, i32::from(code), state(down), Default::default())
                .await
        }
        Event::Absolute(x, y) => {
            let (w, h) = size.unwrap_or((1920, 1080));
            let at = |q: u16, len: i32| f64::from(q) * f64::from((len - 1).max(0)) / 65535.;
            desktop
                .notify_pointer_motion_absolute(
                    session,
                    node,
                    at(x, w),
                    at(y, h),
                    Default::default(),
                )
                .await
        }
        Event::Relative(dx, dy) => {
            desktop
                .notify_pointer_motion(session, f64::from(dx), f64::from(dy), Default::default())
                .await
        }
        Event::Wheel(vertical, horizontal) => {
            // The portal counts down as positive.
            for (axis, steps) in [(Axis::Vertical, -vertical), (Axis::Horizontal, horizontal)] {
                if steps != 0 {
                    desktop
                        .notify_pointer_axis_discrete(session, axis, steps, Default::default())
                        .await?;
                }
            }
            Ok(())
        }
    }
}
