//! The player window and its input. They outlive a connection: when the network drops, the window
//! stays open with the last frame and a new connection takes it over.
use crate::net::{DesktopInputRouter, DesktopRoute};
use crate::notice::Notice;
use anyhow::{Context, Result};
use quinn::Connection;
use std::{
    process::ExitStatus,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::{Child, ChildStdout},
    sync::{mpsc, watch},
    task::JoinHandle,
    time::{Instant, timeout},
};

/// Packets come at least once a second in a live session, so this much silence is an outage.
const SILENCE_MS: u64 = 2500;
/// A player that never says the image is on screen must not leave the app waiting for it.
const IMAGE_LIMIT: Duration = Duration::from_secs(3);

pub(crate) struct AbortOnDrop(pub JoinHandle<()>);
impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Signal {
    FirstFrame,
    DecoderFailed,
    VideoTimeout,
}

impl Signal {
    /// What a line of the player's stderr says.
    fn read(line: &str) -> Option<Self> {
        if line.contains("first_frame_rendered=1") {
            Some(Self::FirstFrame)
        } else if line.contains("player_decoder_failed=1") {
            Some(Self::DecoderFailed)
        } else if line.contains("player_video_timeout=1") {
            Some(Self::VideoTimeout)
        } else {
            None
        }
    }
}

/// Holds "video ready" until the window shows the first image of a session. Each method answers
/// true when it is time to say it, which happens once.
pub(crate) struct FirstImage {
    reported: bool,
    waiting: Option<Instant>,
    told: bool,
}

impl FirstImage {
    /// `reported` is false for a player that does not tell when it shows something.
    pub fn new(reported: bool) -> Self {
        Self {
            reported,
            waiting: None,
            told: false,
        }
    }

    /// A frame went to the window.
    pub fn arrived(&mut self, now: Instant) -> bool {
        if self.told || self.waiting.is_some() {
            return false;
        }
        self.told = !self.reported;
        self.waiting = self.reported.then_some(now);
        self.told
    }

    /// The player showed an image. Before any frame of this session, it is an older one.
    pub fn presented(&mut self) -> bool {
        let first = self.waiting.take().is_some();
        self.told |= first;
        first
    }

    pub fn overdue(&mut self, now: Instant) -> bool {
        self.waiting
            .is_some_and(|since| now.duration_since(since) >= IMAGE_LIMIT)
            && self.presented()
    }
}

/// What the player was opened for. Another session may only take it over with the same needs.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Purpose {
    pub rfd: bool,
    pub desktop: bool,
    pub microphone: bool,
}

/// Where the input of the window goes while there is a session.
pub(crate) struct Link {
    pub connection: Connection,
    pub ordered: Option<mpsc::Sender<[u8; 24]>>,
    pub ticket: watch::Receiver<Option<[u8; 16]>>,
    pub mute: Option<crate::audio::Mute>,
    paused: AtomicBool,
}

impl Link {
    pub fn new(
        connection: Connection,
        ordered: Option<mpsc::Sender<[u8; 24]>>,
        ticket: watch::Receiver<Option<[u8; 16]>>,
        mute: Option<crate::audio::Mute>,
    ) -> Self {
        Self {
            connection,
            ordered,
            ticket,
            mute,
            paused: AtomicBool::new(false),
        }
    }

    /// Nothing typed during an outage may arrive later, all at once. What was held when it began
    /// is let go as soon as the host hears from us again.
    fn pause(&self, paused: bool) {
        if paused && let Some(ordered) = &self.ordered {
            let mut release = [0u8; 24];
            release[4] = 16;
            release[5] = 2;
            let _ = ordered.try_send(release);
        }
        self.paused.store(paused, Relaxed);
    }
}

#[derive(Default)]
struct Controls {
    link: Mutex<Option<Arc<Link>>>,
    muted: AtomicBool,
}

/// Disconnects the input when the session ends, however it ends.
pub(crate) struct Plugged(Arc<Controls>);
impl Drop for Plugged {
    fn drop(&mut self) {
        self.0.link.lock().unwrap().take();
    }
}

