//! System sound of a Linux Host: the monitor of the default output, read from `parec` or
//! `pw-record`. Never a microphone.
use anyhow::{Context, Result};
use std::{
    io::Read,
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread::JoinHandle,
};

/// PipeWire without the PulseAudio tools: the recorder follows the default output by itself.
const PIPEWIRE_DEFAULT: &str = "pipewire";

fn run(program: &str, args: &[&str]) -> Option<String> {
    let mut command = Command::new(program);
    command.args(args);
    let out = crate::linux_host::output(command, std::time::Duration::from_secs(3))?;
    Some(String::from_utf8_lossy(&out).trim().to_owned())
}

/// What to record now. It changes when the default output changes, which reopens the recording.
pub fn default_monitor() -> Result<String> {
    if let Some(sink) = run("pactl", &["get-default-sink"]).filter(|s| !s.is_empty()) {
        return Ok(format!("{sink}.monitor"));
    }
    run("pw-record", &["--version"])
        .map(|_| PIPEWIRE_DEFAULT.to_owned())
        .context("instale pulseaudio-utils (pactl e parec) ou pipewire")
}

fn recorder(monitor: &str) -> Command {
    if monitor == PIPEWIRE_DEFAULT {
        let mut command = Command::new("pw-record");
        command.args([
            "--raw",
            "--rate=48000",
            "--channels=2",
            "--format=f32",
            "--latency=10ms",
            "--properties={ stream.capture.sink = true }",
            "-",
        ]);
        return command;
    }
    let mut command = Command::new("parec");
    command.args([
        "--raw",
        "--format=float32le",
        "--rate=48000",
        "--channels=2",
        "--latency-msec=10",
        "--client-name=Stream",
    ]);
    command.arg(format!("--device={monitor}"));
    command
}

/// Hands whole stereo frames to `feed`, keeping what is left of a split read.
pub fn pump(mut input: impl Read, mut feed: impl FnMut(&[f32])) {
    const FRAME: usize = 8;
    let mut bytes = [0u8; 4096];
    let mut samples = [0f32; 1024];
    let mut kept = 0;
    while let Ok(read) = input.read(&mut bytes[kept..]) {
        if read == 0 {
            break;
        }
        let filled = kept + read;
        let whole = filled - filled % FRAME;
        for (sample, raw) in samples.iter_mut().zip(bytes[..whole].as_chunks::<4>().0) {
            *sample = f32::from_le_bytes(*raw);
        }
        if whole > 0 {
            feed(&samples[..whole / 4]);
        }
        bytes.copy_within(whole..filled, 0);
        kept = filled - whole;
    }
}

pub struct Monitor {
    child: Child,
    reader: Option<JoinHandle<()>>,
}

impl Monitor {
    pub fn start(
        monitor: &str,
        feed: impl FnMut(&[f32]) + Send + 'static,
        failed: Arc<AtomicBool>,
    ) -> Result<Self> {
        let mut child = recorder(monitor)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context("sem parec nem pw-record para o som do sistema")?;
        let output = child.stdout.take().context("gravador sem saída")?;
        let mut this = Self {
            child,
            reader: None,
        };
        this.reader = Some(
            std::thread::Builder::new()
                .name("audio-monitor".into())
                .spawn(move || {
                    pump(output, feed);
                    failed.store(true, Relaxed);
                })?,
        );
        Ok(this)
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Pieces(Vec<Vec<u8>>);
    impl Read for Pieces {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            if self.0.is_empty() {
                return Ok(0);
            }
            let piece = self.0.remove(0);
            out[..piece.len()].copy_from_slice(&piece);
            Ok(piece.len())
        }
    }

    #[test]
    fn a_split_frame_is_delivered_whole() {
        let data: Vec<u8> = [0.25f32, -0.5, 1., -1.]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let pieces = Pieces(vec![
            data[..3].to_vec(),
            data[3..13].to_vec(),
            data[13..].to_vec(),
        ]);
        let mut got = Vec::new();
        pump(pieces, |s| {
            assert_eq!(s.len() % 2, 0);
            got.extend_from_slice(s);
        });
        assert_eq!(got, [0.25, -0.5, 1., -1.]);
    }
}
