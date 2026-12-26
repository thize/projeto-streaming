#pragma once
// Keyboard/mouse input handler for the Windows native player.
// Supports Artemis/Moonlight-style mouse confinement, single remote cursor,
// Ctrl+Alt+Shift+Z release/capture, click-to-recapture, and system shortcut
// passthrough via a dedicated WH_KEYBOARD_LL thread.
#include "extra_input.h"
#include "host_cursor.h"
#pragma comment(lib, "gdi32.lib")
#include <algorithm>
#include <atomic>
#include <chrono>
#include <cstdio>
#include <cstring>
#include <mutex>
#include <string>
#include <thread>
#include <utility>
#include <vector>

static void (*onFullscreenToggle)(HWND) = nullptr;

static constexpr UINT WM_APP_DRAIN_KEYS = WM_APP + 10;
static constexpr UINT WM_APP_LOCAL_ACTION = WM_APP + 11;

enum class SysShortcutMode : int {
    Never = 0,
    Fullscreen = 1,
    Always = 2,
};

enum LocalAction : WPARAM {
    ActNone = 0,
    ActQuit,
    ActMouseGrab,
    ActMinimize,
    ActOverlay,
    ActFullscreen,
    ActMicMute,
    ActTogglePause,
    ActToggleSysShortcuts,
    ActChord1,
    ActChord2,
    ActChord3,
    ActChord4,
    ActChord5,
    ActChord6,
};

inline SysShortcutMode parseSysShortcutMode(const char* v) {
    if (!v) return SysShortcutMode::Fullscreen;
    if (!strcmp(v, "never") || !strcmp(v, "0") || !strcmp(v, "off")) {
        return SysShortcutMode::Never;
    }
    if (!strcmp(v, "always") || !strcmp(v, "1") || !strcmp(v, "on")) {
        return SysShortcutMode::Always;
    }
    return SysShortcutMode::Fullscreen;
}

inline unsigned char resolveHookScanCode(DWORD vkCode, DWORD scanCode, DWORD flags) {
    // Filter fake Left Ctrl emitted by Windows right before Right Alt (ABNT2 AltGr).
    if (vkCode == VK_LCONTROL && scanCode == 0x21D) return 0;
    switch (vkCode) {
        case VK_SNAPSHOT: return 0xB7;
        case VK_RSHIFT: return 0x36;
        case VK_LSHIFT: return 0x2A;
        case VK_LWIN: return 0xDB;
        case VK_RWIN: return 0xDC;
        // Without E0, 0x45 is Num Lock when it is sent, although Windows reports it as extended.
        // Pause has no code of its own there, so it stays here.
        case VK_NUMLOCK: return 0x45;
        case VK_PAUSE: return 0;
        default: break;
    }
    unsigned s = scanCode & 0x7Fu;
    if (s == 0) {
        UINT mapped = MapVirtualKeyW(vkCode, MAPVK_VK_TO_VSC_EX);
        s = mapped & 0x7Fu;
        bool ext = (mapped & 0xFF00u) == 0xE000u;
        return s ? static_cast<unsigned char>(s | (ext ? 0x80u : 0u)) : 0;
    }
    bool ext = (flags & LLKHF_EXTENDED) != 0;
    return static_cast<unsigned char>(s | (ext ? 0x80u : 0u));
}

inline unsigned char resolveWmKeyScanCode(WPARAM vk, LPARAM lParam) {
    switch (vk) {
        case VK_SNAPSHOT: return 0xB7;
        case VK_RSHIFT: return 0x36;
        case VK_LSHIFT: return 0x2A;
        case VK_LWIN: return 0xDB;
        case VK_RWIN: return 0xDC;
        case VK_NUMLOCK: return 0x45;
        case VK_PAUSE: return 0;
        default: break;
    }
    unsigned s = static_cast<unsigned>((lParam >> 16) & 0x7Fu);
    if (s == 0) {
        UINT mapped = MapVirtualKeyW(static_cast<UINT>(vk), MAPVK_VK_TO_VSC_EX);
        s = mapped & 0x7Fu;
        bool ext = (mapped & 0xFF00u) == 0xE000u;
        return s ? static_cast<unsigned char>(s | (ext ? 0x80u : 0u)) : 0;
    }
    return static_cast<unsigned char>(s | ((lParam >> 17) & 0x80u));
}

inline WPARAM localActionForKey(WPARAM vk) {
    switch (vk) {
        case 'Q': return ActQuit;
        case 'M': return ActMouseGrab;
        case 'D': return ActMinimize;
        case 'O': return ActOverlay;
        case 'X':
        case 'F': return ActFullscreen;
        case 'Z': return ActTogglePause;
        case 'K': return ActToggleSysShortcuts;
        case VK_F8: return ActMicMute;
        case '1': return ActChord1;
        case '2': return ActChord2;
        case '3': return ActChord3;
        case '4': return ActChord4;
        case '5': return ActChord5;
        case '6': return ActChord6;
        default: return ActNone;
    }
}

struct PlayerInput;
static std::atomic<PlayerInput*> gHookOwner{nullptr};
static LRESULT CALLBACK lowLevelKeyboardProc(int nCode, WPARAM wParam, LPARAM lParam);

struct PlayerInput {
    static constexpr unsigned MOD_LCTRL = 1u << 0;
    static constexpr unsigned MOD_RCTRL = 1u << 1;
    static constexpr unsigned MOD_LSHIFT = 1u << 2;
    static constexpr unsigned MOD_RSHIFT = 1u << 3;
    static constexpr unsigned MOD_LALT = 1u << 4;
    static constexpr unsigned MOD_RALT = 1u << 5;
    static constexpr unsigned MOD_LWIN = 1u << 6;
    static constexpr unsigned MOD_RWIN = 1u << 7;
    static constexpr unsigned MOD_CTRL_MASK = MOD_LCTRL | MOD_RCTRL;
    static constexpr unsigned MOD_SHIFT_MASK = MOD_LSHIFT | MOD_RSHIFT;
    static constexpr unsigned MOD_ALT_MASK = MOD_LALT | MOD_RALT;
    static constexpr unsigned MOD_WIN_MASK = MOD_LWIN | MOD_RWIN;

    Contacts contacts;
    Sensors sensors;
    static bool flag(const char* k) {
        const char* value = getenv(k);
        return value && !strcmp(value, "1");
    }

    bool desktop = flag("STREAM_DESKTOP_INPUT");
    bool ready = false;
    bool mouseCaptured = false;
    bool grabbed = false; // kept synced with mouseCaptured for compatibility
    bool rawInputActive = false;
    bool cursorHidden = false;
    bool inSizeMove = false;
    bool pendingNcActivate = false;
    bool installOsHook = true;

    bool touch = flag("STREAM_TOUCH") && !desktop;
    bool microphone = getenv("STREAM_MIC_GRANTED") != nullptr;
    bool muted = false, focused = false, positioned = false;
    const char* mode = getenv("STREAM_MOUSE");
    AutoMouse autoMouse{mode, getenv("STREAM_SESSION_MODE")};
    bool relativeMode = mode && !strcmp(mode, "relative");
    bool enabled = relativeMode || autoMouse.on || (mode && !strcmp(mode, "absolute"));
    bool absolute = !relativeMode;

