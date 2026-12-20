"""Cruza os codecs STREAM1 reais em ambas as direções, sem Gradle nem simuladores."""
import base64
import hashlib
import itertools
import json
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
SWIFT = ROOT / "mobile/ios/Stream/Preferences.swift"
APP = ROOT / "mobile/android/app"
KOTLIN = APP / "src/main/java/local/stream/PlaybackPreferences.kt"
CLASSES = APP / "build/intermediates/built_in_kotlinc/debug/compileDebugKotlin/classes"
JBR = Path(os.getenv("JBR_HOME", "/Applications/Android Studio.app/Contents/jbr/Contents/Home"))
CACHE = Path(os.getenv("GRADLE_USER_HOME", Path.home()/".gradle")) / "caches/modules-2/files-2.1/org.jetbrains.kotlin/kotlin-stdlib"
SWIFT_MAIN = """
import Foundation
let encode = CommandLine.arguments.last == "encode"
while let line = readLine() {
    if encode {
        print(Preferences(audio: line.first == "1", absolute: line.dropFirst().first == "1",
                          order: String(line.dropFirst(2))).code)
    } else {
        let value = String(decoding: Data(base64Encoded: line)!, as: UTF8.self)
        if let p = Preferences.parse(value) {
            print((p.audio ? "1" : "0") + (p.absolute ? "1" : "0") + p.order)
        } else { print("INVALID") }
    }
}
"""
JAVA_MAIN = """
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.util.Base64;
import local.stream.PlaybackPreferences;

class Interop {
    public static void main(String[] args) throws Exception {
        var reader = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
        for (String row; (row = reader.readLine()) != null;) {
            if (args[0].equals("encode")) {
                System.out.println(new PlaybackPreferences(row.charAt(0)=='1', row.charAt(1)=='1',
                                    row.substring(2)).getCode());
            } else {
                String value = new String(Base64.getDecoder().decode(row), StandardCharsets.UTF_8);
                var p = PlaybackPreferences.Companion.parse(value);
                System.out.println(p == null ? "INVALID" :
                        (p.getSound() ? "1" : "0") + (p.getDirect() ? "1" : "0") + p.getOrder());
            }
        }
    }
}
"""


def execute(cmd, mode, rows):
    if mode == "decode":
        rows = [base64.b64encode(row.encode()).decode() for row in rows]
    result = subprocess.run([*cmd, mode], input="\n".join(rows)+"\n", text=True,
                            stdout=subprocess.PIPE, check=True, timeout=60)
    output = result.stdout.splitlines()
    if len(output) != len(rows):
        raise ValueError(f"{mode}: quantidade inesperada de respostas")
    return output


def digest(data):
    return hashlib.sha256(data).hexdigest()


def main(tmp):
    classes = [CLASSES/f"local/stream/PlaybackPreferences{suffix}.class" for suffix in ("", "$Companion")]
    if any(c.stat().st_mtime_ns < KOTLIN.stat().st_mtime_ns for c in classes):
        raise RuntimeError("Classes Kotlin anteriores ao fonte. Recompile o app debug.")
    jars = [p for p in CACHE.glob("*/*/kotlin-stdlib-*.jar") if p.name == f"kotlin-stdlib-{p.parents[1].name}.jar"]
    jar = max(jars, key=lambda p: tuple(map(int, p.parents[1].name.split("-")[0].split("."))))
    (tmp/"main.swift").write_text(SWIFT_MAIN)
    (tmp/"Interop.java").write_text(JAVA_MAIN)
    swift = [tmp/"swift-codec"]
    cp = os.pathsep.join(map(str, (tmp, CLASSES, jar)))
    kotlin = [JBR/"bin/java", "-cp", cp, "Interop"]
    subprocess.run(["swiftc", SWIFT, tmp/"main.swift", "-o", *swift], check=True)
    subprocess.run([JBR/"bin/javac", "-cp", cp, tmp/"Interop.java"], check=True)

    models = [flags+"".join(order) for flags in ("00","01","10","11")
              for order in itertools.permutations("0123456")]
    codes = ["STREAM1-"+m[:2]+"-"+m[2:] for m in models]
    invalid = ["", "STREAM1-01-0000000", "STREAM1-02-0123456", "STREAM1-10-012345X",
               "STREAM1-11-0123456-access", "STREAM2-11-0123456", "STREAM1-11-012345６",
               "STREAM1-00-0123456\n", "STREAM1-00-0123456\r", "stream1-00-0123456",
               "STREAM1-00-0123456\x00", " STREAM1-00-0123456", "STREAM1-00-0123456 "]
    invalid += [c[:-1]+c[-2] for c in codes]
    invalid += [c[:i]+replacement+c[i+1:] for c in codes[::5040]
                for i in range(len(c)) for replacement in ("", "X", "７")]
    invalid = sorted(set(invalid))
    report = {"valid": len(codes), "invalid": len(invalid), "stdlib": jar.name,
              "corpus_sha256": digest(json.dumps([codes,invalid]).encode()),
              "sha256": {p.name:digest(p.read_bytes()) for p in [SWIFT,KOTLIN,*classes]},
              "scope": "CLI Swift e JVM debug. Sem sessão offline, UI ou armazenamento."}
    for label, encoder, decoder in [("swift_to_kotlin",swift,kotlin), ("kotlin_to_swift",kotlin,swift)]:
        actual = execute(encoder, "encode", models)
        decoded = execute(decoder, "decode", actual+invalid)
        report[label] = {
            "encoding_errors": sum(a!=b for a,b in zip(actual,codes)),
            "model_errors": sum(a!=b for a,b in zip(decoded,models)),
            "invalid_accepted": sum(a!="INVALID" for a in decoded[len(models):]),
        }
    print(json.dumps(report, indent=2, ensure_ascii=False))
    return int(any(any(report[key].values()) for key in ("swift_to_kotlin", "kotlin_to_swift")))


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder:
        raise SystemExit(main(Path(folder)))
