use crate::packet::{Receiver, SIZE, Sender, Stats};
use std::collections::BTreeMap;
#[derive(serde::Serialize, Debug)]
pub struct Report {
    pub mode: &'static str,
    pub rtt: u64,
    pub jitter: u64,
    pub drop_pct: u32,
    pub wire_bytes: usize,
    pub stats: Stats,
    pub useful_groups: usize,
    pub groups_sent: usize,
    pub group_deadline_ms: u64,
}
// Roteador virtual, um slot de transmissão por ms. RTX e paridade consomem slots.
pub fn simulate(fec: bool, rtx: bool, rtt: u64, jitter: u64, drop_pct: u32) -> Report {
    let mut events: BTreeMap<u64, Vec<Vec<u8>>> = BTreeMap::new();
    let mut tx = Sender::default();
    let mut rx = Receiver::default();
    let mut wire_bytes = 0;
    let mut parity = None;
    let mut retries = BTreeMap::new();
    let mut rng = 42u32;
    let mut created = Vec::<u64>::new();
    let mut arrived = vec![None; 1000];
    let mut cache: Vec<Vec<u8>> = Vec::new();
    for now in 0..1300 {
        if now < 1000 {
            let p = if let Some(f) = parity.take() {
                f
            } else if let Some(id) = retries.remove(&now) {
                cache[id as usize].clone()
            } else {
                let mut data = [0; SIZE];
                data[..4].copy_from_slice(&tx.count.to_be_bytes());
                created.push(now);
                let mut block = tx.encode(&data, fec);
                if block.len() == 2 {
                    parity = block.pop()
                }
                cache.push(block[0].clone());
                block.remove(0)
            };
            wire_bytes += p.len();
            rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
            if rng % 100 >= drop_pct {
                events
                    .entry(now + rtt / 2 + u64::from(rng >> 16) % (jitter + 1))
                    .or_default()
                    .push(p)
            }
        }
        for p in events.remove(&now).unwrap_or_default() {
            rx.push(&p)
        }
        let (payload, nack) = rx.drain(now, false);
        for bytes in payload.as_chunks::<SIZE>().0 {
            let id = u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize;
            arrived[id] = Some(now);
        }
        if rtx && let Some(id) = nack {
            retries.insert(now + 1 + rtt / 2, id);
        }
    }
    rx.finish(tx.count);
    rx.drain(1300, true);
    // Ten consecutive blocks approximate a frame. A group counts only when
    // every block is delivered before the same display deadline.
    let groups_sent = created.len() / 10;
    let group_deadline_ms = rtt / 2 + 35;
    let useful_groups = (0..groups_sent)
        .filter(|g| {
            let i = 10 * g;
            arrived[i..i + 10]
                .iter()
                .all(|v| v.is_some_and(|t| t <= created[i] + group_deadline_ms))
        })
        .count();
    Report {
        groups_sent,
        useful_groups,
        group_deadline_ms,
        mode: match (fec, rtx) {
            (true, true) => "hybrid",
            (true, false) => "fec",
            (false, true) => "rtx",
            _ => "none",
        },
        rtt,
        jitter,
        drop_pct,
        wire_bytes,
        stats: rx.stats,
    }
}
pub fn matrix() -> Vec<Report> {
    let mut rows = Vec::new();
    for (r, j, l) in [
        (2, 0, 0),
        (10, 3, 1),
        (30, 8, 3),
        (80, 15, 5),
        (120, 20, 10),
    ] {
        for f in [false, true] {
            for x in [false, true] {
                rows.push(simulate(f, x, r, j, l))
            }
        }
    }
    rows
}
#[test]
fn equal_budget() {
    for group in matrix().chunks(4) {
        assert!(group.iter().all(|r| r.wire_bytes == group[0].wire_bytes));
    }
    assert_eq!(simulate(false, false, 2, 0, 0).stats.delivered, 1000);
    assert!(simulate(true, false, 10, 3, 3).stats.recovered > 0)
}

#[test]
fn deterministic_router() {
    assert_eq!(
        serde_json::to_vec(&matrix()).unwrap(),
        serde_json::to_vec(&matrix()).unwrap()
    );
    let clean = simulate(false, false, 2, 0, 0);
    assert_eq!(clean.useful_groups, 100);
    let degraded = simulate(false, false, 80, 15, 5);
    assert!(degraded.useful_groups < degraded.groups_sent);
}
