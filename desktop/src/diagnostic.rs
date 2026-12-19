use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    path::Path,
};
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    schema: u32,
    abi: u32,
    os: Os,
    executable_sha256: [u8; 32],
    samples: Vec<Sample>,
}
#[derive(Debug, Serialize, Deserialize)]
enum Os {
    Windows,
    MacOS,
    Other,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sample {
    rtt_ms: u64,
    jitter_ms: u64,
    drop_pct: u32,
    delivered: u32,
    lost: u32,
    recovered: u32,
    wire_bytes: usize,
}
fn parse(bytes: &[u8]) -> Result<Record> {
    let r: Record = serde_json::from_slice(bytes)?;
    ensure!(
        r.schema == 1 && r.abi == 1 && r.samples.len() == 20,
        "quebra de contrato"
    );
    Ok(r)
}
pub fn export(path: &Path) -> Result<()> {
    let mut file = std::fs::File::open(std::env::current_exe()?)?;
    let mut sha = Sha256::new();
    let mut buffer = [0u8; 65536];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        sha.update(&buffer[..n])
    }
    let data = Record {
        schema: 1,
        abi: 1,
        os: if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::MacOS
        } else {
            Os::Other
        },
        executable_sha256: sha.finalize().into(),
        samples: engine::lab::matrix()
            .into_iter()
            .map(|r| Sample {
                rtt_ms: r.rtt,
                jitter_ms: r.jitter,
                drop_pct: r.drop_pct,
                delivered: r.stats.delivered,
                lost: r.stats.lost,
                recovered: r.stats.recovered,
                wire_bytes: r.wire_bytes,
            })
            .collect(),
    };
    let bytes = serde_json::to_vec_pretty(&data)?;
    parse(&bytes)?;
    let mut f = std::fs::File::create_new(path)?;
    f.write_all(&bytes)?;
    f.sync_all()?;
    Ok(())
}
#[test]
fn no_secrets_or_contract_drift() {
    let mut obj = serde_json::json!({"schema":1,"abi":1,"os":"Windows","executable_sha256":vec![0;32],"samples":vec![serde_json::json!({"rtt_ms":1,"jitter_ms":0,"drop_pct":1,"delivered":20,"lost":1,"recovered":0,"wire_bytes":1000});20]});
    let valid = |v: &serde_json::Value| parse(&serde_json::to_vec(v).unwrap()).is_ok();
    assert!(valid(&obj));
    obj["abi"] = 2.into();
    assert!(!valid(&obj));
    obj["abi"] = 1.into();
    obj["samples"][0]["log"] = "Bearer fake-secret".into();
    assert!(!valid(&obj));
}
