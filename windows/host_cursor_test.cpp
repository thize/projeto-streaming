// Messages, state, size and resampling of the pointer drawn locally. Runs on macOS and Windows.
#undef NDEBUG
#ifdef _WIN32
#define NOMINMAX
#define WIN32_LEAN_AND_MEAN
#endif
#include <cassert>
#include <cstdio>

#include "host_cursor.h"

static std::vector<uint8_t> shapeMessage(uint64_t hash, uint16_t w, uint16_t h, uint16_t hotX = 0,
                                         uint16_t hotY = 0) {
    std::vector<uint8_t> m(21 + size_t(w) * h * 4, 200);
    m[0] = 4;
    for (int i = 0; i < 8; ++i) m[1 + i] = uint8_t(hash >> (8 * i));
    const uint16_t fields[6] = {w, h, hotX, hotY, 1920, 1080};
    for (int i = 0; i < 6; ++i) {
        m[9 + 2 * i] = uint8_t(fields[i]);
        m[10 + 2 * i] = uint8_t(fields[i] >> 8);
    }
    return m;
}

static bool parses(const std::vector<uint8_t>& m) {
    CursorMessage out;
    return parseCursorMessage(m.data(), m.size(), out);
}

static void testParsing() {
    CursorMessage out;
    assert(!parseCursorMessage(nullptr, 0, out));
    assert(parses({1}) && parses({2}));
    assert(!parses({1, 0}) && !parses({2, 0}) && !parses({0}) && !parses({5}));

    const std::vector<uint8_t> known{3, 1, 2, 3, 4, 5, 6, 7, 8};
    assert(parseCursorMessage(known.data(), known.size(), out) && out.hash == 0x0807060504030201ULL);
    assert(!parses({3, 1}) && !parses({3, 1, 2, 3, 4, 5, 6, 7, 8, 9}));

    const auto big = shapeMessage(9, 256, 256, 255, 255);
    assert(big.size() == 262165);
    assert(parseCursorMessage(big.data(), big.size(), out));
    assert(out.width == 256 && out.height == 256 && out.hotX == 255 && out.srcW == 1920 && out.srcH == 1080);
    assert(out.rgba == big.data() + 21);

    auto m = shapeMessage(1, 4, 4);
    m.push_back(0);
    assert(!parses(m));
    m.resize(m.size() - 2);
    assert(!parses(m));
    m.resize(20);
    assert(!parses(m));
    assert(!parses(shapeMessage(1, 0, 4)) && !parses(shapeMessage(1, 4, 0)));
    assert(!parses(shapeMessage(1, 257, 1)) && !parses(shapeMessage(1, 1, 257)));
    assert(!parses(shapeMessage(1, 4, 4, 4, 0)) && !parses(shapeMessage(1, 4, 4, 0, 4)));

    const std::vector<uint8_t> taken{5, 1, 0xff, 0xff, 0x01, 0x80};
    assert(parseCursorMessage(taken.data(), taken.size(), out) && out.held && out.x == 65535 && out.y == 0x8001);
    assert(parses({5, 0, 0, 0, 0, 0}));
    assert(!parses({5, 1, 0, 0, 0}) && !parses({5, 1, 0, 0, 0, 0, 0}) && !parses({5, 2, 0, 0, 0, 0}));
    // What a newer host says is let through, whatever its size.
    assert(parses({6, 144, 0, 5, 0, 2, 0, 1}) && parses({6}) && parses({77, 1, 2}));
}

static void testState() {
    HostCursor cursor;
    auto send = [&](const std::vector<uint8_t>& m) { return cursor.apply(m.data(), m.size()); };
    auto known = [](uint64_t hash) {
        std::vector<uint8_t> m(9);
        m[0] = 3;
        for (int i = 0; i < 8; ++i) m[1 + i] = uint8_t(hash >> (8 * i));
        return m;
    };
    assert(!cursor.shows(false));
    assert(send({77}) && !cursor.told && send({6, 144, 0, 5, 0, 2, 0, 1}) && cursor.told && !cursor.sync);
    assert(send({1}) && cursor.shows(false) && !cursor.shows(true) && !cursor.shape());

    assert(send(shapeMessage(1, 8, 8)) && cursor.shape()->hash == 1);
    assert(send(shapeMessage(1, 8, 8)) && cursor.shapes.size() == 1);
    assert(send({2}) && !cursor.shows(false));
    assert(send(known(99)) && cursor.active == 1 && !cursor.visible);
    assert(send(known(1)) && cursor.shows(false));

    cursor.forget();
    assert(!cursor.shows(false) && cursor.visible && !cursor.told);
    assert(send({1}) && cursor.shape()->hash == 1);

    for (uint64_t hash = 2; hash <= 33; ++hash) send(shapeMessage(hash, 8, 8));
    assert(cursor.shapes.size() == 32 && !cursor.find(1) && cursor.find(2) && cursor.shape()->hash == 33);
}

