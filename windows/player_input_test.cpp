// Pure unit tests for Windows mouse capture, single-cursor confinement,
// Ctrl+Alt+Shift+Z release/recapture, Win32 lifecycle, and system shortcut passthrough.
// Zero OS hooks installed, zero cursor mutations, and zero input injected into Windows.
#define NOMINMAX
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <algorithm>
#include <array>
#include <cassert>
#include <chrono>
#include <cstdio>
#include <cstring>
#include <fcntl.h>
#include <io.h>
#include <stdexcept>
#include <string>
#include <utility>
#include <vector>

using Clock = std::chrono::steady_clock;

struct StubMetrics {
    int toggles = 0;
    void toggle(HWND) { ++toggles; }
};
static StubMetrics metrics;

#include "player_input.h"

struct MockWin32 {
    bool foreground = true;
    bool minimized = false;
    RECT clientRect{0, 0, 1920, 1080};
    POINT screenOrigin{100, 50};
    RECT virtualScreen{0, 0, 3840, 2160};
    bool clipActive = false;
    RECT currentClip{0, 0, 3840, 2160};
    int clipSetCount = 0;
    int clipNullCount = 0;
    bool cursorVisible = true;
    int cursorShowCount = 0;
    int cursorHideCount = 0;
    bool rawInputOn = false;
    int rawInputEnableCount = 0;
    int rawInputDisableCount = 0;
    int releaseCaptureCount = 0;
    std::wstring lastTitle;
    std::wstring lastToast;
    bool lastToastPersistent = false;
    int toastCount = 0;
    bool heldCtrl = false;
    bool heldAlt = false;
    bool heldShift = false;
    bool heldWin = false;
    std::vector<std::pair<unsigned char, unsigned char>> keyPackets;
    std::vector<std::array<unsigned char, 24>> mousePackets;
    std::vector<WPARAM> actions;

    void reset() {
        *this = MockWin32{};
    }
};

static MockWin32 gMock;

static bool mockForeground(HWND) { return gMock.foreground; }
static bool mockMinimized(HWND) { return gMock.minimized; }
static bool mockClientRect(HWND, RECT* r) {
    *r = gMock.clientRect;
    return true;
}
static bool mockClientToScreen(HWND, POINT* pt) {
    pt->x += gMock.screenOrigin.x;
    pt->y += gMock.screenOrigin.y;
    return true;
}
static RECT mockVirtualScreen() { return gMock.virtualScreen; }
static bool mockClipCursor(const RECT* r) {
    if (r) {
        gMock.clipActive = true;
        gMock.currentClip = *r;
        ++gMock.clipSetCount;
    } else {
        gMock.clipActive = false;
        gMock.currentClip = gMock.virtualScreen;
        ++gMock.clipNullCount;
    }
    return true;
}
static bool mockGetClipCursor(RECT* r) {
    *r = gMock.currentClip;
    return true;
}
static void mockCursorVisible(bool visible) {
    gMock.cursorVisible = visible;
    if (visible) ++gMock.cursorShowCount;
    else ++gMock.cursorHideCount;
}
static bool mockRawInput(HWND, bool on) {
    gMock.rawInputOn = on;
    if (on) ++gMock.rawInputEnableCount;
    else ++gMock.rawInputDisableCount;
    return true;
}
static void mockReleaseCapture() { ++gMock.releaseCaptureCount; }
static void mockTitleSink(HWND, const wchar_t* text) { gMock.lastTitle = text ? text : L""; }
static void mockToastSink(HWND, const wchar_t* text, bool persistent) {
    gMock.lastToast = text ? text : L"";
    gMock.lastToastPersistent = persistent;
    ++gMock.toastCount;
}
static bool mockAsyncKeyDown(int vk) {
    if (vk == VK_CONTROL || vk == VK_LCONTROL || vk == VK_RCONTROL) return gMock.heldCtrl;
    if (vk == VK_MENU || vk == VK_LMENU || vk == VK_RMENU) return gMock.heldAlt;
    if (vk == VK_SHIFT || vk == VK_LSHIFT || vk == VK_RSHIFT) return gMock.heldShift;
    if (vk == VK_LWIN || vk == VK_RWIN) return gMock.heldWin;
    return false;
}
static void mockPacketSink(const unsigned char p[24]) {
    if (p[4] == 16) {
        gMock.keyPackets.emplace_back(p[5], p[6]);
    } else if (p[4] == 10) {
        std::array<unsigned char, 24> arr{};
        std::memcpy(arr.data(), p, 24);
        gMock.mousePackets.push_back(arr);
    }
}
static void mockActionSink(WPARAM act) {
    gMock.actions.push_back(act);
}

static std::vector<std::array<uint64_t, 3>> gShapes;
static bool gPointerOver = true;
static void mockCursorShape(uint64_t hash, int w, int h) { gShapes.push_back({hash, uint64_t(w), uint64_t(h)}); }
static bool mockPointerOver(HWND) { return gPointerOver; }

static bool rectEq(const RECT& a, LONG l, LONG t, LONG r, LONG b) {
    return a.left == l && a.top == t && a.right == r && a.bottom == b;
}

static LPARAM makeKeyLParam(unsigned scan, bool ext = false, bool repeat = false) {
    LPARAM lp = (LPARAM(scan & 0x7Fu) << 16);
    if (ext) lp |= (1L << 24);
    if (repeat) lp |= (1L << 30);
    return lp;
}

