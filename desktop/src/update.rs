//! Ed25519 signed update manifests compatible with macos/Update.swift.
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path};
use std::time::{SystemTime, UNIX_EPOCH};
use subtle::ConstantTimeEq;

pub const DEFAULT_ARCHIVE: &str = "Stream-Windows-x64.zip";

const PRODUCT: &str = "local.stream.desktop";
const KEY_BYTES: usize = 32;
const SIGNATURE_BYTES: usize = 64;
const MAX_MANIFEST_BYTES: usize = 4096;
const MAX_ARCHIVE_BYTES: usize = 256 << 20;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    schema: u32,
    product: String,
    channel: String,
    build: u64,
    expires: i64,
    sha256: String,
}

fn now_unix() -> Result<i64> {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("relógio do sistema inválido")?
        .as_secs();
    i64::try_from(secs).context("timestamp Unix fora do intervalo")
}

fn validate_channel(channel: &str) -> Result<()> {
    ensure!(
        matches!(channel, "beta" | "stable"),
        "canal inválido: use beta ou stable"
    );
    Ok(())
}

fn validate_archive_name(name: &str) -> Result<()> {
    let mut comps = Path::new(name).components();
    match (comps.next(), comps.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => anyhow::bail!("nome de pacote inválido"),
    }
}

fn reject_reparse_point(meta: &fs::Metadata) -> Result<()> {
    ensure!(!meta.file_type().is_symlink(), "link simbólico recusado");
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        ensure!(
            meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
            "reparse point recusado"
        );
    }
    Ok(())
}

fn assert_safe_dir(path: &Path) -> Result<()> {
    let meta =
        fs::symlink_metadata(path).with_context(|| format!("pasta ausente: {}", path.display()))?;
    reject_reparse_point(&meta)?;
    ensure!(meta.file_type().is_dir(), "caminho deve ser uma pasta");
    Ok(())
}

fn read_bounded_file(path: &Path, max: usize, exact: Option<usize>) -> Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path)
        .with_context(|| format!("arquivo ausente: {}", path.display()))?;
    reject_reparse_point(&meta)?;
    ensure!(meta.file_type().is_file(), "arquivo regular esperado");
    ensure!(meta.len() <= max as u64, "arquivo excede o tamanho máximo");
    let file = File::open(path)?;
    let mut buf = Vec::with_capacity(meta.len() as usize);
    file.take((max + 1) as u64).read_to_end(&mut buf)?;
    ensure!(
        !buf.is_empty() && buf.len() <= max,
        "tamanho de arquivo inválido"
    );
    if let Some(req) = exact {
        ensure!(buf.len() == req, "tamanho exato de arquivo inválido");
    }
    Ok(buf)
}

fn hash_archive(path: &Path) -> Result<[u8; 32]> {
    let meta = fs::symlink_metadata(path)
        .with_context(|| format!("pacote ausente: {}", path.display()))?;
    reject_reparse_point(&meta)?;
    ensure!(
        meta.file_type().is_file(),
        "pacote deve ser arquivo regular"
    );
    ensure!(
        meta.len() > 0 && meta.len() <= MAX_ARCHIVE_BYTES as u64,
        "tamanho de pacote inválido"
    );
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65536];
    let mut total: u64 = 0;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        ensure!(
            total <= MAX_ARCHIVE_BYTES as u64,
            "pacote excede o limite de 256 MiB"
        );
        hasher.update(&buf[..n]);
    }
    ensure!(total > 0, "pacote vazio");
    Ok(hasher.finalize().into())
}