    unsigned seq = 0, x = 0, y = 0;
    unsigned sentX = 0, sentY = 0;
    unsigned char pen[6]{};
    bool ink = getenv("STREAM_PEN") && atoi(getenv("STREAM_PEN")) == 1;
    unsigned char keys = 0, buttons = 0;
    unsigned swallowUpMask = 0;
    HostCursor hostCursor;
    HostCursorHandles cursorHandles;
    bool hostShapeApplied = false;
    RECT videoArea{0, 0, 0, 0};
    RECT lastClipRect{0, 0, 0, 0};
    bool hasLastClip = false;
    Clock::time_point last{};
    Clock::time_point lastKeyHeartbeat{};
    Clock::time_point lastClipCheck{};
    bool lastKeyActive = false;

    // Non-interactive HUD toast overlay (visible in both windowed and fullscreen).
    HWND toastHwnd = nullptr;
    HFONT toastFont = nullptr;
    HBRUSH toastBrush = nullptr;
    bool toastVisible = false;
    bool toastPersistent = false;
    std::wstring toastText;
    Clock::time_point toastExpires{};

    SysShortcutMode sysShortcutMode = parseSysShortcutMode(getenv("STREAM_CAPTURE_SYS_KEYS"));
    std::atomic<bool> fullscreenState{false};
    std::atomic<bool> pausedState{false};
    std::atomic<bool> overrideActive{false};
    std::atomic<bool> overrideValue{false};
    std::atomic<bool> focusedState{false};
    std::atomic<bool> readyState{false};
    std::atomic<HWND> targetHwnd{nullptr};

    // Test-injectable callbacks (null means real Win32 / stdout).
    bool (*foregroundCheckFn)(HWND) = nullptr;
    bool (*asyncKeyDownFn)(int) = nullptr;
    void (*packetSinkFn)(const unsigned char[24]) = nullptr;
    void (*actionSinkFn)(WPARAM) = nullptr;
    bool (*minimizedCheckFn)(HWND) = nullptr;
    bool (*clientRectFn)(HWND, RECT*) = nullptr;
    bool (*clientToScreenFn)(HWND, POINT*) = nullptr;
    RECT (*virtualScreenFn)() = nullptr;
    bool (*clipCursorFn)(const RECT*) = nullptr;
    bool (*getClipCursorFn)(RECT*) = nullptr;
    void (*cursorVisibleFn)(bool) = nullptr;
    // All zeros is the arrow.
    void (*cursorShapeFn)(uint64_t hash, int width, int height) = nullptr;
    bool (*pointerOverClientFn)(HWND) = nullptr;
    void (*pointerPlaceFn)(POINT) = nullptr;
    bool (*rawInputFn)(HWND, bool) = nullptr;
    void (*releaseCaptureFn)() = nullptr;
    void (*titleSinkFn)(HWND, const wchar_t*) = nullptr;
    void (*toastSinkFn)(HWND, const wchar_t*, bool) = nullptr;

    std::mutex llMutex;
    bool llIntercepted[256]{};
    bool llSwallowUp[256]{};
    unsigned llMods = 0;
    std::vector<std::pair<unsigned char, unsigned char>> llKeyQueue;

    std::thread hookThread;
    std::atomic<DWORD> hookThreadId{0};
    HANDLE hookReadyEvent = nullptr;

    ~PlayerInput() {
        if (mouseCaptured || hasLastClip || cursorHidden || rawInputActive) {
            releaseMouse(targetHwnd.load(std::memory_order_acquire));
        }
        shutdownHook();
        destroyToast();
    }

    bool isForeground(HWND h) const {
        if (foregroundCheckFn) return foregroundCheckFn(h);
        return h && GetForegroundWindow() == h;
    }

    bool isMinimized(HWND h) const {
        if (minimizedCheckFn) return minimizedCheckFn(h);
        return h && IsIconic(h) != FALSE;
    }

    bool queryClientRect(HWND h, RECT& out) const {
        if (clientRectFn) return clientRectFn(h, &out);
        return h && GetClientRect(h, &out) != FALSE;
    }

    bool mapClientToScreen(HWND h, POINT& pt) const {
        if (clientToScreenFn) return clientToScreenFn(h, &pt);
        return h && ClientToScreen(h, &pt) != FALSE;
    }

    RECT queryVirtualScreen() const {
        if (virtualScreenFn) return virtualScreenFn();
        LONG vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        LONG vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        LONG vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        LONG vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        if (vw <= 0 || vh <= 0) {
            vx = 0;
            vy = 0;
            vw = GetSystemMetrics(SM_CXSCREEN);
            vh = GetSystemMetrics(SM_CYSCREEN);
        }
        return RECT{vx, vy, vx + vw, vy + vh};
    }

    bool applyClipRect(const RECT* r) {
        if (clipCursorFn) return clipCursorFn(r);
        return ClipCursor(r) != FALSE;
    }

    bool queryClipRect(RECT& out) const {
        if (getClipCursorFn) return getClipCursorFn(&out);
        return GetClipCursor(&out) != FALSE;
    }

    void setLocalCursorVisible(bool visible) {
        if (visible) {
            if (cursorHidden) {
                if (cursorVisibleFn) {
                    cursorVisibleFn(true);
                } else {
                    for (int i = 0; i < 16 && ShowCursor(TRUE) < 0; ++i) {}
                    SetCursor(LoadCursor(nullptr, IDC_ARROW));
                }
                cursorHidden = false;
            }
        } else {
            if (!cursorHidden) {
                if (cursorVisibleFn) {
                    cursorVisibleFn(false);
                } else {
                    for (int i = 0; i < 16 && ShowCursor(FALSE) >= 0; ++i) {}
                    SetCursor(nullptr);
                }
                cursorHidden = true;
            }
        }
    }

    bool setRawInput(HWND h, bool on) {
        if (on == rawInputActive) return true;
        bool ok = false;
        if (rawInputFn) {
            ok = rawInputFn(h, on);
        } else {
            RAWINPUTDEVICE dev{1, 2, on ? 0u : DWORD(RIDEV_REMOVE), on ? h : nullptr};
            ok = RegisterRawInputDevices(&dev, 1, sizeof(dev)) != FALSE;
        }
        if (ok || !on) {
            rawInputActive = on && ok;
        }
        return ok;
    }

    void doReleaseCapture() {
        if (releaseCaptureFn) {
            releaseCaptureFn();
            return;
        }
        ReleaseCapture();
    }

    void setWindowTitle(HWND h, const wchar_t* text) {
        if (titleSinkFn) {
            titleSinkFn(h, text);
            return;
        }
        if (h) SetWindowTextW(h, text);
    }

    bool asyncDown(int vk) const {
        if (asyncKeyDownFn) return asyncKeyDownFn(vk);
        return (GetAsyncKeyState(vk) & 0x8000) != 0;
    }

    static unsigned modBitForVk(DWORD vkCode) {
        switch (vkCode) {
            case VK_LCONTROL: return MOD_LCTRL;
            case VK_RCONTROL: return MOD_RCTRL;
            case VK_LSHIFT: return MOD_LSHIFT;
            case VK_RSHIFT: return MOD_RSHIFT;
            case VK_LMENU: return MOD_LALT;
            case VK_RMENU: return MOD_RALT;
            case VK_LWIN: return MOD_LWIN;
            case VK_RWIN: return MOD_RWIN;
            default: return 0;
        }
    }

