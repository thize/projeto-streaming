//! Persistent rotating session logs with mandatory secret redaction and debug mode.
#![allow(dead_code)]

use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Component, Path, PathBuf},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

pub const MAX_LOG_FILES: usize = 20;
pub const MAX_TOTAL_BYTES: u64 = 10 * 1024 * 1024;
const MAX_SINGLE_FILE_BYTES: u64 = 2 * 1024 * 1024;

struct LoggerState {
    role: String,
    dir: PathBuf,
    path: PathBuf,
    file: File,
    bytes_written: u64,
    seq: u32,
}

static LOGGER: OnceLock<Mutex<Option<LoggerState>>> = OnceLock::new();
static DEBUG_ENABLED: AtomicBool = AtomicBool::new(false);
static INITIALIZED: AtomicBool = AtomicBool::new(false);

fn sanitize_env_dir(raw: Option<std::ffi::OsString>) -> Option<PathBuf> {
    let raw = raw?;
    let text = raw.to_str()?.trim();
    if text.is_empty() || text.chars().any(char::is_control) {
        return None;
    }
    let path = Path::new(text);
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return None;
    }
    Some(path.to_path_buf())
}

pub fn log_dir() -> Option<PathBuf> {
    if let Some(override_dir) = sanitize_env_dir(std::env::var_os("STREAM_LOG_DIR")) {
        return Some(override_dir);
    }
    if cfg!(target_os = "macos") {
        let home = std::env::var_os("HOME")?;
        return Some(
            PathBuf::from(home)
                .join("Library")
                .join("Logs")
                .join("Stream"),
        );
    }
    if cfg!(windows) {
        let local = std::env::var_os("LOCALAPPDATA")?;
        return Some(PathBuf::from(local).join("Stream").join("logs"));
    }
    let home = std::env::var_os("HOME")?;
    Some(
        PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("stream")
            .join("logs"),
    )
}

pub fn ensure_log_dir() -> std::io::Result<PathBuf> {
    let dir = log_dir().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "diretório de logs indisponível",
        )
    })?;
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn env_debug_enabled() -> bool {
    matches!(
        std::env::var("STREAM_DEBUG_LOG").ok().as_deref(),
        Some("1" | "true" | "TRUE" | "yes")
    )
}

fn settings_debug_enabled() -> bool {
    let base = std::env::var_os(if cfg!(windows) {
        "LOCALAPPDATA"
    } else {
        "HOME"
    });
    let Some(base) = base else {
        return false;
    };
    let path = PathBuf::from(base).join("stream").join("settings.json");
    let Ok(bytes) = fs::read(path) else {
        return false;
    };
    serde_json::from_slice::<serde_json::Value>(&bytes)
        .ok()
        .and_then(|v| v.get("debug_logs").and_then(serde_json::Value::as_bool))
        .unwrap_or(false)
}

fn sanitize_role(role: &str) -> String {
    let clean: String = role
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(24)
        .collect();
    if clean.is_empty() {
        "app".to_owned()
    } else {
        clean.to_ascii_lowercase()
    }
}

fn unix_secs_ms() -> (u64, u32) {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    (dur.as_secs(), dur.subsec_millis())
}

fn format_timestamp() -> String {
    let (secs, ms) = unix_secs_ms();
    // Civil date/time from unix seconds (Howard Hinnant's algorithm, UTC).
    let days = (secs / 86_400) as i64;
    let tod = secs % 86_400;
    let hour = tod / 3600;
    let min = (tod % 3600) / 60;
    let sec = tod % 60;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{min:02}:{sec:02}.{ms:03}Z")
}

pub(crate) fn file_timestamp() -> String {
    let (secs, _) = unix_secs_ms();
    let days = (secs / 86_400) as i64;
    let tod = secs % 86_400;
    let hour = tod / 3600;
    let min = (tod % 3600) / 60;
    let sec = tod % 60;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    format!("{year:04}{m:02}{d:02}-{hour:02}{min:02}{sec:02}")
}

