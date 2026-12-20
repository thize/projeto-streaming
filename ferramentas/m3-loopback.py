"""Regressão QUIC com vídeo sintético e roteador UDP em loopback."""
import argparse
import hashlib
import heapq
import json
import os
import platform
import random
import re
import select
import socket
import subprocess
import tempfile
import time
from dataclasses import dataclass
from pathlib import Path


@dataclass(frozen=True)
class Profile:
    name: str
    rtt_ms: int
    jitter_ms: int
    kbps: int
    loss_pct: int
    blackout_s: float = 0


PROFILES = (
    Profile("ideal", 2, 0, 20000, 0),
    Profile("limitado", 30, 8, 5000, 1),
    Profile("interrupcao_curta", 30, 8, 5000, 1, 1),
)
SEED = 42
BUDGET_KBPS = 4500
CLIP_SECONDS = 6
MAX_QUEUE = 1024
BLACKOUT_AT = 2.0


def relay(sock, server, client, profile):
    peer = None
    queue = []
    tails = [0.0, 0.0]
    lost = blackout = overflow = serial = host_bytes = 0
    restart = None
    rng = random.Random(SEED)
    start = time.monotonic()
    end = BLACKOUT_AT + profile.blackout_s

    def interrupted(now):
        return BLACKOUT_AT <= now < end

    while client.poll() is None:
        now = time.monotonic() - start
        if now > 25:
            raise TimeoutError(f"{profile.name}: cliente excedeu 25 s")
        while queue and queue[0][0] <= now:
            _, _, packet, dst, downstream = heapq.heappop(queue)
            if interrupted(now):
                blackout += 1
                continue
            sock.sendto(packet, dst)
            if downstream:
                host_bytes += len(packet) + 28  # UDP e IPv4 em loopback
                if profile.blackout_s and now >= end and restart is None and len(packet) > 900:
                    restart = round((now - end) * 1000, 1)
        wait = min(0.01, max(0, queue[0][0] - now)) if queue else 0.01
        if not select.select([sock], [], [], wait)[0]:
            continue
        packet, addr = sock.recvfrom(65536)
        now = time.monotonic() - start
        if interrupted(now):
            blackout += 1
            continue
        downstream = addr == server
        if not downstream and peer is None:
            peer = addr
        if not downstream and addr != peer:
            continue
        dst = peer if downstream else server
        if dst is None:
            continue
        if rng.randrange(100) < profile.loss_pct:
            lost += 1
            continue
        if len(queue) >= MAX_QUEUE:
            overflow += 1
            continue
        direction = int(downstream)
        tails[direction] = max(now, tails[direction]) + (len(packet) + 28) * 8 / (profile.kbps * 1000)
        arrival = tails[direction] + (profile.rtt_ms / 2 + rng.uniform(0, profile.jitter_ms)) / 1000
        serial += 1
        heapq.heappush(queue, (arrival, serial, packet, dst, downstream))
    return dict(
        random_drops=lost, blackout_drops=blackout, queue_drops=overflow,
        forwarded_host_ipv4_bytes=host_bytes, first_large_datagram_after_blackout_ms=restart,
        wall_s=round(time.monotonic() - start, 3),
    )


