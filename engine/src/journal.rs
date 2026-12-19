//! Durable ownership records for reversible host resources. No device is changed here.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};
#[derive(Serialize, Deserialize, Debug, PartialEq, Clone, Copy)]
pub enum Resource {
    Display,
    Audio,
    Controller,
}
#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(deny_unknown_fields)]
struct Lease {
    resource: Resource,
    before: u64,
    assigned: u64,
}
pub trait Devices {
    fn current(&self, r: Resource) -> Result<u64>;
    fn assign(&mut self, r: Resource, value: u64) -> Result<()>;
}
pub struct Journal {
    path: PathBuf,
    entries: Vec<Lease>,
}
impl Journal {
    pub fn load(path: &Path) -> Result<Self> {
        let mut entries = Vec::new();
        if path.try_exists()? {
            let mut bytes = Vec::new();
            fs::File::open(path)?.take(8193).read_to_end(&mut bytes)?;
            ensure!(bytes.len() <= 8192, "diário excede o limite");
            for record in bytes.split_inclusive(|v| *v == b'\n') {
                // Only records flushed before a change can own a resource.
                if record.ends_with(b"\n") {
                    entries.push(serde_json::from_slice(record)?)
                }
            }
        }
        Ok(Self {
            path: path.to_path_buf(),
            entries,
        })
    }
    pub fn reserve(&mut self, d: &mut impl Devices, changes: &[(Resource, u64)]) -> Result<()> {
        ensure!(
            self.entries.is_empty() && !self.path.try_exists()?,
            "reconcilie antes de reservar"
        );
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&self.path)?;
        let result = (|| -> Result<()> {
            for &(resource, assigned) in changes {
                ensure!(
                    !self.entries.iter().any(|e| e.resource == resource),
                    "recurso repetido"
                );
                let e = Lease {
                    resource,
                    before: d.current(resource)?,
                    assigned,
                };
                serde_json::to_writer(&file, &e)?;
                file.write_all(b"\n")?;
                file.sync_data()?;
                self.entries.push(e);
                d.assign(resource, assigned)?;
            }
            Ok(())
        })();
        drop(file);
        if result.is_err() {
            self.restore(d)?
        }
        result
    }
    pub fn restore(&mut self, d: &mut impl Devices) -> Result<()> {
        for e in self.entries.iter().rev() {
            if d.current(e.resource)? == e.assigned {
                d.assign(e.resource, e.before)?
            }
        }
        if self.path.try_exists()? {
            fs::remove_file(&self.path)?
        }
        self.entries.clear();
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct Sim {
        values: [u64; 3],
        fail: Option<Resource>,
    }
    impl Devices for Sim {
        fn current(&self, r: Resource) -> Result<u64> {
            Ok(self.values[r as usize])
        }
        fn assign(&mut self, r: Resource, value: u64) -> Result<()> {
            if self.fail == Some(r) {
                self.fail = None;
                anyhow::bail!("falha simulada")
            }
            self.values[r as usize] = value;
            Ok(())
        }
    }
    #[test]
    fn every_rollback_and_restart() {
        let path = std::env::temp_dir().join(format!(
            "stream-{}-{}.jsonl",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let changes = [
            (Resource::Display, 10),
            (Resource::Audio, 20),
            (Resource::Controller, 30),
        ];
        let mut d = Sim::default();
        for (r, _) in changes {
            d.fail = Some(r);
            assert!(
                Journal::load(&path)
                    .unwrap()
                    .reserve(&mut d, &changes)
                    .is_err()
            );
            assert_eq!(d.values, [0; 3]);
            assert!(!path.exists());
        }
        Journal::load(&path)
            .unwrap()
            .reserve(&mut d, &changes)
            .unwrap();
        d.values[1] = 42;
        let mut fresh = Journal::load(&path).unwrap();
        fresh.restore(&mut d).unwrap();
        fresh.restore(&mut d).unwrap();
        assert_eq!(d.values, [0, 42, 0]);
        assert!(!path.exists());
    }
}
