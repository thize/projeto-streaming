#pragma once
// Keyboard/mouse input handler for the Windows native player.
// Supports Artemis/Moonlight-style system shortcut passthrough via a dedicated
// WH_KEYBOARD_LL thread when active (never / fullscreen / always + live toggle).
#include "extra_input.h"
#include <atomic>
#include <mutex>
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
        case VK_PAUSE: return 0x45;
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
        case VK_PAUSE: return 0x45;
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
    bool desktop = flag("STREAM_DESKTOP_INPUT"), ready = false, grabbed = false;
    bool touch = flag("STREAM_TOUCH") && !desktop;
    bool microphone = getenv("STREAM_MIC_GRANTED") != nullptr;
    bool muted = false, focused = false, positioned = false;
    const char* mode = getenv("STREAM_MOUSE");
    bool absolute = mode && !strcmp(mode, "absolute");
    bool enabled = absolute || (mode && !strcmp(mode, "relative"));
    unsigned seq = 0, x = 0, y = 0;
    unsigned char pen[6]{};
    bool ink = getenv("STREAM_PEN") && atoi(getenv("STREAM_PEN")) == 1;
    unsigned char keys = 0, buttons = 0;
    RECT videoArea{0, 0, 0, 0};
    Clock::time_point last{};
    Clock::time_point lastKeyHeartbeat{};
    bool lastKeyActive = false;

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

    std::mutex llMutex;
    bool llIntercepted[256]{};
    bool llSwallowUp[256]{};
    unsigned llMods = 0;
    std::vector<std::pair<unsigned char, unsigned char>> llKeyQueue;

    std::thread hookThread;
    std::atomic<DWORD> hookThreadId{0};
    HANDLE hookReadyEvent = nullptr;

    ~PlayerInput() {
        shutdownHook();
    }

    bool isForeground(HWND h) const {
        if (foregroundCheckFn) return foregroundCheckFn(h);
        return h && GetForegroundWindow() == h;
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

    void setFullscreen(HWND h, bool fs) {
        fullscreenState.store(fs, std::memory_order_release);
        if (h) title(h);
    }

    void setVideoArea(RECT r) { videoArea = r; }

    void key(unsigned char kind, unsigned char code = 0) {
        unsigned char packet[24]{};
        packet[4] = 16;
        packet[5] = kind;
        packet[6] = code;
        if (packetSinkFn) {
            packetSinkFn(packet);
            return;
        }
        if (_write(1, packet, 24) != 24) PostQuitMessage(1);
    }

    void clearHookState() {
        std::lock_guard<std::mutex> lock(llMutex);
        memset(llIntercepted, 0, sizeof(llIntercepted));
        memset(llSwallowUp, 0, sizeof(llSwallowUp));
        llMods = 0;
        llKeyQueue.clear();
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
        if (!desktop || hookThread.joinable()) return;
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
            if (!pausedState.load(std::memory_order_acquire)) {
                sendChord(chords[act - ActChord1]);
            }
            return;
        }
        switch (act) {
            case ActQuit:
                key(2);
                PostQuitMessage(0);
                return;
            case ActMouseGrab:
                if (!pausedState.load(std::memory_order_acquire)) {
                    key(2);
                    grab(h, !grabbed);
                }
                break;
            case ActMinimize:
                key(2);
                ShowWindow(h, SW_MINIMIZE);
                break;
            case ActOverlay:
                key(2);
                metrics.toggle(h);
                break;
            case ActFullscreen:
                key(2);
                if (onFullscreenToggle) onFullscreenToggle(h);
                break;
            case ActMicMute:
                if (microphone) muted = !muted;
                break;
            case ActTogglePause: {
                bool next = !pausedState.load(std::memory_order_acquire);
                pausedState.store(next, std::memory_order_release);
                key(2);
                if (next) {
                    grab(h, false);
                    buttons = 0;
                    lastKeyActive = false;
                }
                break;
            }
            case ActToggleSysShortcuts: {
                bool next = !shouldCaptureSysShortcuts();
                overrideActive.store(true, std::memory_order_release);
                overrideValue.store(next, std::memory_order_release);
                key(2);
                break;
            }
            default:
                return;
        }
        if (h) title(h);
    }

    void grab(HWND h, bool on) {
        if (on == grabbed) return;
        RAWINPUTDEVICE dev{1, 2, on ? 0u : DWORD(RIDEV_REMOVE), on ? h : nullptr};
        if (!RegisterRawInputDevices(&dev, 1, sizeof(dev)) && on) return;
        if (on) {
            RECT r{};
            GetClientRect(h, &r);
            MapWindowPoints(h, nullptr, reinterpret_cast<POINT*>(&r), 2);
            ClipCursor(&r);
            ShowCursor(FALSE);
        } else {
            ClipCursor(nullptr);
            ShowCursor(TRUE);
        }
        grabbed = on;
        absolute = !on;
        positioned = false;
        x = y = 0;
    }

    void title(HWND h) {
        if (desktop) {
            if (pausedState.load(std::memory_order_acquire)) {
                SetWindowTextW(h, L"Stream  |  Controle pausado  |  Ctrl+Alt+Shift+Z para retomar  |  Ctrl+Alt+Shift+Q: sair");
                return;
            }
            bool cap = shouldCaptureSysShortcuts();
            SetWindowTextW(
                h,
                cap
                    ? L"Stream  |  Atalhos: Host (Ctrl+Alt+Shift+K)  |  Z: pausar  |  X: tela cheia  |  M: mouse  |  Q: sair"
                    : L"Stream  |  Atalhos: Local (Ctrl+Alt+Shift+K)  |  Z: pausar  |  X: tela cheia  |  M: mouse  |  Q: sair");
            return;
        }
        if (microphone) {
            SetWindowTextW(h, muted ? L"Stream  |  Mic desligado  |  F8" : L"Stream  |  MIC ATIVO  |  F8 silenciar");
        }
    }

    void init(HWND h) {
        if (!enabled && !microphone) return;
        _setmode(_fileno(stdout), _O_BINARY);
        ready = true;
        focused = isForeground(h);
        targetHwnd.store(h, std::memory_order_release);
        focusedState.store(focused, std::memory_order_release);
        readyState.store(true, std::memory_order_release);
        title(h);
        if (desktop) startHook();
        if (enabled) sensors.start(!absolute && flag("STREAM_GYRO"), touch && flag("STREAM_TOUCHPAD"));
        if (enabled && !absolute) {
            RAWINPUTDEVICE d{1, 2, 0, h};
            if (!RegisterRawInputDevices(&d, 1, sizeof(d))) throw std::runtime_error("mouse");
        }
    }

    void event(HWND h, UINT msg, WPARAM w, LPARAM l) {
        if (!enabled && !microphone) return;
        if (desktop && !ready) return;
        if (desktop && msg == WM_SETFOCUS) {
            focused = true;
            focusedState.store(true, std::memory_order_release);
        }
        if (desktop && (msg == WM_KILLFOCUS || msg == WM_DESTROY)) {
            focused = false;
            focusedState.store(false, std::memory_order_release);
            clearHookState();
            key(2);
            lastKeyActive = false;
            grab(h, false);
            buttons = 0;
        }
        if (msg == WM_DESTROY) {
            readyState.store(false, std::memory_order_release);
            targetHwnd.store(nullptr, std::memory_order_release);
            shutdownHook();
            sensors.stop();
            contacts.clear();
            return;
        }
        if (msg == WM_POINTERCAPTURECHANGED) contacts.clear();
        if (msg == WM_KILLFOCUS) {
            contacts.clear();
            focused = false;
            pen[0] = 0;
            positioned = false;
            keys = buttons = 0;
            last = {};
            return;
        }
        if (!isForeground(h)) return;
        focused = true;
        focusedState.store(true, std::memory_order_release);
        if (desktop && (msg == WM_KEYDOWN || msg == WM_KEYUP || msg == WM_SYSKEYDOWN || msg == WM_SYSKEYUP)) {
            bool down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            auto held = [](int vk) { return (GetKeyState(vk) & 0x8000) != 0; };
            bool local = held(VK_CONTROL) && held(VK_SHIFT) && held(VK_MENU) && !held(VK_LWIN) && !held(VK_RWIN);
            if (down && local) {
                WPARAM act = localActionForKey(w);
                if (act != ActNone) {
                    if (l & (1L << 30)) return;
                    if (pausedState.load(std::memory_order_acquire) && act != ActTogglePause &&
                        act != ActToggleSysShortcuts && act != ActQuit && act != ActMinimize &&
                        act != ActOverlay && act != ActFullscreen && act != ActMicMute) {
                        return;
                    }
                    handleLocalAction(h, act);
                    return;
                }
            }
            if (pausedState.load(std::memory_order_acquire)) return;
            unsigned char scan = resolveWmKeyScanCode(w, l);
            if (scan) key(down, scan);
            return;
        }
        if (desktop && pausedState.load(std::memory_order_acquire)) return;
        if (desktop && (msg == WM_MOUSEWHEEL || msg == WM_MOUSEHWHEEL)) {
            unsigned char p[24]{};
            p[4] = 17;
            int offset = msg == WM_MOUSEWHEEL ? 5 : 7;
            unsigned short delta = HIWORD(w);
            p[offset] = static_cast<unsigned char>(delta >> 8);
            p[offset + 1] = static_cast<unsigned char>(delta);
            if (_write(1, p, 24) != 24) PostQuitMessage(1);
            return;
        }
        if (msg == WM_KEYDOWN && w == VK_F8 && !(l & (1L << 30)) && microphone) {
            muted = !muted;
            title(h);
            last = {};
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
                GetClientRect(h, &client);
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
        if (msg == WM_KEYDOWN || msg == WM_KEYUP) {
            const unsigned char controls[] = {'W', 'A', 'S', 'D', VK_SPACE, 'E', 'F'};
            for (unsigned i = 0; i < 7; i++) {
                if (w == controls[i]) {
                    if (msg == WM_KEYDOWN) keys |= 1u << i;
                    else keys &= ~(1u << i);
                }
            }
        }
        bool click = msg == WM_LBUTTONDOWN || msg == WM_LBUTTONUP || msg == WM_RBUTTONDOWN || msg == WM_RBUTTONUP;
        if (desktop && (msg == WM_MBUTTONDOWN || msg == WM_MBUTTONUP || msg == WM_XBUTTONDOWN || msg == WM_XBUTTONUP)) {
            click = true;
            unsigned bit = (msg == WM_MBUTTONDOWN || msg == WM_MBUTTONUP) ? 4 : (HIWORD(w) == XBUTTON1 ? 8 : 16);
            if (msg == WM_MBUTTONDOWN || msg == WM_XBUTTONDOWN) {
                buttons |= bit;
                SetCapture(h);
            } else {
                buttons &= ~bit;
                if (!buttons) ReleaseCapture();
            }
        }
        if (msg == WM_LBUTTONDOWN || msg == WM_RBUTTONDOWN) {
            buttons |= msg == WM_LBUTTONDOWN ? 1 : 2;
            SetCapture(h);
        }
        if (msg == WM_LBUTTONUP || msg == WM_RBUTTONUP) {
            buttons &= msg == WM_LBUTTONUP ? ~1u : ~2u;
            if (!buttons) ReleaseCapture();
        }
        if (msg == WM_CAPTURECHANGED) buttons = 0;
        if ((msg == WM_MOUSEMOVE || click) && absolute) {
            positioned = true;
            RECT client{};
            GetClientRect(h, &client);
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

    void send(HWND h) {
        if (!h || (!enabled && !microphone)) return;
        auto now = Clock::now();
        if (now - last < std::chrono::milliseconds(enabled ? 2 : 100)) return;
        last = now;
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
        sensors.poll(active, x, y, contacts);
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