def run(binary, profile, repetition, video_kbps):
    env = {key: value for key, value in os.environ.items() if not key.startswith("STREAM_")}
    env.update(STREAM_SECONDS=str(CLIP_SECONDS), STREAM_RESUME="1", STREAM_RELIABLE="1",
               STREAM_MAX_KBPS=str(BUDGET_KBPS), STREAM_KBPS=str(video_kbps))

    # Convite efêmero para o ensaio, passado pelo stdin e omitido da evidência.
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sock, \
            tempfile.TemporaryFile() as host_err, tempfile.TemporaryFile() as client_err:
        sock.bind(("127.0.0.1", 0))
        host = subprocess.Popen([binary, "host", "demo", "127.0.0.1:0"],
                                stdout=subprocess.PIPE, stderr=host_err, env=env)
        client = None
        try:
            if not select.select([host.stdout], [], [], 5)[0]:
                raise TimeoutError("host não anunciou a porta")
            header = host.stdout.readline().decode()
            port = re.match(r"Host 127\.0\.0\.1:(\d+) / demo", header)
            invite = host.stdout.readline() if port else b""
            if not invite:
                raise ValueError("host não emitiu um convite")
            # O processo do cliente nunca recebe o endereço de um host externo.
            client = subprocess.Popen([binary, "verify", f"127.0.0.1:{sock.getsockname()[1]}"],
                                      stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                      stderr=client_err, env=env)
            client.stdin.write(invite)
            client.stdin.close()
            metrics = relay(sock, ("127.0.0.1", int(port[1])), client, profile)
            output = client.stdout.read()
            host_code = host.wait(5)
            host_tail = host.stdout.read().decode()
            host_err.seek(0)
            client_err.seek(0)
            log = host_err.read().decode(errors="replace")
            if host_code or client.returncode:
                details = client_err.read().decode(errors="replace")
                raise RuntimeError(f"{profile.name}: host={host_code}, cliente={client.returncode}\n{log}\n{details}")
            sent = int(re.search(r"(\d+) blocos enviados", host_tail)[1])
            wire = int(re.search(r"wire_kbps=(\d+)", log)[1])
            stats = json.loads(output)
            criteria = {
                "todos_blocos_recebidos": sent == stats["delivered"] and sent > 0 and stats["lost"] == 0,
                "taxa_dentro_do_teto": 0 < wire <= BUDGET_KBPS,
                "sem_estouro_da_fila": metrics["queue_drops"] == 0,
                "perda_aplicada": (metrics["random_drops"] > 0) == (profile.loss_pct > 0),
            }
            if profile.blackout_s:
                restart = metrics["first_large_datagram_after_blackout_ms"]
                criteria["trafego_retomado_apos_blackout"] = (
                    metrics["blackout_drops"] > 0 and restart is not None and restart <= 2000
                )
            return dict(profile=vars(profile), repetition=repetition, sent=sent, wire_kbps=wire,
                        stats=stats, relay=metrics, criteria=criteria,
                        wall_to_clip_ratio=round(metrics["wall_s"] / CLIP_SECONDS, 3))
        finally:
            for process in (client, host):
                if process is not None:
                    if process.poll() is None:
                        process.kill()
                    process.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", default=Path("target/debug/stream"), type=Path)
    parser.add_argument("--output", type=Path, help="Novo caminho para o relatório JSON")
    parser.add_argument("--repeat", default=2, choices=range(1, 6), type=int)
    parser.add_argument("--video-kbps", default=6000, type=int, help="Taxa pedida ao encoder")
    args = parser.parse_args()
    if not 500 <= args.video_kbps <= 100000:
        parser.error("--video-kbps deve estar entre 500 e 100000")
    binary = args.binary.resolve(strict=True)
    report = dict(host=platform.platform(), binary_sha256=hashlib.sha256(binary.read_bytes()).hexdigest(),
                  transport="QUIC confiável", seed=SEED, budget_kbps=BUDGET_KBPS, blackout_start_s=BLACKOUT_AT,
                  requested_video_kbps=args.video_kbps, clip_seconds=CLIP_SECONDS,
                  note="Vídeo sintético em IPv4 loopback. Datagramas grandes são um indicador de tráfego, sem medição de tela. O blackout curto testa a sessão existente.",
                  trials=[])
    for number in range(1, args.repeat + 1):
        for profile in PROFILES:
            report["trials"].append(run(binary, profile, number, args.video_kbps))
    report["passed"] = all(all(trial["criteria"].values()) for trial in report["trials"])
    encoded = json.dumps(report, indent=2, ensure_ascii=False) + "\n"
    if args.output:
        with args.output.open("x", encoding="utf-8") as stream:
            stream.write(encoded)
    else:
        print(encoded, end="")
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
