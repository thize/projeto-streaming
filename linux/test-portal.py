#!/usr/bin/env python3
"""Checks the Linux host against the real xdg-desktop-portal, with a stand-in for the desktop's side.

GNOME and KDE show a dialog that a test cannot answer. This program takes the place of that part: it
answers yes, shares a test picture and writes down the input it receives. The rest is the real portal.

Needs xdg-desktop-portal, pipewire, wireplumber, gstreamer1.0-tools, gstreamer1.0-pipewire,
gstreamer1.0-plugins-base, python3-gi, gnome-keyring, libsecret-tools, xvfb and xdotool. Nothing of the
current session is touched.

    python3 linux/test-portal.py path/to/stream
"""
import argparse
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path

NAME = "org.freedesktop.impl.portal.desktop.streamtest"
WIDTH, HEIGHT = 1280, 720
PASSWORD = b"senha-do-teste"
INTERFACES = """
<node>
  <interface name="org.freedesktop.impl.portal.ScreenCast">
    <method name="CreateSession"><arg type="o" direction="in"/><arg type="o" direction="in"/><arg type="s" direction="in"/><arg type="a{sv}" direction="in"/><arg type="u" direction="out"/><arg type="a{sv}" direction="out"/></method>
    <method name="SelectSources"><arg type="o" direction="in"/><arg type="o" direction="in"/><arg type="s" direction="in"/><arg type="a{sv}" direction="in"/><arg type="u" direction="out"/><arg type="a{sv}" direction="out"/></method>
    <method name="Start"><arg type="o" direction="in"/><arg type="o" direction="in"/><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="a{sv}" direction="in"/><arg type="u" direction="out"/><arg type="a{sv}" direction="out"/></method>
    <property name="AvailableSourceTypes" type="u" access="read"/>
    <property name="AvailableCursorModes" type="u" access="read"/>
    <property name="version" type="u" access="read"/>
  </interface>
  <interface name="org.freedesktop.impl.portal.RemoteDesktop">
    <method name="CreateSession"><arg type="o" direction="in"/><arg type="o" direction="in"/><arg type="s" direction="in"/><arg type="a{sv}" direction="in"/><arg type="u" direction="out"/><arg type="a{sv}" direction="out"/></method>
    <method name="SelectDevices"><arg type="o" direction="in"/><arg type="o" direction="in"/><arg type="s" direction="in"/><arg type="a{sv}" direction="in"/><arg type="u" direction="out"/><arg type="a{sv}" direction="out"/></method>
    <method name="Start"><arg type="o" direction="in"/><arg type="o" direction="in"/><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="a{sv}" direction="in"/><arg type="u" direction="out"/><arg type="a{sv}" direction="out"/></method>
    <method name="NotifyPointerMotion"><arg type="o" direction="in"/><arg type="a{sv}" direction="in"/><arg type="d" direction="in"/><arg type="d" direction="in"/></method>
    <method name="NotifyPointerMotionAbsolute"><arg type="o" direction="in"/><arg type="a{sv}" direction="in"/><arg type="u" direction="in"/><arg type="d" direction="in"/><arg type="d" direction="in"/></method>
    <method name="NotifyPointerButton"><arg type="o" direction="in"/><arg type="a{sv}" direction="in"/><arg type="i" direction="in"/><arg type="u" direction="in"/></method>
    <method name="NotifyPointerAxis"><arg type="o" direction="in"/><arg type="a{sv}" direction="in"/><arg type="d" direction="in"/><arg type="d" direction="in"/></method>
    <method name="NotifyPointerAxisDiscrete"><arg type="o" direction="in"/><arg type="a{sv}" direction="in"/><arg type="u" direction="in"/><arg type="i" direction="in"/></method>
    <method name="NotifyKeyboardKeycode"><arg type="o" direction="in"/><arg type="a{sv}" direction="in"/><arg type="i" direction="in"/><arg type="u" direction="in"/></method>
    <method name="NotifyKeyboardKeysym"><arg type="o" direction="in"/><arg type="a{sv}" direction="in"/><arg type="i" direction="in"/><arg type="u" direction="in"/></method>
    <property name="AvailableDeviceTypes" type="u" access="read"/>
    <property name="version" type="u" access="read"/>
  </interface>
  <interface name="org.freedesktop.impl.portal.Session">
    <method name="Close"/>
    <signal name="Closed"/>
    <property name="version" type="u" access="read"/>
  </interface>
</node>
"""