/// Shows short notices over the image and passes them on to the app. Any part of the session can
/// have its own copy.
#[derive(Clone, Default)]
pub(crate) struct Notices {
    #[cfg(target_os = "macos")]
    socket: Option<Arc<std::os::unix::net::UnixDatagram>>,
    /// It does not hold the pipe open, which would keep the window from ending.
    #[cfg(windows)]
    pipe: Option<(mpsc::WeakSender<Vec<u8>>, watch::Receiver<bool>)>,
}

impl Notices {
    pub fn show(&self, notice: Notice) {
        println!("{}", notice.line());
        self.over_image(notice);
    }

    /// For what the app is told in another way.
    #[cfg_attr(not(any(windows, target_os = "macos")), allow(unused_variables))]
    pub fn over_image(&self, notice: Notice) {
        #[cfg(target_os = "macos")]
        if let Some(socket) = &self.socket {
            let _ = socket.send(&[notice as u8]);
        }
        // The window reads the codec byte before anything else.
        #[cfg(windows)]
        if let Some((frames, codec_sent)) = &self.pipe
            && *codec_sent.borrow()
            && let Some(frames) = frames.upgrade()
        {
            let code = NOTICE_QUICK | u32::from(notice as u8);
            let _ = frames.try_send(code.to_le_bytes().to_vec());
        }
    }
}

pub(crate) struct Player {
    pub purpose: Purpose,
    #[cfg_attr(not(windows), allow(dead_code))]
    pub pid: u32,
    pub signals: mpsc::Receiver<Signal>,
    pub frames: mpsc::Sender<Vec<u8>>,
    pub keyframes: mpsc::Receiver<()>,
    /// The codec the window was started with. It cannot change to another one.
    pub codec: Option<u8>,
    /// When the current session delivered its first frame, and whether any session ever did.
    pub playing: Option<Instant>,
    pub shown: bool,
    /// The window says when an image is on screen.
    pub reports_images: bool,
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub feedback: Option<std::os::unix::net::UnixDatagram>,
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub telemetry: Option<std::os::unix::net::UnixDatagram>,
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    pub cursor: Option<mpsc::Sender<Vec<u8>>>,
    /// Told once the codec byte, which the Windows window reads first, is in the pipe.
    #[cfg(windows)]
    codec_sent: watch::Sender<bool>,
    writer: JoinHandle<Result<()>>,
    controls: Arc<Controls>,
    exit: watch::Receiver<Option<ExitStatus>>,
    _process: AbortOnDrop,
    _input: Option<AbortOnDrop>,
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    _cursor: Option<AbortOnDrop>,
    _presence: Option<std::fs::File>,
}

impl Player {
    pub fn new(mut child: Child, purpose: Purpose, presence: Option<std::fs::File>) -> Self {
        let (tell, signals) = mpsc::channel(8);
        crate::media::spawn_stderr_drain(child.stderr.take(), "player", move |line| {
            if let Some(signal) = Signal::read(line) {
                let _ = tell.try_send(signal);
            }
        });
        let pid = child.id().unwrap_or(0);
        let mut input = child.stdin.take().unwrap();
        // O player pode bloquear o pipe durante a abertura da janela e a sincronização.
        // Não suspender a leitura dos datagramas nem o relógio de reparos nesse período.
        let (frames, mut pending) = mpsc::channel::<Vec<u8>>(if purpose.rfd { 64 } else { 1024 });
        let writer = tokio::spawn(async move {
            while let Some(block) = pending.recv().await {
                timeout(Duration::from_secs(10), input.write_all(&block)).await??;
            }
            Ok::<_, anyhow::Error>(())
        });
        let controls = Arc::new(Controls::default());
        let (ask, keyframes) = mpsc::channel(4);
        let input = child
            .stdout
            .take()
            .map(|out| AbortOnDrop(tokio::spawn(read_input(out, controls.clone(), ask))));
        let (ended, exit) = watch::channel(None);
        // Dropping the task drops the child, which was spawned to be killed with it.
        let process = AbortOnDrop(tokio::spawn(async move {
            if let Ok(status) = child.wait().await {
                let _ = ended.send(Some(status));
            }
        }));
        Self {
            purpose,
            pid,
            signals,
            frames,
            keyframes,
            codec: None,
            playing: None,
            shown: false,
            reports_images: false,
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            feedback: None,
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            telemetry: None,
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            cursor: None,
            #[cfg(windows)]
            codec_sent: watch::channel(false).0,
            writer,
            controls,
            exit,
            _process: process,
            _input: input,
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            _cursor: None,
            _presence: presence,
        }
    }

