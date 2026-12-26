// Child process of the Linux host: captures one source and writes encoded access units to stdout.
// stdin carries commands and its end stops the process.
#include "protocol.h"
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <unistd.h>
#include <sys/resource.h>
#include <sys/timerfd.h>
#include <sys/uio.h>
#include <libavcodec/avcodec.h>
#include <libavutil/log.h>

// A still screen is encoded again at this pace, as the Windows capture does.
#define IDLE_INTERVAL (1.0 / 6.0)
#define KEYFRAME_RATE_CHANGE 2.0

// When the next changed picture may be taken. A source near the requested rate is taken as it
// arrives, at least 90% of a period after the last capture. A faster one follows a fixed clock,
// or the leftover frames make uneven gaps.
struct pace {
    double fps, period, hz, cadence, start, next;
    unsigned count;
    bool phased;
};

#define PACE_EARLY 0.0015

static void pace_choose(struct pace *p) {
    const double source = p->cadence > p->hz ? p->cadence : p->hz;
    const bool faster = source > p->fps * (p->phased ? 1.05 : 1.10);
    if (faster && !p->phased) p->next = 0;
    p->phased = faster;
}

static void pace_init(struct pace *p, double fps, double hz) {
    *p = (struct pace){.fps = fps, .period = 1.0 / fps, .hz = hz};
    pace_choose(p);
}

static void pace_presented(struct pace *p, double at, unsigned frames) {
    if (p->start <= 0) {
        p->start = at;
        return;
    }
    p->count += frames;
    if (at - p->start < 0.5) return;
    p->cadence = p->count / (at - p->start);
    p->start = at;
    p->count = 0;
    pace_choose(p);
}

static double pace_due_at(const struct pace *p, double last) {
    return p->phased ? p->next - PACE_EARLY : last + 0.90 * p->period;
}

static void pace_captured(struct pace *p, double at) {
    // An early capture, such as a forced keyframe, leaves the clock alone.
    if (!p->phased || at < p->next - PACE_EARLY) return;
    p->next = at - p->next > p->period ? at + p->period : p->next + p->period;
}

struct commands {
    int digits;                // -1 outside of a B command
    unsigned pending_kbps;
    bool pending_cursor, invalidating;
    // Results
    int kbps;
    bool keyframe;
    bool local_cursor;         // the client draws the pointer
    bool cursor_changed;
};

// I keyframe, B%06u\n bitrate, V<first>:<last>\n lost references, C0 client pointer, C1 pointer in
// the picture.
static void commands_feed(struct commands *c, const char *data, size_t size, bool cursor_sync) {
    for (size_t i = 0; i < size; ++i) {
        const char ch = data[i];
        if (c->invalidating) {
            if ((ch >= '0' && ch <= '9') || ch == ':') continue;
            c->invalidating = false;
            if (ch == '\n') {
                c->keyframe = true; // references cannot be dropped one by one here
                continue;
            }
        }
        if (c->pending_cursor) {
            c->pending_cursor = false;
            if (ch == '0' || ch == '1') {
                const bool local = ch == '0';
                c->cursor_changed |= local != c->local_cursor;
                c->local_cursor = local;
                continue;
            }
        }
        if (ch == 'C' && cursor_sync) {
            c->pending_cursor = true;
            c->digits = -1;
            continue;
        }
        if (ch == 'V') {
            c->invalidating = true;
            c->digits = -1;
            continue;
        }
        if (ch == 'B') {
            c->digits = 0;
            c->pending_kbps = 0;
            continue;
        }
        if (c->digits >= 0 && c->digits < 6 && ch >= '0' && ch <= '9') {
            c->pending_kbps = c->pending_kbps * 10 + (unsigned)(ch - '0');
            ++c->digits;
            continue;
        }
        if (ch == '\n' && c->digits == 6 && c->pending_kbps >= COMMAND_KBPS_MIN &&
            c->pending_kbps <= COMMAND_KBPS_MAX)
            c->kbps = (int)c->pending_kbps;
        if (ch == 'I') c->keyframe = true;
        c->digits = -1;
    }
}