static void bindMock(PlayerInput& in, bool bindActionSink = false) {
    in.installOsHook = false;
    in.foregroundCheckFn = mockForeground;
    in.minimizedCheckFn = mockMinimized;
    in.clientRectFn = mockClientRect;
    in.clientToScreenFn = mockClientToScreen;
    in.virtualScreenFn = mockVirtualScreen;
    in.clipCursorFn = mockClipCursor;
    in.getClipCursorFn = mockGetClipCursor;
    in.cursorVisibleFn = mockCursorVisible;
    in.cursorShapeFn = mockCursorShape;
    in.pointerOverClientFn = mockPointerOver;
    in.rawInputFn = mockRawInput;
    in.releaseCaptureFn = mockReleaseCapture;
    in.titleSinkFn = mockTitleSink;
    in.toastSinkFn = mockToastSink;
    in.asyncKeyDownFn = mockAsyncKeyDown;
    in.packetSinkFn = mockPacketSink;
    in.actionSinkFn = bindActionSink ? mockActionSink : nullptr;
}

static void testExistingSysShortcuts() {
    // 1. parseSysShortcutMode
    assert(parseSysShortcutMode(nullptr) == SysShortcutMode::Fullscreen);
    assert(parseSysShortcutMode("") == SysShortcutMode::Fullscreen);
    assert(parseSysShortcutMode("fullscreen") == SysShortcutMode::Fullscreen);
    assert(parseSysShortcutMode("unknown") == SysShortcutMode::Fullscreen);
    assert(parseSysShortcutMode("never") == SysShortcutMode::Never);
    assert(parseSysShortcutMode("0") == SysShortcutMode::Never);
    assert(parseSysShortcutMode("off") == SysShortcutMode::Never);
    assert(parseSysShortcutMode("always") == SysShortcutMode::Always);
    assert(parseSysShortcutMode("1") == SysShortcutMode::Always);
    assert(parseSysShortcutMode("on") == SysShortcutMode::Always);

    // 2. resolveHookScanCode
    assert(resolveHookScanCode(VK_LWIN, 0x5B, LLKHF_EXTENDED) == 0xDB);
    assert(resolveHookScanCode(VK_RWIN, 0x5C, LLKHF_EXTENDED) == 0xDC);
    assert(resolveHookScanCode(VK_SNAPSHOT, 0x37, LLKHF_EXTENDED) == 0xB7);
    assert(resolveHookScanCode(VK_SNAPSHOT, 0x54, 0) == 0xB7);
    assert(resolveHookScanCode(VK_RSHIFT, 0x36, LLKHF_EXTENDED) == 0x36); // never extended
    assert(resolveHookScanCode(VK_LSHIFT, 0x2A, 0) == 0x2A);
    assert(resolveHookScanCode(VK_LCONTROL, 0x21D, 0) == 0); // fake AltGr LCtrl filtered
    assert(resolveHookScanCode(VK_RMENU, 0x38, LLKHF_EXTENDED) == 0xB8);
    assert(resolveHookScanCode(0xC1, 0x73, 0) == 0x73); // ABNT2 '/' (VK_ABNT_C1)
    assert(resolveHookScanCode(0xC2, 0x7E, 0) == 0x7E); // ABNT2 numpad '.' (VK_ABNT_C2)
    assert(resolveHookScanCode(VK_PAUSE, 0x45, 0) == 0x45);
    assert(resolveHookScanCode(VK_TAB, 0x0F, 0) == 0x0F);

    // 3. shouldCaptureSysShortcuts matrix
    gMock.reset();
    PlayerInput in;
    bindMock(in, true);
    in.desktop = true;
    in.readyState.store(true);
    in.focusedState.store(true);
    in.targetHwnd.store(reinterpret_cast<HWND>(1));

    in.sysShortcutMode = SysShortcutMode::Never;
    in.fullscreenState.store(false);
    assert(!in.shouldCaptureSysShortcuts());
    in.fullscreenState.store(true);
    assert(!in.shouldCaptureSysShortcuts());

    in.sysShortcutMode = SysShortcutMode::Fullscreen;
    in.fullscreenState.store(false);
    assert(!in.shouldCaptureSysShortcuts());
    in.fullscreenState.store(true);
    assert(in.shouldCaptureSysShortcuts());

    in.sysShortcutMode = SysShortcutMode::Always;
    in.fullscreenState.store(false);
    assert(in.shouldCaptureSysShortcuts());
    in.pausedState.store(true);
    assert(!in.shouldCaptureSysShortcuts());
    in.pausedState.store(false);
    assert(in.shouldCaptureSysShortcuts());

    // Live override via handleLocalAction(ActToggleSysShortcuts)
    in.handleLocalAction(nullptr, ActToggleSysShortcuts);
    assert(in.overrideActive.load() && !in.overrideValue.load());
    assert(!in.shouldCaptureSysShortcuts());
    in.handleLocalAction(nullptr, ActToggleSysShortcuts);
    assert(in.overrideActive.load() && in.overrideValue.load());
    assert(in.shouldCaptureSysShortcuts());

    // 4. processLowLevelKey passes through when inactive
    in.overrideActive.store(false);
    in.sysShortcutMode = SysShortcutMode::Fullscreen;
    in.fullscreenState.store(false);
    gMock.keyPackets.clear();
    gMock.actions.clear();
    assert(!in.processLowLevelKey(VK_LMENU, 0x38, 0, true));
    assert(!in.processLowLevelKey(VK_TAB, 0x0F, 0, true));
    assert(gMock.keyPackets.empty());

    in.fullscreenState.store(true);
    gMock.foreground = false;
    assert(!in.processLowLevelKey(VK_LWIN, 0x5B, LLKHF_EXTENDED, true));
    assert(gMock.keyPackets.empty());

    gMock.foreground = true;
    in.pausedState.store(true);
    assert(!in.processLowLevelKey(VK_LWIN, 0x5B, LLKHF_EXTENDED, true));
    assert(gMock.keyPackets.empty());
    in.pausedState.store(false);

    // 5. Unmatched KeyUp passes through without swallowing
    assert(!in.processLowLevelKey(VK_LMENU, 0x38, 0, false));
    assert(gMock.keyPackets.empty());

    // 6. System shortcuts swallowed and forwarded when active
    gMock.keyPackets.clear();
    assert(in.processLowLevelKey(VK_LMENU, 0x38, 0, true));
    assert(in.processLowLevelKey(VK_TAB, 0x0F, 0, true));
    assert(in.processLowLevelKey(VK_TAB, 0x0F, 0, false));
    assert(in.processLowLevelKey(VK_LMENU, 0x38, 0, false));
    assert((gMock.keyPackets == std::vector<std::pair<unsigned char, unsigned char>>{
        {1, 0x38}, {1, 0x0F}, {0, 0x0F}, {0, 0x38}
    }));

    gMock.keyPackets.clear();
    assert(in.processLowLevelKey(VK_LWIN, 0x5B, LLKHF_EXTENDED, true));
    assert(in.processLowLevelKey('D', 0x20, 0, true));
    assert(in.processLowLevelKey('D', 0x20, 0, false));
    assert(in.processLowLevelKey('L', 0x26, 0, true));
    assert(in.processLowLevelKey('L', 0x26, 0, false));
    assert(in.processLowLevelKey(VK_LWIN, 0x5B, LLKHF_EXTENDED, false));
    assert(in.processLowLevelKey(VK_LCONTROL, 0x1D, 0, true));
    assert(in.processLowLevelKey(VK_LSHIFT, 0x2A, 0, true));
    assert(in.processLowLevelKey(VK_ESCAPE, 0x01, 0, true));
    assert(in.processLowLevelKey(VK_ESCAPE, 0x01, 0, false));
    assert(in.processLowLevelKey(VK_LSHIFT, 0x2A, 0, false));
    assert(in.processLowLevelKey(VK_LCONTROL, 0x1D, 0, false));
    assert(in.processLowLevelKey(VK_SNAPSHOT, 0x37, LLKHF_EXTENDED, true));
    assert(in.processLowLevelKey(VK_SNAPSHOT, 0x37, LLKHF_EXTENDED, false));
    assert((gMock.keyPackets == std::vector<std::pair<unsigned char, unsigned char>>{
        {1, 0xDB}, {1, 0x20}, {0, 0x20}, {1, 0x26}, {0, 0x26}, {0, 0xDB},
        {1, 0x1D}, {1, 0x2A}, {1, 0x01}, {0, 0x01}, {0, 0x2A}, {0, 0x1D},
        {1, 0xB7}, {0, 0xB7}
    }));

    // 7. Fake AltGr filtered silently
    gMock.keyPackets.clear();
    assert(in.processLowLevelKey(VK_LCONTROL, 0x21D, 0, true));
    assert(in.processLowLevelKey(VK_RMENU, 0x38, LLKHF_EXTENDED, true));
    assert(in.processLowLevelKey(VK_LCONTROL, 0x21D, 0, false));
    assert(in.processLowLevelKey(VK_RMENU, 0x38, LLKHF_EXTENDED, false));
    assert((gMock.keyPackets == std::vector<std::pair<unsigned char, unsigned char>>{
        {1, 0xB8}, {0, 0xB8}
    }));

    // 8. Emergency hotkeys via internal llMods
    gMock.keyPackets.clear();
    gMock.actions.clear();
    assert(in.processLowLevelKey(VK_LCONTROL, 0x1D, 0, true));
    assert(in.processLowLevelKey(VK_LMENU, 0x38, 0, true));
    assert(in.processLowLevelKey(VK_LSHIFT, 0x2A, 0, true));
    gMock.keyPackets.clear();
    assert(in.processLowLevelKey('Q', 0x10, 0, true));
    assert(in.processLowLevelKey('Q', 0x10, 0, true));
    assert(in.processLowLevelKey('Q', 0x10, 0, false));
    assert((gMock.keyPackets == std::vector<std::pair<unsigned char, unsigned char>>{{2, 0}}));
    assert((gMock.actions == std::vector<WPARAM>{ActQuit}));

    gMock.keyPackets.clear();
    gMock.actions.clear();
    assert(in.processLowLevelKey('X', 0x2D, 0, true));
    assert(in.processLowLevelKey('X', 0x2D, 0, false));
    assert((gMock.keyPackets == std::vector<std::pair<unsigned char, unsigned char>>{{2, 0}}));
    assert((gMock.actions == std::vector<WPARAM>{ActFullscreen}));

    gMock.keyPackets.clear();
    gMock.actions.clear();
    assert(in.processLowLevelKey('Z', 0x2C, 0, true));
    assert(in.processLowLevelKey('Z', 0x2C, 0, false));
    assert((gMock.keyPackets == std::vector<std::pair<unsigned char, unsigned char>>{{2, 0}}));
    assert((gMock.actions == std::vector<WPARAM>{ActTogglePause}));

    gMock.keyPackets.clear();
    gMock.actions.clear();
    assert(in.processLowLevelKey('K', 0x25, 0, true));
    assert(in.processLowLevelKey('K', 0x25, 0, false));
    assert(in.processLowLevelKey(VK_LSHIFT, 0x2A, 0, false));
    assert(in.processLowLevelKey(VK_LMENU, 0x38, 0, false));
    assert(in.processLowLevelKey(VK_LCONTROL, 0x1D, 0, false));
    assert((gMock.keyPackets == std::vector<std::pair<unsigned char, unsigned char>>{{2, 0}}));
    assert((gMock.actions == std::vector<WPARAM>{ActToggleSysShortcuts}));
}

