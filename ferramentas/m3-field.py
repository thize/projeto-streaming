"""Analyze external button-to-pixel traces. This tool does not certify a device."""
import argparse
import csv
import json
import math
import random
import sys
from bisect import bisect_right
from collections import Counter
from pathlib import Path

PROFILES = {"1080p60": (15, 60), "1080p120": (10, 120),
            "4k60": (18, 60), "4k120": (15, 120)}
PERCENTILES = (50, 95, 99)
DRAWS = 500


def read_trace(path, paired):
    required = ["elapsed_s", "button_to_pixel_ms", "av_delta_ms"]
    if paired:
        required.append("sample_id")
    latency, audio, ids = [], [], {}
    start = last = None
    max_gap = 0.0
    with Path(path).open(encoding="utf-8-sig", newline="") as stream:
        reader = csv.DictReader(stream, strict=True)
        if any((reader.fieldnames or []).count(k) != 1 for k in required):
            raise ValueError("Colunas obrigatórias ausentes ou duplicadas")
        for row in reader:
            try:
                t, x, av = (float(row[k]) for k in required[:3])
                if not (math.isfinite(t) and t >= 0 and 0 <= x < 60000 and abs(av) < 60000):
                    raise ValueError
                if last is not None:
                    if t <= last:
                        raise ValueError
                    max_gap = max(max_gap, t-last)
                else:
                    start = t
                last = t
                if paired:
                    key = (row["sample_id"] or "").strip()
                    if not key or key in ids:
                        raise ValueError
                    ids[key] = x
                latency.append(x)
                audio.append(abs(av))
            except (TypeError, ValueError):
                raise ValueError(f"Tempo, medida ou identificador inválido na linha {reader.line_num}") from None
    if len(latency) < 200:
        raise ValueError("São necessários 200 acionamentos para publicar a mediana")
    return latency, audio, ids, last-start, max_gap


def rank(n, pct):
    return (n*pct+99)//100-1


def distribution(values):
    size = len(values)
    points = PERCENTILES if size >= 1000 else PERCENTILES[:2]
    ordered = sorted(values)
    width = math.isqrt(size)
    blocks = [sorted(values[i:i+width]) for i in range(0, size, width)]
    rng = random.Random(42)
    draws = {p: [] for p in points}
    # The last block can be shorter. Weight ranks by actual drawn sample count.
    # Binary search over observed values avoids sorting an entire trace per draw.
    for _ in range(DRAWS):
        counts = Counter(rng.choices(range(len(blocks)), k=len(blocks)))
        selected = [(blocks[i], k) for i, k in counts.items()]
        n = sum(len(block)*k for block, k in selected)
        for p in points:
            target = rank(n, p)
            lo, hi = 0, size-1
            while lo < hi:
                mid = (lo+hi)//2
                count = sum(bisect_right(block, ordered[mid])*k for block, k in selected)
                if count > target:
                    hi = mid
                else:
                    lo = mid+1
            draws[p].append(ordered[lo])
    result = {"samples": size, "block_samples": width, "bootstrap_draws": DRAWS}
    for p in points:
        name = f"p{p}"
        value = ordered[rank(size, p)]
        ranked = sorted(draws[p])
        low, high = ranked[math.ceil(.025*DRAWS)-1], ranked[math.ceil(.975*DRAWS)-1]
        result[name] = value
        result[name+"_interval"] = [low, high]
        result[name+"_margin_ms"] = max(abs(value-low), abs(high-value))
    return result


def analyze(path, local=None, paired=False, profile=None):
    x, av, ids, duration, gap = read_trace(path, paired)
    row = distribution(x)
    row.update(elapsed_s=duration, max_gap_s=gap, av_p95=sorted(av)[rank(len(av), 95)],
               under_20ms_p95=row["p95"] < 20, eight_hour_span=duration >= 28800,
               p99_publishable=len(x) >= 1000)
    if local is not None:
        local_x, _, local_ids, _, _ = local
        baseline = sorted(local_x)[rank(len(local_x), 50)]
        row.update(local_p50_ms=baseline, added_p50_ms=row["p50"]-baseline)
        if paired:
            if ids.keys() != local_ids.keys():
                raise ValueError("IDs de acionamento não correspondem à referência local")
            delta = distribution([v-local_ids[k] for k, v in ids.items()])
            row["paired_delta_ms"] = delta
            if profile:
                median_limit, hz = PROFILES[profile]
                tail_limit = median_limit + 2000/hz
                row["reference"] = dict(profile=profile, median_limit_ms=median_limit,
                    p99_limit_ms=tail_limit, median_below_limit=row["added_p50_ms"] < median_limit,
                    p99_below_limit=delta["p99"] < tail_limit if "p99" in delta else None)
    return row


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("lan")
    parser.add_argument("wifi")
    parser.add_argument("local", nargs="?")
    parser.add_argument("--paired", action="store_true")
    parser.add_argument("--profile", choices=PROFILES)
    parser.add_argument("--resolution-ms", type=float)
    args = parser.parse_args()
    if args.paired and not args.local:
        parser.error("--paired exige referência local")
    if args.profile and not args.paired:
        parser.error("--profile exige --paired")
    if args.resolution_ms is not None and not (0 < args.resolution_ms < math.inf):
        parser.error("Resolução temporal inválida")
    try:
        local = read_trace(args.local, args.paired) if args.local else None
        report = {name: analyze(getattr(args, name), local, args.paired, args.profile)
                  for name in ("lan", "wifi")}
    except (OSError, ValueError, csv.Error) as error:
        parser.error(str(error))
    for row in report.values():
        row["instrument_resolution_ms"] = args.resolution_ms
    print(json.dumps(report, indent=2, allow_nan=False))
    if not all(row["p99_publishable"] and row["eight_hour_span"] for row in report.values()):
        print("Relatório parcial. Exige 1.000 acionamentos e oito horas por cenário.", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())