fn write_atomic(path: &Path, bytes: &[u8], secret: bool) -> Result<()> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        reject_reparse_point(&meta)?;
        ensure!(meta.file_type().is_file(), "destino deve ser um arquivo");
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    assert_safe_dir(parent)?;

    let mut suffix = [0u8; 8];
    SystemRandom::new()
        .fill(&mut suffix)
        .map_err(|_| anyhow::anyhow!("falha ao gerar nome temporário"))?;
    let hex: String = suffix.iter().map(|b| format!("{b:02x}")).collect();
    let tmp = parent.join(format!(".stream-tmp-{hex}"));

    let result = (|| -> Result<()> {
        let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        #[cfg(unix)]
        if secret {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
        }
        #[cfg(not(unix))]
        let _ = secret;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)?;
        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Generate a raw 32-byte Ed25519 private seed and 32-byte raw public key.
pub fn keygen(priv_path: &Path, pub_path: &Path) -> Result<()> {
    let mut seed = [0u8; KEY_BYTES];
    SystemRandom::new()
        .fill(&mut seed)
        .map_err(|_| anyhow::anyhow!("falha de entropia"))?;
    let pair = Ed25519KeyPair::from_seed_unchecked(&seed)
        .map_err(|_| anyhow::anyhow!("falha ao construir chave Ed25519"))?;
    write_atomic(priv_path, &seed, true)?;
    write_atomic(pub_path, pair.public_key().as_ref(), false)?;
    Ok(())
}

/// Sign `archive_name` inside `folder` using the raw 32-byte Ed25519 seed on stdin.
pub fn sign(
    folder: &Path,
    channel: &str,
    build: u64,
    expires: i64,
    archive_name: &str,
) -> Result<()> {
    let mut seed = Vec::with_capacity(KEY_BYTES + 1);
    std::io::stdin()
        .lock()
        .take((KEY_BYTES + 1) as u64)
        .read_to_end(&mut seed)?;
    sign_with_seed_at(
        folder,
        channel,
        build,
        expires,
        archive_name,
        &seed,
        now_unix()?,
    )
}

fn sign_with_seed_at(
    folder: &Path,
    channel: &str,
    build: u64,
    expires: i64,
    archive_name: &str,
    seed: &[u8],
    now: i64,
) -> Result<()> {
    assert_safe_dir(folder)?;
    validate_channel(channel)?;
    validate_archive_name(archive_name)?;
    ensure!(build > 0, "build deve ser maior que zero");
    ensure!(expires > now, "validade deve ser futura");
    ensure!(
        seed.len() == KEY_BYTES,
        "chave privada deve ter exatamente 32 bytes"
    );

    let pair = Ed25519KeyPair::from_seed_unchecked(seed)
        .map_err(|_| anyhow::anyhow!("chave privada Ed25519 inválida"))?;
    let digest = hash_archive(&folder.join(archive_name))?;
    let manifest = Manifest {
        schema: 1,
        product: PRODUCT.to_string(),
        channel: channel.to_string(),
        build,
        expires,
        sha256: STANDARD.encode(digest),
    };
    let payload = serde_json::to_vec(&manifest)?;
    ensure!(
        payload.len() <= MAX_MANIFEST_BYTES,
        "manifesto excede 4096 bytes"
    );
    let sig = pair.sign(&payload);
    ensure!(
        sig.as_ref().len() == SIGNATURE_BYTES,
        "assinatura com tamanho inesperado"
    );

    write_atomic(&folder.join("Stream.json"), &payload, false)?;
    write_atomic(&folder.join("Stream.sig"), sig.as_ref(), false)?;
    Ok(())
}

/// Verify `Stream.json`, `Stream.sig`, and `archive_name` inside `folder`, returning `build`.
pub fn verify(
    folder: &Path,
    channel: &str,
    pub_key_path: &Path,
    current_build: u64,
    archive_name: &str,
) -> Result<u64> {
    verify_at(
        folder,
        channel,
        pub_key_path,
        current_build,
        archive_name,
        now_unix()?,
    )
}

fn verify_at(
    folder: &Path,
    channel: &str,
    pub_key_path: &Path,
    current_build: u64,
    archive_name: &str,
    now: i64,
) -> Result<u64> {
    assert_safe_dir(folder)?;
    validate_channel(channel)?;
    validate_archive_name(archive_name)?;

    let pub_bytes = read_bounded_file(pub_key_path, KEY_BYTES, Some(KEY_BYTES))?;
    let manifest_bytes = read_bounded_file(&folder.join("Stream.json"), MAX_MANIFEST_BYTES, None)?;
    let sig_bytes = read_bounded_file(
        &folder.join("Stream.sig"),
        SIGNATURE_BYTES,
        Some(SIGNATURE_BYTES),
    )?;

    UnparsedPublicKey::new(&ED25519, &pub_bytes)
        .verify(&manifest_bytes, &sig_bytes)
        .map_err(|_| anyhow::anyhow!("assinatura do manifesto inválida"))?;

    let manifest: Manifest =
        serde_json::from_slice(&manifest_bytes).context("manifesto JSON inválido")?;
    ensure!(manifest.schema == 1, "esquema de manifesto inválido");
    ensure!(manifest.product == PRODUCT, "produto do manifesto inválido");
    ensure!(manifest.channel == channel, "canal do manifesto divergente");
    ensure!(manifest.expires > now, "manifesto expirado");
    ensure!(
        manifest.build > current_build,
        "build do manifesto não é superior ao atual"
    );

    let expected_sha = STANDARD
        .decode(&manifest.sha256)
        .context("sha256 do manifesto inválido")?;
    ensure!(expected_sha.len() == 32, "sha256 com tamanho inválido");
    let actual_sha = hash_archive(&folder.join(archive_name))?;
    ensure!(
        bool::from(expected_sha.as_slice().ct_eq(&actual_sha)),
        "hash do pacote divergente"
    );

    Ok(manifest.build)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let mut rng = [0u8; 6];
            SystemRandom::new().fill(&mut rng).unwrap();
            let hex: String = rng.iter().map(|b| format!("{b:02x}")).collect();
            let path = std::env::temp_dir().join(format!("stream-update-test-{name}-{hex}"));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn setup_signed(dir: &Path, channel: &str, build: u64, expires: i64, now: i64) -> PathBuf {
        let priv_path = dir.join("release.key");
        let pub_path = dir.join("release.pub");
        keygen(&priv_path, &pub_path).unwrap();
        let seed = fs::read(&priv_path).unwrap();
        fs::write(dir.join(DEFAULT_ARCHIVE), b"PK\x03\x04test-archive-payload").unwrap();
        sign_with_seed_at(dir, channel, build, expires, DEFAULT_ARCHIVE, &seed, now).unwrap();
        pub_path
    }

    #[test]
    fn valid_sign_and_verify() {
        let tmp = TempDir::new("valid");
        let now = 1_700_000_000;
        let pub_path = setup_signed(&tmp.0, "beta", 2, now + 3600, now);

        let raw: serde_json::Value =
            serde_json::from_slice(&fs::read(tmp.0.join("Stream.json")).unwrap()).unwrap();
        assert_eq!(raw["schema"], 1);
        assert_eq!(raw["product"], "local.stream.desktop");
        assert_eq!(raw["channel"], "beta");
        assert_eq!(raw["build"], 2);

        let verified = verify_at(&tmp.0, "beta", &pub_path, 1, DEFAULT_ARCHIVE, now).unwrap();
        assert_eq!(verified, 2);
    }

    #[test]
    fn rejects_wrong_key() {
        let tmp = TempDir::new("wrong-key");
        let now = 1_700_000_000;
        let _pub_path = setup_signed(&tmp.0, "beta", 2, now + 3600, now);
        let other_priv = tmp.0.join("other.key");
        let other_pub = tmp.0.join("other.pub");
        keygen(&other_priv, &other_pub).unwrap();

        assert!(verify_at(&tmp.0, "beta", &other_pub, 1, DEFAULT_ARCHIVE, now).is_err());
    }

    #[test]
    fn rejects_tampered_manifest_and_unknown_fields() {
        let tmp = TempDir::new("tamper-manifest");
        let now = 1_700_000_000;
        let pub_path = setup_signed(&tmp.0, "stable", 5, now + 3600, now);

        let manifest_path = tmp.0.join("Stream.json");
        let mut bytes = fs::read(&manifest_path).unwrap();
        bytes[0] ^= 1;
        fs::write(&manifest_path, &bytes).unwrap();
        assert!(verify_at(&tmp.0, "stable", &pub_path, 4, DEFAULT_ARCHIVE, now).is_err());

        // Re-sign manually with an extra JSON field to confirm deny_unknown_fields.
        let seed = fs::read(tmp.0.join("release.key")).unwrap();
        let pair = Ed25519KeyPair::from_seed_unchecked(&seed).unwrap();
        let digest = hash_archive(&tmp.0.join(DEFAULT_ARCHIVE)).unwrap();
        let bad_json = format!(
            r#"{{"schema":1,"product":"local.stream.desktop","channel":"stable","build":5,"expires":{},"sha256":"{}","extra":true}}"#,
            now + 3600,
            STANDARD.encode(digest)
        );
        fs::write(&manifest_path, bad_json.as_bytes()).unwrap();
        fs::write(
            tmp.0.join("Stream.sig"),
            pair.sign(bad_json.as_bytes()).as_ref(),
        )
        .unwrap();
        assert!(verify_at(&tmp.0, "stable", &pub_path, 4, DEFAULT_ARCHIVE, now).is_err());
    }

    #[test]
    fn rejects_tampered_archive() {
        let tmp = TempDir::new("tamper-zip");
        let now = 1_700_000_000;
        let pub_path = setup_signed(&tmp.0, "beta", 2, now + 3600, now);

        let zip_path = tmp.0.join(DEFAULT_ARCHIVE);
        let mut data = fs::read(&zip_path).unwrap();
        data[4] ^= 0xff;
        fs::write(&zip_path, &data).unwrap();
        assert!(verify_at(&tmp.0, "beta", &pub_path, 1, DEFAULT_ARCHIVE, now).is_err());
    }

    #[test]
    fn rejects_wrong_channel() {
        let tmp = TempDir::new("wrong-channel");
        let now = 1_700_000_000;
        let pub_path = setup_signed(&tmp.0, "beta", 2, now + 3600, now);
        assert!(verify_at(&tmp.0, "stable", &pub_path, 1, DEFAULT_ARCHIVE, now).is_err());
    }

    #[test]
    fn rejects_expired_manifest() {
        let tmp = TempDir::new("expired");
        let now = 1_700_000_000;
        let pub_path = setup_signed(&tmp.0, "beta", 2, now + 10, now);
        assert!(verify_at(&tmp.0, "beta", &pub_path, 1, DEFAULT_ARCHIVE, now + 10).is_err());
        assert!(verify_at(&tmp.0, "beta", &pub_path, 1, DEFAULT_ARCHIVE, now + 100).is_err());
    }

    #[test]
    fn rejects_downgrade_or_replay() {
        let tmp = TempDir::new("downgrade");
        let now = 1_700_000_000;
        let pub_path = setup_signed(&tmp.0, "stable", 2, now + 3600, now);
        assert!(verify_at(&tmp.0, "stable", &pub_path, 2, DEFAULT_ARCHIVE, now).is_err());
        assert!(verify_at(&tmp.0, "stable", &pub_path, 3, DEFAULT_ARCHIVE, now).is_err());
    }

    #[test]
    fn rejects_invalid_and_oversized_keys_or_manifests() {
        let tmp = TempDir::new("invalid-sizes");
        let now = 1_700_000_000;
        let pub_path = setup_signed(&tmp.0, "beta", 2, now + 3600, now);

        // Wrong seed length on sign
        assert!(
            sign_with_seed_at(
                &tmp.0,
                "beta",
                3,
                now + 3600,
                DEFAULT_ARCHIVE,
                &[1u8; 31],
                now
            )
            .is_err()
        );
        assert!(
            sign_with_seed_at(
                &tmp.0,
                "beta",
                3,
                now + 3600,
                DEFAULT_ARCHIVE,
                &[1u8; 33],
                now
            )
            .is_err()
        );

        // Invalid public key lengths
        let short_pub = tmp.0.join("short.pub");
        fs::write(&short_pub, [0u8; 31]).unwrap();
        assert!(verify_at(&tmp.0, "beta", &short_pub, 1, DEFAULT_ARCHIVE, now).is_err());

        let long_pub = tmp.0.join("long.pub");
        fs::write(&long_pub, [0u8; 33]).unwrap();
        assert!(verify_at(&tmp.0, "beta", &long_pub, 1, DEFAULT_ARCHIVE, now).is_err());

        // Oversized manifest
        let seed = fs::read(tmp.0.join("release.key")).unwrap();
        let pair = Ed25519KeyPair::from_seed_unchecked(&seed).unwrap();
        let big_manifest = vec![b' '; MAX_MANIFEST_BYTES + 1];
        fs::write(tmp.0.join("Stream.json"), &big_manifest).unwrap();
        fs::write(tmp.0.join("Stream.sig"), pair.sign(&big_manifest).as_ref()).unwrap();
        assert!(verify_at(&tmp.0, "beta", &pub_path, 1, DEFAULT_ARCHIVE, now).is_err());

        // Path traversal in archive_name
        assert!(verify_at(&tmp.0, "beta", &pub_path, 1, "../evil.zip", now).is_err());
    }
}
