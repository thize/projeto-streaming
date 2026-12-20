"""Read a soak.py directory without opening the lock or reporting free-form log text.

Usage: python3 macos/soak-report.py runs/mac/soak-86400-30
Exit 0 means a report was produced. Consult status, including partial and failed.
Percentiles use nearest rank. Gap counts use twice the nominal sampling period.
"""
import argparse
import hashlib
import json
import math
from pathlib import Path
import re
import sys

COUNTERS = ("delivered", "recovered", "lost", "late", "bytes", "nacks")
LINE = re.compile(r"(\d+) ms RTT (\d+(?:\.\d+)?)(ns|µs|us|ms|s) Stats \{ "
                  + ", ".join(k + r": (\d+)" for k in COUNTERS) + r" \}")
MS = {"ns": 1e-6, "µs": .001, "us": .001, "ms": 1, "s": 1000}
FAILURES = {"FileNotFoundError", "TimeoutError", "TimeoutExpired", "AssertionError",
            "IndexError", "PermissionError", "JSONDecodeError", "CalledProcessError",
            "KeyboardInterrupt", "SystemExit", "BrokenPipeError", "OSError"}


def check(condition):
    if not condition:
        raise ValueError()


def number(value):
    check(type(value) in (int, float) and math.isfinite(value) and value >= 0)
    return value


def count(value):
    check(type(value) is int and value >= 0)
    return value


def unique(pairs):
    result = dict(pairs)
    check(len(result) == len(pairs))
    return result


def distribution(values):
    if not values:
        return None
    ordered = sorted(values)
    return {"min": ordered[0], "max": ordered[-1],
            **{f"p{p}": ordered[math.ceil(p*len(ordered)/100)-1] for p in (50, 95, 99)}}


def gaps(times, period):
    delta = [round(t-prev, 6) for t, prev in zip(times, [0]+times)]
    check(all(d > 0 for d in delta[1:]))
    return dict(period_s=period, max_s=max(delta, default=None),
                over_twice_period=sum(d > 2*period for d in delta))


def rows(path, partial):
    # Ignore only a final unflushed fragment of an unfinished run.
    if not path.exists():
        return
    with path.open("rb") as f:
        for line in f:
            if not line.endswith(b"\n"):
                check(partial)
                break
            yield line.rstrip(b"\r\n").decode("utf-8", "replace")


def memory(path, partial, period):
    lines = rows(path, partial)
    header = next(lines, None)
    times, sizes, loads = [], [], []
    if header is not None:
        check(header in ("seconds,rss_bytes", "seconds,rss_bytes,load_1m,sample_gap_s"))
        width = len(header.split(","))
        for line in lines:
            fields = line.split(",")
            check(len(fields) == width and all(re.fullmatch(r"\d+(?:\.\d+)?", f) for f in fields))
            t = number(float(fields[0]))
            sizes.append(count(int(fields[1])))
            if width == 4:
                loads.append(number(float(fields[2])))
                gap = number(float(fields[3]))
                check(abs(t - (times[-1] if times else 0) - gap) <= .011)
            times.append(t)
    # The early baseline excludes initialization. Retain raw first and last
    # values as well since shutdown may remove processes from the RSS sample.
    steady = [s for t, s in zip(times, sizes) if t >= 60]
    baseline = steady[0] if steady else None
    return dict(samples=len(times), last_s=times[-1] if times else None,
                gaps=gaps(times,period), load_1m=distribution(loads),
                rss_bytes=distribution(sizes), first_bytes=sizes[0] if sizes else None,
                last_bytes=sizes[-1] if sizes else None,
                delta_bytes=sizes[-1]-sizes[0] if sizes else None,
                baseline_after_60s_bytes=baseline,
                delta_after_60s_bytes=steady[-1]-baseline if steady else None)


def counters(obj, previous):
    stats = {k: count(obj[k]) for k in COUNTERS}
    check(stats["recovered"] <= stats["delivered"])
    check(not previous or all(stats[k] >= previous[k] for k in COUNTERS))
    return stats


