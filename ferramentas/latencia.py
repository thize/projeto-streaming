#!/usr/bin/env python3
"""Tela a tela, com a mesma cena e a mesma rede simulada, pela via nativa e pelo WebRTC (H06). Só Linux.

    python3 ferramentas/latencia.py --stream target/release/stream --chrome /caminho/chrome \\
        [--node-path PASTA_COM_playwright-core] [--rtt 0,30,60,120] [--loss 0,1,3] [--seconds 10]

Duas telas virtuais (Xvfb) fazem o papel dos dois computadores. A cena traz o número do quadro em um código de
barras. O ensaio lê a memória das duas telas, no mesmo relógio, e mede quanto cada quadro demora entre aparecer na
origem e aparecer no cliente: captura, encode, rede, decode e apresentação. As duas rotas usam H.264 por software
e o mesmo teto de bitrate. O kernel simula atraso, perda e 20 Mbps em uma rede isolada e sem saída, que só existe
durante o ensaio. Nada do computador real é capturado. Antes e depois de cada medição, o ensaio confere quanto
processador está livre e refaz a que coincidiu com outro trabalho no computador. O resultado é salvo a cada medição,
só com as que valeram, e --resume continua de onde parou. Requer ffmpeg, iproute2 com os módulos sch_netem e sch_tbf, Xvfb, openbox, xdotool, Node e o
playwright-core.
"""
import argparse
import json
import mmap
import multiprocessing
import os
import re
import shutil
import statistics
import struct
import subprocess as sp
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
WIDTH, HEIGHT, BITS, CELL = 1280, 720, 16, 40
HOST = "10.77.0.1"
LEFT, TOP = (WIDTH - BITS * CELL) // 2, HEIGHT // 2 - CELL
# Second row is the first one inverted: a half drawn or badly damaged code is recognised and ignored.
SCENE = (f"testsrc2=size={WIDTH}x{HEIGHT}:rate=60[a];color=black:size={BITS * CELL}x{2 * CELL}:rate=60,format=gray,"
         f"geq=lum='if(eq(mod(floor((N+1)/pow(2,floor(X/{CELL}))),2),lt(Y,{CELL})),255,0)'[b];"
         f"[a][b]overlay={LEFT}:{TOP}")

QUIET = .85  # part of the best speed seen that still counts as a free computer


def spin(_):
    count, end = 0, time.perf_counter() + .15
    while time.perf_counter() < end:
        count += 1
    return count


def table(rows):
    """The median of the repetitions of each cell."""
    cells = {}
    for row in rows:
        if "error" not in row:
            cells.setdefault((row["rtt_ms"], row["loss_pct"], row["route"]), []).append(row)
    return [dict(rtt_ms=rtt, loss_pct=loss, route=route, runs=len(group),
                 **{k: round(statistics.median(r[k] for r in group), 1)
                    for k in ("p50_ms", "p95_ms", "fps", "freezes_100ms", "frozen_ms", "wire_kbps")})
            for (rtt, loss, route), group in cells.items()]


def save(args, rows, best):
    """Writes the measurements made with a free computer and returns their medians."""
    valid = [dict(row, speed=round(row["speed"] / best, 2)) for _, row in sorted(rows, key=lambda entry: entry[0][:3])
             if row["speed"] >= QUIET * best]
    medians = table(valid)
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(dict(
        date=time.strftime("%Y-%m-%d"), scene=f"{WIDTH}x{HEIGHT} a 60 fps", kbps=args.kbps, encoder=args.encoder,
        seconds=args.seconds, best_speed=best, medians=medians, rows=valid), indent=1, ensure_ascii=False) + "\n", encoding="utf-8")
    return medians


SECRETS = """#!/bin/sh
set -eu
op="$1"; for last; do :; done
case "$op" in store) cat >"$HOME/s$last";; lookup) cat "$HOME/s$last";; clear) rm -f "$HOME/s$last";; esac
"""

