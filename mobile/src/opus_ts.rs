// The desktop demo uses FFmpeg's private_stream_1 mapping of Opus into TS.
// The microphone and live desktop audio remain separate QUIC datagrams.
use anyhow::{Result, ensure};

#[derive(Default)]
pub struct OpusPes {
    bytes: Vec<u8>,
    decoder: Option<opus::Decoder>,
    pcm: Vec<i16>,
}

impl OpusPes {
    pub fn packet(
        &mut self,
        first: bool,
        bytes: &[u8],
        emit: &mut impl FnMut(&[i16]),
    ) -> Result<()> {
        if first {
            self.bytes.clear();
        } else if self.bytes.is_empty() {
            return Ok(());
        }
        ensure!(
            self.bytes.len() + bytes.len() <= 65541,
            "PES de áudio grande demais"
        );
        self.bytes.extend_from_slice(bytes);
        if self.bytes.len() < 9 {
            return Ok(());
        }
        let data = &self.bytes;
        if !data.starts_with(&[0, 0, 1, 0xbd]) {
            self.bytes.clear();
            return Ok(());
        }
        let end = 6 + usize::from(u16::from_be_bytes([data[4], data[5]]));
        if data.len() < end {
            return Ok(());
        }
        let start = 9 + data[8] as usize;
        ensure!(start <= end, "Cabeçalho PES de áudio truncado");
        let mut body = &data[start..end];
        while !body.is_empty() {
            let (unit, remaining) = unit(body)?;
            body = remaining;
            if self.decoder.is_none() {
                self.decoder = Some(opus::Decoder::new(48000, opus::Channels::Stereo)?);
                self.pcm.resize(5760 * 2, 0);
            }
            let frames =
                self.decoder
                    .as_mut()
                    .unwrap()
                    .decode(unit.packet, &mut self.pcm, false)?;
            ensure!(unit.front + unit.back <= frames, "Corte Opus inválido");
            let samples = &self.pcm[2 * unit.front..2 * (frames - unit.back)];
            if !samples.is_empty() {
                emit(samples)
            }
        }
        self.bytes.clear();
        Ok(())
    }
}

struct Unit<'a> {
    packet: &'a [u8],
    front: usize,
    back: usize,
}
fn unit(mut data: &[u8]) -> Result<(Unit<'_>, &[u8])> {
    ensure!(
        data.len() >= 3 && data[0] == 0x7f && data[1] & 0xe0 == 0xe0,
        "Opus sem sincronismo"
    );
    let flags = data[1];
    data = &data[2..];
    let mut size = 0usize;
    loop {
        let Some((&n, rest)) = data.split_first() else {
            anyhow::bail!("Comprimento Opus ausente")
        };
        data = rest;
        size += usize::from(n);
        if n != 255 {
            break;
        }
    }
    let mut trim = |mask| -> Result<usize> {
        if flags & mask == 0 {
            return Ok(0);
        }
        ensure!(data.len() >= 2, "Corte Opus truncado");
        let n = u16::from_be_bytes([data[0], data[1]]) & 0x1fff;
        data = &data[2..];
        Ok(usize::from(n))
    };
    let front = trim(0x10u8)?;
    let back = trim(0x08u8)?;
    if flags & 4 != 0 {
        ensure!(!data.is_empty());
        let offset = 1 + usize::from(data[0]);
        ensure!(offset <= data.len());
        data = &data[offset..];
    }
    ensure!(size > 0 && size <= data.len(), "Quadro Opus truncado");
    let (packet, rest) = data.split_at(size);
    Ok((
        Unit {
            packet,
            front,
            back,
        },
        rest,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trimmed_stereo_across_packets() -> Result<()> {
        let mut encoder =
            opus::Encoder::new(48000, opus::Channels::Stereo, opus::Application::LowDelay)?;
        let mut buf = [0; 1275];
        let len = encoder.encode(&[1200; 480], &mut buf)?;
        assert!(len < 255);
        let mut bytes = vec![0, 0, 1, 0xbd, 0, 0, 0x80, 0, 0];
        for _ in 0..2 {
            bytes.extend([0x7f, 0xf8, len as u8, 0, 42, 0, 17]);
            bytes.extend(&buf[..len]);
        }
        let n = (bytes.len() - 6) as u16;
        bytes[4..6].copy_from_slice(&n.to_be_bytes());
        for size in 1..=bytes.len() {
            let mut parser = OpusPes::default();
            let mut counts = vec![];
            for (i, chunk) in bytes.chunks(size).enumerate() {
                parser.packet(i == 0, chunk, &mut |samples| counts.push(samples.len()))?;
            }
            assert_eq!(counts, [362, 362]);
        }
        Ok(())
    }
    #[test]
    fn length_and_extensions_are_bounded() {
        let mut bytes = vec![0x7f, 0xe4, 255, 15, 2, 0, 0];
        bytes.resize(277, 0);
        for n in 0..bytes.len() {
            assert!(unit(&bytes[..n]).is_err());
        }
        assert_eq!(unit(&bytes).unwrap().0.packet.len(), 270);
        assert!(unit(&[0x7f, 0xf0, 1, 0]).is_err());
    }
}
