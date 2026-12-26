#pragma once
// The other computer's pointer, drawn here. The messages are the ones macos/MetalPlayer.mm reads.
// Everything above the _WIN32 block is portable and tested on macOS.
#include <algorithm>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <utility>
#include <vector>

struct CursorMessage {
    uint8_t tag = 0;
    uint64_t hash = 0;
    uint16_t width = 0, height = 0, hotX = 0, hotY = 0, srcW = 0, srcH = 0;
    const uint8_t* rgba = nullptr;
    // Tag 5: a program there took the pointer, or gave it back at this place (0 to 65535).
    bool held = false;
    uint16_t x = 0, y = 0;
};

inline bool parseCursorMessage(const uint8_t* data, size_t size, CursorMessage& out) {
    out = {};
    if (!data || size < 1) return false;
    out.tag = data[0];
    if (out.tag == 1 || out.tag == 2) return size == 1;
    auto u16 = [data](size_t at) { return uint16_t(data[at] | (data[at + 1] << 8)); };
    if (out.tag == 5) {
        if (size != 6 || data[1] > 1) return false;
        out.held = data[1] == 1;
        out.x = u16(2);
        out.y = u16(4);
        return true;
    }
    if (out.tag > 5) return true; // tag 6 has the traits of the host, and more come from a newer one
    if (out.tag != 3 && out.tag != 4) return false;
    if (out.tag == 3 ? size != 9 : size < 21) return false;
    for (int i = 0; i < 8; ++i) out.hash |= uint64_t(data[1 + i]) << (i * 8);
    if (out.tag == 3) return true;
    out.width = u16(9);
    out.height = u16(11);
    out.hotX = u16(13);
    out.hotY = u16(15);
    out.srcW = u16(17);
    out.srcH = u16(19);
    if (!out.width || out.width > 256 || !out.height || out.height > 256) return false;
    if (out.hotX >= out.width || out.hotY >= out.height) return false;
    if (size != 21 + size_t(out.width) * out.height * 4) return false;
    out.rgba = data + 21;
    return true;
}

struct CursorShape {
    uint64_t hash = 0;
    uint16_t width = 0, height = 0, hotX = 0, hotY = 0, srcW = 0, srcH = 0;
    std::vector<uint8_t> rgba;
};

struct HostCursor {
    static constexpr size_t kShapes = 32;
    bool sync = false;
    bool visible = true;
    bool told = false; // it told its traits, and so it also tells when a program takes the pointer
    bool held = false; // a program there took the pointer
    uint16_t atX = 0, atY = 0; // where it took it or gave it back
    uint64_t active = 0;
    std::vector<CursorShape> shapes; // oldest first

    const CursorShape* find(uint64_t hash) const {
        for (const auto& shape : shapes) {
            if (shape.hash == hash) return &shape;
        }
        return nullptr;
    }

    const CursorShape* shape() const { return find(active); }

    bool apply(const uint8_t* data, size_t size) {
        CursorMessage m;
        if (!parseCursorMessage(data, size, m)) return false;
        if (m.tag > 5) {
            if (m.tag == 6) told = true;
            return true;
        }
        sync = true;
        if (m.tag == 2) {
            visible = false;
        } else if (m.tag == 3) {
            if (find(m.hash)) {
                active = m.hash;
                visible = true;
            }
        } else if (m.tag == 4) {
            if (!find(m.hash)) {
                if (shapes.size() >= kShapes) shapes.erase(shapes.begin());
                shapes.push_back({m.hash, m.width, m.height, m.hotX, m.hotY, m.srcW, m.srcH,
                                  std::vector<uint8_t>(m.rgba, data + size)});
            }
            active = m.hash;
            visible = true;
        } else if (m.tag == 5) {
            held = m.held;
            atX = m.x;
            atY = m.y;
        }
        return true;
    }

    // The pointer is in the video again.
    void forget() {
        sync = told = held = false;
        visible = true;
    }

    bool shows(bool relative) const { return sync && visible && !relative; }
};

