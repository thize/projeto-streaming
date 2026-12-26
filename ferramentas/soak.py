"""Sessão longa entre dois processos na mesma máquina, no Windows e no Linux. Usa só a cena sintética.

    python ferramentas/soak.py 86400 --label candidato
Mede memória, processador, identificadores abertos e entrega. A tendência de memória ignora o
aquecimento: um pico isolado não reprova, crescimento contínuo sim. No Mac use macos/soak.py.
"""
import argparse
import hashlib
import json
import os
import platform
import re
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
# Growth above both limits, projected over a day, is a leak. Below them it is allocator noise.
LEAK_MIB_PER_DAY = 64
LEAK_SHARE_PER_DAY = 0.25


def slope(points):
    """Theil-Sen: the median of the slopes between pairs, so a few spikes do not tilt it."""
    if len(points) > 400:
        step = len(points) / 400
        points = [points[int(i * step)] for i in range(400)]
    slopes = sorted((y2 - y1) / (x2 - x1) for i, (x1, y1) in enumerate(points)
                    for x2, y2 in points[i + 1:] if x2 > x1)
    return slopes[len(slopes) // 2] if slopes else 0.0


def trend(samples, warmup):
    """samples: (seconds, rss, open handles)"""
    steady = [s for s in samples if s[0] >= warmup]
    if len(steady) < 10:
        return {"judged": False}
    memory = slope([(s[0], s[1]) for s in steady]) * 86400
    handles = slope([(s[0], s[2]) for s in steady]) * 86400
    base = sorted(s[1] for s in steady)[len(steady) // 2]
    # Less than an hour of steady samples says little about a day.
    judged = steady[-1][0] - steady[0][0] >= 3000
    return {
        "judged": judged,
        "rss_median_bytes": base,
        "rss_mib_per_day": round(memory / 2**20, 1),
        "handles_per_day": round(handles, 1),
        "leaking": judged and memory > max(LEAK_MIB_PER_DAY * 2**20, LEAK_SHARE_PER_DAY * base),
    }


def usage(pids):
    import psutil
    seen, rss, handles, cpu = set(), 0, 0, 0.0
    for pid in pids:
        try:
            parent = psutil.Process(pid)
            family = [parent, *parent.children(recursive=True)]
        except psutil.Error:
            continue
        for process in family:
            if process.pid in seen:
                continue
            seen.add(process.pid)
            try:
                rss += process.memory_info().rss
                times = process.cpu_times()
                cpu += times.user + times.system
                handles += process.num_handles() if os.name == "nt" else process.num_fds()
            except psutil.Error:
                pass
    return len(seen), rss, handles, cpu


def revision():
    try:
        rev = subprocess.check_output(["git", "rev-parse", "--short", "HEAD"], cwd=ROOT, text=True).strip()
        dirty = subprocess.check_output(["git", "status", "--porcelain", "-uno"], cwd=ROOT, text=True).strip()
        return rev + ("+local" if dirty else "")
    except (OSError, subprocess.SubprocessError):
        return None


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("seconds", nargs="?", type=int, default=1800)
    parser.add_argument("--label", default=None)
    parser.add_argument("--fps", type=int, default=60)
    parser.add_argument("--encoder", default=None, help="padrão: h264_nvenc no Windows, libx264 no Linux")
    parser.add_argument("--exe", type=Path, default=None)
    args = parser.parse_args()
    if not 5 <= args.seconds <= 259200:
        parser.error("de 5 a 259200 segundos")
    if sys.platform == "darwin":
        parser.error("no Mac use macos/soak.py")
    windows = os.name == "nt"
    exe = args.exe or ROOT / "target" / os.getenv("PROFILE", "release") / ("stream.exe" if windows else "stream")
    reliable = os.getenv("TEST_RELIABLE", "1")
    label = args.label or f"v2-{reliable}-{args.seconds}"
    if not re.fullmatch(r"[\w-]+", label):
        parser.error("--label aceita letras, números, - e _")
    out = ROOT / "runs" / label
    out.mkdir(parents=True, exist_ok=True)
    encoder = args.encoder or ("h264_nvenc" if windows else "libx264")
    env = {k: v for k, v in os.environ.items() if not k.startswith("STREAM_")}
    env.update(STREAM_SECONDS=str(args.seconds), STREAM_FPS=str(args.fps), STREAM_RELIABLE=reliable, STREAM_FEC="1",
               STREAM_ENCODER=encoder, STREAM_HW="1" if windows else "0")
    jobs, samples = [], []
    result = dict(version=revision(), sha256=hashlib.sha256(exe.read_bytes()).hexdigest(),
                  system=f"{platform.system()} {platform.release()}", machine=platform.machine(),
                  seconds=args.seconds, fps=args.fps, encoder=encoder, reliable=reliable == "1")

    def start(*command):
        with open(out / (command[0] + ".log"), "w") as log:
            process = subprocess.Popen([str(exe), *command], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                       stderr=log, text=True)
        jobs.append(process)
        return process

    try:
        host = start("host", "demo", "127.0.0.1:0")
        address = re.match(r"Host (127\.0\.0\.1:\d+) ", host.stdout.readline())[1]
        client = start("verify", address)
        client.stdin.write(host.stdout.readline())
        client.stdin.close()
        begin = time.monotonic()
        interval = 1 if args.seconds < 600 else 10
        with open(out / "memory.csv", "w") as log:
            print("seconds,processes,rss_bytes,handles,cpu_seconds", file=log)
            while client.poll() is None:
                elapsed = time.monotonic() - begin
                if elapsed > args.seconds + 60:
                    raise TimeoutError
                count, rss, handles, cpu = usage([p.pid for p in jobs])
                samples.append((elapsed, rss, handles, cpu))
                print(round(elapsed, 2), count, rss, handles, round(cpu, 3), sep=",", file=log, flush=True)
                time.sleep(interval)
        # Both processes may be gone in the last sample.
        live = [s for s in samples if s[1]]
        result.update(elapsed=round(time.monotonic() - begin, 1), host=host.wait(timeout=20), client=client.returncode,
                      stats=json.loads(client.stdout.read() or "{}"),
                      peak_rss_bytes=max((s[1] for s in live), default=0),
                      cpu_cores=round(max((s[3] for s in live), default=0) / max(live[-1][0] if live else 1, 1), 3),
                      trend=trend(live[:-1], min(600, args.seconds / 4)))
        reasons = [name for name, bad in (
            ("host saiu com erro", result["host"] != 0), ("cliente saiu com erro", result["client"] != 0),
            ("perda final", result["stats"].get("lost") != 0), ("nada entregue", not result["stats"].get("delivered")),
            ("memória cresce sem parar", result["trend"].get("leaking")),
        ) if bad]
    except BaseException as error:
        # The message could carry the invitation, so only its type is kept.
        reasons = [type(error).__name__]
        raise
    finally:
        for process in jobs:
            if process.poll() is None:
                process.kill()
            process.wait()
        result.update(approved=not reasons, reasons=reasons)
        (out / "result.json").write_text(json.dumps(result, indent=2, ensure_ascii=False), encoding="utf-8")
        print(json.dumps(result, indent=2, ensure_ascii=False))
    return 0 if not reasons else 1


if __name__ == "__main__":
    raise SystemExit(main())
