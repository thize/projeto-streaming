"""Real macOS Safari WebDriver validation harness for Stream WebRTC (H02/H06).

Drives /System/Cryptexes/App/usr/bin/safaridriver against `stream web 127.0.0.1:0`.
Requires Safari > Settings > Developer > Allow Remote Automation (or `safaridriver --enable`).
Exits with code 3 and structured JSON if Remote Automation is disabled.
Never prints invite URLs, owner tokens, pairing secrets, or SDPs.
"""
import base64
import hashlib
import json
from pathlib import Path
import select
import socket
import subprocess as sp
import sys
import tempfile
import time
import urllib.error
import urllib.request


def free_port():
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


class WebDriverError(RuntimeError):
    def __init__(self, status, error, message):
        super().__init__(f"{status} {error}: {message}")
        self.status = status
        self.error = error
        self.message = message


class SafariSession:
    def __init__(self, base_url):
        self.base_url = base_url
        self.sid = None

    def _req(self, method, path, payload=None, timeout=25):
        url = self.base_url + path
        data = None if payload is None else json.dumps(payload).encode()
        headers = {"Content-Type": "application/json"} if data is not None else {}
        req = urllib.request.Request(url, data=data, headers=headers, method=method)
        try:
            with urllib.request.urlopen(req, timeout=timeout) as resp:
                return json.loads(resp.read().decode()).get("value")
        except urllib.error.HTTPError as e:
            body = e.read().decode(errors="replace")
            try:
                val = json.loads(body).get("value", {})
                raise WebDriverError(e.code, val.get("error", ""), val.get("message", body))
            except json.JSONDecodeError:
                raise WebDriverError(e.code, "http_error", body)

    def start(self):
        val = self._req(
            "POST",
            "/session",
            {"capabilities": {"alwaysMatch": {"browserName": "safari"}}},
            timeout=20,
        )
        self.sid = val["sessionId"]
        return val.get("capabilities", {})

    def quit(self):
        if self.sid:
            try:
                self._req("DELETE", f"/session/{self.sid}", timeout=10)
            except Exception:
                pass
            self.sid = None

    def goto(self, url):
        self._req("POST", f"/session/{self.sid}/url", {"url": url})

    def new_tab(self):
        val = self._req("POST", f"/session/{self.sid}/window/new", {"type": "tab"})
        return val["handle"]

    def new_window(self):
        val = self._req("POST", f"/session/{self.sid}/window/new", {"type": "window"})
        return val["handle"]

    def set_rect(self, x, y, width, height):
        try:
            self._req("POST", f"/session/{self.sid}/window/rect", {"x": x, "y": y, "width": width, "height": height})
        except Exception:
            pass

    def switch_to(self, handle):
        self._req("POST", f"/session/{self.sid}/window", {"handle": handle})

    def close_window(self):
        self._req("DELETE", f"/session/{self.sid}/window")

    def execute(self, script, *args):
        return self._req("POST", f"/session/{self.sid}/execute/sync", {"script": script, "args": list(args)})

    def execute_async(self, script, *args, timeout=25):
        self._req("POST", f"/session/{self.sid}/timeouts", {"script": timeout * 1000})
        return self._req(
            "POST",
            f"/session/{self.sid}/execute/async",
            {"script": script, "args": list(args)},
            timeout=timeout + 5,
        )

    def find_css(self, selector):
        res = self._req("POST", f"/session/{self.sid}/element", {"using": "css selector", "value": selector})
        return res["element-6066-11e4-a52e-4f735466cecf"]

    def click(self, selector):
        el = self.find_css(selector)
        self._req("POST", f"/session/{self.sid}/element/{el}/click", {})

    def click_text(self, text):
        el = self._req(
            "POST",
            f"/session/{self.sid}/element",
            {"using": "xpath", "value": f"//button[normalize-space(.)='{text}']"},
        )["element-6066-11e4-a52e-4f735466cecf"]
        self._req("POST", f"/session/{self.sid}/element/{el}/click", {})

    def send_keys(self, selector, value):
        el = self.find_css(selector)
        self._req("POST", f"/session/{self.sid}/element/{el}/value", {"text": value, "value": list(value)})

    def clear_and_type(self, selector, value):
        el = self.find_css(selector)
        self._req("POST", f"/session/{self.sid}/element/{el}/clear", {})
        self._req("POST", f"/session/{self.sid}/element/{el}/value", {"text": value, "value": list(value)})

    def actions(self, list_of_sources):
        self._req("POST", f"/session/{self.sid}/actions", {"actions": list_of_sources})

    def wait_for(self, js_expr, arg=None, timeout=20.0, label="condition"):
        deadline = time.monotonic() + timeout
        last = None
        while time.monotonic() < deadline:
            try:
                res = self.execute(f"return ({js_expr});", arg)
                if res:
                    return res
                last = res
            except WebDriverError as e:
                last = str(e)
            time.sleep(0.2)
        raise AssertionError(f"Timeout waiting for {label}: last={last!r}")


