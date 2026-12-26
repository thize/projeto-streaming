//! Clipboard of a Linux session through `wl-copy`/`wl-paste` or `xclip`, when installed. The
//! toolkit only reads it while its window has focus, which a Host window rarely has.
use std::path::PathBuf;

const PNG: &str = "image/png";
const URIS: &str = "text/uri-list";

/// `file://` address of a local path, as the clipboard carries files.
pub fn uri_of(path: &str) -> String {
    let mut out = String::from("file://");
    for &b in path.as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The local file of a list with exactly one entry.
pub fn single_file(list: &str) -> Option<PathBuf> {
    let mut lines = list
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'));
    let (first, None) = (lines.next()?, lines.next()) else {
        return None;
    };
    let rest = first.strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    if !rest.starts_with('/') {
        return None;
    }
    let mut bytes = Vec::with_capacity(rest.len());
    let mut input = rest.bytes();
    while let Some(b) = input.next() {
        if b == b'%' {
            let digit = |c: u8| char::from(c).to_digit(16);
            let (high, low) = (digit(input.next()?)?, digit(input.next()?)?);
            bytes.push((high * 16 + low) as u8);
        } else {
            bytes.push(b);
        }
    }
    String::from_utf8(bytes).ok().map(PathBuf::from)
}

#[cfg(target_os = "linux")]
pub use system::{apply_rich_bin, read_rich_bin, sequence, write_text};

#[cfg(target_os = "linux")]
mod system {
    use super::*;
    use crate::clipboard::{self, ClipBin, Copied, MAX_CLIP_BIN, ONE_FILE};
    use std::{
        hash::{DefaultHasher, Hash, Hasher},
        io::{Read, Write},
        process::{Child, Command, Stdio},
        sync::{Mutex, OnceLock},
        time::{Duration, Instant},
    };

    #[derive(Clone, Copy)]
    enum Tool {
        Wayland,
        X11,
    }

    fn installed(name: &str) -> bool {
        std::env::var_os("PATH")
            .is_some_and(|path| std::env::split_paths(&path).any(|d| d.join(name).is_file()))
    }

    fn tool() -> Option<Tool> {
        static TOOL: OnceLock<Option<Tool>> = OnceLock::new();
        *TOOL.get_or_init(|| {
            let set = |key| std::env::var_os(key).is_some_and(|v| !v.is_empty());
            if set("WAYLAND_DISPLAY") && installed("wl-copy") && in_background() {
                Some(Tool::Wayland)
            } else if set("DISPLAY") && installed("xclip") {
                Some(Tool::X11)
            } else {
                None
            }
        })
    }

    /// Whether the compositor lets `wl-paste` read without a window. In GNOME it opens one for an
    /// instant and takes the focus from the program in use, while `xclip` reads through XWayland.
    fn in_background() -> bool {
        let Ok(mut child) = Command::new("wl-paste")
            .args(["--watch", "true"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            return false;
        };
        // It refuses at once where it cannot watch, and otherwise stays until told to leave.
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(400) {
            if !matches!(child.try_wait(), Ok(None)) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = child.kill();
        let _ = child.wait();
        true
    }

    /// Output of a reader, none when it fails or is stuck. More than a clipboard may have is cut
    /// right after the limit, which is enough to tell.
    fn run(mut command: Command) -> Option<Vec<u8>> {
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let pipe = child.stdout.take()?;
        let reader = std::thread::spawn(move || {
            let mut data = Vec::new();
            let _ = pipe.take(MAX_CLIP_BIN as u64 + 1).read_to_end(&mut data);
            data
        });
        let ok = finish(&mut child);
        let data = reader.join().ok()?;
        (ok || data.len() > MAX_CLIP_BIN).then_some(data)
    }

    fn read(tool: Tool, kind: Option<&str>) -> Option<Vec<u8>> {
        let command = match tool {
            Tool::Wayland => {
                let mut c = Command::new("wl-paste");
                c.arg("--no-newline");
                if let Some(kind) = kind {
                    c.args(["--type", kind]);
                }
                c
            }
            Tool::X11 => {
                let mut c = Command::new("xclip");
                c.args(["-selection", "clipboard", "-o"]);
                c.args(["-t", kind.unwrap_or("UTF8_STRING")]);
                c
            }
        };
        run(command)
    }

    fn types(tool: Tool) -> Vec<String> {
        let list = match tool {
            Tool::Wayland => {
                let mut c = Command::new("wl-paste");
                c.arg("--list-types");
                run(c)
            }
            Tool::X11 => read(tool, Some("TARGETS")),
        };
        String::from_utf8_lossy(&list.unwrap_or_default())
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn write(tool: Tool, kind: Option<&str>, data: &[u8]) -> bool {
        let mut command = match tool {
            Tool::Wayland => Command::new("wl-copy"),
            Tool::X11 => {
                let mut c = Command::new("xclip");
                c.args(["-selection", "clipboard", "-i"]);
                c
            }
        };
        if let Some(kind) = kind {
            match tool {
                Tool::Wayland => command.args(["--type", kind]),
                Tool::X11 => command.args(["-t", kind]),
            };
        }
        // Both leave a process behind that serves the selection: no pipe may stay open to it.
        let Ok(mut child) = command
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            return false;
        };
        let Some(mut pipe) = child.stdin.take() else {
            return false;
        };
        let data = data.to_vec();
        let sender = std::thread::spawn(move || pipe.write_all(&data).is_ok());
        // A stuck tool is killed, which also ends the writing.
        let done = finish(&mut child);
        sender.join().unwrap_or(false) && done
    }

    /// Waits for a tool for at most two seconds.
    fn finish(child: &mut Child) -> bool {
        let started = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return status.success(),
                Ok(None) if started.elapsed() < Duration::from_secs(2) => {
                    std::thread::sleep(Duration::from_millis(5))
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return false;
                }
            }
        }
    }

    pub fn write_text(text: &str) -> bool {
        let done = tool().is_some_and(|tool| write(tool, None, text.as_bytes()));
        if done {
            settle();
        }
        done
    }

    pub fn read_rich_bin() -> Vec<(u8, Vec<u8>)> {
        let Some(tool) = tool() else {
            return Vec::new();
        };
        let types = types(tool);
        let has = |kind: &str| types.iter().any(|t| t == kind);
        let mut copied = Copied::default();
        if has(URIS) {
            let list = read(tool, Some(URIS)).and_then(|list| String::from_utf8(list).ok());
            copied.file = Some(match list.as_deref().and_then(single_file) {
                Some(path) => clipboard::copied_file(1, &path),
                None => Err(ONE_FILE),
            });
        } else {
            copied.png = has(PNG).then(|| read(tool, Some(PNG))).flatten();
            let plain = |t: &String| t.starts_with("text/plain") || t.ends_with("STRING");
            // Without a type, `wl-paste` would answer with the image.
            let kind = matches!(tool, Tool::Wayland).then_some("text");
            let text = (!has(PNG) || types.iter().any(plain))
                .then(|| read(tool, kind.filter(|_| has(PNG))))
                .flatten();
            copied.too_big = text.as_ref().is_some_and(|text| text.len() > MAX_CLIP_BIN);
            copied.text = text.and_then(|text| String::from_utf8(text).ok());
        }
        clipboard::messages(copied)
    }

    pub fn apply_rich_bin(item: ClipBin) -> bool {
        let Some(tool) = tool() else { return false };
        let done = match item {
            ClipBin::Png(png) => write(tool, Some(PNG), &png),
            ClipBin::Text(text) => write(tool, None, text.as_bytes()),
            // The tools offer one form at a time.
            ClipBin::TextPng { text, png } => {
                if clipboard::only_a_link(&text) {
                    write(tool, Some(PNG), &png)
                } else {
                    write(tool, None, text.as_bytes())
                }
            }
            ClipBin::File { name, data } => std::env::var_os("HOME")
                .map(|home| PathBuf::from(home).join("Downloads/Stream Clipboard"))
                .and_then(|dir| clipboard::save_unique_file(&dir, &name, &data).ok())
                .and_then(|path| path.to_str().map(uri_of))
                .is_some_and(|uri| write(tool, Some(URIS), format!("{uri}\r\n").as_bytes())),
            ClipBin::Notice(_) => false,
        };
        if done {
            settle();
        }
        done
    }

    struct Watch {
        seen: Option<u64>,
        count: u32,
        /// Goes up with each write from here.
        written: u32,
        asked: Instant,
    }

    fn fingerprint(tool: Tool) -> u64 {
        let mut hash = DefaultHasher::new();
        let types = types(tool);
        types.hash(&mut hash);
        let kind = [URIS, PNG]
            .into_iter()
            .find(|kind| types.iter().any(|t| t == kind));
        read(tool, kind).hash(&mut hash);
        hash.finish()
    }

    fn watch() -> Option<&'static Mutex<Watch>> {
        static WATCH: OnceLock<Option<Mutex<Watch>>> = OnceLock::new();
        WATCH
            .get_or_init(|| {
                let tool = tool()?;
                std::thread::Builder::new()
                    .name("clipboard-watch".into())
                    .spawn(move || {
                        loop {
                            std::thread::sleep(Duration::from_millis(700));
                            let written = {
                                let Some(Ok(mut watch)) = watch().map(Mutex::lock) else {
                                    continue;
                                };
                                // Nothing is read once the session stops asking.
                                if watch.asked.elapsed() > Duration::from_secs(3) {
                                    watch.seen = None;
                                    continue;
                                }
                                watch.written
                            };
                            // The window asks for the count meanwhile, so the lock stays free.
                            let now = fingerprint(tool);
                            let Some(Ok(mut watch)) = watch().map(Mutex::lock) else {
                                continue;
                            };
                            if watch.written != written {
                                continue;
                            }
                            if watch.seen.is_some_and(|old| old != now) {
                                watch.count = watch.count.wrapping_add(1);
                            }
                            watch.seen = Some(now);
                        }
                    })
                    .ok()?;
                Some(Mutex::new(Watch {
                    seen: None,
                    count: 1,
                    written: 0,
                    asked: Instant::now(),
                }))
            })
            .as_ref()
    }

    /// What was just written here is not a change to send back.
    fn settle() {
        if let Some(Ok(mut watch)) = watch().map(Mutex::lock) {
            watch.seen = None;
            watch.written = watch.written.wrapping_add(1);
        }
    }

    /// Like the Windows clipboard sequence number; zero without the tools.
    pub fn sequence() -> u32 {
        let Some(Ok(mut watch)) = watch().map(Mutex::lock) else {
            return 0;
        };
        watch.asked = Instant::now();
        watch.count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_addresses_round_trip_and_reject_other_lists() {
        let uri = uri_of("/home/x/a b%.txt");
        assert_eq!(uri, "file:///home/x/a%20b%25.txt");
        assert_eq!(single_file(&uri), Some(PathBuf::from("/home/x/a b%.txt")));
        for bad in [
            "",
            "https://example.org/a",
            "file://otherhost/a",
            "file:///a\nfile:///b",
            "file:///a%2",
        ] {
            assert_eq!(single_file(bad), None, "{bad}");
        }
    }
}