// Scenario 1: Auto-capture & cursor hiding at init() in Desktop (absolute) mode
static void testScenario1_InitDesktopAbsolute() {
    gMock.reset();
    HWND h = reinterpret_cast<HWND>(101);
    PlayerInput in;
    bindMock(in);
    in.desktop = true;
    in.enabled = true;
    in.relativeMode = false;
    in.absolute = true;

    in.init(h);

    assert(in.ready);
    assert(in.mouseCaptured);
    assert(in.grabbed);
    assert(!in.relativeMode);
    assert(in.absolute);
    assert(gMock.clipActive);
    assert(rectEq(gMock.currentClip, 100, 50, 2020, 1130));
    assert(!gMock.cursorVisible);
    assert(in.cursorHidden);
    assert(in.shouldHideCursor(HTCLIENT));
    assert(!in.shouldHideCursor(HTCAPTION));
    assert(!in.rawInputActive);
    assert(!gMock.rawInputOn);
}

// Scenario 2: Auto-capture & cursor hiding + raw input at init() in Game (relative) mode
static void testScenario2_InitGameRelative() {
    gMock.reset();
    HWND h = reinterpret_cast<HWND>(102);
    PlayerInput in;
    bindMock(in);
    in.desktop = true;
    in.enabled = true;
    in.relativeMode = true;
    in.absolute = false;

    in.init(h);

    assert(in.mouseCaptured);
    assert(in.relativeMode);
    assert(!in.absolute);
    assert(gMock.clipActive);
    assert(rectEq(gMock.currentClip, 100, 50, 2020, 1130));
    assert(!gMock.cursorVisible);
    assert(in.cursorHidden);
    assert(in.shouldHideCursor(HTCLIENT));
    assert(in.rawInputActive);
    assert(gMock.rawInputOn);
    assert(gMock.rawInputEnableCount == 1);
}

