// Window-local input plus optional CGEventTap system shortcut capture.
// Desktop sessions use an ordered 24-byte record stream.
#include <array>
#include <atomic>
#include <chrono>
#include <condition_variable>
#include <errno.h>
#include <mutex>
#include <pthread/qos.h>
#include <thread>
#include "MacShortcuts.h"
#include "Scroll.h"
static std::mutex gStdoutMu;

struct AsyncInputWriter {
    static constexpr size_t kCap = 512;
    std::mutex mu;
    std::condition_variable cv;
    std::array<std::array<uint8_t, 24>, kCap> ring{};
    size_t head = 0;
    size_t tail = 0;
    size_t count = 0;
    bool running = false;
    bool stopReq = false;
    std::thread worker;

    void start() {
        std::lock_guard<std::mutex> lk(mu);
        if (running) return;
        head = tail = count = 0;
        stopReq = false;
        running = true;
        worker = std::thread([this]() {
            pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0);
            uint8_t batch[64 * 24];
            for (;;) {
                size_t n = 0;
                {
                    std::unique_lock<std::mutex> lk(mu);
                    cv.wait(lk, [&] { return count > 0 || stopReq; });
                    if (count == 0 && stopReq) break;
                    while (count > 0 && n < 64) {
                        memcpy(batch + n * 24, ring[head].data(), 24);
                        head = (head + 1) % kCap;
                        --count;
                        ++n;
                    }
                }
                const size_t total = n * 24;
                size_t off = 0;
                while (off < total) {
                    ssize_t w = write(STDOUT_FILENO, batch + off, total - off);
                    if (w < 0) {
                        if (errno == EINTR) continue;
                        emitInput = false;
                        return;
                    }
                    if (w == 0) {
                        emitInput = false;
                        return;
                    }
                    off += size_t(w);
                }
            }
        });
    }

    bool enqueue(const uint8_t *p) {
        std::lock_guard<std::mutex> lk(mu);
        if (!running) return false;
        if (count == kCap) {
            // Drop stale heartbeat or overwrite latest slot for continuous mouse move;
            // preserve key/button transitions.
            if (p[4] == 16 && p[5] == 3) return true;
            if (p[4] == 10 && p[15] == 0 && p[18] == 0) {
                size_t last = (tail + kCap - 1) % kCap;
                if (ring[last][4] == 10 && ring[last][15] == 0 && ring[last][18] == 0) {
                    memcpy(ring[last].data(), p, 24);
                    return true;
                }
            }
            head = (head + 1) % kCap;
            --count;
        }
        memcpy(ring[tail].data(), p, 24);
        tail = (tail + 1) % kCap;
        ++count;
        cv.notify_one();
        return true;
    }

    void stop() {
        {
            std::lock_guard<std::mutex> lk(mu);
            if (!running) return;
            stopReq = true;
            cv.notify_all();
        }
        if (worker.joinable()) worker.join();
        std::lock_guard<std::mutex> lk(mu);
        running = false;
        stopReq = false;
        head = tail = count = 0;
    }
};

static AsyncInputWriter gAsyncInputWriter;
static void startAsyncInputWriter() { gAsyncInputWriter.start(); }
static void stopAsyncInputWriter() { gAsyncInputWriter.stop(); }

enum class SysShortcutMode : int {
    Never = 0,
    Fullscreen = 1,
    Always = 2,
};

enum class DesktopKeyKind : int {
    KeyDown = 0,
    KeyUp = 1,
    FlagsChanged = 2,
};

// What the other computer says about itself, in the pointer's channel. An older one says nothing,
// and these stay as Windows ships.
struct HostTraits {
    bool known = false;
    double scale = 1;        // 1.5 with its screen at 150%
    double wheelLines = 3;   // for each notch of a wheel
    double wheelChars = 3;
    bool wheelPages = false; // a whole page for each notch
    bool syncsLocks = false; // understands action 4 of a key packet
};
static HostTraits hostTraits;
static void (*onHostTraitsChanged)() = nullptr;
static bool desktopInput, grabbed, paused, overlayVisible, cursorHidden;
static bool mouseCaptured = false;
static bool relativeMode = false;
static bool cmdAsControl = false;
static bool macShortcuts = false;
// Automatic mode: relative only while the other computer asks for it. autoOffered says the session
// started in it, so the shortcut can come back to it.
static bool autoMouse = false, autoOffered = false;
// False while the system pointer is stuck in place and only its movement arrives.
static bool mouseAssociated = true;
static bool inLiveResize = false;
static bool pendingNonClientActivate = false;
static bool hasVirtualCursor = false;
static CGPoint virtualCursorPt = CGPointZero;
static unsigned swallowMouseUpMask = 0;
static bool gMouseAtExitRegistered = false;
static SysShortcutMode sysShortcutMode = SysShortcutMode::Fullscreen;
static bool sysShortcutOverrideActive = false;
static bool sysShortcutOverrideValue = false;
static void (*onOverlayToggle)() = nullptr;
static void (*onFullscreenToggle)(NSWindow *) = nullptr;
static void (*onMinimizeWindow)(NSWindow *) = nullptr;
static void (*onCursorStateChanged)() = nullptr;
static bool (*isWindowFullscreenFn)(NSWindow *) = nullptr;
static void (*onSysShortcutStateChanged)(NSWindow *) = nullptr;
static bool (*associateMouseFn)(bool associated) = nullptr;
static void (*cursorHideFn)(bool hide) = nullptr;
static void (*warpMouseFn)(CGPoint cgScreenPt) = nullptr;
static bool (*shouldHideOsCursorWhenCapturedFn)() = nullptr;
static void (*onMouseCaptureSync)(NSWindow *window) = nullptr;
// True when the system can keep its own pointer inside the image.
static bool (*canConfinePointerFn)() = nullptr;
static bool (*autoWantsRelativeFn)() = nullptr;
static bool (*hostHoldsPointerFn)() = nullptr;
static bool (*keyboardFocusedFn)() = nullptr;
static bool (*capsLockFn)() = nullptr;
static void (*onToastMessage)(NSString *text, bool persistent) = nullptr;
static void (*onMicChanged)(NSWindow *window) = nullptr;
static NSMenuItem *gSysShortcutMenuItem = nil;
// Relative motion not sent yet. It keeps the fraction of each axis between events.
static double mouseOwed[2];
static void clearMouseOwed() { mouseOwed[0] = mouseOwed[1] = 0; }
// Both axes come from one source. With no unaccelerated movement in the event (older systems,
// synthetic events) the usual deltas are used.
static CGVector mouseMotion(bool raw, CGVector usual, CGVector unaccelerated) {
    return raw && (unaccelerated.dx != 0 || unaccelerated.dy != 0) ? unaccelerated : usual;
}
// With the pointer stuck, the next event adds the distance of a warp to the movement of the mouse.
static CGVector warpedBy = {0, 0};
static CGVector mouseDelta(double dx, double dy) {
    const CGVector motion = CGVectorMake(dx - warpedBy.dx, dy - warpedBy.dy);
    warpedBy = CGVectorMake(0, 0);
    return motion;
}
static void oweMotion(bool raw, double dx, double dy, CGEventRef event) {
    CGVector unaccelerated = CGVectorMake(0, 0);
    if (raw && event) {
        unaccelerated = CGVectorMake(
            CGEventGetDoubleValueField(event, kCGEventUnacceleratedPointerMovementX),
            CGEventGetDoubleValueField(event, kCGEventUnacceleratedPointerMovementY));
    }
    const CGVector motion = mouseMotion(raw, mouseDelta(dx, dy), unaccelerated);
    mouseOwed[0] += motion.dx;
    mouseOwed[1] += motion.dy;
}
static void oweMouse(bool raw, NSEvent *e) { oweMotion(raw, e.deltaX, e.deltaY, e.CGEvent); }

