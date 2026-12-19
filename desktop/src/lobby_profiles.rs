use serde::{Deserialize, Serialize};
use std::{net::SocketAddr, path::PathBuf};
#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Host {
    pub address: SocketAddr,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub paired: Option<String>,
    #[serde(default)]
    pub mac: Option<String>,
    #[serde(default)]
    pub overlay: bool,
    #[serde(default)]
    pub listen: bool,
}
pub struct Library {
    pub hosts: Vec<Host>,
    path: Option<PathBuf>,
}
impl Library {
    pub fn load(args: &[String]) -> anyhow::Result<Self> {
        let mut result = if let [option, path] = args
            && option == "--library"
        {
            let path = PathBuf::from(path);
            anyhow::ensure!(path.metadata()?.len() <= 16384);
            Self {
                hosts: serde_json::from_slice(&std::fs::read(&path)?)?,
                path: Some(path),
            }
        } else {
            let addresses = if args.is_empty() {
                vec!["127.0.0.1:4343".to_owned()]
            } else {
                args.to_vec()
            };
            let mut hosts = vec![];
            for raw in addresses {
                hosts.push(Host {
                    address: raw.parse()?,
                    name: String::new(),
                    favorite: false,
                    paired: None,
                    mac: None,
                    overlay: false,
                    listen: false,
                });
            }
            Self { hosts, path: None }
        };
        anyhow::ensure!(
            (1..=8).contains(&result.hosts.len()),
            "informe de um a oito hosts"
        );
        for h in &result.hosts {
            anyhow::ensure!(
                h.address.port() > 0
                    && h.name.chars().count() <= 36
                    && !h.name.chars().any(char::is_control)
            )
        }
        result.hosts.sort_by_key(|h| !h.favorite);
        Ok(result)
    }
    pub fn save(&self) -> anyhow::Result<()> {
        use std::io::Write;
        if let Some(path) = &self.path {
            let tmp = path.with_extension(format!("{}.tmp", rand::random::<u64>()));
            let mut f = std::fs::File::create_new(&tmp)?;
            f.write_all(&serde_json::to_vec_pretty(&self.hosts)?)?;
            f.sync_all()?;
            drop(f);
            std::fs::rename(tmp, path)?;
        }
        Ok(())
    }
}
#[cfg(windows)]
pub fn gamepad() -> u16 {
    use windows_sys::Win32::UI::{Input::XboxController::*, WindowsAndMessaging::*};
    let mut pid = 0;
    let mut pad = XINPUT_STATE::default();
    // SAFETY: poll only our own focused window and a stack-allocated XInput state.
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
        if pid == std::process::id() && XInputGetState(0, &mut pad) == 0 {
            return pad.Gamepad.wButtons;
        }
    }
    0
}
#[test]
fn rejects_invalid_hosts() {
    assert!(Library::load(&["127.0.0.1:0".into()]).is_err());
    assert!(Library::load(&["127.0.0.1:1".into(); 1]).is_ok());
}
