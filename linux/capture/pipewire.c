// ScreenCast portal stream: DMA-BUF or shared memory pictures and the pointer as metadata.
#include "protocol.h"

#ifndef WITHOUT_PIPEWIRE

#include <fcntl.h>
#include <unistd.h>
#include <sys/mman.h>
#include <pipewire/pipewire.h>
#include <spa/param/buffers.h>
#include <spa/param/video/format-utils.h>
#include <spa/pod/builder.h>
#include <spa/buffer/meta.h>
#include <spa/utils/result.h>

#define MOD_INVALID 0x00ffffffffffffffULL
#define CURSOR_META_SIZE(side) \
    (sizeof(struct spa_meta_cursor) + sizeof(struct spa_meta_bitmap) + (side) * (side) * 4)

struct pipewire {
    struct source source;
    struct pw_loop *loop;
    struct pw_context *context;
    struct pw_core *core;
    struct pw_registry *registry;
    struct pw_stream *stream;
    struct spa_hook core_listener, registry_listener, stream_listener;
    uint32_t node;
    int fps;
    bool cursor_metadata, want_dmabuf;
    struct spa_video_info_raw format;
    bool has_modifier, negotiated;
    // Latest picture: a copy of shared memory, or the DMA-BUF buffer held until the next one.
    uint8_t *pixels;
    size_t pixels_size;
    struct pw_buffer *held;
    struct frame frame;
    bool has_frame, connected;
    uint8_t cursor_rgba[CURSOR_MAX_SIDE * CURSOR_MAX_SIDE * 4];
    struct cursor cursor;
    bool has_cursor;
    int flags;
    unsigned presented;
};

static __attribute__((noreturn)) void portal_closed(void) { capture_lost("portal-closed"); }

static void on_core_error(void *data, uint32_t id, int seq, int res, const char *message) {
    (void)data;
    (void)seq;
    fprintf(stderr, "pipewire_error=%u %s %s\n", id, spa_strerror(res), message);
    if (id == PW_ID_CORE) portal_closed();
}

static const struct pw_core_events core_events = {PW_VERSION_CORE_EVENTS, .error = on_core_error};

static void on_global_remove(void *data, uint32_t id) {
    struct pipewire *s = data;
    if (id == s->node) portal_closed();
}

static const struct pw_registry_events registry_events = {PW_VERSION_REGISTRY_EVENTS,
                                                          .global_remove = on_global_remove};

static void on_state(void *data, enum pw_stream_state old, enum pw_stream_state state, const char *error) {
    struct pipewire *s = data;
    (void)old;
    if (error) fprintf(stderr, "pipewire_state=%s %s\n", pw_stream_state_as_string(state), error);
    if (state == PW_STREAM_STATE_ERROR || (state == PW_STREAM_STATE_UNCONNECTED && s->connected))
        portal_closed();
    if (state == PW_STREAM_STATE_STREAMING) s->connected = true;
}