    bool shouldCaptureSysShortcuts() const {
        if (!desktop || pausedState.load(std::memory_order_acquire)) return false;
        if (overrideActive.load(std::memory_order_acquire)) {
            return overrideValue.load(std::memory_order_acquire);
        }
        if (sysShortcutMode == SysShortcutMode::Always) return true;
        if (sysShortcutMode == SysShortcutMode::Fullscreen) {
            return fullscreenState.load(std::memory_order_acquire);
        }
        return false;
    }

    bool computeScreenClipRect(HWND h, RECT& out) const {
        if (!h) return false;
        RECT client{};
        if (!queryClientRect(h, client)) return false;
        if (client.right <= client.left || client.bottom <= client.top) return false;

        RECT local = client;
        if (videoArea.right > videoArea.left && videoArea.bottom > videoArea.top) {
            RECT inter{};
            inter.left = std::max(client.left, videoArea.left);
            inter.top = std::max(client.top, videoArea.top);
            inter.right = std::min(client.right, videoArea.right);
            inter.bottom = std::min(client.bottom, videoArea.bottom);
            if (inter.right > inter.left && inter.bottom > inter.top) {
                local = inter;
            }
        }

        POINT tl{local.left, local.top};
        POINT br{local.right, local.bottom};
        if (!mapClientToScreen(h, tl) || !mapClientToScreen(h, br)) return false;

        RECT screen{tl.x, tl.y, br.x, br.y};
        RECT virt = queryVirtualScreen();
        if (virt.right > virt.left && virt.bottom > virt.top) {
            screen.left = std::max(screen.left, virt.left);
            screen.top = std::max(screen.top, virt.top);
            screen.right = std::min(screen.right, virt.right);
            screen.bottom = std::min(screen.bottom, virt.bottom);
        }
        if (screen.right <= screen.left || screen.bottom <= screen.top) return false;
        out = screen;
        return true;
    }

    bool shouldCaptureMouse(HWND h) const {
        return enabled && ready && h &&
               !pausedState.load(std::memory_order_acquire) &&
               focused &&
               !inSizeMove &&
               !pendingNcActivate &&
               isForeground(h) &&
               !isMinimized(h);
    }

    bool shouldHideCursor(UINT hitTest) const {
        return mouseCaptured && hitTest == HTCLIENT && !hostCursor.shows(relativeMode);
    }

    bool pointerOverClient(HWND h) const {
        if (pointerOverClientFn) return pointerOverClientFn(h);
        POINT pt{};
        RECT client{};
        if (!h || !GetCursorPos(&pt) || WindowFromPoint(pt) != h) return false;
        return ScreenToClient(h, &pt) && GetClientRect(h, &client) && PtInRect(&client, pt);
    }

    void applyArrow() {
        hostShapeApplied = false;
        if (cursorShapeFn) {
            cursorShapeFn(0, 0, 0);
        } else if (!cursorVisibleFn) {
            SetCursor(LoadCursor(nullptr, IDC_ARROW));
        }
    }

    void applyHostShape(HWND h) {
        const CursorShape* shape = hostCursor.shape();
        if (!shape) {
            applyArrow();
            return;
        }
        RECT area = videoArea;
        if (area.right <= area.left || area.bottom <= area.top) {
            if (!queryClientRect(h, area)) area = RECT{0, 0, 0, 0};
        }
        const CursorSize size = fitCursor(*shape, area.right - area.left, area.bottom - area.top);
        if (cursorShapeFn) {
            cursorShapeFn(shape->hash, size.width, size.height);
        } else {
            const HCURSOR cursor = cursorHandles.get(*shape, size);
            SetCursor(cursor ? cursor : LoadCursor(nullptr, IDC_ARROW));
        }
        hostShapeApplied = true;
    }

    // Captured, the pointer is hidden unless the host left it out of the video for us to draw.
    void showCapturedPointer(HWND h) {
        const bool draw = hostCursor.shows(relativeMode);
        setLocalCursorVisible(draw);
        if (draw && pointerOverClient(h)) applyHostShape(h);
    }

    // Outside the capture the pointer is the usual arrow.
    void showFreePointer() {
        setLocalCursorVisible(true);
        if (hostShapeApplied) applyArrow();
    }

    // WM_SETCURSOR. False leaves the message to Windows.
    bool setCapturedCursor(HWND h, UINT hitTest) {
        if (!mouseCaptured || hitTest != HTCLIENT) return false;
        if (hostCursor.shows(relativeMode)) {
            applyHostShape(h);
        } else {
            SetCursor(nullptr);
        }
        return true;
    }

    // A message of the cursor channel. An empty one says the pointer is in the video again.
    void hostCursorMessage(HWND h, const uint8_t* data, size_t size) {
        const bool held = hostCursor.held;
        if (!size) {
            hostCursor.forget();
        } else if (!hostCursor.apply(data, size)) {
            return;
        }
        if (mouseCaptured) showCapturedPointer(h);
        followHostPointer(h, held && !hostCursor.held);
    }

    void applyMouseCapture(HWND h, bool on) {
        if (on) {
            RECT clip{};
            if (!computeScreenClipRect(h, clip)) {
                if (mouseCaptured) applyMouseCapture(h, false);
                return;
            }
            if (!applyClipRect(&clip)) {
                if (mouseCaptured) applyMouseCapture(h, false);
                return;
            }
            lastClipRect = clip;
            hasLastClip = true;
            lastClipCheck = Clock::now();
            showCapturedPointer(h);
            setRawInput(h, relativeMode);
            mouseCaptured = true;
            grabbed = true;
        } else {
            bool wasActive = mouseCaptured || hasLastClip || cursorHidden || rawInputActive;
            if (hasLastClip || mouseCaptured) {
                applyClipRect(nullptr);
            }
            hasLastClip = false;
            lastClipRect = RECT{0, 0, 0, 0};
            showFreePointer();
            setRawInput(h, false);
            if (buttons != 0 || wasActive) {
                doReleaseCapture();
            }
            mouseCaptured = false;
            grabbed = false;
            positioned = false;
        }
    }

    void syncMouseCapture(HWND h) {
        if (shouldCaptureMouse(h)) {
            if (!mouseCaptured) {
                applyMouseCapture(h, true);
            } else {
                refreshMouseClip(h);
            }
        } else {
            if (mouseCaptured || hasLastClip || cursorHidden || rawInputActive) {
                applyMouseCapture(h, false);
            }
        }
    }

    void refreshMouseClip(HWND h) {
        if (!mouseCaptured) return;
        if (!shouldCaptureMouse(h)) {
            applyMouseCapture(h, false);
            return;
        }
        RECT clip{};
        if (!computeScreenClipRect(h, clip)) {
            applyMouseCapture(h, false);
            return;
        }
        if (!hasLastClip ||
            clip.left != lastClipRect.left || clip.top != lastClipRect.top ||
            clip.right != lastClipRect.right || clip.bottom != lastClipRect.bottom) {
            if (applyClipRect(&clip)) {
                lastClipRect = clip;
                hasLastClip = true;
                lastClipCheck = Clock::now();
            }
        }
    }

    void ensureClipIntact(HWND h, bool force = true) {
        if (!mouseCaptured || !hasLastClip) return;
        if (!shouldCaptureMouse(h)) {
            applyMouseCapture(h, false);
            return;
        }
        auto now = Clock::now();
        if (!force && now - lastClipCheck < std::chrono::milliseconds(100)) return;
        lastClipCheck = now;
        RECT cur{};
        if (!queryClipRect(cur) ||
            cur.left != lastClipRect.left || cur.top != lastClipRect.top ||
            cur.right != lastClipRect.right || cur.bottom != lastClipRect.bottom) {
            RECT expected{};
            if (computeScreenClipRect(h, expected) && applyClipRect(&expected)) {
                lastClipRect = expected;
                hasLastClip = true;
            }
        }
    }

