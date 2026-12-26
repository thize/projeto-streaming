#!/usr/bin/env python3
"""Records what a session costs on a Steam Deck or laptop: watts, battery, temperature and GPU load.

Start it, play normally, and stop it with Ctrl+C or let the time run out:
    python3 linux/deck-power.py --minutes 30 --label av1-60
The CSV and the summary go to runs/linux/. They hold no name or serial number of the machine.
"""
import argparse
import csv
import json
from pathlib import Path
import statistics
import time

SYS = Path("/sys/class")


def number(path):
    try:
        return int(path.read_text())
    except (OSError, ValueError):
        return None


def battery(root=SYS):
    for path in sorted((root / "power_supply").glob("*")):
        try:
            if (path / "type").read_text().strip() == "Battery" and (path / "capacity").exists():
                return path
        except OSError:
            continue
    return None


def watts(path):
    """Some batteries report power, others only current and voltage. Both in micro-units."""
    power = number(path / "power_now")
    if power is None:
        current, voltage = number(path / "current_now"), number(path / "voltage_now")
        if current is None or voltage is None:
            return None
        power = current * voltage / 1e6
    return abs(power) / 1e6


def hottest(root=SYS):
    values = [number(p) for p in (root / "hwmon").glob("hwmon*/temp*_input")]
    return max((v / 1000 for v in values if v is not None and 0 < v < 150_000), default=None)


def gpu_busy(root=SYS):
    values = [number(p) for p in (root / "drm").glob("card*/device/gpu_busy_percent")]
    return max((v for v in values if v is not None), default=None)


def summary(rows):
    out = {"samples": len(rows)}
    if rows:
        out["seconds"] = round(rows[-1]["seconds"] - rows[0]["seconds"], 1)
        # A charger hides what the session spends.
        out["on_battery"] = all(r["discharging"] for r in rows)
        out["battery_used_pp"] = None if rows[0]["battery"] is None else rows[0]["battery"] - rows[-1]["battery"]
    for key in ("watts", "celsius", "gpu_percent"):
        values = sorted(r[key] for r in rows if r[key] is not None)
        if values:
            out[key] = {"mean": round(statistics.fmean(values), 2), "p95": values[int(0.95 * (len(values) - 1))], "max": values[-1]}
    return out


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--minutes", type=float, default=30)
    parser.add_argument("--interval", type=float, default=5)
    parser.add_argument("--label", default="sessao")
    args = parser.parse_args()
    if not args.label.replace("-", "").replace("_", "").isalnum():
        parser.error("--label aceita letras, números, - e _")
    source = battery()
    if source is None:
        raise SystemExit("Nenhuma bateria encontrada: o consumo só pode ser medido em aparelho portátil.")
    out = Path(__file__).resolve().parents[1] / "runs/linux"
    out.mkdir(parents=True, exist_ok=True)
    rows, begin = [], time.monotonic()
    with open(out / f"consumo-{args.label}.csv", "w", newline="") as fp:
        writer = csv.DictWriter(fp, ["seconds", "watts", "battery", "discharging", "celsius", "gpu_percent"])
        writer.writeheader()
        try:
            while (elapsed := time.monotonic() - begin) <= args.minutes * 60:
                row = {
                    "seconds": round(elapsed, 1), "watts": watts(source), "battery": number(source / "capacity"),
                    "discharging": (source / "status").read_text().strip() == "Discharging",
                    "celsius": hottest(), "gpu_percent": gpu_busy(),
                }
                rows.append(row)
                writer.writerow(row)
                fp.flush()
                time.sleep(args.interval)
        except KeyboardInterrupt:
            pass
    report = summary(rows)
    (out / f"consumo-{args.label}.json").write_text(json.dumps(report, indent=2))
    print(json.dumps(report, indent=2))
    if not report.get("on_battery"):
        print("Atenção: o aparelho esteve na tomada; repita só na bateria.")


if __name__ == "__main__":
    main()