static const struct spa_pod *build_format(struct spa_pod_builder *b, uint32_t format, int fps,
                                          const uint64_t *modifiers, int count, bool fixed) {
    struct spa_pod_frame object, choice;
    spa_pod_builder_push_object(b, &object, SPA_TYPE_OBJECT_Format, SPA_PARAM_EnumFormat);
    spa_pod_builder_add(b, SPA_FORMAT_mediaType, SPA_POD_Id(SPA_MEDIA_TYPE_video), 0);
    spa_pod_builder_add(b, SPA_FORMAT_mediaSubtype, SPA_POD_Id(SPA_MEDIA_SUBTYPE_raw), 0);
    spa_pod_builder_add(b, SPA_FORMAT_VIDEO_format, SPA_POD_Id(format), 0);
    if (count > 0 && fixed) {
        spa_pod_builder_prop(b, SPA_FORMAT_VIDEO_modifier, SPA_POD_PROP_FLAG_MANDATORY);
        spa_pod_builder_long(b, (int64_t)modifiers[0]);
    } else if (count > 0) {
        spa_pod_builder_prop(b, SPA_FORMAT_VIDEO_modifier,
                             SPA_POD_PROP_FLAG_MANDATORY | SPA_POD_PROP_FLAG_DONT_FIXATE);
        spa_pod_builder_push_choice(b, &choice, SPA_CHOICE_Enum, 0);
        spa_pod_builder_long(b, (int64_t)modifiers[0]); // default
        for (int i = 0; i < count; ++i) spa_pod_builder_long(b, (int64_t)modifiers[i]);
        spa_pod_builder_pop(b, &choice);
    }
    spa_pod_builder_add(b, SPA_FORMAT_VIDEO_size,
                        SPA_POD_CHOICE_RANGE_Rectangle(&SPA_RECTANGLE(1920, 1080), &SPA_RECTANGLE(2, 2),
                                                       &SPA_RECTANGLE(16384, 16384)),
                        0);
    // Portals announce a variable rate (0/1), other producers a fixed one.
    spa_pod_builder_add(b, SPA_FORMAT_VIDEO_framerate,
                        SPA_POD_CHOICE_RANGE_Fraction(&SPA_FRACTION(0, 1), &SPA_FRACTION(0, 1),
                                                      &SPA_FRACTION(1000, 1)),
                        0);
    if (fps)
        spa_pod_builder_add(b, SPA_FORMAT_VIDEO_maxFramerate,
                            SPA_POD_CHOICE_RANGE_Fraction(&SPA_FRACTION((uint32_t)fps, 1),
                                                          &SPA_FRACTION(1, 1), &SPA_FRACTION(1000, 1)),
                            0);
    return spa_pod_builder_pop(b, &object);
}

static const uint32_t video_formats[] = {SPA_VIDEO_FORMAT_BGRx, SPA_VIDEO_FORMAT_BGRA,
                                         SPA_VIDEO_FORMAT_RGBx, SPA_VIDEO_FORMAT_RGBA};
// Without a query of the importer only linear and implicit layouts are safe to offer.
static const uint64_t modifiers[] = {0, MOD_INVALID};

#define FORMAT_OFFERS 12

// DMA-BUF offers first, shared memory after them. The last ones ask for no maximum rate: the
// wlroots portal on an output without refresh rate announces an empty range that nothing matches.
static uint32_t offer_formats(struct pipewire *s, struct spa_pod_builder *b, const struct spa_pod **params) {
    uint32_t n = 0;
    if (s->want_dmabuf)
        for (int i = 0; i < 4; ++i)
            params[n++] = build_format(b, video_formats[i], s->fps, modifiers, 2, false);
    for (int i = 0; i < 4; ++i) params[n++] = build_format(b, video_formats[i], s->fps, NULL, 0, false);
    for (int i = 0; i < 4; ++i) params[n++] = build_format(b, video_formats[i], 0, NULL, 0, false);
    return n;
}