// STREAM_MOUSE=auto: relative only while the other computer asks for it. Without the pointer's
// channel, or with a host that never asks, there is no telling what a game does with it, and the
// session's profile decides.
struct AutoMouse {
    bool offered = false; // the session started in it, so the shortcut can come back to it
    bool on = false;
    bool game = false;

    AutoMouse(const char* mode, const char* session)
        : offered(mode && !std::strcmp(mode, "auto")), on(offered),
          game(session && !std::strcmp(session, "game")) {}

    bool relative(const HostCursor& host) const { return host.sync && host.told ? host.held : game; }

    // The shortcut fixes the opposite of what is in use, and the next one goes back. Returns
    // whether the mouse is relative from now on.
    bool toggle(bool relativeNow, const HostCursor& host) {
        on = offered && !on;
        return on ? relative(host) : !relativeNow;
    }
};

// The pixel from `from` to `to` (left out) for a place that goes from 0 to 65535.
inline long placeInArea(uint16_t place, long from, long to) {
    const long last = std::max(0L, to - from - 1);
    return from + long((int64_t(place) * last + 32767) / 65535);
}

struct CursorSize {
    int width = 0, height = 0, hotX = 0, hotY = 0;
};

// The shape at the scale of the video on screen, with the longer side kept between 12 and 128.
inline CursorSize fitCursor(const CursorShape& shape, int areaW, int areaH) {
    double scaleX = 1.0, scaleY = 1.0;
    if (shape.srcW && shape.srcH && areaW > 0 && areaH > 0) {
        scaleX = double(areaW) / shape.srcW;
        scaleY = double(areaH) / shape.srcH;
    }
    double w = shape.width * scaleX, h = shape.height * scaleY;
    const double longer = std::max(w, h);
    const double k = longer < 12.0 ? 12.0 / longer : longer > 128.0 ? 128.0 / longer : 1.0;
    CursorSize size;
    size.width = std::max(1, int(std::lround(w * k)));
    size.height = std::max(1, int(std::lround(h * k)));
    size.hotX = std::clamp(int(std::lround(double(shape.hotX) * size.width / shape.width)), 0, size.width - 1);
    size.hotY = std::clamp(int(std::lround(double(shape.hotY) * size.height / shape.height)), 0, size.height - 1);
    return size;
}

// Which source pixels make each destination pixel on one axis: the covered area when shrinking,
// the two nearest when growing.
inline std::vector<std::vector<std::pair<int, double>>> cursorWeights(int src, int dst) {
    std::vector<std::vector<std::pair<int, double>>> out(dst);
    const double step = double(src) / dst;
    for (int d = 0; d < dst; ++d) {
        if (dst < src) {
            const double from = d * step, to = from + step;
            for (int s = int(from); s < src && s < to; ++s) {
                out[d].push_back({s, std::min(to, s + 1.0) - std::max(from, double(s))});
            }
        } else {
            const double at = std::clamp((d + 0.5) * step - 0.5, 0.0, src - 1.0);
            const int s = int(at);
            out[d].push_back({s, 1.0 - (at - s)});
            if (at > s) out[d].push_back({s + 1, at - s});
        }
    }
    return out;
}

// RGBA to BGRA at another size, both with straight alpha. Colors are averaged by their alpha so
// transparent pixels do not darken the edge.
inline std::vector<uint8_t> resampleCursor(const uint8_t* rgba, int width, int height, int outW, int outH) {
    const auto columns = cursorWeights(width, outW);
    const auto rows = cursorWeights(height, outH);
    std::vector<uint8_t> out(size_t(outW) * outH * 4);
    for (int y = 0; y < outH; ++y) {
        for (int x = 0; x < outW; ++x) {
            double r = 0, g = 0, b = 0, a = 0, total = 0;
            for (const auto& [sy, wy] : rows[y]) {
                for (const auto& [sx, wx] : columns[x]) {
                    const uint8_t* p = rgba + (size_t(sy) * width + sx) * 4;
                    const double weight = wx * wy;
                    const double alpha = weight * p[3];
                    r += alpha * p[0];
                    g += alpha * p[1];
                    b += alpha * p[2];
                    a += alpha;
                    total += weight;
                }
            }
            uint8_t* q = &out[(size_t(y) * outW + x) * 4];
            const long alpha = std::lround(a / total);
            if (!alpha) continue;
            q[0] = uint8_t(std::lround(b / a));
            q[1] = uint8_t(std::lround(g / a));
            q[2] = uint8_t(std::lround(r / a));
            q[3] = uint8_t(alpha);
        }
    }
    return out;
}

