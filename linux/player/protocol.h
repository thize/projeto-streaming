// Wire formats shared with desktop/src/player.rs, the Mac player and the Windows player.
// Everything here is pure, so --self-test can check it without a window.
#ifndef STREAM_PLAYER_PROTOCOL_H
#define STREAM_PLAYER_PROTOCOL_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>

// In place of a frame size on stdin.
#define SIZE_LINK_LOST 0x80000001u
#define SIZE_CAPTURE_LOST 0x80000002u
#define SIZE_HOST_CURSOR 0x80000003u
#define MAX_FRAME_SIZE 8388608u
#define MAX_CURSOR_SIZE 300000u

enum { CODEC_H264 = 1, CODEC_HEVC = 2, CODEC_AV1 = 3 };

// Byte 4 of the 24-byte records written to stdout.
enum { REC_PAD = 7, REC_POINTER = 10, REC_KEY = 16, REC_WHEEL = 17, REC_KEYFRAME = 22 };
enum { KEY_UP = 0, KEY_DOWN = 1, KEY_RELEASE_ALL = 2, KEY_PULSE = 3 };

static inline void put_be16(uint8_t *p, uint16_t v) {
    p[0] = (uint8_t)(v >> 8);
    p[1] = (uint8_t)v;
}
static inline void put_be32(uint8_t *p, uint32_t v) {
    put_be16(p, (uint16_t)(v >> 16));
    put_be16(p + 2, (uint16_t)v);
}
static inline uint32_t get_be32(const uint8_t *p) {
    return (uint32_t)p[0] << 24 | (uint32_t)p[1] << 16 | (uint32_t)p[2] << 8 | p[3];
}
static inline uint32_t get_le32(const uint8_t *p) {
    return (uint32_t)p[3] << 24 | (uint32_t)p[2] << 16 | (uint32_t)p[1] << 8 | p[0];
}
static inline uint16_t get_le16(const uint8_t *p) {
    return (uint16_t)(p[0] | p[1] << 8);
}

struct pointer_state {
    uint32_t seq, x, y;
    uint8_t keys, buttons; // buttons: left 1, right 2, middle 4, X1 8, X2 16
    bool focus, absolute, muted, desktop;
    uint32_t edges; // count of button changes, as engine/src/control.rs numbers them
};

static inline void pack_pointer(uint8_t p[24], const struct pointer_state *s) {
    memset(p, 0, 24);
    put_be32(p, s->seq);
    p[4] = REC_POINTER;
    p[5] = s->keys;
    put_be32(p + 6, s->x);
    put_be32(p + 10, s->y);
    p[14] = s->focus;
    p[15] = s->buttons & 3;
    p[16] = s->absolute;
    p[17] = s->muted;
    if (s->desktop)
        p[18] = s->buttons & 28;
    p[19] = 1;
    put_be32(p + 20, s->edges);
}

static inline void pack_key(uint8_t p[24], uint8_t action, uint8_t scan) {
    memset(p, 0, 24);
    p[4] = REC_KEY;
    p[5] = action;
    p[6] = scan;
}

static inline void pack_wheel(uint8_t p[24], int16_t vertical, int16_t horizontal) {
    memset(p, 0, 24);
    p[4] = REC_WHEEL;
    put_be16(p + 5, (uint16_t)vertical);
    put_be16(p + 7, (uint16_t)horizontal);
}

// A controller: attached, XInput buttons, triggers and the four axes, big endian.
#define PAD_STATE 13
static inline void pack_pad(uint8_t p[24], uint32_t seq, uint8_t slot, const uint8_t state[PAD_STATE]) {
    memset(p, 0, 24);
    put_be32(p, seq);
    p[4] = REC_PAD;
    p[5] = slot;
    memcpy(p + 6, state, PAD_STATE);
}

struct net_stats {
    bool valid;
    uint32_t rtt_us, kbps, delivered, lost, recovered, nacks, late, target_kbps, max_kbps;
};