def backend(log: Path, refuse: bool, node: int) -> None:
    """The desktop's side of the portal."""
    from gi.repository import Gio, GLib

    info = Gio.DBusNodeInfo.new_for_xml(INTERFACES)
    out = log.open("a", buffering=1)

    def note(**event):
        out.write(json.dumps(event) + "\n")

    def get(_connection, _sender, _path, _interface, name):
        return GLib.Variant("u", {"AvailableSourceTypes": 3, "AvailableCursorModes": 7,
                                  "AvailableDeviceTypes": 3}.get(name, 1 if name == "version" and
                                                                 _interface.endswith("Session") else 5 if
                                                                 _interface.endswith("ScreenCast") else 2))

    def call(connection, _sender, _path, interface, method, parameters, invocation):
        args = parameters.unpack()
        kind = interface.rsplit(".", 1)[1]
        if method.startswith("Notify"):
            note(call=method, args=args[2:])
            invocation.return_value(None)
            return
        if method == "Close":
            note(call="Close")
            invocation.return_value(None)
            return
        results = {}
        if method == "CreateSession":
            connection.register_object(args[1], info.lookup_interface("org.freedesktop.impl.portal.Session"),
                                       call, get, None)
        elif method in ("SelectSources", "SelectDevices"):
            options = args[3]
            note(call=method, kind=kind, options={k: v for k, v in options.items()
                                                  if isinstance(v, (int, str, bool))},
                 restored="restore_data" in options)
        elif method == "Start":
            size = GLib.Variant("(ii)", (WIDTH, HEIGHT))
            results["streams"] = GLib.Variant("a(ua{sv})", [(node, {
                "size": size, "position": GLib.Variant("(ii)", (0, 0)), "source_type": GLib.Variant("u", 1)})])
            if kind == "RemoteDesktop":
                results["devices"] = GLib.Variant("u", 0 if refuse else 3)
            results["persist_mode"] = GLib.Variant("u", 2)
            results["restore_data"] = GLib.Variant("(suv)", ("streamtest", 1, GLib.Variant("s", "tela")))
            note(call="Start", kind=kind)
        invocation.return_value(GLib.Variant("(ua{sv})", (0, results)))

    def ready(connection, _name):
        for name in ("ScreenCast", "RemoteDesktop"):
            connection.register_object("/org/freedesktop/portal/desktop",
                                       info.lookup_interface(f"org.freedesktop.impl.portal.{name}"),
                                       call, get, None)

    Gio.bus_own_name(Gio.BusType.SESSION, NAME, Gio.BusNameOwnerFlags.NONE, ready, None, None)
    GLib.MainLoop().run()


