use anyhow::{Result, ensure};
use std::{net::UdpSocket, process::Command, time::Instant};
fn magic(mac: &str) -> Result<[u8; 102]> {
    let bytes = mac
        .split([':', '-'])
        .map(|s| {
            ensure!(s.len() == 2);
            Ok(u8::from_str_radix(s, 16)?)
        })
        .collect::<Result<Vec<_>>>()?;
    ensure!(
        bytes.len() == 6 && bytes[0] & 1 == 0 && bytes.iter().any(|b| *b != 0),
        "endereço MAC inválido"
    );
    let mut packet = [255; 102];
    for c in packet[6..].as_chunks_mut::<6>().0 {
        c.copy_from_slice(&bytes)
    }
    Ok(packet)
}
pub fn wake(mac: &str) -> Result<()> {
    let packet = magic(mac)?;
    let socket = UdpSocket::bind("0.0.0.0:0")?;
    socket.set_broadcast(true)?;
    socket.send_to(&packet, "255.255.255.255:9")?;
    Ok(())
}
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
#[test]
fn packet() {
    let p = magic("02:01:02:03:04:05").unwrap();
    assert_eq!(p[..6], [255; 6]);
    assert_eq!(p[96..], [2, 1, 2, 3, 4, 5]);
    assert!(magic("invalid").is_err());
}
