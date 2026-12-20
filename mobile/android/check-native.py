"""Check ARM64 native libraries in our release APK and App Bundle before signing."""
import struct
import sys
from zipfile import ZipFile


def inspect(path, prefix):
    with ZipFile(path) as archive:
        # Debug-only fixtures, emulator gateways and test hosts must
        # never ship in either release container, including multidex APKs.
        dex = [name for name in archive.namelist() if name.endswith(".dex")]
        if not dex:
            raise ValueError(f"No bytecode in {path}")
        for name in dex:
            data = archive.read(name)
            if any(marker in data for marker in (b"catalog-loopback", b"10.0.2.2:56821", b"demo-catalog",
                                                 b"text-loopback", b"10.0.2.2:56822", b"demo-text")):
                raise ValueError(f"Debug fixture detected in {path}/{name}")
        libs = {}
        for name in archive.namelist():
            if not name.endswith(".so"):
                continue
            assert name.startswith(prefix + "lib/arm64-v8a/"), name
            data = archive.read(name)
            assert data[:6] == b"\x7fELF\x02\x01" and struct.unpack_from("<H", data, 18)[0] == 183, name
            offset = struct.unpack_from("<Q", data, 32)[0]
            size, count = struct.unpack_from("<HH", data, 54)
            assert size == 56 and 0 < count <= 1024, name
            loads = 0
            for index in range(count):
                kind, _, start, address, _, _, _, align = struct.unpack_from("<II6Q", data, offset + index * size)
                if kind == 1:
                    assert align >= 16384 and (address - start) % 16384 == 0, name
                    loads += 1
            assert loads, name
            libs[name.removeprefix(prefix)] = data
        assert "lib/arm64-v8a/libstream.so" in libs
        return libs


if __name__ == "__main__":
    apk = inspect(sys.argv[1], "")
    assert apk == inspect(sys.argv[2], "base/")
    print(len(apk), "identical ARM64 libraries with 16 KiB segment alignment")
