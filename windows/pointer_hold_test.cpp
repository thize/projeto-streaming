// When the pointer belongs to a program. Runs on macOS and Windows.
#undef NDEBUG
#include <cassert>
#include <cstdio>

#include "pointer_hold.h"

static PointerSample hiddenAt(long x, long y, bool fullscreen = false) {
    PointerSample s;
    s.visible = false;
    s.fullscreen = fullscreen;
    s.x = x;
    s.y = y;
    return s;
}

static void testHiddenWithoutBeingTaken() {
    PointerHold hold;
    const PointerSample shown;
    assert(!hold.update(shown, 0));
    // Typing, or a drawing program with a pointer of its own.
    for (int i = 0; i < 100; ++i) assert(!hold.update(hiddenAt(i, i), 1 + i * 0.01) && !hold.held);
    // A window that keeps a visible pointer inside, or a common right click.
    PointerSample s;
    s.clipped = s.turning = s.fullscreen = true;
    assert(!hold.update(s, 10) && !hold.held);
    // A full screen video hides it until it moves.
    assert(!hold.update(hiddenAt(5, 5, true), 11) && !hold.update(hiddenAt(5, 5, true), 60));
    assert(!hold.update(hiddenAt(9, 5, true), 60.01) && !hold.update(hiddenAt(12, 5, true), 60.05));
    assert(!hold.update(shown, 60.06) && !hold.held);
}

static void testTaken() {
    PointerHold hold;
    PointerSample locked = hiddenAt(0, 0);
    locked.clipped = true;
    assert(hold.update(locked, 1) && hold.held && !hold.update(locked, 2));
    assert(hold.update(PointerSample{}, 2.001) && !hold.held);

    // The whole screen is the only clip a full screen game can ask for on a single monitor.
    assert(!hold.update(hiddenAt(5, 5, true), 3) && !hold.update(hiddenAt(6, 5, true), 4));
    assert(!hold.update(hiddenAt(5, 5, true), 4.1) && hold.update(hiddenAt(5, 5, true), 4.16) && hold.held);
    assert(!hold.update(hiddenAt(5, 5, true), 9) && hold.update(PointerSample{}, 9.01) && !hold.held);
}

static void testCameraButton() {
    PointerHold hold;
    PointerSample turning = hiddenAt(0, 0);
    turning.turning = true;
    assert(hold.update(turning, 1) && hold.held);
    assert(!hold.update(hiddenAt(0, 0), 1.5) && hold.held);
    assert(!hold.update(turning, 1.55) && !hold.update(hiddenAt(0, 0), 1.6) && !hold.update(hiddenAt(0, 0), 1.69));
    assert(hold.held && hold.update(hiddenAt(0, 0), 1.71) && !hold.held);
}

int main() {
    testHiddenWithoutBeingTaken();
    testTaken();
    testCameraButton();
    puts("pointer hold ok");
}