static int bounded_env(const char *name, int low, int high) {
    const char *value = getenv(name);
    const int n = value ? atoi(value) : 0;
    return n >= low && n <= high ? n : 0;
}

static bool env_is_1(const char *name) {
    const char *value = getenv(name);
    return value && !strcmp(value, "1");
}

// Keeps the aspect ratio inside the limits, with even sides.
static void target_size(int width, int height, int max_width, int max_height, int *out_w, int *out_h) {
    int w = width & ~1, h = height & ~1;
    double scale = 1.0;
    if (max_width > 0 && w > max_width) scale = (double)max_width / w;
    if (max_height > 0 && h > max_height && (double)max_height / h < scale) scale = (double)max_height / h;
    if (scale < 1.0) {
        w = (int)(w * scale) & ~1;
        h = (int)(h * scale) & ~1;
    }
    *out_w = w < 2 ? 2 : w;
    *out_h = h < 2 ? 2 : h;
}

static void write_all(struct iovec *parts, int count) {
    while (count) {
        ssize_t n = writev(STDOUT_FILENO, parts, count);
        if (n < 0) {
            if (errno == EINTR) continue;
            exit(EXIT_OUTPUT);
        }
        while (count && (size_t)n >= parts->iov_len) {
            n -= (ssize_t)parts->iov_len;
            ++parts;
            --count;
        }
        if (count) {
            parts->iov_base = (char *)parts->iov_base + n;
            parts->iov_len -= (size_t)n;
        }
    }
}

static void put32le(uint8_t *out, uint32_t v) {
    for (int i = 0; i < 4; ++i) out[i] = (uint8_t)(v >> (i * 8));
}

static void write_cursor(void *context, const uint8_t *message, uint32_t length) {
    (void)context;
    uint8_t head[8];
    put32le(head, CURSOR_SENTINEL);
    put32le(head + 4, length);
    struct iovec parts[2] = {{head, sizeof head}, {(void *)message, length}};
    write_all(parts, 2);
}

// Synthetic source: moving bars, noise, a frame counter and the capture time as rows of black and white
// blocks, so a test can tell repeated, lost and late frames apart.
struct pattern {
    struct source source;
    int width, height;
    uint8_t *pixels;
    double period, next;
    uint32_t counter;
    uint8_t arrow[12 * 16 * 4];
    struct cursor cursor;
};

#define MARK_BITS 32

static void pattern_rect(struct pattern *s, int x, int y, int w, int h, uint32_t bgrx) {
    for (int row = y; row < y + h && row < s->height; ++row) {
        uint32_t *line = (uint32_t *)(void *)(s->pixels + (size_t)row * (size_t)s->width * 4);
        for (int column = x; column < x + w && column < s->width; ++column) line[column] = bgrx;
    }
}

static int pattern_fd(struct source *source) {
    (void)source;
    return -1;
}

static double pattern_deadline(struct source *source) { return ((struct pattern *)source)->next; }

static int pattern_pump(struct source *source, double now, unsigned *presented) {
    struct pattern *s = (struct pattern *)source;
    *presented = 0;
    if (now < s->next) return 0;
    s->next += s->period;
    if (s->next <= now) s->next = now + s->period;
    *presented = 1;
    return SOURCE_FRAME;
}

