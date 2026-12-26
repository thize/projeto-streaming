mod adaptive;
mod agent;
#[cfg(target_os = "macos")]
mod apple;
mod clipboard;
mod diagnostic;
mod discovery;
#[cfg(windows)]
mod display;
#[cfg(windows)]
mod exclusive;
mod extras;
#[cfg(any(windows, test))]
mod flat_pointer;
mod flow;
#[cfg(windows)]
mod gamepads;
mod hardware;
mod health;
mod leave;
#[cfg(any(test, target_os = "linux"))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod linux;
#[cfg(target_os = "linux")]
mod linux_audio;
#[cfg(any(test, target_os = "linux"))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod linux_host;
#[cfg(any(test, target_os = "linux"))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod linux_input;
#[cfg(target_os = "linux")]
mod linux_portal;
#[cfg(any(windows, test))]
mod locks;
// The Linux host answers to the same names as the Windows one.
#[cfg(target_os = "linux")]
use linux_input::{controls, gamepads};
mod media;
mod metrics;
mod nearby;
mod net;
mod notice;
mod pair;
#[cfg(windows)]
mod pen;
mod player;
mod policy;
mod room;
#[cfg(windows)]
mod service;
mod session_log;
mod session_state;
#[allow(dead_code)]
mod settings;
mod tools;
#[cfg(windows)]
mod touch;
mod update;
#[cfg(windows)]
mod vdisplay;
#[cfg(windows)]
mod video;
#[cfg(all(test, windows))]
#[allow(dead_code)]
mod virtual_camera;
mod web;
use anyhow::Result;
#[tokio::main(flavor = "multi_thread", worker_threads = 4)]
async fn main() -> Result<()> {
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn SetProcessDpiAwarenessContext(value: isize) -> i32;
        }
        // SAFETY: DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 (-4) takes no pointers.
        unsafe {
            let _ = SetProcessDpiAwarenessContext(-4);
        }
    }
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    #[cfg(windows)]
    if args.as_slice() == ["native-sink"] {
        return video::run();
    }
    if let Some(cmd) = args.first().map(String::as_str)
        && matches!(
            cmd,
            "available"
                | "host"
                | "connect"
                | "connect-artemis"
                | "connect-password"
                | "reconnect"
                | "mac-client"
                | "play"
                | "verify"
                | "paired"
                | "paired-verify"
                | "agent"
                | "service"
                | "room"
                | "isolated"
        )
    {
        let debug = settings::AppSettings::load_default().debug_logs;
        session_log::init(cmd, debug);
    }
    // On the heap: the largest command does not fit the 1 MB stack of a debug build on Windows.
    let run = Box::pin(async {
        match args.as_slice() {
            [a] if a == "log-dir" => {
                let dir = session_log::ensure_log_dir()?;
                println!("{}", dir.display());
                Ok(())
            }
            [a] if a == "nearby" => nearby::scan().await,
            [a] if a == "nearby-info" => nearby::scan_info(false).await,
            [a, b] if a == "nearby-info" && b == "fresh" => nearby::scan_info(true).await,
            [a, ip] if a == "relay-check" => nearby::relay_check(ip.parse()?).await,
            [a, addr] if a == "probe-host" => {
                let info = nearby::probe_info(addr.parse()?).await?;
                println!("{}", serde_json::to_string(&info)?);
                Ok(())
            }
            [a, rest @ ..] if a == "probe-hosts" => {
                let mut addrs = Vec::new();
                for raw in rest.iter().take(64) {
                    let parsed = raw.parse::<std::net::SocketAddr>().or_else(|_| {
                        raw.parse::<std::net::IpAddr>()
                            .map(|ip| std::net::SocketAddr::new(ip, 4343))
                    })?;
                    addrs.push(parsed);
                }
                let results = nearby::probe_hosts(&addrs).await;
                println!("{}", serde_json::to_string(&results)?);
                Ok(())
            }
            [a, addr] if a == "connect" => nearby::connect(addr.parse()?, None).await,
            [a, addr] if a == "connect-artemis" => {
                nearby::connect_artemis(addr.parse()?, &nearby::local_hostname()).await
            }
            [a, addr, name] if a == "connect-artemis" => {
                nearby::connect_artemis(addr.parse()?, name).await
            }
            [a, addr] if a == "connect-password" => {
                let pw = nearby::read_first_line_unbuffered_stdin()?;
                nearby::connect_password(addr.parse()?, &pw, &nearby::local_hostname()).await
            }
            [a, addr, name] if a == "connect-password" => {
                let pw = nearby::read_first_line_unbuffered_stdin()?;
                nearby::connect_password(addr.parse()?, &pw, name).await
            }
            [a, op] if a == "host-password" && op == "status" => {
                let set = pair::Vault::local()?.host_password()?.is_some();
                println!("{}", if set { "set" } else { "none" });
                Ok(())
            }
            [a, op] if a == "host-password" && op == "set" => {
                let pw = nearby::read_first_line_unbuffered_stdin()?;
                pair::Vault::local()?.set_host_password(&pw)?;
                println!("ok");
                Ok(())
            }
            [a, op] if a == "host-password" && op == "clear" => {
                pair::Vault::local()?.clear_host_password()?;
                println!("ok");
                Ok(())
            }
            [a, addr, fingerprint] if a == "reconnect" => {
                nearby::connect(addr.parse()?, Some(fingerprint)).await
            }
            [a, addr]
                if a == "available"
                    && cfg!(any(windows, target_os = "macos", target_os = "linux")) =>
            {
                nearby::host(addr.parse()?).await
            }
            #[cfg(any(windows, target_os = "linux"))]
            [a, n] if a == "pad-test" => gamepads::check(n.parse()?),
            #[cfg(target_os = "linux")]
            [a] if a == "displays" => {
                if linux_host::wayland() {
                    println!("portal Perguntar a cada início");
                } else {
                    for line in linux_host::display_lines(&linux_host::monitors()) {
                        println!("{line}");
                    }
                }
                Ok(())
            }
            #[cfg(windows)]
            [a] if a == "displays" => display::list(),
            #[cfg(windows)]
            [a] if a == "vdisplay-test" => {
                let drv = vdisplay::driver_name().unwrap_or("none");
                println!("driver={drv}");
                anyhow::ensure!(drv != "none", "nenhum driver de monitor virtual disponível");
                let guard = vdisplay::create(1920, 1080, 60, &[0x53; 32], display::adapter_luid())?;
                let dev_name = guard.device_name().to_owned();
                let backend = guard.backend_name();
                let key =
                    display::wait_for_display_ready(&dev_name, std::time::Duration::from_secs(4))?;
                let (idx, _, _) = display::capture_target_for(Some(&key))?;
                println!("OK vdisplay={dev_name} backend={backend} key={key} dxgi={idx}");
                drop(guard);
                std::thread::sleep(std::time::Duration::from_millis(500));
                let still_there = display::capture_target_for(Some(&key)).is_ok();
                println!("removed={}", !still_there);
                anyhow::ensure!(!still_there, "monitor virtual não foi removido após Drop");
                Ok(())
            }
            #[cfg(windows)]
            [a, source] if a == "display-worker" => display::worker(source),
            #[cfg(windows)]
            [a, device] if a == "alone-worker" => exclusive::alone_worker(device),
            #[cfg(windows)]
            [a, key] if a == "restore-display" => display::Lease::restore(key),
            [a] if a == "audio-outputs" => audio::outputs(),
            #[cfg(windows)]
            [a] if a == "audio-test" => audio::playback::probe(),
            [a] if a == "permissions" => {
                println!(
                    "{}",
                    serde_json::to_string(&pair::Vault::local()?.permissions()?)?
                );
                Ok(())
            }
            [a, id, revision] if a == "revoke-peer" => pair::Vault::local()?.revoke(id, revision),
            [a, id, revision, mask] if a == "set-peer-perms" => {
                pair::Vault::local()?.set_permissions(id, revision, pair::parse_perms_hex(mask)?)
            }
            #[cfg(target_os = "macos")]
            [a, addr, id] if a == "mac-client" => {
                let mut code = String::new();
                std::io::stdin().read_line(&mut code)?;
                let vault = pair::Vault::local()?;
                if code.starts_with("pw:") {
                    net::client_with_status(addr.parse()?, &code, false, false, |stage| {
                        println!("{stage}")
                    })
                    .await?;
                    return Ok(());
                }
                let saved = code.trim().is_empty();
                if saved {
                    println!("vault");
                    code = vault.client(id)?;
                }
                net::resume_with_status(addr.parse()?, &code, false, |stage| {
                    println!("{stage}");
                    if stage == "authenticated"
                        && !saved
                        && vault.import(id, &code).is_err()
                        && vault.client(id).ok().as_deref() != Some(code.trim())
                    {
                        println!("unsaved");
                    }
                })
                .await?;
                Ok(())
            }
            [a, id] if a == "pair-import" => {
                let mut invitation = String::new();
                std::io::stdin().read_line(&mut invitation)?;
                pair::Vault::local()?.import(id, &invitation)
            }
            [a, id] if a == "pair-delete" => pair::Vault::local()?.forget(id, false),
            [a, addr, id] if a == "paired" || a == "paired-verify" => {
                let key = pair::Vault::local()?.client(id)?;
                let result = net::resume(addr.parse()?, &key, a == "paired-verify").await?;
                println!("{}", serde_json::to_string(&result)?);
                Ok(())
            }
            #[cfg(windows)]
            [a, addr] if a == "service" => service::run(addr.parse()?, None).await,
            #[cfg(windows)]
            [a, addr, file] if a == "service" => {
                service::run(addr.parse()?, Some(file.as_ref())).await
            }
            #[cfg(windows)]
            [a] if a == "operator" => service::operator().await,
            #[cfg(target_os = "macos")]
            [a, mode, addr, ids @ ..] if a == "isolated" => {
                room::isolated::run(mode, addr.parse()?, ids).await
            }
            [a, mode, addr, ids @ ..] if a == "room" => room::run(mode, addr.parse()?, ids).await,
            [a, addr] if a == "agent" => agent::run(addr.parse()?, None).await,
            [a, addr, file] if a == "agent" => agent::run(addr.parse()?, Some(file.as_ref())).await,
            [a, path] if a == "diagnose" => diagnostic::export(path.as_ref()),
            [a, addr] if a == "route" => web::route(addr.parse()?),
            [a, addr] if a == "web" => web::run(addr.parse()?).await,
            [a, ip] if a == "discover" => discovery::find(ip.parse()?).await,
            [a] if a == "probe" => tools::probe(),
            [a, mac] if a == "wake" => tools::wake(mac),
            [a, mac, addr] if a == "wake" => tools::wake_at(mac, Some(addr.parse()?)),
            [a] if a == "lab" => {
                println!("{}", serde_json::to_string_pretty(&engine::lab::matrix())?);
                Ok(())
            }
            [a] if a == "check" => net::check().await,
            [a, priv_path, pub_path] if a == "update-keygen" => {
                update::keygen(priv_path.as_ref(), pub_path.as_ref())
            }
            [a, folder, channel, build, expires] if a == "update-sign" => update::sign(
                folder.as_ref(),
                channel,
                build.parse()?,
                expires.parse()?,
                update::DEFAULT_ARCHIVE,
            ),
            [a, folder, channel, build, expires, archive] if a == "update-sign" => update::sign(
                folder.as_ref(),
                channel,
                build.parse()?,
                expires.parse()?,
                archive,
            ),
            [a, folder, channel, pub_key, current_build] if a == "update-verify" => {
                let build = update::verify(
                    folder.as_ref(),
                    channel,
                    pub_key.as_ref(),
                    current_build.parse()?,
                    update::DEFAULT_ARCHIVE,
                )?;
                println!("{build}");
                Ok(())
            }
            [a, folder, channel, pub_key, current_build, archive] if a == "update-verify" => {
                let build = update::verify(
                    folder.as_ref(),
                    channel,
                    pub_key.as_ref(),
                    current_build.parse()?,
                    archive,
                )?;
                println!("{build}");
                Ok(())
            }
            #[cfg(target_os = "linux")]
            // The native capture opens the portal itself, with control and sound.
            [a, mode, addr]
                if a == "host" && mode == "portal" && linux_host::capture_binary().is_none() =>
            {
                linux::host(addr.parse()?).await
            }
            [a, mode, addr] if a == "host" => net::host(addr.parse()?, mode).await,
            [a, addr] if a == "play" || a == "verify" => {
                eprintln!("Cole o convite privado:");
                let mut invite = String::new();
                std::io::stdin().read_line(&mut invite)?;
                let stats = net::client(addr.parse()?, &invite, a == "verify").await?;
                println!("{}", serde_json::to_string(&stats)?);
                Ok(())
            }
            _ => anyhow::bail!(
                "stream agent IP:PORTA [CATALOGO] | diagnose ARQUIVO | web IP:PORTA | check | lab | probe | wake MAC | host demo|desktop|window IP:PORTA | play|verify IP:PORTA"
            ),
        }
    });
    leave::run(run).await
}
mod audio;
#[cfg(windows)]
mod controls;