static void on_param(void *data, uint32_t id, const struct spa_pod *param) {
    struct pipewire *s = data;
    if (!param || id != SPA_PARAM_Format) return;
    uint32_t type, subtype;
    if (spa_format_parse(param, &type, &subtype) < 0 || type != SPA_MEDIA_TYPE_video ||
        subtype != SPA_MEDIA_SUBTYPE_raw)
        return;
    struct spa_video_info_raw info = {0};
    if (spa_format_video_raw_parse(param, &info) < 0) return;
    const struct spa_pod_prop *modifier = spa_pod_find_prop(param, NULL, SPA_FORMAT_VIDEO_modifier);
    uint8_t storage[8192];
    struct spa_pod_builder b = SPA_POD_BUILDER_INIT(storage, sizeof storage);
    const struct spa_pod *params[1 + FORMAT_OFFERS];
    if (modifier && (modifier->flags & SPA_POD_PROP_FLAG_DONT_FIXATE)) {
        // Fix the producer's first choice and offer the rest again.
        uint32_t count, choice;
        const struct spa_pod *values = spa_pod_get_values(&modifier->value, &count, &choice);
        const uint64_t *list = SPA_POD_BODY_CONST(values);
        const uint64_t fixed = count > 1 && choice == SPA_CHOICE_Enum ? list[1] : list[0];
        params[0] = build_format(&b, info.format, s->fps, &fixed, 1, true);
        const uint32_t n = offer_formats(s, &b, params + 1);
        pw_stream_update_params(s->stream, params, n + 1);
        return;
    }
    s->format = info;
    s->has_modifier = modifier != NULL;
    s->negotiated = true;
    if (s->held) {
        pw_stream_queue_buffer(s->stream, s->held);
        s->held = NULL;
    }
    s->has_frame = false;
    const int types = s->has_modifier ? 1 << SPA_DATA_DmaBuf : (1 << SPA_DATA_MemFd) | (1 << SPA_DATA_MemPtr);
    uint32_t n = 0;
    params[n++] = spa_pod_builder_add_object(&b, SPA_TYPE_OBJECT_ParamBuffers, SPA_PARAM_Buffers,
        SPA_PARAM_BUFFERS_buffers, SPA_POD_CHOICE_RANGE_Int(4, 2, 16),
        SPA_PARAM_BUFFERS_dataType, SPA_POD_CHOICE_FLAGS_Int(types));
    params[n++] = spa_pod_builder_add_object(&b, SPA_TYPE_OBJECT_ParamMeta, SPA_PARAM_Meta,
        SPA_PARAM_META_type, SPA_POD_Id(SPA_META_Header),
        SPA_PARAM_META_size, SPA_POD_Int((int)sizeof(struct spa_meta_header)));
    if (s->cursor_metadata)
        params[n++] = spa_pod_builder_add_object(&b, SPA_TYPE_OBJECT_ParamMeta, SPA_PARAM_Meta,
            SPA_PARAM_META_type, SPA_POD_Id(SPA_META_Cursor),
            SPA_PARAM_META_size, SPA_POD_CHOICE_RANGE_Int((int)CURSOR_META_SIZE(64),
                (int)CURSOR_META_SIZE(1), (int)CURSOR_META_SIZE(CURSOR_MAX_SIDE)));
    pw_stream_update_params(s->stream, params, n);
}

static void read_cursor(struct pipewire *s, const struct spa_meta *meta) {
    const struct spa_meta_cursor *m = meta->data;
    if (meta->size < sizeof *m) return;
    if (!spa_meta_cursor_is_valid(m)) {
        // Compositors clear the number when the pointer is outside the shared picture.
        if (s->cursor.visible) s->flags |= SOURCE_CURSOR;
        s->cursor.visible = false;
        return;
    }
    const size_t at = m->bitmap_offset;
    if (at >= sizeof *m && at + sizeof(struct spa_meta_bitmap) <= meta->size) {
        const struct spa_meta_bitmap *bitmap = SPA_PTROFF(m, at, const struct spa_meta_bitmap);
        const uint32_t w = bitmap->size.width, h = bitmap->size.height;
        if (!w || !h) {
            s->cursor.rgba = NULL; // hidden by the compositor
        } else if (w <= CURSOR_MAX_SIDE && h <= CURSOR_MAX_SIDE && bitmap->stride >= (int32_t)(w * 4) &&
                   at + bitmap->offset + (size_t)bitmap->stride * h <= meta->size) {
            const uint8_t *pixels = SPA_PTROFF(bitmap, bitmap->offset, const uint8_t);
            const bool bgr = bitmap->format == SPA_VIDEO_FORMAT_BGRA || bitmap->format == SPA_VIDEO_FORMAT_ABGR;
            const int alpha = bitmap->format == SPA_VIDEO_FORMAT_ARGB || bitmap->format == SPA_VIDEO_FORMAT_ABGR ? 0 : 3;
            const int color = alpha == 0 ? 1 : 0;
            for (uint32_t y = 0; y < h; ++y)
                for (uint32_t x = 0; x < w; ++x) {
                    const uint8_t *in = pixels + (size_t)y * (size_t)bitmap->stride + x * 4;
                    uint8_t *out = s->cursor_rgba + ((size_t)y * w + x) * 4;
                    out[0] = in[color + (bgr ? 2 : 0)];
                    out[1] = in[color + 1];
                    out[2] = in[color + (bgr ? 0 : 2)];
                    out[3] = in[alpha];
                }
            cursor_unpremultiply(s->cursor_rgba, (size_t)w * h);
            s->cursor.width = (int)w;
            s->cursor.height = (int)h;
            s->cursor.rgba = s->cursor_rgba;
            ++s->cursor.serial;
        }
        s->has_cursor = true;
        s->flags |= SOURCE_CURSOR;
    }
    const int x = m->position.x - m->hotspot.x, y = m->position.y - m->hotspot.y;
    const bool visible = s->cursor.rgba != NULL;
    if (x != s->cursor.x || y != s->cursor.y || visible != s->cursor.visible) s->flags |= SOURCE_CURSOR;
    s->cursor.hot_x = m->hotspot.x;
    s->cursor.hot_y = m->hotspot.y;
    s->cursor.x = x;
    s->cursor.y = y;
    s->cursor.visible = visible;
}