static SysShortcutMode parseSysShortcutMode(const char *v) {
    if (!v) return SysShortcutMode::Fullscreen;
    if (!strcmp(v, "never") || !strcmp(v, "0") || !strcmp(v, "off")) return SysShortcutMode::Never;
    if (!strcmp(v, "always") || !strcmp(v, "1") || !strcmp(v, "on")) return SysShortcutMode::Always;
    return SysShortcutMode::Fullscreen;
}
static bool isWindowInFullscreen(NSWindow *window) {
    if (isWindowFullscreenFn) return isWindowFullscreenFn(window);
    return window && (window.styleMask & NSWindowStyleMaskFullScreen) != 0;
}
static bool shouldCaptureSysShortcuts(NSWindow *window) {
    if (paused) return false;
    if (sysShortcutOverrideActive) return sysShortcutOverrideValue;
    if (sysShortcutMode == SysShortcutMode::Always) return true;
    if (sysShortcutMode == SysShortcutMode::Fullscreen) return isWindowInFullscreen(window);
    return false;
}
static void syncSysShortcutMenu(NSWindow *window) {
    if (gSysShortcutMenuItem) {
        gSysShortcutMenuItem.state = shouldCaptureSysShortcuts(window) ? NSControlStateValueOn : NSControlStateValueOff;
    }
}
static void toggleOverlayState() {
    overlayVisible = !overlayVisible;
    if (onOverlayToggle) onOverlayToggle();
}
static uint32_t padSequence[4];
static __weak GCController *controllers[4];
static bool attached[4];
static void send(const uint8_t *p) {
    if (gAsyncInputWriter.enqueue(p)) return;
    std::lock_guard<std::mutex> guard(gStdoutMu);
    if(write(STDOUT_FILENO,p,24)!=24)emitInput=false;
}
static void report(const uint8_t *p) { if(emitInput)send(p); }
// The host moves at most 512 per axis for each packet.
static int takeMouse(double &owed) {
    const double step = fmax(-512.0, fmin(512.0, trunc(owed)));
    owed -= step;
    return int(step);
}
// Sends the pointer packet, and copies of it while relative motion is still owed.
static void reportPointer(uint8_t *packet, uint32_t &sequence, bool moving) {
    if (!moving) clearMouseOwed();
    for (double &owed : mouseOwed) owed = fmax(-4096.0, fmin(4096.0, owed));
    do {
        posX += takeMouse(mouseOwed[0]);
        posY += takeMouse(mouseOwed[1]);
        uint32_t s = htonl(sequence++), x = htonl(posX), y = htonl(posY);
        memcpy(packet, &s, 4); memcpy(packet + 6, &x, 4); memcpy(packet + 10, &y, 4);
        report(packet);
    } while (fabs(mouseOwed[0]) >= 1 || fabs(mouseOwed[1]) >= 1);
}
static MacShortcuts macKeys;
// A game reads the keys themselves, and Option or Command may be one of its controls.
static bool macShortcutsApply() {
    return cmdAsControl && macShortcuts && !relativeMode && !(hostHoldsPointerFn && hostHoldsPointerFn());
}
static void padsInput(bool active);
static void stopGestures(bool released);
static void keyReport(uint8_t action, uint8_t scan=0, uint8_t value=0) {
    uint8_t p[24]={};
    if(action==2){
        macKeys={};
        stopGestures(true);
    }
    if(action==3&&!macShortcutsApply()){
        MacShortcuts::Strokes loose;
        macKeys.stop(loose);
        for(const KeyStroke &s:loose)keyReport(s.down,s.code);
    }
    p[4]=16;p[5]=action;p[6]=scan;p[7]=value;
    report(p);
}
// The key only toggles, so a computer that already had it on would stay inverted for the session.
// The keyboard itself is asked: the system may never hear of a press that goes to the other computer.
static void syncCapsLock() {
    if(!desktopInput||paused||!hostTraits.syncsLocks||!keyboardFocusedFn||!keyboardFocusedFn())return;
    keyReport(4,1,capsLockFn?capsLockFn():
        (CGEventSourceFlagsState(kCGEventSourceStateHIDSystemState)&kCGEventFlagMaskAlphaShift)!=0);
}
// A text gesture ends where the mouse begins.
static void endTextGesture() {
    for(const KeyStroke &s:macKeys.pointer())keyReport(s.down,s.code);
}
static bool setMouseAssociated(bool associated) {
    if (associateMouseFn) return associateMouseFn(associated);
    return CGAssociateMouseAndMouseCursorPosition(associated) == kCGErrorSuccess;
}
static void setOsCursorHidden(bool hide) {
    if (hide == cursorHidden) return;
    if (cursorHideFn) {
        cursorHideFn(hide);
    } else if (hide) {
        [NSCursor hide];
    } else {
        [NSCursor unhide];
    }
    cursorHidden = hide;
}
static void warpOsCursorToCGPoint(CGPoint pt) {
    if (warpMouseFn) {
        warpMouseFn(pt);
        return;
    }
    if (CGEventRef now = CGEventCreate(nullptr)) {
        const CGPoint from = CGEventGetLocation(now);
        CFRelease(now);
        warpedBy = mouseAssociated ? CGVectorMake(0, 0)
            : CGVectorMake(warpedBy.dx + pt.x - from.x, warpedBy.dy + pt.y - from.y);
    }
    CGWarpMouseCursorPosition(pt);
}
static void showPlayerToast(NSString *text, bool persistent) {
    if (onToastMessage) onToastMessage(text, persistent);
}
static void ensureMouseAtExitSafety() {
    if (gMouseAtExitRegistered) return;
    gMouseAtExitRegistered = true;
    atexit([] {
        if (mouseCaptured) {
            CGAssociateMouseAndMouseCursorPosition(true);
            mouseCaptured = false;
            mouseAssociated = true;
            grabbed = false;
        }
        if (cursorHidden) {
            CGDisplayShowCursor(kCGNullDirectDisplay);
            cursorHidden = false;
        }
    });
}
static CGRect clampBoundsOrFallback(CGRect viewBounds, CGRect imgRect) {
    return (!CGRectIsEmpty(imgRect) && imgRect.size.width >= 1.0 && imgRect.size.height >= 1.0)
        ? imgRect
        : viewBounds;
}
static CGPoint clampPointToRect(CGPoint pt, CGRect rect) {
    if (CGRectIsEmpty(rect)) return pt;
    const double maxX = rect.size.width > 1.0 ? (CGRectGetMaxX(rect) - 0.5) : CGRectGetMinX(rect);
    const double maxY = rect.size.height > 1.0 ? (CGRectGetMaxY(rect) - 0.5) : CGRectGetMinY(rect);
    return CGPointMake(
        fmin(maxX, fmax(CGRectGetMinX(rect), pt.x)),
        fmin(maxY, fmax(CGRectGetMinY(rect), pt.y)));
}
static CGPoint advanceVirtualCursor(CGPoint current, double dx, double dy, CGRect bounds, bool isFlipped) {
    CGPoint next = CGPointMake(current.x + dx, current.y + (isFlipped ? dy : -dy));
    return clampPointToRect(next, bounds);
}
static CGPoint appKitScreenPointToCG(NSPoint nsPt, CGFloat primaryScreenHeight) {
    return CGPointMake(nsPt.x, primaryScreenHeight - nsPt.y);
}
static void syncCapturedCursorHiddenState() {
    if (!mouseCaptured) {
        setOsCursorHidden(false);
        return;
    }
    const bool hide = relativeMode ||
        (shouldHideOsCursorWhenCapturedFn ? shouldHideOsCursorWhenCapturedFn() : true);
    setOsCursorHidden(hide);
}
// The pointer in the session is the system's own, so it keeps the speed, the acceleration and the
// response of this Mac. Only relative mode takes it away.
static bool pointerIsNative() {
    return mouseCaptured && !relativeMode && canConfinePointerFn && canConfinePointerFn();
}
static void setMouseCapturedState(bool capture) {
    if (capture) ensureMouseAtExitSafety();
    const bool before = mouseCaptured;
    mouseCaptured = capture;
    const bool associated = !capture || pointerIsNative();
    if (associated != mouseAssociated) {
        if (!setMouseAssociated(associated)) {
            mouseCaptured = before;
            return;
        }
        mouseAssociated = associated;
        warpedBy = CGVectorMake(0, 0);
    }
    grabbed = mouseCaptured && relativeMode;
    absolute = !relativeMode;
    if (!mouseCaptured) {
        swallowMouseUpMask = 0;
        clearMouseOwed();
    }
    syncCapturedCursorHiddenState();
    if (onCursorStateChanged) onCursorStateChanged();
}
// Buttons held after this event. Only a press adds a bit and only a release removes one: drags
// and moves report the button that started them, so they must not change the state. A click used
// just to capture the mouse stays local until it is released.
static unsigned pointerButtons(unsigned pressed, NSEventType type, NSInteger number) {
    const unsigned bit = number >= 0 && number < 5 ? 1u << unsigned(number) : 0;
    if (type == NSEventTypeLeftMouseDown || type == NSEventTypeRightMouseDown || type == NSEventTypeOtherMouseDown) {
        swallowMouseUpMask &= ~bit;
        pressed |= bit;
    } else if (type == NSEventTypeLeftMouseUp || type == NSEventTypeRightMouseUp || type == NSEventTypeOtherMouseUp) {
        pressed &= ~bit;
    }
    return pressed & 31 & ~swallowMouseUpMask;
}
// An open menu or a window being resized runs the loop in a tracking mode and takes the
// keyboard and mouse events for itself, releases included.
static bool localUiOwnsInput(NSRunLoopMode mode) {
    return mode && ![mode isEqualToString:NSDefaultRunLoopMode];
}
static void setRelativeMouseMode(bool rel, NSWindow *window, bool showToast = false) {
    relativeMode = rel;
    absolute = !relativeMode;
    grabbed = mouseCaptured && relativeMode;
    if (relativeMode) posX = posY = 0;
    clearMouseOwed();
    if (mouseCaptured) {
        setMouseCapturedState(true);
        if (onMouseCaptureSync) onMouseCaptureSync(window);
    }
    if (showToast) {
        showPlayerToast(
            relativeMode
                ? @"Mouse: Jogo (Relativo) · Ctrl+Alt+Shift+M para alternar"
                : @"Mouse: Desktop (Absoluto) · Ctrl+Alt+Shift+M para alternar",
            false);
    }
}
static void inputTitle(NSWindow *window);
static void followHostPointer(NSWindow *window) {
    if (!autoMouse || !autoWantsRelativeFn) return;
    const bool rel = autoWantsRelativeFn();
    if (rel == relativeMode) return;
    setRelativeMouseMode(rel, window);
    if (desktopInput) inputTitle(window);
}
// In automatic mode the shortcut fixes the opposite of what is in use. The next one goes back.
static void toggleMouseMode(NSWindow *window) {
    if (autoOffered && !autoMouse) {
        autoMouse = true;
        followHostPointer(window);
        showPlayerToast(@"Mouse: Automático · Ctrl+Alt+Shift+M para alternar", false);
        return;
    }
    autoMouse = false;
    setRelativeMouseMode(!relativeMode, window, true);
}
static void grabMouse(bool grab) {
    if (grab) {
        relativeMode = true;
        absolute = false;
        setMouseCapturedState(true);
    } else {
        // Release confinement without destroying the user's selected relativeMode!
        setMouseCapturedState(false);
    }
}
// ANSI and ISO positions to PC Set 1. E0 is encoded in the high bit.
// Windows applies its active layout, including dead keys and right Alt.
// Indices 93, 94, 95 map JIS Yen (0x7d), ABNT2 '/' (0x73), and ABNT2 Numpad '.' (0x7e).
static constexpr uint8_t pcScan[128]={
    0x1e,0x1f,0x20,0x21,0x23,0x22,0x2c,0x2d,0x2e,0x2f,0x56,0x30,0x10,0x11,0x12,0x13,
    0x15,0x14,0x02,0x03,0x04,0x05,0x07,0x06,0x0d,0x0a,0x08,0x0c,0x09,0x0b,0x1b,0x18,
    0x16,0x1a,0x17,0x19,0x1c,0x26,0x24,0x28,0x25,0x27,0x2b,0x33,0x35,0x31,0x32,0x34,
    0x0f,0x39,0x29,0x0e,0,0x01,0xdc,0xdb,0x2a,0x3a,0x38,0x1d,0x36,0xb8,0x9d,0,
    0x68,0x53,0,0x37,0,0x4e,0,0x45,0xb0,0xae,0xa0,0xb5,0x9c,0,0x4a,0x69,
    0x6a,0x0d,0x52,0x4f,0x50,0x51,0x4b,0x4c,0x4d,0x47,0x6b,0x48,0x49,0x7d,0x73,0x7e,
    0x3f,0x40,0x41,0x3d,0x42,0x43,0,0x57,0,0x64,0x67,0x65,0,0x44,0xdd,0x58,
    0,0x66,0xd2,0xc7,0xc9,0xd3,0x3e,0xcf,0x3c,0xd1,0x3b,0xcb,0xcd,0xd0,0xc8,0
};
// Trades Command and Control only in what is sent: local shortcuts and the Command chord
// bookkeeping stay on the physical keys.
static uint8_t keyScan(unsigned k) {
    if (cmdAsControl) {
        switch (k) {
            case 54: return pcScan[62];
            case 55: return pcScan[59];
            case 59: return pcScan[55];
            case 62: return pcScan[54];
        }
    }
    return pcScan[k];
}
static bool modifierFlagIsDown(unsigned k, uint64_t flags) {
    if (k < 54 || k > 62 || k == 57) return false;
    static constexpr uint64_t devMasks[] = {0x10,0x08,0x02,0,0x20,0x01,0x04,0x40,0x2000};
    static constexpr uint64_t pairMasks[] = {0x18,0x18,0x06,0,0x60,0x2001,0x06,0x60,0x2001};
    static constexpr uint64_t genMasks[] = {
        NSEventModifierFlagCommand,NSEventModifierFlagCommand,NSEventModifierFlagShift,0,
        NSEventModifierFlagOption,NSEventModifierFlagControl,NSEventModifierFlagShift,
        NSEventModifierFlagOption,NSEventModifierFlagControl
    };
    const unsigned idx = k - 54;
    if ((flags & pairMasks[idx]) != 0) return (flags & devMasks[idx]) != 0;
    return (flags & genMasks[idx]) != 0;
}
// The state goes out at once: the voice has to stop now, not at the next heartbeat.
static void toggleMic(NSWindow *window){
    if(!mic)return;
    muted=!muted;
    if(onMicChanged)onMicChanged(window);
    showPlayerToast(muted?@"Microfone desligado — Ctrl+Alt+Shift+F8 para ligar":
        @"Microfone ligado — Ctrl+Alt+Shift+F8 para silenciar",false);
}
static void inputTitle(NSWindow *window){
    if (!window) return;
    const bool cap = shouldCaptureSysShortcuts(window);
    NSString *voice=mic?(muted?@" · Mic desligado (F8)":@" · Mic ativo (F8)"):@"";
    window.title=paused?[@"Stream · Mouse liberado · Clique na janela ou Ctrl+Alt+Shift+Z para capturar · Q sai" stringByAppendingString:voice]:
        [NSString stringWithFormat:@"Stream · %@ · Atalhos: %@ (K) · Z libera mouse · X tela cheia · M mouse · Q sai%@",
            relativeMode?@"Jogo":@"Desktop",cap?@"Host":@"Mac",voice];
}
static void toggleSysShortcutCapture(NSWindow *window, bool emitReset = true) {
    const bool next = !shouldCaptureSysShortcuts(window);
    sysShortcutOverrideActive = true;
    sysShortcutOverrideValue = next;
    if (emitReset) keyReport(2);
    if (onSysShortcutStateChanged) onSysShortcutStateChanged(window);
    inputTitle(window);
    syncSysShortcutMenu(window);
}
// Watching without touching the keyboard counts as idle for the system. The process only lives
// during the session, so leaving in any way also lets the display sleep again.
static id<NSObject> gAwake = nil;
static void keepDisplayAwake(bool on) {
    if (on == (gAwake != nil)) return;
    if (on) {
        gAwake = [NSProcessInfo.processInfo
            beginActivityWithOptions:NSActivityUserInitiated | NSActivityIdleDisplaySleepDisabled
                              reason:@"Stream: sessão ativa"];
    } else {
        [NSProcessInfo.processInfo endActivity:gAwake];
        gAwake = nil;
    }
}
static void setPausedState(NSWindow *window, bool nextPaused, bool notifyToast = true) {
    paused = nextPaused;
    if (paused) {
        padsInput(false);
        setMouseCapturedState(false);
        if (notifyToast) {
            showPlayerToast(@"Mouse liberado · clique na janela ou pressione Ctrl+Alt+Shift+Z para capturar", true);
        }
    } else {
        pendingNonClientActivate = false;
        if (onMouseCaptureSync) onMouseCaptureSync(window);
        else setMouseCapturedState(true);
        syncCapsLock();
        if (notifyToast) {
            showPlayerToast(@"Mouse capturado · Ctrl+Alt+Shift+Z para liberar", false);
        }
    }
    if (onCursorStateChanged) onCursorStateChanged();
    if (onSysShortcutStateChanged) onSysShortcutStateChanged(window);
    inputTitle(window);
    syncSysShortcutMenu(window);
}
static void resetDesktop(){
    keyReport(2);
    setMouseCapturedState(false);
    if(onCursorStateChanged)onCursorStateChanged();
}
static bool desktopKeyRaw(NSWindow *window, DesktopKeyKind kind, unsigned k, uint64_t flags, bool isRepeat, bool fromTap){
    if(k>=128)return false;
    const uint8_t scan=keyScan(k);
    const uint64_t local=NSEventModifierFlagControl|NSEventModifierFlagOption|NSEventModifierFlagShift;
    if(kind==DesktopKeyKind::KeyDown && (flags&local)==local && !(flags&NSEventModifierFlagCommand) &&
       (k==12||k==6||k==46||k==7||k==3||k==2||k==31||k==40||k==100)){
        if(isRepeat)return true;
        keyReport(2);
        void (^runAction)(void) = ^{
            switch(k){
                case 12: [window close];return;
                case 6:
                    setPausedState(window, !paused, true);
                    return;
                case 46:
                    if(!paused) toggleMouseMode(window);
                    break;
                case 7:
                case 3:
                    if(onFullscreenToggle)onFullscreenToggle(window);
                    else [window toggleFullScreen:nil];
                    break;
                case 2:
                    if (onMinimizeWindow) onMinimizeWindow(window);
                    else [window miniaturize:nil];
                    break;
                case 31: toggleOverlayState();break;
                case 40: toggleSysShortcutCapture(window, false);return;
                case 100: toggleMic(window);break;
                default:return;
            }
            inputTitle(window);
            syncSysShortcutMenu(window);
        };
        if(fromTap) dispatch_async(dispatch_get_main_queue(), runAction);
        else runAction();
        return true;
    }
    if(paused||!scan)return false;
    const bool gestures=macShortcutsApply();
    MacShortcuts::Strokes strokes;
    if(kind==DesktopKeyKind::FlagsChanged){
        if(k==57){
            if(hostTraits.syncsLocks)keyReport(4,1,(flags&NSEventModifierFlagCapsLock)!=0);
            else{keyReport(1,scan);keyReport(0,scan);}
            return true;
        }
        if(k>=54 && k<=62)strokes=macKeys.modifier(k,scan,modifierFlagIsDown(k,flags),fromTap,gestures);
    }else{
        const bool down=kind==DesktopKeyKind::KeyDown;
        // The keypad of a Mac always types numbers.
        if(down&&!isRepeat&&hostTraits.syncsLocks&&(k==65||(k>=82&&k<=92&&k!=90)))keyReport(4,2,2);
        strokes=macKeys.key(k,scan,down,isRepeat,flags&NSEventModifierFlagCommand,fromTap,gestures);
    }
    for(const KeyStroke &s:strokes)keyReport(s.down,s.code);
    return true;
}
static bool desktopKey(NSWindow *window,NSEvent *e){
    DesktopKeyKind kind=DesktopKeyKind::KeyDown;
    if(e.type==NSEventTypeKeyUp)kind=DesktopKeyKind::KeyUp;
    else if(e.type==NSEventTypeFlagsChanged)kind=DesktopKeyKind::FlagsChanged;
    else if(e.type!=NSEventTypeKeyDown)return false;
    const bool isRepeat=(kind!=DesktopKeyKind::FlagsChanged)&&e.isARepeat;
    return desktopKeyRaw(window,kind,e.keyCode,e.modifierFlags,isRepeat,false);
}
static WheelDebt wheelDebt;
static std::chrono::steady_clock::time_point wheelSentAt{};
static void flushWheel(){
    int16_t step[2];
    while(wheelDebt.take(step)){
        wheelSentAt=std::chrono::steady_clock::now();
        uint8_t p[24]={};
        p[4]=17;
        for(int i=0;i<2;i++){
            const uint16_t v=htons(step[i]);
            memcpy(p+5+2*i,&v,2);
        }
        report(p);
    }
}
// At once, unless a packet left less than 2 ms ago.
static void sendWheel(){
    static bool scheduled=false;
    const auto wait=std::chrono::duration_cast<std::chrono::nanoseconds>(
        wheelSentAt+std::chrono::milliseconds(2)-std::chrono::steady_clock::now()).count();
    if(wait<=0){flushWheel();return;}
    if(scheduled)return;
    scheduled=true;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW,wait),dispatch_get_main_queue(),^{
        scheduled=false;
        flushWheel();
    });
}
static GestureOwner scrollOwner,pinchOwner;
// A pinch is the wheel with Control down, as in Windows. This says that we put it down there.
static bool pinchControl=false;
static uint32_t pinchTurn=0;
static void endPinch(){
    ++pinchTurn;
    if(!pinchControl)return;
    flushWheel();
    wheelDebt.clear();
    pinchControl=false;
    // The person may have put down the same key meanwhile.
    if(!macKeys.holds(0x9d))keyReport(0,0x9d);
}
// Whatever is going on has to begin again. released: the host already let go of every key.
static void stopGestures(bool released){
    if(released)pinchControl=false;
    endPinch();
    wheelDebt.clear();
    scrollOwner.ours=pinchOwner.ours=false;
}
static GestureStep gestureStep(NSEventPhase phase,NSEventPhase momentum=NSEventPhaseNone){
    const NSEventPhase begins=NSEventPhaseBegan|NSEventPhaseMayBegin,ends=NSEventPhaseEnded|NSEventPhaseCancelled;
    if(phase!=NSEventPhaseNone)return phase&begins?GestureStep::Begin:phase&ends?GestureStep::End:GestureStep::Move;
    if(momentum!=NSEventPhaseNone)return momentum&ends?GestureStep::Rest:GestureStep::Coast;
    return GestureStep::Loose;
}
// over tells whether the pointer is on the image. It is asked only when a gesture begins.
template<class Over> static void wheel(NSEvent *e,const WheelRate &rate,bool game,Over over){
    const GestureStep step=gestureStep(e.phase,e.momentumPhase);
    if(!scrollOwner.takes(step,grabbed,over))return;
    wheelDebt.play(game);
    if(step==GestureStep::Begin)wheelDebt.begin();
    const double turned[]={e.scrollingDeltaY,-e.scrollingDeltaX},rates[]={rate.vertical,rate.horizontal};
    if(turned[0]==0&&turned[1]==0)return;
    endPinch();
    endTextGesture();
    for(int i=0;i<2;i++){
        if(e.hasPreciseScrollingDeltas)wheelDebt.glide(i,turned[i],rates[i],step>=GestureStep::Coast);
        else wheelDebt.notches(i,turned[i],rates[i]);
    }
    sendWheel();
}
template<class Over> static void pinch(double magnification,NSEventPhase phase,bool game,Over over){
    const GestureStep step=gestureStep(phase);
    const bool ours=pinchOwner.takes(step,grabbed,over)&&!game;
    if(ours&&step==GestureStep::Begin){
        // What was left of a scroll would zoom too.
        scrollOwner.ours=false;
        wheelDebt.clear();
    }
    if(ours&&magnification!=0){
        if(macKeys.holds(0x9d))pinchControl=false;
        else if(!pinchControl&&!macKeys.holds(0x1d)){
            pinchControl=true;
            keyReport(1,0x9d);
        }
        wheelDebt.play(false);
        wheelDebt.add(0,magnification*360);
        sendWheel();
        const uint32_t turn=++pinchTurn;
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW,250*NSEC_PER_MSEC),dispatch_get_main_queue(),^{
            if(pinchTurn==turn)endPinch();
        });
    }
    if(!ours||step==GestureStep::End)endPinch();
}
#import <CoreHaptics/CoreHaptics.h>
#include <sys/socket.h>
static CHHapticEngine *engines[4];
static id<CHHapticPatternPlayer> effects[4];
static uint8_t effectLevels[4][2];
static uint32_t effectRenewals[4];
static void stopFeedback(unsigned slot){
    [effects[slot] stopAtTime:CHHapticTimeImmediate error:nil];
    effects[slot]=nil;
}
// A vibration lasts while the computer keeps sending it.
static void renewFeedback(unsigned slot){
    const uint32_t renewal=++effectRenewals[slot];
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW,500*NSEC_PER_MSEC),dispatch_get_main_queue(),^{
        if(effectRenewals[slot]==renewal)stopFeedback(slot);
    });
}
static void feedbackInput(bool active){
    static const char *value=getenv("STREAM_RUMBLE_FD");
    static int fd=value?atoi(value):-1;
    if(fd<3)return;
    uint8_t event[3];
    for(int n=0;n<32 && recv(fd,event,sizeof(event),MSG_DONTWAIT)==3;n++){
        unsigned slot=event[0];
        if(slot>=4)continue;
        if(!active||!attached[slot]||(!event[1]&&!event[2])){stopFeedback(slot);continue;}
        if(effects[slot]&&effectLevels[slot][0]==event[1]&&effectLevels[slot][1]==event[2]){renewFeedback(slot);continue;}
        stopFeedback(slot);
        if(!engines[slot]){
            engines[slot]=[controllers[slot].haptics createEngineWithLocality:GCHapticsLocalityDefault];
            if(![engines[slot] startAndReturnError:nil]){engines[slot]=nil;continue;}
            __weak CHHapticEngine *engine=engines[slot];
            engines[slot].stoppedHandler=^(CHHapticEngineStoppedReason){
                dispatch_async(dispatch_get_main_queue(),^{
                    if(engines[slot]==engine){engines[slot]=nil;effects[slot]=nil;}
                });
            };
        }
        float low=event[1],high=event[2];
        NSArray *parameters=@[
            [[CHHapticEventParameter alloc] initWithParameterID:CHHapticEventParameterIDHapticIntensity value:fmax(low,high)/255.0],
            [[CHHapticEventParameter alloc] initWithParameterID:CHHapticEventParameterIDHapticSharpness value:high/(high+low)]
        ];
        CHHapticEvent *pulse=[[CHHapticEvent alloc] initWithEventType:CHHapticEventTypeHapticContinuous
            parameters:parameters relativeTime:0 duration:GCHapticDurationInfinite];
        CHHapticPattern *pattern=[[CHHapticPattern alloc] initWithEvents:@[pulse] parameters:@[] error:nil];
        if(!pattern)continue;
        effects[slot]=[engines[slot] createPlayerWithPattern:pattern error:nil];
        if(![effects[slot] startAtTime:CHHapticTimeImmediate error:nil]){effects[slot]=nil;continue;}
        effectLevels[slot][0]=event[1];effectLevels[slot][1]=event[2];
        renewFeedback(slot);
    }
}

