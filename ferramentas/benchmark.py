#!/usr/bin/env python3
"""Benchmark harness & offline visual HTML dashboard comparing Stream vs Artemis vs TailRemote.

Collects real local measurements on this Mac:
- Installed app bundle sizes & Info.plist versions (Stream, Artemis, TailRemote).
- Hardware VideoToolbox encode latency, throughput FPS, bitrate & CPU via ffmpeg.
- Real Stream loopback QUIC transport check (`target/release/stream check`).
- Optional live TailRemote Direct Network stats API query or JSON import.
- Optional Artemis `Global video stats` log import.

Produces:
- evidencias/benchmark/results.json
- benchmark.html (and evidencias/benchmark/index.html)

`--from-results` only rebuilds the HTML from the existing results.json.
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import os
import platform
import plistlib
import re
import shutil
import subprocess
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any


ROOT = Path(__file__).resolve().parents[1]
EVID_DIR = ROOT / "evidencias" / "benchmark"

PROFILES = [
    {
        "id": "1080p60_h264",
        "label": "1080p60 H.264",
        "width": 1920,
        "height": 1080,
        "fps": 60,
        "codec": "h264_videotoolbox",
        "codec_label": "H.264",
        "bitrate_kbps": 20000,
        "chroma": "4:2:0",
        "budget_ms": 16.67,
        "note": "Baseline universal suportado pelos 3 apps.",
    },
    {
        "id": "1080p60_hevc",
        "label": "1080p60 HEVC",
        "width": 1920,
        "height": 1080,
        "fps": 60,
        "codec": "hevc_videotoolbox",
        "codec_label": "HEVC",
        "bitrate_kbps": 20000,
        "chroma": "4:2:0",
        "budget_ms": 16.67,
        "note": "Melhor eficiência/nitidez suportada pelos 3 apps.",
    },
    {
        "id": "1440p60_hevc",
        "label": "1440p60 HEVC",
        "width": 2560,
        "height": 1440,
        "fps": 60,
        "codec": "hevc_videotoolbox",
        "codec_label": "HEVC",
        "bitrate_kbps": 40000,
        "chroma": "4:2:0",
        "budget_ms": 16.67,
        "note": "Sweet spot para monitores QHD e Retina.",
    },
    {
        "id": "1080p120_hevc",
        "label": "1080p120 HEVC",
        "width": 1920,
        "height": 1080,
        "fps": 120,
        "codec": "hevc_videotoolbox",
        "codec_label": "HEVC",
        "bitrate_kbps": 28000,
        "chroma": "4:2:0",
        "budget_ms": 8.33,
        "note": "Teste de alta taxa (orçamento de 8,3 ms por quadro).",
    },
    {
        "id": "4k60_hevc",
        "label": "4K60 HEVC",
        "width": 3840,
        "height": 2160,
        "fps": 60,
        "codec": "hevc_videotoolbox",
        "codec_label": "HEVC",
        "bitrate_kbps": 80000,
        "chroma": "4:2:0",
        "budget_ms": 16.67,
        "note": "Carga pesada de pixels (8,3M px/quadro).",
    },
    {
        "id": "1080p60_444",
        "label": "1080p60 4:4:4",
        "width": 1920,
        "height": 1080,
        "fps": 60,
        "codec": "hevc_videotoolbox",
        "codec_label": "HEVC 4:4:4",
        "bitrate_kbps": 30000,
        "chroma": "4:4:4",
        "budget_ms": 16.67,
        "note": "Texto nítido sem subamostragem (Stream & Artemis; indisponível no TailRemote).",
    },
]

FEATURE_MATRIX = [
    ("Vídeo", "H.264 / HEVC por hardware", "Sim (VT / NVENC)", "Sim (Apollo/Sunshine)", "Sim (VideoToolbox)"),
    ("Vídeo", "AV1", "Sim (Host Win/NVENC)", "Sim", "Não"),
    ("Vídeo", "10 bits", "Sim (HEVC Main10)", "Sim (Main10/PQ)", "Não (8-bit BT.709)"),
    ("Vídeo", "Texto nítido YUV 4:4:4", "Sim (HEVC RExt real)", "Fallback 4:2:0 no Mac", "Não (4:2:0)"),
    ("Vídeo", "Taxa máxima de FPS", "Até 500 fps (custom)", "Até 500 Hz (frac.)", "Até 120 fps"),
    ("Vídeo", "Bitrate manual / Auto", "Auto (Artemis) + 0.5–500 Mbps", "Auto + 0.5–500 Mbps", "Maxxing / 3 Mbps"),
    ("Tela & Virtual", "Monitor Virtual nativo macOS", "Sim (CGVirtualDisplay)", "Não (só Windows/Apollo)", "Sim (CGVirtualDisplay)"),
    ("Tela & Virtual", "Monitor Virtual Windows", "Sim (SudoVDA / ParsecVDD)", "Sim (Apollo)", "Sim (VDD)"),
    ("Tela & Virtual", "Resolução do Cliente + Notch", "Sim (nativa + segura)", "Sim (nativa + segura)", "Match screen"),
    ("Tela & Virtual", "Resolução personalizada + AR", "Sim (640–7680 + AR live)", "Sim (256–8192)", "Via API/virtual"),
    ("Tela & Virtual", "Escala de resolução (50–200%)", "Sim (slider 50–200%)", "Sim (Apollo)", "Retina 1× / 2×"),
    ("Entrada & Áudio", "Cursor desenhado no cliente", "Sim (CUR1 hw sync)", "Sim (absoluto)", "Sim (canal mouse)"),
    ("Entrada & Áudio", "Áudio 5.1", "Sim (estéreo/5.1)", "Sim (2.0/5.1/7.1)", "Estéreo 48kHz"),
    ("Entrada & Áudio", "Microfone do cliente", "Sim (F8)", "Sim (Apollo)", "Não"),
    ("Entrada & Áudio", "Controles Xbox + vibração", "Sim (até 4 + rumble)", "Sim", "Não"),
    ("Entrada & Áudio", "Sincronização de clipboard", "Sim (texto bidirecional)", "Sim (texto/rico)", "Sim (texto/arquivos)"),
    ("Rede & UX", "Cliente nativo macOS (Metal)", "Sim (Metal/VT)", "Sim (SDL2/VT)", "Não (só browser)"),
    ("Rede & UX", "Host nativo macOS embutido", "Sim (sempre ativo)", "Não (precisa Sunshine)", "Sim (menu bar)"),
    ("Rede & UX", "Transporte de baixa latência", "QUIC + RFD1 + AVX2/NEON RS-FEC", "RTP/UDP + ENet", "WebRTC (TailRTC)"),
    ("Rede & UX", "Permissões persistentes macOS", "Sim (cert local estável)", "Sim (assinado)", "Sim (assinado)"),
    ("Rede & UX", "Permissões por cliente", "Por cliente (estilo Apollo/Artemis)", "Por cliente (Apollo)", "Por sessão"),
    ("Rede & UX", "Estado online (LAN + Tailscale)", "LAN + Tailscale auto (UDP 4344)", "Sim (mDNS + ping)", "Sim (Tailscale)"),
    ("Rede & UX", "Tela cheia sem bordas", "Sim (Ctrl+Alt+Shift+X)", "Sim (Ctrl+Alt+Shift+X)", "Sim (browser)"),
]

def inspect_app_bundle(name: str, path: Path) -> dict[str, Any]:
    info: dict[str, Any] = {
        "name": name,
        "path": str(path),
        "installed": path.exists(),
        "size_mb": None,
        "version": None,
        "bundle_id": None,
        "arch": None,
    }
    if not path.exists():
        return info
    try:
        out = subprocess.check_output(["du", "-sk", str(path)], text=True, stderr=subprocess.DEVNULL)
        kb = int(out.split()[0])
        info["size_mb"] = round(kb / 1024.0, 2)
    except Exception:
        pass
    plist_path = path / "Contents" / "Info.plist"
    if plist_path.is_file():
        try:
            with plist_path.open("rb") as f:
                pl = plistlib.load(f)
            info["version"] = pl.get("CFBundleShortVersionString") or pl.get("CFBundleVersion")
            info["bundle_id"] = pl.get("CFBundleIdentifier")
        except Exception:
            pass
    macos_dir = path / "Contents" / "MacOS"
    if macos_dir.is_dir():
        try:
            bins = [p for p in macos_dir.iterdir() if p.is_file()]
            if bins:
                main_bin = max(bins, key=lambda p: p.stat().st_size)
                file_out = subprocess.check_output(["file", str(main_bin)], text=True, stderr=subprocess.DEVNULL)
                if "arm64" in file_out and "x86_64" in file_out:
                    info["arch"] = "universal"
                elif "arm64" in file_out:
                    info["arch"] = "arm64"
                elif "x86_64" in file_out:
                    info["arch"] = "x86_64"
        except Exception:
            pass
    return info


def run_ffmpeg_encode_bench(profile: dict[str, Any], frames: int = 120) -> dict[str, Any]:
    ffmpeg = shutil.which("ffmpeg")
    if not ffmpeg:
        return {"available": False, "error": "ffmpeg ausente"}
    w, h, fps = profile["width"], profile["height"], profile["fps"]
    kbps = profile["bitrate_kbps"]
    codec = profile["codec"]
    duration = max(1.0, frames / float(fps))
    cmd = [
        ffmpeg,
        "-hide_banner",
        "-nostdin",
        "-benchmark",
        "-f",
        "lavfi",
        "-i",
        f"testsrc2=size={w}x{h}:rate={fps}",
        "-frames:v",
        str(frames),
        "-c:v",
        codec,
        "-realtime",
        "1",
        "-allow_sw",
        "0",
        "-b:v",
        f"{kbps}k",
        "-bf",
        "0",
        "-g",
        str(fps),
        "-pix_fmt",
        "yuv420p",
        "-f",
        "null",
        "-",
    ]
    t0 = time.monotonic()
    try:
        proc = subprocess.run(cmd, capture_output=True, text=True, timeout=45)
    except subprocess.TimeoutExpired:
        return {"available": False, "error": "timeout"}
    elapsed = max(0.001, time.monotonic() - t0)
    stderr = proc.stderr or ""
    if proc.returncode != 0:
        return {
            "available": False,
            "error": (stderr.strip().splitlines()[-1] if stderr.strip() else f"exit {proc.returncode}")[:180],
        }

    # Parse ffmpeg -benchmark rtime, utime, stime, maxrss & Lsize/bitrate.
    bench_m = re.search(
        r"bench:\s+utime=([0-9.]+)s\s+stime=([0-9.]+)s\s+rtime=([0-9.]+)s",
        stderr,
    )
    rss_m = re.search(r"bench:\s+maxrss=([0-9]+)KiB", stderr)
    rtime = float(bench_m.group(3)) if bench_m else elapsed
    utime = float(bench_m.group(1)) if bench_m else 0.0
    stime = float(bench_m.group(2)) if bench_m else 0.0
    cpu_pct = round(((utime + stime) / max(0.001, rtime)) * 100.0, 1) if bench_m else None
    rss_raw = int(rss_m.group(1)) if rss_m else None
    if rss_raw is not None:
        # On Darwin, getrusage ru_maxrss is bytes even though ffmpeg prints the "KiB" suffix.
        if platform.system() == "Darwin" and rss_raw > 10_000_000:
            rss_mb = round(rss_raw / (1024.0 * 1024.0), 1)
        else:
            rss_mb = round(rss_raw / 1024.0, 1)
    else:
        rss_mb = None

    frame_matches = re.findall(r"frame=\s*(\d+)", stderr)
    actual_frames = int(frame_matches[-1]) if frame_matches else frames
    achieved_fps = round(actual_frames / max(0.001, rtime), 1)
    encode_ms_per_frame = round((rtime * 1000.0) / max(1, actual_frames), 2)

    br_matches = re.findall(r"bitrate=\s*([0-9.]+)kbits/s", stderr)
    actual_mbps = round(float(br_matches[-1]) / 1000.0, 2) if br_matches else round(kbps / 1000.0, 2)

    return {
        "available": True,
        "frames": actual_frames,
        "duration_s": round(duration, 2),
        "rtime_s": round(rtime, 3),
        "achieved_fps": achieved_fps,
        "encode_ms": encode_ms_per_frame,
        "cpu_pct": cpu_pct,
        "rss_mb": rss_mb,
        "bitrate_mbps": actual_mbps,
        "within_budget": encode_ms_per_frame <= profile["budget_ms"],
        "source": "measured_vt",
    }


def run_stream_loopback_check(stream_bin: Path, seconds: int = 4) -> dict[str, Any]:
    if not stream_bin.is_file():
        return {"available": False, "error": "stream binary ausente"}
    env = {k: v for k, v in os.environ.items() if not k.startswith("STREAM_")}
    env.update(
        {
            "STREAM_SECONDS": str(seconds),
            "STREAM_RELIABLE": "1",
        }
    )
    t0 = time.monotonic()
    try:
        proc = subprocess.run(
            [str(stream_bin), "check"],
            env=env,
            capture_output=True,
            text=True,
            timeout=seconds + 20,
        )
    except subprocess.TimeoutExpired:
        return {"available": False, "error": "timeout"}
    elapsed = round(time.monotonic() - t0, 3)
    out = (proc.stdout or "").strip()
    if proc.returncode != 0 or not out:
        return {"available": False, "error": ((proc.stderr or out).strip()[:180] or f"exit {proc.returncode}")}
    last_line = out.splitlines()[-1]
    try:
        payload = json.loads(last_line)
    except json.JSONDecodeError:
        return {"available": False, "error": f"JSON inválido: {last_line[:120]}"}

    return {
        "available": True,
        "elapsed_s": elapsed,
        "raw": payload,
        "frames": payload.get("delivered") or payload.get("frames") or payload.get("received") or payload.get("packets"),
        "rtt_ms": round(float(payload["rtt_ms"]), 2) if isinstance(payload.get("rtt_ms"), (int, float)) else None,
        "lost": payload.get("lost", 0),
        "recovered": payload.get("recovered", 0),
        "late": payload.get("late", 0),
        "bytes": payload.get("bytes"),
        "mbps": round((float(payload["bytes"]) * 8.0) / max(0.001, seconds * 1_000_000.0), 2)
        if isinstance(payload.get("bytes"), (int, float))
        else None,
        "source": "measured_stream_check",
    }


def parse_artemis_log(text: str) -> dict[str, Any]:
    """Parse Artemis/Moonlight `Global video stats` log text into structured metrics."""
    out: dict[str, Any] = {"source": "imported_artemis_log"}
    m = re.search(r"Incoming frame rate from network:\s*([0-9.]+)\s*FPS", text)
    if m:
        out["incoming_fps"] = float(m.group(1))
    m = re.search(r"Decoding frame rate:\s*([0-9.]+)\s*FPS", text)
    if m:
        out["decoding_fps"] = float(m.group(1))
    m = re.search(r"Rendering frame rate:\s*([0-9.]+)\s*FPS", text)
    if m:
        out["rendering_fps"] = float(m.group(1))
    m = re.search(
        r"Host processing latency min/max/average:\s*([0-9.]+)/([0-9.]+)/([0-9.]+)\s*ms",
        text,
    )
    if m:
        out["host_min_ms"] = float(m.group(1))
        out["host_max_ms"] = float(m.group(2))
        out["host_avg_ms"] = float(m.group(3))
    m = re.search(r"Average network latency:\s*([0-9.]+)\s*ms\s*\(variance:\s*([0-9.]+)\s*ms\)", text)
    if m:
        out["network_rtt_ms"] = float(m.group(1))
        out["network_var_ms"] = float(m.group(2))
    m = re.search(r"Average decoding time:\s*([0-9.]+)\s*ms", text)
    if m:
        out["decode_ms"] = float(m.group(1))
    m = re.search(r"Average frame queue delay:\s*([0-9.]+)\s*ms", text)
    if m:
        out["queue_ms"] = float(m.group(1))
    m = re.search(r"Average rendering time.*?:\s*([0-9.]+)\s*ms", text)
    if m:
        out["render_ms"] = float(m.group(1))
    m = re.search(r"Frames dropped by your network connection:\s*([0-9.]+)%", text)
    if m:
        out["network_drop_pct"] = float(m.group(1))
    m = re.search(r"Frames dropped due to network jitter:\s*([0-9.]+)%", text)
    if m:
        out["jitter_drop_pct"] = float(m.group(1))
    if len(out) <= 1:
        raise ValueError("Nenhuma métrica 'Global video stats' encontrada no log do Artemis.")
    return out


def parse_tailremote_stats(data: dict[str, Any]) -> dict[str, Any]:
    """Normalize TailRemote `/api/sessions/:id/stats` + optional WebRTC `getStats()` JSON."""
    host = data.get("host", data)
    client = data.get("client", {})
    encode_ms = host.get("encodeMs")
    if encode_ms is None and host.get("framesEncoded"):
        encode_ms = (float(host.get("totalEncodeTime", 0.0)) * 1000.0) / max(1, int(host["framesEncoded"]))
    decode_ms = client.get("decodeMs")
    if decode_ms is None and client.get("framesDecoded"):
        decode_ms = (float(client.get("totalDecodeTime", 0.0)) * 1000.0) / max(1, int(client["framesDecoded"]))
    out: dict[str, Any] = {
        "source": "imported_tailremote_stats",
        "codec": host.get("encoderImplementation") or client.get("codec"),
        "fps": host.get("framesPerSecond") or client.get("framesPerSecond"),
        "encode_ms": round(float(encode_ms), 2) if encode_ms is not None else None,
        "decode_ms": round(float(decode_ms), 2) if decode_ms is not None else None,
        "rtt_ms": round(float(client["currentRoundTripTime"]) * 1000.0, 2)
        if isinstance(client.get("currentRoundTripTime"), (int, float))
        else client.get("rttMs"),
        "bitrate_mbps": round(float(host.get("availableOutgoingBitrate", 0)) / 1_000_000.0, 2)
        if host.get("availableOutgoingBitrate")
        else None,
        "path": host.get("networkPath"),
    }
    if all(v is None for k, v in out.items() if k != "source"):
        raise ValueError("JSON do TailRemote sem métricas conhecidas.")
    return out


def try_query_tailremote_live(base_url: str) -> dict[str, Any] | None:
    try:
        req = urllib.request.Request(f"{base_url.rstrip('/')}/api/health", method="GET")
        with urllib.request.urlopen(req, timeout=0.6) as resp:
            if resp.status != 200:
                return None
    except (urllib.error.URLError, TimeoutError, ValueError, OSError):
        return None
    return {"live_reachable": True, "url": base_url, "note": "TailRemote ativo (abra uma sessão para coletar /api/sessions/:id/stats)."}


def load_live_mac_win(evid_dir: Path) -> dict[str, Any] | None:
    baseline_path = evid_dir / "live_baseline.json"
    after_path = evid_dir / "live_after.json"
    if not baseline_path.is_file() and not after_path.is_file():
        return None
    payload: dict[str, Any] = {}
    if baseline_path.is_file():
        payload["baseline"] = json.loads(baseline_path.read_text(encoding="utf-8"))
    if after_path.is_file():
        payload["after"] = json.loads(after_path.read_text(encoding="utf-8"))
    return payload


def build_feature_matrix() -> list[dict[str, str]]:
    return [
        {"category": c, "feature": f, "stream": s, "artemis": a, "tailremote": t}
        for c, f, s, a, t in FEATURE_MATRIX
    ]


def collect_results(args: argparse.Namespace) -> dict[str, Any]:
    apps = {
        "stream": inspect_app_bundle("Stream", Path("/Applications/Stream.app")),
        "artemis": inspect_app_bundle("Artemis", Path("/Applications/Artemis.app")),
        "tailremote": inspect_app_bundle("TailRemote", Path("/Applications/TailRemote.app")),
    }
    stream_bin = ROOT / "target" / "release" / "stream"
    if not stream_bin.is_file():
        stream_bin = Path("/Applications/Stream.app/Contents/MacOS/stream")

    profiles_out = []
    for p in PROFILES:
        if args.skip_encode:
            vt = {"available": False, "error": "ignorado (--skip-encode)"}
        else:
            vt = run_ffmpeg_encode_bench(p, frames=args.frames)
        profiles_out.append({**p, "measured_vt": vt})

    loopback = (
        {"available": False, "error": "ignorado (--skip-loopback)"}
        if args.skip_loopback
        else run_stream_loopback_check(stream_bin, seconds=args.seconds)
    )

    artemis_imported = None
    if args.import_artemis_log:
        artemis_imported = parse_artemis_log(Path(args.import_artemis_log).read_text(encoding="utf-8", errors="ignore"))

    tailremote_imported = None
    if args.import_tailremote_stats:
        raw = json.loads(Path(args.import_tailremote_stats).read_text(encoding="utf-8"))
        tailremote_imported = parse_tailremote_stats(raw)

    tailremote_live = try_query_tailremote_live(args.tailremote_url)
    live_mac_win = load_live_mac_win(EVID_DIR)

    # Machine info
    machine = platform.machine()
    try:
        cpu_brand = subprocess.check_output(["sysctl", "-n", "machdep.cpu.brand_string"], text=True, stderr=subprocess.DEVNULL).strip()
    except Exception:
        cpu_brand = platform.processor() or machine
    try:
        mem_bytes = int(subprocess.check_output(["sysctl", "-n", "hw.memsize"], text=True, stderr=subprocess.DEVNULL).strip())
        ram_gb = round(mem_bytes / (1024**3), 1)
    except Exception:
        ram_gb = None

    return {
        "generated_at": dt.datetime.now(dt.timezone.utc).astimezone().isoformat(timespec="seconds"),
        "machine": {
            "os": f"{platform.system()} {platform.mac_ver()[0] or platform.release()}",
            "arch": machine,
            "cpu": cpu_brand,
            "ram_gb": ram_gb,
        },
        "apps": apps,
        "stream_loopback": loopback,
        "profiles": profiles_out,
        "artemis_imported": artemis_imported,
        "tailremote_imported": tailremote_imported,
        "tailremote_live": tailremote_live,
        "live_mac_win": live_mac_win,
        "feature_matrix": build_feature_matrix(),
    }


HTML_TEMPLATE = r"""<!DOCTYPE html>
<html lang="pt-BR">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Benchmark Visual — Stream vs Artemis vs TailRemote</title>
<script>
(() => {
  const KEY = 'bench-theme';
  const dark = window.matchMedia('(prefers-color-scheme: dark)');
  let choice = 'system';
  try { choice = localStorage.getItem(KEY) || 'system'; } catch (e) {}
  const apply = () => {
    const theme = choice === 'light' || choice === 'dark' ? choice : (dark.matches ? 'dark' : 'light');
    document.documentElement.setAttribute('data-theme', theme);
  };
  apply();
  dark.addEventListener('change', apply);
  window.benchTheme = {
    get: () => choice,
    set: (value) => {
      choice = value;
      try { localStorage.setItem(KEY, value); } catch (e) {}
      apply();
    },
  };
})();
</script>
<style>
:root {
  color-scheme: light;
  --bg: #eef2f7;
  --surface: #ffffff;
  --surface-2: #f4f7fb;
  --border: #d5dde7;
  --text: #16202c;
  --dim: #556579;
  --on-accent: #ffffff;
  --stream: #2563eb;
  --stream-soft: rgba(37,99,235,0.12);
  --artemis: #047857;
  --artemis-soft: rgba(4,120,87,0.12);
  --tail: #b45309;
  --tail-soft: rgba(180,83,9,0.12);
  --client: #7c3aed;
  --muted-soft: rgba(85,101,121,0.12);
  --danger: #b91c1c;
  --shadow: 0 10px 26px rgba(15,23,42,0.08);
}
:root[data-theme="dark"] {
  color-scheme: dark;
  --bg: #0c1118;
  --surface: #141c27;
  --surface-2: #1c2736;
  --border: #2a374a;
  --text: #eef4fc;
  --dim: #92a4bb;
  --on-accent: #ffffff;
  --stream: #3b82f6;
  --stream-soft: rgba(59,130,246,0.16);
  --artemis: #10b981;
  --artemis-soft: rgba(16,185,129,0.16);
  --tail: #f59e0b;
  --tail-soft: rgba(245,158,11,0.16);
  --client: #a78bfa;
  --muted-soft: rgba(146,164,187,0.14);
  --danger: #ef4444;
  --shadow: 0 12px 32px rgba(0,0,0,0.32);
}
* { box-sizing: border-box; }
body {
  margin: 0;
  font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", "Inter", system-ui, sans-serif;
  background: var(--bg);
  color: var(--text);
  line-height: 1.45;
  padding: 24px;
}
.container { max-width: 1200px; margin: 0 auto; display: flex; flex-direction: column; gap: 20px; }
header {
  display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 16px;
  background: var(--surface); border: 1px solid var(--border); border-radius: 16px; padding: 20px 24px;
  box-shadow: var(--shadow);
}
header h1 { margin: 0; font-size: 22px; letter-spacing: -0.02em; }
.sub { color: var(--dim); font-size: 13px; margin-top: 4px; }
.header-actions { display: flex; gap: 10px; align-items: center; flex-wrap: wrap; }
button, .pill {
  background: var(--surface-2); color: var(--text); border: 1px solid var(--border);
  border-radius: 999px; padding: 7px 14px; font-size: 12.5px; font-weight: 600; cursor: pointer;
  font-family: inherit;
}
button:hover { border-color: var(--stream); }
button.active { background: var(--stream); border-color: var(--stream); color: var(--on-accent); }
.theme-switch { display: inline-flex; gap: 4px; align-items: center; font-size: 12px; color: var(--dim); }
.grid-3 { display: grid; grid-template-columns: repeat(auto-fit, minmax(280px, 1fr)); gap: 16px; }
.card {
  background: var(--surface); border: 1px solid var(--border); border-radius: 16px; padding: 20px;
  box-shadow: var(--shadow); min-width: 0;
}
.card h2 { margin: 0 0 6px; font-size: 16px; }
.card .hint { color: var(--dim); font-size: 12px; margin-bottom: 14px; }
.hero-card { position: relative; overflow: hidden; }
.hero-card::before { content: ""; position: absolute; top: 0; left: 0; right: 0; height: 4px; }
.hero-stream::before { background: var(--stream); }
.hero-artemis::before { background: var(--artemis); }
.hero-tail::before { background: var(--tail); }
.badge { display: inline-flex; font-size: 11px; font-weight: 600; padding: 3px 9px; border-radius: 999px; }
.badge-measured { background: var(--artemis-soft); color: var(--artemis); }
.badge-none { background: var(--muted-soft); color: var(--dim); }
.big-metric { font-size: 32px; font-weight: 700; letter-spacing: -0.03em; margin: 10px 0 4px; font-variant-numeric: tabular-nums; }
.kv { display: flex; justify-content: space-between; gap: 12px; font-size: 12.5px; padding: 5px 0; border-top: 1px solid var(--border); color: var(--dim); }
.kv strong { color: var(--text); font-variant-numeric: tabular-nums; text-align: right; }
.tabs { display: flex; flex-wrap: wrap; gap: 8px; margin-bottom: 14px; }
.legend { display: flex; gap: 16px; flex-wrap: wrap; font-size: 12px; color: var(--dim); margin: 6px 0 12px; }
.dot { display: inline-block; width: 10px; height: 10px; border-radius: 50%; margin-right: 6px; }
.chart { display: block; width: 100%; max-width: 860px; margin: 0 auto; }
.chart text { paint-order: stroke; stroke: var(--surface); stroke-width: 4px; stroke-linejoin: round; }
.nowrap { white-space: nowrap; }
.table-wrap { overflow-x: auto; }
table { width: 100%; border-collapse: collapse; font-size: 12px; font-variant-numeric: tabular-nums; }
th, td { text-align: left; padding: 8px 7px; border-bottom: 1px solid var(--border); vertical-align: top; }
th button {
  background: none; border: 0; border-radius: 4px; padding: 0; color: var(--dim);
  font-size: 11px; text-transform: uppercase; letter-spacing: 0.02em; text-align: left;
}
th[aria-sort] button { color: var(--text); }
td.yes { color: var(--artemis); font-weight: 600; }
td.no { color: var(--dim); }
td.partial { color: var(--tail); font-weight: 600; }
.dropzone {
  border: 1.5px dashed var(--border); border-radius: 12px; padding: 16px; text-align: center;
  background: var(--surface-2); color: var(--dim); font-size: 12.5px;
}
.dropzone.drag { border-color: var(--stream); color: var(--text); background: var(--stream-soft); }
code { background: var(--surface-2); padding: 2px 6px; border-radius: 5px; font-size: 11.5px; }
.foot { text-align: center; color: var(--dim); font-size: 11.5px; padding-bottom: 12px; }
.bar-row { display: grid; grid-template-columns: 130px 1fr 100px; gap: 12px; align-items: center; margin: 10px 0; font-size: 12.5px; }
.bar-track { height: 22px; background: var(--surface-2); border-radius: 8px; overflow: hidden; border: 1px solid var(--border); }
.bar-fill { height: 100%; border-radius: 7px; }
.box { background: var(--surface-2); border: 1px solid var(--border); border-radius: 12px; padding: 12px 14px; font-size: 12px; }
</style>
</head>
<body>
<div class="container">
  <header>
    <div>
      <h1>Stream vs Artemis vs TailRemote</h1>
      <div class="sub" id="metaLine">Carregando medições…</div>
    </div>
    <div class="header-actions">
      <div class="theme-switch" role="group" aria-label="Tema">
        <span>Tema</span>
        <button type="button" data-theme-choice="system">Sistema</button>
        <button type="button" data-theme-choice="light">Claro</button>
        <button type="button" data-theme-choice="dark">Escuro</button>
      </div>
      <label class="pill">
        Importar Artemis .log / TailRemote .json
        <input id="fileInput" type="file" accept=".log,.txt,.json" style="display:none;">
      </label>
    </div>
  </header>

  <section class="grid-3" id="heroGrid"></section>

  <section class="card" id="liveSection" style="display:none;">
    <h2>Sessões medidas — Mac ↔ Windows (Tailscale)</h2>
    <div class="hint" id="liveHint"></div>
    <div class="tabs" id="liveTabs"></div>
    <div class="hint" id="liveNote"></div>
    <svg id="liveSvg" class="chart"></svg>
    <div class="legend">
      <span><span class="dot" style="background:var(--stream)"></span>Host</span>
      <span><span class="dot" style="background:var(--client)"></span>Decodificação no cliente</span>
      <span><span class="dot" style="background:var(--tail)"></span>Fila + desenho no cliente</span>
    </div>
    <div class="table-wrap" id="liveTable"></div>
  </section>

  <section class="card">
    <h2>Codificação de vídeo neste Mac (VideoToolbox)</h2>
    <div class="hint" id="vtHint"></div>
    <svg id="vtSvg" class="chart"></svg>
    <div class="table-wrap" id="vtTable"></div>
  </section>

  <section class="card">
    <h2>Tamanho dos apps instalados</h2>
    <div class="hint" id="footHint"></div>
    <div id="footprintBars"></div>
    <div style="margin-top:16px;" id="loopbackBox"></div>
  </section>

  <section class="card">
    <h2>Matriz de Recursos</h2>
    <div class="tabs" id="matrixFilters"></div>
    <div class="table-wrap" id="matrixTable"></div>
    <div class="hint" style="margin:12px 0 0;">Lista de recursos conferida no código e nos apps instalados; não é medição.</div>
  </section>

  <section class="card">
    <h2>Importar sessões</h2>
    <div class="dropzone" id="dropzone">
      Arraste um arquivo <strong>Artemis-*.log</strong> (com <code>Global video stats</code>) ou um <strong>tailremote-stats.json</strong> (de <code>/api/sessions/:id/stats</code> + <code>getStats()</code>) aqui para atualizar os cartões do topo no navegador.
    </div>
    <div class="hint" style="margin-top:12px;margin-bottom:0;">
      Medir de novo: <code>python3 ferramentas/benchmark.py</code> · Só gerar a página: <code>python3 ferramentas/benchmark.py --from-results</code>
    </div>
  </section>

  <div class="foot">Funciona sem internet · Só valores medidos; o que não foi medido aparece como "—" ou "não medido".</div>
