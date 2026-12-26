"""Matriz de interoperabilidade entre hosts e clientes de sistemas diferentes (F06). Só cena sintética.

Cada ponta é NOME=LOCAL e pode estar nesta máquina, numa distribuição WSL ou em outro computador por SSH:
    python ferramentas/interop.py --end windows=target/release/stream.exe \\
        --end linux=wsl:Ubuntu:/caminho/stream --end mac=ssh:usuario@maquina:/caminho/stream

O tráfego QUIC viaja dentro da conexão de controle de cada ponta: nenhuma porta é aberta na rede e
nenhuma regra de firewall muda. Por isso o ensaio prova compatibilidade, não latência. As três pontas
precisam de Python 3 e FFmpeg. O resultado se soma ao que já estiver em evidencias/interop/matriz.json.
"""
import argparse
import base64
import json
import os
import platform
import queue
import re
import struct
import subprocess
import sys
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "evidencias/interop"

# Runs at each end. It owns the processes there and carries their datagrams over its own stdin and stdout.
STATION = r'''
import json, os, platform, socket, stat, struct, subprocess, sys, tempfile, threading
exe, extra = sys.argv[1], json.loads(sys.argv[2])
if os.name == "nt":
    import msvcrt
    msvcrt.setmode(0, os.O_BINARY); msvcrt.setmode(1, os.O_BINARY)
source, sink, lock = os.fdopen(0, "rb", 0), os.fdopen(os.dup(1), "wb", 0), threading.Lock()
def emit(kind, body):
    with lock:
        data = kind + struct.pack("!I", len(body)) + body
        while data: data = data[sink.write(data):]
def say(**event): emit(b"J", json.dumps(event).encode())
def exact(size):
    data = b""
    while len(data) < size:
        part = source.read(size - len(data))
        if not part: raise EOFError
        data += part
    return data
box = tempfile.TemporaryDirectory()
home = box.name
env = {k: v for k, v in os.environ.items() if not k.startswith("STREAM_")}
env.update(HOME=home, LOCALAPPDATA=home, XDG_DATA_HOME=home, XDG_CONFIG_HOME=home, **extra)
# The credential of the reconnection case is made up and lives only in this folder.
def shim(path, text):
    with open(path, "w") as f: f.write(text)
    os.chmod(path, stat.S_IRWXU)
if sys.platform == "darwin":
    import shutil
    copy = os.path.join(home, "stream"); shutil.copy2(exe, copy); exe = copy
    shim(os.path.join(home, "peer-vault"), '#!/bin/sh\nset -eu\ncase "$1" in add) cat >"$HOME/$2";; read) cat "$HOME/$2";; *) exit 1;; esac\n')
elif os.name != "nt":
    os.mkdir(os.path.join(home, "bin"))
    shim(os.path.join(home, "bin/secret-tool"), '#!/bin/sh\nset -eu\nop="$1"; for last; do :; done\ncase "$op" in store) cat >"$HOME/s$last";; lookup) cat "$HOME/s$last";; clear) rm -f "$HOME/s$last";; esac\n')
    env["PATH"] = os.path.join(home, "bin") + os.pathsep + env["PATH"]
udp = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); udp.bind(("127.0.0.1", 0)); udp.settimeout(0.5)
peer, jobs = [None], {}
def datagrams():
    while True:
        try: data, address = udp.recvfrom(65536)
        except socket.timeout: continue
        except ConnectionResetError: continue
        except OSError: return
        if address[0] == "127.0.0.1":
            if not fixed[0]: peer[0] = address
            emit(b"D", data)
fixed = [False]
def follow(name, process):
    for line in process.stdout: say(event="line", id=name, text=line.rstrip("\r\n"))
    code = process.wait()
    with open(os.path.join(home, name + ".err"), errors="replace") as f: say(event="exit", id=name, code=code, err=f.read()[-20000:])
def encoders(names):
    good = []
    for name in names:
        command = ["ffmpeg", "-v", "error", "-nostdin"]
        if name.endswith("_vaapi"): command += ["-vaapi_device", "/dev/dri/renderD128"]
        command += ["-f", "lavfi", "-i", "color=size=640x360:rate=30", "-frames:v", "3"]
        if name.endswith("_vaapi"): command += ["-vf", "format=nv12,hwupload"]
        try: ok = subprocess.run(command + ["-c:v", name, "-f", "null", "-"], env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=20).returncode == 0
        except (OSError, subprocess.TimeoutExpired): ok = False
        if ok: good.append(name)
    return good
threading.Thread(target=datagrams, daemon=True).start()
say(event="ready", port=udp.getsockname()[1], system=platform.system(), release=platform.release(), machine=platform.machine())
try:
    while True:
        kind, size = struct.unpack("!cI", exact(5))
        body = exact(size)
        if kind == b"D":
            if peer[0]:
                try: udp.sendto(body, peer[0])
                except OSError: pass
            continue
        order = json.loads(body); op = order["op"]
        if op == "spawn":
            with open(os.path.join(home, order["id"] + ".err"), "w") as err:
                process = subprocess.Popen([exe, *order["args"]], env={**env, **order.get("env", {})}, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=err, text=True, bufsize=1)
            jobs[order["id"]] = process
            threading.Thread(target=follow, args=(order["id"], process), daemon=True).start()
        elif op == "write":
            try: jobs[order["id"]].stdin.write(order["text"] + "\n"); jobs[order["id"]].stdin.flush()
            except OSError: pass
        elif op == "target": fixed[0] = True; peer[0] = ("127.0.0.1", order["port"])
        elif op == "encoders": say(event="encoders", names=encoders(order["names"]))
except EOFError: pass
finally:
    for process in jobs.values():
        if process.poll() is None: process.kill()
        process.wait()
'''