GUEST = r"""
import {chromium} from "playwright-core"
import {createInterface} from "node:readline"
const [url, chrome, source, target, kbps] = process.argv.slice(2)
const flags = ["--mute-audio", "--no-first-run", "--disable-gpu", "--autoplay-policy=no-user-gesture-required",
    "--disable-background-timer-throttling", "--disable-renderer-backgrounding",
    "--disable-backgrounding-occluded-windows", "--disable-features=Translate,WebRtcHideLocalIpsWithMdns", "--window-position=0,0"]
const open = (display, more) => chromium.launch({headless: false, executablePath: chrome,
    env: {...process.env, DISPLAY: display}, args: [...flags, ...more]})
const host = await open(source, ["--auto-select-desktop-capture-source=Entire screen", "--window-size=600,400"])
const guest = await open(target, [])
try {
    const sharing = await (await host.newContext()).newPage()
    await sharing.addInitScript(() => {
        const Native = RTCPeerConnection
        window.RTCPeerConnection = class extends Native { constructor(o) { super(o); window.peer = this } }
        const share = navigator.mediaDevices.getDisplayMedia.bind(navigator.mediaDevices)
        navigator.mediaDevices.getDisplayMedia = o => share({...o, audio: false, video: {frameRate: {ideal: 60, max: 60}}})
    })
    await sharing.goto(url)
    await sharing.click("#share")
    await sharing.click("#invite", {timeout: 10000})
    await sharing.waitForFunction(() => document.querySelector("#url").value.length > 0)
    const page = await (await guest.newContext({viewport: null})).newPage()
    await page.addInitScript(() => {
        const Native = RTCPeerConnection
        window.RTCPeerConnection = class extends Native { constructor(o) { super(o); window.peer = this } }
    })
    await page.goto(await sharing.inputValue("#url"))
    await page.waitForFunction(() => document.querySelector("video").currentTime > .4, null, {timeout: 40000})
    await sharing.evaluate(async rate => {
        const sender = peer.getSenders().find(s => s.track?.kind === "video"), p = sender.getParameters()
        p.encodings[0].maxBitrate = rate * 1000
        await sender.setParameters(p)
    }, Number(kbps))
    await page.addStyleTag({content: `video{position:fixed!important;inset:0!important;width:100vw!important;
        height:100vh!important;object-fit:fill!important;z-index:2147483647!important;transform:none!important}`})
    const cdp = await page.context().newCDPSession(page)
    const {windowId} = await cdp.send("Browser.getWindowForTarget")
    await cdp.send("Browser.setWindowBounds", {windowId, bounds: {windowState: "fullscreen"}})
    console.log("ready")
    for await (const line of createInterface({input: process.stdin})) if (line === "stats") {
        const out = await page.evaluate(async () => {
            const report = await peer.getStats(), out = {}
            report.forEach(s => {
                if (s.type === "candidate-pair" && s.nominated && s.state === "succeeded")
                    out.candidate = report.get(s.localCandidateId)?.candidateType
                if (s.type === "inbound-rtp" && s.kind === "video") Object.assign(out, {
                    codec: report.get(s.codecId)?.mimeType, size: `${s.frameWidth}x${s.frameHeight}`,
                    jitter_buffer_ms: Math.round(1000 * s.jitterBufferDelay / s.jitterBufferEmittedCount)})
            })
            return out
        })
        console.log(JSON.stringify(out))
        break
    }
} finally {
    await Promise.allSettled([host.close(), guest.close()])
}
process.exit(0)
"""


def wait_for(predicate, seconds, what):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if value := predicate():
            return value
        time.sleep(0.05)
    raise TimeoutError(what)


