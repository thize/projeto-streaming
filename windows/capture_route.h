#pragma once
#include <optional>
#include <string>

// The index is local to a DXGI enumeration. A restart can change that index
// without changing the GDI display name or its attached monitor interface.
class CaptureRoute {
    std::optional<unsigned> index;
    bool ambiguous = false;
public:
    void consider(unsigned slot, bool attached, bool sameName, bool sameMonitor) {
        if (!attached || !sameName) return;
        if (!sameMonitor || index || slot >= 32) ambiguous = true;
        else index = slot;
    }
    std::optional<unsigned> resolve() const {
        return ambiguous ? std::nullopt : index;
    }
    std::string selector(int fps) const {
        auto slot = resolve();
        if (!slot || fps < 10 || fps > 500) return {};
        return "output_idx=" + std::to_string(*slot) + ":framerate=" +
               std::to_string(fps) + ":draw_mouse=1";
    }
};

// Budget is per outage. A single successful frame during mode negotiation
// must not keep a repeatedly failing graph alive indefinitely.
class CaptureRecovery {
    int attempts = 0;
    int healthy = 0;
    double lastFrame = 0;
public:
    void begin(double now) { healthy = 0; lastFrame = now; }
    bool stalled(double now) const { return now-lastFrame >= 1.0; }
    void received(double now) { lastFrame = now; }
    void submitted(int fps) {
        ++healthy;
        if (healthy == fps*3) {
            attempts = 0;
            healthy = 0;
        }
    }
    bool recheck(int fps) const { return healthy % fps == 0; }
    bool available() const { return attempts < 40; }
    int retry() { return ++attempts; }
};
