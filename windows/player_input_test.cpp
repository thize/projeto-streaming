// Pure unit tests for Windows system shortcut passthrough & scancode mapping.
// Zero OS hooks installed and zero input injected into Windows.
#define NOMINMAX
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <algorithm>
#include <cassert>
#include <chrono>
#include <cstdio>
#include <cstring>
#include <fcntl.h>
#include <io.h>
#include <stdexcept>
#include <utility>
#include <vector>

using Clock = std::chrono::steady_clock;

struct StubMetrics {
    int toggles = 0;
    void toggle(HWND) { ++toggles; }
};
static StubMetrics metrics;

#include "player_input.h"

static std::vector<std::pair<unsigned char, unsigned char>> gEmitted;
static std::vector<WPARAM> gActions;
static bool gFakeForeground = true;

static void recordPacket(const unsigned char p[24]) {
    assert(p[4] == 16);
    gEmitted.emplace_back(p[5], p[6]);
}

static void recordAction(WPARAM act) {
    gActions.push_back(act);
}

static bool fakeForeground(HWND) {
    return gFakeForeground;
}

static bool alwaysFalseAsync(int) {
    return false;
}

static void resetLog() {
    gEmitted.clear();
    gActions.clear();
}

int main() {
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
    PlayerInput in;
    in.desktop = true;
    in.readyState.store(true);
    in.focusedState.store(true);
    in.targetHwnd.store(reinterpret_cast<HWND>(1));
    in.foregroundCheckFn = fakeForeground;
    in.asyncKeyDownFn = alwaysFalseAsync;
    in.packetSinkFn = recordPacket;
    in.actionSinkFn = recordAction;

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

    // 4. processLowLevelKey passes through when inactive (never / windowed-fullscreen / unfocused / paused)
    in.overrideActive.store(false);
    in.sysShortcutMode = SysShortcutMode::Fullscreen;
    in.fullscreenState.store(false);
    resetLog();
    assert(!in.processLowLevelKey(VK_LMENU, 0x38, 0, true));
    assert(!in.processLowLevelKey(VK_TAB, 0x0F, 0, true));
    assert(gEmitted.empty());

    in.fullscreenState.store(true);
    gFakeForeground = false;
    assert(!in.processLowLevelKey(VK_LWIN, 0x5B, LLKHF_EXTENDED, true));
    assert(gEmitted.empty());

    gFakeForeground = true;
    in.pausedState.store(true);
    assert(!in.processLowLevelKey(VK_LWIN, 0x5B, LLKHF_EXTENDED, true));
    assert(gEmitted.empty());
    in.pausedState.store(false);

    // 5. Unmatched KeyUp (key held BEFORE window focused) passes through without swallowing
    assert(!in.processLowLevelKey(VK_LMENU, 0x38, 0, false));
    assert(gEmitted.empty());

    // 6. System shortcuts swallowed and forwarded when active
    resetLog();
    // Alt+Tab
    assert(in.processLowLevelKey(VK_LMENU, 0x38, 0, true));
    assert(in.processLowLevelKey(VK_TAB, 0x0F, 0, true));
    assert(in.processLowLevelKey(VK_TAB, 0x0F, 0, false));
    assert(in.processLowLevelKey(VK_LMENU, 0x38, 0, false));
    assert((gEmitted == std::vector<std::pair<unsigned char, unsigned char>>{
        {1, 0x38}, {1, 0x0F}, {0, 0x0F}, {0, 0x38}
    }));

    // Win+D, Win+L, Ctrl+Shift+Esc, PrintScreen
    resetLog();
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
    assert((gEmitted == std::vector<std::pair<unsigned char, unsigned char>>{
        {1, 0xDB}, {1, 0x20}, {0, 0x20}, {1, 0x26}, {0, 0x26}, {0, 0xDB},
        {1, 0x1D}, {1, 0x2A}, {1, 0x01}, {0, 0x01}, {0, 0x2A}, {0, 0x1D},
        {1, 0xB7}, {0, 0xB7}
    }));

    // 7. Fake AltGr (VK_LCONTROL 0x21D) swallowed silently on both down and up; real VK_RMENU emits 0xB8
    resetLog();
    assert(in.processLowLevelKey(VK_LCONTROL, 0x21D, 0, true));
    assert(in.processLowLevelKey(VK_RMENU, 0x38, LLKHF_EXTENDED, true));
    assert(in.processLowLevelKey(VK_LCONTROL, 0x21D, 0, false));
    assert(in.processLowLevelKey(VK_RMENU, 0x38, LLKHF_EXTENDED, false));
    assert((gEmitted == std::vector<std::pair<unsigned char, unsigned char>>{
        {1, 0xB8}, {0, 0xB8}
    }));

    // 8. Emergency hotkeys fire via internal llMods even when asyncKeyDownFn returns false
    resetLog();
    assert(in.processLowLevelKey(VK_LCONTROL, 0x1D, 0, true));
    assert(in.processLowLevelKey(VK_LMENU, 0x38, 0, true));
    assert(in.processLowLevelKey(VK_LSHIFT, 0x2A, 0, true));
    gEmitted.clear();
    // Ctrl+Alt+Shift+Q
    assert(in.processLowLevelKey('Q', 0x10, 0, true));
    assert(in.processLowLevelKey('Q', 0x10, 0, true)); // repeat suppressed
    assert(in.processLowLevelKey('Q', 0x10, 0, false)); // up swallowed
    assert((gEmitted == std::vector<std::pair<unsigned char, unsigned char>>{{2, 0}}));
    assert((gActions == std::vector<WPARAM>{ActQuit}));

    // Ctrl+Alt+Shift+X
    resetLog();
    assert(in.processLowLevelKey('X', 0x2D, 0, true));
    assert(in.processLowLevelKey('X', 0x2D, 0, false));
    assert((gEmitted == std::vector<std::pair<unsigned char, unsigned char>>{{2, 0}}));
    assert((gActions == std::vector<WPARAM>{ActFullscreen}));

    // Ctrl+Alt+Shift+Z
    resetLog();
    assert(in.processLowLevelKey('Z', 0x2C, 0, true));
    assert(in.processLowLevelKey('Z', 0x2C, 0, false));
    assert((gEmitted == std::vector<std::pair<unsigned char, unsigned char>>{{2, 0}}));
    assert((gActions == std::vector<WPARAM>{ActTogglePause}));

    // Ctrl+Alt+Shift+K (also marked all held modifiers as llSwallowUp so their releases send nothing!)
    resetLog();
    assert(in.processLowLevelKey('K', 0x25, 0, true));
    assert(in.processLowLevelKey('K', 0x25, 0, false));
    assert(in.processLowLevelKey(VK_LSHIFT, 0x2A, 0, false));
    assert(in.processLowLevelKey(VK_LMENU, 0x38, 0, false));
    assert(in.processLowLevelKey(VK_LCONTROL, 0x1D, 0, false));
    assert((gEmitted == std::vector<std::pair<unsigned char, unsigned char>>{{2, 0}}));
    assert((gActions == std::vector<WPARAM>{ActToggleSysShortcuts}));

    // Note: prevent destructor from trying to touch real hook threads.
    puts("PASS player_input_test");
    return 0;
}