// On resume, sample held controls once and rearm each after its own release.
struct PadGate {
    bool resume=false;
    uint32_t blocked=0;
    uint32_t filter(uint32_t held){
        blocked=resume?held:(blocked&held);
        resume=false;
        return held&~blocked;
    }
};
static PadGate padGates[4],simpleGate;
static void simplePad(GCExtendedGamepad *g,uint8_t *packet){
    static __weak GCExtendedGamepad *previous;
    static bool seen=false;
    if(!g){simpleGate.resume=true;return;}
    if(seen&&previous!=g)simpleGate.resume=true;
    previous=g;seen=true;
    float x=g.leftThumbstick.xAxis.value,y=g.leftThumbstick.yAxis.value;
    uint32_t held=(y>.3)|((x<-.3)<<1)|((y<-.3)<<2)|((x>.3)<<3)|
        (g.buttonA.pressed<<4)|(g.buttonX.pressed<<5)|(g.buttonY.pressed<<6)|
        (g.rightTrigger.pressed<<8)|(g.leftTrigger.pressed<<9);
    uint32_t allowed=simpleGate.filter(held);
    packet[5]|=allowed&127;
    packet[15]|=allowed>>8;
    if(!absolute){posX+=(int)(g.rightThumbstick.xAxis.value*12);posY-=(int)(g.rightThumbstick.yAxis.value*12);}
}

