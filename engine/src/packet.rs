//! Código sistemático de apagamento com 5 símbolos de dados e até 2 paridades.
use std::collections::{BTreeMap, VecDeque};
pub const SIZE: usize = 188 * 6;
const BODY: usize = SIZE + 2;
const K: u32 = 5;
pub const DEADLINE: u64 = 35;
fn xor(a: &mut [u8], b: &[u8]) {
    for (x, y) in a.iter_mut().zip(b) {
        *x ^= *y
    }
}
// GF(256) com polinômio primitivo 0x11d. P = soma, Q = soma ponderada.
fn mul(mut x: u8, mut y: u8) -> u8 {
    let mut z = 0;
    while y != 0 {
        if y & 1 != 0 {
            z ^= x;
        }
        x = if x & 128 != 0 {
            (x << 1) ^ 0x1d
        } else {
            x << 1
        };
        y >>= 1;
    }
    z
}
fn add_scaled(a: &mut [u8], b: &[u8], weight: u8) {
    for (x, y) in a.iter_mut().zip(b) {
        *x ^= mul(*y, weight)
    }
}
#[derive(Default)]
pub struct Sender {
    pub count: u32,
    parity: Vec<u8>,
    q: Vec<u8>,
    level: u8,
}
impl Sender {
    pub fn encode(&mut self, data: &[u8], fec: bool) -> Vec<Vec<u8>> {
        self.encode_level(data, u8::from(fec))
    }
    pub fn encode_level(&mut self, data: &[u8], level: u8) -> Vec<Vec<u8>> {
        if self.count.is_multiple_of(K) {
            self.level = level;
        }
        assert!(!data.is_empty() && data.len() <= SIZE);
        let mut p = self.count.to_be_bytes().to_vec();
        p.push(0);
        p.extend((data.len() as u16).to_be_bytes());
        p.extend(data);
        self.count += 1;
        let mut out = vec![p];
        if self.level > 0 {
            self.parity.resize(BODY, 0);
            xor(&mut self.parity, &out[0][5..]);
            if self.level > 1 {
                self.q.resize(BODY, 0);
                add_scaled(&mut self.q, &out[0][5..], ((self.count - 1) % K + 1) as u8);
            }
            if self.count.is_multiple_of(K) {
                if self.level > 1 {
                    let mut q = (self.count - K).to_be_bytes().to_vec();
                    q.push(5);
                    q.append(&mut self.q);
                    out.push(q);
                }
                let mut f = (self.count - K).to_be_bytes().to_vec();
                f.push(1);
                f.append(&mut self.parity);
                out.push(f)
            }
        }
        for packet in &mut out {
            packet.extend(crc32fast::hash(packet).to_be_bytes());
        }
        out
    }
}
#[derive(Default, serde::Serialize, Debug)]
pub struct Stats {
    pub delivered: u32,
    pub recovered: u32,
    pub lost: u32,
    pub late: u32,
    pub bytes: u64,
    pub nacks: u32,
}
#[derive(Default)]
pub struct Receiver {
    pub stats: Stats,
    next: u32,
    high: u32,
    // Exclusive high water marks paired with the first time their gaps were seen.
    // At most one entry per position in the bounded receive window.
    observed: VecDeque<(u32, u64)>,
    last_request: Option<u64>,
    requested: u8,
    attempted: Option<u32>,
    data: BTreeMap<u32, Vec<u8>>,
    q: BTreeMap<u32, Vec<u8>>,
    fec: BTreeMap<u32, Vec<u8>>,
}
fn valid(body: &[u8]) -> Option<usize> {
    let n = u16::from_be_bytes(body.get(..2)?.try_into().ok()?) as usize;
    (n > 0 && n <= SIZE && body.len() >= n + 2).then_some(n)
}
fn padded_len(body: &[u8]) -> Option<usize> {
    let end = valid(body)? + 2;
    body[end..].iter().all(|&b| b == 0).then_some(end)
}
impl Receiver {
    pub fn push(&mut self, p: &[u8]) {
        if p.len() < 11 || p.len() > BODY + 9 {
            return;
        }
        let (p, crc) = p.split_at(p.len() - 4);
        if crc != crc32fast::hash(p).to_be_bytes() {
            return;
        }
        let i = u32::from_be_bytes(p[..4].try_into().unwrap());
        if i > self.next.saturating_add(4096) || i > u32::MAX - K {
            return;
        }
        match p[4] {
            0 if valid(&p[5..]) == Some(p.len() - 7) => {
                if i < self.next {
                    self.stats.late += 1;
                    return;
                }
                self.high = self.high.max(i + 1);
                self.data.entry(i).or_insert_with(|| {
                    if i / K == self.next / K {
                        self.attempted = None;
                    }
                    p[5..].to_vec()
                });
            }
            1 | 5 if i.is_multiple_of(K) && i + K > self.next && p.len() == BODY + 5 => {
                self.high = self.high.max(i + K);
                let map = if p[4] == 1 {
                    &mut self.fec
                } else {
                    &mut self.q
                };
                map.entry(i).or_insert_with(|| {
                    if i / K == self.next / K {
                        self.attempted = None;
                    }
                    p[5..].to_vec()
                });
            }
            _ => {}
        }
    }
    pub fn finish(&mut self, count: u32) {
        self.high = self.high.max(count.min(self.next.saturating_add(4096)))
    }
    fn repair(&mut self) -> Option<Vec<u8>> {
        if self.attempted == Some(self.next) {
            return None;
        }
        self.attempted = Some(self.next);
        let start = self.next / K * K;
        let mut missing = (start..start + K).filter(|i| !self.data.contains_key(i));
        let first = missing.next()?;
        if first != self.next {
            return None;
        }
        let second = missing.next();
        if missing.next().is_some() {
            return None;
        }
        let p = self.fec.get(&start);
        let q = self.q.get(&start);
        let checks = usize::from(p.is_some()) + usize::from(q.is_some());
        if checks < 1 + usize::from(second.is_some()) {
            return None;
        }
        let mut a = p.cloned().unwrap_or_else(|| vec![0; BODY]);
        let mut q = q.cloned();
        for j in start..start + K {
            if let Some(data) = self.data.get(&j) {
                xor(&mut a, data);
                if let Some(q) = q.as_mut() {
                    add_scaled(q, data, (j - start + 1) as u8)
                }
            }
        }
        if let Some(mut q) = q {
            let weight = (first - start + 1) as u8;
            if second.is_none() && p.is_some() {
                // With both checks available, the single missing symbol must agree.
                add_scaled(&mut q, &a, weight);
                if q.iter().any(|&v| v != 0) {
                    return None;
                }
            } else {
                let b = second.map_or(0, |j| (j - start + 1) as u8);
                let inv = (1..=255).find(|v| mul(*v, weight ^ b) == 1)?;
                add_scaled(&mut q, &a, b);
                for y in &mut q {
                    *y = mul(*y, inv);
                }
                if second.is_some() {
                    // Validate both candidates before releasing either one.
                    xor(&mut a, &q);
                    padded_len(&a)?;
                }
                a = q;
            }
        }
        a.truncate(padded_len(&a)?);
        Some(a)
    }
    pub fn drain(&mut self, now: u64, force: bool) -> (Vec<u8>, Option<u32>) {
        let mut out = Vec::new();
        if self.next < self.high && self.observed.back().is_none_or(|&(end, _)| end < self.high) {
            self.observed.push_back((self.high, now));
        }
        while self.next < self.high {
            if !self.data.contains_key(&self.next)
                && let Some(a) = self.repair()
            {
                self.stats.recovered += 1;
                self.data.insert(self.next, a);
            }
            if let Some(a) = self.data.get(&self.next) {
                out.extend(&a[2..]);
                self.stats.delivered += 1;
                self.stats.bytes += (a.len() - 2) as u64;
            } else {
                let age = now.saturating_sub(self.observed[0].1);
                if !force && age < DEADLINE && self.high - self.next < 512 {
                    if self.requested < 3
                        && age >= 3
                        && self
                            .last_request
                            .is_none_or(|last| now.saturating_sub(last) >= 10)
                    {
                        self.last_request = Some(now);
                        self.requested += 1;
                        self.stats.nacks += 1;
                        return (out, Some(self.next));
                    }
                    break;
                }
                self.stats.lost += 1;
            }
            self.next += 1;
            if self.next == self.observed[0].0 {
                self.observed.pop_front();
            }
            self.last_request = None;
            self.requested = 0;
            if self.next.is_multiple_of(K) {
                for j in self.next - K..self.next {
                    self.data.remove(&j);
                }
                self.fec.remove(&(self.next - K));
                self.q.remove(&(self.next - K));
            }
        }
        (out, None)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parity_recovers_each_position() {
        for missing in 0..5 {
            let mut s = Sender::default();
            let mut r = Receiver::default();
            let mut expected: Vec<u8> = vec![];
            for i in 0..5 {
                let d = vec![i as u8; i + 1];
                expected.extend(&d);
                for p in s.encode(&d, true) {
                    if i != missing || p[4] == 1 {
                        r.push(&p)
                    }
                }
            }
            assert_eq!(r.drain(0, false).0, expected);
            assert_eq!(r.stats.recovered, 1)
        }
    }
    #[test]
    fn timeout_and_late() {
        let mut s = Sender::default();
        let mut r = Receiver::default();
        let a = s.encode(&[1], false);
        r.push(&s.encode(&[2], false)[0]);
        assert_eq!(r.drain(0, false).1, None);
        assert_eq!(r.drain(5, false).1, Some(0));
        assert_eq!(r.drain(36, false).0, [2]);
        r.push(&a[0]);
        assert_eq!((r.stats.late, r.stats.lost), (1, 1))
    }
    #[test]
    fn rejects_garbage() {
        let mut r = Receiver::default();
        for n in 0..1200 {
            r.push(&vec![255; n])
        }
        assert_eq!(r.high, 0)
    }
}

#[test]
fn every_two_erasure_combination() {
    for i in 0..7 {
        for j in i + 1..7 {
            let mut s = Sender::default();
            let mut r = Receiver::default();
            let mut expected: Vec<u8> = Vec::new();
            let mut packets = Vec::new();
            for n in 0..5 {
                let v = vec![n + 1; 13 + n as usize];
                expected.extend(&v);
                packets.extend(s.encode_level(&v, 2));
            }
            for (pos, p) in packets.iter().enumerate() {
                if pos != i && pos != j {
                    r.push(p)
                }
            }
            assert_eq!(r.drain(0, true).0, expected, "missing {i},{j}");
        }
    }
}

#[test]
fn corrupted_parity_rejected() {
    let mut tx = Sender::default();
    let mut rx = Receiver::default();
    for i in 0..5 {
        for mut p in tx.encode_level(&[i + 1], 2) {
            if p[4] != 0 {
                p[10] ^= 1
            }
            if i != 1 {
                rx.push(&p)
            }
        }
    }
    assert_eq!(rx.drain(50, true).0, [1, 3, 4, 5]);
    assert_eq!(rx.stats.lost, 1);
    assert_eq!(rx.stats.recovered, 0)
}

#[test]
fn burst_shares_deadline_and_retries_are_spaced() {
    let mut tx = Sender::default();
    let mut rx = Receiver::default();
    for i in 0..5 {
        let packet = tx.encode(&[i], false);
        if i == 2 || i == 4 {
            rx.push(&packet[0]);
        }
    }
    assert_eq!(rx.drain(0, false).1, None);
    assert_eq!(rx.drain(20, false).1, Some(0));
    assert_eq!(rx.drain(20, false).1, None);
    assert_eq!(rx.drain(30, false).1, Some(0));
    assert_eq!(rx.drain(DEADLINE, false), (vec![2, 4], None));
    assert_eq!((rx.stats.lost, rx.stats.nacks), (3, 2));
}

#[test]
fn groups_observed_later_keep_their_own_deadline() {
    let mut tx = Sender::default();
    let mut rx = Receiver::default();
    for i in 0..4 {
        let p = tx.encode(&[i], false);
        if i == 1 || i == 3 {
            rx.push(&p[0]);
            rx.drain(if i == 1 { 0 } else { 20 }, false);
        }
    }
    assert_eq!(rx.drain(DEADLINE, false).0, [1]);
    assert_eq!(rx.drain(DEADLINE + 20, false).0, [3]);
}

#[test]
fn inconsistent_or_nonzero_padded_parity_cannot_inject_video() {
    for (level, offset) in [(1, 8), (2, 7), (2, 8)] {
        let mut tx = Sender::default();
        let mut rx = Receiver::default();
        for i in 0..5 {
            for mut p in tx.encode_level(&[i], level) {
                if p[4] == 0 && i == 0 {
                    continue;
                }
                if p[4] == 1 {
                    p[offset] ^= 1;
                    let n = p.len() - 4;
                    let crc = crc32fast::hash(&p[..n]);
                    p[n..].copy_from_slice(&crc.to_be_bytes());
                }
                rx.push(&p);
            }
        }
        assert_eq!(rx.drain(0, true).0, [1, 2, 3, 4]);
        assert_eq!((rx.stats.lost, rx.stats.recovered), (1, 0));
    }
}

#[test]
fn delayed_parity_replaces_retry_and_duplicates_do_not_restart_repair() {
    let mut tx = Sender::default();
    let mut rx = Receiver::default();
    let mut group = Vec::new();
    let mut expected = Vec::new();
    for (i, n) in [1, SIZE, 19, SIZE - 1, 47].into_iter().enumerate() {
        let data = vec![i as u8; n];
        expected.extend_from_slice(&data);
        group.extend(tx.encode_level(&data, 2));
    }
    for i in [4, 3, 0, 5] {
        rx.push(&group[i]);
    }
    let (mut video, _) = rx.drain(0, false);
    assert_eq!(rx.drain(3, false).1, Some(1));
    for _ in 0..100 {
        rx.push(&group[5]);
        assert_eq!(rx.attempted, Some(1));
        assert_eq!(rx.drain(4, false).1, None);
    }
    rx.push(&group[6]);
    let (remainder, nack) = rx.drain(5, false);
    video.extend(remainder);
    assert_eq!(nack, None);
    assert_eq!(video, expected);
    assert_eq!(
        (rx.stats.recovered, rx.stats.lost, rx.stats.nacks),
        (2, 0, 1)
    );
    assert!(rx.data.is_empty() && rx.q.is_empty() && rx.fec.is_empty() && rx.observed.is_empty());
}

#[test]
fn changing_fec_level_does_not_mix_groups() {
    let mut tx = Sender::default();
    let mut rx = Receiver::default();
    for (group, level) in [0, 2, 1, 0, 1, 2].into_iter().enumerate() {
        let mut expected = Vec::new();
        for i in 0..5 {
            let data = [group as u8, i];
            expected.extend_from_slice(&data);
            let packets = tx.encode_level(&data, if i == 0 { level } else { 2 - level });
            assert_eq!(
                packets.len(),
                if i == 4 { 1 + usize::from(level) } else { 1 }
            );
            for p in packets {
                if p[4] != 0 || i >= level {
                    rx.push(&p);
                }
            }
        }
        assert_eq!(rx.drain(group as u64, false).0, expected);
    }
    assert_eq!(
        (rx.stats.delivered, rx.stats.recovered, rx.stats.lost),
        (30, 6, 0)
    );
}
