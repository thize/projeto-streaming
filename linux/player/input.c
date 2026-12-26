// Keyboard and mouse, matching windows/player_input.h: same records, shortcuts and confinement.
#include <pthread.h>
#include <sys/stat.h>
#include <unistd.h>

#include "player.h"

#define POINTER_MIN_MS 2
#define HEARTBEAT_MS 50
#define TOAST_MS 2500

void (*g_record_sink)(const uint8_t record[24]);

static struct {
    bool desktop, mouse, relative, pad, mic, emit;
    // STREAM_MOUSE=auto: relative only while a program on the host holds the pointer. `offered`
    // keeps that the session started in it, so the shortcut can come back to it.
    bool automatic, offered, game, host_held;
    enum { SYS_NEVER, SYS_FULLSCREEN, SYS_ALWAYS } sys_mode;
    bool override_active, override_value;

    bool focused, paused, captured, muted, positioned;
    uint32_t seq, x, y, edges;
    uint8_t keys, buttons, edge_held;
    uint32_t swallow_up; // mouse buttons whose release stays local
    double owed_x, owed_y, wheel_x, wheel_y;
    bool dirty; // movement not sent yet
    uint64_t sent_at, pulse_at, beat_at;

    bool held[SDL_SCANCODE_COUNT];     // sent to the host and not released
    bool swallowed[SDL_SCANCODE_COUNT]; // local shortcut: its release stays here
    int held_count;
} in;

static atomic_bool stdout_open = true;
static atomic_bool stdout_piped;
static pthread_mutex_t stdout_lock = PTHREAD_MUTEX_INITIALIZER;

void input_send(const uint8_t record[24]) {
    if (g_record_sink) {
        g_record_sink(record);
        return;
    }
    pthread_mutex_lock(&stdout_lock);
    size_t done = 0;
    while (atomic_load(&stdout_open) && done < 24) {
        ssize_t n = write(STDOUT_FILENO, record + done, 24 - done);
        if (n <= 0)
            atomic_store(&stdout_open, false);
        else
            done += (size_t)n;
    }
    pthread_mutex_unlock(&stdout_lock);
}

// Someone who only watches needs it too. Outside the client, stdout may be a terminal.
void input_request_keyframe(void) {
    if (!in.emit && !atomic_load(&stdout_piped) && !g_record_sink)
        return;
    uint8_t p[24] = {0};
    p[4] = REC_KEYFRAME;
    input_send(p);
}

bool input_emits(void) {
    return in.emit;
}
bool input_active(void) {
    return in.focused && !in.paused;
}

static void send_key(uint8_t action, uint8_t scan) {
    if (action == KEY_RELEASE_ALL) {
        memset(in.held, 0, sizeof(in.held));
        in.held_count = 0;
    }
    uint8_t p[24];
    pack_key(p, action, scan);
    input_send(p);
}

