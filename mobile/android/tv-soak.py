#!/usr/bin/env python3
"""Watch a TV session that is already on screen and judge it at the end.

    python3 tv-soak.py [serial] [--hours 8 | --minutes 10] [--out runs/tv-soak]

Every interval it records memory, temperature and the app's own StreamTv statistics through adb.
Exit status: 0 passed, 1 failed, 2 could not start. No serial or device name is written.
"""
import argparse
import csv
import json
import os
from pathlib import Path
import re
import statistics
import subprocess
import sys
import time

PACKAGE = "local.stream.mobile"
FIELDS = ["elapsed_s", "pid", "pss_kb", "thermal_status", "battery_c", "fps", "frames", "dropped", "rtt_ms"]
STATS = re.compile(r"stats fps=([\d.]+) frames=(\d+) dropped=(\d+) rtt=(\S+) thermal=(-?\d+)")


def number(pattern, text, convert=int):
    found = re.search(pattern, text, re.M)
    return convert(found[1]) if found else None


def sample(adb, elapsed):
    pid = adb("pidof", PACKAGE).split()
    row = dict.fromkeys(FIELDS)
    row["elapsed_s"] = round(elapsed)
    if not pid:
        return row
    row["pid"] = int(pid[0])
    memory = adb("dumpsys", "meminfo", PACKAGE)
    row["pss_kb"] = number(r"TOTAL PSS:\s+(\d+)", memory) or number(r"^\s*TOTAL\s+(\d+)", memory)
    row["thermal_status"] = number(r"Thermal Status:\s*(\d+)", adb("dumpsys", "thermalservice"))
    tenths = number(r"^\s*temperature:\s*(\d+)", adb("dumpsys", "battery"))
    row["battery_c"] = tenths / 10 if tenths else None
    lines = STATS.findall(adb("logcat", "-d", "-t", "200", "--pid=" + pid[0], "-s", "StreamTv:I"))
    if lines:
        fps, frames, dropped, rtt, _ = lines[-1]
        row.update(fps=float(fps), frames=int(frames), dropped=int(dropped),
                   rtt_ms=None if rtt == "-" else rtt)
    return row


def judge(rows, warmup, limit_mb):
    problems = []
    alive = [r for r in rows if r["pid"]]
    if len(alive) < len(rows):
        problems.append("o processo do app não estava rodando em %d amostra(s)" % (len(rows) - len(alive)))
    if len({r["pid"] for r in alive}) > 1:
        problems.append("o processo reiniciou")
    memory = [r["pss_kb"] for r in alive if r["pss_kb"] and r["elapsed_s"] >= warmup]
    growth = None
    if len(memory) >= 4:
        quarter = max(1, len(memory) // 4)
        first = statistics.median(memory[:quarter])
        growth = (statistics.median(memory[-quarter:]) - first) / 1024
        if growth > max(limit_mb, first / 1024 * 0.2):
            problems.append("a memória cresceu %.0f MB" % growth)
    frames = [r["frames"] for r in alive if r["frames"] is not None]
    # The first sample may come before the app writes its first line.
    if len(frames) < 2 or len(frames) < len(alive) - 1:
        problems.append("faltaram as estatísticas da sessão em %d de %d amostras" % (len(alive) - len(frames), len(alive)))
    if any(b <= a for a, b in zip(frames, frames[1:])):
        problems.append("os quadros pararam ou a sessão recomeçou entre duas amostras")

    def values(name):
        return [r[name] for r in alive if r[name] is not None]

    return {
        "verdict": "FALHOU" if problems else "PASSOU",
        "problems": problems,
        "samples": len(rows),
        "duration_s": rows[-1]["elapsed_s"] if rows else 0,
        "memory_growth_mb": None if growth is None else round(growth, 1),
        "pss_kb_max": max(values("pss_kb"), default=None),
        "thermal_status_max": max(values("thermal_status"), default=None),
        "battery_c_max": max(values("battery_c"), default=None),
        "fps_median": statistics.median(values("fps")) if values("fps") else None,
        "dropped_total": max(values("dropped"), default=None),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("serial", nargs="?")
    length = parser.add_mutually_exclusive_group()
    length.add_argument("--hours", type=float, default=8)
    length.add_argument("--minutes", type=float)
    parser.add_argument("--interval", type=float, default=60)
    parser.add_argument("--warmup", type=float, default=300, help="seconds left out of the memory verdict")
    parser.add_argument("--limit-mb", type=float, default=50)
    parser.add_argument("--adb", default=os.environ.get("ADB", "adb"))
    parser.add_argument("--out", type=Path, default=Path("runs/tv-soak"))
    args = parser.parse_args()
    duration = args.minutes * 60 if args.minutes else args.hours * 3600
    prefix = [args.adb] + (["-s", args.serial] if args.serial else [])

    def adb(*command):
        done = subprocess.run(prefix + ["shell", *command], capture_output=True, text=True,
                              encoding="utf-8", errors="replace", timeout=45)
        return done.stdout

    try:
        if not adb("pidof", PACKAGE).split():
            print("Abra o Stream na TV e inicie a sessão antes de medir.", file=sys.stderr)
            return 2
    except (OSError, subprocess.TimeoutExpired):
        print("Não foi possível usar o adb.", file=sys.stderr)
        return 2

    args.out.mkdir(parents=True, exist_ok=True)
    rows = []
    start = time.monotonic()
    warmup = min(args.warmup, duration / 4)
    with (args.out / "tv-soak.csv").open("w", newline="", encoding="utf-8") as target:
        writer = csv.DictWriter(target, FIELDS)
        writer.writeheader()
        try:
            while True:
                try:
                    row = sample(adb, time.monotonic() - start)
                except subprocess.TimeoutExpired:
                    row = dict.fromkeys(FIELDS)
                    row["elapsed_s"] = round(time.monotonic() - start)
                rows.append(row)
                writer.writerow(row)
                target.flush()
                print(" ".join(f"{k}={v}" for k, v in row.items() if v is not None), flush=True)
                left = duration - (time.monotonic() - start)
                if left <= 0:
                    break
                time.sleep(min(args.interval, left))
        except KeyboardInterrupt:
            print("Interrompido: avaliando o que foi medido.", file=sys.stderr)
    summary = judge(rows, warmup, args.limit_mb)
    (args.out / "tv-soak.json").write_text(
        json.dumps({"summary": summary, "samples": rows}, ensure_ascii=False, indent=2), encoding="utf-8")
    print(json.dumps(summary, ensure_ascii=False))
    return 0 if summary["verdict"] == "PASSOU" else 1


if __name__ == "__main__":
    raise SystemExit(main())
