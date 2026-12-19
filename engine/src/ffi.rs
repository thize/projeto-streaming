//! ABI v1. Handles never alias pointers, even on invalid or repeated calls.
use crate::session::Session;
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
};
#[derive(Default)]
struct Registry {
    counter: u64,
    sessions: HashMap<u64, Session>,
}
static REGISTRY: LazyLock<Mutex<Registry>> = LazyLock::new(Default::default);
fn locked(op: impl FnOnce(&mut Registry) -> Option<u64> + std::panic::UnwindSafe) -> u64 {
    std::panic::catch_unwind(|| {
        let mut r = REGISTRY.lock().ok()?;
        op(&mut r)
    })
    .ok()
    .flatten()
    .unwrap_or(0)
}
#[unsafe(no_mangle)]
pub extern "C" fn stream_create(version: u32) -> u64 {
    locked(|r| {
        if version != 1 || r.sessions.len() >= 256 {
            return None;
        }
        r.counter = r.counter.checked_add(1)?;
        r.sessions.insert(r.counter, Session::default());
        Some(r.counter)
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn stream_start(handle: u64, resources: u32) -> u64 {
    locked(|r| r.sessions.get_mut(&handle)?.start(resources, None).ok())
}
#[unsafe(no_mangle)]
pub extern "C" fn stream_current(handle: u64, generation: u64) -> u64 {
    locked(|r| {
        r.sessions.get(&handle)?.callback(generation).ok()?;
        Some(1)
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn stream_cancel(handle: u64) -> u64 {
    locked(|r| {
        r.sessions.get_mut(&handle)?.stop();
        Some(1)
    })
}
#[unsafe(no_mangle)]
pub extern "C" fn stream_destroy(handle: u64) -> u64 {
    locked(|r| {
        r.sessions.remove(&handle)?.stop();
        Some(1)
    })
}
#[test]
fn invalid_and_late_events() {
    assert_eq!(stream_create(42), 0);
    assert_eq!(stream_cancel(0), 0);
    for _ in 0..1000 {
        let h = stream_create(1);
        let g = stream_start(h, 2);
        assert_ne!(g, 0);
        assert_eq!(stream_current(h, g), 1);
        assert_eq!(stream_cancel(h), 1);
        assert_eq!(stream_current(h, g), 0);
        let fresh = stream_start(h, 1);
        assert_ne!(g, fresh);
        assert_eq!(stream_current(h, g), 0);
        assert_eq!(stream_destroy(h), 1);
        assert_eq!(stream_destroy(h), 0);
        assert_eq!(stream_current(h, fresh), 0);
    }
}
