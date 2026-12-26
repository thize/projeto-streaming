// What the parts of the native Linux player share.
#ifndef STREAM_PLAYER_H
#define STREAM_PLAYER_H

#include <SDL3/SDL.h>
#include <libavcodec/avcodec.h>
#include <libavutil/frame.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>

#include "protocol.h"

// Monotonic milliseconds and nanoseconds.
static inline uint64_t now_ms(void) {
    return SDL_GetTicks();
}

static inline bool env_is_one(const char *name) {
    const char *v = getenv(name);
    return v && !strcmp(v, "1");
}

// Lines the Rust process reads.
#define SAY(...)                                                                                             \
    do {                                                                                                     \
        fprintf(stderr, __VA_ARGS__);                                                                        \
        fflush(stderr);                                                                                      \
    } while (0)

// main.c
void wake_main(void);
// What other threads leave for the main one.
struct message {
    int kind; // 'c' cursor, 'r' rumble, 's' statistics, 'n' notice and its time
    size_t size;
    struct message *next;
    uint8_t data[];
};
struct message *take_messages(void);
int read_raw(int fd);

// decode.c
enum decoder_path { PATH_VAAPI, PATH_CUDA, PATH_V4L2, PATH_SOFTWARE, PATH_COUNT };
const char *decoder_name(int path);
int decoder_first_path(const char *setting);
// Codec and, for a container, its parameters. Before the first packet.
void decoder_configure(int codec, const AVCodecParameters *parameters);
bool decoder_start(void);
// Takes the packet. Blocks while the short queue is full. False when the player is closing.
bool decoder_push(AVPacket *packet);
void decoder_end(void);
void decoder_stop(void);
// The newest picture, or NULL. pts holds the arrival time of its packet in nanoseconds.
AVFrame *decoder_take(int *path);
bool decoder_done(void);
bool decoder_failed(void);
int decoder_errors(void);
unsigned decoder_count(void);
unsigned decoder_superseded(void);
// Set by the renderer: whether hardware pictures can go to the screen without a copy.
extern atomic_bool g_dmabuf;

// render.c
bool render_init(bool fullscreen, bool vsync);
void render_quit(void);
bool render_frame(AVFrame *frame); // takes the frame
bool render_present(void);
void render_dirty(void);
bool render_is_dirty(void);
SDL_Window *render_window(void);
// The video inside the window, in window coordinates. Empty before the first picture.
SDL_FRect render_video_rect(void);
const char *render_backend(void);
const char *render_renderer(void);
const char *render_transfer(void);
void render_video_size(int *w, int *h);
void render_toggle_fullscreen(void);
bool render_is_fullscreen(void);
void render_cursor_message(const uint8_t *data, size_t size);
bool render_cursor_shows(bool relative);
bool render_cursor_has_shape(void);
// Whether the host tells when a program takes the pointer for itself, if one has it now and the
// place where it was taken or given back.
struct host_pointer {
    bool told, held;
    uint16_t x, y;
};
struct host_pointer render_host_pointer(void);
// Where the local pointer is, for the drawn cursor, in window coordinates.
void render_cursor_at(float x, float y, bool visible);
bool render_read_pixel(int x, int y, uint8_t rgb[3]);

// overlay.c
void overlay_init(SDL_Renderer *renderer);
void overlay_quit(void);
void overlay_toggle(void);
bool overlay_visible(void);
void overlay_stats(const char *text);
// A short message at the top. duration_ms 0 keeps it until the next one or overlay_toast_clear.
void overlay_toast(const char *text, unsigned duration_ms);
void overlay_toast_clear(void);
enum notice { NOTICE_NONE, NOTICE_LINK, NOTICE_CAPTURE };
void overlay_notice(enum notice notice);
enum notice overlay_current_notice(void);
void overlay_draw(SDL_Renderer *renderer, int width, int height);
// Next time something on screen expires, 0 when nothing will.
uint64_t overlay_deadline(void);
void overlay_tick(uint64_t now);
int overlay_glyph_missing(const char *text);

// input.c
void input_init(void);
void input_event(const SDL_Event *event);
void input_tick(uint64_t now);
uint64_t input_deadline(void);
void input_shutdown(void);
void input_video_changed(void);
void input_fullscreen_changed(void);
void input_cursor_changed(void);
bool input_active(void);
bool input_emits(void);
void input_request_keyframe(void); // from any thread
void input_send(const uint8_t record[24]);
// Tests replace stdout with this.
extern void (*g_record_sink)(const uint8_t record[24]);
uint8_t scan_for(SDL_Scancode code);

// pads.c
void pads_init(bool virtual_pads, bool simple_pad);
void pads_quit(void);
void pads_event(const SDL_Event *event);
void pads_tick(uint64_t now, bool active);
uint64_t pads_deadline(void);
void pads_rumble(uint8_t slot, uint8_t large, uint8_t small);
// The simple pad of game sessions: game keys, extra buttons and right stick movement.
void pads_simple(bool active, uint8_t *keys, uint8_t *buttons, int *dx, int *dy);

#endif