static enum pixel_format pixel_format_of(uint32_t format, uint32_t *fourcc) {
    switch (format) {
    case SPA_VIDEO_FORMAT_BGRA: *fourcc = 0x34325241; return PIX_BGRA;
    case SPA_VIDEO_FORMAT_RGBx: *fourcc = 0x34324258; return PIX_RGBX;
    case SPA_VIDEO_FORMAT_RGBA: *fourcc = 0x34324241; return PIX_RGBA;
    default: *fourcc = 0x34325258; return PIX_BGRX;
    }
}

// Shared memory is mapped here: PipeWire's own mapping follows the producer's flags, and some
// producers hand out buffers it leaves unreadable.
struct mapping {
    void *memory;
    size_t size;
};

// Takes the picture of a buffer. Returns true when the buffer has to be kept.
static bool take_picture(struct pipewire *s, struct pw_buffer *buffer) {
    struct spa_buffer *b = buffer->buffer;
    const struct spa_meta_header *header = spa_buffer_find_meta_data(b, SPA_META_Header, sizeof *header);
    if (!b->n_datas || (header && (header->flags & SPA_META_HEADER_FLAG_CORRUPTED))) return false;
    const struct spa_data *d = &b->datas[0];
    if (d->chunk->flags & SPA_CHUNK_FLAG_CORRUPTED) return false;
    const int width = (int)s->format.size.width, height = (int)s->format.size.height;
    uint32_t fourcc;
    struct frame f = {.width = width, .height = height,
                      .format = pixel_format_of(s->format.format, &fourcc)};
    const int stride = d->chunk->stride > 0 ? d->chunk->stride : width * 4;
    if (d->type == SPA_DATA_DmaBuf) {
        // A buffer with only the pointer has an empty chunk.
        if (!d->chunk->size && d->chunk->stride <= 0) return false;
        f.dmabuf = true;
        f.fourcc = fourcc;
        f.modifier = s->has_modifier ? s->format.modifier : MOD_INVALID;
        for (uint32_t i = 0; i < b->n_datas && i < 4; ++i) {
            f.fd[i] = (int)b->datas[i].fd;
            f.offset[i] = b->datas[i].chunk->offset;
            f.pitch[i] = (uint32_t)b->datas[i].chunk->stride;
            f.planes = (int)i + 1;
        }
        s->frame = f;
    } else {
        const size_t size = (size_t)stride * (size_t)height;
        const struct mapping *m = buffer->user_data;
        const uint8_t *memory = m ? (const uint8_t *)m->memory + d->mapoffset
                                  : d->type == SPA_DATA_MemPtr ? d->data : NULL;
        if (!memory || !d->chunk->size || (size_t)d->chunk->offset + size > d->maxsize || stride < width * 4)
            return false;
        if (size > s->pixels_size) {
            uint8_t *grown = realloc(s->pixels, size);
            if (!grown) return false;
            s->pixels = grown;
            s->pixels_size = size;
        }
        memcpy(s->pixels, memory + d->chunk->offset, size);
        f.data = s->pixels;
        f.stride = stride;
        s->frame = f;
    }
    s->has_frame = true;
    s->flags |= SOURCE_FRAME;
    ++s->presented;
    return f.dmabuf;
}

