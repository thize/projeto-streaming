//! Opt-in local failure reports. No paths, endpoint, environment values, error strings or payloads.
use serde::Serialize;
use std::io::{Seek, Write};
use std::{
    fs::File,
    path::Path,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Serialize, Copy, Clone)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    #[cfg(any(windows, test))]
    Adapter,
    #[cfg(any(windows, test))]
    Decode,
    Authenticate,
    Audio,
    Player,
    Receive,
    Shutdown,
}

pub struct Report {
    file: File,
    begin: Instant,
    component: &'static str,
    stage: Stage,
    completed: bool,
}
impl Report {
    fn create(dir: &Path, component: &'static str, stage: Stage) -> std::io::Result<Self> {
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let file =
            File::create_new(dir.join(format!("{component}-{}-{time}.json", std::process::id())))?;
        let mut report = Self {
            file,
            begin: Instant::now(),
            component,
            stage,
            completed: false,
        };
        report.save("incomplete")?;
        Ok(report)
    }
    fn save(&mut self, status: &str) -> std::io::Result<()> {
        let body = serde_json::to_vec(&serde_json::json!({
            "schema":1,"version":env!("CARGO_PKG_VERSION"),"component":self.component,
            "stage":self.stage,"elapsed_ms":self.begin.elapsed().as_millis(),"status":status
        }))?;
        self.file.rewind()?;
        self.file.write_all(&body)?;
        self.file.set_len(body.len() as u64)?;
        self.file.flush()
    }
}
impl Drop for Report {
    fn drop(&mut self) {
        if !self.completed {
            let _ = self.save("failed");
        }
    }
}

pub struct Session(Option<Report>);
impl Session {
    pub fn start(component: &'static str, stage: Stage) -> Self {
        Self(std::env::var_os("STREAM_REPORT_DIR").and_then(|dir| {
            Report::create(Path::new(&dir), component, stage)
                .inspect_err(|_| eprintln!("relatório local indisponível"))
                .ok()
        }))
    }
    pub fn stage(&mut self, stage: Stage) {
        if let Some(r) = self.0.as_mut() {
            r.stage = stage;
            let _ = r.save("incomplete");
        }
    }
    pub fn success(mut self) {
        if let Some(r) = self.0.as_mut() {
            r.completed = true;
            let _ = r.save("ok");
        }
    }
}
#[test]
fn exports_stage_on_failure_and_preserves_success() {
    let dir = std::env::temp_dir().join(format!(
        "stream-report-{}-{}",
        std::process::id(),
        rand::random::<u64>()
    ));
    std::fs::create_dir(&dir).unwrap();
    for ok in [true, false] {
        let mut s = Session(Some(Report::create(&dir, "video", Stage::Adapter).unwrap()));
        s.stage(Stage::Decode);
        if ok {
            s.success()
        } else {
            drop(s)
        }
        let file = std::fs::read_dir(&dir)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let row: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(row["status"], if ok { "ok" } else { "failed" });
        assert_eq!(row["stage"], "decode");
        std::fs::remove_file(file).unwrap();
    }
    std::fs::remove_dir(dir).unwrap();
}