static bool pattern_grab(struct source *source, struct frame *f) {
    struct pattern *s = (struct pattern *)source;
    static const uint32_t bars[] = {0xffffff, 0xffff00, 0x00ffff, 0x00ff00,
                                    0xff00ff, 0xff0000, 0x0000ff, 0x202020};
    const int bar = s->width / 8;
    for (int i = 0; i < 8; ++i) pattern_rect(s, i * bar, 0, bar + 8, s->height, bars[i]);
    pattern_rect(s, (int)((s->counter * 8u) % (unsigned)s->width), s->height / 2, 32, s->height / 4, 0x808080);
    // Noise in the bottom quarter keeps the encoder busy enough to show its real bit rate.
    uint32_t seed = s->counter * 2654435761u + 1;
    for (int y = s->height * 3 / 4; y < s->height; ++y) {
        uint32_t *line = (uint32_t *)(void *)(s->pixels + (size_t)y * (size_t)s->width * 4);
        for (int x = 0; x < s->width; ++x) {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            line[x] = seed & 0xffffff;
        }
    }
    const uint32_t marks[2] = {s->counter, (uint32_t)(uint64_t)(now_seconds() * 1e6)};
    const int block = s->width / MARK_BITS;
    for (int row = 0; row < 2; ++row)
        for (int bit = 0; bit < MARK_BITS; ++bit)
            pattern_rect(s, bit * block, row * block, block, block, (marks[row] >> bit) & 1 ? 0xffffff : 0);
    ++s->counter;
    *f = (struct frame){.width = s->width, .height = s->height, .format = PIX_BGRX,
                        .data = s->pixels, .stride = s->width * 4};
    return true;
}

static bool pattern_cursor(struct source *source, struct cursor *c) {
    *c = ((struct pattern *)source)->cursor;
    return true;
}

static void pattern_close(struct source *source) {
    free(((struct pattern *)source)->pixels);
    free(source);
}

static struct source *pattern_open(const char *selector, const struct source_options *options) {
    int width, height;
    char tail;
    if (sscanf(selector, "%dx%d%c", &width, &height, &tail) != 2 || width < 64 || height < 64 ||
        width > 7680 || height > 4320)
        capture_die("selector", EXIT_USAGE);
    struct pattern *s = calloc(1, sizeof *s);
    if (!s || !(s->pixels = malloc((size_t)width * (size_t)height * 4))) capture_die("memory", EXIT_DISPLAY);
    s->width = width;
    s->height = height;
    s->period = 1.0 / options->fps;
    s->next = now_seconds();
    for (int y = 0; y < 16; ++y)
        for (int x = 0; x < 12; ++x)
            if (x <= y * 3 / 4) memset(s->arrow + (y * 12 + x) * 4, 255, 4);
    s->cursor = (struct cursor){.visible = true, .x = width / 2, .y = height / 2, .width = 12, .height = 16,
                                .serial = 1, .rgba = s->arrow};
    s->source = (struct source){.name = "test", .fd = pattern_fd, .deadline = pattern_deadline,
                                .pump = pattern_pump, .grab = pattern_grab, .cursor = pattern_cursor,
                                .close = pattern_close};
    return &s->source;
}

static volatile sig_atomic_t stopped;

static void on_signal(int number) {
    (void)number;
    stopped = 1;
}

struct session {
    struct source *source;
    struct encoder *encoder;
    struct encoder_config config;
    AVPacket *packet;
    struct commands commands;
    struct cursor_emitter emitter;
    bool cursor_sync;
    bool no_dmabuf, cursor_missing;
    int max_width, max_height;
    int in_width, in_height;
    uint8_t *composed;
    size_t composed_size;
    bool header_written, cursor_announced;
    int generation, count, keyframes;
    double encode_total, encode_max;
};

// The latest picture, with the pointer drawn in when the client does not draw it.
static bool take_picture(struct session *s, struct frame *f) {
    if (!s->source->grab(s->source, f)) return false;
    struct cursor c;
    if (s->commands.local_cursor || !s->source->cursor(s->source, &c) || !c.visible) return true;
    struct frame readable;
    if (!frame_map(f, &readable)) {
        if (!s->cursor_missing && !s->source->use_dmabuf) fprintf(stderr, "cursor_drawn=0 reason=tiled-picture\n");
        s->cursor_missing = true;
        return true;
    }
    const size_t size = (size_t)readable.stride * (size_t)f->height;
    if (size > s->composed_size) {
        uint8_t *grown = realloc(s->composed, size);
        if (grown) {
            s->composed = grown;
            s->composed_size = size;
        }
    }
    const bool room = size <= s->composed_size;
    if (room) memcpy(s->composed, readable.data, size);
    frame_unmap(f, &readable);
    if (!room) return true;
    *f = readable;
    f->data = s->composed;
    cursor_blend(&c, f);
    return true;
}