// Scenario 3: Letterbox videoArea ∩ clientRect clipping & empty videoArea fallback
static void testScenario3_LetterboxAndFallback() {
    gMock.reset();
    gMock.clientRect = RECT{0, 0, 1920, 1080};
    gMock.screenOrigin = POINT{100, 50};
    gMock.virtualScreen = RECT{0, 0, 3840, 2160};
    HWND h = reinterpret_cast<HWND>(103);

    PlayerInput in;
    bindMock(in);
    in.desktop = true;
    in.enabled = true;
    in.relativeMode = false;
    in.videoArea = RECT{0, 0, 0, 0};
    in.init(h);

    // Empty videoArea -> falls back to full clientRect
    assert(gMock.clipActive);
    assert(rectEq(gMock.currentClip, 100, 50, 2020, 1130));

    // Letterbox videoArea inside clientRect -> clipped strictly to videoArea
    in.setVideoArea(h, RECT{0, 90, 1920, 990});
    assert(rectEq(gMock.currentClip, 100, 140, 2020, 1040));

    // Oversized videoArea -> intersected with clientRect
    in.setVideoArea(h, RECT{-40, -20, 2500, 1500});
    assert(rectEq(gMock.currentClip, 100, 50, 2020, 1130));

    // Disjoint videoArea -> falls back to clientRect
    in.setVideoArea(h, RECT{3000, 3000, 3200, 3200});
    assert(rectEq(gMock.currentClip, 100, 50, 2020, 1130));
}

// Scenario 4: Multi-monitor negative coordinates & virtual-screen clamping
static void testScenario4_NegativeMultiMonitorClamping() {
    gMock.reset();
    gMock.virtualScreen = RECT{-1920, -200, 1920, 1080};
    gMock.clientRect = RECT{0, 0, 1280, 720};
    gMock.screenOrigin = POINT{-1600, 100};
    HWND h = reinterpret_cast<HWND>(104);

    PlayerInput in;
    bindMock(in);
    in.desktop = true;
    in.enabled = true;
    in.init(h);

    assert(gMock.clipActive);
    assert(rectEq(gMock.currentClip, -1600, 100, -320, 820));

    // Window partially off left & top edges of virtual screen -> clamped
    gMock.screenOrigin = POINT{-2100, -300};
    gMock.clientRect = RECT{0, 0, 1000, 800};
    in.refreshMouseClip(h);
    assert(rectEq(gMock.currentClip, -1920, -200, -1100, 500));

    // Window completely outside virtual screen -> computeScreenClipRect returns false
    gMock.screenOrigin = POINT{-4000, 0};
    RECT out{};
    assert(!in.computeScreenClipRect(h, out));
}

