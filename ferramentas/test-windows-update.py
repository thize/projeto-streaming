"""Isolated end-to-end test suite for Windows signed updates and atomic rollback."""
from argparse import ArgumentParser
from datetime import datetime, timezone
from hashlib import sha256
from pathlib import Path
from zipfile import ZipFile, ZIP_DEFLATED
import json
import os
import re
import shutil
import subprocess as sp
import sys
import tempfile
import time


ROOT = Path(__file__).resolve().parents[1]
EVIDENCE_PATH = ROOT / "evidencias/windows/update-rollback.json"


def find_stream_exe(explicit: Path | None) -> Path:
    if explicit is not None:
        if not explicit.is_file():
            raise FileNotFoundError(f"stream.exe not found at {explicit}")
        return explicit
    for candidate in (
        ROOT / "target/distribution/stream.exe",
        ROOT / "target/release/stream.exe",
        ROOT / "target/debug/stream.exe",
    ):
        if candidate.is_file():
            return candidate
    raise FileNotFoundError(
        "stream.exe not found in target/distribution, target/release, or target/debug"
    )


def find_powershell() -> str:
    for name in ("powershell.exe", "powershell", "pwsh.exe", "pwsh"):
        found = shutil.which(name)
        if found:
            return found
    raise RuntimeError("PowerShell executable not found on PATH")


def snapshot_dir(directory: Path, ignore: set[str] | None = None) -> dict[str, str]:
    ignore = ignore or set()
    result: dict[str, str] = {}
    for item in sorted(directory.rglob("*")):
        if item.is_file():
            rel = item.relative_to(directory).as_posix()
            if rel in ignore:
                continue
            result[rel] = sha256(item.read_bytes()).hexdigest()
    return result


def build_fixture_package(
    stage_dir: Path,
    zip_path: Path,
    stream_exe: Path,
    version_tag: str,
) -> dict[str, str]:
    if stage_dir.exists():
        shutil.rmtree(stage_dir)
    (stage_dir / "native").mkdir(parents=True)

    shutil.copy2(stream_exe, stage_dir / "stream.exe")
    (stage_dir / "launcher.exe").write_bytes(
        b"MZ\x90\x00" + f"stream-test-launcher-{version_tag}".encode("ascii")
    )
    (stage_dir / "engine.dll").write_bytes(
        b"MZ\x90\x00" + f"stream-test-engine-{version_tag}".encode("ascii")
    )
    (stage_dir / "native/stream_video.dll").write_bytes(
        b"MZ\x90\x00" + f"stream-test-video-{version_tag}".encode("ascii")
    )
    (stage_dir / "LEIA-ME.md").write_text(
        f"Stream fixture {version_tag}\r\n", encoding="utf-8", newline=""
    )

    bin_files = ["stream.exe", "launcher.exe", "engine.dll", "native/stream_video.dll"]
    binarios = [
        {
            "file": rel,
            "sha256": sha256((stage_dir / rel).read_bytes()).hexdigest().upper(),
        }
        for rel in bin_files
    ]
    (stage_dir / "binarios.json").write_text(
        json.dumps(binarios, indent=2) + "\n", encoding="utf-8"
    )

    all_files: dict[str, bytes] = {}
    for item in sorted(stage_dir.rglob("*")):
        if item.is_file():
            rel = item.relative_to(stage_dir).as_posix()
            all_files[rel] = item.read_bytes()

    sums_text = "".join(
        f"{sha256(data).hexdigest()}  {rel}\r\n"
        for rel, data in sorted(all_files.items())
    )
    (stage_dir / "SHA256SUMS.txt").write_bytes(sums_text.encode("utf-8"))
    all_files["SHA256SUMS.txt"] = sums_text.encode("utf-8")

    zip_path.parent.mkdir(parents=True, exist_ok=True)
    with ZipFile(zip_path, "w", ZIP_DEFLATED) as zf:
        for rel, data in sorted(all_files.items()):
            zf.writestr(rel, data)

    return snapshot_dir(stage_dir)