static void send_cursor(struct session *s) {
    struct cursor c;
    if (!s->cursor_sync || !s->header_written || !s->source->cursor(s->source, &c)) return;
    // Announced only once there is a pointer to send: a picture with it drawn in needs no second one.
    if (!s->cursor_announced) {
        cursor_emit_active(write_cursor, NULL);
        s->cursor_announced = true;
    }
    cursor_emit(&s->emitter, &c, s->in_width, s->in_height, write_cursor, NULL);
}

// Encodes the new picture, or the previous one when fresh is false, and writes it out.
static bool encode_step(struct session *s, bool fresh, bool keyframe, bool *announce) {
    struct frame f;
    const bool need = fresh || !s->encoder || !encoder_has_picture(s->encoder);
    bool got = need && take_picture(s, &f);
    if (got && f.dmabuf && s->no_dmabuf) return false; // still from before the change to memory
    if (got && (!s->encoder || f.width != s->in_width || f.height != s->in_height)) {
        int width, height;
        target_size(f.width, f.height, s->max_width, s->max_height, &width, &height);
        if (!s->encoder || width != s->config.out_width || height != s->config.out_height) {
            encoder_close(s->encoder);
            s->config.out_width = width;
            s->config.out_height = height;
            s->encoder = encoder_open(&s->config);
            if (!s->encoder) capture_die("encoder-unavailable", EXIT_ENCODER);
            *announce = true;
        }
        s->in_width = f.width;
        s->in_height = f.height;
    }
    if (!s->encoder || (!got && !encoder_has_picture(s->encoder))) return false;
    const double begin = now_seconds();
    const int result = encoder_send(s->encoder, got ? &f : NULL, keyframe, s->packet);
    if (result == -2) {
        // Neither the GPU nor the CPU can read it. The encoder is fine: only the source can change this.
        if (!s->source->use_dmabuf) capture_die("picture-layout", EXIT_DISPLAY);
        fprintf(stderr, "dmabuf_refused=1 using=memory\n");
        s->no_dmabuf = true;
        s->source->use_dmabuf(s->source, false);
        // It may have lost its codec on the way. The next picture opens it again.
        encoder_close(s->encoder);
        s->encoder = NULL;
        return false;
    }
    if (result < 0) capture_die("encoder-unavailable", EXIT_ENCODER);
    if (!result) return true;
    const double ms = (now_seconds() - begin) * 1000;
    s->encode_total += ms;
    if (ms > s->encode_max) s->encode_max = ms;
    if (s->packet->size <= 0 || s->packet->size > PACKET_MAX) capture_die("encoder-packet", EXIT_ENCODER);
    ++s->count;
    const bool key = s->packet->flags & AV_PKT_FLAG_KEY;
    s->keyframes += key;
    if (*announce) {
        *announce = false;
        const char *transfer = encoder_gpu_path(s->encoder) ? "dmabuf" : "cpu";
        fprintf(stderr, "gpu_nv12=%d kbps=%d bframes=0 generation=%d next_frame=%d yuv444=0 fps=%d\n",
                encoder_gpu_path(s->encoder), s->config.kbps, s->generation++, s->count, s->config.fps);
        fprintf(stderr, "linux_capture source=%s encoder=%s transfer=%s\n", s->source->name,
                s->config.name, transfer);
        fprintf(stderr, "capture_ready=%d frame=%d input=%dx%d output=%dx%d\n", s->generation - 1, s->count,
                s->in_width, s->in_height, s->config.out_width, s->config.out_height);
    }
    uint8_t head[9] = {'R', '1', 'F', 'R', (uint8_t)encoder_codec_id(s->config.name)};
    size_t at = s->header_written ? 0 : 5;
    put32le(head + at, (uint32_t)s->packet->size);
    struct iovec parts[2] = {{head, at + 4}, {s->packet->data, (size_t)s->packet->size}};
    write_all(parts, 2);
    if (!s->header_written) {
        s->header_written = true;
        fprintf(stderr, "first_frame_encoded=1 codec=%s size=%dx%d\n", s->config.name, s->config.out_width,
                s->config.out_height);
        send_cursor(s);
    }
    av_packet_unref(s->packet);
    return true;
}