class Lab:
    def __init__(self, stream: Path):
        self.root = Path(tempfile.mkdtemp(prefix="stream-portal-"))
        self.stream = stream
        self.children = []
        self.case = []
        runtime = self.root / "run"
        runtime.mkdir(mode=0o700)
        data = self.root / "data/xdg-desktop-portal/portals"
        data.mkdir(parents=True)
        (data / "streamtest.portal").write_text(
            f"[portal]\nDBusName={NAME}\nInterfaces=org.freedesktop.impl.portal.ScreenCast;"
            "org.freedesktop.impl.portal.RemoteDesktop\nUseIn=streamtest\n")
        config = self.root / "config/xdg-desktop-portal"
        config.mkdir(parents=True)
        (config / "portals.conf").write_text("[preferred]\ndefault=streamtest\n")
        self.env = {k: v for k, v in os.environ.items() if not k.startswith(("STREAM_", "XDG_", "WAYLAND"))}
        self.env |= {
            "HOME": str(self.root), "XDG_RUNTIME_DIR": str(runtime), "XDG_CONFIG_HOME": str(self.root / "config"),
            "XDG_DATA_HOME": str(self.root / "home-data"), "XDG_STATE_HOME": str(self.root / "state"),
            "XDG_DATA_DIRS": f"{self.root / 'data'}:/usr/local/share:/usr/share",
            "XDG_DESKTOP_PORTAL_DIR": str(data), "XDG_CURRENT_DESKTOP": "streamtest",
            "PULSE_SERVER": f"unix:{runtime}/none",
        }
        # The host sees a Wayland session, and the client has an X screen of its own.
        self.wayland = self.env | {"XDG_SESSION_TYPE": "wayland"}
        self.wayland.pop("DISPLAY", None)

    def log(self, name: str) -> Path:
        return self.root / f"{name}.log"

    def start(self, name: str, command: list, env=None, stdin=None) -> subprocess.Popen:
        child = subprocess.Popen([str(c) for c in command], env=env or self.env, stdin=stdin,
                                 stdout=self.log(name).open("a"), stderr=subprocess.STDOUT,
                                 start_new_session=True)
        self.children.append(child)
        return child

    def wait(self, name: str, pattern: str, seconds: float = 20) -> re.Match:
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            text = self.log(name).read_text(errors="replace") if self.log(name).exists() else ""
            if found := re.search(pattern, text, re.M):
                return found
            time.sleep(0.1)
        raise AssertionError(f"{name}: não apareceu {pattern!r}\n" + text[-3000:])

    def stop(self, child: subprocess.Popen) -> None:
        if child.poll() is None:
            os.killpg(child.pid, signal.SIGTERM)
            try:
                child.wait(5)
            except subprocess.TimeoutExpired:
                os.killpg(child.pid, signal.SIGKILL)
                child.wait()
        self.children.remove(child)

    def close(self) -> None:
        for child in reversed(self.children[:]):
            self.stop(child)

    def services(self) -> None:
        bus = self.root / "run/bus"
        self.env["DBUS_SESSION_BUS_ADDRESS"] = self.wayland["DBUS_SESSION_BUS_ADDRESS"] = f"unix:path={bus}"
        self.start("bus", ["dbus-daemon", "--session", "--nofork", f"--address=unix:path={bus}"])
        self.until(bus.exists)
        self.start("pipewire", ["pipewire"])
        self.until((self.root / "run/pipewire-0").exists)
        self.start("wireplumber", ["wireplumber"])
        # The password and the pairing go to the Secret Service, here one with a throwaway keyring.
        keyring = self.start("keyring", ["gnome-keyring-daemon", "--foreground", "--unlock",
                                         "--components=secrets"], stdin=subprocess.PIPE)
        keyring.stdin.write(PASSWORD)
        keyring.stdin.close()
        self.until(lambda: self.owned("org.freedesktop.secrets"))
        (self.root / "client").mkdir()
        subprocess.run([self.stream, "host-password", "set"], env=self.env, input=PASSWORD + b"\n", check=True,
                       capture_output=True)

    @staticmethod
    def until(ready, seconds: float = 15) -> None:
        end = time.monotonic() + seconds
        while not ready():
            if time.monotonic() > end:
                raise AssertionError("o serviço não subiu a tempo")
            time.sleep(0.1)

    def picture(self) -> int:
        self.start("picture", ["gst-launch-1.0", "-q", "videotestsrc", "is-live=true", "pattern=ball", "!",
                               f"video/x-raw,format=BGRx,width={WIDTH},height={HEIGHT},framerate=60/1", "!",
                               "pipewiresink", "mode=provide",
                               "stream-properties=props,node.name=streamtest,media.class=Video/Source"])
        node = []

        def find():
            dump = subprocess.run(["pw-dump"], env=self.env, capture_output=True, text=True).stdout or "[]"
            node[:] = [o["id"] for o in json.loads(dump)
                       if (o.get("info") or {}).get("props", {}).get("node.name") == "streamtest"]
            return node

        self.until(find)
        return node[0]

    def desktop(self, refuse: bool = False) -> None:
        """The portal, its desktop side and the shared picture, started again for each case."""
        for child in self.case:
            self.stop(child)
        before = len(self.children)
        node = self.picture()
        self.log("backend").unlink(missing_ok=True)
        self.start("backend-out", [sys.executable, __file__, "--backend", self.log("backend"),
                                   "--node", node, *(["--refuse"] if refuse else [])])
        self.until(lambda: self.owned(NAME))
        portal = next(p for p in ("/usr/libexec/xdg-desktop-portal", "/usr/lib/xdg-desktop-portal")
                      if Path(p).is_file())
        self.start("portal", [portal, "-r", "-v"])
        self.until(lambda: self.owned("org.freedesktop.portal.Desktop"))
        self.case = self.children[before:]

    def owned(self, name: str) -> bool:
        reply = subprocess.run(["dbus-send", "--session", "--print-reply", "--dest=org.freedesktop.DBus", "/",
                                "org.freedesktop.DBus.NameHasOwner", f"string:{name}"],
                               env=self.env, capture_output=True, text=True).stdout
        return "true" in reply

    def events(self) -> list:
        log = self.log("backend")
        return [json.loads(line) for line in log.read_text().splitlines()] if log.exists() else []


