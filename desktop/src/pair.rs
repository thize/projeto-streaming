//! Host-approved per-peer credentials. The exported invitation never contains the server signing key.
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use serde::{Deserialize, Serialize};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Grants {
    View,
    Play,
    Voice,
    Mouse,
    Desktop,
}
impl Grants {
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "view" => Ok(Self::View),
            "play" => Ok(Self::Play),
            "voice" => Ok(Self::Voice),
            _ => anyhow::bail!("perfil inválido"),
        }
    }
    pub fn input(self) -> bool {
        matches!(self, Self::Play | Self::Voice)
    }
    pub fn microphone(self) -> bool {
        self == Self::Voice
    }
}
pub const PERM_CONTROL: u32 = 1 << 0; // 0x01: mouse, keyboard, gamepad, touch/pen
pub const PERM_CLIPBOARD: u32 = 1 << 1; // 0x02: bidirectional text clipboard (EXT1 TEXT)
pub const PERM_MICROPHONE: u32 = 1 << 2; // 0x04: client mic passthrough
pub const PERM_WEBCAM: u32 = 1 << 3; // 0x08: client webcam passthrough (OBS + preview)
pub const PERM_DISPLAY: u32 = 1 << 4; // 0x10: virtual display & display mode matching
pub const PERM_APPS: u32 = 1 << 5; // 0x20: app library launch/resume/close
pub const PERM_ALL: u32 = 0x3f;

pub fn parse_perms_hex(raw: &str) -> Result<u32> {
    let trimmed = raw.trim();
    let value = if let Some(hex) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        u32::from_str_radix(hex, 16)?
    } else {
        u32::from_str_radix(trimmed, 16)
            .or_else(|_| trimmed.parse::<u32>())
            .context("máscara de permissões inválida")?
    };
    ensure!(value & !PERM_ALL == 0, "permissões inválidas");
    Ok(value)
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Identity {
    pub cert: Vec<u8>,
    pub private: Vec<u8>,
    pub key: [u8; 32],
    pub grants: Grants,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub device_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub perms: Option<u32>,
}
pub fn valid_device_id(raw: &str) -> bool {
    raw.len() == 32 && raw.bytes().all(|b| b.is_ascii_hexdigit())
}
pub fn normalize_device_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    valid_device_id(trimmed).then(|| trimmed.to_ascii_lowercase())
}
impl Identity {
    pub fn default_perms_for(grants: Grants) -> u32 {
        match grants {
            Grants::Desktop | Grants::Mouse => PERM_ALL,
            Grants::Voice => PERM_CONTROL | PERM_MICROPHONE,
            Grants::Play => PERM_CONTROL,
            Grants::View => 0,
        }
    }
    pub fn effective_perms(&self) -> u32 {
        self.perms
            .map_or_else(|| Self::default_perms_for(self.grants), |m| m & PERM_ALL)
    }
    pub fn generate(grants: Grants) -> Result<Self> {
        let id = rcgen::generate_simple_self_signed(vec!["stream.local".into()])?;
        Ok(Self {
            cert: id.cert.der().to_vec(),
            private: id.key_pair.serialize_der(),
            key: rand::random(),
            grants,
            name: String::new(),
            device_id: String::new(),
            perms: None,
        })
    }
    pub fn invitation(&self) -> String {
        format!("{}.{}", B64.encode(&self.cert), B64.encode(self.key))
    }
}
#[cfg(windows)]
pub(crate) fn seal(bytes: &[u8], protect: bool) -> Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};
    ensure!(!bytes.is_empty() && bytes.len() <= 16384);
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // SAFETY: DPAPI borrows input only during this call. Its result is copied before LocalFree.
    unsafe {
        let ok = if protect {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        ensure!(!out.pbData.is_null());
        let result = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData.cast());
        Ok(result)
    }
}
#[cfg(target_os = "linux")]
pub(crate) fn seal(bytes: &[u8], protect: bool) -> Result<Vec<u8>> {
    if protect {
        crate::linux::store(bytes)
    } else {
        crate::linux::load(bytes)
    }
}
#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub(crate) fn seal(_: &[u8], _: bool) -> Result<Vec<u8>> {
    anyhow::bail!("cofre indisponível neste sistema")
}
const HOST_PASSWORD_ACCOUNT: &str = "secret-host-password.bin";
const REVISION_FILE: &str = "revision";
// Also catches a change that left the revision untouched.
const CHECK_TTL: Duration = Duration::from_secs(10);

