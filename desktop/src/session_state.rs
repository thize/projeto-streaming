//! Presence only. The OS releases the shared lock even after an abnormal exit.
use sha2::{Digest, Sha256};
use std::{fs::File, io, net::SocketAddr, path::PathBuf};

pub fn cache_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".cache")))
        .map(|dir| dir.join("stream"))
}
fn path(addr: SocketAddr) -> io::Result<PathBuf> {
    let dir = cache_dir().ok_or(io::ErrorKind::NotFound)?;
    Ok(dir
        .join("sessions")
        .join(format!("{:x}", Sha256::digest(addr.to_string()))))
}
#[allow(dead_code)]
pub fn register(addr: SocketAddr) -> io::Result<File> {
    let p = path(addr)?;
    std::fs::create_dir_all(p.parent().unwrap())?;
    let f = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(p)?;
    f.lock_shared()?;
    Ok(f)
}
#[allow(dead_code)]
pub fn active(addr: SocketAddr) -> bool {
    let Ok(p) = path(addr) else { return false };
    let Ok(f) = File::options().read(true).write(true).open(p) else {
        return false;
    };
    matches!(f.try_lock(), Err(std::fs::TryLockError::WouldBlock))
}
#[test]
fn last_player_releases_presence() {
    let addr = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let a = register(addr).unwrap();
    let b = register(addr).unwrap();
    drop(a);
    assert!(active(addr));
    drop(b);
    assert!(!active(addr));
}