def session(lab: Lab, name: str, extra: dict, drive=None) -> str:
    """One host with a password and one client with a window. Returns what the host said."""
    address = "127.0.0.1:4343"
    host = lab.start(f"{name}-host", [lab.stream, "available", address],
                     lab.wayland | {"STREAM_SECONDS": "600", "STREAM_LOOPBACK": "1", "STREAM_RELIABLE": "1",
                                    "STREAM_DEFAULT_GRANT": "desktop", "STREAM_PER_CLIENT_PERMS": "1",
                                    "STREAM_UI_VIEW": "1"} | extra, stdin=subprocess.PIPE)
    time.sleep(2)
    client = lab.start(f"{name}-client", [lab.stream, "connect-password", address],
                       lab.env | {"HOME": str(lab.root / "client"), "DISPLAY": ":87", "SDL_VIDEO_DRIVER": "x11",
                                  "STREAM_NATIVE": "1", "STREAM_SESSION_MODE": "desktop",
                                  "STREAM_LINUX_DECODER": "software"}, stdin=subprocess.PIPE)
    client.stdin.write(PASSWORD + b"\n")
    client.stdin.flush()
    try:
        lab.wait(f"{name}-client", r"first_frame_rendered=1", 30)
        if drive:
            drive()
    finally:
        lab.stop(client)
        lab.stop(host)
    return lab.log(f"{name}-host").read_text(errors="replace")