class Station:
    """One end of the session, wherever it runs."""

    def __init__(self, place, extra):
        code = base64.b64encode(STATION.encode()).decode()
        boot = f"import base64;exec(base64.b64decode('{code}'))"
        kind, _, rest = place.partition(":")
        if kind == "wsl":
            distro, exe = rest.split(":", 1)
            command = ["wsl", "-d", distro, "--exec", "python3", "-c", boot, exe, json.dumps(extra)]
        elif kind == "ssh":
            host, exe = rest.split(":", 1)
            quoted = json.dumps(extra).replace("'", "'\\''")
            command = ["ssh", "-T", host, f"PATH=$PATH:/opt/homebrew/bin python3 -c \"{boot}\" '{exe}' '{quoted}'"]
        else:
            command = [sys.executable, "-c", boot, str(Path(place).resolve()), json.dumps(extra)]
        self.process = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.events, self.forward, self.count = queue.Queue(), None, 0
        self.lock = threading.Lock()
        threading.Thread(target=self._read, daemon=True).start()
        self.info = self.wait("ready", 30)

    def _read(self):
        pipe = self.process.stdout
        while len(head := pipe.read(5)) == 5:
            kind, size = struct.unpack("!cI", head)
            body = pipe.read(size)
            if kind == b"J":
                self.events.put(json.loads(body))
            elif self.forward:
                self.count += 1
                self.forward(body)
        self.events.put({"event": "gone"})

    def _write(self, kind, body):
        with self.lock:
            try:
                self.process.stdin.write(kind + struct.pack("!I", len(body)) + body)
                self.process.stdin.flush()
            except OSError:
                pass

    def order(self, op, **fields):
        self._write(b"J", json.dumps({"op": op, **fields}).encode())

    def datagram(self, body):
        self._write(b"D", body)

    def wait(self, event, seconds, name=None):
        limit = time.monotonic() + seconds
        while True:
            try:
                got = self.events.get(timeout=max(0.01, limit - time.monotonic()))
            except queue.Empty:
                raise TimeoutError(f"sem {event} de {name or 'ponta'}") from None
            if got["event"] == "gone":
                raise ConnectionError("a ponta encerrou")
            if got["event"] == event and (name is None or got["id"] == name):
                return got
            if got["event"] == "exit" and event == "line" and got["id"] == name:
                raise RuntimeError(f"{name} saiu com {got['code']}")

    def close(self):
        try:
            self.process.stdin.close()
            self.process.wait(timeout=10)
        except (OSError, subprocess.TimeoutExpired):
            self.process.kill()
            self.process.wait()


