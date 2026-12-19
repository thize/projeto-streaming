use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Codec {
    H264,
    Hevc,
    Av1,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Capabilities {
    pub codecs: Vec<Codec>,
    pub max_fps: u16,
    pub hdr: bool,
    pub input: bool,
    pub mic: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSpec {
    pub version: u16,
    pub fps: u16,
    pub codec: Codec,
    pub hdr: bool,
    pub input: bool,
    pub mic: bool,
}
#[derive(PartialEq, Eq, Debug)]
pub enum Error {
    Version,
    Unsupported,
    Busy,
    Cancelled,
    Reserve,
}
impl SessionSpec {
    pub fn negotiate(mut self, host: &Capabilities, client: &Capabilities) -> Result<Self, Error> {
        if self.version != 1 {
            return Err(Error::Version);
        }
        self.fps = self.fps.min(host.max_fps).min(client.max_fps);
        if self.fps == 0 {
            return Err(Error::Unsupported);
        }
        self.codec = [self.codec, Codec::H264]
            .into_iter()
            .find(|k| host.codecs.contains(k) && client.codecs.contains(k))
            .ok_or(Error::Unsupported)?;
        self.hdr &= host.hdr && client.hdr && self.codec != Codec::H264;
        self.input &= host.input && client.input;
        self.mic &= host.mic && client.mic;
        Ok(self)
    }
}
#[repr(C)]
#[derive(Debug, Default, Copy, Clone)]
pub struct Snapshot {
    pub version: u32,
    pub generation: u64,
    pub resources: u32,
    pub active: u8,
}
#[derive(Default)]
pub struct Session {
    state: Snapshot,
}
impl Session {
    pub fn start(&mut self, n: u32, fail: Option<u32>) -> Result<u64, Error> {
        if self.state.active != 0 {
            return Err(Error::Busy);
        }
        if n > 32 {
            return Err(Error::Unsupported);
        }
        self.state.generation = self
            .state
            .generation
            .checked_add(1)
            .ok_or(Error::Cancelled)?;
        self.state.version = 1;
        for i in 0..n {
            if fail == Some(i) {
                self.stop();
                return Err(Error::Reserve);
            }
            self.state.resources |= 1 << i;
        }
        self.state.active = 1;
        Ok(self.state.generation)
    }
    pub fn snapshot(&self) -> Snapshot {
        self.state
    }
    pub fn callback(&self, g: u64) -> Result<(), Error> {
        if self.state.generation != g || self.state.active == 0 {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }
    pub fn stop(&mut self) {
        self.state.resources = 0;
        self.state.active = 0
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lifecycle() {
        let mut s = Session::default();
        for i in 0..4 {
            assert_eq!(s.start(4, Some(i)), Err(Error::Reserve));
            assert_eq!(s.snapshot().resources, 0)
        }
        let g = s.start(4, None).unwrap();
        assert!(s.callback(g).is_ok());
        assert_eq!(s.start(2, None), Err(Error::Busy));
        s.stop();
        s.stop();
        s.start(2, None).unwrap();
        assert_eq!(s.callback(g), Err(Error::Cancelled));
    }
    #[test]
    fn downgrade() {
        let c = Capabilities {
            codecs: vec![Codec::H264],
            max_fps: 60,
            hdr: false,
            mic: false,
            input: false,
        };
        let mut s = SessionSpec {
            version: 2,
            fps: 120,
            hdr: true,
            mic: true,
            input: true,
            codec: Codec::Av1,
        };
        assert_eq!(s.clone().negotiate(&c, &c).unwrap_err(), Error::Version);
        s.version = 1;
        let v = s.negotiate(&c, &c).unwrap();
        assert_eq!(v.codec, Codec::H264);
        assert_eq!(v.fps, 60);
        assert!(!v.mic && !v.hdr && !v.input);
    }
}