static inline bool parse_stats(const uint8_t *b, size_t len, struct net_stats *out) {
    if (len != 36)
        return false;
    uint32_t *fields[9] = {&out->rtt_us, &out->kbps,  &out->delivered,   &out->lost,    &out->recovered,
                           &out->nacks,  &out->late,  &out->target_kbps, &out->max_kbps};
    for (int i = 0; i < 9; i++)
        *fields[i] = get_be32(b + 4 * i);
    out->valid = true;
    return true;
}

// Vibration: slot, large, small. Accepts the three bytes alone or the whole type 8 datagram.
static inline bool parse_rumble(const uint8_t *b, size_t len, uint8_t out[3]) {
    if (len == 8 && b[4] == 8)
        b += 5;
    else if (len != 3)
        return false;
    memcpy(out, b, 3);
    return out[0] < 4;
}

// The messages of the other computer's pointer, as windows/host_cursor.h reads them.
struct cursor_message {
    uint8_t tag;
    uint64_t hash;
    uint16_t width, height, hot_x, hot_y, src_w, src_h;
    const uint8_t *rgba;
    bool held; // a program there took the pointer
    uint16_t x, y; // where it took it or gave it back
};

static inline bool parse_cursor(const uint8_t *d, size_t size, struct cursor_message *m) {
    memset(m, 0, sizeof(*m));
    if (!d || size < 1)
        return false;
    m->tag = d[0];
    if (m->tag == 1 || m->tag == 2)
        return size == 1;
    if (m->tag == 5) {
        if (size != 6 || d[1] > 1)
            return false;
        m->held = d[1] == 1;
        m->x = get_le16(d + 2);
        m->y = get_le16(d + 4);
        return true;
    }
    if (m->tag > 5) // tag 6 has the traits of the host, and more come from a newer one
        return true;
    if (m->tag != 3 && m->tag != 4)
        return false;
    if (m->tag == 3 ? size != 9 : size < 21)
        return false;
    for (int i = 0; i < 8; i++)
        m->hash |= (uint64_t)d[1 + i] << (i * 8);
    if (m->tag == 3)
        return true;
    m->width = get_le16(d + 9);
    m->height = get_le16(d + 11);
    m->hot_x = get_le16(d + 13);
    m->hot_y = get_le16(d + 15);
    m->src_w = get_le16(d + 17);
    m->src_h = get_le16(d + 19);
    if (!m->width || m->width > 256 || !m->height || m->height > 256)
        return false;
    if (m->hot_x >= m->width || m->hot_y >= m->height)
        return false;
    if (size != 21 + (size_t)m->width * m->height * 4)
        return false;
    m->rgba = d + 21;
    return true;
}

// Same rule as detect_keyframe in desktop/src/net.rs.
static inline bool is_keyframe_unit(int codec, const uint8_t *data, size_t size) {
    if (codec == CODEC_H264 || codec == CODEC_HEVC) {
        for (size_t i = 0; i + 3 < size; i++) {
            if (data[i] || data[i + 1] || data[i + 2] != 1)
                continue;
            uint8_t nal = data[i + 3];
            if (codec == CODEC_H264) {
                if ((nal & 0x1f) == 5 || (nal & 0x1f) == 7)
                    return true;
            } else {
                int type = (nal >> 1) & 0x3f;
                if ((type >= 19 && type <= 21) || type == 32)
                    return true;
            }
            i += 3;
        }
    } else if (codec == CODEC_AV1) {
        size_t i = 0;
        while (i < size) {
            uint8_t header = data[i++];
            if (header & 0x04)
                i++;
            if (((header >> 3) & 0x0f) == 1) // sequence header
                return true;
            if (!(header & 0x02))
                break;
            size_t length = 0;
            bool complete = false;
            for (int shift = 0; i < size && shift <= 28; shift += 7) {
                uint8_t byte = data[i++];
                length |= (size_t)(byte & 0x7f) << shift;
                if (!(byte & 0x80)) {
                    complete = true;
                    break;
                }
            }
            if (!complete || length > size)
                break;
            i += length;
        }
    }
    return false;
}

#endif