static void on_process(void *data) {
    struct pipewire *s = data;
    struct pw_buffer *buffer;
    while ((buffer = pw_stream_dequeue_buffer(s->stream))) {
        const struct spa_meta *cursor = s->cursor_metadata
            ? spa_buffer_find_meta(buffer->buffer, SPA_META_Cursor) : NULL;
        if (cursor) read_cursor(s, cursor);
        if (s->negotiated && take_picture(s, buffer)) {
            if (s->held) pw_stream_queue_buffer(s->stream, s->held);
            s->held = buffer;
        } else {
            pw_stream_queue_buffer(s->stream, buffer);
        }
    }
}

static void on_add_buffer(void *data, struct pw_buffer *buffer) {
    (void)data;
    const struct spa_data *d = &buffer->buffer->datas[0];
    if (!buffer->buffer->n_datas || d->type != SPA_DATA_MemFd) return;
    struct mapping *m = calloc(1, sizeof *m);
    if (!m) return;
    m->size = (size_t)d->maxsize + d->mapoffset;
    m->memory = mmap(NULL, m->size, PROT_READ, MAP_SHARED, (int)d->fd, 0);
    if (m->memory == MAP_FAILED) {
        fprintf(stderr, "pipewire_map=failed\n");
        free(m);
        return;
    }
    buffer->user_data = m;
}

static void on_remove_buffer(void *data, struct pw_buffer *buffer) {
    struct pipewire *s = data;
    struct mapping *m = buffer->user_data;
    if (m) {
        munmap(m->memory, m->size);
        free(m);
        buffer->user_data = NULL;
    }
    if (s->held == buffer) {
        s->held = NULL;
        s->has_frame = false;
    }
}

static const struct pw_stream_events stream_events = {
    PW_VERSION_STREAM_EVENTS,
    .state_changed = on_state,
    .param_changed = on_param,
    .add_buffer = on_add_buffer,
    .remove_buffer = on_remove_buffer,
    .process = on_process,
};

static int pipewire_fd(struct source *source) {
    return pw_loop_get_fd(((struct pipewire *)source)->loop);
}

static double pipewire_deadline(struct source *source) {
    (void)source;
    return 0;
}

static int pipewire_pump(struct source *source, double now, unsigned *presented) {
    struct pipewire *s = (struct pipewire *)source;
    (void)now;
    for (int i = 0; i < 32 && pw_loop_iterate(s->loop, 0) > 0; ++i) {
    }
    const int flags = s->flags;
    *presented = s->presented;
    s->flags = 0;
    s->presented = 0;
    return flags;
}

static bool pipewire_grab(struct source *source, struct frame *f) {
    struct pipewire *s = (struct pipewire *)source;
    if (!s->has_frame) return false;
    *f = s->frame;
    return true;
}

static bool pipewire_cursor(struct source *source, struct cursor *c) {
    struct pipewire *s = (struct pipewire *)source;
    if (!s->has_cursor) return false;
    *c = s->cursor;
    return true;
}

