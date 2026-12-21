"""Inspect local iOS development profiles, or build for an explicitly selected profile."""
import argparse
import datetime as dt
from pathlib import Path
import plistlib
import re
import subprocess as sp
import uuid

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
APP_ID = "local.stream.mobile"


def decode(path):
    result = sp.run(["security", "cms", "-D", "-i", path], capture_output=True, check=True)
    return plistlib.loads(result.stdout)


def development(profile, now):
    # Xcode independently checks the signing identity and the profile at build time.
    ent = profile.get("Entitlements", {})
    teams = profile.get("TeamIdentifier", [])
    if len(teams) != 1 or not re.fullmatch("[A-Z0-9]{10}", teams[0]):
        return False
    prefix, _, pattern = ent.get("application-identifier", "").partition(".")
    if prefix not in profile.get("ApplicationIdentifierPrefix", []):
        return False
    if pattern != APP_ID and not (pattern.endswith("*") and APP_ID.startswith(pattern[:-1])):
        return False
    return ("iOS" in profile.get("Platform", []) and
            profile.get("CreationDate", dt.datetime.max) <= now < profile.get("ExpirationDate", dt.datetime.min)
            and ent.get("get-task-allow") is True
            and ent.get("com.apple.developer.team-identifier") == teams[0]
            and bool(profile.get("ProvisionedDevices"))
            and not profile.get("ProvisionsAllDevices", False))


def settings(profile):
    team = profile["TeamIdentifier"][0]
    if profile.get("IsXcodeManaged"):
        return ["CODE_SIGN_STYLE=Automatic", "CODE_SIGN_IDENTITY=Apple Development",
                "DEVELOPMENT_TEAM="+team]
    identifier = str(uuid.UUID(profile["UUID"])).upper()
    return ["CODE_SIGN_STYLE=Manual", "CODE_SIGN_IDENTITY=Apple Development",
            "DEVELOPMENT_TEAM="+team, "PROVISIONING_PROFILE_SPECIFIER="+identifier]


def profiles():
    found = {}
    now = dt.datetime.now(dt.timezone.utc).replace(tzinfo=None)
    for base in ("Developer/Xcode/UserData", "MobileDevice"):
        folder = Path.home() / "Library" / base / "Provisioning Profiles"
        for path in folder.glob("*.mobileprovision"):
            try:
                profile = decode(path)
                if development(profile, now):
                    found[uuid.UUID(profile["UUID"])] = profile
            except (ValueError, KeyError, sp.CalledProcessError, plistlib.InvalidFileException):
                continue
    return found


def verify(bundle, profile):
    sp.run(["codesign", "--verify", "--deep", "--strict", bundle], check=True)
    signed = decode(bundle/"embedded.mobileprovision")
    ent = plistlib.loads(sp.check_output(["codesign", "-d", "--entitlements", "-", "--xml", bundle],
                                         stderr=sp.DEVNULL))
    app = plistlib.loads((bundle/"Info.plist").read_bytes())
    if (signed["UUID"] != profile["UUID"] or app["CFBundleIdentifier"] != APP_ID
            or ent.get("com.apple.developer.team-identifier") != profile["TeamIdentifier"][0]
            or ent.get("application-identifier") not in
                {prefix+"."+APP_ID for prefix in profile["ApplicationIdentifierPrefix"]}):
        raise SystemExit("O pacote não corresponde ao perfil escolhido.")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--build", metavar="PROFILE_UUID", type=uuid.UUID,
                        help="Assinar localmente com o perfil de desenvolvimento indicado.")
    parser.add_argument("--list", action="store_true", help="Mostrar equipes e UUIDs somente neste terminal.")
    args = parser.parse_args()
    choices = profiles()
    print(f"Perfis de desenvolvimento compatíveis com {APP_ID}: {len(choices)}")
    if args.list:
        for key, profile in choices.items():
            print(profile["TeamIdentifier"][0], key, profile["ExpirationDate"].date())
    if args.build is None:
        return
    if args.build not in choices:
        raise SystemExit("Perfil ausente, expirado ou incompatível com o Stream.")
    profile = choices[args.build]
    output = ROOT/"target"/"ios-device"/str(args.build)
    sp.run(["xcodegen", "generate"], cwd=HERE, check=True)
    sp.run(["xcodebuild", "-project", "Stream.xcodeproj", "-scheme", "Stream",
            "-configuration", "Release", "-destination", "generic/platform=iOS",
            "-derivedDataPath", output, *settings(profile), "build"], cwd=HERE, check=True)
    bundle = output/"Build"/"Products"/"Release-iphoneos"/"Stream.app"
    verify(bundle, profile)
    print("Aplicativo verificado", bundle)


if __name__ == "__main__":
    main()
