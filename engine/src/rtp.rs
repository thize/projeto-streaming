//! Dynamic RTP payload 96 carries one STR2 shard inside an authenticated QUIC datagram.
//! The first 5 bytes are the channel discriminator, not part of the RTP header.
use crate::packet::SIZE;
pub const MAX: usize = SIZE + 11 + 17;
const PREFIX: [u8; 7] = [0, 0, 0, 0, 9, 0x80, 96];
pub struct Sender {
    ssrc: u32,
    sequence: u16,
    base: u32,
}
impl Sender {
    pub fn new(ssrc: u32, sequence: u16, base: u32) -> Self {
        Self {
            ssrc,
            sequence,
            base,
        }
    }
    pub fn wrap(&mut self, body: &[u8], elapsed_us: u64) -> Vec<u8> {
        assert!(body.len() <= SIZE + 11);
        let mut packet = Vec::with_capacity(17 + body.len());
        packet.extend(PREFIX);
        packet.extend(self.sequence.to_be_bytes());
        let time = self
            .base
            .wrapping_add((elapsed_us.saturating_mul(9) / 100) as u32);
        packet.extend(time.to_be_bytes());
        packet.extend(self.ssrc.to_be_bytes());
        packet.extend(body);
        self.sequence = self.sequence.wrapping_add(1);
        packet
    }
}
#[derive(Default)]
pub struct Receiver {
    source: Option<u32>,
    newest: u16,
    seen: u128,
    pub duplicates: u64,
    pub reordered: u64,
}
impl Receiver {
    pub fn unwrap<'a>(&mut self, packet: &'a [u8]) -> Option<&'a [u8]> {
        if !(28..=MAX).contains(&packet.len()) || !packet.starts_with(&PREFIX) {
            return None;
        }
        let source = u32::from_be_bytes(packet[13..17].try_into().ok()?);
        let seq = u16::from_be_bytes(packet[7..9].try_into().ok()?);
        if *self.source.get_or_insert(source) != source {
            return None;
        }
        let delta = seq.wrapping_sub(self.newest) as i16;
        if self.seen == 0 || delta > 0 {
            self.seen = self.seen.checked_shl(delta as u32).unwrap_or_default() | 1;
            self.newest = seq;
        } else if delta > -128 {
            let bit = 1u128 << (-delta as u32);
            if self.seen & bit != 0 {
                self.duplicates += 1;
                return None;
            }
            self.seen |= bit;
            self.reordered += 1;
        } else {
            // Delayed repair is checked against the full 32-bit shard ID by packet::Receiver.
            self.reordered += 1;
        }
        Some(&packet[17..])
    }
}
#[test]
fn sequence_wrap_reorder_and_duplicates() {
    let mut tx = Sender::new(3, u16::MAX - 1, u32::MAX);
    let mut rx = Receiver::default();
    let mut shards = crate::packet::Sender::default();
    let mut stream = crate::packet::Receiver::default();
    let packets: Vec<_> = (0..5)
        .map(|i| tx.wrap(&shards.encode(&[i; SIZE], false)[0], i as u64 * 1000))
        .collect();
    for i in [0, 2, 1, 2, 4, 3] {
        if let Some(body) = rx.unwrap(&packets[i]) {
            stream.push(body)
        }
    }
    assert_eq!(rx.duplicates, 1);
    assert_eq!(rx.reordered, 2);
    assert_eq!(
        stream.drain(0, true).0,
        (0..5).flat_map(|i| [i; SIZE]).collect::<Vec<_>>()
    );
    let mut bad = packets[0].clone();
    bad[13] ^= 1;
    assert!(rx.unwrap(&bad).is_none());
    assert!(rx.unwrap(&bad[..16]).is_none());
}