// Set 1 scancode, bit 7 for the E0 prefix. Print, Num Lock, the shifts and the system keys carry the
// values windows/player_input.h gives them. Pause has no code of its own there, so it stays here.
uint8_t scan_for(SDL_Scancode code) {
    static const uint8_t table[SDL_SCANCODE_COUNT] = {
        [SDL_SCANCODE_A] = 0x1e, [SDL_SCANCODE_B] = 0x30, [SDL_SCANCODE_C] = 0x2e, [SDL_SCANCODE_D] = 0x20,
        [SDL_SCANCODE_E] = 0x12, [SDL_SCANCODE_F] = 0x21, [SDL_SCANCODE_G] = 0x22, [SDL_SCANCODE_H] = 0x23,
        [SDL_SCANCODE_I] = 0x17, [SDL_SCANCODE_J] = 0x24, [SDL_SCANCODE_K] = 0x25, [SDL_SCANCODE_L] = 0x26,
        [SDL_SCANCODE_M] = 0x32, [SDL_SCANCODE_N] = 0x31, [SDL_SCANCODE_O] = 0x18, [SDL_SCANCODE_P] = 0x19,
        [SDL_SCANCODE_Q] = 0x10, [SDL_SCANCODE_R] = 0x13, [SDL_SCANCODE_S] = 0x1f, [SDL_SCANCODE_T] = 0x14,
        [SDL_SCANCODE_U] = 0x16, [SDL_SCANCODE_V] = 0x2f, [SDL_SCANCODE_W] = 0x11, [SDL_SCANCODE_X] = 0x2d,
        [SDL_SCANCODE_Y] = 0x15, [SDL_SCANCODE_Z] = 0x2c,
        [SDL_SCANCODE_1] = 0x02, [SDL_SCANCODE_2] = 0x03, [SDL_SCANCODE_3] = 0x04, [SDL_SCANCODE_4] = 0x05,
        [SDL_SCANCODE_5] = 0x06, [SDL_SCANCODE_6] = 0x07, [SDL_SCANCODE_7] = 0x08, [SDL_SCANCODE_8] = 0x09,
        [SDL_SCANCODE_9] = 0x0a, [SDL_SCANCODE_0] = 0x0b,
        [SDL_SCANCODE_RETURN] = 0x1c, [SDL_SCANCODE_ESCAPE] = 0x01, [SDL_SCANCODE_BACKSPACE] = 0x0e,
        [SDL_SCANCODE_TAB] = 0x0f, [SDL_SCANCODE_SPACE] = 0x39, [SDL_SCANCODE_MINUS] = 0x0c,
        [SDL_SCANCODE_EQUALS] = 0x0d, [SDL_SCANCODE_LEFTBRACKET] = 0x1a, [SDL_SCANCODE_RIGHTBRACKET] = 0x1b,
        [SDL_SCANCODE_BACKSLASH] = 0x2b, [SDL_SCANCODE_NONUSHASH] = 0x2b, [SDL_SCANCODE_SEMICOLON] = 0x27,
        [SDL_SCANCODE_APOSTROPHE] = 0x28, [SDL_SCANCODE_GRAVE] = 0x29, [SDL_SCANCODE_COMMA] = 0x33,
        [SDL_SCANCODE_PERIOD] = 0x34, [SDL_SCANCODE_SLASH] = 0x35, [SDL_SCANCODE_CAPSLOCK] = 0x3a,
        [SDL_SCANCODE_F1] = 0x3b, [SDL_SCANCODE_F2] = 0x3c, [SDL_SCANCODE_F3] = 0x3d,
        [SDL_SCANCODE_F4] = 0x3e, [SDL_SCANCODE_F5] = 0x3f, [SDL_SCANCODE_F6] = 0x40,
        [SDL_SCANCODE_F7] = 0x41, [SDL_SCANCODE_F8] = 0x42, [SDL_SCANCODE_F9] = 0x43,
        [SDL_SCANCODE_F10] = 0x44, [SDL_SCANCODE_F11] = 0x57, [SDL_SCANCODE_F12] = 0x58,
        [SDL_SCANCODE_F13] = 0x64, [SDL_SCANCODE_F14] = 0x65, [SDL_SCANCODE_F15] = 0x66,
        [SDL_SCANCODE_F16] = 0x67, [SDL_SCANCODE_F17] = 0x68, [SDL_SCANCODE_F18] = 0x69,
        [SDL_SCANCODE_F19] = 0x6a, [SDL_SCANCODE_F20] = 0x6b, [SDL_SCANCODE_F21] = 0x6c,
        [SDL_SCANCODE_F22] = 0x6d, [SDL_SCANCODE_F23] = 0x6e, [SDL_SCANCODE_F24] = 0x76,
        [SDL_SCANCODE_PRINTSCREEN] = 0xb7, [SDL_SCANCODE_SCROLLLOCK] = 0x46,
        [SDL_SCANCODE_INSERT] = 0xd2, [SDL_SCANCODE_HOME] = 0xc7, [SDL_SCANCODE_PAGEUP] = 0xc9,
        [SDL_SCANCODE_DELETE] = 0xd3, [SDL_SCANCODE_END] = 0xcf, [SDL_SCANCODE_PAGEDOWN] = 0xd1,
        [SDL_SCANCODE_RIGHT] = 0xcd, [SDL_SCANCODE_LEFT] = 0xcb, [SDL_SCANCODE_DOWN] = 0xd0,
        [SDL_SCANCODE_UP] = 0xc8,
        [SDL_SCANCODE_NUMLOCKCLEAR] = 0x45, [SDL_SCANCODE_KP_DIVIDE] = 0xb5,
        [SDL_SCANCODE_KP_MULTIPLY] = 0x37, [SDL_SCANCODE_KP_MINUS] = 0x4a, [SDL_SCANCODE_KP_PLUS] = 0x4e,
        [SDL_SCANCODE_KP_ENTER] = 0x9c, [SDL_SCANCODE_KP_1] = 0x4f, [SDL_SCANCODE_KP_2] = 0x50,
        [SDL_SCANCODE_KP_3] = 0x51, [SDL_SCANCODE_KP_4] = 0x4b, [SDL_SCANCODE_KP_5] = 0x4c,
        [SDL_SCANCODE_KP_6] = 0x4d, [SDL_SCANCODE_KP_7] = 0x47, [SDL_SCANCODE_KP_8] = 0x48,
        [SDL_SCANCODE_KP_9] = 0x49, [SDL_SCANCODE_KP_0] = 0x52, [SDL_SCANCODE_KP_PERIOD] = 0x53,
        [SDL_SCANCODE_NONUSBACKSLASH] = 0x56, [SDL_SCANCODE_APPLICATION] = 0xdd,
        [SDL_SCANCODE_KP_EQUALS] = 0x59, [SDL_SCANCODE_KP_COMMA] = 0x7e,
        [SDL_SCANCODE_INTERNATIONAL1] = 0x73, [SDL_SCANCODE_INTERNATIONAL2] = 0x70,
        [SDL_SCANCODE_INTERNATIONAL3] = 0x7d, [SDL_SCANCODE_INTERNATIONAL4] = 0x79,
        [SDL_SCANCODE_INTERNATIONAL5] = 0x7b, [SDL_SCANCODE_LANG1] = 0x72, [SDL_SCANCODE_LANG2] = 0x71,
        [SDL_SCANCODE_MUTE] = 0xa0, [SDL_SCANCODE_VOLUMEUP] = 0xb0, [SDL_SCANCODE_VOLUMEDOWN] = 0xae,
        [SDL_SCANCODE_MEDIA_PLAY_PAUSE] = 0xa2, [SDL_SCANCODE_MEDIA_STOP] = 0xa4,
        [SDL_SCANCODE_MEDIA_NEXT_TRACK] = 0x99, [SDL_SCANCODE_MEDIA_PREVIOUS_TRACK] = 0x90,
        [SDL_SCANCODE_LCTRL] = 0x1d, [SDL_SCANCODE_LSHIFT] = 0x2a, [SDL_SCANCODE_LALT] = 0x38,
        [SDL_SCANCODE_LGUI] = 0xdb, [SDL_SCANCODE_RCTRL] = 0x9d, [SDL_SCANCODE_RSHIFT] = 0x36,
        [SDL_SCANCODE_RALT] = 0xb8, [SDL_SCANCODE_RGUI] = 0xdc,
    };
    return (unsigned)code < SDL_SCANCODE_COUNT ? table[code] : 0;
}