    void releaseMouse(HWND h) {
        applyClipRect(nullptr);
        hasLastClip = false;
        lastClipRect = RECT{0, 0, 0, 0};
        showFreePointer();
        setRawInput(h, false);
        doReleaseCapture();
        mouseCaptured = false;
        grabbed = false;
        buttons = 0;
        swallowUpMask = 0;
        positioned = false;
    }

    void ensureToastWindow(HWND parent) {
        if ((toastHwnd && IsWindow(toastHwnd)) || !parent) return;
        toastHwnd = nullptr;
        if (!toastBrush) toastBrush = CreateSolidBrush(RGB(17, 24, 39));
        if (!toastFont) {
            toastFont = CreateFontW(-15, 0, 0, 0, FW_SEMIBOLD, FALSE, FALSE, FALSE, DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, DEFAULT_PITCH | FF_SWISS, L"Segoe UI");
        }
        toastHwnd = CreateWindowExW(
            WS_EX_TRANSPARENT | WS_EX_NOACTIVATE,
            L"STATIC",
            L"",
            WS_CHILD | SS_CENTER | SS_CENTERIMAGE | SS_NOPREFIX,
            0, 14, 520, 34,
            parent, nullptr, GetModuleHandleW(nullptr), nullptr);
        if (toastHwnd && toastFont) {
            SendMessageW(toastHwnd, WM_SETFONT, reinterpret_cast<WPARAM>(toastFont), TRUE);
        }
    }

