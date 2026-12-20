// FFmpeg emits one H.264 or HEVC access unit per PES on PID 256. QUIC preserves
// packet order, but read boundaries need not coincide with TS boundaries.
use anyhow::{Result, ensure};

#[derive(Default)]
pub struct Demux {
    tail: Vec<u8>,
    frame: Vec<u8>,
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
                start += 9 + p[start + 8] as usize;
            }
            ensure!(start <= 188 && self.frame.len() + 188 - start <= 8 * 1024 * 1024);
            self.frame.extend_from_slice(&p[start..]);
        }
        self.tail.drain(..self.tail.len() / 188 * 188);
        Ok(())
    }
    pub fn finish(&self, emit: impl FnOnce(&[u8])) -> Result<()> {
        ensure!(
            self.tail.is_empty() && !self.frame.is_empty(),
            "Vídeo incompleto"
        );
        emit(&self.frame);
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
