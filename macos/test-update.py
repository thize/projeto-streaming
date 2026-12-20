"""Exercise install, tamper rejection, failed verification and rollback in an isolated home."""
import os, pathlib, plistlib, shutil, stat, subprocess as sp, tempfile, time
root=pathlib.Path(__file__).resolve().parents[1]
with tempfile.TemporaryDirectory(prefix="stream-update-") as temp:
    sandbox=pathlib.Path(temp)
    script=sandbox/"macos/install-local.sh"
    script.parent.mkdir()
    shutil.copy2(root/"macos/install-local.sh",script)
    home=sandbox/"home"
    current=home/"Applications/Stream.app"
    build=sandbox/"target/Stream.app"
    (build/"Contents/MacOS").mkdir(parents=True)
    (build/"Contents/Resources").mkdir()
    shutil.copy2(root/"macos/Info.plist",build/"Contents/Info.plist")
    # A signed, inert fixture. Neither the real bundle nor its credentials are read.
    home.mkdir()
    os.environ.clear()
    os.environ.update(HOME=str(home),CFFIXED_USER_HOME=str(home),TMPDIR=str(sandbox),
                      PATH="/usr/bin:/bin:/usr/sbin:/sbin",CLANG_MODULE_CACHE_PATH=str(sandbox/"cache"))
    sp.run(["clang","-x","c","-","-o",build/"Contents/MacOS/StreamClient"],
           input=b"int main(void) { return 1; }",check=True)
    def run(*args): sp.run(args,check=True,stdout=sp.DEVNULL)
    def verified(app): run("codesign","--verify","--deep","--strict",app)
    def same(a,b): run("diff","-qr",a,b)
    run("plutil","-replace","CFBundleVersion","-string","1",build/"Contents/Info.plist")
    run("codesign","--force","--sign","-",build)
    prefs=home/"Library/Preferences/local.stream.desktop.plist"
    prefs.parent.mkdir(parents=True)
    def save_profile(ip, nickname):
        data={"ip":ip,"disabled-5":True,"disabled-6":False,
              "device-name.mac-screen.rev1":nickname,
              "device-name.mac-screen-2.rev2":"Controle • Quarto",
              "future-settings":{"profile":[1,"HDR",False]}}
        prefs.write_bytes(plistlib.dumps(data,fmt=plistlib.FMT_BINARY))
        prefs.chmod(0o600)
        return prefs.read_bytes(),data
    expected,values=save_profile("fd12::10","Sala • São Paulo")
    def check_profile():
        assert not prefs.is_symlink() and stat.S_IMODE(prefs.stat().st_mode)==0o600
        assert prefs.read_bytes()==expected and plistlib.loads(prefs.read_bytes())==values
    # Interpose only in this sandbox. Inject failures at real command boundaries.
    tools=sandbox/"tools"
    tools.mkdir()
    injected=sandbox/"injected"
    swift=tools/"swift"
    swift.write_text("""#!/bin/bash
set -eu
if [[ "$1" == - && "$4" == "$HOME/Applications/Stream.app" && ! -e "$INJECTED" ]]; then
    case "$FAULT" in
      move) touch "$INJECTED"; exit 1 ;;
      interrupt) touch "$INJECTED"; kill -TERM "$PPID"; exit 1 ;;
      kill-before) touch "$INJECTED"; kill -KILL "$PPID"; exit 1 ;;
      after|kill-after|tamper)
        /usr/bin/swift "$@"
        touch "$INJECTED"
        case "$FAULT" in
          after) kill -TERM "$PPID" ;;
          kill-after) kill -KILL "$PPID" ;;
          tamper) echo bad >> "$4/Contents/MacOS/StreamClient" ;;
        esac
        exit 0 ;;
    esac
fi
exec /usr/bin/swift "$@"
""")
    swift.chmod(0o700)
    def install(expect,*args,fault=""):
        injected.unlink(missing_ok=True)
        env=dict(os.environ,PATH=str(tools)+":"+os.environ["PATH"],FAULT=fault,INJECTED=str(injected))
        result=sp.run([script,*args],env=env,capture_output=True,text=True)
        assert (result.returncode==0)==expect, (args,result.stdout,result.stderr)
        assert injected.exists()==bool(fault), (fault,result.stderr)
        check_profile()
        if fault.startswith("kill-"):
            assert result.returncode==-9, result
            abandoned,=current.parent.glob(".stream-install.*")
            verified(current)
            verified(abandoned/"Stream.app")
            return abandoned
        assert not list(current.parent.glob(".stream-install.*")), (fault,result.stderr)
        assert not list((sandbox/"target").glob("update.*"))
        assert not list((sandbox/"target").glob("restore.*"))
    original=sandbox/"original.app"
    run("ditto",build,original)
    for fault in ["after","move","tamper"]:
        install(False,fault=fault)
        assert not current.exists()
    install(True)
    verified(current)
    same(original,current)
    marker=build/"Contents/Resources/test-marker"
    marker.write_text("test")
    install(False)
    same(original,current)
    run("codesign","--force","--sign","-",build)
    for fault in ["interrupt","after","move","tamper"]:
        install(False,fault=fault)
        verified(current)
        same(original,current)
    # Both directories must remain intact even when no EXIT handler can run.
    for fault,live,other in [("kill-before",original,build),("kill-after",build,original)]:
        abandoned=install(False,fault=fault)
        same(live,current)
        same(other,abandoned/"Stream.app")
        shutil.rmtree(abandoned)
    latest=max((sandbox/"dist/local/rollback").glob("*/Stream.zip"),key=lambda f:f.stat().st_mtime_ns)
    install(True,"--restore",latest.parent.name)
    same(original,current)
    print("OK SIGKILL before and after atomic exchange, backup recovery")
    install(True)
    verified(current)
    same(build,current)
    backup=max((sandbox/"dist/local/rollback").glob("*/Stream.zip"),key=lambda f:f.stat().st_mtime_ns)
    run("ditto","-x","-k",backup,sandbox/"restored")
    verified(sandbox/"restored/Stream.app")
    same(original,sandbox/"restored/Stream.app")
    install(False,"--restore","../other")
    digest=backup.with_suffix(".sha256")
    good=digest.read_bytes()
    digest.write_text("0"*64)
    install(False,"--restore",backup.parent.name)
    same(build,current)
    digest.write_bytes(good)
    install(True,"--restore",backup.parent.name)
    verified(current)
    same(original,current)
    check_profile()
    print("OK signature, tampering, rollback, upgrade, backup, interrupted swap and binary preferences")

    # Ephemeral release key, never bundled and never installed in the real home.
    tool=script.parent/"Update.swift"
    shutil.copy2(root/"macos/Update.swift",tool)
    keys=script.parent/"update-keys"
    keys.mkdir()
    feed=sandbox/"feed"
    feed.mkdir()
    run("plutil","-replace","CFBundleVersion","-string","2",build/"Contents/Info.plist")
    run("codesign","--force","--sign","-",build)
    package=feed/"Stream-Mac.zip"
    run("ditto","-c","-k","--keepParent",build,package)
    signing=sp.check_output(["swift","-e",'''
import CryptoKit
import Foundation
let key = Curve25519.Signing.PrivateKey()
FileHandle.standardOutput.write(key.rawRepresentation + key.publicKey.rawRepresentation)
'''])
    assert len(signing)==64
    def sign(number,ttl=3600):
        sp.run(["swift",tool,"sign",feed,"beta",str(number),str(int(time.time())+ttl)],
               check=True,input=signing[:32])
    def update(ok,channel="beta"):
        install(ok,"--update",channel,feed)
        check_profile()
    sign(2)
    update(False)
    (keys/"beta.pub").write_bytes(os.urandom(32))
    update(False)
    for channel in ["beta","stable"]:
        (keys/(channel+".pub")).write_bytes(signing[32:])
    update(False,"stable")
    for file in [package,feed/"Stream.json",feed/"Stream.sig"]:
        pristine=file.read_bytes()
        file.write_bytes(bytes([pristine[0]^1])+pristine[1:])
        update(False)
        same(original,current)
        file.write_bytes(pristine)
    sign(2,2)
    time.sleep(2.1)
    update(False)
    sign(3)
    update(False)
    same(original,current)
    sign(2)
    for fault in ["interrupt","after","move","tamper"]:
        install(False,"--update","beta",feed,fault=fault)
        verified(current)
        same(original,current)
    update(True)
    same(build,current)
    update(False)
    same(build,current)
    latest=max((sandbox/"dist/local/rollback").glob("*/Stream.zip"),key=lambda f:f.stat().st_mtime_ns)
    # Rollback must preserve edits made *after* the new build was installed.
    expected,values=save_profile("192.168.1.42","Perfil após atualização")
    for fault in ["interrupt","after","move","tamper"]:
        install(False,"--restore",latest.parent.name,fault=fault)
        verified(current)
        same(build,current)
    install(True,"--restore",latest.parent.name)
    same(original,current)
    check_profile()
    print("OK signed beta upgrade, key, channel, bundle build, expiration, tampering, replay and recovery")
    print("OK 15 injected failures, profile bytes, mode 0600 and post-upgrade edits preserved")
