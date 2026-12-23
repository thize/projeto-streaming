#undef NDEBUG
#include "capture_pace.h"
#include <algorithm>
#include <cassert>
#include <cstdio>

struct Result {
    double fps, longestMs;
    bool phased;
};

// The capture loop in 0.1 ms steps: a presented picture stays pending until it is due.
static Result run(double sourceHz, double monitorHz, int fps) {
    CapturePace pace(fps, monitorHz);
    const double step = 0.0001, length = 20;
    double present = 1, last = 0, first = 0, longest = 0;
    int captures = 0, presents = 0;
    bool pending = false;
    for (double now = 1; now < 1 + length; now += step) {
        if (now >= present) {
            pace.presented(now, 1);
            pending = true;
            // Up to 0.4 ms of jitter, without drifting from the source clock.
            ++presents;
            present = 1 + presents / sourceHz + (presents * 7 % 5) * 0.0001;
        }
        if (pending && now >= pace.dueAt(last, 0.90)) {
            pace.captured(now);
            // The first second is left for the cadence to be measured.
            if (now >= 2) {
                if (captures++ == 0) first = now;
                else longest = std::max(longest, now - last);
            }
            last = now;
            pending = false;
        }
    }
    return {(captures - 1) / (last - first), longest * 1000, pace.phased()};
}

static void check(double sourceHz, double monitorHz, bool phased) {
    const Result r = run(sourceHz, monitorHz, 60);
    printf("source %.0f Hz, monitor %.0f Hz -> 60: %.2f fps, longest %.2f ms, %s\n",
           sourceHz, monitorHz, r.fps, r.longestMs, r.phased ? "fixed clock" : "as it arrives");
    assert(r.phased == phased);
    assert(r.fps >= 59.5 && r.fps <= 60.5);
    // One period plus at most one source frame.
    assert(r.longestMs <= 1000.0 / 60 + 1000.0 / sourceHz);
}

// An encoder that never makes a picture smaller than `least` kbit. Returns the settled rate.
static double settle(RateFloor& floor, double& at, double least, int kbps, double seconds) {
    const double end = at + seconds;
    double made = 0, since = end - 2;
    while (at < end) {
        at += 1 / floor.fps();
        const double kbits = std::max(least, kbps / 60.0);
        floor.encoded(at, size_t(kbits * 1000 / 8), false, kbps);
        if (at >= since) made += kbits;
    }
    return made / 2;
}

static void checkFloor() {
    RateFloor floor(60);
    double at = 1;
    settle(floor, at, 108, 20000, 5);
    assert(floor.fps() == 60);
    // 6.5 Mbps is the least at 60 fps. The rate asked is reached with fewer pictures.
    assert(settle(floor, at, 108, 4000, 5) <= 4000 * 1.1 && floor.fps() == 30);
    settle(floor, at, 108, 2000, 5);
    assert(floor.fps() == 15);
    settle(floor, at, 108, 500, 5);
    assert(floor.fps() == 15);
    settle(floor, at, 108, 20000, 5);
    assert(floor.fps() == 60);
    // A simpler picture needs no sacrifice.
    settle(floor, at, 108, 4000, 5);
    settle(floor, at, 10, 4000, 5);
    assert(floor.fps() == 60);
    // A few large pictures in a scene change are not a floor, nor is a keyframe.
    for (int i = 0; i < 120; ++i)
        assert(!floor.encoded(at += 1.0 / 60, i % 40 < 4 ? 20000 : 6000, false, 4000));
    assert(!floor.encoded(at += 1.0 / 60, 2000000, true, 4000));
    for (int i = 0; i < 60; ++i) assert(!floor.encoded(at += 1.0 / 60, 8000, false, 4000));
}

int main() {
    checkFloor();
    check(60, 60, false);
    check(120, 120, true);
    check(144, 144, true);
    check(165, 165, true);
    // Unknown monitor rate: the measured cadence decides.
    check(144, 0, true);
    check(60, 0, false);

    // The same interval as before while the source is near the requested rate.
    CapturePace near(60, 60);
    assert(near.dueAt(5, 0.90) == 5 + 0.90 * (1.0 / 60));

    // Enters above 110% and leaves below 105%.
    CapturePace pace(60, 0);
    double at = 1;
    auto feed = [&](double hz) {
        for (int i = 0; i < 200; ++i) pace.presented(at += 1 / hz, 1);
    };
    feed(64);
    assert(!pace.phased());
    feed(70);
    assert(pace.phased());
    feed(64);
    assert(pace.phased());
    feed(61);
    assert(!pace.phased());

    // A late frame restarts the clock from itself.
    CapturePace clock(60, 120);
    clock.captured(10);
    assert(clock.dueAt(10, 0.90) == 10 + 1.0 / 60 - CapturePace::kEarly);
    clock.captured(10.5);
    assert(clock.dueAt(10.5, 0.90) == 10.5 + 1.0 / 60 - CapturePace::kEarly);
    puts("PASS capture_pace_test");
}
