// Types and wire constants shared by the Linux capture process.
#ifndef STREAM_CAPTURE_PROTOCOL_H
#define STREAM_CAPTURE_PROTOCOL_H

#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#define CURSOR_SENTINEL 0xFFFFFFFEu
#define CURSOR_MAX_SIDE 256
#define PACKET_MAX 8388608
#define COMMAND_KBPS_MIN 500
#define COMMAND_KBPS_MAX 500000

enum {
    EXIT_DISPLAY = 2,
    EXIT_LOST = 3,
    EXIT_KMS = 4,
    EXIT_ENCODER = 5,
    EXIT_OUTPUT = 7,
    EXIT_USAGE = 64,
};

enum pixel_format { PIX_BGRX, PIX_BGRA, PIX_RGBX, PIX_RGBA };

// One picture. CPU pictures use data/stride; DMA-BUF pictures use the plane table.
struct frame {
    int width, height;
    enum pixel_format format;
    uint8_t *data;
    int stride;
    bool dmabuf;
    int planes;
    int fd[4];
    uint32_t offset[4], pitch[4];
    uint32_t fourcc;
    uint64_t modifier;
};

struct cursor {
    bool visible;
    int x, y;                  // top left corner of the image, in source pixels
    int width, height;
    int hot_x, hot_y;
    uint64_t serial;           // changes with the image, 0 while there is none
    const uint8_t *rgba;       // straight alpha
};

enum { SOURCE_FRAME = 1, SOURCE_CURSOR = 2 };

struct source {
    const char *name;
    bool dmabuf;               // the pictures arrive as DMA-BUF
    double hz;                 // refresh rate of what is captured, 0 when unknown
    int (*fd)(struct source *);
    // Sources without events return when pump has to run again; 0 means only on fd activity.
    double (*deadline)(struct source *);
    // Returns SOURCE_* flags and the number of pictures presented. Exits when the source is gone.
    int (*pump)(struct source *, double now, unsigned *presented);
    bool (*grab)(struct source *, struct frame *);
    bool (*cursor)(struct source *, struct cursor *);
    // Optional: moves the pictures between DMA-BUF and memory, where the pointer can be drawn.
    void (*use_dmabuf)(struct source *, bool);
    void (*close)(struct source *);
};

struct source_options {
    int fps;
    bool cursor_metadata;      // the client draws the pointer
    bool want_dmabuf;          // the encoder imports DMA-BUF directly
};

static inline double now_seconds(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (double)t.tv_sec + (double)t.tv_nsec / 1e9;
}

static inline __attribute__((noreturn)) void capture_die(const char *reason, int code) {
    fprintf(stderr, "CAPTURE_ERROR=%s\n", reason);
    exit(code);
}

// The source disappeared in the middle of the session.
static inline __attribute__((noreturn)) void capture_lost(const char *reason) {
    fprintf(stderr, "capture_access=lost\n");
    capture_die(reason, EXIT_LOST);
}

// x11.c
struct source *x11_open(const char *kind, const char *selector, const struct source_options *);
bool x11_local_display(const char *selector);
bool x11_usable(void);
int x11_monitors(const char *display, FILE *out);
// pipewire.c
struct source *pipewire_open(const char *selector, const struct source_options *);
// kms.c
struct source *kms_open(const char *selector, const struct source_options *);
bool kms_usable(void);

// encode.c
struct encoder_config {
    const char *name;
    int out_width, out_height;
    int fps, kbps;
    bool endless_gop;
};
struct encoder;
struct AVPacket;
struct encoder *encoder_open(const struct encoder_config *);
// A NULL frame encodes the previous picture again. Returns 1 with a packet, 0 without, -1 on failure
// and -2 when the picture is in a layout this encoder cannot take.
int encoder_send(struct encoder *, const struct frame *, bool keyframe, struct AVPacket *);
bool encoder_has_picture(const struct encoder *);
// False when the encoder has to be opened again to take the new rate.
bool encoder_set_rate(struct encoder *, int kbps);
bool encoder_gpu_path(const struct encoder *);
void encoder_close(struct encoder *);
int encoder_codec_id(const char *name);
// The same picture readable by the CPU. False when a DMA-BUF cannot be read directly.
bool frame_map(const struct frame *, struct frame *readable);
void frame_unmap(const struct frame *, struct frame *readable);
void encoder_convert_bt709(const struct frame *, uint8_t *y, uint8_t *uv, int width, int height);

// cursor.c
struct cursor_emitter {
    bool valid, visible;
    uint64_t hash, serial;
    int source_width, source_height;
    uint64_t cache[16];
    size_t next, count;
};
typedef void (*cursor_write)(void *context, const uint8_t *message, uint32_t length);
void cursor_emit_active(cursor_write, void *context);
void cursor_emit(struct cursor_emitter *, const struct cursor *, int source_width, int source_height,
                 cursor_write, void *context);
void cursor_blend(const struct cursor *, struct frame *);
// Premultiplied ARGB words (XFixes) to straight RGBA.
void cursor_unpremultiply(uint8_t *rgba, size_t pixels);

#endif
