"""D01. Reproduz o roteador de loopback com relógio virtual e datagramas fixos."""
import hashlib
import importlib
import json
from pathlib import Path
from unittest.mock import patch

router = importlib.import_module("m3-loopback")
HOST = ("127.0.0.1", 4000)
CLIENT = ("127.0.0.1", 4001)
COUNT = 2400
STEP = 0.0025


class Replay:
    def __init__(self, step=STEP):
        self.step = step
        self.now = 0.0
        self.index = 0
        self.trace = []

    def poll(self):
        return 0 if self.now > COUNT * STEP + 1 else None

    def select(self, readers, writers, errors, wait):
        arrival = self.index * self.step
        if self.index < COUNT and arrival <= self.now + wait:
            self.now = arrival
            return readers, [], []
        self.now += wait
        return [], [], []

    def recvfrom(self, size):
        index = self.index
        self.index += 1
        upstream = index % 5 == 0
        packet = index.to_bytes(4, "big").ljust(64 if upstream else 1200, b"0")
        return packet, CLIENT if upstream else HOST

    def sendto(self, packet, dst):
        index = int.from_bytes(packet[:4], "big")
        assert dst == (HOST if index % 5 == 0 else CLIENT)
        self.trace.append((index, round(self.now * 1e9)))


def replay(profile, seed):
    sim = Replay()
    with patch.object(router, "SEED", seed), patch.object(router, "select", sim), \
            patch.object(router.time, "monotonic", lambda: sim.now):
        stats = router.relay(sim, HOST, sim, profile)
    assert sim.index == COUNT and stats["queue_drops"] == 0
    assert len(sim.trace) + stats["random_drops"] + stats["blackout_drops"] == COUNT
    assert len(set(i for i, _ in sim.trace)) == len(sim.trace)
    assert bool(stats["blackout_drops"]) == bool(profile.blackout_s)
    assert bool(stats["random_drops"]) == bool(profile.loss_pct)
    for i, ns in sim.trace:
        payload = 64 if i % 5 == 0 else 1200
        base = (payload + 28) * 8 / profile.kbps + profile.rtt_ms / 2
        delay = ns / 1e6 - i * STEP * 1000
        assert base - 1e-6 <= delay <= base + profile.jitter_ms + 1e-6
        assert not router.BLACKOUT_AT <= ns / 1e9 < router.BLACKOUT_AT + profile.blackout_s
    digest = hashlib.sha256(json.dumps(sim.trace).encode()).hexdigest()
    return dict(stats, trace_sha256=digest, forwarded=len(sim.trace))


def saturated():
    # A fila recebe mais de 30 Mbps para um enlace de 5 Mbps.
    profile = router.Profile("saturado", 30, 0, 5000, 0)
    sim = Replay(step=0.00025)
    with patch.object(router, "select", sim), patch.object(router.time, "monotonic", lambda: sim.now):
        stats = router.relay(sim, HOST, sim, profile)
    assert stats["queue_drops"] > 0
    assert len(sim.trace) + stats["queue_drops"] == COUNT
    arrivals = [ns for i, ns in sim.trace if i % 5]
    assert len(arrivals) > 1000
    spacing = (1200 + 28) * 8 * 1_000_000 // profile.kbps
    assert all(abs(b - a - spacing) <= 1 for a, b in zip(arrivals, arrivals[1:]))
    return dict(stats, spacing_ns=spacing, kbps=profile.kbps)


def main():
    result = {}
    for profile in router.PROFILES:
        baseline = replay(profile, router.SEED)
        for _ in range(2):
            assert replay(profile, router.SEED) == baseline
        if profile.loss_pct or profile.jitter_ms:
            assert replay(profile, router.SEED + 1) != baseline
        result[profile.name] = baseline
    limited = saturated()
    for _ in range(2):
        assert saturated() == limited
    print(json.dumps(dict(saturation=limited, seed=router.SEED, packets=COUNT, repetitions=3,
                          tolerance_ns=1, clock="virtual", profiles=result), indent=2))


if __name__ == "__main__":
    main()