    void showToast(HWND parent, const wchar_t* text, bool persistent, unsigned durationMs = 2500) {
        if (!text) return;
        toastText = text;
        toastVisible = true;
        toastPersistent = persistent;
        toastExpires = persistent ? Clock::time_point{} : (Clock::now() + std::chrono::milliseconds(durationMs));
        if (toastSinkFn) {
            toastSinkFn(parent, text, persistent);
            return;
        }
        if (!parent) return;
        ensureToastWindow(parent);
        if (!toastHwnd) return;
        SetWindowTextW(toastHwnd, text);
        layoutToast(parent);
        ShowWindow(toastHwnd, SW_SHOWNA);
        SetWindowPos(toastHwnd, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        InvalidateRect(toastHwnd, nullptr, TRUE);
    }

    void hideToast() {
        toastVisible = false;
        toastPersistent = false;
        toastText.clear();
        if (toastHwnd && IsWindow(toastHwnd)) {
            ShowWindow(toastHwnd, SW_HIDE);
        }
    }

    void layoutToast(HWND parent) {
        if (!toastHwnd || !parent || !IsWindow(toastHwnd)) return;
        RECT rc{};
        if (!GetClientRect(parent, &rc)) return;
        LONG cw = rc.right - rc.left;
        if (cw < 40) return;
        LONG w = std::min<LONG>(std::max<LONG>(320, LONG(toastText.size()) * 9 + 44), cw - 24);
        LONG h = 34;
        LONG tx = (cw - w) / 2;
        LONG ty = 14;
        SetWindowPos(toastHwnd, HWND_TOP, tx, ty, w, h, SWP_NOACTIVATE);
    }

    void tickToast() {
        if (toastVisible && !toastPersistent && Clock::now() >= toastExpires) {
            hideToast();
        }
    }

    LRESULT colorStatic(HDC hdc, HWND ctl) {
        if (!toastHwnd || ctl != toastHwnd || !toastBrush) return 0;
        SetTextColor(hdc, RGB(248, 250, 252));
        SetBkColor(hdc, RGB(17, 24, 39));
        return reinterpret_cast<LRESULT>(toastBrush);
    }

    void destroyToast() {
        toastHwnd = nullptr;
        toastVisible = false;
        toastPersistent = false;
        toastText.clear();
        if (toastFont) {
            DeleteObject(toastFont);
            toastFont = nullptr;
        }
        if (toastBrush) {
            DeleteObject(toastBrush);
            toastBrush = nullptr;
        }
    }

    void tick(HWND h) {
        tickToast();
        if (!h || !ready || !enabled) return;
        if (mouseCaptured) {
            if (!shouldCaptureMouse(h)) {
                applyMouseCapture(h, false);
            } else {
                ensureClipIntact(h, false);
            }
        } else if (shouldCaptureMouse(h)) {
            applyMouseCapture(h, true);
        }
    }

    void setFullscreen(HWND h, bool fs) {
        fullscreenState.store(fs, std::memory_order_release);
        if (h) {
            title(h);
            layoutToast(h);
            if (mouseCaptured) {
                refreshMouseClip(h);
            }
        }
    }

    void setVideoArea(RECT r) { videoArea = r; }

    void setVideoArea(HWND h, RECT r) {
        videoArea = r;
        if (h && mouseCaptured) {
            refreshMouseClip(h);
        }
        // A new size of the video is a new size of the pointer.
        if (mouseCaptured && hostCursor.shows(relativeMode)) showCapturedPointer(h);
    }

    void setRelativeMode(HWND h, bool rel) {
        if (rel == relativeMode) return;
        relativeMode = rel;
        absolute = !relativeMode;
        positioned = false;
        x = y = 0;
        if (mouseCaptured) {
            // Keep ClipCursor active; only the raw input and the pointer change.
            setRawInput(h, relativeMode);
            showCapturedPointer(h);
        }
        if (h) title(h);
    }

    // Puts the pointer of this computer where the other one left its own.
    void placePointer(HWND h) {
        RECT area = videoArea;
        if (area.right <= area.left || area.bottom <= area.top) {
            if (!queryClientRect(h, area)) return;
        }
        POINT pt{placeInArea(hostCursor.atX, area.left, area.right),
                 placeInArea(hostCursor.atY, area.top, area.bottom)};
        if (!mapClientToScreen(h, pt)) return;
        if (pointerPlaceFn) pointerPlaceFn(pt);
        else SetCursorPos(pt.x, pt.y);
    }

    // `returned` says that the program there has just given the pointer back.
    void followHostPointer(HWND h, bool returned) {
        if (!autoMouse.on) return;
        const bool rel = autoMouse.relative(hostCursor);
        if (rel == relativeMode) return;
        returned = returned && !rel && mouseCaptured;
        if (returned) placePointer(h); // while it is still hidden
        setRelativeMode(h, rel);
        if (!mouseCaptured) return;
        if (returned) {
            // Without a place the packet says the pointer is out of the image, and the other
            // computer lets go of a button that is still down.
            x = hostCursor.atX;
            y = hostCursor.atY;
            positioned = true;
        }
        last = {};
        send(h);
    }

    void toggleMouseMode(HWND h) {
        setRelativeMode(h, autoMouse.toggle(relativeMode, hostCursor));
        showToast(h,
                  autoMouse.on   ? L"Mouse: Automático · Ctrl+Alt+Shift+M para alternar"
                  : relativeMode ? L"Mouse: Jogo (Relativo) · Ctrl+Alt+Shift+M para alternar"
                                 : L"Mouse: Desktop (Absoluto) · Ctrl+Alt+Shift+M para alternar",
                  false);
    }

    void emitPacket(const unsigned char packet[24]) {
        if (packetSinkFn) {
            packetSinkFn(packet);
            return;
        }
        if (_write(1, packet, 24) != 24) PostQuitMessage(1);
    }

    // Stdout is only a pipe to the Rust player when input or the microphone is on.
    void requestKeyframe() {
        if (!enabled && !microphone) return;
        unsigned char packet[24]{};
        packet[4] = 22;
        emitPacket(packet);
    }

    void key(unsigned char kind, unsigned char code = 0) {
        unsigned char packet[24]{};
        packet[4] = 16;
        packet[5] = kind;
        packet[6] = code;
        emitPacket(packet);
    }

    void clearHookState() {
        std::lock_guard<std::mutex> lock(llMutex);
        memset(llIntercepted, 0, sizeof(llIntercepted));
        memset(llSwallowUp, 0, sizeof(llSwallowUp));
        llMods = 0;
        llKeyQueue.clear();
    }

    void markLocalHotkeyFromWm(unsigned char scan, WPARAM act) {
        std::lock_guard<std::mutex> lock(llMutex);
        if (scan != 0) {
            llIntercepted[scan] = true;
            llSwallowUp[scan] = true;
        }
        if (act == ActTogglePause || act == ActToggleSysShortcuts) {
            for (size_t i = 0; i < 256; ++i) {
                if (llIntercepted[i]) llSwallowUp[i] = true;
            }
        }
    }

    void drainHookKeys() {
        std::vector<std::pair<unsigned char, unsigned char>> local;
        {
            std::lock_guard<std::mutex> lock(llMutex);
            if (llKeyQueue.empty()) return;
            local.swap(llKeyQueue);
        }
        for (const auto& item : local) {
            key(item.first, item.second);
        }
    }

    void startHook() {
        if (!desktop || !installOsHook || hookThread.joinable()) return;
        gHookOwner.store(this, std::memory_order_release);
        hookReadyEvent = CreateEventW(nullptr, TRUE, FALSE, nullptr);
        hookThread = std::thread([this]() {
            MSG msg{};
            PeekMessageW(&msg, nullptr, WM_USER, WM_USER, PM_NOREMOVE);
            hookThreadId.store(GetCurrentThreadId(), std::memory_order_release);
            HHOOK hook = SetWindowsHookExW(WH_KEYBOARD_LL, lowLevelKeyboardProc, GetModuleHandleW(nullptr), 0);
            if (!hook) {
                fprintf(stderr, "sys_keys_hook=unavailable err=%lu\n", GetLastError());
            } else {
                fprintf(stderr, "sys_keys_hook=active\n");
            }
            if (hookReadyEvent) SetEvent(hookReadyEvent);
            if (hook) {
                while (GetMessageW(&msg, nullptr, 0, 0) > 0) {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                UnhookWindowsHookEx(hook);
            }
            hookThreadId.store(0, std::memory_order_release);
        });
        if (hookReadyEvent) {
            WaitForSingleObject(hookReadyEvent, 500);
            CloseHandle(hookReadyEvent);
            hookReadyEvent = nullptr;
        }
    }

    void shutdownHook() {
        DWORD tid = hookThreadId.load(std::memory_order_acquire);
        if (tid != 0) {
            PostThreadMessageW(tid, WM_QUIT, 0, 0);
        }
        if (hookThread.joinable()) {
            hookThread.join();
        }
        PlayerInput* expected = this;
        gHookOwner.compare_exchange_strong(expected, nullptr, std::memory_order_acq_rel);
        clearHookState();
    }

    void dispatchLocalAction(HWND h, WPARAM act) {
        if (actionSinkFn) {
            actionSinkFn(act);
            return;
        }
        if (h) PostMessageW(h, WM_APP_LOCAL_ACTION, act, 0);
    }

    bool processLowLevelKey(DWORD vkCode, DWORD scanCode, DWORD flags, bool down) {
        HWND h = targetHwnd.load(std::memory_order_acquire);
        bool notifyDrain = false;
        WPARAM pendingAction = ActNone;
        bool swallow = false;
        {
            std::lock_guard<std::mutex> lock(llMutex);
            bool active = desktop && readyState.load(std::memory_order_acquire) &&
                          !pausedState.load(std::memory_order_acquire) &&
                          focusedState.load(std::memory_order_acquire) &&
                          shouldCaptureSysShortcuts() &&
                          isForeground(h);

            // Swallow fake Left Ctrl emitted before Right Alt (ABNT2 AltGr) while capturing.
            if (vkCode == VK_LCONTROL && scanCode == 0x21D) {
                return active;
            }

            unsigned char scan = resolveHookScanCode(vkCode, scanCode, flags);
            unsigned modBit = modBitForVk(vkCode);

            if (!down) {
                if (modBit) llMods &= ~modBit;
                if (!scan || !llIntercepted[scan]) {
                    return false;
                }
                llIntercepted[scan] = false;
                if (llSwallowUp[scan]) {
                    llSwallowUp[scan] = false;
                    return true;
                }
                if (active) {
                    llKeyQueue.emplace_back(0, scan);
                    notifyDrain = true;
                }
                swallow = true;
            } else {
                if (!active) {
                    return false;
                }
                if (modBit) llMods |= modBit;

                bool ctrl = (llMods & MOD_CTRL_MASK) != 0 || asyncDown(VK_CONTROL);
                bool alt = (llMods & MOD_ALT_MASK) != 0 || asyncDown(VK_MENU);
                bool shift = (llMods & MOD_SHIFT_MASK) != 0 || asyncDown(VK_SHIFT);
                bool win = (llMods & MOD_WIN_MASK) != 0;

                if (ctrl && alt && shift && !win) {
                    WPARAM act = localActionForKey(vkCode);
                    if (act != ActNone) {
                        bool isRepeat = scan != 0 && llIntercepted[scan];
                        if (!isRepeat) {
                            llKeyQueue.emplace_back(2, 0);
                            notifyDrain = true;
                            pendingAction = act;
                            if (act == ActTogglePause || act == ActToggleSysShortcuts) {
                                // Swallow upcoming KeyUps for all currently intercepted keys so no stray ups leak.
                                for (size_t i = 0; i < 256; ++i) {
                                    if (llIntercepted[i]) llSwallowUp[i] = true;
                                }
                            }
                        }
                        if (scan != 0) {
                            llIntercepted[scan] = true;
                            llSwallowUp[scan] = true;
                        }
                        swallow = true;
                    }
                }
                if (!swallow && scan != 0) {
                    llIntercepted[scan] = true;
                    llSwallowUp[scan] = false;
                    llKeyQueue.emplace_back(1, scan);
                    notifyDrain = true;
                    swallow = true;
                }
            }
        }
        if (notifyDrain) {
            if (packetSinkFn) {
                drainHookKeys();
            } else if (h) {
                PostMessageW(h, WM_APP_DRAIN_KEYS, 0, 0);
            }
        }
        if (pendingAction != ActNone) {
            dispatchLocalAction(h, pendingAction);
        }
        return swallow;
    }

    void sendChord(const unsigned char chord[3]) {
        key(2);
        for (int i = 0; i < 3; ++i) {
            if (chord[i]) key(1, chord[i]);
        }
        for (int i = 2; i >= 0; --i) {
            if (chord[i]) key(0, chord[i]);
        }
    }

    void handleLocalAction(HWND h, WPARAM act) {
        static constexpr unsigned char chords[][3] = {
            {0xdb}, {0x38, 0x0f}, {0xdb, 0x0f}, {0xdb, 0x20}, {0xdb, 0x13}, {0x1d, 0x2a, 0x01}
        };
        if (act >= ActChord1 && act <= ActChord6) {
            if (desktop && !pausedState.load(std::memory_order_acquire)) {
                sendChord(chords[act - ActChord1]);
            }
            return;
        }
        switch (act) {
            case ActQuit:
                if (desktop) key(2);
                releaseMouse(h);
                PostQuitMessage(0);
                return;
            case ActMouseGrab:
                if (!pausedState.load(std::memory_order_acquire) && enabled) {
                    if (desktop) key(2);
                    toggleMouseMode(h);
                }
                return;
            case ActMinimize:
                if (desktop) key(2);
                applyMouseCapture(h, false);
                if (h) ShowWindow(h, SW_MINIMIZE);
                break;
            case ActOverlay:
                if (desktop) key(2);
                metrics.toggle(h);
                break;
            case ActFullscreen:
                if (desktop) key(2);
                if (onFullscreenToggle) onFullscreenToggle(h);
                break;
            case ActMicMute:
                toggleMic(h);
                break;
            case ActTogglePause: {
                bool next = !pausedState.load(std::memory_order_acquire);
                pausedState.store(next, std::memory_order_release);
                if (desktop) key(2);
                if (next) {
                    buttons = 0;
                    swallowUpMask = 0;
                    lastKeyActive = false;
                    applyMouseCapture(h, false);
                    showToast(h, L"Mouse liberado — clique na janela ou pressione Ctrl+Alt+Shift+Z para capturar", true);
                } else {
                    pendingNcActivate = false;
                    syncMouseCapture(h);
                    showToast(h, L"Mouse capturado — Ctrl+Alt+Shift+Z para liberar", false, 2500);
                }
                break;
            }
            case ActToggleSysShortcuts: {
                bool next = !shouldCaptureSysShortcuts();
                overrideActive.store(true, std::memory_order_release);
                overrideValue.store(next, std::memory_order_release);
                if (desktop) key(2);
                break;
            }
            default:
                return;
        }
        if (h) title(h);
    }

    // The state goes out at once: the voice has to stop now, not at the next heartbeat.
    void toggleMic(HWND h) {
        if (!microphone) return;
        muted = !muted;
        last = {};
        send(h);
        showToast(h,
                  muted ? L"Microfone desligado — Ctrl+Alt+Shift+F8 para ligar"
                        : L"Microfone ligado — Ctrl+Alt+Shift+F8 para silenciar",
                  false);
    }

    void title(HWND h) {
        if (desktop) {
            const std::wstring voice = !microphone ? L"" : muted ? L"  |  F8: mic desligado" : L"  |  F8: mic ativo";
            if (pausedState.load(std::memory_order_acquire)) {
                setWindowTitle(h, (L"Stream  |  Mouse liberado  |  Clique ou Ctrl+Alt+Shift+Z para capturar  |  Q: sair" + voice).c_str());
                return;
            }
            bool cap = shouldCaptureSysShortcuts();
            setWindowTitle(
                h,
                ((cap
                    ? L"Stream  |  Atalhos: Host (Ctrl+Alt+Shift+K)  |  Z: liberar mouse  |  X: tela cheia  |  M: modo mouse  |  Q: sair"
                    : L"Stream  |  Atalhos: Local (Ctrl+Alt+Shift+K)  |  Z: liberar mouse  |  X: tela cheia  |  M: modo mouse  |  Q: sair") + voice).c_str());
            return;
        }
        if (enabled && pausedState.load(std::memory_order_acquire)) {
            setWindowTitle(h, L"Stream  |  Mouse liberado  |  Clique ou Ctrl+Alt+Shift+Z para capturar");
            return;
        }
        if (microphone) {
            setWindowTitle(h, muted ? L"Stream  |  Mic desligado  |  F8" : L"Stream  |  MIC ATIVO  |  F8 silenciar");
        } else if (enabled) {
            setWindowTitle(
                h,
                relativeMode
                    ? L"Stream  |  Mouse: Jogo (Ctrl+Alt+Shift+M)  |  Z: liberar mouse"
                    : L"Stream  |  Mouse: Desktop (Ctrl+Alt+Shift+M)  |  Z: liberar mouse");
        }
    }

    void init(HWND h) {
        if (!enabled && !microphone) return;
        if (!packetSinkFn) _setmode(_fileno(stdout), _O_BINARY);
        if (const char* envMode = getenv("STREAM_MOUSE")) {
            if (!strcmp(envMode, "relative")) relativeMode = true;
            else if (!strcmp(envMode, "absolute")) relativeMode = false;
        }
        if (autoMouse.on) relativeMode = autoMouse.relative(hostCursor);
        absolute = !relativeMode;
        ready = true;
        inSizeMove = false;
        pendingNcActivate = false;
        focused = isForeground(h);
        targetHwnd.store(h, std::memory_order_release);
        focusedState.store(focused, std::memory_order_release);
        readyState.store(true, std::memory_order_release);
        title(h);
        if (desktop && installOsHook) startHook();
        if (enabled && installOsHook) sensors.start((relativeMode || autoMouse.on) && flag("STREAM_GYRO"), touch && flag("STREAM_TOUCHPAD"));
        if (enabled) syncMouseCapture(h);
    }

    void onFocusLost(HWND h) {
        focused = false;
        focusedState.store(false, std::memory_order_release);
        inSizeMove = false;
        pendingNcActivate = false;
        if (desktop) {
            clearHookState();
            key(2);
            lastKeyActive = false;
        }
        applyMouseCapture(h, false);
        contacts.clear();
        pen[0] = 0;
        positioned = false;
        keys = 0;
        buttons = 0;
        swallowUpMask = 0;
        last = {};
    }

    static unsigned mouseButtonBit(UINT msg, WPARAM w) {
        switch (msg) {
            case WM_LBUTTONDOWN:
            case WM_LBUTTONUP: return 1u;
            case WM_RBUTTONDOWN:
            case WM_RBUTTONUP: return 2u;
            case WM_MBUTTONDOWN:
            case WM_MBUTTONUP: return 4u;
            case WM_XBUTTONDOWN:
            case WM_XBUTTONUP: return (HIWORD(w) == XBUTTON1) ? 8u : 16u;
            default: return 0u;
        }
    }

    void event(HWND h, UINT msg, WPARAM w, LPARAM l) {
        if (!enabled && !microphone) return;
        if (!ready && msg != WM_DESTROY) return;

        if (msg == WM_DESTROY) {
            focused = false;
            focusedState.store(false, std::memory_order_release);
            ready = false;
            readyState.store(false, std::memory_order_release);
            targetHwnd.store(nullptr, std::memory_order_release);
            inSizeMove = false;
            pendingNcActivate = false;
            if (desktop) {
                clearHookState();
                key(2);
                lastKeyActive = false;
            }
            releaseMouse(h);
            shutdownHook();
            sensors.stop();
            contacts.clear();
            toastHwnd = nullptr;
            toastVisible = false;
            toastPersistent = false;
            return;
        }

        if (msg == WM_ENTERSIZEMOVE) {
            inSizeMove = true;
            applyMouseCapture(h, false);
            return;
        }
        if (msg == WM_EXITSIZEMOVE) {
            inSizeMove = false;
            pendingNcActivate = true;
            return;
        }
        if (msg == WM_MOUSEACTIVATE) {
            UINT hitTest = LOWORD(l);
            if (hitTest != HTCLIENT) {
                pendingNcActivate = true;
                applyMouseCapture(h, false);
            } else {
                pendingNcActivate = false;
            }
            return;
        }
        if (msg == WM_ACTIVATE) {
            if (LOWORD(w) == WA_INACTIVE || HIWORD(w) != 0) {
                onFocusLost(h);
            } else {
                focused = true;
                focusedState.store(true, std::memory_order_release);
                syncMouseCapture(h);
            }
            return;
        }
        if (msg == WM_ACTIVATEAPP) {
            if (w == FALSE) {
                onFocusLost(h);
            } else if (isForeground(h)) {
                focused = true;
                focusedState.store(true, std::memory_order_release);
                syncMouseCapture(h);
            }
            return;
        }
        if (msg == WM_KILLFOCUS) {
            onFocusLost(h);
            return;
        }
        if (msg == WM_SETFOCUS) {
            focused = true;
            focusedState.store(true, std::memory_order_release);
            syncMouseCapture(h);
            return;
        }
        if (msg == WM_SIZE) {
            if (w == SIZE_MINIMIZED) {
                applyMouseCapture(h, false);
            } else {
                layoutToast(h);
                syncMouseCapture(h);
            }
            return;
        }
        if (msg == WM_MOVE || msg == WM_WINDOWPOSCHANGED || msg == WM_DISPLAYCHANGE) {
            if (msg == WM_WINDOWPOSCHANGED) layoutToast(h);
            if (mouseCaptured) {
                refreshMouseClip(h);
            } else if (msg == WM_DISPLAYCHANGE) {
                syncMouseCapture(h);
            }
            return;
        }
        if (msg == WM_POINTERCAPTURECHANGED) {
            contacts.clear();
            return;
        }
        if (msg == WM_CAPTURECHANGED) {
            buttons = 0;
            swallowUpMask = 0;
            return;
        }

        if (!isForeground(h)) return;
        focused = true;
        focusedState.store(true, std::memory_order_release);

        if (msg == WM_KEYDOWN || msg == WM_KEYUP || msg == WM_SYSKEYDOWN || msg == WM_SYSKEYUP) {
            bool down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            auto held = [this](int vk) {
                if (asyncKeyDownFn) return asyncKeyDownFn(vk);
                return (GetKeyState(vk) & 0x8000) != 0;
            };
            bool local = held(VK_CONTROL) && held(VK_SHIFT) && held(VK_MENU) && !held(VK_LWIN) && !held(VK_RWIN);
            if (down && local) {
                WPARAM act = localActionForKey(w);
                bool allowedInMode = desktop || (enabled && (act == ActTogglePause || act == ActMouseGrab ||
                                                             act == ActQuit || act == ActOverlay ||
                                                             act == ActFullscreen || act == ActMinimize)) ||
                                     (microphone && act == ActMicMute);
                if (act != ActNone && allowedInMode) {
                    if (l & (1L << 30)) return;
                    if (pausedState.load(std::memory_order_acquire) && act != ActTogglePause &&
                        act != ActToggleSysShortcuts && act != ActQuit && act != ActMinimize &&
                        act != ActOverlay && act != ActFullscreen && act != ActMicMute) {
                        return;
                    }
                    if (desktop) {
                        unsigned char scan = resolveWmKeyScanCode(w, l);
                        markLocalHotkeyFromWm(scan, act);
                    }
                    handleLocalAction(h, act);
                    return;
                }
            }
            if (!down && desktop) {
                unsigned char scan = resolveWmKeyScanCode(w, l);
                if (scan != 0) {
                    std::lock_guard<std::mutex> lock(llMutex);
                    if (llSwallowUp[scan]) {
                        llIntercepted[scan] = false;
                        llSwallowUp[scan] = false;
                        return;
                    }
                }
            }
            if (desktop) {
                if (pausedState.load(std::memory_order_acquire)) return;
                unsigned char scan = resolveWmKeyScanCode(w, l);
                if (scan) key(down, scan);
                return;
            }
            if (msg == WM_KEYDOWN && w == VK_F8 && !(l & (1L << 30)) && microphone) {
                toggleMic(h);
                title(h);
                return;
            }
            if (pausedState.load(std::memory_order_acquire)) return;
            if (enabled && (msg == WM_KEYDOWN || msg == WM_KEYUP)) {
                const unsigned char gameKeys[] = {'W', 'A', 'S', 'D', VK_SPACE, 'E', 'F'};
                for (unsigned i = 0; i < 7; i++) {
                    if (w == gameKeys[i]) {
                        if (msg == WM_KEYDOWN) keys |= 1u << i;
                        else keys &= ~(1u << i);
                    }
                }
            }
            return;
        }

        const bool isAnyBtnDown = msg == WM_LBUTTONDOWN || msg == WM_RBUTTONDOWN ||
                                  msg == WM_MBUTTONDOWN || msg == WM_XBUTTONDOWN;
        const bool isAnyBtnUp = msg == WM_LBUTTONUP || msg == WM_RBUTTONUP ||
                                msg == WM_MBUTTONUP || msg == WM_XBUTTONUP;

        // While paused/released, clicking inside HTCLIENT immediately re-captures
        // the mouse and swallows both that click and its matching *BUTTONUP.
        if (pausedState.load(std::memory_order_acquire)) {
            if (enabled && isAnyBtnDown) {
                swallowUpMask |= mouseButtonBit(msg, w);
                handleLocalAction(h, ActTogglePause);
            }
            return;
        }

        if (isAnyBtnUp) {
            unsigned bit = mouseButtonBit(msg, w);
            if (bit && (swallowUpMask & bit)) {
                swallowUpMask &= ~bit;
                return;
            }
        }

        if (enabled && pendingNcActivate) {
            if (msg == WM_MOUSEMOVE) {
                bool anyHeld = (w & (MK_LBUTTON | MK_RBUTTON | MK_MBUTTON | MK_XBUTTON1 | MK_XBUTTON2)) != 0;
                if (!anyHeld) {
                    pendingNcActivate = false;
                    syncMouseCapture(h);
                }
            } else if (isAnyBtnDown) {
                pendingNcActivate = false;
                syncMouseCapture(h);
            }
        }

        if (enabled && (msg == WM_MOUSEMOVE || isAnyBtnDown || msg == WM_INPUT)) {
            if (mouseCaptured) {
                ensureClipIntact(h, false);
            } else if (shouldCaptureMouse(h)) {
                syncMouseCapture(h);
            }
        }

        if (desktop && (msg == WM_MOUSEWHEEL || msg == WM_MOUSEHWHEEL)) {
            unsigned char p[24]{};
            p[4] = 17;
            int offset = msg == WM_MOUSEWHEEL ? 5 : 7;
            unsigned short delta = HIWORD(w);
            p[offset] = static_cast<unsigned char>(delta >> 8);
            p[offset + 1] = static_cast<unsigned char>(delta);
            emitPacket(p);
            return;
        }
        if (!enabled) return;

        if (touch && !sensors.touch && (msg == WM_POINTERDOWN || msg == WM_POINTERUPDATE || msg == WM_POINTERUP)) {
            contacts.touch(h, w, msg);
            last = {};
        }
        // Do not turn the primary touch into an extra left click.
        if (touch && msg >= WM_MOUSEFIRST && msg <= WM_MOUSELAST &&
            (GetMessageExtraInfo() & 0xffffff80) == 0xff515780) return;

        if (absolute && ink && (msg == WM_POINTERDOWN || msg == WM_POINTERUPDATE || msg == WM_POINTERUP)) {
            POINTER_PEN_INFO info{};
            if (GetPointerPenInfo(GET_POINTERID_WPARAM(w), &info)) {
                RECT client{};
                queryClientRect(h, client);
                RECT r = (videoArea.right > videoArea.left && videoArea.bottom > videoArea.top) ? videoArea : client;
                POINT pt = info.pointerInfo.ptPixelLocation;
                if (!ScreenToClient(h, &pt)) return;
                positioned = true;
                long rw = std::max(1L, r.right - r.left - 1);
                long rh = std::max(1L, r.bottom - r.top - 1);
                x = unsigned(std::clamp((pt.x - r.left) * 65535LL / rw, 0LL, 65535LL));
                y = unsigned(std::clamp((pt.y - r.top) * 65535LL / rh, 0LL, 65535LL));
                pen[0] = msg != WM_POINTERUP && (info.pointerInfo.pointerFlags & POINTER_FLAG_INCONTACT);
                pen[1] = info.pressure >> 8;
                pen[2] = info.pressure;
                pen[3] = info.tiltX;
                pen[4] = info.tiltY;
                last = {};
            }
        }

        bool click = msg == WM_LBUTTONDOWN || msg == WM_LBUTTONUP || msg == WM_RBUTTONDOWN || msg == WM_RBUTTONUP;
        if (desktop && (msg == WM_MBUTTONDOWN || msg == WM_MBUTTONUP || msg == WM_XBUTTONDOWN || msg == WM_XBUTTONUP)) {
            click = true;
            unsigned bit = mouseButtonBit(msg, w);
            if (msg == WM_MBUTTONDOWN || msg == WM_XBUTTONDOWN) {
                buttons |= static_cast<unsigned char>(bit);
                if (!releaseCaptureFn) SetCapture(h);
            } else {
                buttons &= static_cast<unsigned char>(~bit);
                if (!buttons) doReleaseCapture();
            }
        }
        if (msg == WM_LBUTTONDOWN || msg == WM_RBUTTONDOWN) {
            buttons |= msg == WM_LBUTTONDOWN ? 1 : 2;
            if (!releaseCaptureFn) SetCapture(h);
        }
        if (msg == WM_LBUTTONUP || msg == WM_RBUTTONUP) {
            buttons &= msg == WM_LBUTTONUP ? ~1u : ~2u;
            if (!buttons) doReleaseCapture();
        }
        if ((msg == WM_MOUSEMOVE || click) && absolute) {
            positioned = true;
            RECT client{};
            queryClientRect(h, client);
            RECT r = (videoArea.right > videoArea.left && videoArea.bottom > videoArea.top) ? videoArea : client;
            auto norm = [](long p, long lo, long hi) {
                return unsigned(std::clamp((p - lo) * 65535LL / std::max(1L, hi - lo - 1), 0LL, 65535LL));
            };
            x = norm(short(LOWORD(l)), r.left, r.right);
            y = norm(short(HIWORD(l)), r.top, r.bottom);
        }
        if (desktop && click) {
            last = {};
            send(h);
        }
        if (msg == WM_MOUSEMOVE && absolute) {
            send(h);
        }
        if (msg == WM_INPUT && !absolute && GET_RAWINPUT_CODE_WPARAM(w) == RIM_INPUT) {
            RAWINPUT raw{};
            UINT size = sizeof(raw);
            if (GetRawInputData((HRAWINPUT)l, RID_INPUT, &raw, &size, sizeof(RAWINPUTHEADER)) == sizeof(raw) &&
                raw.header.dwType == RIM_TYPEMOUSE && !(raw.data.mouse.usFlags & MOUSE_MOVE_ABSOLUTE)) {
                x += unsigned(raw.data.mouse.lLastX);
                y += unsigned(raw.data.mouse.lLastY);
                send(h);
            }
        }
    }

    // How long the window loop may sleep: movement held back by the 2 ms limit has no other wake-up.
    DWORD waitLimit(DWORD limit, Clock::time_point now) const {
        if (!enabled || (x == sentX && y == sentY)) return limit;
        auto left = last + std::chrono::milliseconds(2) - now;
        if (left <= Clock::duration::zero()) return 0;
        auto ms = std::chrono::duration_cast<std::chrono::milliseconds>(left + std::chrono::microseconds(999));
        return std::min(limit, static_cast<DWORD>(ms.count()));
    }

    void send(HWND h) {
        if (!h || (!enabled && !microphone)) return;
        auto now = Clock::now();
        if (now - last < std::chrono::milliseconds(enabled ? 2 : 100)) return;
        last = now;
        sentX = x;
        sentY = y;
        bool active = enabled && focused && !pausedState.load(std::memory_order_acquire) && isForeground(h);
        if (desktop) {
            if (active) {
                if (!lastKeyActive || now - lastKeyHeartbeat >= std::chrono::milliseconds(50)) {
                    key(3);
                    lastKeyHeartbeat = now;
                    lastKeyActive = true;
                }
            } else if (lastKeyActive) {
                key(2);
                lastKeyActive = false;
            }
        }
        unsigned unused[2]{}; // the gyroscope only moves the relative mouse
        sensors.poll(active, absolute ? unused[0] : x, absolute ? unused[1] : y, contacts);
        if (touch) contacts.send(active, muted);
        unsigned char packet[24]{};
        memcpy(packet + 18, pen, 6);
        auto store = [](unsigned char* p, unsigned v) {
            for (int i = 0; i < 4; ++i) p[i] = (unsigned char)(v >> (24 - 8 * i));
        };
        store(packet, ++seq);
        packet[4] = 10;
        packet[5] = keys;
        store(packet + 6, x);
        store(packet + 10, y);
        packet[14] = active && (!absolute || positioned);
        packet[15] = buttons & 3;
        if (desktop) packet[18] = buttons & 28;
        packet[16] = absolute;
        packet[17] = muted;
        if (packetSinkFn) {
            packetSinkFn(packet);
            return;
        }
        if (_write(1, packet, sizeof(packet)) != sizeof(packet)) throw std::runtime_error("local input channel");
    }
};

static LRESULT CALLBACK lowLevelKeyboardProc(int nCode, WPARAM wParam, LPARAM lParam) {
    if (nCode == HC_ACTION && lParam) {
        PlayerInput* owner = gHookOwner.load(std::memory_order_acquire);
        if (owner) {
            const auto* info = reinterpret_cast<const KBDLLHOOKSTRUCT*>(lParam);
            if (!(info->flags & LLKHF_INJECTED)) {
                bool down = (wParam == WM_KEYDOWN || wParam == WM_SYSKEYDOWN);
                bool up = (wParam == WM_KEYUP || wParam == WM_SYSKEYUP);
                if ((down || up) && owner->processLowLevelKey(info->vkCode, info->scanCode, info->flags, down)) {
                    return 1;
                }
            }
        }
    }
    return CallNextHookEx(nullptr, nCode, wParam, lParam);
}

static PlayerInput controls;