static bool window_ready(void) {
    return render_window() != NULL;
}

static bool capture_system_keys(void) {
    if (!in.desktop || in.paused)
        return false;
    if (in.override_active)
        return in.override_value;
    return in.sys_mode == SYS_ALWAYS || (in.sys_mode == SYS_FULLSCREEN && render_is_fullscreen());
}

static void update_cursor(void) {
    if (!window_ready())
        return;
    bool hide = in.captured;
    bool shows = render_cursor_shows(in.relative);
    // Told to show a pointer it has no shape for yet, the local arrow stays.
    if (hide && shows && !render_cursor_has_shape())
        hide = false;
    if (hide)
        SDL_HideCursor();
    else
        SDL_ShowCursor();
    float x = 0, y = 0;
    SDL_GetMouseState(&x, &y);
    render_cursor_at(x, y, in.captured && shows);
}

static void confine(void) {
    SDL_FRect video = render_video_rect();
    SDL_Window *window = render_window();
    if (in.captured && !in.relative && video.w >= 1 && video.h >= 1) {
        SDL_Rect area = {(int)video.x, (int)video.y, (int)video.w, (int)video.h};
        SDL_SetWindowMouseRect(window, &area);
    } else {
        SDL_SetWindowMouseRect(window, NULL);
    }
}