// Scenario 5: Ctrl+Alt+Shift+Z toggle, relativeMode preservation, persistent toast,
// and WH_KEYBOARD_LL repeat-bounce prevention
static void testScenario5_PauseToggleAndRepeatBounce() {
    gMock.reset();
    HWND h = reinterpret_cast<HWND>(105);
    PlayerInput in;
    bindMock(in, true);
    in.desktop = true;
    in.enabled = true;
    in.relativeMode = true;
    in.sysShortcutMode = SysShortcutMode::Always;
    in.init(h);

    assert(in.mouseCaptured);
    assert(in.relativeMode);
    assert(!in.absolute);
    assert(gMock.rawInputOn);
    assert(!gMock.cursorVisible);

    // Pause via Ctrl+Alt+Shift+Z
    in.handleLocalAction(h, ActTogglePause);
    assert(in.pausedState.load());
    assert(!in.mouseCaptured);
    assert(!gMock.clipActive);
    assert(gMock.cursorVisible);
    assert(!in.shouldHideCursor(HTCLIENT));
    assert(!in.rawInputActive);
    assert(!gMock.rawInputOn);
    // CRITICAL: relativeMode MUST be preserved!
    assert(in.relativeMode);
    assert(!in.absolute);
    assert(gMock.lastToastPersistent);
    assert(gMock.lastToast.find(L"Mouse liberado") != std::wstring::npos);

    // Resume via WM_KEYDOWN 'Z' with Ctrl+Alt+Shift held
    gMock.heldCtrl = true;
    gMock.heldAlt = true;
    gMock.heldShift = true;
    gMock.actions.clear();
    gMock.keyPackets.clear();
    in.event(h, WM_KEYDOWN, 'Z', makeKeyLParam(0x2C));

    assert(!in.pausedState.load());
    assert(in.mouseCaptured);
    assert(gMock.clipActive);
    assert(!gMock.cursorVisible);
    assert(in.shouldHideCursor(HTCLIENT));
    assert(in.rawInputActive);
    assert(gMock.rawInputOn);
    assert(in.relativeMode);
    assert(!in.absolute);
    assert(!gMock.lastToastPersistent);
    assert(gMock.lastToast.find(L"Mouse capturado") != std::wstring::npos);

    // Holding 'Z' now hits the newly active WH_KEYBOARD_LL hook as an auto-repeat!
    // Must be swallowed WITHOUT bouncing back to paused!
    gMock.actions.clear();
    gMock.keyPackets.clear();
    assert(in.processLowLevelKey('Z', 0x2C, 0, true));
    assert(gMock.actions.empty());
    assert(gMock.keyPackets.empty());
    assert(!in.pausedState.load());
    assert(in.mouseCaptured);

    // Releasing 'Z' in LL hook must be swallowed without emitting stray KeyUp
    assert(in.processLowLevelKey('Z', 0x2C, 0, false));
    assert(gMock.keyPackets.empty());

    // Also verify Ctrl+Alt+Shift+K repeat-bounce prevention when re-enabling sys shortcuts via WM_KEYDOWN
    in.handleLocalAction(h, ActToggleSysShortcuts); // disable sys shortcuts
    assert(!in.shouldCaptureSysShortcuts());
    gMock.actions.clear();
    gMock.keyPackets.clear();
    in.event(h, WM_KEYDOWN, 'K', makeKeyLParam(0x25)); // re-enables sys shortcuts
    assert(in.shouldCaptureSysShortcuts());
    // Turning them on releases every key at the host first.
    assert((gMock.keyPackets == std::vector<std::pair<unsigned char, unsigned char>>{{2, 0}}));
    gMock.keyPackets.clear();
    assert(in.processLowLevelKey('K', 0x25, 0, true)); // repeat in LL hook suppressed!
    assert(gMock.actions.empty());
    assert(in.shouldCaptureSysShortcuts());
    assert(in.processLowLevelKey('K', 0x25, 0, false)); // up swallowed
    assert(gMock.keyPackets.empty());
}

// Scenario 6: Click-to-recapture inside client area while paused + swallowing click AND *BUTTONUP
static void testScenario6_ClickToRecaptureSwallowsClickAndUp() {
    gMock.reset();
    HWND h = reinterpret_cast<HWND>(106);
    PlayerInput in;
    bindMock(in);
    in.desktop = true;
    in.enabled = true;
    in.relativeMode = false;
    in.init(h);

    struct ClickCase {
        UINT downMsg;
        UINT upMsg;
        WPARAM wParam;
    };
    const ClickCase cases[] = {
        {WM_LBUTTONDOWN, WM_LBUTTONUP, MK_LBUTTON},
        {WM_RBUTTONDOWN, WM_RBUTTONUP, MK_RBUTTON},
        {WM_MBUTTONDOWN, WM_MBUTTONUP, MK_MBUTTON},
        {WM_XBUTTONDOWN, WM_XBUTTONUP, MAKEWPARAM(MK_XBUTTON1, XBUTTON1)},
    };

    for (const auto& c : cases) {
        // Pause first
        in.handleLocalAction(h, ActTogglePause);
        assert(in.pausedState.load());
        assert(!in.mouseCaptured);

        gMock.mousePackets.clear();
        // Moving mouse while paused does NOT recapture or send packets
        in.event(h, WM_MOUSEMOVE, 0, MAKELPARAM(400, 300));
        assert(in.pausedState.load());
        assert(!in.mouseCaptured);
        assert(gMock.mousePackets.empty());

        // Clicking inside HTCLIENT re-captures immediately and does NOT forward click
        in.event(h, c.downMsg, c.wParam, MAKELPARAM(400, 300));
        assert(!in.pausedState.load());
        assert(in.mouseCaptured);
        assert(gMock.clipActive);
        assert(!gMock.cursorVisible);
        assert(in.buttons == 0);
        assert(gMock.mousePackets.empty());

        // Matching *BUTTONUP is swallowed and does NOT forward
        in.event(h, c.upMsg, c.wParam, MAKELPARAM(400, 300));
        assert(in.buttons == 0);
        assert(gMock.mousePackets.empty());
    }

    // Subsequent normal left click while captured DOES forward to remote host
    gMock.mousePackets.clear();
    in.event(h, WM_LBUTTONDOWN, MK_LBUTTON, MAKELPARAM(500, 300));
    assert(in.buttons == 1);
    assert(gMock.mousePackets.size() == 1);
    assert(gMock.mousePackets[0][15] == 1);

    in.event(h, WM_LBUTTONUP, 0, MAKELPARAM(500, 300));
    assert(in.buttons == 0);
    assert(gMock.mousePackets.size() == 2);
    assert(gMock.mousePackets[1][15] == 0);
}