/// Last full check of the vault, so that an unchanged one is not reopened every second.
#[derive(Default)]
pub struct Checked(Option<(String, Instant)>);
impl Checked {
    pub fn fresh(&self, revision: Option<&str>, now: Instant) -> bool {
        self.0.as_ref().is_some_and(|(seen, at)| {
            revision == Some(seen.as_str()) && now.saturating_duration_since(*at) < CHECK_TTL
        })
    }
    /// `revision` must have been read before the check started.
    pub fn mark(&mut self, revision: Option<String>, now: Instant) {
        self.0 = revision.map(|revision| (revision, now));
    }
}

// The revision is absent while a change is in progress, and a new one is written after it.
struct Writer {
    _lock: std::fs::File,
    revision: Option<PathBuf>,
}
impl Drop for Writer {
    fn drop(&mut self) {
        // Without a revision every check is a full one, so a failed write is safe.
        if let Some(path) = &self.revision {
            let _ = std::fs::write(
                path,
                format!("{:032x}", u128::from_be_bytes(rand::random())),
            );
        }
    }
}

#[derive(Clone)]
pub struct Vault(PathBuf);
impl Vault {
    pub fn local() -> Result<Self> {
        Ok(Self(
            PathBuf::from(
                std::env::var_os(if !cfg!(windows) {
                    "HOME"
                } else {
                    "LOCALAPPDATA"
                })
                .context("cofre indisponível")?,
            )
            .join("stream/peers"),
        ))
    }
    fn path(&self, id: &str, host: bool) -> Result<PathBuf> {
        ensure!(
            (1..=48).contains(&id.len())
                && id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c)),
            "ID inválido"
        );
        let side = if host { "host" } else { "client" };
        Ok(self
            .0
            .join(format!("{side}-{}.bin", id.to_ascii_lowercase())))
    }
    #[cfg(target_os = "macos")]
    fn store(&self, id: &str, host: bool, data: &[u8]) -> Result<()> {
        let account = self.path(id, host)?;
        crate::apple::vault("add", account.file_name().unwrap().to_str().unwrap(), data)?;
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    fn store(&self, id: &str, host: bool, data: &[u8]) -> Result<()> {
        use std::io::Write;
        let path = self.path(id, host)?;
        std::fs::create_dir_all(&self.0)?;
        let mut file =
            std::fs::File::create_new(&path).context("ID existente ou cofre inacessível")?;
        let encrypted = seal(data, true).inspect_err(|_| {
            let _ = std::fs::remove_file(&path);
        })?;
        if let Err(error) = file.write_all(&encrypted).and_then(|_| file.sync_all()) {
            drop(file);
            let _ = std::fs::remove_file(&path);
            #[cfg(target_os = "linux")]
            let _ = crate::linux::delete(&encrypted);
            return Err(error.into());
        }
        Ok(())
    }
    #[cfg(target_os = "macos")]
    fn load(&self, id: &str, host: bool) -> Result<Vec<u8>> {
        let account = self.path(id, host)?;
        crate::apple::vault("read", account.file_name().unwrap().to_str().unwrap(), &[])
    }
    #[cfg(not(target_os = "macos"))]
    fn load(&self, id: &str, host: bool) -> Result<Vec<u8>> {
        use std::io::Read;
        let mut buf = Vec::new();
        std::fs::File::open(self.path(id, host)?)?
            .take(16385)
            .read_to_end(&mut buf)?;
        seal(&buf, false)
    }
    /// Changes with every write to the host side. Only macOS keeps one, for its costly vault.
    pub fn revision(&self) -> Option<String> {
        if !cfg!(target_os = "macos") {
            return None;
        }
        std::fs::read_to_string(self.0.join(REVISION_FILE))
            .ok()
            .filter(|revision| revision.len() == 32)
    }
    fn writer(&self) -> Result<Writer> {
        std::fs::create_dir_all(&self.0)?;
        let lock = std::fs::File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.0.join("host.lock"))?;
        lock.try_lock()?;
        let revision = cfg!(target_os = "macos").then(|| self.0.join(REVISION_FILE));
        if let Some(path) = &revision
            && let Err(error) = std::fs::remove_file(path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            return Err(error.into());
        }
        Ok(Writer {
            _lock: lock,
            revision,
        })
    }
    fn summary(&self, id: &str) -> Result<serde_json::Value> {
        use sha2::{Digest, Sha256};
        let host = self.host(id)?;
        let perms = format!("0x{:x}", host.effective_perms());
        let mut obj = serde_json::json!({
            "id": id,
            "profile": host.grants,
            "revision": format!("{:x}", Sha256::digest(host.cert)),
            "perms": perms,
        });
        if !host.name.is_empty() {
            obj["name"] = serde_json::Value::String(host.name);
        }
        Ok(obj)
    }
    pub fn permissions(&self) -> Result<Vec<serde_json::Value>> {
        #[cfg(target_os = "macos")]
        let names: Vec<String> =
            serde_json::from_slice(&crate::apple::vault("list", "host", &[])?)?;
        #[cfg(not(target_os = "macos"))]
        let names: Vec<String> = {
            if !self.0.try_exists()? {
                return Ok(Vec::new());
            }
            let mut items = Vec::new();
            for item in std::fs::read_dir(&self.0)? {
                let item = item?;
                if item.file_type()?.is_file() {
                    items.push(item.file_name().to_string_lossy().into_owned())
                }
            }
            items
        };
        let mut people = Vec::new();
        for file in names {
            if let Some(id) = file
                .strip_prefix("host-")
                .and_then(|s| s.strip_suffix(".bin"))
            {
                people.push(self.summary(id)?);
            }
        }
        people.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
        Ok(people)
    }
    pub fn revoke(&self, id: &str, revision: &str) -> Result<()> {
        let _lock = self.writer()?;
        ensure!(
            self.summary(id)?["revision"] == revision,
            "o pareamento mudou, atualize a lista"
        );
        self.delete(id, true)
    }
    pub fn forget(&self, id: &str, host: bool) -> Result<()> {
        let _lock = if host { Some(self.writer()?) } else { None };
        self.delete(id, host)
    }
    pub fn create(&self, id: &str, g: Grants) -> Result<String> {
        let _lock = self.writer()?;
        let identity = Identity::generate(g)?;
        self.store(id, true, &serde_json::to_vec(&identity)?)?;
        Ok(identity.invitation())
    }
    pub fn save_host(&self, id: &str, identity: &Identity) -> Result<()> {
        let _lock = self.writer()?;
        self.store(id, true, &serde_json::to_vec(identity)?)
    }
    pub fn replace_host(&self, id: &str, identity: &Identity) -> Result<()> {
        let _lock = self.writer()?;
        let path = self.path(id, true)?;
        let account = path.file_name().unwrap().to_str().unwrap();
        self.replace_account(account, &serde_json::to_vec(identity)?)
    }
    pub fn client_device_id(&self) -> Result<String> {
        use std::io::Write;
        if let Ok(val) = std::env::var("STREAM_DEVICE_ID")
            && !val.trim().is_empty()
        {
            return normalize_device_id(&val).context("STREAM_DEVICE_ID inválido");
        }
        let path = self.0.join("client-device-id");
        if let Ok(existing) = std::fs::read_to_string(&path)
            && let Some(id) = normalize_device_id(&existing)
        {
            return Ok(id);
        }
        let id = format!("{:032x}", u128::from_be_bytes(rand::random()));
        std::fs::create_dir_all(&self.0)?;
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&path) {
            Ok(mut file) => {
                if let Err(err) = file.write_all(id.as_bytes()).and_then(|_| file.sync_all()) {
                    drop(file);
                    let _ = std::fs::remove_file(&path);
                    return Err(err.into());
                }
                Ok(id)
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                if let Ok(existing) = std::fs::read_to_string(&path)
                    && let Some(valid) = normalize_device_id(&existing)
                {
                    return Ok(valid);
                }
                let tmp = self
                    .0
                    .join(format!("client-device-id.{}.tmp", rand::random::<u64>()));
                let mut tmp_opts = std::fs::OpenOptions::new();
                tmp_opts.write(true).create_new(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    tmp_opts.mode(0o600);
                }
                let mut file = tmp_opts.open(&tmp)?;
                if let Err(err) = file.write_all(id.as_bytes()).and_then(|_| file.sync_all()) {
                    drop(file);
                    let _ = std::fs::remove_file(&tmp);
                    return Err(err.into());
                }
                drop(file);
                if let Err(err) = std::fs::rename(&tmp, &path) {
                    let _ = std::fs::remove_file(&tmp);
                    return Err(err.into());
                }
                Ok(id)
            }
            Err(err) => Err(err.into()),
        }
    }
    #[cfg(target_os = "macos")]
    fn replace_account(&self, account: &str, data: &[u8]) -> Result<()> {
        let _ = crate::apple::vault("delete", account, &[]);
        crate::apple::vault("add", account, data)?;
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    fn replace_account(&self, account: &str, data: &[u8]) -> Result<()> {
        use std::io::Write;
        std::fs::create_dir_all(&self.0)?;
        let path = self.0.join(account);
        #[cfg(target_os = "linux")]
        let old = std::fs::read(&path).ok();
        let tmp = self
            .0
            .join(format!("{account}.{}.tmp", rand::random::<u64>()));
        let encrypted = seal(data, true)?;
        let mut file = std::fs::File::create_new(&tmp)?;
        if let Err(error) = file.write_all(&encrypted).and_then(|_| file.sync_all()) {
            drop(file);
            let _ = std::fs::remove_file(&tmp);
            #[cfg(target_os = "linux")]
            let _ = crate::linux::delete(&encrypted);
            return Err(error.into());
        }
        drop(file);
        if let Err(error) = std::fs::rename(&tmp, &path) {
            let _ = std::fs::remove_file(&tmp);
            #[cfg(target_os = "linux")]
            let _ = crate::linux::delete(&encrypted);
            return Err(error.into());
        }
        #[cfg(target_os = "linux")]
        if let Some(previous) = old {
            let _ = crate::linux::delete(&previous);
        }
        Ok(())
    }
    pub fn set_permissions(&self, id: &str, revision: &str, mask: u32) -> Result<()> {
        ensure!(mask & !PERM_ALL == 0, "permissões inválidas");
        let _lock = self.writer()?;
        ensure!(
            self.summary(id)?["revision"] == revision,
            "o pareamento mudou, atualize a lista"
        );
        let mut identity = self.host(id)?;
        let clean = mask & PERM_ALL;
        identity.perms = Some(clean);
        if clean & PERM_CONTROL == 0 {
            identity.grants = Grants::View;
        } else if identity.grants == Grants::View {
            identity.grants = Grants::Desktop;
        }
        let path = self.path(id, true)?;
        let account = path.file_name().unwrap().to_str().unwrap();
        self.replace_account(account, &serde_json::to_vec(&identity)?)
    }
    pub fn host(&self, id: &str) -> Result<Identity> {
        Ok(serde_json::from_slice(&self.load(id, true)?)?)
    }
    pub fn import(&self, id: &str, invite: &str) -> Result<()> {
        ensure!(invite.len() <= 4096);
        let (cert, key) = invite.trim().split_once('.').context("convite inválido")?;
        ensure!(B64.decode(key)?.len() == 32);
        rustls::RootCertStore::empty()
            .add(rustls::pki_types::CertificateDer::from(B64.decode(cert)?))?;
        self.store(id, false, invite.trim().as_bytes())
    }
    pub fn import_or_replace(&self, id: &str, invite: &str) -> Result<()> {
        ensure!(invite.len() <= 4096);
        let (cert, key) = invite.trim().split_once('.').context("convite inválido")?;
        ensure!(B64.decode(key)?.len() == 32);
        rustls::RootCertStore::empty()
            .add(rustls::pki_types::CertificateDer::from(B64.decode(cert)?))?;
        let _ = self.delete(id, false);
        self.store(id, false, invite.trim().as_bytes())
    }
    pub fn client(&self, id: &str) -> Result<String> {
        Ok(String::from_utf8(self.load(id, false)?)?)
    }
    #[cfg(target_os = "macos")]
    fn store_raw(&self, account: &str, data: &[u8]) -> Result<()> {
        let _ = crate::apple::vault("delete", account, &[]);
        crate::apple::vault("add", account, data)?;
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    fn store_raw(&self, account: &str, data: &[u8]) -> Result<()> {
        use std::io::Write;
        std::fs::create_dir_all(&self.0)?;
        let path = self.0.join(account);
        #[cfg(target_os = "linux")]
        let old = std::fs::read(&path).ok();
        let tmp = self
            .0
            .join(format!("{account}.{}.tmp", rand::random::<u64>()));
        let encrypted = seal(data, true)?;
        let mut file = std::fs::File::create_new(&tmp)?;
        if let Err(error) = file.write_all(&encrypted).and_then(|_| file.sync_all()) {
            drop(file);
            let _ = std::fs::remove_file(&tmp);
            #[cfg(target_os = "linux")]
            let _ = crate::linux::delete(&encrypted);
            return Err(error.into());
        }
        drop(file);
        if let Err(error) = std::fs::rename(&tmp, &path) {
            let _ = std::fs::remove_file(&tmp);
            #[cfg(target_os = "linux")]
            let _ = crate::linux::delete(&encrypted);
            return Err(error.into());
        }
        #[cfg(target_os = "linux")]
        if let Some(previous) = old {
            let _ = crate::linux::delete(&previous);
        }
        Ok(())
    }
    #[cfg(target_os = "macos")]
    fn load_raw(&self, account: &str) -> Result<Option<Vec<u8>>> {
        crate::apple::vault_optional("read", account, &[])
    }
    #[cfg(not(target_os = "macos"))]
    fn load_raw(&self, account: &str) -> Result<Option<Vec<u8>>> {
        use std::io::Read;
        let path = self.0.join(account);
        let file = match std::fs::File::open(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let mut buf = Vec::new();
        file.take(16385).read_to_end(&mut buf)?;
        Ok(Some(seal(&buf, false)?))
    }
    #[cfg(target_os = "macos")]
    fn delete_raw(&self, account: &str) -> Result<()> {
        crate::apple::vault("delete", account, &[])?;
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    fn delete_raw(&self, account: &str) -> Result<()> {
        let path = self.0.join(account);
        if path.try_exists()? {
            #[cfg(target_os = "linux")]
            crate::linux::delete(&std::fs::read(&path)?)?;
            std::fs::remove_file(path)?;
        }
        Ok(())
    }
    pub fn set_host_password(&self, password: &str) -> Result<()> {
        ensure!(
            stream_access::valid_host_password(password),
            "A senha deve ter de 4 a 128 caracteres sem espaços nas pontas"
        );
        let _lock = self.writer()?;
        self.store_raw(HOST_PASSWORD_ACCOUNT, password.as_bytes())
    }
    pub fn host_password(&self) -> Result<Option<String>> {
        let Some(bytes) = self.load_raw(HOST_PASSWORD_ACCOUNT)? else {
            return Ok(None);
        };
        let pw = String::from_utf8(bytes)?;
        ensure!(
            stream_access::valid_host_password(&pw),
            "senha salva inválida"
        );
        Ok(Some(pw))
    }
    pub fn clear_host_password(&self) -> Result<()> {
        let _lock = self.writer()?;
        self.delete_raw(HOST_PASSWORD_ACCOUNT)
    }
    #[cfg(target_os = "macos")]
    fn delete(&self, id: &str, host: bool) -> Result<()> {
        let account = self.path(id, host)?;
        crate::apple::vault(
            "delete",
            account.file_name().unwrap().to_str().unwrap(),
            &[],
        )?;
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    fn delete(&self, id: &str, host: bool) -> Result<()> {
        let path = self.path(id, host)?;
        if path.try_exists()? {
            #[cfg(target_os = "linux")]
            crate::linux::delete(&std::fs::read(&path)?)?;
            std::fs::remove_file(path)?
        }
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn identity_name_serde_compat_and_password_account_excluded_from_host_prefix() {
    assert!(!HOST_PASSWORD_ACCOUNT.starts_with("host-"));
    let id = Identity::generate(Grants::Desktop).unwrap();
    assert!(id.name.is_empty());
    assert!(id.perms.is_none());
    assert_eq!(id.effective_perms(), PERM_ALL);
    let json = serde_json::to_value(&id).unwrap();
    assert!(json.get("name").is_none());
    assert!(json.get("device_id").is_none());
    assert!(json.get("perms").is_none());
    let decoded: Identity = serde_json::from_value(json).unwrap();
    assert!(decoded.name.is_empty());
    assert!(decoded.device_id.is_empty());
    assert_eq!(decoded.effective_perms(), PERM_ALL);

    let mut named = id;
    named.name = "iPhone de Giovani".into();
    named.device_id = "0123456789abcdef0123456789abcdef".into();
    named.perms = Some(PERM_CONTROL | PERM_CLIPBOARD);
    let named_json = serde_json::to_value(&named).unwrap();
    assert_eq!(named_json["name"], "iPhone de Giovani");
    assert_eq!(named_json["device_id"], "0123456789abcdef0123456789abcdef");
    assert_eq!(named_json["perms"], PERM_CONTROL | PERM_CLIPBOARD);
    let decoded_named: Identity = serde_json::from_value(named_json).unwrap();
    assert_eq!(decoded_named.name, "iPhone de Giovani");
    assert_eq!(decoded_named.device_id, "0123456789abcdef0123456789abcdef");
    assert_eq!(
        decoded_named.effective_perms(),
        PERM_CONTROL | PERM_CLIPBOARD
    );
    assert!(valid_device_id("0123456789abcdef0123456789ABCDEF"));
    assert_eq!(
        normalize_device_id(" 0123456789ABCDEF0123456789abcdef \n"),
        Some("0123456789abcdef0123456789abcdef".into())
    );
    assert!(!valid_device_id("short"));
    assert!(!valid_device_id("0123456789abcdef0123456789abcdeg"));
    assert_eq!(normalize_device_id("invalid"), None);

    let view = Identity::generate(Grants::View).unwrap();
    assert_eq!(view.effective_perms(), 0);
    assert_eq!(parse_perms_hex("0x3f").unwrap(), PERM_ALL);
    assert_eq!(parse_perms_hex("15").unwrap(), 0x15);
    assert_eq!(parse_perms_hex("0").unwrap(), 0);
    assert!(parse_perms_hex("0x40").is_err());
    assert!(parse_perms_hex("0xff").is_err());
    assert!(parse_perms_hex("bad").is_err());
}

#[cfg(test)]
#[test]
fn unchanged_vault_is_not_reopened_for_a_while() {
    let start = Instant::now();
    let at = |secs| start + Duration::from_secs(secs);
    let mut checked = Checked::default();
    assert!(!checked.fresh(Some("a"), start));
    assert!(!checked.fresh(None, start));
    checked.mark(Some("a".into()), start);
    assert!(checked.fresh(Some("a"), at(9)));
    assert!(!checked.fresh(Some("a"), at(10)));
    // A change in progress, a failed write and a finished change all force a full check.
    assert!(!checked.fresh(None, at(1)));
    assert!(!checked.fresh(Some("b"), at(1)));
    checked.mark(None, at(1));
    assert!(!checked.fresh(Some("a"), at(1)));
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn revision_is_absent_during_a_change_and_new_after_it() -> Result<()> {
    let vault = Vault(std::env::temp_dir().join(format!("pair-rev-{}", rand::random::<u64>())));
    assert_eq!(vault.revision(), None);
    drop(vault.writer()?);
    let first = vault.revision();
    assert!(first.is_some());
    let lock = vault.writer()?;
    assert_eq!(vault.revision(), None);
    drop(lock);
    assert!(vault.revision().is_some_and(|next| Some(next) != first));
    std::fs::write(vault.0.join(REVISION_FILE), "partial")?;
    assert_eq!(vault.revision(), None);
    std::fs::remove_dir_all(&vault.0)?;
    Ok(())
}

#[cfg(all(test, windows))]
#[test]
fn protected_pair_roundtrip() {
    let vault = Vault(std::env::temp_dir().join(format!("pair-{}", rand::random::<u64>())));
    assert!(vault.path("../escape", true).is_err());
    let invitation = vault.create("tablet", Grants::View).unwrap();
    assert!(vault.create("TABLET", Grants::Voice).is_err());
    vault.import("local", &invitation).unwrap();
    assert_eq!(vault.client("local").unwrap(), invitation);
    assert!(!vault.host("tablet").unwrap().grants.input());
    assert!(!Grants::Play.microphone());
    let mut stored = std::fs::read(vault.path("local", false).unwrap()).unwrap();
    assert!(
        !stored
            .windows(invitation.len())
            .any(|v| v == invitation.as_bytes())
    );
    stored[0] ^= 1;
    assert!(seal(&stored, false).is_err());
    let list = vault.permissions().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["profile"], "View");
    assert_eq!(list[0]["perms"], "0x0");
    assert_eq!(list[0].as_object().unwrap().len(), 4);
    let revision = list[0]["revision"].as_str().unwrap().to_owned();
    vault
        .set_permissions("tablet", &revision, PERM_CONTROL | PERM_MICROPHONE)
        .unwrap();
    let updated = vault.permissions().unwrap();
    assert_eq!(updated[0]["profile"], "Desktop");
    assert_eq!(updated[0]["perms"], "0x5");
    assert!(vault.set_permissions("tablet", "badrev", 0).is_err());
    vault.forget("tablet", true).unwrap();
    vault.create("tablet", Grants::Play).unwrap();
    assert!(vault.revoke("tablet", &revision).is_err());
    let new = vault.permissions().unwrap();
    vault
        .revoke("tablet", new[0]["revision"].as_str().unwrap())
        .unwrap();
    assert!(vault.permissions().unwrap().is_empty());
    assert!(vault.host("tablet").is_err());
    vault.forget("local", false).unwrap();
    std::fs::remove_file(vault.0.join("host.lock")).unwrap();
    std::fs::remove_dir(vault.0).unwrap();
}

#[cfg(all(test, windows))]
#[test]
fn replace_host_and_client_device_id_persist_and_recover() {
    let vault = Vault(std::env::temp_dir().join(format!("pair-dev-{}", rand::random::<u64>())));
    let mut first = Identity::generate(Grants::Desktop).unwrap();
    first.name = "MacBook Old".into();
    first.device_id = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into();
    let original_key = first.key;
    vault.replace_host("desktop-mouse", &first).unwrap();

    let mut updated = first.clone();
    updated.name = "MacBook New".into();
    updated.key = [0x42; 32];
    updated.perms = Some(PERM_CONTROL | PERM_CLIPBOARD);
    vault.replace_host("desktop-mouse", &updated).unwrap();

    let loaded = vault.host("desktop-mouse").unwrap();
    assert_ne!(loaded.key, original_key);
    assert_eq!(loaded.key, [0x42; 32]);
    assert_eq!(loaded.name, "MacBook New");
    assert_eq!(loaded.device_id, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
    assert_eq!(loaded.effective_perms(), PERM_CONTROL | PERM_CLIPBOARD);

    let dev_id = vault.client_device_id().unwrap();
    assert!(valid_device_id(&dev_id));
    assert_eq!(vault.client_device_id().unwrap(), dev_id);
    assert_eq!(vault.permissions().unwrap().len(), 1);

    std::fs::write(vault.0.join("client-device-id"), "corrupt-value").unwrap();
    let recovered = vault.client_device_id().unwrap();
    assert!(valid_device_id(&recovered));
    assert_ne!(recovered, "corrupt-value");
    assert_eq!(vault.client_device_id().unwrap(), recovered);

    vault.forget("desktop-mouse", true).unwrap();
    let _ = std::fs::remove_dir_all(&vault.0);
}