HEVC = {"Windows": ("hevc_nvenc", "hevc_amf", "hevc_qsv"), "Linux": ("hevc_nvenc", "hevc_vaapi"), "Darwin": ("hevc_videotoolbox",)}
H264 = {"Windows": ("h264_nvenc", "h264_amf", "h264_qsv", "libx264"), "Linux": ("h264_nvenc", "h264_vaapi", "libx264"),
        "Darwin": ("h264_videotoolbox", "libx264")}


def connect(host, client, cut=None):
    """Joins both ends. During `cut` (start, length) in seconds nothing passes, in either direction."""
    begin = time.monotonic()
    dropped = [0]

    def gate(target):
        def push(body):
            now = time.monotonic() - begin
            if cut and cut[0] <= now < cut[0] + cut[1]:
                dropped[0] += 1
            else:
                target.datagram(body)
        return push

    host.forward, client.forward = gate(client), gate(host)
    return dropped


def session(host, client, seconds, host_env, client_env):
    common = {"STREAM_SECONDS": str(seconds)}
    host.order("spawn", id="host", args=["host", "demo", "127.0.0.1:0"], env={**common, **host_env})
    line = host.wait("line", 20, "host")["text"]
    port = int(re.match(r"Host 127\.0\.0\.1:(\d+) ", line)[1])
    host.order("target", port=port)
    invite = host.wait("line", 10, "host")["text"]
    connect(host, client)
    client.order("spawn", id="client", args=["verify", f"127.0.0.1:{client.info['port']}"], env={**common, **client_env})
    client.order("write", id="client", text=invite)
    stats = json.loads(client.wait("line", seconds + 40, "client")["text"])
    code = client.wait("exit", 20, "client")["code"]
    host_exit = host.wait("exit", 20, "host")
    return dict(ok=code == 0 and host_exit["code"] == 0 and stats["delivered"] > 0 and stats["lost"] == 0,
                stats={k: stats[k] for k in ("delivered", "recovered", "lost", "late")})


def resume(host, client):
    """Ten seconds without network in the middle of a paired session."""
    env = {"STREAM_SECONDS": "6", "STREAM_RESUME": "1", "STREAM_RELIABLE": "1"}
    host.order("spawn", id="agent", args=["agent", "127.0.0.1:0"], env=env)
    host.order("write", id="agent", text="pair test view")
    invite = host.wait("line", 20, "agent")["text"].split()[1]
    client.order("spawn", id="import", args=["pair-import", "pc"], env=env)
    client.order("write", id="import", text=invite)
    if client.wait("exit", 20, "import")["code"]:
        raise RuntimeError("registro recusado")
    host.order("write", id="agent", text="serve test demo")
    line = host.wait("line", 20, "agent")["text"]
    host.order("target", port=int(re.fullmatch(r"Paired 127\.0\.0\.1:(\d+) / demo", line)[1]))
    dropped = connect(host, client, (2, 10))
    client.order("spawn", id="client", args=["paired-verify", f"127.0.0.1:{client.info['port']}", "pc"], env=env)
    stats = json.loads(client.wait("line", 60, "client")["text"])
    code = client.wait("exit", 20, "client")["code"]
    host.order("write", id="agent", text="quit")
    log = host.wait("exit", 20, "agent")["err"]
    generations = re.findall(r"host_generation=(\d+)", log)
    return dict(ok=code == 0 and dropped[0] > 0 and len(generations) >= 2 and stats["delivered"] > 0 and stats["lost"] == 0,
                generations=len(generations), stats={k: stats[k] for k in ("delivered", "recovered", "lost", "late")})