    /// Cursor messages can be larger than the socket buffer. They are written whole here, so a
    /// session that ends halfway does not leave the player reading the middle of an image.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub fn cursor_to(&mut self, mut socket: tokio::net::UnixStream) {
        let (tx, mut messages) = mpsc::channel::<Vec<u8>>(8);
        self.cursor = Some(tx);
        self._cursor = Some(AbortOnDrop(tokio::spawn(async move {
            while let Some(message) = messages.recv().await {
                if socket.write_all(&message).await.is_err() {
                    break;
                }
            }
        })));
    }

    /// Cursor messages go through the video pipe.
    #[cfg(windows)]
    pub fn cursor_in_video(&mut self) {
        let (tx, messages) = mpsc::channel(8);
        self.cursor = Some(tx);
        self._cursor = Some(AbortOnDrop(tokio::spawn(forward_cursor(
            messages,
            self.codec_sent.subscribe(),
            self.frames.clone(),
        ))));
    }

    /// The first frame, led by its codec byte, is in the pipe.
    pub fn codec_started(&mut self, codec: u8) {
        self.codec = Some(codec);
        #[cfg(windows)]
        self.codec_sent.send_replace(true);
    }

    pub fn exit(&self) -> Exit {
        Exit(self.exit.clone())
    }

    pub fn fits(&self, other: Purpose) -> bool {
        self.purpose.rfd && self.purpose == other
    }

    pub fn plug(&self, link: Arc<Link>) -> Plugged {
        *self.controls.link.lock().unwrap() = Some(link);
        Plugged(self.controls.clone())
    }

    /// The person muted the microphone before the connection dropped.
    pub fn muted(&self) -> bool {
        self.controls.muted.load(Relaxed)
    }

    /// The first frame of this session reached the window.
    pub fn play(&mut self) {
        self.shown = true;
        self.playing = Some(Instant::now());
        self.notice(false);
    }

    /// Shows or hides "Reconectando…" over the last frame.
    pub fn notice(&self, lost: bool) {
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if let Some(socket) = &self.telemetry {
            let _ = socket.send(&[u8::from(lost)]);
        }
        // The next frame hides it on Windows. The length says it is not a frame.
        #[cfg(windows)]
        if lost && self.codec.is_some() {
            let _ = self.frames.try_send(NOTICE_LOST.to_le_bytes().to_vec());
        }
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        let _ = lost;
    }

    /// Says over the last frame that the computer cannot capture its screen.
    pub fn capture_notice(&self) {
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if let Some(socket) = &self.telemetry {
            let _ = socket.send(&[2]);
        }
        // The next frame hides it on Windows.
        #[cfg(windows)]
        if self.codec.is_some() {
            let _ = self.frames.try_send(NOTICE_CAPTURE.to_le_bytes().to_vec());
        }
    }

    pub fn notices(&self) -> Notices {
        Notices {
            #[cfg(target_os = "macos")]
            socket: (self.telemetry.as_ref())
                .and_then(|socket| socket.try_clone().ok())
                .map(Arc::new),
            // Only these frames go as one block each, so nothing lands in the middle.
            #[cfg(windows)]
            pipe: (self.purpose.rfd)
                .then(|| (self.frames.downgrade(), self.codec_sent.subscribe())),
        }
    }

    /// Lets the window show what it already has and close.
    pub async fn finish(self, limit: Duration) -> Result<ExitStatus> {
        let Self {
            frames,
            writer,
            exit,
            _process,
            _input,
            #[cfg(windows)]
            _cursor,
            ..
        } = self;
        drop(_input);
        // It holds the video pipe open.
        #[cfg(windows)]
        drop(_cursor);
        drop(frames);
        writer.await??;
        timeout(limit, Exit(exit).wait())
            .await
            .context("prazo para drenar o player")?
    }
}