fn open_new_file(dir: &Path, role: &str, seq: u32) -> std::io::Result<(PathBuf, File)> {
    fs::create_dir_all(dir)?;
    let pid = std::process::id();
    let ts = file_timestamp();
    let name = if seq == 0 {
        format!("session-{role}-{ts}-{pid}.log")
    } else {
        format!("session-{role}-{ts}-{pid}-{seq}.log")
    };
    let path = dir.join(name);
    let file = OpenOptions::new().create(true).append(true).open(&path)?;
    Ok((path, file))
}

pub fn prune_logs(dir: &Path, max_files: usize, max_total_bytes: u64, keep: Option<&Path>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, SystemTime, u64)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.starts_with("session-") || !name.ends_with(".log") {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let mtime = meta.modified().unwrap_or(UNIX_EPOCH);
        files.push((path, mtime, meta.len()));
    }
    // Sort oldest first; tie-break by filename for deterministic tests.
    files.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));

    let mut total_bytes: u64 = files.iter().map(|(_, _, len)| *len).sum();
    let mut remaining = files.len();

    for (path, _, len) in files {
        if remaining <= max_files && total_bytes <= max_total_bytes {
            break;
        }
        if keep.is_some_and(|k| k == path) {
            continue;
        }
        if fs::remove_file(&path).is_ok() {
            remaining = remaining.saturating_sub(1);
            total_bytes = total_bytes.saturating_sub(len);
        }
    }
}

pub fn init(role: &str, debug: bool) {
    let effective_debug = debug || env_debug_enabled();
    DEBUG_ENABLED.store(effective_debug, Ordering::Relaxed);
    INITIALIZED.store(true, Ordering::Relaxed);
    let slot = LOGGER.get_or_init(|| Mutex::new(None));
    let Ok(mut guard) = slot.lock() else {
        return;
    };
    if guard.is_some() {
        return;
    }
    let Some(dir) = log_dir() else {
        return;
    };
    let clean_role = sanitize_role(role);
    let Ok((path, mut file)) = open_new_file(&dir, &clean_role, 0) else {
        return;
    };
    prune_logs(&dir, MAX_LOG_FILES, MAX_TOTAL_BYTES, Some(&path));
    let header = format!(
        "{} [INFO] [session_log] started role={} pid={} debug={} os={}\n",
        format_timestamp(),
        clean_role,
        std::process::id(),
        effective_debug,
        std::env::consts::OS
    );
    let written = if file.write_all(header.as_bytes()).is_ok() {
        let _ = file.flush();
        header.len() as u64
    } else {
        0
    };
    *guard = Some(LoggerState {
        role: clean_role,
        dir,
        path,
        file,
        bytes_written: written,
        seq: 0,
    });
}

fn ensure_initialized() {
    if !INITIALIZED.load(Ordering::Relaxed) {
        let debug = env_debug_enabled() || settings_debug_enabled();
        init("session", debug);
    }
}

pub fn is_debug() -> bool {
    if !INITIALIZED.load(Ordering::Relaxed) {
        return env_debug_enabled() || settings_debug_enabled();
    }
    DEBUG_ENABLED.load(Ordering::Relaxed)
}

fn write_record(level: &str, component: &str, message: &str) {
    if level == "DEBUG" && !is_debug() {
        return;
    }
    ensure_initialized();
    let Some(slot) = LOGGER.get() else {
        return;
    };
    let Ok(mut guard) = slot.lock() else {
        return;
    };
    let Some(state) = guard.as_mut() else {
        return;
    };
    let clean = redact(message);
    let line = format!(
        "{} [{}] [{}] {}\n",
        format_timestamp(),
        level,
        component,
        clean.trim_end_matches(['\r', '\n'])
    );
    if state.bytes_written + line.len() as u64 > MAX_SINGLE_FILE_BYTES {
        state.seq = state.seq.saturating_add(1);
        if let Ok((new_path, new_file)) = open_new_file(&state.dir, &state.role, state.seq) {
            state.path = new_path;
            state.file = new_file;
            state.bytes_written = 0;
            prune_logs(
                &state.dir,
                MAX_LOG_FILES,
                MAX_TOTAL_BYTES,
                Some(&state.path),
            );
        }
    }
    if state.file.write_all(line.as_bytes()).is_ok() {
        let _ = state.file.flush();
        state.bytes_written += line.len() as u64;
    }
}

