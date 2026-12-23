//! A clean way out: tells the other side before the process ends. Without it the host only
//! notices by its idle timeout, and answers "busy" to everyone until then.
use anyhow::Result;
use quinn::Endpoint;
use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio::sync::Notify;

/// The person closed the client. Hosts already treat it as a normal end.
pub const VIEWER: &[u8] = b"viewer left";
/// The person stopped the host. The client must not try to come back.
pub const HOST: &[u8] = b"host closed";
const FLUSH: Duration = Duration::from_millis(350);
/// Whoever asked for the exit may not wait for longer than this.
const LIMIT: Duration = Duration::from_millis(500);

static OPEN: Mutex<Vec<(u64, Endpoint, &'static [u8])>> = Mutex::new(Vec::new());
static LEAVING: AtomicBool = AtomicBool::new(false);
static ASKED: Notify = Notify::const_new();

/// Keeps an endpoint in the list of those that say goodbye. The list holds a clone, so drop this
/// before binding the same port again.
pub struct Open(u64);

pub fn track(ep: &Endpoint, reason: &'static [u8]) -> Open {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = NEXT.fetch_add(1, Relaxed);
    let mut open = OPEN.lock().unwrap();
    if LEAVING.load(Relaxed) {
        ep.close(0u32.into(), reason);
    }
    open.push((id, ep.clone(), reason));
    Open(id)
}

impl Drop for Open {
    fn drop(&mut self) {
        OPEN.lock().unwrap().retain(|(id, ..)| *id != self.0);
    }
}

/// Asks for the exit from inside the program, with the same effect as the system asking.
pub fn ask() {
    // Set here too: the command may end before the task in `run` gets to act.
    LEAVING.store(true, Relaxed);
    ASKED.notify_one();
}

pub fn leaving() -> bool {
    LEAVING.load(Relaxed)
}

fn close_all() -> Vec<Endpoint> {
    let open = OPEN.lock().unwrap();
    LEAVING.store(true, Relaxed);
    open.iter()
        .map(|(_, ep, reason)| {
            ep.close(0u32.into(), reason);
            ep.clone()
        })
        .collect()
}

async fn asked() {
    #[cfg(unix)]
    let terminated = async {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending().await,
        }
    };
    #[cfg(not(unix))]
    let terminated = std::future::pending::<()>();
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = terminated => {}
        _ = ASKED.notified() => {}
    }
}

/// Runs the command until it ends or someone asks for the exit. The wait for that lives in its own
/// task because some commands block, and a blocked one must still end by `LIMIT`.
pub async fn run(work: impl Future<Output = Result<()>>) -> Result<()> {
    let (gone, mut goodbye) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        asked().await;
        std::thread::spawn(|| {
            std::thread::sleep(LIMIT);
            std::process::exit(0);
        });
        let open = close_all();
        let _ = tokio::time::timeout(FLUSH, async {
            for ep in &open {
                ep.wait_idle().await;
            }
        })
        .await;
        let _ = gone.send(());
    });
    tokio::select! {
        result = work => {
            if !leaving() {
                return result;
            }
        }
        _ = &mut goodbye => return Ok(()),
    }
    // The command ended because its connections closed, which is not an error here.
    let _ = goodbye.await;
    Ok(())
}