</div>

<script id="bench-data" type="application/json">__BENCH_DATA_JSON__</script>
<script>
(() => {
  const DATA = JSON.parse(document.getElementById('bench-data').textContent);
  let activeLiveId = '2880_420';
  let activeCategory = 'Todos';
  const imported = {};

  const el = (id) => document.getElementById(id);
  const has = (v) => v !== null && v !== undefined && v !== '';
  const val = (v) => (has(v) ? v : null);
  const txt = (v, suffix = '') => (has(v) ? `${v}${suffix}` : '—');
  const num = (v, digits, suffix = '') => (has(v)
    ? `${Number(v).toLocaleString('pt-BR', { minimumFractionDigits: digits, maximumFractionDigits: digits })}${suffix}`
    : '—');
  const date = (iso) => (iso ? `${iso.slice(8, 10)}/${iso.slice(5, 7)}/${iso.slice(0, 4)} ${iso.slice(11, 16)}` : '—');
  const time = (iso) => (iso ? Date.parse(iso) : null);
  const sum = (...values) => (values.every(has) ? values.reduce((a, b) => a + b, 0) : null);

  // ---------- tema ----------
  const themeButtons = document.querySelectorAll('[data-theme-choice]');
  const markTheme = () => themeButtons.forEach(b => {
    const on = b.dataset.themeChoice === window.benchTheme.get();
    b.classList.toggle('active', on);
    b.setAttribute('aria-pressed', on);
  });
  themeButtons.forEach(b => b.addEventListener('click', () => {
    window.benchTheme.set(b.dataset.themeChoice);
    markTheme();
  }));
  markTheme();

  // ---------- tabelas ordenáveis ----------
  // Cada célula: { v: valor para ordenar (número, texto ou null), t: texto exibido, cls }.
  function renderTable(hostId, key, headers, rows) {
    const storeKey = `bench-sort-${key}`;
    let sort = null;
    try { sort = JSON.parse(localStorage.getItem(storeKey)); } catch (e) {}
    const draw = () => {
      let ordered = rows.slice();
      if (sort && sort.col < headers.length) {
        ordered.sort((a, b) => {
          const x = a[sort.col].v, y = b[sort.col].v;
          if (!has(x) || !has(y)) return (has(x) ? 0 : 1) - (has(y) ? 0 : 1);
          const c = typeof x === 'number' && typeof y === 'number'
            ? x - y
            : String(x).localeCompare(String(y), 'pt-BR', { numeric: true });
          return c * sort.dir;
        });
      }
      const head = headers.map((h, i) => {
        const on = sort && sort.col === i;
        const aria = on ? ` aria-sort="${sort.dir === 1 ? 'ascending' : 'descending'}"` : '';
        const arrow = on ? (sort.dir === 1 ? '▲' : '▼') : '↕';
        return `<th${aria}><button type="button" data-col="${i}">${h} ${arrow}</button></th>`;
      }).join('');
      const body = ordered.map(r =>
        `<tr>${r.map(c => `<td class="${c.cls || ''}">${c.t}</td>`).join('')}</tr>`
      ).join('');
      el(hostId).innerHTML = `<table><thead><tr>${head}</tr></thead><tbody>${body}</tbody></table>`;
      el(hostId).querySelectorAll('th button').forEach(b => b.addEventListener('click', () => {
        const col = Number(b.dataset.col);
        if (!sort || sort.col !== col) sort = { col, dir: 1 };
        else if (sort.dir === 1) sort = { col, dir: -1 };
        else sort = null;
        try {
          if (sort) localStorage.setItem(storeKey, JSON.stringify(sort));
          else localStorage.removeItem(storeKey);
        } catch (e) {}
        draw();
      }));
    };
    draw();
  }

  const cell = (v, t, cls) => ({ v: val(v), t: t === undefined ? txt(v) : t, cls });
  const numCell = (v, digits, suffix = '') => cell(v, num(v, digits, suffix));

  el('metaLine').textContent = `${DATA.machine.cpu} · ${DATA.machine.os} · ${txt(DATA.machine.ram_gb, ' GB de RAM')} · Medições locais de ${date(DATA.generated_at)}`;

  // ---------- sessões ao vivo ----------
  const live = DATA.live_mac_win || {};
  const base = live.baseline || null;
  const after = live.after || null;
  const baseKey = Object.keys(base || {}).find(k => k.startsWith('stream_baseline_'));
  const baseStream = baseKey ? base[baseKey] : {};
  const baseCommit = baseKey ? baseKey.replace('stream_baseline_', '') : null;
  const trKey = Object.keys(base || {}).find(k => k.startsWith('tailremote_v'));
  const trVersion = trKey ? trKey.replace('tailremote_', '').replace(/_/g, '.') : null;
  const artVersion = DATA.apps.artemis?.version ? `v${DATA.apps.artemis.version}` : null;
  const art = base?.artemis_apollo || {};
  const trLive = trKey ? base[trKey].hevc_2880x1800_60 : null;
  const aDef = after?.host_capture_standalone?.defaults_4s_zero_overrides || {};
  const aBest = after?.host_capture_standalone?.ab2_best_2s || {};
  const aLive = after?.live_mac_win_tailscale || {};
  const bHost = baseStream?.host_capture_standalone || {};
  const bLive = baseStream?.live_mac_win_tailscale || {};

  function makeRow(name, when, version, m) {
    const cli = has(m.cli) ? m.cli : sum(m.dec, m.queue, m.ren);
    const hostOnly = !has(m.dec) || !has(m.queue) || !has(m.ren);
    return {
      name, when: val(when), version: val(version), chart: m.chart !== false,
      host: val(m.host), p95: val(m.p95), dec: val(m.dec), queue: val(m.queue), ren: val(m.ren),
      cli: val(cli), total: sum(m.host, cli), hostOnly,
      fps: val(m.fps), rtt: val(m.rtt), loss: val(m.loss), codec: val(m.codec),
    };
  }

  function lossText(m) {
    if (!m) return null;
    if (has(m.lost)) {
      const parts = [`${m.lost} perdas`];
      if (m.recovered) parts.push(`${m.recovered} recuperados (FEC)`);
      if (m.nacks) parts.push(`${m.nacks} NACK`);
      return parts.join(', ');
    }
    return has(m.drop_pct) ? `${num(m.drop_pct, 2)}% descartados` : null;
  }

  function streamRows(hostKey, liveKey) {
    const def = aDef[hostKey] || {};
    const best = aBest[hostKey] || {};
    const cli = aLive[liveKey] || {};
    const before = bHost[hostKey] || {};
    const beforeLive = bLive[liveKey] || {};
    const rows = [
      makeRow('Stream (depois)', after?.captured_at, after?.commit, {
        host: def.steady_mean_ms, p95: def.encode_p95_ms,
        dec: cli.decode_avg_ms, queue: cli.queue_avg_ms, ren: cli.render_avg_ms, cli: cli.client_total_ms,
        fps: cli.render_fps, rtt: cli.rtt_ms_steady, loss: lossText(cli), codec: cli.codec,
      }),
      makeRow('Stream (antes)', base?.captured_at, baseCommit, {
        host: before.encode_mean_ms,
        fps: beforeLive.fps, rtt: beforeLive.rtt_ms_steady, loss: lossText(beforeLive), codec: beforeLive.codec,
      }),
    ];
    if (has(best.steady_mean_ms)) {
      rows.push(makeRow('Stream (depois), melhor rodada de 2 s', after?.captured_at, after?.commit, {
        chart: false, host: best.steady_mean_ms, p95: best.encode_p95_ms,
      }));
    }
    return rows;
  }

  function artemisRow(key) {
    const m = art[key] || {};
    return makeRow('Artemis', base?.captured_at, artVersion, {
      host: m.host_avg_ms, dec: m.decode_avg_ms, queue: m.queue_avg_ms, ren: m.render_avg_ms,
      cli: m.client_total_ms, fps: m.fps, rtt: m.rtt_ms, loss: lossText(m), codec: m.codec,
    });
  }

  const tailEmpty = () => makeRow('TailRemote', base?.captured_at, trVersion, {});

  function liveProfiles() {
    if (!base && !after) return [];
    const tail = trLive ? makeRow('TailRemote', base?.captured_at, trVersion, {
      host: trLive.host_delta_encode_ms,
      fps: trLive.delta_fps_5s,
      codec: [trLive.encoder, has(trLive.target_bitrate_kbps) ? `${num(trLive.target_bitrate_kbps / 1000, 1)} Mbps (automático)` : null].filter(Boolean).join(', '),
    }) : tailEmpty();
    return [
      {
        id: '2880_420',
        label: '2880×1800@60 HEVC 4:2:0',
        note: 'No Artemis esta rodada pediu 4:4:4 e caiu para 4:2:0. É a segunda rodada, já aquecida; a primeira deu 4,8 ms no host.',
        rows: [...streamRows('hevc_2880x1800_60_420_game', 'hevc_2880x1800_60_420_game'),
          artemisRow('hevc_2880x1800_60_warm_yuv444_requested'), tail],
      },
      {
        id: '2880_444',
        label: '2880×1800@60 HEVC 4:4:4',
        note: 'O Artemis pediu 4:4:4 e caiu para 4:2:0: os números dele são de 4:2:0. No TailRemote não há medição em 4:4:4.',
        rows: [...streamRows('hevc_2880x1800_60_444_desktop', 'hevc_2880x1800_60_444_desktop'),
          artemisRow('hevc_2880x1800_60_warm_yuv444_requested'), tailEmpty()],
      },
      {
        id: '1080_120',
        label: '1920×1080, pedido 120, cena de 60 Hz',
        note: 'A cena do teste é de 60 Hz e a sessão entregou cerca de 60 fps: isto não mede 120 fps. No host, a medição correspondente é em 1728×1080.',
        rows: [...streamRows('hevc_1728x1080_120_420_game', 'hevc_1920x1080_120_420_game'),
          artemisRow('hevc_1920x1080_120'), tailEmpty()],
      },
    ];
  }

  const svgText = (x, y, content, opts = '') => `<text x="${x}" y="${y}" style="fill:var(--${opts.includes('dim') ? 'dim' : 'text'})" font-size="11.5" ${opts.replace('dim', '')}>${content}</text>`;
  const svgRect = (x, y, w, h, token) => `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="3" style="fill:var(--${token})"/>`;
  function budgetLine(x, bottom, token, label) {
    return `<line x1="${x}" y1="22" x2="${x}" y2="${bottom}" stroke-dasharray="4 4" stroke-width="1.3" style="stroke:var(--${token})"/>
      <text x="${x}" y="14" text-anchor="middle" font-size="10" font-weight="600" style="fill:var(--${token})">${label}</text>`;
  }

  function renderLive() {
    const list = liveProfiles();
    if (!list.length) return;
    el('liveSection').style.display = '';
    const scene = after?.hardware || base?.hardware || {};
    el('liveHint').textContent = `Condições: ${txt(scene.workload)}; rede ${txt(scene.network)}; amostra curta, de poucos segundos, uma rodada por linha. Host e cliente do Stream foram medidos em rodadas separadas, então a soma é uma aproximação. O tempo de ida e volta da rede não entra na soma. No Artemis, o valor do host é a latência de processamento informada no log; no Stream e no TailRemote, é o tempo de codificação.`;
    const lp = list.find(x => x.id === activeLiveId) || list[0];
    el('liveTabs').innerHTML = list.map(x =>
      `<button type="button" class="${x.id === lp.id ? 'active' : ''}" data-lid="${x.id}">${x.label}</button>`
    ).join('');
    el('liveTabs').querySelectorAll('button').forEach(b => {
      b.addEventListener('click', () => {
        activeLiveId = b.dataset.lid;
        renderLive();
      });
    });
    el('liveNote').textContent = lp.note;

    const rows = lp.rows.filter(r => r.chart);
    const value = (r) => (r.hostOnly ? r.host : r.total);
    const maxMs = Math.max(10, ...rows.map(r => value(r) || 0)) * 1.25;
    const x0 = 120, barW = 500, step = 40;
    const bottom = 28 + rows.length * step;
    const sc = (ms) => (ms / maxMs) * barW;
    let svg = budgetLine(x0 + sc(8.33), bottom, 'artemis', '8,3 ms');
    if (maxMs >= 16.67) svg += budgetLine(x0 + sc(16.67), bottom, 'tail', '16,7 ms');
    rows.forEach((r, idx) => {
      const y = 30 + idx * step;
      svg += svgText(x0 - 10, y + 16, r.name, 'text-anchor="end" font-weight="600"');
      if (!has(value(r))) {
        svg += svgText(x0 + 8, y + 16, 'não medido', 'dim');
        return;
      }
      let end = x0 + sc(r.host || 0);
      if (has(r.host)) svg += svgRect(x0, y, sc(r.host), 24, 'stream');
      if (!r.hostOnly && has(r.host)) {
        svg += svgRect(end, y, sc(r.dec), 24, 'client');
        end += sc(r.dec);
        svg += svgRect(end, y, sc(r.queue + r.ren), 24, 'tail');
        end += sc(r.queue + r.ren);
      }
      const label = has(value(r)) ? `${num(value(r), 2, ' ms')}${r.hostOnly ? ' (só host)' : ''}` : 'não medido';
      svg += svgText(end + 8, y + 16, label, 'font-weight="700"');
    });
    svg += svgText(x0, bottom + 16, '0 ms', 'dim');
    svg += svgText(x0 + barW, bottom + 16, num(maxMs, 1, ' ms'), 'dim text-anchor="end"');
    el('liveSvg').setAttribute('viewBox', `0 0 720 ${bottom + 24}`);
    el('liveSvg').innerHTML = svg;

    const clientCell = (r, v) => cell(v, has(v) ? num(v, 2) : (has(r.host) ? 'só host' : '—'), 'nowrap');
    renderTable('liveTable', 'live', [
      'Linha', 'Data', 'Commit / versão', 'Host (ms)', 'Host p95 (ms)', 'Decod. (ms)', 'Fila (ms)', 'Desenho (ms)',
      'Cliente (ms)', 'Host + cliente (ms)', 'FPS', 'RTT (ms)', 'Perdas', 'Codec',
    ], lp.rows.map(r => [
      cell(r.name),
      cell(time(r.when), date(r.when)),
      cell(r.version),
      cell(r.host, has(r.host) ? num(r.host, 2) : 'não medido'),
      numCell(r.p95, 2),
      clientCell(r, r.dec), clientCell(r, r.queue), clientCell(r, r.ren), clientCell(r, r.cli),
      clientCell(r, r.total),
      numCell(r.fps, 1), numCell(r.rtt, 1), cell(r.loss), cell(r.codec),
    ]));
  }

  // ---------- cartões do topo ----------
  function renderHeroes() {
    const when = date(DATA.generated_at);
    const lb = DATA.stream_loopback || {};
    const art2880 = art.hevc_2880x1800_60_warm_yuv444_requested;
    const art1080 = art.hevc_1920x1080_120;
    const artLog = imported.artemis || (art2880 ? null : DATA.artemis_imported);
    const trLog = imported.tailremote || (trLive ? null : DATA.tailremote_imported);
    const host = aDef.hevc_2880x1800_60_420_game;
    const cli2880 = aLive.hevc_2880x1800_60_420_game;
    const cli1080 = aLive.hevc_1920x1080_120_420_game;
    const cli444 = aLive.hevc_2880x1800_60_444_desktop;
    const vtProfile = DATA.profiles.find(p => p.measured_vt?.available);
    const appRow = (app) => ['App instalado', has(app.size_mb) ? `${num(app.size_mb, 2)} MB${app.arch ? ` · ${app.arch}` : ''}` : 'não medido'];
    const card = (cls, name, source, big, sub, rows) => ({ cls, name, source, big, sub, rows });
    const logWhen = (log) => (log?.imported_at ? `importado no navegador, arquivo de ${log.imported_at}` : `importado, gerado em ${when}`);

    let stream;
    if (has(host?.steady_mean_ms)) {
      stream = card('hero-stream', 'Stream', 'Medido Mac ↔ Windows', num(host.steady_mean_ms, 2, ' ms'),
        `codificação no host, média, 2880×1800 4:2:0, configuração padrão · ${date(after.captured_at)} · ${txt(after.commit)}`, []);
    } else if (vtProfile) {
      stream = card('hero-stream', 'Stream', 'Medido neste Mac', num(vtProfile.measured_vt.encode_ms, 2, ' ms'),
        `tempo por quadro, ${vtProfile.label}, ffmpeg + VideoToolbox · ${when}`, []);
    } else {
      stream = card('hero-stream', 'Stream', null, 'não medido', '', []);
    }
    stream.rows = [
      ['Cliente, 2880×1800@60', num(cli2880?.client_total_ms, 2, ' ms')],
      ['Cliente, 1920×1080 (cena 60 Hz)', num(cli1080?.client_total_ms, 2, ' ms')],
      ['FPS em 4:4:4', num(cli444?.render_fps, 1, ' fps')],
      appRow(DATA.apps.stream),
      ['Loopback QUIC', lb.available ? `${txt(lb.frames, ' pacotes')} · ${txt(lb.lost, ' perdas')}` : 'não medido'],
    ];

    let artemis;
    if (artLog && has(artLog.host_avg_ms)) {
      artemis = card('hero-artemis', 'Artemis (Apollo)', 'Importado', num(artLog.host_avg_ms, 2, ' ms'),
        `latência média do host no log · ${logWhen(artLog)}`, [
          ['Decodificação', num(artLog.decode_ms, 2, ' ms')],
          ['Desenho', num(artLog.render_ms, 2, ' ms')],
          ['RTT da rede', num(artLog.network_rtt_ms, 1, ' ms')],
          appRow(DATA.apps.artemis),
        ]);
    } else {
      artemis = card('hero-artemis', 'Artemis (Apollo)', art2880 ? 'Medido Mac ↔ Windows' : null,
        has(art2880?.host_avg_ms) ? num(art2880.host_avg_ms, 2, ' ms') : 'não medido',
        art2880 ? `latência média do host, 2880×1800@60, 4:2:0 · ${date(base.captured_at)} · ${txt(artVersion)}` : '', [
          ['Cliente, 2880×1800@60', num(art2880?.client_total_ms, 2, ' ms')],
          ['Cliente, 1920×1080 (cena 60 Hz)', num(art1080?.client_total_ms, 2, ' ms')],
          ['FPS em 2880×1800', num(art2880?.fps, 1, ' fps')],
          appRow(DATA.apps.artemis),
          ['RTT da rede', num(art2880?.rtt_ms, 1, ' ms')],
        ]);
    }

    let tail;
    if (trLog && has(trLog.encode_ms)) {
      tail = card('hero-tail', 'TailRemote', 'Importado', num(trLog.encode_ms, 2, ' ms'),
        `codificação média no host · ${logWhen(trLog)}`, [
          ['Decodificação', num(trLog.decode_ms, 2, ' ms')],
          ['RTT da rede', num(trLog.rtt_ms, 1, ' ms')],
          appRow(DATA.apps.tailremote),
        ]);
    } else {
      tail = card('hero-tail', 'TailRemote', trLive ? 'Medido Mac ↔ Windows (só host)' : null,
        has(trLive?.host_delta_encode_ms) ? num(trLive.host_delta_encode_ms, 2, ' ms') : 'não medido',
        trLive ? `codificação no host em 5 s, 2880×1800 · ${date(base.captured_at)} · ${txt(trVersion)}` : '', [
          ['FPS no host', num(trLive?.delta_fps_5s, 1, ' fps')],
          ['Bitrate alvo (automático)', has(trLive?.target_bitrate_kbps) ? num(trLive.target_bitrate_kbps / 1000, 2, ' Mbps') : '—'],
          ['Cliente', 'não medido'],
          appRow(DATA.apps.tailremote),
        ]);
    }

    el('heroGrid').innerHTML = [stream, artemis, tail].map(c => `
      <div class="card hero-card ${c.cls}">
        <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;">
          <h2 style="margin:0;">${c.name}</h2>
          <span class="badge ${c.source ? 'badge-measured' : 'badge-none'}">${c.source || 'não medido'}</span>
        </div>
        <div class="big-metric">${c.big}</div>
        <div class="hint" style="margin-bottom:10px;">${c.sub}</div>
        ${c.rows.map(([k, v]) => `<div class="kv"><span>${k}</span><strong>${v}</strong></div>`).join('')}
      </div>
    `).join('');
  }

  // ---------- VideoToolbox ----------
  function renderVt() {
    el('vtHint').textContent = `Medido em ${date(DATA.generated_at)} (commit não registrado). Tempo por quadro = duração total do ffmpeg dividida pelo número de quadros, com o padrão de teste gerado no mesmo processo; não é a latência de um quadro. O perfil 4:4:4 foi codificado com entrada yuv420p, então não mede 4:4:4.`;
    const measured = DATA.profiles.map(p => ({ p, vt: p.measured_vt?.available ? p.measured_vt : {} }));
    const maxMs = Math.max(18, ...measured.map(m => m.vt.encode_ms || 0)) * 1.15;
    const x0 = 120, barW = 500, step = 32;
    const bottom = 28 + measured.length * step;
    const sc = (ms) => (ms / maxMs) * barW;
    let svg = budgetLine(x0 + sc(8.33), bottom, 'artemis', '8,3 ms (120 fps)')
      + budgetLine(x0 + sc(16.67), bottom, 'tail', '16,7 ms (60 fps)');
    measured.forEach(({ p, vt }, idx) => {
      const y = 30 + idx * step;
      svg += svgText(x0 - 10, y + 14, p.label, 'text-anchor="end" font-weight="600"');
      if (!has(vt.encode_ms)) {
        svg += svgText(x0 + 8, y + 14, 'não medido', 'dim');
        return;
      }
      svg += svgRect(x0, y, sc(vt.encode_ms), 20, 'stream');
      svg += svgText(x0 + sc(vt.encode_ms) + 8, y + 14, num(vt.encode_ms, 2, ' ms'), 'font-weight="700"');
    });
    svg += svgText(x0, bottom + 16, '0 ms', 'dim');
    svg += svgText(x0 + barW, bottom + 16, num(maxMs, 1, ' ms'), 'dim text-anchor="end"');
    el('vtSvg').setAttribute('viewBox', `0 0 720 ${bottom + 24}`);
    el('vtSvg').innerHTML = svg;

    renderTable('vtTable', 'vt', [
      'Perfil', 'Resolução', 'FPS alvo', 'Bitrate pedido (Mbps)', 'Quadros', 'Duração (s)', 'Tempo por quadro (ms)',
      'Quadros por segundo', 'CPU (%)', 'RAM (MB)', 'Orçamento (ms)', 'Situação',
    ], measured.map(({ p, vt }) => {
      const ok = has(vt.within_budget);
      return [
        cell(p.label),
        cell(p.width * p.height, `${p.width}×${p.height}`),
        numCell(p.fps, 0), numCell(p.bitrate_kbps / 1000, 0),
        numCell(vt.frames, 0), numCell(vt.rtime_s, 3),
        cell(vt.encode_ms, has(vt.encode_ms) ? num(vt.encode_ms, 2) : 'não medido'),
        numCell(vt.achieved_fps, 1), numCell(vt.cpu_pct, 1), numCell(vt.rss_mb, 1), numCell(p.budget_ms, 2),
        cell(ok ? (vt.within_budget ? 0 : 1) : null,
          ok ? (vt.within_budget ? 'Dentro do orçamento' : 'Acima do orçamento') : 'não medido',
          ok ? (vt.within_budget ? 'yes' : 'partial') : 'no'),
      ];
    }));
  }

  // ---------- tamanho dos apps ----------
  function renderFootprint() {
    el('footHint').innerHTML = `Medido com <code>du -sk</code> em <code>/Applications</code> neste Mac em ${date(DATA.generated_at)} (commit não registrado).`;
    const entries = ['stream', 'artemis', 'tailremote'].map((id, i) => {
      const app = DATA.apps[id] || {};
      return {
        label: `${app.name || id}${app.version ? ` v${app.version}` : ''}`,
        mb: val(app.size_mb),
        color: ['var(--stream)', 'var(--artemis)', 'var(--tail)'][i],
      };
    });
    const maxMb = Math.max(1, ...entries.map(e => e.mb || 0));
    el('footprintBars').innerHTML = entries.map(e => `
      <div class="bar-row">
        <div style="font-weight:600;">${e.label}</div>
        <div class="bar-track"><div class="bar-fill" style="width:${has(e.mb) ? Math.max(1, (e.mb / maxMb) * 100) : 0}%;background:${e.color};"></div></div>
        <div style="text-align:right;">${has(e.mb) ? num(e.mb, 2, ' MB') : 'não medido'}</div>
      </div>
    `).join('');

    const lb = DATA.stream_loopback || {};
    el('loopbackBox').innerHTML = lb.available
      ? `<div class="box">
           <div style="font-weight:700;color:var(--artemis);margin-bottom:6px;">Stream: loopback QUIC, medido em ${date(DATA.generated_at)}</div>
           <div class="kv"><span>Duração</span><strong>${num(lb.elapsed_s, 2, ' s')}</strong></div>
           <div class="kv"><span>Quadros/pacotes</span><strong>${txt(lb.frames)}</strong></div>
           <div class="kv"><span>Perdas</span><strong>${txt(lb.lost)}</strong></div>
           <div class="kv"><span>Vazão</span><strong>${num(lb.mbps, 2, ' Mbps')}</strong></div>
         </div>`
      : `<div class="hint" style="margin:0;">Loopback QUIC: não medido${lb.error ? ` (${lb.error})` : ''}.</div>`;
  }

  // ---------- matriz ----------
  function renderMatrix() {
    const cats = ['Todos', ...new Set(DATA.feature_matrix.map(r => r.category))];
    el('matrixFilters').innerHTML = cats.map(c =>
      `<button type="button" class="${c === activeCategory ? 'active' : ''}" data-cat="${c}">${c}</button>`
    ).join('');
    el('matrixFilters').querySelectorAll('button').forEach(b => {
      b.addEventListener('click', () => {
        activeCategory = b.dataset.cat;
        renderMatrix();
      });
    });

    const support = (t) => {
      const rank = t.startsWith('Sim') ? 0 : (t.startsWith('Não') ? 2 : 1);
      return cell(`${rank} ${t}`, t, ['yes', 'partial', 'no'][rank]);
    };
    const rows = DATA.feature_matrix.filter(r => activeCategory === 'Todos' || r.category === activeCategory);
    renderTable('matrixTable', 'matrix', ['Categoria', 'Recurso', 'Stream', 'Artemis (Apollo)', 'TailRemote'],
      rows.map(r => [cell(r.category), cell(r.feature), support(r.stream), support(r.artemis), support(r.tailremote)]));
  }

  // ---------- importação ----------
  function ingestText(file, content) {
    const name = file.name;
    const stamp = new Date(file.lastModified).toLocaleDateString('pt-BR');
    try {
      if (name.endsWith('.json')) {
        const obj = JSON.parse(content);
        const host = obj.host || obj;
        const client = obj.client || {};
        const encode = val(host.encodeMs) ?? (host.framesEncoded && has(host.totalEncodeTime) ? (host.totalEncodeTime * 1000) / host.framesEncoded : null);
        if (!has(encode)) throw new Error('sem tempo de codificação no arquivo');
        imported.tailremote = {
          imported_at: stamp,
          encode_ms: encode,
          decode_ms: val(client.decodeMs) ?? (client.framesDecoded && has(client.totalDecodeTime) ? (client.totalDecodeTime * 1000) / client.framesDecoded : null),
          rtt_ms: has(client.currentRoundTripTime) ? client.currentRoundTripTime * 1000 : val(client.rttMs),
        };
      } else {
        const grab = (re) => { const m = content.match(re); return m ? parseFloat(m[1]) : null; };
        const hostAvg = grab(/Host processing latency min\/max\/average:\s*[0-9.]+\/[0-9.]+\/([0-9.]+)\s*ms/);
        if (!has(hostAvg)) throw new Error('sem latência do host no log');
        imported.artemis = {
          imported_at: stamp,
          host_avg_ms: hostAvg,
          network_rtt_ms: grab(/Average network latency:\s*([0-9.]+)\s*ms/),
          decode_ms: grab(/Average decoding time:\s*([0-9.]+)\s*ms/),
          render_ms: grab(/Average rendering time.*?:\s*([0-9.]+)\s*ms/),
        };
      }
      renderHeroes();
      el('dropzone').textContent = `✓ Importado: ${name}`;
    } catch (err) {
      el('dropzone').textContent = `⚠ Falha ao ler ${name}: ${err.message}`;
    }
  }

  const dz = el('dropzone');
  dz.addEventListener('dragover', (e) => { e.preventDefault(); dz.classList.add('drag'); });
  dz.addEventListener('dragleave', () => dz.classList.remove('drag'));
  dz.addEventListener('drop', (e) => {
    e.preventDefault();
    dz.classList.remove('drag');
    const file = e.dataTransfer.files[0];
    if (file) file.text().then(content => ingestText(file, content));
  });
  el('fileInput').addEventListener('change', (e) => {
    const file = e.target.files[0];
    if (file) file.text().then(content => ingestText(file, content));
  });

  renderHeroes();
  renderLive();
  renderVt();
  renderFootprint();
  renderMatrix();
})();
</script>
</body>
</html>
"""


def render_html(results: dict[str, Any]) -> str:
    # Escape closing script tags defensively.
    payload = json.dumps(results, ensure_ascii=False, indent=2).replace("</script>", "<\\/script>")
    return HTML_TEMPLATE.replace("__BENCH_DATA_JSON__", payload)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Stream vs Artemis vs TailRemote Visual Benchmark")
    parser.add_argument("--frames", type=int, default=120, help="Frames por perfil VideoToolbox (default: 120)")
    parser.add_argument("--seconds", type=int, default=4, help="Duração do loopback QUIC do Stream (default: 4)")
    parser.add_argument("--skip-encode", action="store_true", help="Pula benchmark ffmpeg VideoToolbox")
    parser.add_argument("--skip-loopback", action="store_true", help="Pula `stream check`")
    parser.add_argument("--tailremote-url", default="http://127.0.0.1:7444", help="URL local do TailRemote")
    parser.add_argument("--import-artemis-log", help="Arquivo Artemis-*.log com Global video stats")
    parser.add_argument("--import-tailremote-stats", help="JSON exportado de /api/sessions/:id/stats")
    parser.add_argument("--output", default=str(ROOT / "benchmark.html"), help="Caminho do HTML final")
    parser.add_argument(
        "--from-results",
        action="store_true",
        help="Só gera o HTML a partir do results.json existente, sem medir nada",
    )
    args = parser.parse_args(argv)

    results_path = EVID_DIR / "results.json"
    if args.from_results:
        results = json.loads(results_path.read_text(encoding="utf-8"))
        # A lista de recursos não é medição: vale a versão atual do código.
        results.pop("radar_axes", None)
        results["feature_matrix"] = build_feature_matrix()
    else:
        results = collect_results(args)
        EVID_DIR.mkdir(parents=True, exist_ok=True)
        results_path.write_text(json.dumps(results, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")

    html = render_html(results)
    out_path = Path(args.output)
    out_path.write_text(html, encoding="utf-8")
    (EVID_DIR / "index.html").write_text(html, encoding="utf-8")

    print(f"OK results={results_path}")
    print(f"OK html={out_path}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