static void arm(int timer, double at) {
    struct itimerspec when = {0};
    // An absolute deadline on the monotonic clock does not accumulate delay.
    if (at <= 0) at = 1e-9;
    when.it_value.tv_sec = (time_t)at;
    when.it_value.tv_nsec = (long)((at - (double)when.it_value.tv_sec) * 1e9);
    timerfd_settime(timer, TFD_TIMER_ABSTIME, &when, NULL);
}

static int run(const char *kind, const char *selector, const char *encoder, int fps, int kbps, int seconds) {
    struct session s = {0};
    s.cursor_sync = env_is_1("STREAM_CURSOR_SYNC");
    s.commands = (struct commands){.digits = -1, .kbps = kbps, .local_cursor = s.cursor_sync};
    s.max_width = bounded_env("STREAM_MAX_WIDTH", 640, 7680);
    s.max_height = bounded_env("STREAM_MAX_HEIGHT", 360, 4320);
    s.config = (struct encoder_config){.name = encoder, .fps = fps, .kbps = kbps,
                                       .endless_gop = env_is_1("STREAM_ENDLESS_GOP")};
    if (env_is_1("STREAM_YUV444") || env_is_1("STREAM_TEN"))
        fprintf(stderr, "capture_format_refused yuv444=%d ten=%d using=420-8bit\n",
                env_is_1("STREAM_YUV444"), env_is_1("STREAM_TEN"));
    // The portal and the display hardware keep the pointer apart from the picture. When it has to be
    // drawn here the picture goes through memory.
    const bool vaapi = strstr(encoder, "_vaapi") != NULL;
    const struct source_options options = {.fps = fps,
                                           .cursor_metadata = s.cursor_sync || !strcmp(kind, "pipewire") ||
                                                              !strcmp(kind, "kms"),
                                           .want_dmabuf = vaapi && s.commands.local_cursor};
    if (!strcmp(kind, "test")) s.source = pattern_open(selector, &options);
    else if (!strcmp(kind, "x11") || !strcmp(kind, "x11-window")) s.source = x11_open(kind, selector, &options);
    else if (!strcmp(kind, "pipewire")) s.source = pipewire_open(selector, &options);
    else if (!strcmp(kind, "kms")) s.source = kms_open(selector, &options);
    else capture_die("source-unsupported", EXIT_USAGE);
    if (!s.source) capture_die("source-unavailable", EXIT_DISPLAY);
    s.packet = av_packet_alloc();
    const int timer = timerfd_create(CLOCK_MONOTONIC, TFD_CLOEXEC | TFD_NONBLOCK);
    if (!s.packet || timer < 0) capture_die("memory", EXIT_DISPLAY);
    fcntl(STDIN_FILENO, F_SETFL, fcntl(STDIN_FILENO, F_GETFL) | O_NONBLOCK);

    struct pace pace;
    pace_init(&pace, fps, s.source->hz);
    double last = 0, start = 0, rate_applied_at = -10;
    int applied_kbps = kbps;
    bool dirty = false, announce = false, warned = false, rate_pending = false;
    const double opened = now_seconds();
    double wake = opened;
    while (!stopped) {
        arm(timer, wake);
        struct pollfd fds[3] = {{STDIN_FILENO, POLLIN, 0}, {timer, POLLIN, 0}, {s.source->fd(s.source), POLLIN, 0}};
        if (poll(fds, 3, -1) < 0 && errno != EINTR) break;
        uint64_t expirations;
        if (read(timer, &expirations, sizeof expirations) < 0 && errno != EAGAIN) break;
        if (fds[0].revents) {
            char data[256];
            const ssize_t n = read(STDIN_FILENO, data, sizeof data);
            if (n == 0 || (n < 0 && errno != EAGAIN && errno != EINTR)) break; // the parent is gone
            if (n > 0) commands_feed(&s.commands, data, (size_t)n, s.cursor_sync);
        }
        if (s.commands.cursor_changed && vaapi && s.source->use_dmabuf && !s.no_dmabuf)
            s.source->use_dmabuf(s.source, s.commands.local_cursor);
        double now = now_seconds();
        unsigned presented = 0;
        const int flags = s.source->pump(s.source, now, &presented);
        if (presented) pace_presented(&pace, now, presented);
        if (pace.hz != s.source->hz) {
            pace.hz = s.source->hz;
            pace_choose(&pace);
        }
        if (flags & SOURCE_FRAME) dirty = true;
        if (flags & SOURCE_CURSOR) {
            // A pointer drawn into the picture makes its movement a new picture.
            if (!s.commands.local_cursor) dirty = true;
            send_cursor(&s);
        }

        bool change = s.commands.kbps != applied_kbps;
        const bool cheap = !strcmp(encoder, "libx264");
        // Elsewhere a new rate costs a keyframe, so it takes one every two seconds at most.
        if (change && !cheap && now - rate_applied_at < KEYFRAME_RATE_CHANGE) change = false;
        if (change) {
            applied_kbps = s.commands.kbps;
            rate_applied_at = now;
            s.config.kbps = applied_kbps;
            if (s.encoder) {
                const bool in_place = encoder_set_rate(s.encoder, applied_kbps);
                if (!in_place) {
                    encoder_close(s.encoder);
                    s.encoder = encoder_open(&s.config);
                    if (!s.encoder) capture_die("encoder-unavailable", EXIT_ENCODER);
                }
                fprintf(stderr, "rate_update=%s kbps=%d\n", in_place ? "dynamic" : "reopen", applied_kbps);
                announce = true;
                rate_pending = true;
            }
        }

        const bool force = s.commands.keyframe, pointer_mode = s.commands.cursor_changed;
        const bool due = dirty && now >= pace_due_at(&pace, last);
        const bool idle = now - last >= IDLE_INTERVAL;
        // A request goes out with the next new picture. Only a source with none coming soon gets the
        // previous one again, so a moving screen keeps its pace.
        const bool asked = (force || rate_pending || pointer_mode) && now - last >= 1.5 * pace.period;
        if (asked || due || idle || (!s.count && dirty)) {
            // An idle repeat takes no new picture.
            const bool fresh = dirty || pointer_mode || !s.count;
            if (encode_step(&s, fresh, force, &announce)) {
                if (fresh) dirty = false;
                if (force) {
                    s.commands.keyframe = false;
                    fprintf(stderr, "recovery_frame=%d\n", s.count);
                }
                s.commands.cursor_changed = false;
                rate_pending = false;
                pace_captured(&pace, now);
                last = now;
                if (!start) start = now;
            } else {
                last = now; // nothing to show yet
                dirty = false;
            }
        }
        now = now_seconds();
        if (!s.count && !warned && now - opened >= 4.0) {
            warned = true;
            fprintf(stderr, "capture_status=no_frames_timeout\n");
        }
        if (seconds && start && now - start >= seconds) break;

        wake = last + IDLE_INTERVAL;
        if (dirty && pace_due_at(&pace, last) < wake) wake = pace_due_at(&pace, last);
        if ((s.commands.keyframe || rate_pending || s.commands.cursor_changed) && last + 1.5 * pace.period < wake)
            wake = last + 1.5 * pace.period;
        const double source_wake = s.source->deadline(s.source);
        if (source_wake > 0 && source_wake < wake) wake = source_wake;
        if (wake <= now) wake = now + 0.0005;
    }
    if (s.count)
        fprintf(stderr, "encoded=%d keyframes=%d cap_fps=%.2f encode_mean_ms=%.4f encode_max_ms=%.4f\n", s.count,
                s.keyframes, s.count / (now_seconds() - start > 0.001 ? now_seconds() - start : 0.001),
                s.encode_total / s.count, s.encode_max);
    encoder_close(s.encoder);
    s.source->close(s.source);
    av_packet_free(&s.packet);
    free(s.composed);
    close(timer);
    return 0;
}

