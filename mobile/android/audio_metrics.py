"""Account for each decoded PCM frame in an uninterrupted playback fixture."""
import re


def audio_metrics(logs):
    lines = [line.split("Oboe frames=", 1)[1] for line in logs.splitlines() if "Oboe frames=" in line]
    if not lines or "dropsBeforeWrite=" not in lines[-1]:
        return None  # Older APKs lack startup counters.
    line = "oboe=" + lines[-1].replace("AudioTrack frames=", "track=")
    fields = dict(re.findall(r"(\w+)=([^\s]+)", line))
    result = {k: int(fields[k]) for k in (
        "oboe", "track", "queueDrops", "shortWrites", "invalidated", "recovered",
        "dropsBeforeWrite", "dropsAfterWrite", "focusMs", "openedMs", "firstWriteMs")}
    result["pausedPCM"] = int(re.findall(r"pausedPCM=(\d+)", logs)[-1])
    result["received"] = int(re.findall(r"Received PCM=(\d+)", logs)[-1])
    assert all(n >= 0 for k, n in result.items() if not k.endswith("Ms")), result
    assert result["dropsBeforeWrite"] + result["dropsAfterWrite"] == result["queueDrops"], result
    accepted = result["oboe"] + result["track"]
    # Recovered frames are already part of the native output counters.
    assert result["recovered"] <= accepted, result
    if accepted:
        assert 0 <= result["focusMs"] <= result["openedMs"] <= result["firstWriteMs"], result
    accounted = accepted + sum(result[k] for k in ("pausedPCM", "queueDrops", "shortWrites", "invalidated"))
    assert result["received"] == accounted, result
    return result