pub fn info(component: &str, msg: &str) {
    write_record("INFO", component, msg);
}

pub fn warn(component: &str, msg: &str) {
    write_record("WARN", component, msg);
}

pub fn error(component: &str, msg: &str) {
    write_record("ERROR", component, msg);
}

pub fn debug(component: &str, msg: &str) {
    write_record("DEBUG", component, msg);
}

const KEY_STDERR_TOKENS: &[&str] = &[
    "capture_mode",
    "native_nvenc",
    "VideoToolbox",
    "player_stats",
    "VT ",
    "Metal ",
    "session_error",
    "fallback",
    "permission",
    "timeout",
    "adapt_kbps",
    "rfd_send_timeout",
    "first_frame",
    "CAPTURE_ERROR",
    "INPUT_ERROR",
    "capture_status",
    "capture_seed",
    "capture_clamped",
    "player_decoder_failed",
    "player_video_timeout",
    "vt_fallback",
    "av1_decode",
    "direct_vt",
    "direct_dxgi",
    "gpu_priority",
    "virtual_display",
    "zero_copy_dxgi",
    "detected_encoder",
    "host-error",
    "capture-failed",
    "permission-missing",
    "error",
    "failed",
    "denied",
    "warning",
];

pub fn should_record_stderr(line: &str, debug_mode: bool) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return false;
    }
    if debug_mode {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    KEY_STDERR_TOKENS.iter().any(|tok| {
        if tok.chars().any(|c| c.is_ascii_uppercase()) {
            trimmed.contains(tok) || lower.contains(&tok.to_ascii_lowercase())
        } else {
            lower.contains(tok)
        }
    })
}

pub fn record_stderr_line(source: &str, line: &str) {
    let debug_mode = is_debug();
    if !should_record_stderr(line, debug_mode) {
        return;
    }
    let level = if line.contains("ERROR")
        || line.contains("session_error")
        || line.contains("failed")
        || line.contains("denied")
    {
        "WARN"
    } else if debug_mode && !should_record_stderr(line, false) {
        "DEBUG"
    } else {
        "INFO"
    };
    write_record(level, &format!("stderr:{source}"), line);
}

fn looks_like_secret_token(word: &str) -> bool {
    let stripped =
        word.trim_matches(|c: char| matches!(c, '"' | '\'' | ',' | ';' | ')' | '(' | '[' | ']'));
    if stripped.len() <= 32 {
        return false;
    }
    // Preserve obvious filesystem paths like /Users/foo/... or C:\Users\...
    if stripped.starts_with('/')
        || stripped.starts_with("~/")
        || (stripped.len() > 2 && stripped.as_bytes()[1] == b':')
        || stripped.contains('\\')
    {
        return false;
    }
    // Preserve key=value diagnostic entries unless value itself is a secret token (handled separately).
    if stripped.contains('=') && !stripped.ends_with('=') && !stripped.ends_with("==") {
        return false;
    }
    // Preserve dot-separated identifiers that don't look like cert.key base64 blobs.
    if let Some((a, b)) = stripped.split_once('.') {
        if a.len() >= 16
            && b.len() >= 16
            && a.bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'/' | b'-' | b'_' | b'='))
            && b.bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'/' | b'-' | b'_' | b'='))
        {
            return true;
        }
        return false;
    }
    // Pure hex string > 32 chars (e.g. keys, hashes, tokens).
    if stripped.bytes().all(|c| c.is_ascii_hexdigit()) {
        return true;
    }
    // Base64 / URL-safe base64 token > 32 chars with at least digits + letters.
    let all_b64 = stripped
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'/' | b'-' | b'_' | b'='));
    let has_digit = stripped.bytes().any(|c| c.is_ascii_digit());
    let has_alpha = stripped.bytes().any(|c| c.is_ascii_alphabetic());
    all_b64 && has_digit && has_alpha && !stripped.contains("://")
}

