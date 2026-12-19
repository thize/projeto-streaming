//! Código sistemático de apagamento com 5 símbolos de dados e até 2 paridades.
use std::collections::BTreeMap;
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
    since: Option<u64>,
    requested: u64,
    data: BTreeMap<u32, Vec<u8>>,
    q: BTreeMap<u32, Vec<u8>>,
    fec: BTreeMap<u32, Vec<u8>>,
}
fn valid(body: &[u8]) -> Option<usize> {
    let n = u16::from_be_bytes(body.get(..2)?.try_into().ok()?) as usize;
    (n > 0 && n <= SIZE && body.len() >= n + 2).then_some(n)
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
                self.data.insert(i, p[5..].to_vec());
            }
            1 | 5 if i.is_multiple_of(K) && i + K > self.next && p.len() == BODY + 5 => {
                self.high = self.high.max(i + K);
                let map = if p[4] == 1 {
                    &mut self.fec
                } else {
                    &mut self.q
                };
                map.insert(i, p[5..].to_vec());
            }
            _ => {}
        }
    }
    pub fn finish(&mut self, count: u32) {
        self.high = self.high.max(count.min(self.next.saturating_add(4096)))
    }
    fn repair(&self) -> Option<Vec<u8>> {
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
        let mut a = if let Some(p) = self.fec.get(&start) {
            p.clone()
        } else if second.is_none() {
            vec![0; BODY]
        } else {
            return None;
        };
        let mut q = if second.is_some() || !self.fec.contains_key(&start) {
            Some(self.q.get(&start)?.clone())
        } else {
            None
        };
        for j in start..start + K {
            if let Some(data) = self.data.get(&j) {
                xor(&mut a, data);
                if let Some(q) = q.as_mut() {
                    add_scaled(q, data, (j - start + 1) as u8)
                }
            }
        }
        if let Some(mut q) = q {
            let b = second.map_or(0, |j| (j - start + 1) as u8);
            let denominator = (first - start + 1) as u8 ^ b;
            let inv = (1..=255).find(|v| mul(*v, denominator) == 1)?;
            add_scaled(&mut q, &a, b);
            for (x, y) in a.iter_mut().zip(q) {
                *x = mul(y, inv)
            }
        }
        a.truncate(valid(&a)? + 2);
        Some(a)
    }
    pub fn drain(&mut self, now: u64, force: bool) -> (Vec<u8>, Option<u32>) {
        let mut out = Vec::new();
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
                let age = now.saturating_sub(*self.since.get_or_insert(now));
                if !force && age < DEADLINE && self.high - self.next < 512 {
                    if self.requested < 3 && age >= 3 + 10 * self.requested {
                        self.requested += 1;
                        self.stats.nacks += 1;
                        return (out, Some(self.next));
                    }
                    break;
                }
                self.stats.lost += 1;
            }
            self.next += 1;
            self.since = None;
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
