// --self-test: the wire formats, the input rules, a virtual controller and the picture, with no
// visible window. --self-test-dmabuf checks the DMA-BUF import where a buffer can be made.
#include <fcntl.h>
#include <libavutil/hwcontext_drm.h>
#include <linux/udmabuf.h>
#include <drm.h>
#include <drm_fourcc.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <unistd.h>

#include "player.h"

static int failures;
#define CHECK(condition)                                                                                     \
    do {                                                                                                     \
        if (!(condition)) {                                                                                  \
            fprintf(stderr, "self-test: %s:%d: %s\n", __FILE__, __LINE__, #condition);                       \
            failures++;                                                                                      \
        }                                                                                                    \
    } while (0)

static uint8_t records[512][24];
static int record_count;
static void sink(const uint8_t record[24]) {
    if (record_count < 512)
        memcpy(records[record_count++], record, 24);
}
static const uint8_t *last_of(uint8_t kind) {
    for (int i = record_count - 1; i >= 0; i--)
        if (records[i][4] == kind)
            return records[i];
    return NULL;
}

static void test_scancodes(void) {
    static const struct {
        SDL_Scancode code;
        uint8_t scan;
    } expect[] = {
        {SDL_SCANCODE_A, 0x1e},        {SDL_SCANCODE_Z, 0x2c},          {SDL_SCANCODE_RETURN, 0x1c},
        {SDL_SCANCODE_KP_ENTER, 0x9c}, {SDL_SCANCODE_LCTRL, 0x1d},      {SDL_SCANCODE_RCTRL, 0x9d},
        {SDL_SCANCODE_LALT, 0x38},     {SDL_SCANCODE_RALT, 0xb8},       {SDL_SCANCODE_LSHIFT, 0x2a},
        {SDL_SCANCODE_RSHIFT, 0x36},   {SDL_SCANCODE_LGUI, 0xdb},       {SDL_SCANCODE_RGUI, 0xdc},
        {SDL_SCANCODE_PRINTSCREEN, 0xb7}, {SDL_SCANCODE_PAUSE, 0},      {SDL_SCANCODE_NUMLOCKCLEAR, 0x45},
        {SDL_SCANCODE_UP, 0xc8},       {SDL_SCANCODE_DELETE, 0xd3},     {SDL_SCANCODE_INTERNATIONAL1, 0x73},
        {SDL_SCANCODE_NONUSBACKSLASH, 0x56},
    };
    for (size_t i = 0; i < sizeof(expect) / sizeof(expect[0]); i++)
        CHECK(scan_for(expect[i].code) == expect[i].scan);
    // Only the two backslash positions share a code.
    int seen[256] = {0};
    for (int code = 0; code < SDL_SCANCODE_COUNT; code++) {
        uint8_t scan = scan_for((SDL_Scancode)code);
        if (scan && code != SDL_SCANCODE_NONUSHASH)
            CHECK(!seen[scan]++);
    }
}

static void test_records(void) {
    uint8_t p[24];
    struct pointer_state s = {.seq = 0x01020304, .x = 0x05060708, .y = 0x090a0b0c, .keys = 3, .buttons = 31,
                              .focus = true, .absolute = true, .muted = true, .desktop = true, .edges = 7};
    pack_pointer(p, &s);
    static const uint8_t pointer[24] = {1, 2, 3, 4, 10, 3, 5, 6, 7, 8, 9, 10, 11, 12, 1, 3, 1, 1, 28, 1, 0, 0, 0, 7};
    CHECK(!memcmp(p, pointer, 24));
    pack_wheel(p, -120, 2400);
    CHECK(p[4] == 17 && p[5] == 0xff && p[6] == 0x88 && p[7] == 0x09 && p[8] == 0x60);
    pack_key(p, KEY_DOWN, 0x9d);
    CHECK(p[4] == 16 && p[5] == 1 && p[6] == 0x9d && !p[7]);
    uint8_t state[PAD_STATE] = {1, 0x10, 0, 200, 0, 0x7f, 0xff};
    pack_pad(p, 9, 2, state);
    CHECK(p[3] == 9 && p[4] == 7 && p[5] == 2 && p[6] == 1 && p[7] == 0x10 && p[9] == 200 && p[11] == 0x7f);

    uint8_t stats[36] = {0};
    put_be32(stats, 1500);
    put_be32(stats + 32, 9000);
    struct net_stats n = {0};
    CHECK(parse_stats(stats, 36, &n) && n.rtt_us == 1500 && n.max_kbps == 9000 && !parse_stats(stats, 35, &n));
    uint8_t rumble[3];
    static const uint8_t whole[8] = {0, 0, 0, 0, 8, 2, 100, 50};
    CHECK(parse_rumble(whole, 8, rumble) && rumble[0] == 2 && rumble[1] == 100 && rumble[2] == 50);
    CHECK(parse_rumble(whole + 5, 3, rumble) && !parse_rumble(whole, 4, rumble));

    static const uint8_t idr[] = {0, 0, 0, 1, 0x65, 1}, delta[] = {0, 0, 1, 0x41, 1};
    CHECK(is_keyframe_unit(CODEC_H264, idr, sizeof(idr)) && !is_keyframe_unit(CODEC_H264, delta, sizeof(delta)));
}

// The sized notices of the raw stream, read from a real pipe.
static void test_specials(void) {
    int fd[2];
    CHECK(!pipe(fd));
    uint8_t stream[64] = {CODEC_HEVC};
    size_t n = 1;
    const uint32_t sizes[] = {SIZE_LINK_LOST, SIZE_CAPTURE_LOST, SIZE_HOST_CURSOR, 1, SIZE_HOST_CURSOR, 0};
    for (int i = 0; i < 6; i++) {
        for (int b = 0; b < 4; b++)
            stream[n++] = (uint8_t)(sizes[i] >> (8 * b));
        if (i == 3)
            stream[n++] = 2; // the body of the cursor message
    }
    CHECK(write(fd[1], stream, n) == (ssize_t)n);
    close(fd[1]);
    CHECK(read_raw(fd[0]) == 0);
    close(fd[0]);
    const struct {
        int kind, size, first;
    } expect[] = {{'n', 9, NOTICE_LINK}, {'n', 9, NOTICE_CAPTURE}, {'c', 1, 2}, {'c', 0, 0}};
    struct message *m = take_messages();
    for (int i = 0; i < 4; i++) {
        CHECK(m && m->kind == expect[i].kind && (int)m->size == expect[i].size &&
              (!m->size || m->data[0] == expect[i].first));
        if (!m)
            return;
        struct message *next = m->next;
        free(m);
        m = next;
    }
    CHECK(!m);

    // A frame size past the limit ends the stream as an error.
    CHECK(!pipe(fd));
    static const uint8_t bad[] = {CODEC_H264, 1, 0, 0x80, 0};
    CHECK(write(fd[1], bad, sizeof(bad)) == (ssize_t)sizeof(bad));
    close(fd[1]);
    CHECK(read_raw(fd[0]) == -1);
    close(fd[0]);
}

static void key(SDL_Scancode code, bool down, SDL_Keymod mod, SDL_Keycode sym) {
    SDL_Event e = {.key = {.type = down ? SDL_EVENT_KEY_DOWN : SDL_EVENT_KEY_UP, .scancode = code, .key = sym,
                           .mod = mod, .down = down}};
    input_event(&e);
}

static void focus_window(void) {
    SDL_Event e = {.type = SDL_EVENT_WINDOW_FOCUS_GAINED};
    input_event(&e);
}

static AVFrame *flat(enum AVPixelFormat format, uint8_t y, uint8_t u, uint8_t v, enum AVColorSpace space) {
    AVFrame *f = av_frame_alloc();
    f->format = format;
    f->width = 320;
    f->height = 180;
    f->colorspace = space;
    f->color_range = AVCOL_RANGE_MPEG;
    if (av_frame_get_buffer(f, 0) < 0)
        return NULL;
    int chroma_h = format == AV_PIX_FMT_YUV444P ? 180 : 90;
    for (int row = 0; row < 180; row++)
        memset(f->data[0] + row * f->linesize[0], y, (size_t)f->linesize[0]);
    for (int row = 0; row < chroma_h; row++) {
        if (format == AV_PIX_FMT_NV12) {
            for (int x = 0; x + 1 < f->linesize[1]; x += 2) {
                f->data[1][row * f->linesize[1] + x] = u;
                f->data[1][row * f->linesize[1] + x + 1] = v;
            }
        } else {
            memset(f->data[1] + row * f->linesize[1], u, (size_t)f->linesize[1]);
            memset(f->data[2] + row * f->linesize[2], v, (size_t)f->linesize[2]);
        }
    }
    return f;
}

static bool near(const uint8_t *rgb, int r, int g, int b) {
    return abs(rgb[0] - r) <= 6 && abs(rgb[1] - g) <= 6 && abs(rgb[2] - b) <= 6;
}

static void check_center(const char *name, int r, int g, int b) {
    int w = 0, h = 0;
    SDL_GetWindowSizeInPixels(render_window(), &w, &h);
    uint8_t rgb[3] = {0};
    CHECK(render_read_pixel(w / 2, h / 2, rgb));
    if (!near(rgb, r, g, b)) {
        fprintf(stderr, "self-test: %s is %d,%d,%d and should be %d,%d,%d\n", name, rgb[0], rgb[1], rgb[2], r, g, b);
        failures++;
    }
}

static void test_picture(void) {
    // Studio range red: BT.601 (81,90,240), BT.709 (63,102,240).
    render_frame(flat(AV_PIX_FMT_NV12, 63, 102, 240, AVCOL_SPC_BT709));
    check_center("nv12 bt709", 255, 0, 0);
    render_frame(flat(AV_PIX_FMT_YUV420P, 81, 90, 240, AVCOL_SPC_SMPTE170M));
    check_center("i420 bt601", 255, 0, 0);
    render_frame(flat(AV_PIX_FMT_YUV444P, 173, 42, 26, AVCOL_SPC_BT709));
    check_center("444 bt709", 0, 255, 0);
    CHECK(!strcmp(render_transfer(), "cpu"));

    // A 16x16 white pointer drawn over the middle.
    uint8_t message[21 + 16 * 16 * 4] = {4, 1};
    message[9] = 16;
    message[11] = 16;
    memset(message + 21, 255, 16 * 16 * 4);
    render_cursor_message(message, sizeof(message));
    CHECK(render_cursor_shows(false) && render_cursor_has_shape() && !render_cursor_shows(true));
    SDL_FRect video = render_video_rect();
    render_cursor_at(video.x + video.w / 2 - 4, video.y + video.h / 2 - 4, true);
    check_center("cursor", 255, 255, 255);
    const uint8_t hidden = 2;
    render_cursor_message(&hidden, 1);
    CHECK(!render_cursor_shows(false));
    check_center("cursor hidden", 0, 255, 0);

    // The computer forgets shapes in the order it sent them, so one sent again has to stay the longest.
    for (int i = 0; i < 31; i++) {
        message[1] = (uint8_t)(i + 2);
        render_cursor_message(message, sizeof(message));
    }
    message[1] = 1;
    render_cursor_message(message, sizeof(message));
    message[1] = 40;
    render_cursor_message(message, sizeof(message));
    render_cursor_message(&hidden, 1);
    const uint8_t again[9] = {3, 1}, gone[9] = {3, 2};
    render_cursor_message(gone, sizeof(gone));
    CHECK(!render_cursor_shows(false));
    render_cursor_message(again, sizeof(again));
    CHECK(render_cursor_shows(false) && render_cursor_has_shape());
    render_cursor_message(NULL, 0);

    CHECK(!overlay_glyph_missing("áàâãéêíóôõúçÁÀÂÃÉÊÍÓÔÕÚÇ abcdefghijklmnopqrstuvwxyz ABCDEFGHIJKLMNOPQRSTUVWXYZ "
                                 "0123456789 .,:;!?-+=/|()[]%#·×—…"));
}

static void test_input(void) {
    record_count = 0;
    focus_window();
    key(SDL_SCANCODE_A, true, 0, SDLK_A);
    CHECK(last_of(16) && last_of(16)[5] == KEY_DOWN && last_of(16)[6] == 0x1e);
    input_tick(SDL_GetTicks() + 100);
    CHECK(last_of(16)[5] == KEY_PULSE);
    key(SDL_SCANCODE_A, false, 0, SDLK_A);
    CHECK(last_of(16)[5] == KEY_UP && last_of(16)[6] == 0x1e);
    int before = record_count;
    key(SDL_SCANCODE_A, false, 0, SDLK_A);
    CHECK(record_count == before);

    SDL_Event wheel = {.wheel = {.type = SDL_EVENT_MOUSE_WHEEL, .x = 0.25f, .y = -0.5f}};
    input_event(&wheel);
    CHECK(last_of(17) && (int16_t)(last_of(17)[5] << 8 | last_of(17)[6]) == -60 && last_of(17)[8] == 30);

    SDL_FRect video = render_video_rect();
    SDL_Event click = {.button = {.type = SDL_EVENT_MOUSE_BUTTON_DOWN, .button = SDL_BUTTON_LEFT, .down = true,
                                  .x = video.x + video.w - 1, .y = video.y}};
    input_event(&click);
    const uint8_t *p = last_of(10);
    CHECK(p && p[14] == 1 && p[15] == 1 && p[16] == 1 && get_be32(p + 6) == 65535 && get_be32(p + 10) == 0);
    click.button.type = SDL_EVENT_MOUSE_BUTTON_UP;
    click.button.down = false;
    input_event(&click);
    CHECK(last_of(10)[15] == 0 && get_be32(last_of(10) + 20) == 2);

    // Ctrl+Alt+Shift+Z releases: everything is let go and the key itself stays here.
    record_count = 0;
    SDL_Keymod chord = SDL_KMOD_LCTRL | SDL_KMOD_LALT | SDL_KMOD_LSHIFT;
    key(SDL_SCANCODE_Z, true, chord, SDLK_Z);
    key(SDL_SCANCODE_Z, false, chord, SDLK_Z);
    CHECK(records[0][4] == 16 && records[0][5] == KEY_RELEASE_ALL && last_of(10)[14] == 0);
    for (int i = 0; i < record_count; i++)
        CHECK(records[i][4] != 16 || records[i][5] == KEY_RELEASE_ALL);
    // The click that takes the mouse back does not reach the host.
    record_count = 0;
    click.button.type = SDL_EVENT_MOUSE_BUTTON_DOWN;
    click.button.down = true;
    input_event(&click);
    click.button.type = SDL_EVENT_MOUSE_BUTTON_UP;
    click.button.down = false;
    input_event(&click);
    for (int i = 0; i < record_count; i++)
        CHECK(records[i][4] != 10 || records[i][15] == 0);
    CHECK(input_active());

    // Relative mode accumulates and splits large movements.
    key(SDL_SCANCODE_M, true, chord, SDLK_M);
    record_count = 0;
    SDL_Delay(5);
    SDL_Event motion = {.motion = {.type = SDL_EVENT_MOUSE_MOTION, .xrel = 700, .yrel = -3}};
    input_event(&motion);
    CHECK(record_count == 2 && get_be32(records[0] + 6) == 512 && get_be32(records[1] + 6) == 700 &&
          get_be32(records[1] + 10) == (uint32_t)-3 && records[1][16] == 0);

    SDL_Event lost = {.type = SDL_EVENT_WINDOW_FOCUS_LOST};
    record_count = 0;
    input_event(&lost);
    CHECK(records[0][4] == 16 && records[0][5] == KEY_RELEASE_ALL && last_of(10)[14] == 0);
    focus_window();
}

// STREAM_MOUSE=auto: the host says when a program takes the pointer.
static void test_automatic_mouse(void) {
    static const uint8_t ready[] = {1}, traits[] = {6, 96, 0, 3, 0, 3, 0, 1}, taken[] = {5, 1, 0, 0, 0, 0},
                         given[] = {5, 0, 0xff, 0x7f, 0xff, 0xff};
    render_cursor_message(NULL, 0);
    setenv("STREAM_MOUSE", "auto", 1);
    setenv("STREAM_SESSION_MODE", "game", 1);
    input_init();
    CHECK(input_emits());
    focus_window();
    SDL_Delay(5);
    // An older host never tells, and the session's profile decides.
    render_cursor_message(ready, sizeof(ready));
    SDL_Event motion = {.motion = {.type = SDL_EVENT_MOUSE_MOTION, .xrel = 5, .yrel = 5}};
    input_event(&motion);
    CHECK(last_of(10) && last_of(10)[14] == 1 && last_of(10)[16] == 0);
    render_cursor_message(traits, sizeof(traits));
    CHECK(last_of(10)[16] == 1);

    SDL_FRect video = render_video_rect();
    SDL_Event click = {.button = {.type = SDL_EVENT_MOUSE_BUTTON_DOWN, .button = SDL_BUTTON_RIGHT, .down = true,
                                  .x = video.x + 1, .y = video.y + 1}};
    input_event(&click);
    CHECK(last_of(10)[14] == 1 && last_of(10)[15] == 2 && last_of(10)[16] == 1);
    render_cursor_message(taken, sizeof(taken));
    CHECK(last_of(10)[14] == 1 && last_of(10)[15] == 2 && last_of(10)[16] == 0);
    render_cursor_message(given, sizeof(given));
    CHECK(last_of(10)[14] == 1 && last_of(10)[15] == 2 && last_of(10)[16] == 1 &&
          get_be32(last_of(10) + 6) == 0x7fff && get_be32(last_of(10) + 10) == 0xffff);

    // The shortcut fixes the other mode and then comes back to the automatic one.
    SDL_Keymod chord = SDL_KMOD_LCTRL | SDL_KMOD_LALT | SDL_KMOD_LSHIFT;
    const uint8_t fixed[] = {0, 1};
    for (size_t i = 0; i < 2; i++) {
        key(SDL_SCANCODE_M, true, chord, SDLK_M);
        key(SDL_SCANCODE_M, false, chord, SDLK_M);
        SDL_Delay(5);
        motion.motion.x = video.x + 2;
        motion.motion.y = video.y + 2;
        input_event(&motion);
        CHECK(last_of(10)[16] == fixed[i]);
        render_cursor_message(taken, sizeof(taken));
        CHECK(last_of(10)[16] == 0);
        render_cursor_message(given, sizeof(given));
        CHECK(last_of(10)[16] == fixed[i]);
    }
    render_cursor_message(NULL, 0);
}

static void pump_pads(uint64_t now) {
    SDL_Event e;
    SDL_UpdateJoysticks();
    while (SDL_PollEvent(&e))
        pads_event(&e);
    SDL_UpdateGamepads();
    pads_tick(now, true);
}

static int rumbled_low, rumbled_high;
static bool SDLCALL on_rumble(void *unused, Uint16 low, Uint16 high) {
    (void)unused;
    rumbled_low = low;
    rumbled_high = high;
    return true;
}

static void test_pads(void) {
    pads_init(true, false);
    SDL_VirtualJoystickDesc desc;
    SDL_INIT_INTERFACE(&desc);
    desc.type = SDL_JOYSTICK_TYPE_GAMEPAD;
    desc.naxes = SDL_GAMEPAD_AXIS_COUNT;
    desc.nbuttons = SDL_GAMEPAD_BUTTON_COUNT;
    desc.button_mask = (1u << SDL_GAMEPAD_BUTTON_COUNT) - 1;
    desc.axis_mask = (1u << SDL_GAMEPAD_AXIS_COUNT) - 1;
    desc.Rumble = on_rumble;
    SDL_JoystickID id = SDL_AttachVirtualJoystick(&desc);
    CHECK(id != 0);
    record_count = 0;
    pump_pads(1000);
    const uint8_t *p = last_of(7);
    CHECK(p && p[5] == 0 && p[6] == 1 && !p[7] && !p[8]);
    SDL_Joystick *joystick = SDL_OpenJoystick(id);
    SDL_SetJoystickVirtualButton(joystick, SDL_GAMEPAD_BUTTON_SOUTH, true);
    SDL_SetJoystickVirtualButton(joystick, SDL_GAMEPAD_BUTTON_DPAD_UP, true);
    SDL_SetJoystickVirtualAxis(joystick, SDL_GAMEPAD_AXIS_LEFTY, -32768);
    SDL_SetJoystickVirtualAxis(joystick, SDL_GAMEPAD_AXIS_RIGHTX, 12345);
    SDL_SetJoystickVirtualAxis(joystick, SDL_GAMEPAD_AXIS_RIGHT_TRIGGER, 32767);
    pump_pads(1010);
    p = last_of(7);
    CHECK(p && p[7] == 0x10 && p[8] == 0x01 && p[10] == 255 && p[13] == 0x7f && p[14] == 0xff &&
          p[15] == 0x30 && p[16] == 0x39);
    int before = record_count;
    pump_pads(1011);
    CHECK(record_count == before);
    pump_pads(1050); // held controls repeat
    CHECK(record_count == before + 1);
    pads_rumble(0, 100, 50);
    CHECK(rumbled_low == 100 * 257 && rumbled_high == 50 * 257);
    pads_tick(SDL_GetTicks() + 600, true);
    SDL_UpdateJoysticks();
    CHECK(rumbled_low == 0 && rumbled_high == 0);
    SDL_CloseJoystick(joystick);
    SDL_DetachVirtualJoystick(id);
    record_count = 0;
    pump_pads(1100);
    p = last_of(7);
    static const uint8_t neutral[PAD_STATE] = {0};
    CHECK(p && p[5] == 0 && !memcmp(p + 6, neutral, PAD_STATE));
    pads_quit();
}

static bool start(void) {
    SDL_SetHintWithPriority(SDL_HINT_VIDEO_DRIVER, getenv("SDL_VIDEO_DRIVER") ? getenv("SDL_VIDEO_DRIVER")
                                                                             : "offscreen,dummy",
                            SDL_HINT_OVERRIDE);
    return SDL_Init(SDL_INIT_VIDEO | SDL_INIT_EVENTS) && render_init(false, false);
}

int self_test(void) {
    setenv("STREAM_DESKTOP_INPUT", "1", 1);
    setenv("STREAM_MOUSE", "absolute", 1);
    g_record_sink = sink;
    test_scancodes();
    test_records();
    test_specials();
    if (!start()) {
        fprintf(stderr, "self-test: no offscreen window: %s\n", SDL_GetError());
        return 1;
    }
    test_picture();
    input_init();
    test_input();
    test_automatic_mouse();
    test_pads();
    fprintf(stderr, "self-test: backend=%s renderer=%s dmabuf=%d failures=%d\n", render_backend(), render_renderer(),
            (int)atomic_load(&g_dmabuf), failures);
    render_quit();
    SDL_Quit();
    return failures != 0;
}

// A 320x180 NV12 buffer of one color as a real DMA-BUF, from udmabuf or from a DRM dumb buffer.
static int make_dmabuf(const char *kind, size_t size, uint32_t pitch, const uint8_t *content) {
    if (!strcmp(kind, "udmabuf")) {
        int memory = memfd_create("stream-test", MFD_ALLOW_SEALING);
        int device = open("/dev/udmabuf", O_RDWR | O_CLOEXEC);
        size_t page = (size_t)sysconf(_SC_PAGESIZE);
        size_t rounded = (size + page - 1) / page * page;
        if (memory < 0 || device < 0 || ftruncate(memory, (off_t)rounded) || write(memory, content, size) != (ssize_t)size ||
            fcntl(memory, F_ADD_SEALS, F_SEAL_SHRINK))
            return -1;
        struct udmabuf_create create = {.memfd = (uint32_t)memory, .size = rounded};
        int fd = ioctl(device, UDMABUF_CREATE, &create);
        close(device);
        close(memory);
        return fd;
    }
    int device = open(kind, O_RDWR | O_CLOEXEC);
    if (device < 0)
        return -1;
    struct drm_mode_create_dumb create = {.width = pitch, .height = (uint32_t)(size / pitch), .bpp = 8};
    if (ioctl(device, DRM_IOCTL_MODE_CREATE_DUMB, &create))
        return -1;
    struct drm_prime_handle prime = {.handle = create.handle, .flags = DRM_CLOEXEC | DRM_RDWR};
    if (ioctl(device, DRM_IOCTL_PRIME_HANDLE_TO_FD, &prime))
        return -1;
    void *map = mmap(NULL, create.size, PROT_WRITE, MAP_SHARED, prime.fd, 0);
    if (map == MAP_FAILED || create.pitch != pitch)
        return -1;
    memcpy(map, content, size);
    munmap(map, create.size);
    return prime.fd;
}

int self_test_dmabuf(const char *kind) {
    if (!start()) {
        fprintf(stderr, "self-test: no window: %s\n", SDL_GetError());
        return 1;
    }
    if (!atomic_load(&g_dmabuf)) {
        fprintf(stderr, "self-test: dmabuf import not offered by renderer=%s\n", render_renderer());
        return 2;
    }
    enum { W = 320, H = 180, PITCH = 320, SIZE = PITCH * H * 3 / 2 };
    static uint8_t content[SIZE];
    memset(content, 63, PITCH * H);
    for (int i = PITCH * H; i < SIZE; i += 2) {
        content[i] = 102;
        content[i + 1] = 240;
    }
    int fd = make_dmabuf(kind, SIZE, PITCH, content);
    if (fd < 0) {
        perror("self-test: dmabuf");
        return 2;
    }
    // The two layers VA-API exports, and the single one of V4L2.
    for (int layers = 2; layers >= 1; layers--) {
        AVDRMFrameDescriptor desc = {.nb_objects = 1, .nb_layers = layers};
        desc.objects[0] = (AVDRMObjectDescriptor){.fd = fd, .size = SIZE, .format_modifier = DRM_FORMAT_MOD_LINEAR};
        if (layers == 2) {
            desc.layers[0] = (AVDRMLayerDescriptor){.format = DRM_FORMAT_R8, .nb_planes = 1, .planes = {{0, 0, PITCH}}};
            desc.layers[1] = (AVDRMLayerDescriptor){.format = DRM_FORMAT_GR88, .nb_planes = 1,
                                                    .planes = {{0, PITCH * H, PITCH}}};
        } else {
            desc.layers[0] = (AVDRMLayerDescriptor){.format = DRM_FORMAT_NV12, .nb_planes = 2,
                                                    .planes = {{0, 0, PITCH}, {0, PITCH * H, PITCH}}};
        }
        AVFrame *frame = av_frame_alloc();
        frame->format = AV_PIX_FMT_DRM_PRIME;
        frame->width = W;
        frame->height = H;
        frame->colorspace = AVCOL_SPC_BT709;
        frame->color_range = AVCOL_RANGE_MPEG;
        frame->buf[0] = av_buffer_alloc(sizeof(desc));
        memcpy(frame->buf[0]->data, &desc, sizeof(desc));
        frame->data[0] = frame->buf[0]->data;
        CHECK(render_frame(frame));
        CHECK(!strcmp(render_transfer(), "dmabuf"));
        check_center("dmabuf nv12 bt709", 255, 0, 0);
        render_present();
    }
    // Back to a CPU picture afterwards.
    render_frame(flat(AV_PIX_FMT_NV12, 173, 42, 26, AVCOL_SPC_BT709));
    check_center("cpu after dmabuf", 0, 255, 0);
    fprintf(stderr, "self-test-dmabuf: backend=%s renderer=%s failures=%d\n", render_backend(), render_renderer(),
            failures);
    render_quit();
    SDL_Quit();
    close(fd);
    return failures != 0;
}