def pair(places, extras, host_name, client_name, seconds):
    cases = {}

    def attempt(name, action):
        host = client = None
        try:
            host = Station(places[host_name], extras.get(host_name, {}))
            client = Station(places[client_name], extras.get(client_name, {}))
            cases[name] = action(host, client)
        except Exception as error:  # one broken case must not hide the others
            cases[name] = dict(ok=False, error=f"{type(error).__name__}: {error}"[:200])
        finally:
            for end in (host, client):
                if end:
                    end.close()
        print(f"  {host_name} -> {client_name}  {name:<22} {'OK' if cases[name]['ok'] else cases[name].get('ignored') or 'FALHOU'}", flush=True)

    def first(end, table):
        end.order("encoders", names=table[end.info["system"]])
        names = end.wait("encoders", 90)["names"]
        return names[0] if names else None

    def video(table, transport, accept):
        def action(host, client):
            encoder = first(host, table)
            if not encoder:
                return dict(ok=False, ignored="sem encoder neste host")
            got = session(host, client, seconds, {"STREAM_ENCODER": encoder, **transport}, {"STREAM_ACCEPT": accept, **transport})
            return dict(got, encoder=encoder)
        return action

    reliable, rtp = {"STREAM_RELIABLE": "1"}, {"STREAM_RTP": "1"}
    attempt("h264 confiável", video(H264, reliable, "h264"))
    attempt("h264 rtp", video(H264, rtp, "h264"))
    attempt("hevc confiável", video(HEVC, reliable, "h264,hevc"))
    # The host prefers HEVC and the client does not read it: the session has to open anyway.
    attempt("recuo hevc para h264", video(HEVC, reliable, "h264"))
    attempt("rede 10 s fora", resume)
    return cases


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--end", action="append", required=True, metavar="NOME=LOCAL")
    parser.add_argument("--env", action="append", default=[], metavar="NOME:VAR=VALOR")
    parser.add_argument("--only", action="append", metavar="HOST>CLIENTE")
    parser.add_argument("--seconds", type=int, default=5)
    args = parser.parse_args()
    places = dict(item.split("=", 1) for item in args.end)
    if unknown := set(places) - {"windows", "linux", "mac"}:
        parser.error(f"nomes aceitos: windows, linux e mac, não {', '.join(unknown)}")
    extras = {}
    for item in args.env:
        name, _, rest = item.partition(":")
        key, _, value = rest.partition("=")
        extras.setdefault(name, {})[key] = value
    wanted = [tuple(o.split(">")) for o in args.only] if args.only else [(h, c) for h in places for c in places]
    OUT.mkdir(parents=True, exist_ok=True)
    path = OUT / "matriz.json"
    table = json.loads(path.read_text(encoding="utf-8")) if path.exists() else {}
    for host_name, client_name in wanted:
        cases = pair(places, extras, host_name, client_name, args.seconds)
        table[f"{host_name}>{client_name}"] = dict(
            date=time.strftime("%Y-%m-%d"), approved=all(c["ok"] or "ignored" in c for c in cases.values()),
            same_machine=not any(places[n].startswith("ssh:") for n in (host_name, client_name)), cases=cases)
        path.write_text(json.dumps(table, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    missing = [f"{h}>{c}" for h in ("windows", "linux", "mac") for c in ("windows", "linux", "mac") if f"{h}>{c}" not in table]
    print(f"{sum(v['approved'] for v in table.values())} de 9 combinações aprovadas." + (f" Faltam: {', '.join(missing)}." if missing else ""))
    return 0 if all(table[f"{h}>{c}"]["approved"] for h, c in wanted) else 1


if __name__ == "__main__":
    raise SystemExit(main())