static void testHold() {
    HostCursor cursor;
    auto send = [&](const std::vector<uint8_t>& m) { return cursor.apply(m.data(), m.size()); };
    assert(send({5, 1, 1, 0, 2, 0}) && cursor.sync && cursor.held && cursor.atX == 1 && cursor.atY == 2);
    assert(!send({5, 2, 0, 0, 0, 0}) && !send({5, 0}) && cursor.held);
    assert(send({6}) && send({77}) && send({2}) && cursor.held);
    assert(send({5, 0, 3, 0, 4, 0}) && !cursor.held && cursor.atX == 3 && cursor.atY == 4);

    // A channel that drops or starts again holds nothing.
    assert(send({5, 1, 0, 0, 0, 0}) && cursor.held);
    cursor.forget();
    assert(!cursor.held && !cursor.sync);
    assert(send({1}) && cursor.sync && !cursor.held);
}

static void testAutoMouse() {
    HostCursor none, old, open, taken;
    old.sync = open.sync = taken.sync = taken.held = true;
    open.told = taken.told = true;

    AutoMouse desktop{"auto", "desktop"}, game{"auto", "game"}, bare{"auto", nullptr};
    assert(desktop.on && desktop.offered && !desktop.relative(none) && !bare.relative(none));
    assert(game.on && game.relative(none));
    // An older host never says that a program took the pointer.
    assert(game.relative(old) && !desktop.relative(old));
    assert(!game.relative(open) && !desktop.relative(open));
    assert(game.relative(taken) && desktop.relative(taken));

    // Free: fixes the game mode, and the next one goes back to following.
    assert(desktop.toggle(false, open) && !desktop.on);
    assert(!desktop.toggle(true, open) && desktop.on);
    // Taken: fixes the desktop mode.
    assert(!desktop.toggle(true, taken) && !desktop.on);
    assert(desktop.toggle(false, taken) && desktop.on);

    for (const char* mode : {"absolute", "relative", "off", static_cast<const char*>(nullptr)}) {
        AutoMouse fixed{mode, "game"};
        assert(!fixed.on && !fixed.offered);
        assert(fixed.toggle(false, taken) && !fixed.toggle(true, taken) && !fixed.on);
    }
}

static void testPlace() {
    assert(placeInArea(0, 100, 2020) == 100 && placeInArea(65535, 100, 2020) == 2019);
    assert(placeInArea(32768, 0, 1001) == 500 && placeInArea(65535, -1920, 0) == -1);
    assert(placeInArea(65535, 7, 8) == 7 && placeInArea(65535, 7, 7) == 7);
    // The same pixel comes back from the place that a move there reports.
    for (long pixel = 40; pixel < 1320; ++pixel) {
        assert(placeInArea(uint16_t((pixel - 40) * 65535LL / 1279), 40, 1320) == pixel);
    }
}

static CursorShape shapeOf(uint16_t w, uint16_t h, uint16_t hotX, uint16_t hotY, uint16_t srcW,
                           uint16_t srcH) {
    return {1, w, h, hotX, hotY, srcW, srcH, {}};
}

static void testSize() {
    auto same = fitCursor(shapeOf(32, 48, 4, 6, 1920, 1080), 1920, 1080);
    assert(same.width == 32 && same.height == 48 && same.hotX == 4 && same.hotY == 6);
    auto half = fitCursor(shapeOf(32, 48, 4, 6, 1920, 1080), 960, 540);
    assert(half.width == 16 && half.height == 24 && half.hotX == 2 && half.hotY == 3);
    auto small = fitCursor(shapeOf(32, 16, 31, 15, 3840, 2160), 384, 216);
    assert(small.width == 12 && small.height == 6 && small.hotX == 11 && small.hotY == 5);
    auto large = fitCursor(shapeOf(256, 128, 128, 64, 1280, 720), 2560, 1440);
    assert(large.width == 128 && large.height == 64 && large.hotX == 64 && large.hotY == 32);
    auto unknown = fitCursor(shapeOf(32, 32, 0, 0, 0, 0), 960, 540);
    assert(unknown.width == 32 && unknown.height == 32);
    auto thin = fitCursor(shapeOf(1, 256, 0, 255, 1920, 1080), 1920, 1080);
    assert(thin.width == 1 && thin.height == 128 && thin.hotX == 0 && thin.hotY == 127);
}

static void testResampling() {
    // Same size: only the order of the channels changes.
    const uint8_t one[4] = {10, 20, 30, 128};
    assert((resampleCursor(one, 1, 1, 1, 1) == std::vector<uint8_t>{30, 20, 10, 128}));
    // A white pixel beside transparent black stays white when they are averaged or blended.
    const uint8_t edge[8] = {255, 255, 255, 255, 0, 0, 0, 0};
    assert((resampleCursor(edge, 2, 1, 1, 1) == std::vector<uint8_t>{255, 255, 255, 128}));
    const auto grown = resampleCursor(edge, 2, 1, 4, 1);
    assert(grown[0] == 255 && grown[3] == 255);
    assert(grown[4] == 255 && grown[7] > 128 && grown[7] < 255);
    assert(grown[8] == 255 && grown[11] > 0 && grown[11] < 128);
    assert(grown[12] == 0 && grown[15] == 0);
    // Shrinking by a fraction weighs each source pixel by the part it covers.
    const uint8_t three[12] = {90, 90, 90, 255, 30, 30, 30, 255, 90, 90, 90, 255};
    const auto two = resampleCursor(three, 3, 1, 2, 1);
    assert(two[0] == 70 && two[4] == 70 && two[3] == 255 && two[7] == 255);
}

int main() {
    testParsing();
    testState();
    testHold();
    testAutoMouse();
    testPlace();
    testSize();
    testResampling();
    puts("PASS host_cursor_test");
    return 0;
}
