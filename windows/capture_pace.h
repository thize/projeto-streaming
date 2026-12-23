#pragma once
#include <algorithm>
#include <cstddef>

// When the next changed picture may be captured. Times are in seconds.
// A source near the requested rate is taken as it arrives, at least 90% of a period after the
// last capture. A faster one follows a fixed clock, or the leftover frames make uneven gaps.
class CapturePace {
public:
    static constexpr double kEarly = 0.0015;

    CapturePace(double fps, double monitorHz) : fps_(fps), period_(1.0 / fps), hz_(monitorHz) { choose(); }

    void setFps(double fps) {
        fps_ = fps;
        period_ = 1.0 / fps;
        choose();
    }

    // Pictures the source presented up to `at`, to measure its real cadence.
    void presented(double at, unsigned frames) {
        if (start_ <= 0) {
            start_ = at;
            return;
        }
        count_ += frames;
        if (at - start_ < 0.5) return;
        cadence_ = count_ / (at - start_);
        start_ = at;
        count_ = 0;
        choose();
    }
    bool phased() const { return phased_; }
    // `minimum` is the share of a period to leave after `lastCapture` while not on the fixed clock.
    double dueAt(double lastCapture, double minimum) const {
        return phased_ ? next_ - kEarly : lastCapture + minimum * period_;
    }
    void captured(double at) {
        // An early capture, such as a forced keyframe, leaves the clock alone.
        if (!phased_ || at < next_ - kEarly) return;
        next_ = at - next_ > period_ ? at + period_ : next_ + period_;
    }

private:
    void choose() {
        const double source = cadence_ > hz_ ? cadence_ : hz_;
        const bool faster = source > fps_ * (phased_ ? 1.05 : 1.10);
        if (faster && !phased_) next_ = 0;
        phased_ = faster;
    }
    double fps_, period_, hz_;
    double cadence_ = 0, start_ = 0, next_ = 0;
    unsigned count_ = 0;
    bool phased_ = false;
};

// An encoder at its lowest quality can still make more than was asked. Fewer pictures per second
// are then the only way down: each step halves them, never below 15.
class RateFloor {
public:
    explicit RateFloor(int fps) : fps_(fps) {}

    double fps() const { return double(fps_) / step_; }

    // One encoded picture. True when the pictures per second change.
    bool encoded(double at, size_t bytes, bool keyframe, int kbps) {
        if (start_ <= 0) start_ = at;
        asked_ = std::max(asked_, kbps);
        // A keyframe is large at any rate.
        if (!keyframe) {
            kbits_ += bytes * 8 / 1000.0;
            ++pictures_;
        }
        const double elapsed = at - start_;
        if (elapsed < 0.5) return false;
        const double made = kbits_ / elapsed, each = pictures_ ? kbits_ / pictures_ : 0;
        const int before = step_;
        if (pictures_ >= 3) {
            if (made > 1.25 * asked_) {
                calm_ = 0;
                if (fps_ / (step_ * 2) >= 15) step_ *= 2;
            } else if (step_ > 1 && each * fps_ / (step_ / 2) <= 1.1 * kbps) {
                // Room for twice the pictures, for a whole second.
                if (++calm_ >= 2) {
                    step_ /= 2;
                    calm_ = 0;
                }
            } else {
                calm_ = 0;
            }
        }
        start_ = at;
        kbits_ = 0;
        pictures_ = asked_ = 0;
        return step_ != before;
    }

private:
    int fps_, step_ = 1, calm_ = 0, pictures_ = 0, asked_ = 0;
    double start_ = 0, kbits_ = 0;
};