static void sync_capture(void) {
    if (!window_ready())
        return;
    bool want = in.mouse && in.focused && !in.paused;
    if (!want) {
        in.positioned = false;
        in.owed_x = in.owed_y = 0;
    }
    in.captured = want;
    SDL_SetWindowRelativeMouseMode(render_window(), want && in.relative);
    confine();
    SDL_SetWindowKeyboardGrab(render_window(), in.focused && capture_system_keys());
    update_cursor();
}

void input_video_changed(void) {
    if (window_ready() && in.captured)
        confine();
}
void input_fullscreen_changed(void) {
    sync_capture();
}

static void send_pointer(uint8_t keys, uint8_t extra, int pad_dx, int pad_dy) {
    bool active = input_active();
    if (active && in.relative) {
        in.x += (uint32_t)pad_dx;
        in.y += (uint32_t)pad_dy;
    } else {
        in.owed_x = in.owed_y = 0;
    }
    in.owed_x = SDL_clamp(in.owed_x, -4096.0, 4096.0);
    in.owed_y = SDL_clamp(in.owed_y, -4096.0, 4096.0);
    do {
        // The host moves at most 512 per axis for each packet.
        int dx = (int)SDL_clamp(SDL_trunc(in.owed_x), -512.0, 512.0);
        int dy = (int)SDL_clamp(SDL_trunc(in.owed_y), -512.0, 512.0);
        in.owed_x -= dx;
        in.owed_y -= dy;
        in.x += (uint32_t)dx;
        in.y += (uint32_t)dy;
        struct pointer_state s = {
            .seq = ++in.seq,
            .x = in.x,
            .y = in.y,
            .keys = active ? keys : 0,
            .buttons = active ? (uint8_t)(in.buttons | extra) : 0,
            .focus = active && ((in.mouse && (in.relative || in.positioned)) || in.pad),
            .absolute = !in.relative,
            .muted = in.muted,
            .desktop = in.desktop,
        };
        uint8_t held = s.focus ? (uint8_t)(s.buttons & (in.desktop ? 31 : 3)) : 0;
        if (held != in.edge_held) {
            in.edge_held = held;
            in.edges++;
        }
        s.edges = in.edges;
        uint8_t p[24];
        pack_pointer(p, &s);
        input_send(p);
    } while (SDL_fabs(in.owed_x) >= 1 || SDL_fabs(in.owed_y) >= 1);
    in.dirty = false;
}

// Sends the pointer with the game keys and, in game sessions, the simple controller.
static void report_pointer(void) {
    if (!in.emit)
        return;
    uint8_t keys = in.keys, extra = 0;
    int dx = 0, dy = 0;
    if (in.pad) {
        pads_simple(input_active(), &keys, &extra, &dx, &dy);
    }
    in.sent_at = now_ms();
    send_pointer(keys, extra, dx, dy);
}

static void set_relative(bool relative) {
    in.relative = relative;
    in.positioned = false;
    in.x = in.y = 0;
    in.owed_x = in.owed_y = 0;
    sync_capture();
}

// With a host that never tells, there is no knowing what a game does with the pointer, and the
// session's profile decides.
static bool automatic_relative(void) {
    const struct host_pointer host = render_host_pointer();
    return host.told ? host.held : in.game;
}

