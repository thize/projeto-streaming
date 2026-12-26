#pragma once
// What the viewer needs to know about this computer to scroll and draw as it does here. It goes in
// the pointer's channel, and a viewer that does not know the tag skips it.
#include <array>
#include <cstdint>

struct HostTraits {
    static constexpr uint16_t kPage = 0xFFFF;
    uint16_t dpi = 96, wheelLines = 3, wheelChars = 3;

    // Windows says "a whole page" with the largest number there is.
    static uint16_t wheel(uint32_t v) {
        return v == UINT32_MAX ? kPage : uint16_t(v < kPage ? v : kPage - 1);
    }

    bool operator==(const HostTraits& o) const {
        return dpi == o.dpi && wheelLines == o.wheelLines && wheelChars == o.wheelChars;
    }

    std::array<uint8_t, 8> message() const {
        constexpr uint8_t kSyncsLocks = 1; // action 4 of a key packet
        return {6, uint8_t(dpi), uint8_t(dpi >> 8), uint8_t(wheelLines), uint8_t(wheelLines >> 8),
                uint8_t(wheelChars), uint8_t(wheelChars >> 8), kSyncsLocks};
    }
};

struct HostTraitsFeed {
    HostTraits last;
    double checkedAt = -1;

    // At most once a second.
    bool due(double now) {
        if (checkedAt >= 0 && now - checkedAt < 1.0) return false;
        checkedAt = now;
        return true;
    }

    bool changed(const HostTraits& now) {
        if (now == last) return false;
        last = now;
        return true;
    }
};