/// Matches `kLinkLost` in windows/native.cpp.
#[cfg(windows)]
const NOTICE_LOST: u32 = 0x8000_0001;
/// Matches `kCaptureLost` in windows/native.cpp.
#[cfg(windows)]
const NOTICE_CAPTURE: u32 = 0x8000_0002;

/// Matches `kQuickNotice` in windows/native.cpp. The low byte is the notice.
#[cfg(windows)]
const NOTICE_QUICK: u32 = 0x8000_0100;

/// Matches `kHostCursor` in windows/native.cpp.
#[cfg(any(windows, test))]
const NOTICE_CURSOR: u32 = 0x8000_0003;

/// Puts each cursor message in the video pipe as one block, so no frame lands in the middle. The
/// window reads the codec byte first, so they wait for it.
#[cfg(any(windows, test))]
async fn forward_cursor(
    mut messages: mpsc::Receiver<Vec<u8>>,
    mut codec_sent: watch::Receiver<bool>,
    frames: mpsc::Sender<Vec<u8>>,
) {
    if codec_sent.wait_for(|sent| *sent).await.is_err() {
        return;
    }
    while let Some(message) = messages.recv().await {
        let mut block = NOTICE_CURSOR.to_le_bytes().to_vec();
        block.extend_from_slice(&message);
        if frames.send(block).await.is_err() {
            break;
        }
    }
}

#[derive(Clone)]
pub(crate) struct Exit(watch::Receiver<Option<ExitStatus>>);
impl Exit {
    pub async fn wait(&mut self) -> Result<ExitStatus> {
        let status = self.0.wait_for(Option::is_some).await;
        status
            .ok()
            .and_then(|status| *status)
            .context("player encerrado")
    }
}

async fn read_input(mut out: ChildStdout, controls: Arc<Controls>, ask: mpsc::Sender<()>) {
    let mut router = DesktopInputRouter::default();
    let mut current: Option<Arc<Link>> = None;
    let mut state = [0u8; 24];
    while out.read_exact(&mut state).await.is_ok() {
        if state[4] == 22 {
            let _ = ask.try_send(());
            continue;
        }
        if state[4] == 10 {
            controls.muted.store(state[17] != 0, Relaxed);
        }
        let link = controls.link.lock().unwrap().clone();
        let same = match (&link, &current) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            router = DesktopInputRouter::default();
            current = link;
        }
        let Some(link) = &current else {
            continue;
        };
        if state[4] == 10
            && let Some(mute) = &link.mute
        {
            mute.set(state[17] != 0);
        }
        if link.paused.load(Relaxed) {
            continue;
        }
        let Some(ordered) = &link.ordered else {
            if matches!(state[4], 10 | 15) {
                let ticket = *link.ticket.borrow();
                let _ = crate::room::input(&link.connection, ticket, &state);
            }
            continue;
        };
        router.edges.stamp(&mut state);
        match router.route(&state, Instant::now()) {
            DesktopRoute::Unknown(kind) => {
                eprintln!("evento de desktop desconhecido ignorado: {kind}");
            }
            DesktopRoute::Ignore => {}
            DesktopRoute::Dispatch {
                datagram_len,
                ordered: reliable,
                droppable_ordered,
            } => {
                if let Some(len) = datagram_len {
                    let _ = link
                        .connection
                        .send_datagram(bytes::Bytes::copy_from_slice(&state[..len]));
                }
                if reliable && droppable_ordered {
                    let _ = ordered.try_send(state);
                } else if reliable {
                    // A lost key or button release would leave it held on the host. With the queue
                    // full, wait: the writer either drains it or ends the session by INPUT_WRITE.
                    let _ = ordered.send(state).await;
                }
            }
        }
    }
}