// Keys and buttons stay down: a camera takes the pointer with the button held, and letting go of it
// here would give the pointer back.
static void follow_host_pointer(void) {
    const struct host_pointer host = render_host_pointer();
    bool returned = in.host_held && !host.held;
    in.host_held = host.held;
    if (!in.automatic || automatic_relative() == in.relative)
        return;
    set_relative(!in.relative);
    if (!in.captured)
        return;
    SDL_FRect video = render_video_rect();
    if (returned && !in.relative && video.w >= 1 && video.h >= 1) {
        // Without a place, the host takes the pointer as out of the image and lets go of the buttons.
        in.x = host.x;
        in.y = host.y;
        in.positioned = true;
        SDL_WarpMouseInWindow(render_window(), video.x + host.x * (video.w - 1) / 65535.0f,
                              video.y + host.y * (video.h - 1) / 65535.0f);
    }
    report_pointer();
}

void input_cursor_changed(void) {
    follow_host_pointer();
    update_cursor();
}

static void moved(float x, float y) {
    if (in.relative)
        return;
    SDL_FRect video = render_video_rect();
    if (video.w < 1 || video.h < 1)
        return;
    float nx = (x - video.x) / SDL_max(1.0f, video.w - 1);
    float ny = (y - video.y) / SDL_max(1.0f, video.h - 1);
    if (!in.captured && (nx < 0 || nx > 1 || ny < 0 || ny > 1))
        return;
    in.positioned = true;
    in.x = (uint32_t)(SDL_clamp(nx, 0.0f, 1.0f) * 65535.0f);
    in.y = (uint32_t)(SDL_clamp(ny, 0.0f, 1.0f) * 65535.0f);
}

static void lose_focus(void) {
    if (in.desktop)
        send_key(KEY_RELEASE_ALL, 0);
    in.focused = false;
    in.keys = 0;
    in.buttons = 0;
    in.swallow_up = 0;
    in.wheel_x = in.wheel_y = 0;
    sync_capture();
    report_pointer();
}

static void set_paused(bool paused) {
    in.paused = paused;
    if (in.desktop)
        send_key(KEY_RELEASE_ALL, 0);
    if (paused) {
        in.keys = 0;
        in.buttons = 0;
        in.swallow_up = 0;
        overlay_toast("Mouse liberado — clique na janela ou pressione Ctrl+Alt+Shift+Z para capturar", 0);
    } else {
        overlay_toast("Mouse capturado — Ctrl+Alt+Shift+Z para liberar", TOAST_MS);
    }
    sync_capture();
    report_pointer();
}

static void toggle_mic(void) {
    if (!in.mic)
        return;
    in.muted = !in.muted;
    // The state goes out at once: the voice has to stop now, not at the next heartbeat.
    report_pointer();
    overlay_toast(in.muted ? "Microfone desligado — Ctrl+Alt+Shift+F8 para ligar"
                           : "Microfone ligado — Ctrl+Alt+Shift+F8 para silenciar",
                  TOAST_MS);
}

enum action {
    ACT_NONE,
    ACT_QUIT,
    ACT_MOUSE_MODE,
    ACT_MINIMIZE,
    ACT_OVERLAY,
    ACT_FULLSCREEN,
    ACT_MIC,
    ACT_PAUSE,
    ACT_SYS_KEYS,
    ACT_CHORD, // six of them from here
};

static int action_for(SDL_Keycode key) {
    switch (key) {
    case SDLK_Q: return ACT_QUIT;
    case SDLK_M: return ACT_MOUSE_MODE;
    case SDLK_D: return ACT_MINIMIZE;
    case SDLK_O: return ACT_OVERLAY;
    case SDLK_X:
    case SDLK_F: return ACT_FULLSCREEN;
    case SDLK_Z: return ACT_PAUSE;
    case SDLK_K: return ACT_SYS_KEYS;
    case SDLK_F8: return ACT_MIC;
    default: return key >= SDLK_1 && key <= SDLK_6 ? ACT_CHORD + (int)(key - SDLK_1) : ACT_NONE;
    }
}

static void fullscreen(void) {
    render_toggle_fullscreen();
    sync_capture();
}

static void quit_player(void) {
    SDL_Event quit = {.type = SDL_EVENT_QUIT};
    SDL_PushEvent(&quit);
}