// Same timing as access/src/pad.rs. Every change goes at once, except stick and trigger movement,
// grouped in 4 ms. Held controls repeat every 33 ms, a release or a detach has three more copies,
// and an idle controller reports once per second so the host keeps it attached.
struct PadCadence {
    static constexpr double kAxes=.004,kResend=.033,kIdle=1;
    uint8_t sent[13]={};
    double at=0,wake=INFINITY; // wake: when this slot has to be looked at again
    int copies=0;
    static bool held(const uint8_t *state){
        for(int i=1;i<13;i++)if(state[i])return state[0];
        return false;
    }
    bool take(const uint8_t *state,double now){
        if(memcmp(sent,state,13)){
            // Bytes 0 to 2 are the attached flag and the buttons.
            if(!memcmp(sent,state,3)&&now<at+kAxes){wake=at+kAxes;return false;}
            copies=held(state)?0:3;
        }else{
            if(now<wake)return false;
            if(copies)--copies;
        }
        memcpy(sent,state,13);
        at=now;
        wake=held(state)||copies?now+kResend:state[0]?now+kIdle:INFINITY;
        return true;
    }
};
static PadCadence padCadence[4];
static bool padFocus=false;
static dispatch_source_t padTimer;

static void reportPad(unsigned i,double now){
    GCExtendedGamepad *g=controllers[i].extendedGamepad;
    attached[i]=g!=nil;
    uint8_t p[24]={};
    p[4]=7;p[5]=i;p[6]=g!=nil;
    if(g&&padFocus){
        uint16_t buttons=g.dpad.up.pressed|(g.dpad.down.pressed<<1)|(g.dpad.left.pressed<<2)|
            (g.dpad.right.pressed<<3)|(g.buttonMenu.pressed<<4)|(g.buttonOptions.pressed<<5)|
            (g.leftThumbstickButton.pressed<<6)|(g.rightThumbstickButton.pressed<<7)|
            (g.leftShoulder.pressed<<8)|(g.rightShoulder.pressed<<9)|(g.buttonHome.pressed<<10)|
            (g.buttonA.pressed<<12)|(g.buttonB.pressed<<13)|(g.buttonX.pressed<<14)|(g.buttonY.pressed<<15);
        unsigned left=round(g.leftTrigger.value*255),right=round(g.rightTrigger.value*255);
        uint32_t allowed=padGates[i].filter(buttons|((left!=0)<<16)|((right!=0)<<17));
        p[7]=allowed>>8;p[8]=allowed;
        p[9]=(allowed&(1<<16))?left:0;p[10]=(allowed&(1<<17))?right:0;
        float axes[]={g.leftThumbstick.xAxis.value,g.leftThumbstick.yAxis.value,
                      g.rightThumbstick.xAxis.value,g.rightThumbstick.yAxis.value};
        for(int j=0;j<4;j++){
            uint16_t v=htons((int16_t)round(axes[j]*(axes[j]<0?32768:32767)));
            memcpy(p+11+2*j,&v,2);
        }
    }
    if(!padCadence[i].take(p+6,now))return;
    uint32_t seq=htonl(++padSequence[i]);
    memcpy(p,&seq,4);
    report(p);
}