// Scenario 7: Focus loss in BOTH desktop and non-desktop modes + WM_SETFOCUS re-capture
static void testScenario7_FocusLossBothModes() {
    for (int modeIdx = 0; modeIdx < 2; ++modeIdx) {
        const bool isDesktop = (modeIdx == 0);
        gMock.reset();
        HWND h = reinterpret_cast<HWND>(107 + modeIdx);
        PlayerInput in;
        bindMock(in);
        in.desktop = isDesktop;
        in.enabled = true;
        in.relativeMode = true;
        in.init(h);

        assert(in.mouseCaptured);
        assert(in.relativeMode);
        assert(gMock.rawInputOn);

        // WM_KILLFOCUS
        int prevRelCap = gMock.releaseCaptureCount;
        in.event(h, WM_KILLFOCUS, 0, 0);
        assert(!in.mouseCaptured);
        assert(!gMock.clipActive);
        assert(gMock.cursorVisible);
        assert(!gMock.rawInputOn);
        assert(gMock.releaseCaptureCount > prevRelCap);
        assert(in.relativeMode); // preserved!

        // WM_SETFOCUS re-captures
        in.event(h, WM_SETFOCUS, 0, 0);
        assert(in.mouseCaptured);
        assert(gMock.clipActive);
        assert(!gMock.cursorVisible);
        assert(gMock.rawInputOn);
        assert(in.relativeMode);

        // WM_ACTIVATE(WA_INACTIVE)
        in.event(h, WM_ACTIVATE, WA_INACTIVE, 0);
        assert(!in.mouseCaptured);
        assert(!gMock.clipActive);
        assert(gMock.cursorVisible);
        assert(in.relativeMode);

        in.event(h, WM_ACTIVATE, WA_ACTIVE, 0);
        assert(in.mouseCaptured);
        assert(gMock.rawInputOn);

        // WM_ACTIVATEAPP(FALSE)
        in.event(h, WM_ACTIVATEAPP, FALSE, 0);
        assert(!in.mouseCaptured);
        assert(!gMock.clipActive);
        assert(gMock.cursorVisible);
        assert(in.relativeMode);

        in.event(h, WM_ACTIVATEAPP, TRUE, 0);
        assert(in.mouseCaptured);
        assert(gMock.rawInputOn);

        // WM_SIZE(SIZE_MINIMIZED)
        gMock.minimized = true;
        in.event(h, WM_SIZE, SIZE_MINIMIZED, 0);
        assert(!in.mouseCaptured);
        assert(!gMock.clipActive);
        assert(gMock.cursorVisible);
        assert(in.relativeMode);

        // Restore from minimize
        gMock.minimized = false;
        in.event(h, WM_SIZE, SIZE_RESTORED, MAKELPARAM(1920, 1080));
        assert(in.mouseCaptured);
        assert(gMock.rawInputOn);

        // WM_DESTROY unconditionally releases
        in.event(h, WM_DESTROY, 0, 0);
        assert(!in.mouseCaptured);
        assert(!gMock.clipActive);
        assert(gMock.cursorVisible);
        assert(!gMock.rawInputOn);
        assert(in.relativeMode);
    }
}

// Scenario 8: Non-client activation (WM_MOUSEACTIVATE HTCAPTION/HTCLOSE) + WM_ENTERSIZEMOVE/EXITSIZEMOVE
static void testScenario8_NonClientAndSizeMove() {
    gMock.reset();
    HWND h = reinterpret_cast<HWND>(109);
    PlayerInput in;
    bindMock(in);
    in.desktop = true;
    in.enabled = true;
    in.init(h);

    // Lose focus first
    in.event(h, WM_KILLFOCUS, 0, 0);
    assert(!in.mouseCaptured);

    // Click titlebar (HTCAPTION): WM_MOUSEACTIVATE -> WM_ACTIVATE -> WM_SETFOCUS
    in.event(h, WM_MOUSEACTIVATE, 0, MAKELPARAM(HTCAPTION, WM_LBUTTONDOWN));
    in.event(h, WM_ACTIVATE, WA_CLICKACTIVE, 0);
    in.event(h, WM_SETFOCUS, 0, 0);
    assert(in.pendingNcActivate);
    assert(!in.mouseCaptured);
    assert(!gMock.clipActive);
    assert(gMock.cursorVisible);

    // Same for HTCLOSE
    in.event(h, WM_KILLFOCUS, 0, 0);
    in.event(h, WM_MOUSEACTIVATE, 0, MAKELPARAM(HTCLOSE, WM_LBUTTONDOWN));
    in.event(h, WM_SETFOCUS, 0, 0);
    assert(in.pendingNcActivate);
    assert(!in.mouseCaptured);

    // WM_MOUSEMOVE with button held does NOT clear pendingNcActivate
    in.event(h, WM_MOUSEMOVE, MK_LBUTTON, MAKELPARAM(300, 200));
    assert(in.pendingNcActivate);
    assert(!in.mouseCaptured);

    // Moving into HTCLIENT with no buttons held clears pendingNcActivate and captures!
    in.event(h, WM_MOUSEMOVE, 0, MAKELPARAM(300, 200));
    assert(!in.pendingNcActivate);
    assert(in.mouseCaptured);
    assert(gMock.clipActive);
    assert(!gMock.cursorVisible);

    // Begin dragging/resizing window: WM_ENTERSIZEMOVE releases clip & shows cursor
    in.event(h, WM_ENTERSIZEMOVE, 0, 0);
    assert(in.inSizeMove);
    assert(!in.mouseCaptured);
    assert(!gMock.clipActive);
    assert(gMock.cursorVisible);

    // Window moves during drag -> must NOT re-capture mid-drag
    gMock.screenOrigin = POINT{300, 150};
    in.event(h, WM_MOVE, 0, MAKELPARAM(300, 150));
    assert(!in.mouseCaptured);

    // Drop window: WM_EXITSIZEMOVE leaves cursor free on titlebar (pendingNcActivate = true)
    in.event(h, WM_EXITSIZEMOVE, 0, 0);
    assert(!in.inSizeMove);
    assert(in.pendingNcActivate);
    assert(!in.mouseCaptured);
    assert(gMock.cursorVisible);

    // Clicking inside HTCLIENT clears pendingNcActivate and captures at the new screen origin!
    in.event(h, WM_LBUTTONDOWN, MK_LBUTTON, MAKELPARAM(400, 300));
    assert(!in.pendingNcActivate);
    assert(in.mouseCaptured);
    assert(rectEq(gMock.currentClip, 300, 150, 2220, 1230));
}