static void local_action(int action) {
    if (action >= ACT_CHORD) {
        static const uint8_t chords[6][3] = {
            {0xdb}, {0x38, 0x0f}, {0xdb, 0x0f}, {0xdb, 0x20}, {0xdb, 0x13}, {0x1d, 0x2a, 0x01}};
        const uint8_t *chord = chords[action - ACT_CHORD];
        if (!in.desktop || in.paused)
            return;
        send_key(KEY_RELEASE_ALL, 0);
        for (int i = 0; i < 3; i++)
            if (chord[i])
                send_key(KEY_DOWN, chord[i]);
        for (int i = 2; i >= 0; i--)
            if (chord[i])
                send_key(KEY_UP, chord[i]);
        return;
    }
    switch (action) {
    case ACT_QUIT:
        quit_player();
        break;
    case ACT_MOUSE_MODE:
        if (in.paused || !in.mouse)
            break;
        if (in.desktop)
            send_key(KEY_RELEASE_ALL, 0);
        // The shortcut fixes the opposite of what is in use, and the next one goes back.
        in.automatic = in.offered && !in.automatic;
        set_relative(in.automatic ? automatic_relative() : !in.relative);
        overlay_toast(in.automatic  ? "Mouse: Automático"
                      : in.relative ? "Mouse: Jogo (Relativo)"
                                    : "Mouse: Desktop (Absoluto)",
                      TOAST_MS);
        break;
    case ACT_MINIMIZE:
        if (in.desktop)
            send_key(KEY_RELEASE_ALL, 0);
        SDL_MinimizeWindow(render_window());
        break;
    case ACT_OVERLAY:
        if (in.desktop)
            send_key(KEY_RELEASE_ALL, 0);
        overlay_toggle();
        break;
    case ACT_FULLSCREEN:
        if (in.desktop)
            send_key(KEY_RELEASE_ALL, 0);
        fullscreen();
        break;
    case ACT_MIC:
        toggle_mic();
        break;
    case ACT_PAUSE:
        set_paused(!in.paused);
        break;
    case ACT_SYS_KEYS: {
        bool next = !capture_system_keys();
        in.override_active = true;
        in.override_value = next;
        if (in.desktop)
            send_key(KEY_RELEASE_ALL, 0);
        sync_capture();
        overlay_toast(next ? "Atalhos do sistema vão para o computador remoto"
                           : "Atalhos do sistema ficam neste aparelho",
                      TOAST_MS);
        break;
    }
    default:
        break;
    }
}

static void key_event(const SDL_KeyboardEvent *e) {
    SDL_Scancode code = e->scancode;
    if ((unsigned)code >= SDL_SCANCODE_COUNT)
        return;
    bool down = e->down;
    if (!down && in.swallowed[code]) {
        in.swallowed[code] = false;
        return;
    }
    if (down && e->repeat)
        return;
    uint8_t scan = scan_for(code);
    if (down) {
        SDL_Keymod mod = e->mod;
        bool chord = (mod & SDL_KMOD_CTRL) && (mod & SDL_KMOD_ALT) && (mod & SDL_KMOD_SHIFT) && !(mod & SDL_KMOD_GUI);
        if (chord) {
            int action = action_for(e->key);
            bool allowed = action != ACT_NONE &&
                           (in.desktop ||
                            (in.mouse && (action == ACT_PAUSE || action == ACT_MOUSE_MODE || action == ACT_QUIT ||
                                          action == ACT_OVERLAY || action == ACT_FULLSCREEN ||
                                          action == ACT_MINIMIZE)) ||
                            (in.mic && action == ACT_MIC) ||
                            // Someone who only watches can still leave and look.
                            action == ACT_QUIT || action == ACT_OVERLAY || action == ACT_FULLSCREEN);
            if (allowed) {
                in.swallowed[code] = true;
                if (action == ACT_PAUSE || action == ACT_SYS_KEYS)
                    for (int i = 0; i < SDL_SCANCODE_COUNT; i++)
                        in.swallowed[i] = in.swallowed[i] || in.held[i];
                if (in.paused && action != ACT_PAUSE && action != ACT_SYS_KEYS && action != ACT_QUIT &&
                    action != ACT_MINIMIZE && action != ACT_OVERLAY && action != ACT_FULLSCREEN && action != ACT_MIC)
                    return;
                local_action(action);
                return;
            }
        }
        bool enter = code == SDL_SCANCODE_RETURN && (mod & SDL_KMOD_ALT) && !(mod & (SDL_KMOD_CTRL | SDL_KMOD_SHIFT));
        if (code == SDL_SCANCODE_F11 || enter) {
            in.swallowed[code] = true;
            // Alt is down on the host; let it go before the window changes.
            if (in.desktop && enter)
                send_key(KEY_RELEASE_ALL, 0);
            fullscreen();
            return;
        }
    }
    if (in.desktop) {
        if (!scan || (down && in.paused))
            return;
        if (down) {
            in.held[code] = true;
            in.held_count++;
        } else {
            if (!in.held[code])
                return; // never revive keys held through a focus loss or pause
            in.held[code] = false;
            in.held_count--;
        }
        send_key(down ? KEY_DOWN : KEY_UP, scan);
        return;
    }
    if (down && code == SDL_SCANCODE_F8 && in.mic) {
        toggle_mic();
        return;
    }
    if (!in.mouse || in.paused)
        return;
    static const SDL_Scancode game[7] = {SDL_SCANCODE_W, SDL_SCANCODE_A,     SDL_SCANCODE_S, SDL_SCANCODE_D,
                                         SDL_SCANCODE_SPACE, SDL_SCANCODE_E, SDL_SCANCODE_F};
    for (int i = 0; i < 7; i++) {
        if (code != game[i])
            continue;
        if (down)
            in.keys |= (uint8_t)(1u << i);
        else
            in.keys &= (uint8_t)~(1u << i);
        report_pointer();
    }
}