static double padNow(){return NSProcessInfo.processInfo.systemUptime;}
static void armPadTimer(){
    if(!padTimer)return;
    double wake=INFINITY;
    for(auto &c:padCadence)wake=fmin(wake,c.wake);
    dispatch_source_set_timer(padTimer,
        isfinite(wake)?dispatch_time(DISPATCH_TIME_NOW,(int64_t)(fmax(0,wake-padNow())*NSEC_PER_SEC)):DISPATCH_TIME_FOREVER,
        DISPATCH_TIME_FOREVER,NSEC_PER_MSEC);
}
// Without focus the controller stays attached with nothing pressed: switching windows must not
// unplug it from the game. Only the physical controller leaving, or the session ending, does.
static void updatePads(NSArray<GCController *> *list,bool active,double now){
    padFocus=active;
    for(unsigned i=0;i<4;i++){
        GCController *current=controllers[i];
        if(!current||[list indexOfObjectIdenticalTo:current]==NSNotFound||!current.extendedGamepad){
            // A replacement can arrive between two polls. Detach before slot reuse.
            if(current||attached[i])padGates[i].resume=true;
            if(engines[i]){stopFeedback(i);[engines[i] stopWithCompletionHandler:nil];engines[i]=nil;}
            current.extendedGamepad.valueChangedHandler=nil;
            controllers[i]=nil;
            reportPad(i,now);
        }
    }
    // Consume queued vibration while vacated slots are still detached.
    feedbackInput(active);
    for(GCController *pad in list){
        if(!pad.extendedGamepad)continue;
        int slot=-1;
        for(int i=0;i<4;i++){
            if(controllers[i]==pad){slot=-1;break;}
            if(!controllers[i] && slot<0)slot=i;
        }
        if(slot<0)continue;
        controllers[slot]=pad;
        if(!padTimer)continue;
        pad.extendedGamepad.valueChangedHandler=^(GCExtendedGamepad *g,GCControllerElement *){
            if(controllers[slot].extendedGamepad!=g)return;
            reportPad(slot,padNow());
            armPadTimer();
        };
    }
    for(unsigned i=0;i<4;i++){
        if(!active){
            padGates[i].resume=true;
            stopFeedback(i);
        }
        reportPad(i,now);
    }
    armPadTimer();
}