class Screen:
    """A virtual screen whose picture is a file in memory."""

    def __init__(self, box, number, manager):
        self.name, self.dir = f":{number}", box / f"screen-{number}"
        self.dir.mkdir()
        self.children = [sp.Popen(["Xvfb", self.name, "-screen", "0", f"{WIDTH}x{HEIGHT}x24", "-nolisten", "tcp",
                                   "-fbdir", self.dir], stdout=sp.DEVNULL, stderr=sp.DEVNULL)]
        self.env = {**{k: v for k, v in os.environ.items() if k not in ("WAYLAND_DISPLAY", "XDG_SESSION_TYPE",
                                                                         "WSL_DISTRO_NAME")}, "DISPLAY": self.name}
        wait_for(lambda: sp.run(["xdotool", "mousemove", str(WIDTH - 1), str(HEIGHT - 1)], env=self.env,
                                capture_output=True).returncode == 0, 10, "Xvfb")
        if manager:
            self.children.append(sp.Popen(["openbox"], env=self.env, stdout=sp.DEVNULL, stderr=sp.DEVNULL))
        with open(self.dir / "Xvfb_screen0", "rb") as f:
            self.memory = mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ)
        header = struct.unpack("!25I", self.memory[:100])
        assert header[11] == 32, "32 bits por pixel"
        start, line = header[0] + header[19] * 12, header[12]
        # Green of the middle of each cell, first row and inverted row.
        self.cells = [tuple(start + (TOP + CELL // 2 + row * CELL) * line + (LEFT + CELL // 2 + bit * CELL) * 4 + 1
                            for row in (0, 1)) for bit in range(BITS)]

    def code(self):
        value, memory = 0, self.memory
        for bit, (plain, inverse) in enumerate(self.cells):
            a, b = memory[plain], memory[inverse]
            if abs(a - b) < 96:
                return None
            value |= (a > b) << bit
        return value

    def close(self):
        for child in reversed(self.children):
            child.terminate()
            child.wait()


def sample(source, target, seconds):
    """When each frame number first shows on either screen."""
    shown, arrived, last = {}, {}, [None, None]
    end = time.perf_counter() + seconds
    while (now := time.perf_counter()) < end:
        for index, (screen, table) in enumerate(((source, shown), (target, arrived))):
            code = screen.code()
            if code is not None and code != last[index]:
                last[index] = code
                table.setdefault(code, now)
        time.sleep(0.0003)
    return shown, arrived


def summary(shown, arrived, seconds):
    delays = sorted((arrived[c] - shown[c]) * 1000 for c in arrived if c in shown and arrived[c] >= shown[c])
    if len(delays) < seconds * 5:
        raise RuntimeError(f"só {len(delays)} quadros reconhecidos no cliente")
    moments = sorted(arrived.values())
    gaps = [b - a for a, b in zip(moments, moments[1:])]
    return dict(source_fps=round(len(shown) / seconds, 1), fps=round(len(arrived) / seconds, 1),
                p50_ms=round(statistics.median(delays), 1), p95_ms=round(delays[int(len(delays) * .95)], 1),
                max_ms=round(delays[-1], 1), freezes_100ms=sum(g > .1 for g in gaps),
                frozen_ms=round(sum(g for g in gaps if g > .1) * 1000))


class Network:
    """Delay, loss and bandwidth from the kernel, on the only path of this isolated network."""

    def __init__(self, delay, loss):
        # The bucket cuts what applications hand over in one piece, so that each datagram is lost on its own.
        for command in ("qdisc replace dev lo root handle 1: tbf rate 20mbit burst 3000 limit 2000000",
                        f"qdisc add dev lo parent 1:1 handle 10: netem delay {delay / 2}ms loss {loss}% limit 2000"):
            sp.run(["tc", *command.split()], check=True)

    def counters(self):
        shaper, line = json.loads(sp.run(["tc", "-s", "-j", "qdisc", "show", "dev", "lo"], check=True,
                                         capture_output=True).stdout)
        return dict(bytes=shaper["bytes"], packets=line["packets"], drops=line["drops"])

    def close(self):
        sp.run(["tc", "qdisc", "del", "dev", "lo", "root"], check=True)


def measure(args, source, target, network):
    time.sleep(args.warm)
    before = network.counters()
    result = summary(*sample(source, target, args.seconds), args.seconds)
    after = network.counters()
    used = {k: after[k] - before[k] for k in after}
    return dict(result, wire_kbps=round(used["bytes"] * 8 / args.seconds / 1000), discarded=used["drops"],
                datagrams=used["packets"])


def native(args, box, source, target, network, extra):
    children = []
    for name in ("h", "c"):  # a new pair each time
        shutil.rmtree(box / name, ignore_errors=True)
        (box / name).mkdir()
    # The approval is made up and its keys live only in this folder.
    shims = box / "bin"
    if not shims.exists():
        shims.mkdir()
        (shims / "secret-tool").write_text(SECRETS)
        (shims / "secret-tool").chmod(0o700)
    common = {"STREAM_SECONDS": str(int(args.seconds + args.warm + 15)), "STREAM_KBPS": str(args.kbps), "STREAM_FPS": "60",
              "STREAM_ENCODER": args.encoder, "STREAM_LINUX_CAPTURE": "x11", **extra,
              "PATH": f"{shims}{os.pathsep}{os.environ['PATH']}"}
    try:
        with open(box / "host.log", "wb") as log:
            host = sp.Popen([args.stream, "available", f"{HOST}:4343"], stdin=sp.PIPE, stdout=log, stderr=log,
                            env={**source.env, **common, "HOME": str(box / "h"), "STREAM_DEFAULT_GRANT": "desktop",
                                 "STREAM_PER_CLIENT_PERMS": "1", "STREAM_UI_VIEW": "1", "STREAM_RELIABLE": "1"})
        children.append(host)
        wait_for(lambda: b"available" in (box / "host.log").read_bytes(), 15, "computador disponível")
        time.sleep(0.5)
        with open(box / "client.log", "wb") as log:
            client = sp.Popen([args.stream, "connect", f"{HOST}:4343"], stdin=sp.PIPE, stdout=log, stderr=log,
                              env={**target.env, **common, "HOME": str(box / "c"), "STREAM_NATIVE": "1", "STREAM_TRACE": "1",
                                   # What the launcher sends: without it the session falls back to MPEG-TS.
                                   "STREAM_CLIENT_PROFILE": "1", "STREAM_CLIENT_WIDTH": str(WIDTH),
                                   "STREAM_CLIENT_HEIGHT": str(HEIGHT), "STREAM_CLIENT_FPS": "60",
                                   "STREAM_CLIENT_KBPS": str(args.kbps), "STREAM_CLIENT_CODEC": "h264",
                                   "STREAM_FULLSCREEN": "1", "STREAM_LINUX_DECODER": "software",
                                   "SDL_VIDEO_DRIVER": "x11", "SDL_RENDER_DRIVER": "software",
                                   "SDL_AUDIO_DRIVER": "dummy"})
        children.append(client)
        asked = wait_for(lambda: re.search(rb"^request \S+ (\S+)", (box / "host.log").read_bytes(), re.M), 30,
                         "pedido de acesso")
        host.stdin.write(b"desktop " + asked[1] + b"\n")
        host.stdin.flush()
        wait_for(lambda: target.code() is not None, 30, "imagem no cliente nativo")
        return measure(args, source, target, network)
    finally:
        for child in reversed(children):
            child.terminate()
            child.wait()


def web(args, box, source, target, network, _):
    children = []
    try:
        env = {**source.env, "HOME": str(box / "w")}
        with open(box / "web.log", "wb") as log:
            server = sp.Popen([args.stream, "web", "127.0.0.1:0"], env=env, stdout=sp.PIPE, stderr=log)
        children.append(server)
        url = server.stdout.readline().decode().strip()
        (box / "guest.mjs").write_text(GUEST)
        with open(box / "guest.log", "wb") as log:
            guest = sp.Popen(["node", box / "guest.mjs", url, args.chrome, source.name, target.name, str(args.kbps)],
                             env={k: v for k, v in source.env.items() if not k.startswith("STREAM_")},
                             stdin=sp.PIPE, stdout=sp.PIPE, stderr=log)
        children.append(guest)
        if guest.stdout.readline().strip() != b"ready":
            raise RuntimeError("navegador não conectou")
        # The shared screen has to show the scene, not the window of the browser that shares it.
        sp.run(["xdotool", "search", "--name", "^stream-cena$", "windowraise"], env=source.env, check=True)
        try:
            wait_for(lambda: target.code() is not None, 30, "imagem no navegador")
        except TimeoutError:
            for screen in (source, target):
                sp.run(["ffmpeg", "-loglevel", "error", "-y", "-f", "x11grab", "-video_size", f"{WIDTH}x{HEIGHT}", "-i",
                        screen.name, "-frames:v", "1", box / f"tela{screen.name[1:]}.png"])
            raise
        result = measure(args, source, target, network)
        guest.stdin.write(b"stats\n")
        guest.stdin.flush()
        return dict(result, **json.loads(guest.stdout.readline()))
    finally:
        for child in reversed(children):
            if child.poll() is None and child is not children[0]:
                try:
                    child.stdin.close()
                    child.wait(15)
                except (OSError, sp.TimeoutExpired):
                    pass
            child.terminate()
            child.wait()


ROUTES = {"nativo reparo": (native, {}), "webrtc": (web, {}),
          "nativo confiável": (native, {"STREAM_FORCE_RELIABLE": "1"})}


def isolate():
    """Runs again inside a network of its own, with one private address and no way out."""
    if os.environ.get("STREAM_LATENCY_NET") == "1":
        os.environ.pop("STREAM_LATENCY_NET")
        for command in ("link set lo mtu 1500 up", "link add lab type dummy", f"addr add {HOST}/24 dev lab",
                        "link set lab up", "route add default dev lab"):
            sp.run(["ip", *command.split()], check=True)
        return
    os.environ["STREAM_LATENCY_NET"] = "1"
    os.execvp("unshare", ["unshare", "--user", "--map-root-user", "--net", sys.executable, *sys.argv])


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--stream", required=True, type=lambda p: str(Path(p).resolve()))
    parser.add_argument("--chrome", required=True)
    parser.add_argument("--node-path", help="pasta que contém node_modules/playwright-core")
    parser.add_argument("--rtt", default="0,30,60,120")
    parser.add_argument("--loss", default="0,1,3", help="porcentagem por sentido")
    parser.add_argument("--routes", default=",".join(ROUTES))
    parser.add_argument("--seconds", type=float, default=10)
    parser.add_argument("--warm", type=float, default=6, help="segundos descartados no início")
    parser.add_argument("--repeat", type=int, default=3, help="os relógios de cada ponta mudam de fase a cada sessão")
    parser.add_argument("--patience", type=float, default=60, help="minutos a mais à espera do computador livre")
    parser.add_argument("--kbps", type=int, default=6000)
    parser.add_argument("--encoder", default="libx264")
    parser.add_argument("--resume", action="store_true", help="aproveita as medições já salvas em --out")
    parser.add_argument("--keep", action="store_true", help="mantém os registros de cada ponta")
    parser.add_argument("--out", type=Path, default=ROOT / "evidencias/transportes/tela-a-tela.json")
    args = parser.parse_args()
    isolate()
    args.out = args.out.resolve()
    box = Path(tempfile.mkdtemp(prefix="stream-latencia-"))
    (box / "w").mkdir()
    if args.node_path:
        (box / "node_modules").symlink_to(Path(args.node_path).resolve() / "node_modules")
    else:
        (box / "node_modules").symlink_to(ROOT / "web/node_modules")
    rows, screens, scene, failed = [], [], None, 0
    cores = os.cpu_count() or 1
    pool = multiprocessing.Pool(cores)
    speed = lambda: sum(pool.map(spin, range(cores), 1))
    try:
        screens = [Screen(box, 71, False), Screen(box, 72, True)]
        source, target = screens
        # Longer than one measurement, so that no number repeats inside it.
        sp.run(["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i", SCENE, "-t", str(int(args.seconds) + 30), "-c:v",
                "libx264", "-preset", "ultrafast", "-crf", "16", "-threads", "4", box / "cena.mp4"], check=True)
        scene = sp.Popen(["ffplay", "-loglevel", "error", "-noborder", "-left", "0", "-top", "0", "-window_title",
                          "stream-cena", "-loop", "0", box / "cena.mp4"], env={**source.env, "SDL_VIDEODRIVER": "x11", "SDL_RENDER_DRIVER": "software"},
                         stdin=sp.DEVNULL, stdout=sp.DEVNULL, stderr=sp.DEVNULL)
        wait_for(lambda: source.code() is not None, 15, "cena na origem")
        cells = [(turn, delay, loss, name) for turn in range(1, args.repeat + 1)
                 for delay in map(int, args.rtt.split(",")) for loss in map(float, args.loss.split(","))
                 for name in args.routes.split(",")]
        best = max(speed() for _ in range(5))
        if args.resume and args.out.exists():
            saved = json.loads(args.out.read_text(encoding="utf-8"))
            if any(saved[k] != getattr(args, k) for k in ("kbps", "encoder", "seconds")):
                raise SystemExit("o arquivo salvo usou outros ajustes")
            for row in saved["rows"]:
                cell = (row["turn"], row["rtt_ms"], row["loss_pct"], row["route"])
                if cell in cells and "error" not in row:
                    cells.remove(cell)
                    rows.append((cell, dict(row, speed=row["speed"] * saved["best_speed"])))
            best = max(best, saved["best_speed"])
            medians = save(args, rows, best)
        end = time.monotonic() + args.patience * 60 + len(cells) * (args.seconds + args.warm + 10)
        while cells:
            turn, delay, loss, name = cell = cells.pop(0)
            while (free := speed()) < QUIET * best and time.monotonic() < end:
                time.sleep(10)
            best = max(best, free)
            action, extra = ROUTES[name]
            row = dict(route=name, rtt_ms=delay, loss_pct=loss, turn=turn)
            network = Network(delay, loss)
            try:
                row.update(action(args, box, source, target, network, extra))
            except Exception as error:  # one broken cell must not lose the others
                failed += 1
                print(f"{type(error).__name__}: {error}", file=sys.stderr)
                row["error"] = type(error).__name__  # the message could carry a personal path into the report
            network.close()
            wait_for(lambda: target.code() is None, 10, "o cliente anterior fechar")
            row["speed"] = min(free, speed())
            rows.append((cell, row))
            print(json.dumps(row, ensure_ascii=False), flush=True)
            medians = save(args, rows, best)
            if not cells:
                busy = [entry for entry in rows if entry[1]["speed"] < QUIET * best]
                if busy and time.monotonic() > end:
                    failed += len(busy)
                    print(f"{len(busy)} medições com o computador ocupado", file=sys.stderr)
                elif busy:
                    rows = [entry for entry in rows if entry not in busy]
                    cells = [entry[0] for entry in busy]
        for line in medians:
            print(json.dumps(line, ensure_ascii=False))
    finally:
        pool.terminate()
        if scene:
            scene.terminate()
            scene.wait()
        for screen in screens:
            screen.close()
        if failed or args.keep:
            print(f"registros em {box}")
        else:
            shutil.rmtree(box, ignore_errors=True)
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