// Scenario 9: WM_MOVE / WM_WINDOWPOSCHANGED / setVideoArea / setFullscreen + self-healing ensureClipIntact
static void testScenario9_ClipRefreshAndSelfHealing() {
    gMock.reset();
    HWND h = reinterpret_cast<HWND>(110);
    PlayerInput in;
    bindMock(in);
    in.desktop = true;
    in.enabled = true;
    in.init(h);

    assert(rectEq(gMock.currentClip, 100, 50, 2020, 1130));

    // WM_MOVE updates ClipCursor
    gMock.screenOrigin = POINT{250, 120};
    in.event(h, WM_MOVE, 0, MAKELPARAM(250, 120));
    assert(rectEq(gMock.currentClip, 250, 120, 2170, 1200));

    // WM_WINDOWPOSCHANGED updates ClipCursor
    gMock.screenOrigin = POINT{40, 80};
    in.event(h, WM_WINDOWPOSCHANGED, 0, 0);
    assert(rectEq(gMock.currentClip, 40, 80, 1960, 1160));

    // setVideoArea updates ClipCursor
    in.setVideoArea(h, RECT{160, 0, 1760, 1080});
    assert(rectEq(gMock.currentClip, 200, 80, 1800, 1160));

    // setFullscreen updates ClipCursor after bounds change
    gMock.screenOrigin = POINT{0, 0};
    gMock.clientRect = RECT{0, 0, 2560, 1440};
    in.videoArea = RECT{0, 0, 2560, 1440};
    in.setFullscreen(h, true);
    assert(rectEq(gMock.currentClip, 0, 0, 2560, 1440));

    // Simulate OS silently resetting ClipCursor (UAC / notification / display change)
    gMock.currentClip = gMock.virtualScreen;
    int prevSetCount = gMock.clipSetCount;
    in.ensureClipIntact(h);
    assert(gMock.clipSetCount == prevSetCount + 1);
    assert(rectEq(gMock.currentClip, 0, 0, 2560, 1440));
}

// Scenario 10: Ctrl+Alt+Shift+M orthogonal toggle + non-desktop Z/M support
static void testScenario10_OrthogonalModeToggleAndNonDesktopShortcuts() {
    gMock.reset();
    HWND h = reinterpret_cast<HWND>(111);
    PlayerInput in;
    bindMock(in);
    in.desktop = true;
    in.enabled = true;
    in.relativeMode = false;
    in.init(h);

    assert(in.mouseCaptured);
    assert(!in.relativeMode);
    assert(in.absolute);
    assert(!in.rawInputActive);
    assert(gMock.clipActive);
    assert(!gMock.cursorVisible);

    int prevClipNull = gMock.clipNullCount;
    int prevCursorShow = gMock.cursorShowCount;

    // Toggle to Game (relative) mode via Ctrl+Alt+Shift+M
    in.handleLocalAction(h, ActMouseGrab);
    assert(in.relativeMode);
    assert(!in.absolute);
    assert(in.rawInputActive);
    assert(gMock.rawInputOn);
    assert(in.mouseCaptured);
    assert(gMock.clipActive);
    assert(!gMock.cursorVisible);
    // ClipCursor must NEVER have been dropped and cursor must NEVER have flashed visible!
    assert(gMock.clipNullCount == prevClipNull);
    assert(gMock.cursorShowCount == prevCursorShow);
    assert(!gMock.lastToastPersistent);
    assert(gMock.lastToast == L"Mouse: Jogo (Relativo)");

    // Toggle back to Desktop (absolute) mode via Ctrl+Alt+Shift+M
    in.handleLocalAction(h, ActMouseGrab);
    assert(!in.relativeMode);
    assert(in.absolute);
    assert(!in.rawInputActive);
    assert(!gMock.rawInputOn);
    assert(in.mouseCaptured);
    assert(gMock.clipActive);
    assert(!gMock.cursorVisible);
    assert(gMock.clipNullCount == prevClipNull);
    assert(gMock.cursorShowCount == prevCursorShow);
    assert(!gMock.lastToastPersistent);
    assert(gMock.lastToast == L"Mouse: Desktop (Absoluto)");

    // Non-desktop mode (!desktop && enabled) handles Ctrl+Alt+Shift+Z and M via WM_KEYDOWN
    gMock.reset();
    PlayerInput gameIn;
    bindMock(gameIn);
    gameIn.desktop = false;
    gameIn.enabled = true;
    gameIn.relativeMode = true;
    gameIn.init(h);
    assert(gameIn.mouseCaptured);

    gMock.heldCtrl = true;
    gMock.heldAlt = true;
    gMock.heldShift = true;
    gameIn.event(h, WM_KEYDOWN, 'M', makeKeyLParam(0x32));
    assert(!gameIn.relativeMode);
    assert(gameIn.mouseCaptured);

    gameIn.event(h, WM_KEYDOWN, 'Z', makeKeyLParam(0x2C));
    assert(gameIn.pausedState.load());
    assert(!gameIn.mouseCaptured);

    gameIn.event(h, WM_KEYDOWN, 'Z', makeKeyLParam(0x2C));
    assert(!gameIn.pausedState.load());
    assert(gameIn.mouseCaptured);
}

