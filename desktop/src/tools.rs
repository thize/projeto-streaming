use anyhow::Result;
use std::{process::Command, time::Instant};
pub use stream_access::{wake, wake_at};
pub fn probe() -> Result<()> {
    let mut rows = Vec::new();
    let mut encoders = vec!["libx264"];
    if cfg!(windows) {
        encoders.extend([
            "h264_nvenc",
            "hevc_nvenc",
            "av1_nvenc",
            "h264_amf",
            "hevc_amf",
            "av1_amf",
            "h264_qsv",
            "hevc_qsv",
            "av1_qsv",
            "h264_mf",
            "hevc_mf",
            "av1_mf",
        ])
    }
    if cfg!(target_os = "macos") {
        encoders.extend(["h264_videotoolbox", "hevc_videotoolbox"])
    }
    for enc in encoders {
        let now = Instant::now();
        let result = Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=1280x720:rate=60",
                "-frames:v",
                "60",
                "-pix_fmt",
                "nv12",
                "-c:v",
                enc,
                "-bf",
                "0",
                "-f",
                "null",
                "-",
            ])
            .output()?;
        rows.push(serde_json::json!({"encoder":enc,"ok":result.status.success(),"ms":now.elapsed().as_millis(),"frames_requested":60,"size":"1280x720"}));
    }
    println!("{}", serde_json::to_string_pretty(&rows)?);
    Ok(())
}
