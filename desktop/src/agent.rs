//! Local operator commands. The network peer cannot provide paths, arguments or PIDs.
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    io::BufRead,
    net::SocketAddr,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
};
use tokio::sync::mpsc;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    program: PathBuf,
    #[serde(default)]
    favorite: bool,
    #[serde(default)]
    allow_stop: bool,
    #[cfg(test)]
    #[serde(skip)]
    args: Vec<String>,
}
#[derive(Default)]
pub(crate) struct Library {
    apps: BTreeMap<String, Entry>,
    running: BTreeMap<String, Child>,
}
impl Library {
    pub(crate) fn load(path: &Path) -> Result<Self> {
        ensure!(path.metadata()?.len() <= 65536, "catálogo excede 64 KiB");
        let mut apps: BTreeMap<String, Entry> = serde_json::from_slice(&std::fs::read(path)?)?;
        ensure!(apps.len() <= 100, "máximo de 100 aplicativos");
        for (name, item) in &mut apps {
            ensure!(
                !name.is_empty()
                    && name.len() <= 64
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)),
                "ID inválido"
            );
            ensure!(
                item.program.is_absolute() && item.program.is_file(),
                "programa local não encontrado"
            );
            item.program = item.program.canonicalize()?;
            #[cfg(windows)]
            ensure!(
                item.program
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("exe")),
                "exige executável Windows"
            );
        }
        Ok(Self {
            apps,
            ..Default::default()
        })
    }
    pub(crate) fn launch_or_resume(&mut self, id: &str) -> Result<(u32, bool)> {
        let entry = self.apps.get(id).context("ausente do catálogo")?;
        if let Some(child) = self.running.get_mut(id)
            && child.try_wait()?.is_none()
        {
            return Ok((child.id(), true));
        }
        let mut cmd = Command::new(&entry.program);
        cmd.current_dir(entry.program.parent().unwrap())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(test)]
        cmd.args(&entry.args);
        let child = cmd.spawn()?;
        let pid = child.id();
        self.running.insert(id.to_string(), child);
        Ok((pid, false))
    }
    fn play(&mut self, id: &str) -> Result<u32> {
        self.launch_or_resume(id).map(|(pid, _)| pid)
    }
    pub(crate) fn stop(&mut self, id: &str) -> Result<()> {
        ensure!(
            self.apps.get(id).is_some_and(|e| e.allow_stop),
            "encerramento não autorizado"
        );
        let child = self
            .running
            .get_mut(id)
            .context("não iniciado pelo agente")?;
        if child.try_wait()?.is_none() {
            child.kill()?;
            child.wait()?;
        }
        self.running.remove(id);
        Ok(())
    }
    pub(crate) fn refresh_running(&mut self) {
        self.running.retain(|_, p| matches!(p.try_wait(), Ok(None)));
    }
    pub(crate) fn is_running(&self, id: &str) -> bool {
        self.running.contains_key(id)
    }
    pub(crate) fn allows_stop(&self, id: &str) -> bool {
        self.apps.get(id).is_some_and(|e| e.allow_stop)
    }
    pub(crate) fn published_ids(&self) -> Vec<String> {
        let mut items: Vec<_> = self
            .apps
            .iter()
            .map(|(name, entry)| (!entry.favorite, name.as_str()))
            .collect();
        items.sort_unstable();
        items
            .into_iter()
            .take(24)
            .map(|(_, name)| name.to_owned())
            .collect()
    }
    #[cfg(test)]
    pub(crate) fn set_test_args(&mut self, id: &str, args: &[&str]) {
        if let Some(entry) = self.apps.get_mut(id) {
            entry.args = args.iter().map(|s| (*s).to_owned()).collect();
        }
    }
    #[cfg(test)]
    pub(crate) fn pid(&self, id: &str) -> Option<u32> {
        self.running.get(id).map(Child::id)
    }
    #[cfg(test)]
    pub(crate) fn kill_all(&mut self) {
        for (_, mut child) in std::mem::take(&mut self.running) {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
    fn list(&mut self) {
        self.refresh_running();
        for (name, entry) in &self.apps {
            println!(
                "{} {} {}",
                if entry.favorite { "*" } else { "-" },
                name,
                if self.running.contains_key(name) {
                    "ativo"
                } else {
                    "disponível"
                }
            );
        }
    }
}
pub async fn run(addr: SocketAddr, catalog: Option<&Path>) -> Result<()> {
    if std::env::var("STREAM_MDNS").as_deref() == Ok("1") {
        tokio::spawn(async move {
            if let Err(e) = crate::discovery::publish(addr).await {
                eprintln!("mDNS indisponível — {e}")
            }
        });
    }
    let mut games = if let Some(p) = catalog {
        Library::load(p)?
    } else {
        Library::default()
    };
    let mut paired: Option<String> = None;
    let (mut active, mut mode) = (false, "demo");
    let (tx, mut rx) = mpsc::channel::<String>(16);
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if line.len() <= 256 && tx.blocking_send(line).is_err() {
                break;
            }
        }
    });
    eprintln!(
        "Local: list | start ID | resume ID | stop ID | share demo|window|desktop | pair ID view|play|voice | serve ID demo|window|desktop | forget ID | revoke | quit"
    );
    loop {
        // Nobody is served: the choice made for the last session does not reach the next one.
        #[cfg(target_os = "linux")]
        if !active {
            crate::linux_portal::close();
        }
        let selected = paired.clone();
        // `mode` changes while this session is served.
        let wanted = mode;
        let serve = async {
            #[cfg(target_os = "linux")]
            crate::linux_host::prefer_portal(wanted == "portal");
            #[cfg(target_os = "linux")]
            let mode = match wanted {
                "portal" if crate::linux_host::capture_binary().is_some() => "desktop",
                // Without the native capture only the one-time view through GStreamer exists.
                "portal" => return crate::linux::host(addr).await,
                mode => mode,
            };
            #[cfg(not(target_os = "linux"))]
            let mode = wanted;
            if let Some(id) = selected {
                crate::net::paired_host(addr, mode, &id).await
            } else {
                crate::net::host(addr, mode).await
            }
        };
        tokio::pin!(serve);
        loop {
            tokio::select! {
                outcome=&mut serve,if active=>{
                    if let Err(e)=outcome{eprintln!("Sessão encerrada: {e}")}
                    active=false;
                    println!("idle");break
                }
                command=rx.recv()=>{
                    let Some(line)=command else{return Ok(())};
                    let fields:Vec<_>=line.split_ascii_whitespace().collect();
                    match fields.as_slice(){
                        ["list"]=>games.list(),
                        ["start"|"resume",id]=>match games.play(id){Ok(pid)=>println!("active {pid}"),Err(e)=>eprintln!("{e}")},
                        ["stop",id]=>match games.stop(id){Ok(())=>println!("stopped"),Err(e)=>eprintln!("{e}")},
                        ["pair",id,level] if !active=>{
                            let created=crate::pair::Grants::parse(level).and_then(|g|crate::pair::Vault::local()?.create(id,g));
                            match created{Ok(invite)=>println!("pairing {invite}"), Err(e)=>eprintln!("pareamento recusado — {e}")}
                        },
                        ["forget",id]=>{
                            match crate::pair::Vault::local().and_then(|v|v.forget(id,true)){
                                Ok(())=>{println!("forgotten");if paired.as_deref().is_some_and(|p|p.eq_ignore_ascii_case(id)){active=false;paired=None;break}},
                                Err(e)=>eprintln!("remoção recusada — {e}")
                            }
                        },
                        ["serve",id,kind] if !active=>{
                            mode=match *kind{"desktop"=>"desktop","window"=>"window","demo"=>"demo","portal" if cfg!(target_os="linux")=>"portal",_=>{eprintln!("fonte inválida");continue}};
                            paired=Some((*id).to_owned());
                            active=true;break
                        },
                        ["share",kind] if !active=>{
                            paired=None;
                            mode=match *kind{"desktop"=>"desktop","window"=>"window","demo"=>"demo","portal" if cfg!(target_os="linux")=>"portal",_=>{eprintln!("fonte inválida");continue}};
                            active=true;break
                        },
                        ["keyframe"] if active=>crate::net::REFRESH.notify_one(),
                        ["revoke"]=>{active=false;println!("revoked");break},
                        ["quit"]=>return Ok(()),
                        _=>eprintln!("Comando indisponível. Revogue a sessão antes de iniciar outra.")
                    }
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_rejects_unknown_program() {
        let mut lib = Library::default();
        assert!(lib.play("unknown").is_err());
        assert!(lib.stop("unknown").is_err());
    }
    #[test]
    fn owned_child_is_reused_and_stop_requires_authority() {
        let mut lib = Library::default();
        lib.apps.insert(
            "demo".into(),
            Entry {
                program: std::env::current_exe().unwrap(),
                favorite: false,
                allow_stop: false,
                args: Vec::new(),
            },
        );
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "agent::tests::sample_child", "--ignored"])
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let id = child.id();
        lib.running.insert("demo".into(), child);
        assert_eq!(lib.play("demo").unwrap(), id);
        assert!(lib.stop("demo").is_err());
        lib.apps.get_mut("demo").unwrap().allow_stop = true;
        lib.stop("demo").unwrap();
        assert!(lib.running.is_empty())
    }
    #[test]
    #[ignore = "helper launched by owned_child test"]
    fn sample_child() {
        std::thread::sleep(std::time::Duration::from_secs(5))
    }
}