// An encoder counts only when it opens and turns one picture into a packet.
static bool encoder_works(const char *name) {
    static uint8_t pixels[640 * 360 * 4];
    const struct encoder_config config = {.name = name, .out_width = 640, .out_height = 360, .fps = 60,
                                          .kbps = 4000};
    struct encoder *e = encoder_open(&config);
    if (!e) return false;
    AVPacket *packet = av_packet_alloc();
    const struct frame f = {.width = 640, .height = 360, .format = PIX_BGRX, .data = pixels, .stride = 640 * 4};
    int result = packet ? encoder_send(e, &f, true, packet) : -1;
    // Some hardware encoders hold the first pictures.
    for (int i = 0; i < 4 && result == 0; ++i) result = encoder_send(e, NULL, false, packet);
    av_packet_free(&packet);
    encoder_close(e);
    return result > 0;
}

static int probe(void) {
    static const char *const encoders[] = {"hevc_nvenc", "h264_nvenc", "av1_nvenc", "hevc_vaapi", "h264_vaapi",
                                           "av1_vaapi", "h264_v4l2m2m", "libx264"};
    av_log_set_level(AV_LOG_QUIET);
    printf("{\"encoders\":[");
    const char *comma = "";
    for (size_t i = 0; i < sizeof encoders / sizeof *encoders; ++i)
        if (encoder_works(encoders[i])) {
            printf("%s\"%s\"", comma, encoders[i]);
            comma = ",";
        }
    printf("],\"sources\":[");
    comma = "";
    if (x11_usable()) {
        printf("\"x11\"");
        comma = ",";
    }
#ifndef WITHOUT_PIPEWIRE
    printf("%s\"pipewire\"", comma);
    comma = ",";
#endif
    if (kms_usable()) printf("%s\"kms\"", comma);
    printf("]}\n");
    return 0;
}

