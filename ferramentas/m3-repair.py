"""Exercise recovery over actual QUIC and RTP with controlled loss in demo media."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]


def trial(binary, fec, drop):
    env = {k:v for k,v in os.environ.items() if not k.startswith("STREAM_")}
    env.update(STREAM_SECONDS="5", STREAM_RELIABLE="0", STREAM_RTP="1",
               STREAM_ENCODER="libx264", STREAM_FPS="30", STREAM_KBPS="4500",
               STREAM_FEC=str(fec), STREAM_DROP=str(int(drop)))
    run = subprocess.run([binary, "check"], cwd=ROOT, env=env, text=True,
                         stdout=subprocess.PIPE, timeout=50, check=True)
    stats = json.loads(run.stdout)
    # The demo skips data blocks 3, 56, 109, ... after caching them.
    blocks = stats["delivered"] + stats["lost"]
    skipped = (blocks + 49) // 53 if drop else 0
    assert blocks > 106 and stats["bytes"] > 0
    assert not drop or stats["nacks"] + stats["recovered"] + stats["lost"] >= skipped
    return dict(fec=fec, skipped=skipped, stats=stats)


def main():
    default_bin = ROOT / ("target/release/stream.exe" if os.name == "nt" else "target/release/stream")
    binary = Path(sys.argv[1]).resolve() if len(sys.argv)>1 else default_bin
    trials = [trial(binary, 0, False)]
    for level in (0, 1, 2):
        trials.append(trial(binary, level, True))
    passed = all(t["stats"]["lost"] == 0 for t in trials)
    result = dict(sha256=hashlib.sha256(binary.read_bytes()).hexdigest(),
                  transport="QUIC/RTP loopback", trials=trials, passed=passed)
    print(json.dumps(result, indent=2))
    return 0 if passed else 1


if __name__ == "__main__":
    sys.exit(main())
