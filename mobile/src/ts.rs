// FFmpeg emits one H.264 or HEVC access unit per PES on PID 256. QUIC preserves
// packet order, but read boundaries need not coincide with TS boundaries.
use anyhow::{Result, ensure};

#[derive(Default)]
pub struct Demux {
    tail: Vec<u8>,
    frame: Vec<u8>,
    // Bytes announced by PES_packet_length, zero when the host leaves it open.
    size: usize,
    complete: bool,
    audio: crate::opus_ts::OpusPes,
}
impl Demux {
    pub fn push(
        &mut self,
        bytes: &[u8],
        mut emit: impl FnMut(&[u8]),
        mut sound: impl FnMut(&[i16]),
    ) -> Result<()> {
        self.tail.extend_from_slice(bytes);
        for p in self.tail.as_chunks::<188>().0 {
            ensure!(p[0] == 0x47 && p[1] & 0x80 == 0, "TS inválido");
            if p[1] & 31 != 1 || p[2] > 1 || p[3] & 16 == 0 {
                continue;
            }
            let mut start = if p[3] & 32 != 0 { 5 + p[4] as usize } else { 4 };
            ensure!(start <= 188);
            if p[2] == 1 {
                self.audio.packet(p[1] & 64 != 0, &p[start..], &mut sound)?;
                continue;
            }
            if p[1] & 64 != 0 {
                if !self.frame.is_empty() {
                    emit(&self.frame);
                    self.frame.clear()
                }
                ensure!(
                    start + 9 <= 188 && p[start..start + 4] == [0, 0, 1, 224],
                    "PES inválido"
                );
                let length = usize::from(u16::from_be_bytes([p[start + 4], p[start + 5]]));
                let header = 3 + usize::from(p[start + 8]);
                ensure!(length == 0 || length > header, "PES inválido");
                self.size = length.saturating_sub(header);
                self.complete = false;
                start += 6 + header;
            } else if self.complete {
                continue;
            }
            ensure!(start <= 188 && self.frame.len() + 188 - start <= 8 * 1024 * 1024);
            self.frame.extend_from_slice(&p[start..]);
            if self.size != 0 && self.frame.len() >= self.size {
                emit(&self.frame[..self.size]);
                self.frame.clear();
                self.complete = true;
            }
        }
        self.tail.drain(..self.tail.len() / 188 * 188);
        Ok(())
    }
    pub fn finish(&self, emit: impl FnOnce(&[u8])) -> Result<()> {
        ensure!(
            self.tail.is_empty() && (self.complete || !self.frame.is_empty()),
            "Vídeo incompleto"
        );
        if !self.frame.is_empty() {
            emit(&self.frame);
        }
        Ok(())
    }
}
#[test]
fn fragmented_and_invalid_packets() {
    let mut ts = Demux::default();
    let mut p = [0; 188];
    p[..8].copy_from_slice(&[71, 65, 0, 16, 0, 0, 1, 224]);
    let mut frames = 0;
    for bytes in p.repeat(3).chunks(7) {
        ts.push(
            bytes,
            |f| {
                assert_eq!(f.len(), 175);
                frames += 1
            },
            |_| panic!(),
        )
        .unwrap()
    }
    assert_eq!(frames, 2);
    p[3] = 48;
    p[4] = 255;
    assert!(ts.push(&p, |_| {}, |_| {}).is_err());
    assert!(Demux::default().push(&[0; 188], |_| {}, |_| {}).is_err());
}

// One video PES over as many packets as needed, stuffed like FFmpeg does.
#[cfg(test)]
fn pes(payload: &[u8], sized: bool) -> Vec<u8> {
    let length = if sized { payload.len() + 3 } else { 0 };
    let mut data = vec![0, 0, 1, 224];
    data.extend_from_slice(&(length as u16).to_be_bytes());
    data.extend_from_slice(&[0x80, 0, 0]);
    data.extend_from_slice(payload);
    let mut out = Vec::new();
    for (i, chunk) in data.chunks(184).enumerate() {
        let stuffing = 184 - chunk.len();
        let start = if i == 0 { 0x41 } else { 0x01 };
        let flags = if stuffing > 0 { 0x30 } else { 0x10 };
        out.extend_from_slice(&[0x47, start, 0, flags]);
        if stuffing > 0 {
            out.push(stuffing as u8 - 1);
            if stuffing > 1 {
                out.push(0);
                out.resize(out.len() + stuffing - 2, 0xff);
            }
        }
        out.extend_from_slice(chunk);
    }
    out
}
#[cfg(test)]
fn frames(ts: &mut Demux, bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut found = Vec::new();
    ts.push(bytes, |f| found.push(f.to_vec()), |_| panic!())
        .unwrap();
    found
}
#[test]
fn sized_pes_is_emitted_as_soon_as_it_is_complete() {
    for len in [1, 100, 174, 175, 176, 1000] {
        let frame = vec![7; len];
        let mut ts = Demux::default();
        assert_eq!(frames(&mut ts, &pes(&frame, true)), [frame]);
        ts.finish(|_| panic!("emitted twice")).unwrap();
    }
    let bytes = pes(&[7; 1000], true);
    let (most, last) = bytes.split_at(bytes.len() - 188);
    let mut ts = Demux::default();
    assert!(frames(&mut ts, most).is_empty());
    assert_eq!(frames(&mut ts, last), [vec![7; 1000]]);
}
#[test]
fn open_pes_waits_for_the_next_start() {
    let mut ts = Demux::default();
    assert!(frames(&mut ts, &pes(&[1; 500], false)).is_empty());
    assert_eq!(frames(&mut ts, &pes(&[2; 10], false)), [vec![1; 500]]);
    let mut last = Vec::new();
    ts.finish(|f| last = f.to_vec()).unwrap();
    assert_eq!(last, [2; 10]);
}
#[test]
fn joined_frames_of_both_kinds_stay_apart() {
    let mut bytes = pes(&[1; 400], true);
    bytes.extend(pes(&[2; 90], true));
    bytes.extend(pes(&[3; 300], false));
    bytes.extend(pes(&[4; 20], true));
    let mut ts = Demux::default();
    assert_eq!(
        frames(&mut ts, &bytes),
        [vec![1; 400], vec![2; 90], vec![3; 300], vec![4; 20]]
    );
}