/// Redacts passwords, PINs, invites, pairing tokens, bearer auth, clipboard payloads, and long keys.
pub fn redact(text: &str) -> String {
    let trimmed_lower = text.trim_start().to_ascii_lowercase();
    if trimmed_lower.starts_with("clipboard:")
        || trimmed_lower.starts_with("clipboard=")
        || trimmed_lower.starts_with("text-sync ")
    {
        return "[REDACTED_CLIPBOARD]".to_owned();
    }

    let mut out = Vec::new();
    let tokens: Vec<&str> = text.split_whitespace().collect();
    let mut i = 0;
    while i < tokens.len() {
        let tok = tokens[i];
        let lower = tok.to_ascii_lowercase();

        // stream://<addr>/<secret_token>
        if lower.starts_with("stream://") {
            if let Some(rest) = tok.strip_prefix("stream://") {
                if let Some((addr, _)) = rest.split_once('/') {
                    out.push(format!("stream://{addr}/[REDACTED]"));
                } else {
                    out.push("stream://[REDACTED]".to_owned());
                }
            } else {
                out.push("stream://[REDACTED]".to_owned());
            }
            i += 1;
            continue;
        }

        // pw:<password>
        if lower.starts_with("pw:") {
            out.push("pw:[REDACTED]".to_owned());
            i += 1;
            continue;
        }

        // Space-separated sensitive keywords: "pin 1234", "pin-view 1234", "Bearer xyz", "password xyz", "pairing xyz", "invite xyz"
        if matches!(
            lower.as_str(),
            "pin"
                | "pin-view"
                | "bearer"
                | "password"
                | "senha"
                | "pairing"
                | "invite"
                | "token"
                | "secret"
        ) && i + 1 < tokens.len()
        {
            out.push(tok.to_owned());
            out.push("[REDACTED]".to_owned());
            i += 2;
            continue;
        }

        // Key=Value or Key:Value sensitive pairs
        if let Some((k, v)) = tok.split_once('=').or_else(|| tok.split_once(':')) {
            let kl = k.to_ascii_lowercase();
            let sep = if tok.as_bytes()[k.len()] == b'=' {
                '='
            } else {
                ':'
            };
            if matches!(
                kl.as_str(),
                "pin"
                    | "password"
                    | "passwd"
                    | "pass"
                    | "senha"
                    | "token"
                    | "secret"
                    | "key"
                    | "invite"
                    | "pairing"
                    | "authorization"
                    | "clipboard"
            ) {
                if v.is_empty() && i + 1 < tokens.len() {
                    if kl == "authorization"
                        && tokens[i + 1].eq_ignore_ascii_case("bearer")
                        && i + 2 < tokens.len()
                    {
                        out.push(format!("{k}{sep}"));
                        out.push(tokens[i + 1].to_owned());
                        out.push("[REDACTED]".to_owned());
                        i += 3;
                    } else {
                        out.push(format!("{k}{sep}"));
                        out.push("[REDACTED]".to_owned());
                        i += 2;
                    }
                } else {
                    out.push(format!("{k}{sep}[REDACTED]"));
                    i += 1;
                }
                continue;
            }
            if looks_like_secret_token(v) {
                out.push(format!("{k}{sep}[REDACTED]"));
                i += 1;
                continue;
            }
        }

        if looks_like_secret_token(tok) {
            out.push("[REDACTED]".to_owned());
        } else {
            out.push(tok.to_owned());
        }
        i += 1;
    }
    out.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_secrets_pins_passwords_invites_and_preserves_diagnostics() {
        assert_eq!(redact("pin 4829"), "pin [REDACTED]");
        assert_eq!(redact("pin-view 1234"), "pin-view [REDACTED]");
        assert_eq!(redact("password=supersecret123"), "password=[REDACTED]");
        assert_eq!(redact("senha=minhasenha"), "senha=[REDACTED]");
        assert_eq!(redact("pw:guest-pass-1234"), "pw:[REDACTED]");
        assert_eq!(
            redact("Authorization: Bearer abc123xyz"),
            "Authorization: Bearer [REDACTED]"
        );
        assert_eq!(
            redact(
                "link stream://192.168.1.50:4343/AAAAbbbbCCCCddddEEEEffff11112222.3333444455556666"
            ),
            "link stream://192.168.1.50:4343/[REDACTED]"
        );
        assert_eq!(
            redact("pairing a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2"),
            "pairing [REDACTED]"
        );
        assert_eq!(
            redact("raw_token a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4"),
            "raw_token [REDACTED]"
        );
        assert_eq!(redact("clipboard: my private text"), "[REDACTED_CLIPBOARD]");
        // Safe diagnostic lines remain intact!
        let diag =
            "capture_mode=direct_dxgi source_size=1920x1080 target_size=1920x1080 codec=hevc_nvenc";
        assert_eq!(redact(diag), diag);
        let path_diag = "opened /Users/alice/Library/Logs/Stream/session-host.log";
        assert_eq!(redact(path_diag), path_diag);
    }

    #[test]
    fn normal_vs_debug_stderr_filtering() {
        assert!(should_record_stderr("capture_mode=direct_dxgi", false));
        assert!(should_record_stderr(
            "native_nvenc=1 codec=hevc_nvenc",
            false
        ));
        assert!(should_record_stderr("VideoToolbox decoded=120", false));
        assert!(should_record_stderr(
            "player_stats span_s=60.0 decoded=3600",
            false
        ));
        assert!(should_record_stderr(
            "VT formatDesc failed status=-12911",
            false
        ));
        assert!(should_record_stderr("session_error: peer timeout", false));
        assert!(should_record_stderr(
            "adapt_kbps=8000 motivo=estavel",
            false
        ));
        assert!(should_record_stderr(
            "rfd_send_timeout keyframe=true",
            false
        ));
        assert!(should_record_stderr(
            "first_frame_rendered=1 size=1920x1080",
            false
        ));
        assert!(!should_record_stderr("random chatty frame tick 42", false));
        assert!(should_record_stderr("random chatty frame tick 42", true));
        assert!(!should_record_stderr("   ", true));
    }

    #[test]
    fn rotates_and_prunes_oldest_log_files_by_count_and_bytes() {
        let dir = std::env::temp_dir().join(format!(
            "stream-session-log-test-{}-{}",
            std::process::id(),
            rand::random::<u64>()
        ));
        fs::create_dir_all(&dir).unwrap();
        for i in 0..25 {
            let p = dir.join(format!("session-host-20260101-{i:06}-1.log"));
            fs::write(&p, vec![b'x'; 1024]).unwrap();
        }
        prune_logs(&dir, 20, 10 * 1024 * 1024, None);
        let mut names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names.len(), 20);
        assert!(names.first().unwrap().contains("000005"));

        // Now prune by total bytes (keep at most 5 KB).
        prune_logs(&dir, 20, 5 * 1024, None);
        let remaining: usize = fs::read_dir(&dir).unwrap().count();
        assert_eq!(remaining, 5);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sanitize_env_dir_rejects_traversal_and_resolves_default_dir() {
        assert!(sanitize_env_dir(Some("../evil".into())).is_none());
        assert!(sanitize_env_dir(Some("bad\ndir".into())).is_none());
        assert!(sanitize_env_dir(Some("   ".into())).is_none());
        assert_eq!(
            sanitize_env_dir(Some("/tmp/stream-logs".into())),
            Some(PathBuf::from("/tmp/stream-logs"))
        );
        assert!(log_dir().is_some());
    }
}
