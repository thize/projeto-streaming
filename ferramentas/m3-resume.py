"""D06 no Mac. QUIC pareado, cofre descartável e processo de jogo simulado."""
import hashlib
import json
import os
from pathlib import Path
import re
import select
import shutil
import socket
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
LOOP = "127.0.0.1"
CUT = 2
RESTORE = CUT + 10


def relay(sock, server, client):
    peer = None
    start = time.monotonic()
    dropped = [0, 0]
    before = after = 0
    first_large = last_before = first_after = None
    peers = set()
    while client.poll() is None:
        if time.monotonic() - start > 45:
            raise TimeoutError("cliente sem conclusão")
        if not select.select([sock], [], [], 0.01)[0]:
            continue
        data, addr = sock.recvfrom(65536)
        if addr[0] != LOOP:
            continue
        downstream = addr == server
        if not downstream:
            peers.add(addr)
            peer = addr
        if peer is None:
            continue
        now = time.monotonic() - start
        if CUT <= now < RESTORE:
            dropped[int(downstream)] += 1
            continue
        sock.sendto(data, peer if downstream else server)
        large = downstream and len(data) > 900
        if now < CUT:
            last_before = now
            before += int(large)
        else:
            if first_after is None:
                first_after = now
            if large and first_large is None:
                first_large = round((now - RESTORE) * 1000, 2)
            after += int(large)
    return dict(blackout_s=RESTORE-CUT, start_s=CUT, client_ports=len(peers),
                dropped_up=dropped[0], dropped_down=dropped[1],
                large_before=before, large_after=after, first_large_ms=first_large,
                forwarding_gap_s=first_after-last_before if first_after and last_before else 0)


def command(proc, line):
    proc.stdin.write((line + "\n").encode())
    proc.stdin.flush()


def response(proc):
    if not select.select([proc.stdout], [], [], 8)[0]:
        raise TimeoutError("agente sem resposta")
    return proc.stdout.readline().decode().strip()


def run(folder, sock, host_log, client_log):
    exe = folder / "stream-release"
    shutil.copy2(ROOT / "target/release/stream", exe)
    # O executável busca peer-vault no próprio diretório. Só há dados sintéticos.
    vault = folder / "peer-vault"
    vault.write_text("""#!/bin/sh
set -euC
umask 077
case "$2" in host-test.bin|client-pc.bin) ;; *) exit 1 ;; esac
case "$1" in
    add) cat > "$HOME/$2" ;;
    read) cat "$HOME/$2" ;;
    *) exit 1 ;;
esac
""")
    vault.chmod(0o700)
    game = folder / "dummy"
    game.write_text("#!/bin/sh\necho $$ >> starts\nexec /bin/sleep 60\n")
    game.chmod(0o700)
    catalog = folder / "catalog.json"
    catalog.write_text(json.dumps({"dummy": dict(program=str(game), allow_stop=True)}))
    env = dict(PATH=os.environ["PATH"], HOME=str(folder), STREAM_SECONDS="6",
               STREAM_RESUME="1", STREAM_RELIABLE="1")
    sock.bind((LOOP, 0))
    host = subprocess.Popen([exe, "agent", LOOP+":0", catalog], env=env,
                            stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                            bufsize=0, stderr=host_log)
    client = None
    try:
        command(host, "pair test view")
        invite = response(host).split()[1]
        subprocess.run([exe, "pair-import", "pc"], env=env, input=(invite+"\n").encode(),
                       stdout=subprocess.DEVNULL, check=True, timeout=5)
        command(host, "start dummy")
        initial = response(host)
        command(host, "serve test demo")
        header = response(host)
        port = int(re.fullmatch(r"Paired 127\.0\.0\.1:(\d+) / demo", header)[1])
        client = subprocess.Popen([exe, "paired-verify", f"{LOOP}:{sock.getsockname()[1]}", "pc"],
                                  env=env, stdout=subprocess.PIPE, stderr=client_log)
        metrics = relay(sock, (LOOP, port), client)
        idle = response(host)
        command(host, "resume dummy")
        resumed = response(host)
        command(host, "stop dummy")
        stopped = response(host)
        command(host, "quit")
        host.wait(5)
        host_log.seek(0)
        client_log.seek(0)
        log = host_log.read().decode(errors="replace")
        generations = re.findall(r"host_generation=(\d+)", log)
        attempts = re.findall(rb"client_generation=(\d+)", client_log.read())
        stats = json.loads(client.stdout.read() or b'{}')
        criteria = dict(
            complete_cut=metrics["forwarding_gap_s"] >= 10 and min(metrics["dropped_up"], metrics["dropped_down"]) > 0,
            traffic=min(metrics["large_before"], metrics["large_after"]) > 1,
            new_generation=generations == ["0", "1"] and len(attempts) >= 2,
            verified=client.returncode == 0 and stats.get("delivered", 0) > 0 and stats.get("lost") == 0,
            host_finished=idle == "idle" and host.returncode == 0 and "Sessão encerrada:" not in log,
            single_process=initial == resumed and initial.startswith("active ") and stopped == "stopped"
                           and (folder/"starts").read_text().splitlines() == [initial.split()[1]],
        )
        return dict(binary_sha256=hashlib.sha256(exe.read_bytes()).hexdigest(),
                    transport="QUIC confiável IPv4 loopback, demo de 6 s por geração, perfil view",
                    limits="Cofre temporário. Processo sleep retomado via catálogo após a mídia. Sem entrada, troca de rota, sensor ou jogo real. Estatísticas da última geração.",
                    relay=metrics, host_generations=generations, client_attempts=list(map(int, attempts)),
                    stats=stats, criteria=criteria)
    finally:
        if client and client.poll() is None:
            client.kill()
            client.wait()
        if host.poll() is None:
            try:
                command(host, "stop dummy")
                command(host, "quit")
                host.wait(3)
            except (BrokenPipeError, subprocess.TimeoutExpired):
                host.kill()
                host.wait()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp, socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sock, \
            tempfile.TemporaryFile() as hl, tempfile.TemporaryFile() as cl:
        result = run(Path(tmp), sock, hl, cl)
    print(json.dumps(result, indent=2, ensure_ascii=False))
    raise SystemExit(0 if all(result["criteria"].values()) else 1)