static uint8_t button_bit(Uint8 button) {
    switch (button) {
    case SDL_BUTTON_LEFT: return 1;
    case SDL_BUTTON_RIGHT: return 2;
    case SDL_BUTTON_MIDDLE: return 4;
    case SDL_BUTTON_X1: return 8;
    case SDL_BUTTON_X2: return 16;
    default: return 0;
    }
}

static void button_event(const SDL_MouseButtonEvent *e) {
    uint8_t bit = button_bit(e->button);
    if (!bit)
        return;
    if (in.paused) {
        // A click in the window takes the mouse back; neither half of it reaches the host.
        if (e->down && in.mouse) {
            in.swallow_up |= bit;
            set_paused(false);
            moved(e->x, e->y);
            report_pointer();
        }
        return;
    }
    if (!e->down && (in.swallow_up & bit)) {
        in.swallow_up &= ~bit;
        return;
    }
    if (!in.mouse || (!in.desktop && bit > 2))
        return;
    if (e->down && !in.focused) {
        in.focused = true;
        sync_capture();
    }
    if (e->down)
        in.buttons |= bit;
    else
        in.buttons &= (uint8_t)~bit;
    moved(e->x, e->y);
    report_pointer();
}

static void flush_wheel(void) {
    int16_t out[2];
    double *carry[2] = {&in.wheel_y, &in.wheel_x};
    for (int i = 0; i < 2; i++) {
        double sent = SDL_clamp(SDL_trunc(*carry[i]), -2400.0, 2400.0);
        *carry[i] -= sent;
        out[i] = (int16_t)sent;
    }
    if (!out[0] && !out[1])
        return;
    uint8_t p[24];
    pack_wheel(p, out[0], out[1]);
    input_send(p);
}