// Scenario: the shown shortcut mutes in every mode, at once and with a visible answer
static void testMicShortcut() {
    HWND h = reinterpret_cast<HWND>(130);
    for (int mode = 0; mode < 3; ++mode) {
        gMock.reset();
        PlayerInput in;
        bindMock(in);
        in.desktop = mode == 0;
        in.enabled = mode != 2;
        in.microphone = true;
        in.init(h);
        gMock.heldCtrl = gMock.heldAlt = gMock.heldShift = true;
        gMock.mousePackets.clear();
        in.event(h, WM_SYSKEYDOWN, VK_F8, makeKeyLParam(0x42));
        assert(in.muted);
        assert(!gMock.mousePackets.empty() && gMock.mousePackets.back()[17] == 1);
        assert(gMock.lastToast.find(L"Microfone desligado") != std::wstring::npos);
        in.event(h, WM_SYSKEYDOWN, VK_F8, makeKeyLParam(0x42, false, true));
        assert(in.muted);
        in.event(h, WM_SYSKEYDOWN, VK_F8, makeKeyLParam(0x42));
        assert(!in.muted && gMock.mousePackets.back()[17] == 0);

        // F8 alone belongs to the other computer in desktop mode
        gMock.heldCtrl = gMock.heldAlt = gMock.heldShift = false;
        in.event(h, WM_KEYDOWN, VK_F8, makeKeyLParam(0x42));
        assert(in.muted == (mode != 0));
    }
}

static void testHostPointer() {
    HWND h = reinterpret_cast<HWND>(140);
    gMock.reset();
    gShapes.clear();
    gPointerOver = true;
    PlayerInput in;
    bindMock(in);
    in.desktop = true;
    in.enabled = true;
    in.init(h);
    in.setVideoArea(h, RECT{0, 0, 1920, 1080});
    assert(in.mouseCaptured && in.cursorHidden && gMock.cursorHideCount == 1);

    // A 32x32 shape of a 1920x1080 screen
    std::vector<uint8_t> shape(21 + 32 * 32 * 4);
    shape[0] = 4;
    shape[1] = 7;
    shape[9] = shape[11] = 32;
    shape[17] = 0x80;
    shape[18] = 0x07;
    shape[19] = 0x38;
    shape[20] = 0x04;
    in.hostCursorMessage(h, shape.data(), shape.size());
    assert(!in.cursorHidden && gMock.cursorVisible && gMock.cursorShowCount == 1);
    assert((gShapes.back() == std::array<uint64_t, 3>{7, 32, 32}));
    assert(!in.shouldHideCursor(HTCLIENT));
    assert(in.setCapturedCursor(h, HTCLIENT) && !in.setCapturedCursor(h, HTCAPTION));
    assert(gMock.clipActive);

    // Half the video, half the pointer
    in.setVideoArea(h, RECT{0, 0, 960, 540});
    assert((gShapes.back() == std::array<uint64_t, 3>{7, 16, 16}));
    assert(gMock.cursorShowCount == 1);

    const uint8_t hidden = 2;
    in.hostCursorMessage(h, &hidden, 1);
    assert(in.cursorHidden && gMock.cursorHideCount == 2);
    const uint8_t known[9] = {3, 7};
    in.hostCursorMessage(h, known, sizeof(known));
    assert(!in.cursorHidden && gMock.cursorShowCount == 2);

    in.setRelativeMode(h, true);
    assert(in.cursorHidden && in.shouldHideCursor(HTCLIENT) && gMock.clipActive);
    in.setRelativeMode(h, false);
    assert(!in.cursorHidden);

    in.hostCursorMessage(h, nullptr, 0);
    assert(in.cursorHidden && in.shouldHideCursor(HTCLIENT));

    // Away from the window the shape is left for the next WM_SETCURSOR
    gPointerOver = false;
    const size_t applied = gShapes.size();
    in.hostCursorMessage(h, known, sizeof(known));
    assert(!in.cursorHidden && gShapes.size() == applied);
    gPointerOver = true;
    assert(in.setCapturedCursor(h, HTCLIENT));
    assert(gShapes.size() == applied + 1);

    // Released, the arrow comes back
    in.applyMouseCapture(h, false);
    assert(!in.cursorHidden && (gShapes.back() == std::array<uint64_t, 3>{0, 0, 0}));
    assert(!in.setCapturedCursor(h, HTCLIENT));
    const int hides = gMock.cursorHideCount;
    in.hostCursorMessage(h, known, sizeof(known));
    assert(gMock.cursorHideCount == hides && gMock.cursorVisible);
    in.applyMouseCapture(h, true);
    assert(!in.cursorHidden && gShapes.back()[0] == 7 && gMock.cursorHideCount == hides);
    in.releaseMouse(h);
    assert(gShapes.back()[0] == 0);
}

static void testHeldMovementBoundsTheWait() {
    PlayerInput in;
    in.enabled = true;
    in.last = Clock::now();
    assert(in.waitLimit(15, in.last) == 15);
    in.x = 10;
    assert(in.waitLimit(15, in.last) == 2);
    assert(in.waitLimit(15, in.last + std::chrono::microseconds(1500)) == 1);
    assert(in.waitLimit(15, in.last + std::chrono::milliseconds(3)) == 0);
    in.enabled = false;
    assert(in.waitLimit(15, in.last) == 15);
}

int main() {
    testHeldMovementBoundsTheWait();
    testHostPointer();
    testExistingSysShortcuts();
    testScenario1_InitDesktopAbsolute();
    testScenario2_InitGameRelative();
    testScenario3_LetterboxAndFallback();
    testScenario4_NegativeMultiMonitorClamping();
    testScenario5_PauseToggleAndRepeatBounce();
    testMicShortcut();
    testScenario6_ClickToRecaptureSwallowsClickAndUp();
    testScenario7_FocusLossBothModes();
    testScenario8_NonClientAndSizeMove();
    testScenario9_ClipRefreshAndSelfHealing();
    testScenario10_OrthogonalModeToggleAndNonDesktopShortcuts();

    puts("PASS player_input_test");
    return 0;
}