def transport(path, partial, final):
    times, rtt, stats = [], [], None
    for line in rows(path, partial):
        if " ms RTT " not in line:
            continue
        match = LINE.fullmatch(line)
        check(match)
        ms, value, unit, *values = match.groups()
        times.append(number(int(ms)/1000))
        rtt.append(round(number(float(value)*MS[unit]), 6))
        stats = counters(dict(zip(COUNTERS, map(int, values))), stats)
    if final is not None:
        stats = counters(final, stats)
        check(stats["delivered"] > 0 and stats["bytes"] > 0 and stats["lost"] == 0)
    total = stats["delivered"] + stats["lost"] if stats else 0
    return dict(samples=len(times), last_s=times[-1] if times else None,
                gaps=gaps(times,1), rtt_ms=distribution(rtt), counters=stats,
                loss_pct=round(100*stats["lost"]/total, 8) if total else None,
                counters_source="result" if final is not None else ("verify" if stats else None))


def terminal(directory):
    files = [directory/name for name in ("result.json","failure.json") if (directory/name).exists()]
    check(len(files) <= 1)
    return files[0] if files else None


def report(directory):
    match = re.fullmatch(r"soak-(\d+)-(30|60|120)", directory.name)
    check(match and directory.is_dir())
    seconds, fps = map(int, match.groups())
    check(5 <= seconds <= 259200)
    end = terminal(directory)
    status, digest, elapsed, failure, final = "partial", None, None, None, None
    if end:
        raw = end.read_bytes()
        data = json.loads(raw, object_pairs_hook=unique)
        check(count(data["seconds"]) == seconds and count(data["fps"]) == fps)
        elapsed = number(data["elapsed"])
        digest = data["sha256"]
        check(digest is None or re.fullmatch("[0-9a-f]{64}",digest))
        if end.name == "result.json":
            check(digest and elapsed >= seconds-1 and isinstance(data["stats"],dict))
            status, final = "completed", data["stats"]
        else:
            status = "failed"
            codes = data["exit_codes"]
            check(isinstance(codes,list) and len(codes)<=2 and
                  all(c is None or type(c) is int and -255<=c<=255 for c in codes))
            cause = data["error"]
            failure = dict(error=cause if cause in FAILURES else "Other",
                           exit_codes=codes, load_1m=number(data["load_1m"]))
    period = 10 if seconds >= 600 else 1
    mem = memory(directory/"memory.csv", not end, period)
    net = transport(directory/"verify.log", not end, final)
    check(terminal(directory) == end)
    observed = max(net["last_s"] or 0, mem["last_s"] or 0)
    check((end or mem["samples"] or net["samples"]) and observed <= seconds+41)
    if end:
        check(count(data["samples"]) == mem["samples"] and elapsed+.01 >= observed)
        check(count(data["peak_rss_bytes"]) == (mem["rss_bytes"] or {}).get("max",0))
        if final is not None:
            check(mem["samples"] and net["samples"] and data["peak_rss_bytes"]>0)
            # Require coverage near the requested end. An old result file and
            # truncated logs cannot stand in for a completed long soak.
            check(net["last_s"] >= seconds-3 and mem["last_s"] >= seconds-2*period-1)
    for series in (mem, net):
        series["tail_gap_s"] = (round(max(0,(elapsed if end else observed)-series["last_s"]),3)
                                if series["samples"] else None)
    return dict(status=status, target_s=seconds, configured_fps=fps, sha256=digest,
                terminal_sha256=hashlib.sha256(raw).hexdigest() if end else None,
                elapsed_s=elapsed, last_observed_s=observed,
                progress_pct=round(min(100,100*(elapsed if end else observed)/seconds),4),
                memory=mem, transport=net, failure=failure)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory",type=Path)
    try:
        value = report(parser.parse_args().directory)
        print(json.dumps(value, indent=2, allow_nan=False))
    except (ValueError, TypeError, OSError, OverflowError, KeyError, RecursionError):
        print('{"status":"invalid"}')
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