/// Notices an outage before the connection gives up, and its end.
#[derive(Default)]
pub(crate) struct Silence {
    packets: u64,
    since: u64,
    lost: bool,
}

impl Silence {
    /// Takes the packets received so far. Returns the new state when it changes.
    pub fn update(&mut self, packets: u64, now_ms: u64) -> Option<bool> {
        if packets != self.packets {
            self.packets = packets;
            self.since = now_ms;
        }
        let lost = now_ms.saturating_sub(self.since) >= SILENCE_MS;
        (lost != self.lost).then(|| {
            self.lost = lost;
            lost
        })
    }
}

impl Player {
    /// Reacts to the change that `Silence` found.
    pub fn outage(&self, lost: bool) {
        if let Some(link) = self.controls.link.lock().unwrap().as_ref() {
            link.pause(lost);
        }
        self.notice(lost);
    }
}

#[test]
fn silence_is_told_once_and_ends_with_the_next_packet() {
    let mut silence = Silence::default();
    assert_eq!(silence.update(10, 0), None);
    assert_eq!(silence.update(10, 2400), None);
    assert_eq!(silence.update(10, 2500), Some(true));
    assert_eq!(silence.update(10, 4000), None);
    assert_eq!(silence.update(11, 4250), Some(false));
    assert_eq!(silence.update(11, 6000), None);
}

#[test]
fn video_is_ready_when_the_image_is_on_screen() {
    assert_eq!(
        Signal::read("first_frame_rendered=1 size=1920x1080 codec=HEVC"),
        Some(Signal::FirstFrame)
    );
    assert_eq!(Signal::read("decoded=1 presented=1"), None);
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);

    let mut image = FirstImage::new(true);
    assert!(!image.presented(), "left over from the session before");
    assert!(!image.arrived(at(0)));
    assert!(!image.arrived(at(100)));
    assert!(!image.overdue(at(2999)));
    assert!(image.presented());
    assert!(!image.presented() && !image.arrived(at(200)) && !image.overdue(at(9000)));

    let mut silent = FirstImage::new(true);
    assert!(!silent.overdue(at(9000)), "no frame yet");
    assert!(!silent.arrived(at(0)));
    assert!(silent.overdue(at(3000)));
    assert!(!silent.presented() && !silent.overdue(at(9000)));

    let mut other = FirstImage::new(false);
    assert!(other.arrived(at(0)));
    assert!(!other.arrived(at(1)) && !other.presented() && !other.overdue(at(9000)));
}

#[cfg(target_os = "macos")]
#[test]
fn notices_reach_the_window_as_one_byte() {
    let (ours, window) = std::os::unix::net::UnixDatagram::pair().unwrap();
    let notices = Notices {
        socket: Some(Arc::new(ours)),
    };
    let mut buf = [0u8; 36];
    for notice in Notice::ALL {
        notices.clone().show(notice);
        assert_eq!(window.recv(&mut buf).unwrap(), 1);
        assert_eq!(buf[0], notice as u8);
    }
    Notices::default().show(Notice::TooBig);
}

#[tokio::test]
async fn cursor_messages_follow_the_codec_byte_in_order() {
    let (messages, queued) = mpsc::channel(8);
    let (codec_sent, started) = watch::channel(false);
    let (frames, mut pipe) = mpsc::channel(8);
    let task = tokio::spawn(forward_cursor(queued, started, frames.clone()));
    messages.send(vec![0; 4]).await.unwrap();
    messages.send(vec![1, 0, 0, 0, 2]).await.unwrap();
    tokio::task::yield_now().await;
    assert!(pipe.try_recv().is_err(), "nothing before the codec byte");
    frames.send(vec![2, 9]).await.unwrap();
    codec_sent.send_replace(true);
    assert_eq!(pipe.recv().await.unwrap(), [2, 9]);
    assert_eq!(pipe.recv().await.unwrap(), [3, 0, 0, 0x80, 0, 0, 0, 0]);
    assert_eq!(pipe.recv().await.unwrap(), [3, 0, 0, 0x80, 1, 0, 0, 0, 2]);
    drop(messages);
    task.await.unwrap();
}