#define CHECK(condition)                                                  \
    do {                                                                  \
        if (!(condition)) {                                               \
            fprintf(stderr, "self_test_failed line=%d\n", __LINE__);      \
            return 1;                                                     \
        }                                                                 \
    } while (0)

struct recorded {
    int messages;
    uint8_t kind;
    uint32_t length;
};

static void record(void *context, const uint8_t *message, uint32_t length) {
    struct recorded *r = context;
    ++r->messages;
    r->kind = message[0];
    r->length = length;
}

static bool near(int value, int wanted) { return value >= wanted - 2 && value <= wanted + 2; }

static int self_test(void) {
    int w, h;
    target_size(1921, 1081, 0, 0, &w, &h);
    CHECK(w == 1920 && h == 1080);
    target_size(3840, 2160, 1920, 1080, &w, &h);
    CHECK(w == 1920 && h == 1080);
    target_size(2560, 1440, 1280, 0, &w, &h);
    CHECK(w == 1280 && h == 720);

    struct commands c = {.digits = -1, .kbps = 1000, .local_cursor = true};
    commands_feed(&c, "B00", 3, true);
    commands_feed(&c, "8000\n", 5, true);
    CHECK(c.kbps == 8000 && !c.keyframe);
    commands_feed(&c, "B000100\nB12\n", 12, true);
    CHECK(c.kbps == 8000);
    commands_feed(&c, "V3:9\n", 5, true);
    CHECK(c.keyframe);
    c.keyframe = false;
    commands_feed(&c, "C1", 2, true);
    CHECK(!c.local_cursor && c.cursor_changed && !c.keyframe);
    commands_feed(&c, "C0I", 3, true);
    CHECK(c.local_cursor && c.keyframe);

    struct pace p;
    pace_init(&p, 60, 144);
    CHECK(p.phased);
    pace_init(&p, 60, 60);
    CHECK(!p.phased);

    CHECK(x11_local_display(":0") && x11_local_display(":12+0,0,8,8"));
    CHECK(!x11_local_display("host:0") && !x11_local_display("127.0.0.1:0") && !x11_local_display("::1"));

    uint8_t rgba[16] = {255, 255, 255, 255, 64, 0, 0, 128};
    cursor_unpremultiply(rgba, 4);
    CHECK(rgba[0] == 255 && rgba[4] == 128);
    struct cursor cursor = {.visible = true, .width = 2, .height = 2, .serial = 1, .rgba = rgba};
    struct cursor_emitter emitter = {0};
    struct recorded r = {0};
    cursor_emit(&emitter, &cursor, 640, 360, record, &r);
    CHECK(r.messages == 1 && r.kind == 4 && r.length == 21 + 16);
    cursor_emit(&emitter, &cursor, 640, 360, record, &r);
    CHECK(r.messages == 1);
    cursor.visible = false;
    cursor_emit(&emitter, &cursor, 640, 360, record, &r);
    CHECK(r.messages == 2 && r.kind == 2);
    cursor.visible = true;
    cursor_emit(&emitter, &cursor, 640, 360, record, &r);
    CHECK(r.messages == 3 && r.kind == 3 && r.length == 9);

    // BT.709 limited range values of pure red, white and black.
    const uint32_t colors[3] = {0x00ff0000, 0x00ffffff, 0};
    const int expected[3][3] = {{63, 102, 240}, {235, 128, 128}, {16, 128, 128}};
    for (int i = 0; i < 3; ++i) {
        static uint32_t pixels[64 * 64];
        static uint8_t y[64 * 64], uv[64 * 32];
        for (int n = 0; n < 64 * 64; ++n) pixels[n] = colors[i];
        const struct frame f = {.width = 64, .height = 64, .format = PIX_BGRX, .data = (uint8_t *)pixels,
                                .stride = 64 * 4};
        encoder_convert_bt709(&f, y, uv, 64, 64);
        CHECK(near(y[64 * 32 + 32], expected[i][0]));
        CHECK(near(uv[64 * 16 + 32], expected[i][1]) && near(uv[64 * 16 + 33], expected[i][2]));
    }
    CHECK(encoder_codec_id("libx264") == 1 && encoder_codec_id("hevc_nvenc") == 2 &&
          encoder_codec_id("av1_vaapi") == 3 && encoder_codec_id("mpeg4") == 0);
    puts("self_test=ok");
    return 0;
}