def safari_version():
    try:
        return sp.check_output(
            ["defaults", "read", "/Applications/Safari.app/Contents/Info", "CFBundleShortVersionString"],
            text=True,
        ).strip()
    except Exception:
        return "unknown"


def main():
    root = Path(__file__).resolve().parents[1]
    exe = root / "target/Stream.app/Contents/MacOS/stream"
    if not exe.is_file():
        raise SystemExit(f"Missing {exe}")

    ver = safari_version()
    port = free_port()
    driver = sp.Popen(
        ["/System/Cryptexes/App/usr/bin/safaridriver", "-p", str(port)],
        stdout=sp.PIPE,
        stderr=sp.PIPE,
        text=True,
    )
    server = None
    session = SafariSession(f"http://127.0.0.1:{port}")
    report = {
        "engine": "safari-real",
        "safari_version": ver,
        "status": "failed",
        "steps": [],
        "errors": [],
    }

    def passed(step):
        report["steps"].append(step)

    try:
        time.sleep(0.8)
        try:
            caps = session.start()
            report["capabilities"] = {
                "browserName": caps.get("browserName"),
                "browserVersion": caps.get("browserVersion"),
                "platformName": caps.get("platformName"),
            }
            sp.run(["open", "-a", "Safari"], check=False)
            session.set_rect(40, 60, 600, 760)
        except WebDriverError as e:
            if "Allow remote automation" in e.message or "Allow Remote Automation" in e.message:
                report["status"] = "blocked_safari_remote_automation"
                report["instruction"] = (
                    "Ative Safari > Ajustes > Desenvolvedor > Permitir Automação Remota "
                    "(ou execute `safaridriver --enable` no terminal)."
                )
                print(json.dumps(report, ensure_ascii=False, indent=2))
                return 3
            raise

        server = sp.Popen([str(exe), "web", "127.0.0.1:0"], stdout=sp.PIPE, stderr=sp.PIPE, text=True)
        assert select.select([server.stdout], [], [], 10)[0], "stream web did not emit URL"
        owner_url = server.stdout.readline().strip()

        def instrument_rtc():
            session.execute(
                """
                if (!window.__rtcInstrumented && window.RTCPeerConnection) {
                  window.__rtcInstrumented = true;
                  window.rtc = [];
                  const Native = window.RTCPeerConnection;
                  window.RTCPeerConnection = class extends Native {
                    constructor(cfg) { super(cfg); window.rtc.push(this); }
                  };
                }
                """
            )

        host_handle = session._req("GET", f"/session/{session.sid}/window")
        session.goto(owner_url)
        session.wait_for("!location.hash", timeout=10, label="hash cleared")
        instrument_rtc()

        # 1. Unauthenticated API rejected
        unauth = session.execute_async(
            """
            const done = arguments[arguments.length - 1];
            fetch('/api', {method:'POST', headers:{'Content-Type':'application/json'}, body:'{"op":"list"}'})
              .then(r => done(r.status)).catch(e => done(-1));
            """
        )
        assert unauth == 401, f"Expected 401, got {unauth}"
        passed("unauthenticated request rejected")

        # 2. Capabilities + demo + QR
        caps_js = session.execute(
            """
            return {
              rtc: !!window.RTCPeerConnection,
              canvas: typeof HTMLCanvasElement.prototype.captureStream === 'function',
              share: !!(navigator.mediaDevices && navigator.mediaDevices.getDisplayMedia),
              crypto: !!(crypto && crypto.subtle)
            };
            """
        )
        report["web_capabilities"] = caps_js
        assert caps_js["rtc"] and caps_js["canvas"], f"Missing WebRTC/canvas: {caps_js}"

        session.click("#demo")
        session.wait_for("!document.querySelector('#invite').disabled", timeout=10, label="invite button enabled")
        session.click("#invite")
        invite_url = session.wait_for(
            """
            (() => {
              const u = document.querySelector('#url');
              const q = document.querySelector('#qr');
              return (u && u.value && q && q.naturalWidth > 0) ? u.value : false;
            })()
            """,
            timeout=15,
            label="QR and invite rendered",
        )
        passed("temporary link and QR rendered")

        # 3. Guest window connection & tracks (separate side-by-side window so Safari does not throttle the host tab)
        guest_handle = session.new_window()
        session.switch_to(guest_handle)
        session.set_rect(660, 60, 600, 760)
        sp.run(["open", "-a", "Safari"], check=False)
        session.goto(invite_url)
        session.wait_for("!location.hash", timeout=10, label="guest hash cleared")
        instrument_rtc()
        try:
            session.wait_for(
                """
                (() => {
                  const v = document.querySelector('#screen');
                  const s = document.querySelector('#status');
                  return v && v.videoWidth > 0 && s && s.textContent === 'Conectado';
                })()
                """,
                timeout=25,
                label="guest video connected",
            )
        except AssertionError:
            g_dbg = session.execute("const v=document.querySelector('#screen'); return {s:document.querySelector('#status')?.textContent, m:document.querySelector('#message')?.textContent, h:document.hidden, vw:v?.videoWidth};")
            session.switch_to(host_handle)
            h_dbg = session.execute("return {s:document.querySelector('#status')?.textContent, h:document.hidden, rtc:(window.rtc||[]).map(p=>[p.connectionState,p.iceConnectionState,p.signalingState,p.iceGatheringState])};")
            raise AssertionError(f"guest video not connected: guest={g_dbg} host={h_dbg}")
        autoplay_state = session.execute(
            """
            const v = document.querySelector('#screen');
            const r = document.querySelector('#resume');
            return {
              paused: v.paused,
              hidden: document.hidden,
              msg: document.querySelector('#message')?.textContent || '',
              resumeVisible: !!(r && !r.hidden),
            };
            """
        )
        report["autoplay_initial"] = autoplay_state
        if autoplay_state.get("resumeVisible"):
            session.click("#resume")
        elif autoplay_state.get("paused"):
            session.execute("document.querySelector('#screen').play().catch(()=>{});")
            try:
                session.click("#screen")
            except Exception:
                pass
        try:
            session.wait_for(
                """
                (() => {
                  const v = document.querySelector('#screen');
                  return v && v.videoWidth > 0 && v.currentTime > 0.35 && !v.paused;
                })()
                """,
                timeout=15,
                label="guest video playing",
            )
        except AssertionError:
            g_after = session.execute("const v=document.querySelector('#screen'); return {vw:v?.videoWidth, ct:v?.currentTime, paused:v?.paused, hidden:v?.hidden, docHidden:document.hidden, rs:v?.readyState, resumeHidden:document.querySelector('#resume')?.hidden, msg:document.querySelector('#message')?.textContent};")
            raise AssertionError(f"guest video not playing after gesture: {g_after}")
        tracks = session.execute(
            "return document.querySelector('#screen').srcObject.getTracks().map(t => t.kind).sort();"
        )
        assert tracks == ["audio", "video"], f"Unexpected tracks: {tracks}"
        report["tracks"] = tracks
        passed("video playback and audio track")

        # 4. Replay rejected (separate window so guest tab is not hidden before step 10)
        replay_handle = session.new_window()
        session.switch_to(replay_handle)
        session.goto(invite_url)
        session.wait_for(
            "document.querySelector('#status') && document.querySelector('#status').textContent === 'Indisponível'",
            timeout=10,
            label="replay rejected",
        )
        session.close_window()
        session.switch_to(guest_handle)
        passed("replay rejected")

        # 5. Audio unmute on explicit user click
        session.wait_for("!document.hidden", timeout=5, label="guest visible before unmute")
        session.click("#sound")
        session.wait_for(
            "document.querySelector('#sound') && document.querySelector('#sound').textContent === 'Silenciar'",
            timeout=5,
            label="audio unmuted label updated",
        )
        audio_state = session.execute(
            """
            const v = document.querySelector('#screen');
            return { muted: v.muted, paused: v.paused, label: document.querySelector('#sound').textContent };
            """
        )
        assert audio_state["muted"] is False and audio_state["paused"] is False, audio_state
        assert audio_state["label"] == "Silenciar", audio_state
        report["audio_autoplay"] = audio_state
        passed("audio unmuted on user gesture")

        # 6. Keyboard control
        session.switch_to(host_handle)
        session.click_text("Dar controle")
        before_cursor = session.execute("return document.querySelector('#scene').dataset.cursor || '';")
        session.switch_to(guest_handle)
        session.wait_for(
            "document.querySelector('#rights') && document.querySelector('#rights').textContent === 'Controle ativo'",
            timeout=10,
            label="control active",
        )
        session.click("#screen")
        session.actions(
            [{"type": "key", "id": "kb", "actions": [{"type": "keyDown", "value": "\uE013"}, {"type": "keyUp", "value": "\uE013"}]}]
        )
        session.switch_to(host_handle)
        after_kb_cursor = session.wait_for(
            "(arguments[0] !== (document.querySelector('#scene').dataset.cursor || '')) ? document.querySelector('#scene').dataset.cursor : false",
            before_cursor,
            timeout=10,
            label="keyboard cursor moved",
        )
        passed("keyboard control of demo")

        # 7. Pointer / touch gesture
        session.switch_to(guest_handle)
        rect = session.execute(
            "const r = document.querySelector('#screen').getBoundingClientRect(); return {x: Math.round(r.left + r.width*0.3), y: Math.round(r.top + r.height*0.3), dx: Math.round(r.width*0.25), dy: Math.round(r.height*0.2)};"
        )
        session.actions(
            [
                {
                    "type": "pointer",
                    "id": "ptr",
                    "parameters": {"pointerType": "mouse"},
                    "actions": [
                        {"type": "pointerMove", "duration": 0, "x": rect["x"], "y": rect["y"]},
                        {"type": "pointerDown", "button": 0},
                        {"type": "pointerMove", "duration": 120, "x": rect["x"] + rect["dx"], "y": rect["y"] + rect["dy"]},
                        {"type": "pointerUp", "button": 0},
                    ],
                }
            ]
        )
        session.switch_to(host_handle)
        session.wait_for(
            "(arguments[0] !== (document.querySelector('#scene').dataset.cursor || '')) ? document.querySelector('#scene').dataset.cursor : false",
            after_kb_cursor,
            timeout=10,
            label="pointer gesture cursor moved",
        )
        passed("pointer gesture control of demo")

        # 8. Fullscreen toggle
        session.switch_to(guest_handle)
        fs_ok = False
        try:
            session.click("#full")
            fs_active = session.wait_for(
                "!!(document.fullscreenElement || document.webkitFullscreenElement)",
                timeout=6,
                label="fullscreen entered",
            )
            fs_ok = bool(fs_active)
            session.execute(
                "if (document.exitFullscreen) { document.exitFullscreen(); } else if (document.webkitExitFullscreen) { document.webkitExitFullscreen(); }"
            )
            session.wait_for(
                "!(document.fullscreenElement || document.webkitFullscreenElement)",
                timeout=6,
                label="fullscreen exited",
            )
            passed("fullscreen enter and exit")
        except (AssertionError, WebDriverError) as e:
            report["errors"].append(f"fullscreen: {e}")

        # 9. Text & file SHA-256 transfer + clipboard + revocation
        session.switch_to(host_handle)
        session.click_text("Autorizar envio")
        session.switch_to(guest_handle)
        session.wait_for("!document.querySelector('#exchange').hidden", timeout=8, label="exchange shown")
        session.clear_and_type("#text", "Exemplo <b>sem HTML</b>")
        session.click("#send")
        session.switch_to(host_handle)
        session.wait_for(
            "document.querySelector('#incoming').textContent === 'Exemplo <b>sem HTML</b>' && !document.querySelector('#incoming b')",
            timeout=10,
            label="text delivered safely",
        )
        passed("text exchange without HTML injection")

        payload_size = 3145729
        expected_sha = hashlib.sha256(bytes([129]) * payload_size).hexdigest()
        session.switch_to(guest_handle)
        # Safari 27 safaridriver send_keys to <input type=file> lacks a WebContent sandbox read extension;
        # DataTransfer attaches the exact same 3 MiB File object to #file for real DataChannel + SHA-256 transfer.
        attached = session.execute(
            """
            const size = arguments[0];
            const dt = new DataTransfer();
            dt.items.add(new File([new Uint8Array(size).fill(129)], 'test.bin', {type: 'application/octet-stream'}));
            const inp = document.querySelector('#file');
            inp.files = dt.files;
            return inp.files.length === 1 ? inp.files[0].size : -1;
            """,
            payload_size,
        )
        assert attached == payload_size, f"file input did not attach file in Safari: {attached}"
        session.click("#upload")
        session.switch_to(host_handle)
        try:
            session.wait_for(
                "document.querySelector('#receiveStatus').textContent === 'Arquivo verificado. Pronto para salvar.'",
                timeout=45,
                label="file verified at host",
            )
        except AssertionError:
            h_st = session.execute("return {rx: document.querySelector('#receiveStatus')?.textContent, rxP: document.querySelector('#receiveProgress')?.value, msg: document.querySelector('#message')?.textContent};")
            session.switch_to(guest_handle)
            g_st = session.execute("return {tx: document.querySelector('#sendStatus')?.textContent, txP: document.querySelector('#sendProgress')?.value, msg: document.querySelector('#message')?.textContent};")
            raise AssertionError(f"file transfer stalled: host={h_st} guest={g_st}")
        href = session.execute("return document.querySelector('#download').getAttribute('href') || '';")
        assert href.startswith("blob:"), f"Unexpected download href: {href[:40]}"
        downloaded_sha = session.execute_async(
            """
            const href = arguments[0];
            const done = arguments[arguments.length - 1];
            fetch(href).then(r => r.arrayBuffer()).then(buf => crypto.subtle.digest('SHA-256', buf))
              .then(d => done(Array.from(new Uint8Array(d)).map(b => b.toString(16).padStart(2,'0')).join('')))
              .catch(e => done('ERR:' + e));
            """,
            href,
        )
        assert downloaded_sha == expected_sha, f"SHA mismatch {downloaded_sha} != {expected_sha}"
        passed("3 MiB file SHA-256 verified")

        # Revoke sharing clears both tabs
        session.click_text("Bloquear envio")
        session.wait_for("document.querySelector('#exchange').hidden", timeout=8, label="host exchange hidden")
        session.switch_to(guest_handle)
        session.wait_for("document.querySelector('#exchange').hidden", timeout=8, label="guest exchange hidden")
        passed("revocation clears exchange on both peers")

        # 10. Real tab-switch hidden pause (open a real tab in guest window so guest becomes hidden while host stays live)
        session.switch_to(guest_handle)
        cover_tab = session.new_tab()
        session.switch_to(cover_tab)
        time.sleep(0.5)
        session.close_window()
        session.switch_to(guest_handle)
        # Allow a moment for visibilitychange from real tab switch
        paused_state = session.wait_for(
            """
            (() => {
              const v = document.querySelector('#screen');
              return (v.paused && v.muted && v.hidden) ? {paused:v.paused, muted:v.muted, hidden:v.hidden} : false;
            })()
            """,
            timeout=8,
            label="real tab switch paused guest video",
        )
        session.click("#resume")
        session.wait_for(
            "(() => { const v = document.querySelector('#screen'); return !v.paused && v.muted && !v.hidden; })()",
            timeout=8,
            label="guest resumed video",
        )
        passed("real tab switch pauses and mutes guest until resume")

        # 11. WebRTC stats (no SDP, IPs, URLs, or credentials)
        stats_js = """
            const done = arguments[arguments.length - 1];
            if (!window.rtc || !window.rtc.length) { done([]); return; }
            window.rtc[0].getStats().then(r => {
              const out = [];
              r.forEach(item => {
                if (item.type === 'inbound-rtp' || item.type === 'outbound-rtp') {
                  const codec = r.get(item.codecId);
                  out.push({
                    type: item.type,
                    kind: item.kind,
                    codec: codec ? codec.mimeType : null,
                    packets: item.packetsReceived ?? item.packetsSent ?? null,
                    lost: item.packetsLost ?? null,
                    frames: item.framesDecoded ?? item.framesEncoded ?? null,
                    dropped: item.framesDropped ?? null,
                    jitterMs: item.jitter ? Math.round(item.jitter * 100000) / 100 : null
                  });
                }
              });
              done(out);
            }).catch(e => done([]));
            """
        stats = session.execute_async(stats_js)
        if not stats:
            session.switch_to(host_handle)
            stats = session.execute_async(stats_js)
        report["media"] = stats
        report["fullscreen_ok"] = fs_ok
        report["status"] = "passed" if not report["errors"] else "partial"
        print(json.dumps(report, ensure_ascii=False, indent=2))
        return 0 if report["status"] == "passed" else 1
    except Exception as exc:
        report["errors"].append(str(exc))
        print(json.dumps(report, ensure_ascii=False, indent=2))
        return 1
    finally:
        session.quit()
        if server is not None and server.poll() is None:
            server.terminate()
            try:
                server.wait(timeout=5)
            except sp.TimeoutExpired:
                server.kill()
                server.wait()
        if driver.poll() is None:
            driver.terminate()
            try:
                driver.wait(timeout=5)
            except sp.TimeoutExpired:
                driver.kill()
                driver.wait()


if __name__ == "__main__":
    sys.exit(main())
