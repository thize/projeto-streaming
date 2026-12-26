#pragma once
// When a program takes the pointer for itself, the viewer has to send movement instead of a place.
// Hiding it is not enough: typing, videos and drawing programs hide it too.
struct PointerSample {
    bool visible = true;
    bool clipped = false;    // kept inside a part of the desktop
    bool turning = false;    // right or middle button down, as cameras use
    bool fullscreen = false; // the program in front covers the screen
    long x = 0, y = 0;
};

struct PointerHold {
    static constexpr double kRelease = 0.1;
    // A video shows the pointer again as soon as it moves. A game does not.
    static constexpr double kIgnored = 0.15;
    bool held = false;
    bool hidden = false;
    long x = 0, y = 0;
    double movedAt = -1, freeSince = -1;

    // True when the state changed. A pointer that shows up is given back at once.
    bool update(const PointerSample& s, double now) {
        if (s.visible || !hidden) {
            hidden = !s.visible;
            x = s.x;
            y = s.y;
            movedAt = -1;
        } else if (movedAt < 0 && (s.x != x || s.y != y)) {
            movedAt = now;
        }
        const bool ignored = s.fullscreen && (held || (movedAt >= 0 && now - movedAt >= kIgnored));
        if (hidden && (s.clipped || s.turning || ignored)) {
            freeSince = -1;
            if (held) return false;
            held = true;
            return true;
        }
        if (!held) return false;
        if (freeSince < 0) freeSince = now;
        if (hidden && now - freeSince < kRelease) return false;
        held = false;
        freeSince = -1;
        return true;
    }
};
