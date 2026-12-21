"""Test live Core Audio default-output switching during an active macOS stream session.

Creates a temporary public Core Audio Aggregate Device wrapping the current default
output device, switches the macOS default output to the aggregate device and back
during a synthetic loopback session, and restores the original default output and
destroys the aggregate device on exit. Never captures the screen or sends credentials.
"""
import json
import os
from pathlib import Path
import re
import select
import subprocess as sp
import sys
import tempfile
import time

SWIFT_HELPER = r"""
import CoreAudio
import Foundation
import Darwin

var originalDevice: AudioDeviceID = 0
var aggregateDevice: AudioDeviceID = 0
var destroyed = false

func deviceUID(_ device: AudioDeviceID) -> String? {
    var addr = AudioObjectPropertyAddress(
        mSelector: kAudioDevicePropertyDeviceUID,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain
    )
    var uid: CFString? = nil
    var size = UInt32(MemoryLayout<CFString?>.size)
    let status = withUnsafeMutablePointer(to: &uid) { ptr in
        AudioObjectGetPropertyData(device, &addr, 0, nil, &size, ptr)
    }
    guard status == noErr, let value = uid else { return nil }
    return value as String
}

func defaultOutputDevice() -> AudioDeviceID {
    var addr = AudioObjectPropertyAddress(
        mSelector: kAudioHardwarePropertyDefaultOutputDevice,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain
    )
    var device: AudioDeviceID = 0
    var size = UInt32(MemoryLayout<AudioDeviceID>.size)
    let status = AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &addr, 0, nil, &size, &device)
    if status != noErr { return 0 }
    return device
}

func setDefaultOutput(_ device: AudioDeviceID) -> OSStatus {
    var addr = AudioObjectPropertyAddress(
        mSelector: kAudioHardwarePropertyDefaultOutputDevice,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain
    )
    var value = device
    let size = UInt32(MemoryLayout<AudioDeviceID>.size)
    return AudioObjectSetPropertyData(AudioObjectID(kAudioObjectSystemObject), &addr, 0, nil, size, &value)
}

func cleanup() {
    if destroyed { return }
    destroyed = true
    if originalDevice != 0 {
        _ = setDefaultOutput(originalDevice)
    }
    if aggregateDevice != 0 {
        _ = AudioHardwareDestroyAggregateDevice(aggregateDevice)
        aggregateDevice = 0
    }
}

signal(SIGTERM) { _ in cleanup(); _exit(0) }
signal(SIGINT) { _ in cleanup(); _exit(0) }
defer { cleanup() }

originalDevice = defaultOutputDevice()
guard originalDevice != 0, let baseUID = deviceUID(originalDevice) else {
    fputs("ERR no default output device\n", stderr)
    exit(1)
}

let aggUID = "local.stream.test.audio-switch.\(getpid())"
let desc: [String: Any] = [
    kAudioAggregateDeviceUIDKey as String: aggUID,
    kAudioAggregateDeviceNameKey as String: "Stream-AudioSwitch-Test",
    kAudioAggregateDeviceSubDeviceListKey as String: [
        [kAudioSubDeviceUIDKey as String: baseUID]
    ],
    kAudioAggregateDeviceMainSubDeviceKey as String: baseUID,
    kAudioAggregateDeviceIsPrivateKey as String: false
]

var status = AudioHardwareCreateAggregateDevice(desc as CFDictionary, &aggregateDevice)
guard status == noErr, aggregateDevice != 0 else {
    fputs("ERR create aggregate failed: \(status)\n", stderr)
    exit(1)
}

print("READY \(originalDevice) \(aggregateDevice)")
fflush(stdout)

while let line = readLine()?.trimmingCharacters(in: .whitespacesAndNewlines) {
    if line == "switch-agg" {
        status = setDefaultOutput(aggregateDevice)
        print(status == noErr ? "OK agg \(defaultOutputDevice())" : "ERR agg \(status)")
        fflush(stdout)
    } else if line == "switch-orig" {
        status = setDefaultOutput(originalDevice)
        print(status == noErr ? "OK orig \(defaultOutputDevice())" : "ERR orig \(status)")
        fflush(stdout)
    } else if line == "quit" {
        cleanup()
        print("OK quit \(defaultOutputDevice())")
        fflush(stdout)
        break
    } else {
        print("ERR unknown")
        fflush(stdout)
    }
}
"""


def read_helper_line(proc, timeout=8):
    assert select.select([proc.stdout], [], [], timeout)[0], "Audio helper timed out"
    line = proc.stdout.readline().strip()
    assert line, "Audio helper closed unexpectedly"
    return line