void input_event(const SDL_Event *event) {
    switch (event->type) {
    case SDL_EVENT_KEY_DOWN:
    case SDL_EVENT_KEY_UP:
        key_event(&event->key);
        break;
    case SDL_EVENT_MOUSE_MOTION:
        if (event->motion.which == SDL_TOUCH_MOUSEID && !in.mouse)
            break;
        update_cursor();
        if (!in.mouse || !in.captured)
            break;
        if (in.relative) {
            in.owed_x += event->motion.xrel;
            in.owed_y += event->motion.yrel;
        } else {
            moved(event->motion.x, event->motion.y);
        }
        in.dirty = true;
        if (now_ms() - in.sent_at >= POINTER_MIN_MS)
            report_pointer();
        break;
    case SDL_EVENT_MOUSE_BUTTON_DOWN:
    case SDL_EVENT_MOUSE_BUTTON_UP:
        button_event(&event->button);
        break;
    case SDL_EVENT_MOUSE_WHEEL:
        if (in.desktop && !in.paused) {
            // A whole notch is 120; smooth wheels add up their fractions.
            in.wheel_y += event->wheel.y * 120.0;
            in.wheel_x += event->wheel.x * 120.0;
            flush_wheel();
        }
        break;
    case SDL_EVENT_WINDOW_FOCUS_GAINED:
        in.focused = true;
        sync_capture();
        report_pointer();
        break;
    case SDL_EVENT_WINDOW_FOCUS_LOST:
    case SDL_EVENT_WINDOW_MINIMIZED:
        lose_focus();
        break;
    case SDL_EVENT_WINDOW_RESIZED:
    case SDL_EVENT_WINDOW_PIXEL_SIZE_CHANGED:
    case SDL_EVENT_WINDOW_EXPOSED:
        render_dirty();
        if (in.captured)
            confine();
        break;
    case SDL_EVENT_WINDOW_ENTER_FULLSCREEN:
    case SDL_EVENT_WINDOW_LEAVE_FULLSCREEN:
        render_dirty();
        sync_capture();
        break;
    default:
        break;
    }
}

uint64_t input_deadline(void) {
    uint64_t next = in.beat_at;
    if (in.dirty && in.sent_at + POINTER_MIN_MS < next)
        next = in.sent_at + POINTER_MIN_MS;
    return in.emit ? next : 0;
}

void input_tick(uint64_t now) {
    if (!in.emit)
        return;
    if (in.dirty && now - in.sent_at >= POINTER_MIN_MS)
        report_pointer();
    if (now < in.beat_at)
        return;
    in.beat_at = now + HEARTBEAT_MS;
    if (in.desktop && in.held_count && input_active())
        send_key(KEY_PULSE, 0);
    report_pointer();
}

void input_init(void) {
    memset(&in, 0, sizeof(in));
    in.desktop = env_is_one("STREAM_DESKTOP_INPUT");
    const char *mode = getenv("STREAM_MOUSE");
    const char *session = getenv("STREAM_SESSION_MODE");
    in.offered = in.automatic = mode && !strcmp(mode, "auto");
    in.game = session && !strcmp(session, "game");
    in.relative = in.automatic ? automatic_relative() : mode && !strcmp(mode, "relative");
    in.mouse = in.automatic || in.relative || (mode && !strcmp(mode, "absolute"));
    in.pad = !in.desktop && env_is_one("STREAM_PAD");
    in.mic = getenv("STREAM_MIC_GRANTED") != NULL;
    in.emit = in.desktop || in.mouse || in.pad || in.mic;
    const char *keys = getenv("STREAM_CAPTURE_SYS_KEYS");
    in.sys_mode = SYS_FULLSCREEN;
    if (keys && (!strcmp(keys, "never") || !strcmp(keys, "0") || !strcmp(keys, "off")))
        in.sys_mode = SYS_NEVER;
    else if (keys && (!strcmp(keys, "always") || !strcmp(keys, "on")))
        in.sys_mode = SYS_ALWAYS;
    struct stat s;
    atomic_store(&stdout_piped, !fstat(STDOUT_FILENO, &s) && (S_ISFIFO(s.st_mode) || S_ISSOCK(s.st_mode)));
    atomic_store(&stdout_open, true);
    in.focused = window_ready() && (SDL_GetWindowFlags(render_window()) & SDL_WINDOW_INPUT_FOCUS);
    sync_capture();
}

void input_shutdown(void) {
    if (in.desktop)
        send_key(KEY_RELEASE_ALL, 0);
    in.buttons = 0;
    in.keys = 0;
    in.focused = false;
    if (window_ready()) {
        SDL_SetWindowRelativeMouseMode(render_window(), false);
        SDL_SetWindowMouseRect(render_window(), NULL);
        SDL_SetWindowKeyboardGrab(render_window(), false);
        SDL_ShowCursor();
    }
    report_pointer();
}
