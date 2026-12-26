// What the host says about itself. Runs on macOS and Windows.
#undef NDEBUG
#include <cassert>
#include <cstdio>

#include "host_traits.h"

static void testMessage() {
    using Bytes = std::array<uint8_t, 8>;
    assert((HostTraits{}.message() == Bytes{6, 96, 0, 3, 0, 3, 0, 1}));
    HostTraits t;
    t.dpi = 480;
    t.wheelLines = HostTraits::wheel(UINT32_MAX);
    t.wheelChars = HostTraits::wheel(300);
    assert((t.message() == Bytes{6, 0xE0, 1, 0xFF, 0xFF, 0x2C, 1, 1}));
}

static void testWheel() {
    assert(HostTraits::wheel(0) == 0 && HostTraits::wheel(1) == 1 && HostTraits::wheel(100) == 100);
    // Only the value Windows uses for it is a page.
    assert(HostTraits::wheel(0xFFFF) == 0xFFFE && HostTraits::wheel(UINT32_MAX - 1) == 0xFFFE);
    assert(HostTraits::wheel(UINT32_MAX) == HostTraits::kPage);
}

static void testFeed() {
    HostTraitsFeed feed;
    assert(feed.due(0) && !feed.due(0) && !feed.due(0.99) && feed.due(1.01) && !feed.due(1.5) && feed.due(9));
    HostTraits t;
    assert(!feed.changed(t));
    for (uint16_t HostTraits::*field : {&HostTraits::dpi, &HostTraits::wheelLines, &HostTraits::wheelChars}) {
        t.*field = 144;
        assert(feed.changed(t) && !feed.changed(t) && feed.last == t);
    }
}

int main() {
    testMessage();
    testWheel();
    testFeed();
    puts("host traits ok");
}
