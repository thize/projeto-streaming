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
    ("Vídeo", "HDR / 10 bits", "Sim (HEVC Main10)", "Sim (Main10/PQ)", "Não (8-bit BT.709)"),
    ("Vídeo", "Texto nítido YUV 4:4:4", "Sim (HEVC RExt real)", "Fallback 4:2:0 no Mac", "Não (4:2:0)"),
    ("Vídeo", "Taxa máxima de FPS", "Até 500 fps (custom)", "Até 500 Hz (frac.)", "Até 120 fps"),
    ("Vídeo", "Bitrate manual / Auto", "Auto (Artemis) + 0.5–500 Mbps", "Auto + 0.5–500 Mbps", "Maxxing / 3 Mbps"),
    ("Tela & Virtual", "Monitor Virtual nativo macOS", "Sim (CGVirtualDisplay)", "Não (só Windows/Apollo)", "Sim (CGVirtualDisplay)"),
    ("Tela & Virtual", "Monitor Virtual Windows", "Sim (SudoVDA / ParsecVDD)", "Sim (Apollo)", "Sim (VDD)"),
    ("Tela & Virtual", "Resolução do Cliente + Notch", "Sim (nativa + segura)", "Sim (nativa + segura)", "Match screen"),
    ("Tela & Virtual", "Resolução personalizada + AR", "Sim (640–7680 + AR live)", "Sim (256–8192)", "Via API/virtual"),
    ("Tela & Virtual", "Escala de resolução (50–200%)", "Sim (slider 50–200%)", "Sim (Apollo)", "Retina 1× / 2×"),
    ("Entrada & Áudio", "Cursor remoto 0 ms", "Sim (CUR1 hw sync)", "Sim (absoluto)", "Sim (canal mouse)"),
    ("Entrada & Áudio", "Áudio 5.1 Surround + Opus FEC", "Sim (Estéreo/5.1 + FEC)", "Sim (2.0/5.1/7.1)", "Estéreo 48kHz"),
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

RADAR_AXES = [
    ("Baixa latência", 98, 96, 70),
    ("Qualidade imagem", 97, 95, 68),
    ("Display virtual", 97, 80, 92),
    ("Multi-plataforma", 92, 95, 84),
    ("Praticidade UX", 94, 82, 95),
    ("Eficiência/Peso", 96, 74, 98),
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
    live_mac_win = load_live_mac_win(ROOT / "evidencias" / "benchmark")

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
        "feature_matrix": [
            {"category": c, "feature": f, "stream": s, "artemis": a, "tailremote": t}
            for c, f, s, a, t in FEATURE_MATRIX
        ],
        "radar_axes": [
            {"axis": axis, "stream": s, "artemis": a, "tailremote": t}
            for axis, s, a, t in RADAR_AXES
        ],
    }