#ifdef _WIN32
#include <windows.h>

inline HCURSOR createHostCursor(const CursorShape& shape, const CursorSize& size) {
    const auto bgra = resampleCursor(shape.rgba.data(), shape.width, shape.height, size.width, size.height);
    BITMAPV5HEADER header{};
    header.bV5Size = sizeof(header);
    header.bV5Width = size.width;
    header.bV5Height = -size.height; // top row first
    header.bV5Planes = 1;
    header.bV5BitCount = 32;
    header.bV5Compression = BI_BITFIELDS;
    header.bV5RedMask = 0x00FF0000;
    header.bV5GreenMask = 0x0000FF00;
    header.bV5BlueMask = 0x000000FF;
    header.bV5AlphaMask = 0xFF000000;
    void* bits = nullptr;
    HBITMAP color = CreateDIBSection(nullptr, reinterpret_cast<const BITMAPINFO*>(&header),
                                     DIB_RGB_COLORS, &bits, nullptr, 0);
    if (!color) return nullptr;
    std::memcpy(bits, bgra.data(), bgra.size());
    // Windows falls back to this mask when no pixel has alpha. Its rows are word aligned.
    const size_t stride = size_t((size.width + 15) / 16) * 2;
    std::vector<uint8_t> clear(stride * size.height);
    for (int y = 0; y < size.height; ++y) {
        for (int x = 0; x < size.width; ++x) {
            if (!bgra[(size_t(y) * size.width + x) * 4 + 3]) clear[y * stride + x / 8] |= uint8_t(0x80 >> (x % 8));
        }
    }
    HCURSOR cursor = nullptr;
    if (HBITMAP mask = CreateBitmap(size.width, size.height, 1, 1, clear.data())) {
        ICONINFO info{};
        info.fIcon = FALSE;
        info.xHotspot = DWORD(size.hotX);
        info.yHotspot = DWORD(size.hotY);
        info.hbmMask = mask;
        info.hbmColor = color;
        cursor = reinterpret_cast<HCURSOR>(CreateIconIndirect(&info));
        DeleteObject(mask);
    }
    DeleteObject(color);
    return cursor;
}

// The cursors already made, one for each shape and size.
struct HostCursorHandles {
    static constexpr size_t kHandles = 16;
    struct Entry {
        uint64_t hash;
        int width, height;
        HCURSOR cursor;
    };
    std::vector<Entry> entries; // oldest first

    HostCursorHandles() = default;
    HostCursorHandles(const HostCursorHandles&) = delete;
    HostCursorHandles& operator=(const HostCursorHandles&) = delete;
    ~HostCursorHandles() {
        for (const auto& entry : entries) DestroyCursor(entry.cursor);
    }

    HCURSOR get(const CursorShape& shape, const CursorSize& size) {
        for (const auto& entry : entries) {
            if (entry.hash == shape.hash && entry.width == size.width && entry.height == size.height) {
                return entry.cursor;
            }
        }
        HCURSOR cursor = createHostCursor(shape, size);
        if (!cursor) return nullptr;
        if (entries.size() >= kHandles) {
            const HCURSOR inUse = GetCursor();
            for (auto it = entries.begin(); it != entries.end(); ++it) {
                if (it->cursor == inUse) continue;
                DestroyCursor(it->cursor);
                entries.erase(it);
                break;
            }
        }
        entries.push_back({shape.hash, size.width, size.height, cursor});
        return cursor;
    }
};
#endif