static bool number(const char *text, int low, int high, int *out) {
    char *end = NULL;
    const long n = strtol(text, &end, 10);
    if (end == text || *end || n < low || n > high) return false;
    *out = (int)n;
    return true;
}

int main(int argc, char **argv) {
    signal(SIGPIPE, SIG_IGN);
    signal(SIGTERM, on_signal);
    signal(SIGINT, on_signal);
    av_log_set_level(AV_LOG_ERROR);
    if (argc == 2 && !strcmp(argv[1], "--probe")) return probe();
    if (argc == 2 && !strcmp(argv[1], "--self-test")) return self_test();
    if (argc == 3 && !strcmp(argv[1], "--monitors")) return x11_monitors(argv[2], stdout);
    int fps, kbps, seconds;
    if (argc != 7 || !encoder_codec_id(argv[3]) || !number(argv[4], 1, 480, &fps) ||
        !number(argv[5], COMMAND_KBPS_MIN, COMMAND_KBPS_MAX, &kbps) || !number(argv[6], 0, 86400, &seconds)) {
        fprintf(stderr, "uso: stream-capture <fonte> <seletor> <encoder> <fps> <kbps> <segundos>\n"
                        "     stream-capture --probe | --self-test | --monitors :N\n");
        return EXIT_USAGE;
    }
    setpriority(PRIO_PROCESS, 0, -5); // ignored without permission
    return run(argv[1], argv[2], argv[3], fps, kbps, seconds);
}