// The new list of formats makes the producer negotiate again.
static void pipewire_use_dmabuf(struct source *source, bool wanted) {
    struct pipewire *s = (struct pipewire *)source;
    if (s->want_dmabuf == wanted) return;
    s->want_dmabuf = wanted;
    uint8_t storage[8192];
    struct spa_pod_builder b = SPA_POD_BUILDER_INIT(storage, sizeof storage);
    const struct spa_pod *params[FORMAT_OFFERS];
    pw_stream_update_params(s->stream, params, offer_formats(s, &b, params));
}

static void pipewire_close(struct source *source) {
    struct pipewire *s = (struct pipewire *)source;
    s->connected = false;
    spa_hook_remove(&s->stream_listener);
    pw_stream_destroy(s->stream);
    pw_proxy_destroy((struct pw_proxy *)s->registry);
    pw_core_disconnect(s->core);
    pw_context_destroy(s->context);
    pw_loop_leave(s->loop);
    pw_loop_destroy(s->loop);
    pw_deinit();
    free(s->pixels);
    free(s);
}

struct source *pipewire_open(const char *selector, const struct source_options *options) {
    int fd;
    unsigned node;
    char tail;
    if (sscanf(selector, "fd=%d:node=%u%c", &fd, &node, &tail) != 2 || fd < 0 || fcntl(fd, F_GETFD) < 0)
        capture_die("selector", EXIT_USAGE);
    struct pipewire *s = calloc(1, sizeof *s);
    if (!s) return NULL;
    s->node = node;
    s->fps = options->fps;
    s->cursor_metadata = options->cursor_metadata;
    s->want_dmabuf = options->want_dmabuf;
    pw_init(NULL, NULL);
    s->loop = pw_loop_new(NULL);
    if (!s->loop) capture_die("pipewire-unavailable", EXIT_DISPLAY);
    pw_loop_enter(s->loop);
    s->context = pw_context_new(s->loop, NULL, 0);
    // The context takes the descriptor over.
    s->core = s->context ? pw_context_connect_fd(s->context, fcntl(fd, F_DUPFD_CLOEXEC, 3), NULL, 0) : NULL;
    if (!s->core) capture_die("pipewire-unavailable", EXIT_DISPLAY);
    pw_core_add_listener(s->core, &s->core_listener, &core_events, s);
    s->registry = pw_core_get_registry(s->core, PW_VERSION_REGISTRY, 0);
    pw_registry_add_listener(s->registry, &s->registry_listener, &registry_events, s);
    s->stream = pw_stream_new(s->core, "stream-capture",
                              pw_properties_new(PW_KEY_MEDIA_TYPE, "Video", PW_KEY_MEDIA_CATEGORY, "Capture",
                                                PW_KEY_MEDIA_ROLE, "Screen", "node.dont-reconnect", "true",
                                                NULL));
    if (!s->stream) capture_die("pipewire-unavailable", EXIT_DISPLAY);
    pw_stream_add_listener(s->stream, &s->stream_listener, &stream_events, s);
    uint8_t storage[8192];
    struct spa_pod_builder b = SPA_POD_BUILDER_INIT(storage, sizeof storage);
    const struct spa_pod *params[FORMAT_OFFERS];
    const uint32_t n = offer_formats(s, &b, params);
    if (pw_stream_connect(s->stream, PW_DIRECTION_INPUT, node,
                          PW_STREAM_FLAG_AUTOCONNECT, params, n) < 0)
        capture_die("pipewire-unavailable", EXIT_DISPLAY);
    s->source = (struct source){.name = "pipewire",
                                .dmabuf = options->want_dmabuf,
                                .fd = pipewire_fd,
                                .deadline = pipewire_deadline,
                                .pump = pipewire_pump,
                                .grab = pipewire_grab,
                                .cursor = pipewire_cursor,
                                .use_dmabuf = pipewire_use_dmabuf,
                                .close = pipewire_close};
    return &s->source;
}

#else

struct source *pipewire_open(const char *selector, const struct source_options *options) {
    (void)selector;
    (void)options;
    capture_die("source-unsupported", EXIT_DISPLAY);
}

#endif