def main() -> int:
    parser = ArgumentParser()
    parser.add_argument("--stream", type=Path, default=None, help="Path to stream.exe")
    args = parser.parse_args()

    stream_exe = find_stream_exe(args.stream)
    ps = find_powershell()
    updater = ROOT / "windows/setup/Atualizar.ps1"
    if not updater.is_file():
        raise FileNotFoundError(f"Updater script missing: {updater}")

    (ROOT / "target").mkdir(exist_ok=True)
    scenarios: list[dict[str, object]] = []

    def record(name: str, ok: bool, expected_success: bool, rc: int, details: str) -> None:
        scenarios.append(
            {
                "name": name,
                "passed": ok,
                "expected_success": expected_success,
                "returncode": rc,
                "details": details,
            }
        )
        if not ok:
            raise AssertionError(f"Scenario {name} failed: {details}")

    with tempfile.TemporaryDirectory(prefix="stream-win-update-", dir=ROOT / "target") as tmp:
        sandbox = Path(tmp)
        install_dir = sandbox / "install"
        rollback_dir = sandbox / "rollback"
        localappdata = sandbox / "localappdata"
        profile_dir = localappdata / "stream"
        profile_dir.mkdir(parents=True)
        keys_dir = sandbox / "keys"
        keys_dir.mkdir()
        feed_dir = sandbox / "feed"
        feed_dir.mkdir()

        vault_path = profile_dir / "vault.bin"
        profiles_path = profile_dir / "profiles.json"

        def write_profile(tag: str) -> tuple[bytes, bytes]:
            vault_bytes = f"DPAPI-SEALED-TEST-{tag}".encode("utf-8")
            profile_bytes = json.dumps(
                {"host": "192.168.10.20", "label": f"Sala {tag}"}, ensure_ascii=False
            ).encode("utf-8")
            vault_path.write_bytes(vault_bytes)
            profiles_path.write_bytes(profile_bytes)
            return vault_bytes, profile_bytes

        def assert_profile(expected: tuple[bytes, bytes]) -> None:
            assert vault_path.read_bytes() == expected[0], "vault.bin modified"
            assert profiles_path.read_bytes() == expected[1], "profiles.json modified"

        def assert_no_stray_temp() -> None:
            strays = [
                p.name
                for p in sandbox.iterdir()
                if p.name.startswith((".stream-stage-", ".stream-old-", ".stream-work-", ".stream-failed-"))
            ]
            assert not strays, f"stray temp directories remain: {strays}"

        v1_snap = build_fixture_package(
            sandbox / "stage-v1", sandbox / "v1.zip", stream_exe, "v1"
        )
        v2_snap = build_fixture_package(
            sandbox / "stage-v2", feed_dir / "Stream-Windows-x64.zip", stream_exe, "v2"
        )

        # Seed initial v1 installation
        shutil.copytree(sandbox / "stage-v1", install_dir)
        (install_dir / "build.txt").write_text("1\n", encoding="utf-8")
        profile_state = write_profile("inicial")

        # Generate ephemeral Ed25519 keys using stream.exe update-keygen
        priv_key = keys_dir / "beta.key"
        pub_key = keys_dir / "beta.pub"
        other_priv = keys_dir / "other.key"
        other_pub = keys_dir / "other.pub"
        sp.run([str(stream_exe), "update-keygen", str(priv_key), str(pub_key)], check=True)
        sp.run([str(stream_exe), "update-keygen", str(other_priv), str(other_pub)], check=True)
        priv_bytes = priv_key.read_bytes()
        assert len(priv_bytes) == 32 and len(pub_key.read_bytes()) == 32

        def sign_feed(channel: str, build: int, ttl: int = 3600) -> None:
            expires = int(time.time()) + ttl
            sp.run(
                [
                    str(stream_exe),
                    "update-sign",
                    str(feed_dir),
                    channel,
                    str(build),
                    str(expires),
                ],
                input=priv_bytes,
                check=True,
            )

        def run_updater(*extra_args: str) -> sp.CompletedProcess[str]:
            env = dict(os.environ, LOCALAPPDATA=str(localappdata))
            cmd = [
                ps,
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
                str(updater),
                "-InstallDir",
                str(install_dir),
                "-RollbackDir",
                str(rollback_dir),
                *extra_args,
            ]
            return sp.run(cmd, env=env, capture_output=True, text=True)

        def run_update(channel: str = "beta", key_file: Path = pub_key, *extra: str) -> sp.CompletedProcess[str]:
            return run_updater(
                "-UpdateDir",
                str(feed_dir),
                "-Channel",
                channel,
                "-PublicKey",
                str(key_file),
                *extra,
            )

        # 1. Tampered ZIP rejected
        sign_feed("beta", 2)
        zip_file = feed_dir / "Stream-Windows-x64.zip"
        pristine_zip = zip_file.read_bytes()
        zip_file.write_bytes(bytes([pristine_zip[0] ^ 0xFF]) + pristine_zip[1:])
        res = run_update()
        zip_file.write_bytes(pristine_zip)
        assert_profile(profile_state)
        assert_no_stray_temp()
        record(
            "tampered_zip_rejected",
            res.returncode != 0
            and snapshot_dir(install_dir, {"build.txt"}) == v1_snap
            and (install_dir / "build.txt").read_text(encoding="utf-8").strip() == "1",
            False,
            res.returncode,
            "Tampered archive rejected with v1 and profile intact",
        )

        # 2. Tampered manifest rejected
        sign_feed("beta", 2)
        manifest_file = feed_dir / "Stream.json"
        pristine_manifest = manifest_file.read_bytes()
        manifest_file.write_bytes(bytes([pristine_manifest[0] ^ 1]) + pristine_manifest[1:])
        res = run_update()
        manifest_file.write_bytes(pristine_manifest)
        assert_profile(profile_state)
        assert_no_stray_temp()
        record(
            "tampered_manifest_rejected",
            res.returncode != 0 and snapshot_dir(install_dir, {"build.txt"}) == v1_snap,
            False,
            res.returncode,
            "Tampered Stream.json rejected with v1 intact",
        )

        # 3. Invalid signature rejected
        sig_file = feed_dir / "Stream.sig"
        pristine_sig = sig_file.read_bytes()
        sig_file.write_bytes(bytes([pristine_sig[0] ^ 1]) + pristine_sig[1:])
        res = run_update()
        sig_file.write_bytes(pristine_sig)
        assert_profile(profile_state)
        assert_no_stray_temp()
        record(
            "invalid_signature_rejected",
            res.returncode != 0 and snapshot_dir(install_dir, {"build.txt"}) == v1_snap,
            False,
            res.returncode,
            "Invalid Stream.sig rejected with v1 intact",
        )

        # 4. Wrong public key rejected
        res = run_update(channel="beta", key_file=other_pub)
        assert_profile(profile_state)
        assert_no_stray_temp()
        record(
            "wrong_public_key_rejected",
            res.returncode != 0 and snapshot_dir(install_dir, {"build.txt"}) == v1_snap,
            False,
            res.returncode,
            "Untrusted public key rejected with v1 intact",
        )

        # 5. Wrong channel rejected
        res = run_update(channel="stable")
        assert_profile(profile_state)
        assert_no_stray_temp()
        record(
            "wrong_channel_rejected",
            res.returncode != 0 and snapshot_dir(install_dir, {"build.txt"}) == v1_snap,
            False,
            res.returncode,
            "Beta-signed manifest rejected on stable channel",
        )

        # 6. Expired manifest rejected
        sign_feed("beta", 2, ttl=2)
        time.sleep(2.3)
        res = run_update()
        assert_profile(profile_state)
        assert_no_stray_temp()
        record(
            "expired_manifest_rejected",
            res.returncode != 0 and snapshot_dir(install_dir, {"build.txt"}) == v1_snap,
            False,
            res.returncode,
            "Expired manifest rejected with v1 intact",
        )

        # 7. Downgrade (build <= current) rejected
        sign_feed("beta", 1)
        res = run_update()
        assert_profile(profile_state)
        assert_no_stray_temp()
        record(
            "downgrade_rejected",
            res.returncode != 0 and snapshot_dir(install_dir, {"build.txt"}) == v1_snap,
            False,
            res.returncode,
            "Non-advancing build=1 rejected when current build=1",
        )

        # 8. Simulated mid-swap failure auto-rolls back cleanly to v1
        sign_feed("beta", 2)
        res = run_update("beta", pub_key, "-SimulateSwapFailure")
        assert_profile(profile_state)
        assert_no_stray_temp()
        record(
            "simulated_swap_failure_auto_rollback",
            res.returncode != 0
            and snapshot_dir(install_dir, {"build.txt"}) == v1_snap
            and (install_dir / "build.txt").read_text(encoding="utf-8").strip() == "1",
            False,
            res.returncode,
            "Mid-swap failure automatically restored v1 and preserved profile",
        )

        # 9. Valid v1 -> v2 upgrade preserving profile/vault
        res = run_update()
        assert_profile(profile_state)
        assert_no_stray_temp()
        backups = sorted(
            rollback_dir.glob("*/Stream.zip"), key=lambda p: p.stat().st_mtime_ns
        )
        ok_v2 = (
            res.returncode == 0
            and snapshot_dir(install_dir, {"build.txt"}) == v2_snap
            and (install_dir / "build.txt").read_text(encoding="utf-8").strip() == "2"
            and len(backups) >= 1
            and backups[-1].with_suffix(".sha256").is_file()
        )
        record(
            "valid_v1_to_v2_upgrade",
            ok_v2,
            True,
            res.returncode,
            (
                f"Upgraded v1 -> v2 with rollback backup {backups[-1].parent.name}"
                if ok_v2
                else f"rc={res.returncode} backups={len(backups)} out={res.stdout!r} err={res.stderr!r}"
            ),
        )
        latest_backup = backups[-1]
        backup_id = latest_backup.parent.name

        # 10. Replay of build=2 rejected after upgrade to v2
        res = run_update()
        assert_profile(profile_state)
        assert_no_stray_temp()
        record(
            "replay_build2_rejected",
            res.returncode != 0
            and snapshot_dir(install_dir, {"build.txt"}) == v2_snap
            and (install_dir / "build.txt").read_text(encoding="utf-8").strip() == "2",
            False,
            res.returncode,
            "Replay of build=2 rejected after upgrade",
        )

        # 11. Invalid restore ID and tampered backup digest rejected
        res_bad_id = run_updater("-Restore", "../evil")
        sha_file = latest_backup.with_suffix(".sha256")
        good_sha = sha_file.read_bytes()
        sha_file.write_text("0" * 64 + "\n", encoding="utf-8")
        res_bad_sha = run_updater("-Restore", backup_id)
        sha_file.write_bytes(good_sha)
        assert_profile(profile_state)
        assert_no_stray_temp()
        record(
            "invalid_restore_rejected",
            res_bad_id.returncode != 0
            and res_bad_sha.returncode != 0
            and snapshot_dir(install_dir, {"build.txt"}) == v2_snap,
            False,
            res_bad_sha.returncode,
            "Path traversal restore ID and tampered Stream.sha256 rejected",
        )

        # 12. Explicit -Restore rolls back v2 -> v1 while preserving post-upgrade profile edits
        profile_state = write_profile("pos-update")
        res = run_updater("-Restore", backup_id)
        assert_profile(profile_state)
        assert_no_stray_temp()
        record(
            "explicit_restore_v2_to_v1",
            res.returncode == 0
            and snapshot_dir(install_dir, {"build.txt"}) == v1_snap
            and (install_dir / "build.txt").read_text(encoding="utf-8").strip() == "1",
            True,
            res.returncode,
            f"Explicit -Restore {backup_id} restored v1 and preserved post-upgrade profile",
        )

    summary = {
        "schema": 1,
        "suite": "windows-update-rollback",
        "timestamp_utc": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "overall_passed": all(bool(s["passed"]) for s in scenarios),
        "total": len(scenarios),
        "passed": sum(1 for s in scenarios if s["passed"]),
        "scenarios": scenarios,
    }
    report = json.dumps(summary, indent=2, ensure_ascii=False) + "\n"
    if re.search(r"(?i)(?:/Users/|/private/|/home/|[A-Z]:\\+Users\\+)", report):
        raise ValueError("Refusing to write machine-specific user path into evidence")
    EVIDENCE_PATH.parent.mkdir(parents=True, exist_ok=True)
    EVIDENCE_PATH.write_text(report, encoding="utf-8")
    print(f"OK {summary['passed']}/{summary['total']} Windows update/rollback scenarios passed -> {EVIDENCE_PATH.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