def main():
    root = Path(__file__).resolve().parents[1]
    exe = root / "target/Stream.app/Contents/MacOS/stream"
    if not exe.is_file():
        raise SystemExit(f"Missing {exe}")

    before_outputs = json.loads(sp.check_output([exe, "audio-outputs"], text=True, timeout=10))
    env = {k: v for k, v in os.environ.items() if not k.startswith("STREAM_")}
    env.update(STREAM_RELIABLE="1", STREAM_SECONDS="10", STREAM_FPS="30")
    play_env = {**env, "STREAM_NATIVE": "1", "STREAM_LISTEN": "1"}

    with tempfile.TemporaryDirectory(prefix="stream-audio-switch-") as tmp:
        src = Path(tmp) / "switch.swift"
        helper_bin = Path(tmp) / "switch"
        src.write_text(SWIFT_HELPER)
        sp.run(
            ["swiftc", "-O", str(src), "-framework", "CoreAudio", "-framework", "Foundation", "-o", str(helper_bin)],
            check=True,
            timeout=60,
        )

        helper = sp.Popen([str(helper_bin)], stdin=sp.PIPE, stdout=sp.PIPE, stderr=sp.PIPE, text=True)
        host = None
        client = None
        switch_responses = []
        try:
            ready = read_helper_line(helper)
            if not ready.startswith("READY "):
                raise RuntimeError(f"Helper failed: {ready} / {helper.stderr.read()}")
            _, orig_id, agg_id = ready.split()

            host = sp.Popen([exe, "host", "demo", "127.0.0.1:0"], env=env, stdout=sp.PIPE, stderr=sp.PIPE, text=True)
            assert select.select([host.stdout], [], [], 10)[0], "Host did not start"
            addr = host.stdout.readline().split()[1]
            token = host.stdout.readline()

            client = sp.Popen(
                [exe, "play", addr],
                env=play_env,
                stdin=sp.PIPE,
                stdout=sp.PIPE,
                stderr=sp.PIPE,
                text=True,
            )
            client.stdin.write(token)
            client.stdin.flush()
            client.stdin.close()

            time.sleep(2.5)
            helper.stdin.write("switch-agg\n")
            helper.stdin.flush()
            resp_agg = read_helper_line(helper)
            switch_responses.append(resp_agg)
            if not resp_agg.startswith("OK agg "):
                raise RuntimeError(f"Failed switching to aggregate device: {resp_agg}")

            time.sleep(3.0)
            helper.stdin.write("switch-orig\n")
            helper.stdin.flush()
            resp_orig = read_helper_line(helper)
            switch_responses.append(resp_orig)
            if not resp_orig.startswith("OK orig "):
                raise RuntimeError(f"Failed switching back to original device: {resp_orig}")

            stdout, stderr = client.communicate(timeout=25)
            host_out, host_err = host.communicate(timeout=10)
            if client.returncode != 0:
                raise RuntimeError(f"Client failed rc={client.returncode}: {stderr[-800:]}")
            if host.returncode != 0:
                raise RuntimeError(f"Host failed rc={host.returncode}: {host_err[-800:]}")

            stats = json.loads(stdout)
            reopened = stderr.count("saída de áudio reaberta")
            metrics = {
                k: int(v)
                for k, v in re.findall(
                    r"(audio_frames|underruns|overflow_blocks|output_changes|pending_blocks|longest_callback|silent_frames)=(\d+)",
                    stderr,
                )
            }

            helper.stdin.write("quit\n")
            helper.stdin.flush()
            quit_resp = read_helper_line(helper)
            switch_responses.append(quit_resp)
            helper.wait(timeout=5)
        finally:
            for p in (client, host):
                if p is not None and p.poll() is None:
                    p.terminate()
                    try:
                        p.wait(timeout=4)
                    except sp.TimeoutExpired:
                        p.kill()
                        p.wait()
            if helper.poll() is None:
                helper.terminate()
                try:
                    helper.wait(timeout=4)
                except sp.TimeoutExpired:
                    helper.kill()
                    helper.wait()

    after_outputs = json.loads(sp.check_output([exe, "audio-outputs"], text=True, timeout=10))
    summary = {
        "ok": (
            stats.get("delivered", 0) > 0
            and stats.get("lost") == 0
            and reopened >= 2
            and metrics.get("output_changes", 0) >= 2
            and metrics.get("audio_frames", 0) > 0
            and after_outputs == before_outputs
        ),
        "transport": stats,
        "audio_reopened_events": reopened,
        "playback_metrics": metrics,
        "switch_responses": switch_responses,
        "outputs_before": before_outputs,
        "outputs_after": after_outputs,
        "note": "Temporary public Core Audio Aggregate Device wrapping default output; restored and destroyed on exit.",
    }
    print(json.dumps(summary, ensure_ascii=False, indent=2))
    if not summary["ok"]:
        sys.exit(1)


if __name__ == "__main__":
    main()
