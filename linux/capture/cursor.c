// Pointer messages in the format of the Windows host, and the pointer drawn into the picture.
#include "protocol.h"

static uint64_t fnv1a64(const void *data, size_t length, uint64_t hash) {
    const uint8_t *p = data;
    for (size_t i = 0; i < length; ++i) {
        hash ^= p[i];
        hash *= 1099511628211ULL;
    }
    return hash;
}

static void put16(uint8_t *out, uint16_t v) {
    out[0] = (uint8_t)v;
    out[1] = (uint8_t)(v >> 8);
}

static void put64(uint8_t *out, uint64_t v) {
    for (int i = 0; i < 8; ++i) out[i] = (uint8_t)(v >> (i * 8));
}

static bool cached(const struct cursor_emitter *e, uint64_t hash) {
    for (size_t i = 0; i < e->count; ++i)
        if (e->cache[i] == hash) return true;
    return false;
}

static void emit_byte(uint8_t kind, cursor_write write, void *context) {
    write(context, &kind, 1);
}

static void emit_use(uint64_t hash, cursor_write write, void *context) {
    uint8_t message[9] = {3};
    put64(message + 1, hash);
    write(context, message, sizeof message);
}

void cursor_emit_active(cursor_write write, void *context) {
    emit_byte(1, write, context);
}

void cursor_emit(struct cursor_emitter *e, const struct cursor *c, int source_width, int source_height,
                 cursor_write write, void *context) {
    if (!c->visible) {
        if (!e->valid || e->visible) {
            emit_byte(2, write, context);
            e->valid = true;
            e->visible = false;
        }
        return;
    }
    const bool same = e->serial == c->serial && e->source_width == source_width &&
                      e->source_height == source_height;
    if (same) {
        if (e->valid && !e->visible && e->hash && cached(e, e->hash)) {
            emit_use(e->hash, write, context);
            e->visible = true;
        }
        return;
    }
    if (!c->rgba || c->width <= 0 || c->height <= 0 || c->width > CURSOR_MAX_SIDE ||
        c->height > CURSOR_MAX_SIDE)
        return;
    e->serial = c->serial;
    e->source_width = source_width;
    e->source_height = source_height;

    uint8_t head[21] = {4};
    put16(head + 9, (uint16_t)c->width);
    put16(head + 11, (uint16_t)c->height);
    put16(head + 13, (uint16_t)(c->hot_x < 0 ? 0 : c->hot_x >= c->width ? c->width - 1 : c->hot_x));
    put16(head + 15, (uint16_t)(c->hot_y < 0 ? 0 : c->hot_y >= c->height ? c->height - 1 : c->hot_y));
    put16(head + 17, (uint16_t)(source_width > 65535 ? 65535 : source_width));
    put16(head + 19, (uint16_t)(source_height > 65535 ? 65535 : source_height));
    const size_t pixels = (size_t)c->width * (size_t)c->height * 4;
    uint64_t hash = fnv1a64(head + 9, 12, 14695981039346656037ULL);
    hash = fnv1a64(c->rgba, pixels, hash);
    if (e->valid && e->visible && e->hash == hash) return;
    if (cached(e, hash)) {
        emit_use(hash, write, context);
    } else {
        uint8_t *message = malloc(sizeof head + pixels);
        if (!message) return;
        put64(head + 1, hash);
        memcpy(message, head, sizeof head);
        memcpy(message + sizeof head, c->rgba, pixels);
        write(context, message, (uint32_t)(sizeof head + pixels));
        free(message);
        e->cache[e->next] = hash;
        e->next = (e->next + 1) % 16;
        if (e->count < 16) ++e->count;
    }
    e->valid = true;
    e->visible = true;
    e->hash = hash;
}

void cursor_blend(const struct cursor *c, struct frame *f) {
    if (!c->visible || !c->rgba || f->dmabuf) return;
    const bool bgr = f->format == PIX_BGRX || f->format == PIX_BGRA;
    for (int row = 0; row < c->height; ++row) {
        const int y = c->y + row;
        if (y < 0 || y >= f->height) continue;
        for (int column = 0; column < c->width; ++column) {
            const int x = c->x + column;
            if (x < 0 || x >= f->width) continue;
            const uint8_t *s = c->rgba + ((size_t)row * (size_t)c->width + (size_t)column) * 4;
            uint8_t *d = f->data + (size_t)y * (size_t)f->stride + (size_t)x * 4;
            const unsigned a = s[3];
            for (int k = 0; k < 3; ++k) {
                const int target = bgr ? 2 - k : k;
                d[target] = (uint8_t)((s[k] * a + d[target] * (255 - a) + 127) / 255);
            }
        }
    }
}

void cursor_unpremultiply(uint8_t *rgba, size_t pixels) {
    for (size_t i = 0; i < pixels; ++i, rgba += 4) {
        const unsigned a = rgba[3];
        if (a == 0 || a == 255) continue;
        for (int k = 0; k < 3; ++k) {
            const unsigned v = (rgba[k] * 255u + a / 2) / a;
            rgba[k] = (uint8_t)(v > 255 ? 255 : v);
        }
    }
}