static void startPads(){
    padTimer=dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER,0,0,dispatch_get_main_queue());
    dispatch_source_set_event_handler(padTimer,^{
        const double now=padNow();
        for(unsigned i=0;i<4;i++)reportPad(i,now);
        armPadTimer();
    });
    dispatch_resume(padTimer);
    for(NSNotificationName name in @[GCControllerDidConnectNotification,GCControllerDidDisconnectNotification])
        [NSNotificationCenter.defaultCenter addObserverForName:name object:nil queue:NSOperationQueue.mainQueue
            usingBlock:^(NSNotification *){updatePads(GCController.controllers,padFocus,padNow());}];
    const char *value=getenv("STREAM_RUMBLE_FD");
    const int fd=value?atoi(value):-1;
    if(fd<3)return;
    static dispatch_source_t rumble;
    rumble=dispatch_source_create(DISPATCH_SOURCE_TYPE_READ,fd,0,dispatch_get_main_queue());
    dispatch_source_set_event_handler(rumble,^{
        uint8_t next;
        const ssize_t n=recv(fd,&next,1,MSG_PEEK|MSG_DONTWAIT);
        // A closed socket stays readable forever.
        if(n==0||(n<0&&errno!=EAGAIN&&errno!=EINTR))dispatch_source_cancel(rumble);
        else feedbackInput(padFocus);
    });
    dispatch_resume(rumble);
}
static void padsInput(bool active){
    static const bool enabled=enabledFlag("STREAM_VIRTUAL_PAD");
    if(!enabled)return;
    static dispatch_once_t once;
    dispatch_once(&once,^{startPads();});
    updatePads(GCController.controllers,active,padNow());
}
// Explicit commands for shortcuts intercepted by macOS before the window sees them.
@interface RemoteCommands : NSObject
-(void)sendShortcut:(NSMenuItem*)sender;
-(void)toggleOverlay:(id)sender;
-(void)toggleFullscreen:(id)sender;
-(void)toggleSysShortcuts:(id)sender;
-(void)toggleMousePause:(id)sender;
@end
@implementation RemoteCommands
-(void)toggleOverlay:(id)sender{
    (void)sender;
    toggleOverlayState();
}
-(void)toggleFullscreen:(id)sender{
    (void)sender;
    NSWindow *w = NSApp.keyWindow;
    if(onFullscreenToggle)onFullscreenToggle(w);
    else [w toggleFullScreen:nil];
}
-(void)toggleSysShortcuts:(id)sender{
    (void)sender;
    toggleSysShortcutCapture(NSApp.keyWindow);
}
-(void)toggleMousePause:(id)sender{
    (void)sender;
    keyReport(2);
    setPausedState(NSApp.keyWindow, !paused, true);
}
-(void)sendShortcut:(NSMenuItem*)sender{
    if(!desktopInput||paused||!NSApp.keyWindow)return;
    static constexpr uint8_t commands[][3]={
        {0xdb},{0x38,0x0f},{0xdb,0x0f},{0xdb,0x20},{0xdb,0x13},
        {0x1d,0x2a,0x01},{0x38,0x3e},{0xb7},{0x1d,0x2e},{0x1d,0x2f}
    };
    if(sender.tag<0||sender.tag>=sizeof(commands)/sizeof(commands[0]))return;
    keyReport(2);
    for(uint8_t code:commands[sender.tag])if(code)keyReport(1,code);
    for(int i=2;i>=0;i--)if(commands[sender.tag][i])keyReport(0,commands[sender.tag][i]);
}
@end
static void commandMenu(){
    static RemoteCommands *target=[RemoteCommands new];
    NSMenu *bar=[NSMenu new];
    NSMenu *appMenu=[NSMenu new];
    NSMenuItem *ov=[appMenu addItemWithTitle:@"Overlay de estatísticas  ·  Ctrl+Alt+Shift+O" action:@selector(toggleOverlay:) keyEquivalent:@""];
    ov.target=target;
    NSMenuItem *fs=[appMenu addItemWithTitle:@"Alternar tela cheia  ·  Ctrl+Alt+Shift+X" action:@selector(toggleFullscreen:) keyEquivalent:@""];
    fs.target=target;
    NSMenuItem *mp=[appMenu addItemWithTitle:@"Liberar / capturar mouse  ·  Ctrl+Alt+Shift+Z" action:@selector(toggleMousePause:) keyEquivalent:@""];
    mp.target=target;
    NSMenuItem *sc=[appMenu addItemWithTitle:@"Passar atalhos do sistema ao host  ·  Ctrl+Alt+Shift+K" action:@selector(toggleSysShortcuts:) keyEquivalent:@""];
    sc.target=target;
    gSysShortcutMenuItem=sc;
    syncSysShortcutMenu(NSApp.keyWindow);
    [appMenu addItem:[NSMenuItem separatorItem]];
    [appMenu addItemWithTitle:@"Encerrar transmissão" action:@selector(terminate:) keyEquivalent:@""];
    [bar addItemWithTitle:@"Stream" action:nil keyEquivalent:@""].submenu=appMenu;
    NSMenu *commands=[[NSMenu alloc] initWithTitle:@"Enviar ao Windows"];
    NSArray *names=@[@"Iniciar  ·  Win",@"Trocar janela  ·  Alt+Tab",@"Visão de tarefas  ·  Win+Tab",
       @"Área de trabalho  ·  Win+D",@"Executar  ·  Win+R",@"Gerenciador de tarefas  ·  Ctrl+Shift+Esc",
       @"Fechar janela  ·  Alt+F4",@"Capturar tela  ·  Print Screen",@"Copiar  ·  Ctrl+C",@"Colar  ·  Ctrl+V"];
    for(unsigned i=0;i<names.count;i++){
        NSMenuItem *item=[commands addItemWithTitle:names[i] action:@selector(sendShortcut:) keyEquivalent:@""];
        item.target=target;item.tag=i;
    }
    [bar addItemWithTitle:commands.title action:nil keyEquivalent:@""].submenu=commands;
    NSApp.mainMenu=bar;
}