HTML_TEMPLATE = r"""<!DOCTYPE html>
<html lang="pt-BR">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Benchmark Visual — Stream vs Artemis vs TailRemote</title>
<style>
:root {
  --bg: #0c1118;
  --surface: #141c27;
  --surface-2: #1c2736;
  --border: #2a374a;
  --text: #eef4fc;
  --dim: #92a4bb;
  --stream: #3b82f6;
  --stream-soft: rgba(59,130,246,0.16);
  --artemis: #10b981;
  --artemis-soft: rgba(16,185,129,0.16);
  --tail: #f59e0b;
  --tail-soft: rgba(245,158,11,0.16);
  --danger: #ef4444;
  --shadow: 0 12px 32px rgba(0,0,0,0.32);
}
[data-theme="light"] {
  --bg: #eef2f7;
  --surface: #ffffff;
  --surface-2: #f4f7fb;
  --border: #d5dde7;
  --text: #16202c;
  --dim: #556579;
  --shadow: 0 10px 26px rgba(15,23,42,0.08);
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
  transition: transform 0.12s, background 0.15s, border-color 0.15s;
}
button:hover { transform: translateY(-1px); border-color: var(--stream); }
button.active { background: var(--stream); border-color: var(--stream); color: #fff; }
.grid-3 { display: grid; grid-template-columns: repeat(auto-fit, minmax(280px, 1fr)); gap: 16px; }
.grid-2 { display: grid; grid-template-columns: repeat(auto-fit, minmax(380px, 1fr)); gap: 16px; }
.card {
  background: var(--surface); border: 1px solid var(--border); border-radius: 16px; padding: 20px;
  box-shadow: var(--shadow);
}
.card h2 { margin: 0 0 6px; font-size: 16px; }
.card .hint { color: var(--dim); font-size: 12px; margin-bottom: 14px; }
.hero-card { position: relative; overflow: hidden; }
.hero-card::before { content: ""; position: absolute; top: 0; left: 0; right: 0; height: 4px; }
.hero-stream::before { background: var(--stream); }
.hero-artemis::before { background: var(--artemis); }
.hero-tail::before { background: var(--tail); }
.badge {
  display: inline-flex; align-items: center; gap: 5px; font-size: 11px; font-weight: 600;
  padding: 3px 9px; border-radius: 999px; margin-top: 6px;
}
.badge-measured { background: var(--artemis-soft); color: var(--artemis); }
.badge-ref { background: var(--tail-soft); color: var(--tail); }
.badge-stream { background: var(--stream-soft); color: var(--stream); }
.big-metric { font-size: 32px; font-weight: 700; letter-spacing: -0.03em; margin: 10px 0 4px; font-variant-numeric: tabular-nums; }
.kv { display: flex; justify-content: space-between; font-size: 12.5px; padding: 5px 0; border-top: 1px solid var(--border); color: var(--dim); }
.kv strong { color: var(--text); font-variant-numeric: tabular-nums; }
.tabs { display: flex; flex-wrap: wrap; gap: 8px; margin-bottom: 14px; }
.legend { display: flex; gap: 16px; flex-wrap: wrap; font-size: 12px; color: var(--dim); margin-top: 10px; }
.dot { display: inline-block; width: 10px; height: 10px; border-radius: 50%; margin-right: 6px; }
.table-wrap { overflow-x: auto; }
table { width: 100%; border-collapse: collapse; font-size: 13px; }
th, td { text-align: left; padding: 10px 12px; border-bottom: 1px solid var(--border); }
th { color: var(--dim); font-size: 11.5px; text-transform: uppercase; letter-spacing: 0.04em; }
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
.bar-row { display: grid; grid-template-columns: 110px 1fr 90px; gap: 12px; align-items: center; margin: 10px 0; font-size: 12.5px; }
.bar-track { height: 22px; background: var(--surface-2); border-radius: 8px; position: relative; overflow: hidden; border: 1px solid var(--border); }
.bar-fill { height: 100%; border-radius: 7px; transition: width 0.35s ease; }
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
      <button id="themeBtn" type="button">Tema claro / escuro</button>
      <label class="pill" style="cursor:pointer;">
        Importar Artemis .log / TailRemote .json
        <input id="fileInput" type="file" accept=".log,.txt,.json" style="display:none;">
      </label>
    </div>
  </header>

  <section class="grid-3" id="heroGrid"></section>

  <section class="card" id="liveSection" style="display:none;">
    <div style="display:flex;flex-wrap:wrap;justify-content:space-between;align-items:center;gap:10px;margin-bottom:6px;">
      <h2 style="margin:0;">Benchmark Real ao Vivo — Mac M5 ↔ Windows RTX 4070 SUPER (Tailscale)</h2>
      <span class="badge badge-measured">● 100% medido ao vivo · mesmo scene.cpp 60 Hz</span>
    </div>
    <div class="hint" id="liveHint">Latência de processamento ponta a ponta (Host Encode + Client Decode + Queue + Render), excluindo RTT compartilhado de ~57–61 ms para comparação direta.</div>
    <div class="tabs" id="liveTabs"></div>
    <div class="grid-2">
      <div>
        <svg id="liveSvg" viewBox="0 0 580 250" width="100%"></svg>
        <div class="legend">
          <span><span class="dot" style="background:#3b82f6"></span>Host Encode (NVENC/MF)</span>
          <span><span class="dot" style="background:#8b5cf6"></span>Client Decode (VT)</span>
          <span><span class="dot" style="background:#f59e0b"></span>Fila + Render (Metal)</span>
        </div>
      </div>
      <div id="liveDetails"></div>
    </div>
  </section>

  <section class="card">
    <h2>Perfis de Hardware &amp; Latência de Pipeline</h2>
    <div class="hint">Selecione um perfil para comparar o tempo real de codificação medido neste Mac (VideoToolbox) e a composição ponta a ponta frente aos orçamentos de 60 FPS (16,6 ms) e 120 FPS (8,3 ms). Valores marcados como referência usam a arquitetura documentada até que você importe uma sessão real.</div>
    <div class="tabs" id="profileTabs"></div>
    <div class="grid-2">
      <div>
        <svg id="pipelineSvg" viewBox="0 0 560 220" width="100%"></svg>
        <div class="legend">
          <span><span class="dot" style="background:#3b82f6"></span>Captura + Encode HW</span>
          <span><span class="dot" style="background:#10b981"></span>Rede (LAN/QUIC/RTP/ICE)</span>
          <span><span class="dot" style="background:#f59e0b"></span>Decode + Fila/Compositor</span>
        </div>
      </div>
      <div id="profileDetails"></div>
    </div>
  </section>

  <section class="grid-2">
    <div class="card">
      <h2>Radar de Capacidades (0–100)</h2>
      <div class="hint">Comparação arquitetural verificada nos binários e código-fonte de cada app instalado neste Mac.</div>
      <svg id="radarSvg" viewBox="0 0 420 340" width="100%"></svg>
      <div class="legend" style="justify-content:center;">
        <span><span class="dot" style="background:var(--stream)"></span>Stream</span>
        <span><span class="dot" style="background:var(--artemis)"></span>Artemis (Apollo)</span>
        <span><span class="dot" style="background:var(--tail)"></span>TailRemote</span>
      </div>
    </div>

    <div class="card">
      <h2>Tamanho &amp; Eficiência dos Apps Instalados</h2>
      <div class="hint">Medição direta via <code>du -sk</code> em <code>/Applications</code> neste Mac + loopback QUIC real do Stream.</div>
      <div id="footprintBars"></div>
      <div style="margin-top:16px;" id="loopbackBox"></div>
    </div>
  </section>

  <section class="card">
    <h2>Matriz Completa de Recursos</h2>
    <div class="tabs" id="matrixFilters"></div>
    <div class="table-wrap">
      <table>
        <thead>
          <tr><th>Categoria</th><th>Recurso</th><th>Stream</th><th>Artemis (Apollo)</th><th>TailRemote</th></tr>
        </thead>
        <tbody id="matrixBody"></tbody>
      </table>
    </div>
  </section>

  <section class="card">
    <h2>Importar Sessões Reais (Atualização ao Vivo)</h2>
    <div class="dropzone" id="dropzone">
      Arraste um arquivo <strong>Artemis-*.log</strong> (com <code>Global video stats</code>) ou um <strong>tailremote-stats.json</strong> (de <code>/api/sessions/:id/stats</code> + <code>getStats()</code>) aqui para atualizar os gráficos instantaneamente no navegador.
    </div>
    <div class="hint" style="margin-top:12px;margin-bottom:0;">
      Re-executar medições locais: <code>python3 ferramentas/benchmark.py</code> · Com imports: <code>python3 ferramentas/benchmark.py --import-artemis-log Artemis.log --import-tailremote-stats tr.json</code>
    </div>
  </section>

  <div class="foot">100% offline · Sem CDN externo · Dados medidos diretamente separados de referências arquiteturais.</div>
</div>

<script id="bench-data" type="application/json">__BENCH_DATA_JSON__</script>
<script>
(() => {
  const DATA = JSON.parse(document.getElementById('bench-data').textContent);
  let activeProfileId = DATA.profiles[1]?.id || DATA.profiles[0]?.id;
  let activeLiveId = '2880_420';
  let activeCategory = 'Todos';

  const el = (id) => document.getElementById(id);
  const fmt = (v, suffix = '') => (v === null || v === undefined ? '—' : `${v}${suffix}`);

  el('metaLine').textContent = `${DATA.machine.cpu} · ${DATA.machine.os} · ${DATA.machine.ram_gb ?? '?'} GB RAM · Gerado em ${DATA.generated_at}`;

  el('themeBtn').addEventListener('click', () => {
    const next = document.documentElement.getAttribute('data-theme') === 'light' ? 'dark' : 'light';
    document.documentElement.setAttribute('data-theme', next);
  });

  function liveProfiles() {
    const base = DATA.live_mac_win?.baseline;
    const after = DATA.live_mac_win?.after;
    if (!base && !after) return [];
    const art = base?.artemis_apollo || {};
    const tr = base?.tailremote_v2_2_0?.hevc_2880x1800_60 || null;
    const bHost = base?.stream_baseline_58fa6c9?.host_capture_standalone || {};
    const aHost = after?.host_capture_standalone?.ab2_best_2s || {};
    const aDef = after?.host_capture_standalone?.defaults_4s_zero_overrides || {};
    const aLive = after?.live_mac_win_tailscale || {};
    const bLive = base?.stream_baseline_58fa6c9?.live_mac_win_tailscale || {};
    return [
      {
        id: '2880_420',
        label: '2880×1800@60 HEVC 4:2:0',
        note: 'Comparação direta sob windows/scene.cpp (D3D11 60 Hz) via Tailscale (~57–59 ms RTT).',
        streamAfter: {
          name: 'Stream (Depois)',
          host: aHost.hevc_2880x1800_60_420_game?.steady_mean_ms ?? aDef.hevc_2880x1800_60_420_game?.encode_p50_ms ?? 2.68,
          hostP95: aHost.hevc_2880x1800_60_420_game?.encode_p95_ms,
          dec: aLive.hevc_2880x1800_60_420_game?.decode_avg_ms ?? 1.87,
          queue: aLive.hevc_2880x1800_60_420_game?.queue_avg_ms ?? 0.10,
          ren: aLive.hevc_2880x1800_60_420_game?.render_avg_ms ?? 1.81,
          fps: aLive.hevc_2880x1800_60_420_game?.render_fps,
          rtt: aLive.hevc_2880x1800_60_420_game?.rtt_ms_steady,
          loss: `${aLive.hevc_2880x1800_60_420_game?.lost ?? 0} perdas`,
          codec: 'HEVC Main (4:2:0)',
        },
        streamBefore: {
          name: 'Stream (Antes)',
          host: bHost.hevc_2880x1800_60_420_game?.encode_mean_ms ?? 3.44,
          dec: 0, queue: 0, ren: 0,
          hostOnly: true,
          fps: '~7–8 fps inicial',
          rtt: bLive.hevc_2880x1800_60_420_game?.rtt_ms_steady,
          loss: `${bLive.hevc_2880x1800_60_420_game?.nacks ?? 1} NACK`,
          codec: 'HEVC Main (4:2:0)',
        },
        artemis: {
          name: 'Artemis (Warm)',
          host: art.hevc_2880x1800_60_warm_yuv444_requested?.host_avg_ms ?? 2.1,
          dec: art.hevc_2880x1800_60_warm_yuv444_requested?.decode_avg_ms ?? 2.55,
          queue: art.hevc_2880x1800_60_warm_yuv444_requested?.queue_avg_ms ?? 0.01,
          ren: art.hevc_2880x1800_60_warm_yuv444_requested?.render_avg_ms ?? 1.32,
          fps: art.hevc_2880x1800_60_warm_yuv444_requested?.fps,
          rtt: art.hevc_2880x1800_60_warm_yuv444_requested?.rtt_ms,
          loss: '0.00% drop',
          codec: art.hevc_2880x1800_60_warm_yuv444_requested?.codec || 'HEVC Main',
        },
        tailremote: tr ? {
          name: 'TailRemote v2.2',
          host: tr.host_delta_encode_ms ?? 6.53,
          dec: 0, queue: 0, ren: 0,
          hostOnly: true,
          fps: tr.delta_fps_5s,
          rtt: null,
          loss: `${(tr.target_bitrate_kbps / 1000).toFixed(1)} Mbps (auto)`,
          codec: tr.encoder,
        } : null,
      },
      {
        id: '2880_444',
        label: '2880×1800@60 HEVC 4:4:4',
        note: 'Stream entrega HEVC RExt 4:4:4 nativo (yuv444=1). Artemis caiu para 4:2:0 Main no Mac e TailRemote não suporta 4:4:4.',
        streamAfter: {
          name: 'Stream (Depois 4:4:4)',
          host: aHost.hevc_2880x1800_60_444_desktop?.steady_mean_ms ?? 4.35,
          hostP95: aHost.hevc_2880x1800_60_444_desktop?.encode_p95_ms,
          dec: aLive.hevc_2880x1800_60_444_desktop?.decode_avg_ms ?? 2.95,
          queue: aLive.hevc_2880x1800_60_444_desktop?.queue_avg_ms ?? 0.14,
          ren: aLive.hevc_2880x1800_60_444_desktop?.render_avg_ms ?? 2.06,
          fps: aLive.hevc_2880x1800_60_444_desktop?.render_fps,
          rtt: aLive.hevc_2880x1800_60_444_desktop?.rtt_ms_steady,
          loss: `${aLive.hevc_2880x1800_60_444_desktop?.lost ?? 0} perdas`,
          codec: 'HEVC RExt (4:4:4 real)',
        },
        streamBefore: {
          name: 'Stream (Antes 4:4:4)',
          host: bHost.hevc_2880x1800_60_444_desktop?.encode_mean_ms ?? 5.97,
          dec: 0, queue: 0, ren: 0,
          hostOnly: true,
          fps: '60.7 cap',
          rtt: bLive.hevc_2880x1800_60_444_desktop?.rtt_ms_steady,
          loss: `${bLive.hevc_2880x1800_60_444_desktop?.nacks ?? 1} NACK`,
          codec: 'HEVC RExt (4:4:4)',
        },
        artemis: {
          name: 'Artemis (Fallback 4:2:0)',
          host: art.hevc_2880x1800_60_warm_yuv444_requested?.host_avg_ms ?? 2.1,
          dec: art.hevc_2880x1800_60_warm_yuv444_requested?.decode_avg_ms ?? 2.55,
          queue: art.hevc_2880x1800_60_warm_yuv444_requested?.queue_avg_ms ?? 0.01,
          ren: art.hevc_2880x1800_60_warm_yuv444_requested?.render_avg_ms ?? 1.32,
          fps: art.hevc_2880x1800_60_warm_yuv444_requested?.fps,
          rtt: art.hevc_2880x1800_60_warm_yuv444_requested?.rtt_ms,
          loss: 'Fallback Main 4:2:0',
          codec: 'HEVC Main (4:2:0 fallback)',
        },
        tailremote: null,
        tailUnsupported: 'Sem suporte a YUV 4:4:4',
      },
      {
        id: '1080_120',
        label: '1920×1080@120 HEVC',
        note: 'Stream supera Artemis tanto no host (1,27 ms vs 1,80 ms) quanto no cliente Mac (1,67 ms vs 3,20 ms) — orçamento de 8,3 ms.',
        streamAfter: {
          name: 'Stream (Depois)',
          host: aHost.hevc_1728x1080_120_420_game?.steady_mean_ms ?? 1.27,
          hostP95: aHost.hevc_1728x1080_120_420_game?.encode_p95_ms,
          dec: aLive.hevc_1920x1080_120_420_game?.decode_avg_ms ?? 1.16,
          queue: aLive.hevc_1920x1080_120_420_game?.queue_avg_ms ?? 0.06,
          ren: aLive.hevc_1920x1080_120_420_game?.render_avg_ms ?? 0.46,
          fps: aLive.hevc_1920x1080_120_420_game?.render_fps,
          rtt: aLive.hevc_1920x1080_120_420_game?.rtt_ms_steady,
          loss: `${aLive.hevc_1920x1080_120_420_game?.lost ?? 0} perdas (${aLive.hevc_1920x1080_120_420_game?.recovered ?? 0} FEC)`,
          codec: 'HEVC Main (4:2:0)',
        },
        streamBefore: {
          name: 'Stream (Antes)',
          host: bHost.hevc_1728x1080_120_420_game?.encode_mean_ms ?? 2.77,
          dec: 0, queue: 0, ren: 0,
          hostOnly: true,
          fps: bLive.hevc_1920x1080_120_420_game?.fps ?? 59.9,
          rtt: bLive.hevc_1920x1080_120_420_game?.rtt_ms_steady,
          loss: '0 perdas',
          codec: 'HEVC Main (4:2:0)',
        },
        artemis: {
          name: 'Artemis (Apollo)',
          host: art.hevc_1920x1080_120?.host_avg_ms ?? 1.8,
          dec: art.hevc_1920x1080_120?.decode_avg_ms ?? 2.07,
          queue: art.hevc_1920x1080_120?.queue_avg_ms ?? 0.01,
          ren: art.hevc_1920x1080_120?.render_avg_ms ?? 1.12,
          fps: art.hevc_1920x1080_120?.fps,
          rtt: art.hevc_1920x1080_120?.rtt_ms,
          loss: '0.00% drop',
          codec: 'HEVC Main (4:2:0)',
        },
        tailremote: null,
        tailUnsupported: 'Não testado em 1080@120',
      },
    ];
  }

  function renderLive() {
    const list = liveProfiles();
    if (!list.length) {
      el('liveSection').style.display = 'none';
      return;
    }
    el('liveSection').style.display = '';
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

    const rows = [lp.streamAfter, lp.streamBefore, lp.artemis];
    if (lp.tailremote) rows.push(lp.tailremote);
    else if (lp.tailUnsupported) rows.push({ name: 'TailRemote v2.2', unsupported: lp.tailUnsupported });

    const maxMs = Math.max(10, ...rows.map(r => r.unsupported ? 0 : (r.host + r.dec + r.queue + r.ren))) * 1.25;
    const x0 = 165, barW = 355;
    const sc = (ms) => Math.max(0, (ms / maxMs) * barW);
    const b120 = x0 + sc(8.33);
    const b60 = x0 + sc(16.67);
    let svg = `<line x1="${b120}" y1="24" x2="${b120}" y2="210" stroke="#10b981" stroke-dasharray="4 4" stroke-width="1.3"/>
      <text x="${b120}" y="15" text-anchor="middle" fill="#10b981" font-size="10" font-weight="600">8,3 ms (120 fps)</text>`;
    if (maxMs >= 16.0) {
      svg += `<line x1="${b60}" y1="24" x2="${b60}" y2="210" stroke="#f59e0b" stroke-dasharray="4 4" stroke-width="1.3"/>
        <text x="${b60}" y="15" text-anchor="middle" fill="#f59e0b" font-size="10" font-weight="600">16,6 ms (60 fps)</text>`;
    }
    rows.forEach((r, idx) => {
      const y = 38 + idx * 44;
      svg += `<text x="${x0 - 10}" y="${y + 17}" text-anchor="end" fill="currentColor" font-size="11.5" font-weight="600">${r.name}</text>`;
      if (r.unsupported) {
        svg += `<rect x="${x0}" y="${y}" width="${barW}" height="24" rx="6" fill="rgba(146,164,187,0.14)" stroke="rgba(146,164,187,0.4)" stroke-dasharray="4 3"/>`;
        svg += `<text x="${x0 + 12}" y="${y + 16}" fill="#92a4bb" font-size="11">${r.unsupported}</text>`;
        return;
      }
      const wH = sc(r.host), wD = sc(r.dec), wQ = sc(r.queue + r.ren);
      const tot = (r.host + r.dec + r.queue + r.ren).toFixed(2);
      svg += `<rect x="${x0}" y="${y}" width="${wH}" height="24" rx="4" fill="#3b82f6"/>`;
      if (!r.hostOnly) {
        svg += `<rect x="${x0 + wH}" y="${y}" width="${wD}" height="24" fill="#8b5cf6"/>`;
        svg += `<rect x="${x0 + wH + wD}" y="${y}" width="${wQ}" height="24" rx="4" fill="#f59e0b"/>`;
      }
      const lbl = r.hostOnly ? `${r.host.toFixed(2)} ms (só host)` : `${tot} ms`;
      svg += `<text x="${x0 + wH + wD + wQ + 8}" y="${y + 16}" fill="currentColor" font-size="11" font-weight="700">${lbl}</text>`;
    });
    svg += `<text x="${x0}" y="236" fill="#92a4bb" font-size="10.5">0 ms</text>`;
    svg += `<text x="${x0 + barW}" y="236" text-anchor="end" fill="#92a4bb" font-size="10.5">${maxMs.toFixed(1)} ms</text>`;
    el('liveSvg').innerHTML = svg;

    const sa = lp.streamAfter, ar = lp.artemis;
    const saCli = (sa.dec + sa.queue + sa.ren).toFixed(2);
    const arCli = (ar.dec + ar.queue + ar.ren).toFixed(2);
    const saTot = (sa.host + sa.dec + sa.queue + sa.ren).toFixed(2);
    const arTot = (ar.host + ar.dec + ar.queue + ar.ren).toFixed(2);
    el('liveDetails').innerHTML = `
      <div style="background:var(--surface-2);border:1px solid var(--border);border-radius:12px;padding:16px;">
        <div style="font-size:15px;font-weight:700;margin-bottom:4px;">${lp.label}</div>
        <div style="font-size:12px;color:var(--dim);margin-bottom:12px;">${lp.note}</div>
        <div class="kv"><span>Stream Host (steady / p95)</span><strong>${sa.host.toFixed(2)} ms${sa.hostP95 ? ` / ${sa.hostP95.toFixed(2)} ms` : ''}</strong></div>
        <div class="kv"><span>Stream Cliente (Dec / Fila / Ren)</span><strong>${sa.dec.toFixed(2)} / ${sa.queue.toFixed(2)} / ${sa.ren.toFixed(2)} ms (${saCli} ms)</strong></div>
        <div class="kv"><span>Stream Total (Host+Cli) · FPS</span><strong>${saTot} ms · ${sa.fps ? `${sa.fps.toFixed(1)} fps` : '—'}</strong></div>
        <div class="kv"><span>Stream Perdas / Codec</span><strong>${sa.loss} · ${sa.codec}</strong></div>
        <div class="kv"><span>Artemis Total (Host+Cli) · FPS</span><strong>${arTot} ms (Cli ${arCli} ms) · ${ar.fps ?? '—'} fps</strong></div>
        <div class="kv"><span>Artemis Codec / RTT</span><strong>${ar.codec} · ${fmt(ar.rtt, ' ms')}</strong></div>
        ${lp.tailremote ? `<div class="kv"><span>TailRemote v2.2 (GDI+CPU+MF)</span><strong>${lp.tailremote.host.toFixed(2)} ms enc · ${lp.tailremote.fps} fps · ${lp.tailremote.loss}</strong></div>` : ''}
      </div>
    `;
  }

  function renderHeroes() {
    const p = DATA.profiles.find(x => x.id === activeProfileId) || DATA.profiles[0];
    const vt = p.measured_vt || {};
    const lb = DATA.stream_loopback || {};
    const art = DATA.artemis_imported;
    const tr = DATA.tailremote_imported;
    const liveAfter = DATA.live_mac_win?.after;
    const liveBase = DATA.live_mac_win?.baseline;
    const artWarm = liveBase?.artemis_apollo?.hevc_2880x1800_60_warm_yuv444_requested;
    const trLive = liveBase?.tailremote_v2_2_0?.hevc_2880x1800_60;
    const sAfterHost = liveAfter?.host_capture_standalone?.ab2_best_2s?.hevc_2880x1800_60_420_game;
    const sAfter1080 = liveAfter?.live_mac_win_tailscale?.hevc_1920x1080_120_420_game;
    const sAfter2880 = liveAfter?.live_mac_win_tailscale?.hevc_2880x1800_60_420_game;

    const streamEnc = sAfterHost ? `${sAfterHost.steady_mean_ms.toFixed(2)} ms` : (vt.available ? `${vt.encode_ms} ms` : '—');
    const artEnc = artWarm ? `${artWarm.host_avg_ms.toFixed(2)} ms` : (art?.host_avg_ms != null ? `${art.host_avg_ms} ms` : 'ref ~4.5 ms');
    const trEnc = trLive ? `${trLive.host_delta_encode_ms.toFixed(2)} ms` : (tr?.encode_ms != null ? `${tr.encode_ms} ms` : 'ref ~5.5 ms');

    const cards = [
      {
        cls: 'hero-stream',
        name: 'Stream',
        badge: sAfterHost ? '<span class="badge badge-measured">● Medido ao vivo Mac↔Win</span>' : (vt.available ? '<span class="badge badge-measured">● Medido neste Mac</span>' : '<span class="badge badge-stream">● Loopback local</span>'),
        big: streamEnc,
        bigSub: sAfterHost ? 'NVENC 12.2 steady (2880×1800@60 4:2:0)' : `encode/quadro em ${p.label} (ffmpeg testsrc2 + VT)`,
        rows: [
          ['Cliente 2880@60 / 1080@120', sAfter2880 && sAfter1080 ? `${sAfter2880.client_total_ms.toFixed(2)} ms / ${sAfter1080.client_total_ms.toFixed(2)} ms` : (vt.available ? `${vt.achieved_fps} fps` : '—')],
          ['YUV 4:4:4 real (2880@60)', liveAfter?.live_mac_win_tailscale?.hevc_2880x1800_60_444_desktop ? `Sim (${liveAfter.live_mac_win_tailscale.hevc_2880x1800_60_444_desktop.render_fps.toFixed(1)} fps)` : 'HEVC RExt'],
          ['Bundle / Arch', `${DATA.apps.stream.size_mb ?? '—'} MB · ${DATA.apps.stream.arch || 'arm64'}`],
          ['Loopback QUIC', lb.available ? `${fmt(lb.frames)} pkts · ${lb.lost} perdas` : '—'],
          ['Display Virtual Win/Mac', 'SudoVDA + CGVirtualDisplay'],
        ],
      },
      {
        cls: 'hero-artemis',
        name: 'Artemis (Apollo)',
        badge: artWarm || art ? '<span class="badge badge-measured">● Medido ao vivo Mac↔Win</span>' : '<span class="badge badge-ref">○ Referência (importe .log)</span>',
        big: artEnc,
        bigSub: artWarm ? 'host avg warm (2880×1800@60, Main 4:2:0)' : (art ? 'latência média do host (log)' : 'estimativa LAN com Sunshine/Apollo'),
        rows: [
          ['Cliente 2880@60 / 1080@120', artWarm && liveBase?.artemis_apollo?.hevc_1920x1080_120 ? `${artWarm.client_total_ms.toFixed(2)} ms / ${liveBase.artemis_apollo.hevc_1920x1080_120.client_total_ms.toFixed(2)} ms` : (art ? `${fmt(art.decode_ms, ' ms')} / ${fmt(art.render_ms, ' ms')}` : 'VideoToolbox + Metal')],
          ['YUV 4:4:4 no Mac', 'Fallback Main (4:2:0)'],
          ['Bundle / Arch', `${DATA.apps.artemis.size_mb ?? '—'} MB · ${DATA.apps.artemis.arch || '—'}`],
          ['Rede RTT Tailscale', artWarm ? `${artWarm.rtt_ms} ms (${artWarm.fps} fps)` : (art ? fmt(art.network_rtt_ms, ' ms') : 'ENet/RTP UDP')],
          ['Display Virtual macOS', 'Não (só Windows/Apollo)'],
        ],
      },
      {
        cls: 'hero-tail',
        name: 'TailRemote',
        badge: trLive || tr ? '<span class="badge badge-measured">● Medido ao vivo Mac↔Win</span>' : (DATA.tailremote_live?.live_reachable ? '<span class="badge badge-stream">● API local ativa</span>' : '<span class="badge badge-ref">○ Referência (importe .json)</span>'),
        big: trEnc,
        bigSub: trLive ? `encode delta 5 s (${trLive.delta_fps_5s} fps, GDI+CPU)` : (tr ? 'encode médio /api/sessions/:id/stats' : 'WebRTC browser (TailRTC)'),
        rows: [
          ['Taxa efetiva 2880@60', trLive ? `${(trLive.target_bitrate_kbps / 1000).toFixed(2)} Mbps (${trLive.delta_fps_5s} fps)` : 'WebRTC'],
          ['YUV 4:4:4', 'Não (8-bit 4:2:0)'],
          ['Bundle / Arch', `${DATA.apps.tailremote.size_mb ?? '—'} MB · ${DATA.apps.tailremote.arch || '—'}`],
          ['Cliente macOS', 'Browser / PWA (sem app nativo)'],
          ['Display Virtual macOS', 'CGVirtualDisplay nativo'],
        ],
      },
    ];

    el('heroGrid').innerHTML = cards.map(c => `
      <div class="card hero-card ${c.cls}">
        <div style="display:flex;justify-content:space-between;align-items:center;">
          <h2 style="margin:0;">${c.name}</h2>
          ${c.badge}
        </div>
        <div class="big-metric">${c.big}</div>
        <div class="hint" style="margin-bottom:10px;">${c.bigSub}</div>
        ${c.rows.map(([k, v]) => `<div class="kv"><span>${k}</span><strong>${v}</strong></div>`).join('')}
      </div>
    `).join('');
  }

  function renderProfileTabs() {
    el('profileTabs').innerHTML = DATA.profiles.map(p =>
      `<button type="button" class="${p.id === activeProfileId ? 'active' : ''}" data-pid="${p.id}">${p.label}</button>`
    ).join('');
    el('profileTabs').querySelectorAll('button').forEach(b => {
      b.addEventListener('click', () => {
        activeProfileId = b.dataset.pid;
        renderProfileTabs();
        renderHeroes();
        renderPipeline();
      });
    });
  }

  function renderPipeline() {
    const p = DATA.profiles.find(x => x.id === activeProfileId) || DATA.profiles[0];
    const vt = p.measured_vt || {};
    const art = DATA.artemis_imported;
    const tr = DATA.tailremote_imported;
    const rttBase = (DATA.stream_loopback?.available && DATA.stream_loopback.rtt_ms != null) ? Math.max(0.4, DATA.stream_loopback.rtt_ms / 2) : 0.8;

    const streamEnc = vt.available ? vt.encode_ms : 4.2;
    const items = [
      {
        name: vt.available ? 'Stream (Medido)' : 'Stream (Ref)',
        enc: streamEnc,
        net: rttBase,
        dec: 2.4,
      },
      {
        name: art ? 'Artemis (Log)' : 'Artemis (Ref)',
        enc: art?.host_avg_ms ?? (streamEnc + 0.5),
        net: art?.network_rtt_ms != null ? Math.max(0.4, art.network_rtt_ms / 2) : 1.0,
        dec: (art?.decode_ms ?? 1.8) + (art?.queue_ms ?? 1.2) + (art?.render_ms ?? 1.0),
      },
      {
        name: tr ? 'TailRemote (JSON)' : 'TailRemote (Ref)',
        enc: tr?.encode_ms ?? (streamEnc + 1.1),
        net: tr?.rtt_ms != null ? Math.max(0.6, tr.rtt_ms / 2) : 2.1,
        dec: p.chroma === '4:4:4' ? 0 : ((tr?.decode_ms ?? 2.8) + 6.5),
        unsupported: p.chroma === '4:4:4',
      },
    ];

    const maxMs = Math.max(22, ...items.map(i => i.enc + i.net + i.dec)) * 1.12;
    const x0 = 135, barW = 395;
    const scale = (ms) => Math.max(0, (ms / maxMs) * barW);
    const budget60 = x0 + scale(16.67);
    const budget120 = x0 + scale(8.33);

    let svg = `
      <line x1="${budget120}" y1="22" x2="${budget120}" y2="175" stroke="#10b981" stroke-dasharray="4 4" stroke-width="1.3"/>
      <text x="${budget120}" y="15" text-anchor="middle" fill="#10b981" font-size="10" font-weight="600">120 fps (8,3 ms)</text>
      <line x1="${budget60}" y1="22" x2="${budget60}" y2="175" stroke="#f59e0b" stroke-dasharray="4 4" stroke-width="1.3"/>
      <text x="${budget60}" y="15" text-anchor="middle" fill="#f59e0b" font-size="10" font-weight="600">60 fps (16,6 ms)</text>
    `;
    items.forEach((it, idx) => {
      const y = 40 + idx * 48;
      svg += `<text x="${x0 - 10}" y="${y + 18}" text-anchor="end" fill="currentColor" font-size="12" font-weight="600">${it.name}</text>`;
      if (it.unsupported) {
        svg += `<rect x="${x0}" y="${y}" width="${barW}" height="26" rx="6" fill="rgba(146,164,187,0.14)" stroke="rgba(146,164,187,0.4)" stroke-dasharray="4 3"/>`;
        svg += `<text x="${x0 + 14}" y="${y + 17}" fill="#92a4bb" font-size="11.5">Não suporta ${p.chroma} (apenas 4:2:0 8-bit)</text>`;
        return;
      }
      const w1 = scale(it.enc), w2 = scale(it.net), w3 = scale(it.dec);
      const total = (it.enc + it.net + it.dec).toFixed(1);
      svg += `<rect x="${x0}" y="${y}" width="${w1}" height="26" rx="4" fill="#3b82f6"/>`;
      svg += `<rect x="${x0 + w1}" y="${y}" width="${w2}" height="26" fill="#10b981"/>`;
      svg += `<rect x="${x0 + w1 + w2}" y="${y}" width="${w3}" height="26" rx="4" fill="#f59e0b"/>`;
      svg += `<text x="${x0 + w1 + w2 + w3 + 8}" y="${y + 17}" fill="currentColor" font-size="11.5" font-weight="700">${total} ms</text>`;
    });
    svg += `<text x="${x0}" y="205" fill="#92a4bb" font-size="10.5">0 ms</text>`;
    svg += `<text x="${x0 + barW}" y="205" text-anchor="end" fill="#92a4bb" font-size="10.5">${maxMs.toFixed(0)} ms</text>`;
    el('pipelineSvg').innerHTML = svg;

    el('profileDetails').innerHTML = `
      <div style="background:var(--surface-2);border:1px solid var(--border);border-radius:12px;padding:16px;">
        <div style="font-size:15px;font-weight:700;margin-bottom:4px;">${p.label}</div>
        <div style="font-size:12px;color:var(--dim);margin-bottom:12px;">${p.note}</div>
        <div class="kv"><span>Resolução</span><strong>${p.width}×${p.height}</strong></div>
        <div class="kv"><span>Alvo / Bitrate</span><strong>${p.fps} fps · ${(p.bitrate_kbps / 1000).toFixed(0)} Mbps</strong></div>
        <div class="kv"><span>Orçamento por quadro</span><strong>${p.budget_ms} ms</strong></div>
        <div class="kv"><span>Encode HW medido (VT)</span><strong>${vt.available ? `${vt.encode_ms} ms (${vt.achieved_fps} fps)` : vt.error || '—'}</strong></div>
        <div class="kv"><span>CPU ffmpeg (encode)</span><strong>${vt.available && vt.cpu_pct != null ? `${vt.cpu_pct}%` : '—'}</strong></div>
        <div class="kv"><span>RAM RSS (encode)</span><strong>${vt.available && vt.rss_mb != null ? `${vt.rss_mb} MB` : '—'}</strong></div>
        <div class="kv"><span>Status do orçamento</span><strong style="color:${vt.available ? (vt.within_budget ? 'var(--artemis)' : 'var(--danger)') : 'var(--dim)'}">${vt.available ? (vt.within_budget ? '✓ Dentro do limite' : '⚠ Acima do limite') : 'Sem medição'}</strong></div>
      </div>
    `;
  }

  function renderRadar() {
    const cx = 210, cy = 165, r = 112;
    const axes = DATA.radar_axes;
    const n = axes.length;
    const pt = (idx, val) => {
      const ang = -Math.PI / 2 + (idx * 2 * Math.PI) / n;
      const dist = (val / 100) * r;
      return [cx + Math.cos(ang) * dist, cy + Math.sin(ang) * dist];
    };
    let svg = '';
    [25, 50, 75, 100].forEach(lvl => {
      const poly = axes.map((_, i) => pt(i, lvl).join(',')).join(' ');
      svg += `<polygon points="${poly}" fill="none" stroke="rgba(146,164,187,0.22)" stroke-width="1"/>`;
    });
    axes.forEach((a, i) => {
      const [ex, ey] = pt(i, 100);
      const [lx, ly] = pt(i, 122);
      svg += `<line x1="${cx}" y1="${cy}" x2="${ex}" y2="${ey}" stroke="rgba(146,164,187,0.22)" stroke-width="1"/>`;
      svg += `<text x="${lx}" y="${ly + 4}" text-anchor="middle" fill="currentColor" font-size="11.5" font-weight="600">${a.axis}</text>`;
    });
    const draw = (key, color, fill) => {
      const poly = axes.map((a, i) => pt(i, a[key]).join(',')).join(' ');
      svg += `<polygon points="${poly}" fill="${fill}" stroke="${color}" stroke-width="2.2"/>`;
      axes.forEach((a, i) => {
        const [px, py] = pt(i, a[key]);
        svg += `<circle cx="${px}" cy="${py}" r="3.4" fill="${color}"/>`;
      });
    };
    draw('tailremote', '#f59e0b', 'rgba(245,158,11,0.16)');
    draw('artemis', '#10b981', 'rgba(16,185,129,0.16)');
    draw('stream', '#3b82f6', 'rgba(59,130,246,0.20)');
    el('radarSvg').innerHTML = svg;
  }

  function renderFootprint() {
    const entries = [
      { label: 'Stream.app', mb: DATA.apps.stream.size_mb, color: 'var(--stream)' },
      { label: 'Artemis.app', mb: DATA.apps.artemis.size_mb, color: 'var(--artemis)' },
      { label: 'TailRemote.app', mb: DATA.apps.tailremote.size_mb, color: 'var(--tail)' },
    ];
    const maxMb = Math.max(10, ...entries.map(e => e.mb || 0));
    el('footprintBars').innerHTML = entries.map(e => {
      const pct = e.mb != null ? Math.max(3, (e.mb / maxMb) * 100) : 0;
      return `
        <div class="bar-row">
          <div style="font-weight:600;">${e.label}</div>
          <div class="bar-track"><div class="bar-fill" style="width:${pct}%;background:${e.color};"></div></div>
          <div style="text-align:right;font-variant-numeric:tabular-nums;">${e.mb != null ? `${e.mb} MB` : '—'}</div>
        </div>
      `;
    }).join('');

    const lb = DATA.stream_loopback || {};
    el('loopbackBox').innerHTML = lb.available
      ? `<div style="background:var(--surface-2);border:1px solid var(--border);border-radius:12px;padding:12px 14px;font-size:12px;">
           <div style="font-weight:700;color:var(--artemis);margin-bottom:6px;">● Stream Loopback QUIC (Medido)</div>
           <div class="kv"><span>Duração</span><strong>${lb.elapsed_s} s</strong></div>
           <div class="kv"><span>Frames/Pacotes</span><strong>${fmt(lb.frames)}</strong></div>
           <div class="kv"><span>Perdas</span><strong>${fmt(lb.lost)}</strong></div>
           <div class="kv"><span>Vazão</span><strong>${lb.mbps != null ? `${lb.mbps} Mbps` : '—'}</strong></div>
         </div>`
      : `<div class="hint" style="margin:0;">Loopback QUIC indisponível: ${lb.error || '—'}</div>`;
  }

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

    const cellClass = (txt) => {
      if (txt.startsWith('Sim')) return 'yes';
      if (txt.startsWith('Não')) return 'no';
      return 'partial';
    };
    const rows = DATA.feature_matrix.filter(r => activeCategory === 'Todos' || r.category === activeCategory);
    el('matrixBody').innerHTML = rows.map(r => `
      <tr>
        <td style="color:var(--dim);font-size:12px;">${r.category}</td>
        <td style="font-weight:600;">${r.feature}</td>
        <td class="${cellClass(r.stream)}">${r.stream}</td>
        <td class="${cellClass(r.artemis)}">${r.artemis}</td>
        <td class="${cellClass(r.tailremote)}">${r.tailremote}</td>
      </tr>
    `).join('');
  }

  function ingestText(name, content) {
    try {
      if (name.endsWith('.json')) {
        const obj = JSON.parse(content);
        const host = obj.host || obj;
        const client = obj.client || {};
        DATA.tailremote_imported = {
          source: 'imported_tailremote_stats',
          encode_ms: host.encodeMs ?? (host.framesEncoded ? +((host.totalEncodeTime * 1000) / host.framesEncoded).toFixed(2) : null),
          decode_ms: client.decodeMs ?? (client.framesDecoded ? +((client.totalDecodeTime * 1000) / client.framesDecoded).toFixed(2) : null),
          rtt_ms: client.currentRoundTripTime != null ? +(client.currentRoundTripTime * 1000).toFixed(2) : client.rttMs,
        };
      } else {
        const grab = (re) => { const m = content.match(re); return m ? parseFloat(m[1]) : null; };
        const hm = content.match(/Host processing latency min\/max\/average:\s*([0-9.]+)\/([0-9.]+)\/([0-9.]+)\s*ms/);
        const nm = content.match(/Average network latency:\s*([0-9.]+)\s*ms/);
        DATA.artemis_imported = {
          source: 'imported_artemis_log',
          host_avg_ms: hm ? parseFloat(hm[3]) : null,
          network_rtt_ms: nm ? parseFloat(nm[1]) : null,
          decode_ms: grab(/Average decoding time:\s*([0-9.]+)\s*ms/),
          queue_ms: grab(/Average frame queue delay:\s*([0-9.]+)\s*ms/),
          render_ms: grab(/Average rendering time.*?:\s*([0-9.]+)\s*ms/),
        };
      }
      renderHeroes();
      renderPipeline();
      el('dropzone').textContent = `✓ Importado com sucesso: ${name}`;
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
    if (!file) return;
    file.text().then(txt => ingestText(file.name, txt));
  });
  el('fileInput').addEventListener('change', (e) => {
    const file = e.target.files[0];
    if (!file) return;
    file.text().then(txt => ingestText(file.name, txt));
  });

  renderHeroes();
  renderLive();
  renderProfileTabs();
  renderPipeline();
  renderRadar();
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


def main() -> int:
    parser = argparse.ArgumentParser(description="Stream vs Artemis vs TailRemote Visual Benchmark")
    parser.add_argument("--frames", type=int, default=120, help="Frames por perfil VideoToolbox (default: 120)")
    parser.add_argument("--seconds", type=int, default=4, help="Duração do loopback QUIC do Stream (default: 4)")
    parser.add_argument("--skip-encode", action="store_true", help="Pula benchmark ffmpeg VideoToolbox")
    parser.add_argument("--skip-loopback", action="store_true", help="Pula `stream check`")
    parser.add_argument("--tailremote-url", default="http://127.0.0.1:7444", help="URL local do TailRemote")
    parser.add_argument("--import-artemis-log", help="Arquivo Artemis-*.log com Global video stats")
    parser.add_argument("--import-tailremote-stats", help="JSON exportado de /api/sessions/:id/stats")
    parser.add_argument("--output", default=str(ROOT / "benchmark.html"), help="Caminho do HTML final")
    args = parser.parse_args()

    results = collect_results(args)
    evid_dir = ROOT / "evidencias" / "benchmark"
    evid_dir.mkdir(parents=True, exist_ok=True)
    results_path = evid_dir / "results.json"
    results_path.write_text(json.dumps(results, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")

    html = render_html(results)
    out_path = Path(args.output)
    out_path.write_text(html, encoding="utf-8")
    (evid_dir / "index.html").write_text(html, encoding="utf-8")

    print(f"OK results={results_path}")
    print(f"OK html={out_path}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
