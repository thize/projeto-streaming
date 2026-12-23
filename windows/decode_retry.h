#pragma once
#include <cstddef>
#include <cstdint>

// Same rule as detect_keyframe in desktop/src/net.rs. Codec as in RAW1: 1 H.264, 2 HEVC, 3 AV1.
inline bool isKeyframeUnit(int codec, const uint8_t* data, size_t size) {
    if (codec == 1 || codec == 2) {
        for (size_t i = 0; i + 3 < size; ++i) {
            if (data[i] || data[i + 1] || data[i + 2] != 1) continue;
            const uint8_t nal = data[i + 3];
            if (codec == 1) {
                if ((nal & 0x1f) == 5 || (nal & 0x1f) == 7) return true;
            } else {
                const int type = (nal >> 1) & 0x3f;
                if ((type >= 19 && type <= 21) || type == 32) return true;
            }
            i += 3;
        }
    } else if (codec == 3) {
        size_t i = 0;
        while (i < size) {
            const uint8_t header = data[i++];
            if (header & 0x04) ++i;
            if (((header >> 3) & 0x0f) == 1) return true;
            if (!(header & 0x02)) break;
            size_t length = 0;
            bool complete = false;
            for (int shift = 0; i < size && shift <= 28; shift += 7) {
                const uint8_t byte = data[i++];
                length |= size_t(byte & 0x7f) << shift;
                if (!(byte & 0x80)) { complete = true; break; }
            }
            if (!complete || length > size) break;
            i += length;
        }
    }
    return false;
}

// Decides when hardware decoding is given up. A damaged delta frame never does it: only a whole
// keyframe that yields no picture, or three in a row once the hardware has worked.
struct HwRetry {
    bool proven = false;
    bool keyPending = false;
    int failedKeys = 0;
    void submit(bool keyframe) {
        if (keyframe) keyPending = true;
    }
    void picture() {
        proven = true;
        keyPending = false;
        failedKeys = 0;
    }
    // True when software has to take over.
    bool error() {
        if (!keyPending) return false;
        keyPending = false;
        return ++failedKeys >= (proven ? 3 : 1);
    }
};