def revoked(lab: Lab) -> bool:
    """Whether taking the access back ends the share while the program that shared goes on."""
    address = "127.0.0.1:4343"
    agent = lab.start("agent", [lab.stream, "agent", address], lab.wayland | {"STREAM_SECONDS": "600"},
                      stdin=subprocess.PIPE)
    agent.stdin.write(b"share portal\n")
    agent.stdin.flush()
    invite = lab.wait("agent", r"uso único:\n(\S+)")[1]
    client = lab.start("agent-client", [lab.stream, "play", address],
                       lab.env | {"HOME": str(lab.root / "client"), "DISPLAY": ":87", "SDL_VIDEO_DRIVER": "x11",
                                  "STREAM_NATIVE": "1", "STREAM_LINUX_DECODER": "software"}, stdin=subprocess.PIPE)
    client.stdin.write(invite.encode() + b"\n")
    client.stdin.flush()
    try:
        lab.wait("agent-client", r"first_frame_rendered=1", 30)
        agent.stdin.write(b"revoke\n")
        agent.stdin.flush()
        lab.wait("agent", r"^revoked")
        lab.until(lambda: any(e["call"] == "Close" for e in lab.events()))
        return agent.poll() is None
    finally:
        lab.stop(client)
        lab.stop(agent)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("stream", nargs="?", type=Path)
    parser.add_argument("--backend", type=Path, help=argparse.SUPPRESS)
    parser.add_argument("--node", type=int, help=argparse.SUPPRESS)
    parser.add_argument("--refuse", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("--keep", action="store_true", help="mantém a pasta com os registros")
    args = parser.parse_args()
    if args.backend:
        backend(args.backend, args.refuse, args.node)
        return 0
    if not args.stream:
        parser.error("informe o caminho do stream")
    lab = Lab(args.stream.resolve())
    failures = 0

    def check(condition, name):
        nonlocal failures
        print(("ok: " if condition else "FALHA: ") + name, flush=True)
        failures += not condition

    def xdo(*command):
        subprocess.run(["xdotool", *map(str, command)], env=lab.env | {"DISPLAY": ":87"}, check=True,
                       capture_output=True)

    def drive():
        window = subprocess.run(["xdotool", "search", "--onlyvisible", "--class", "stream"],
                                env=lab.env | {"DISPLAY": ":87"}, capture_output=True, text=True).stdout.split()[-1]
        xdo("windowfocus", window)
        time.sleep(0.5)
        xdo("mousemove", "--window", window, 200, 200)
        time.sleep(0.2)
        xdo("click", 1)
        xdo("key", "a")
        for _ in range(5):
            xdo("click", 5)
            time.sleep(0.2)
        lab.until(lambda: any("Axis" in e["call"] for e in lab.events()))

    try:
        lab.services()
        lab.start("screen", ["Xvfb", ":87", "-screen", "0", "1280x800x24", "-nolisten", "tcp"])
        lab.until(Path("/tmp/.X11-unix/X87").exists)

        lab.desktop()
        said = session(lab, "first", {}, drive)
        # The portal tells its side once it notices that the host is gone.
        lab.until(lambda: any(e["call"] == "Close" for e in lab.events()))
        events = lab.events()
        check("linux_portal=open control=1" in said and "linux_input=portal" in said, "o controle vem pelo portal")
        moves = [e["args"] for e in events if e["call"] == "NotifyPointerMotionAbsolute"]
        check(moves and all(0 <= m[1] < WIDTH and 0 <= m[2] < HEIGHT for m in moves), "ponteiro dentro da tela")
        check([e["args"] for e in events if e["call"] == "NotifyPointerButton"][:2] == [[0x110, 1], [0x110, 0]],
              "clique esquerdo desce e sobe")
        check([e["args"] for e in events if e["call"] == "NotifyKeyboardKeycode"][:2] == [[30, 1], [30, 0]],
              "tecla A desce e sobe")
        wheel = [(e["call"], e["args"]) for e in events if "Axis" in e["call"]]
        check(("NotifyPointerAxisDiscrete", [0, 1]) in wheel, f"a roda desce um passo {wheel or ''}".rstrip())
        check(events[-1]["call"] == "Close", "a sessão do portal fecha com o host")
        saved = lab.root / "stream/portal"
        check(saved.is_file() and saved.stat().st_mode & 0o77 == 0, "a escolha fica salva só para este usuário")

        lab.desktop()
        session(lab, "again", {})
        check(any(e.get("restored") for e in lab.events()), "a segunda vez usa a escolha salva")

        lab.desktop()
        session(lab, "ask", {"STREAM_DISPLAY_KEY": "portal"})
        check(not any(e.get("restored") for e in lab.events()) and not saved.exists(),
              "perguntar a cada início esquece a escolha")

        lab.desktop(refuse=True)
        said = session(lab, "refused", {"STREAM_LINUX_INPUT": "portal"})
        check("linux_portal=open control=0" in said and "permission-missing accessibility" in said,
              "controle recusado vira só visualização")
        check(not any(e["call"].startswith("Notify") for e in lab.events()), "nada é enviado depois da recusa")

        lab.desktop()
        check(revoked(lab), "revogar fecha a sessão do portal com o programa aberto")
    except (AssertionError, subprocess.SubprocessError, OSError) as error:
        check(False, str(error))
    finally:
        lab.close()
        if args.keep or failures:
            print(f"registros em {lab.root}")
        else:
            shutil.rmtree(lab.root, ignore_errors=True)
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
