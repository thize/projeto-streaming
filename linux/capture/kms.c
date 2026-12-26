// Scanout of the active CRTC through DRM. Needs CAP_SYS_ADMIN to get the buffer handles.
#include "protocol.h"

#ifndef WITHOUT_KMS

#include <errno.h>
#include <fcntl.h>
#include <linux/dma-buf.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <unistd.h>
#include <drm_fourcc.h>
#include <xf86drm.h>
#include <xf86drmMode.h>

#define CARDS 8

// Four properties of a plane that are read all the time. Their numbers are looked up once.
struct plane_values {
    const char *names[4];
    uint32_t known[4], plane;
    int64_t values[4]; // 0 when the driver has no such property
};

struct kms {
    struct source source;
    int card;
    uint32_t crtc, plane;
    uint64_t unmarked;         // layout of a buffer the driver says nothing about
    bool automatic;
    int prime[4];
    double period, next;
    struct cursor cursor;
    uint8_t *cursor_rgba;
    uint32_t cursor_fb;
    double cursor_read_at;
    struct plane_values shown, pointer;
};

static bool active_crtc(int card, uint32_t *crtc) {
    drmModeRes *r = drmModeGetResources(card);
    if (!r) return false;
    bool found = false;
    for (int i = 0; i < r->count_crtcs && !found; ++i) {
        drmModeCrtc *c = drmModeGetCrtc(card, r->crtcs[i]);
        if (c && c->mode_valid && c->buffer_id && (!*crtc || *crtc == c->crtc_id)) {
            *crtc = c->crtc_id;
            found = true;
        }
        drmModeFreeCrtc(c);
    }
    drmModeFreeResources(r);
    return found;
}

static uint64_t property(int card, uint32_t object, const char *name, uint64_t fallback) {
    drmModeObjectProperties *p = drmModeObjectGetProperties(card, object, DRM_MODE_OBJECT_PLANE);
    for (uint32_t i = 0; p && i < p->count_props; ++i) {
        drmModePropertyRes *info = drmModeGetProperty(card, p->props[i]);
        if (info && !strcmp(info->name, name)) fallback = p->prop_values[i];
        drmModeFreeProperty(info);
    }
    drmModeFreeObjectProperties(p);
    return fallback;
}

static void read_plane(int card, uint32_t plane, struct plane_values *v) {
    const bool lookup = v->plane != plane;
    if (lookup) memset(v->known, 0, sizeof v->known);
    memset(v->values, 0, sizeof v->values);
    drmModeObjectProperties *p = drmModeObjectGetProperties(card, plane, DRM_MODE_OBJECT_PLANE);
    for (uint32_t i = 0; p && i < p->count_props; ++i) {
        if (lookup) {
            drmModePropertyRes *info = drmModeGetProperty(card, p->props[i]);
            for (int k = 0; info && k < 4; ++k)
                if (!strcmp(info->name, v->names[k])) v->known[k] = p->props[i];
            drmModeFreeProperty(info);
        }
        for (int k = 0; k < 4; ++k)
            if (p->props[i] == v->known[k]) v->values[k] = (int64_t)p->prop_values[i];
    }
    if (p) v->plane = plane;
    drmModeFreeObjectProperties(p);
}

static uint32_t shown_plane(int card, uint32_t crtc, uint64_t type) {
    drmModePlaneRes *planes = drmModeGetPlaneResources(card);
    uint32_t found = 0;
    for (uint32_t i = 0; planes && i < planes->count_planes && !found; ++i) {
        drmModePlane *p = drmModeGetPlane(card, planes->planes[i]);
        if (p && p->crtc_id == crtc && p->fb_id &&
            property(card, p->plane_id, "type", DRM_PLANE_TYPE_OVERLAY) == type)
            found = p->plane_id;
        drmModeFreePlane(p);
    }
    drmModeFreePlaneResources(planes);
    return found;
}

// GEM handles of one framebuffer may repeat between planes and are closed once.
static void close_handles(int card, const drmModeFB2 *fb) {
    for (int i = 0; i < 4; ++i) {
        bool seen = !fb->handles[i];
        for (int j = 0; j < i; ++j) seen |= fb->handles[j] == fb->handles[i];
        if (!seen) drmCloseBufferHandle(card, fb->handles[i]);
    }
}

static void close_prime(struct kms *s) {
    for (int i = 0; i < 4; ++i) {
        if (s->prime[i] >= 0) close(s->prime[i]);
        s->prime[i] = -1;
    }
}

// Without the flag the driver does not tell the layout. Old Intel, AMD and NVIDIA drivers may tile such
// a buffer in a way only the GPU knows; the others have no tiling at all.
static uint64_t unmarked_layout(int card) {
    static const char *const tiling[] = {"i915", "xe", "amdgpu", "radeon", "nouveau"};
    uint64_t layout = DRM_FORMAT_MOD_LINEAR;
    drmVersion *driver = drmGetVersion(card);
    for (size_t i = 0; i < sizeof tiling / sizeof *tiling; ++i)
        if (!driver || !driver->name || !strcmp(driver->name, tiling[i])) layout = DRM_FORMAT_MOD_INVALID;
    drmFreeVersion(driver);
    return layout;
}

// Copies the pointer out of its own plane. Only a linear 32-bit buffer can be read directly.
static bool read_pointer(struct kms *s, uint32_t id) {
    drmModeFB2 *fb = drmModeGetFB2(s->card, id);
    if (!fb) return false;
    const bool linear = !(fb->flags & DRM_MODE_FB_MODIFIERS) || fb->modifier == DRM_FORMAT_MOD_LINEAR;
    const int width = (int)fb->width, height = (int)fb->height;
    const size_t pitch = fb->pitches[0], length = fb->offsets[0] + pitch * (size_t)height;
    int file = -1;
    bool ok = linear && fb->pixel_format == DRM_FORMAT_ARGB8888 && width > 0 && height > 0 &&
              width <= CURSOR_MAX_SIDE && height <= CURSOR_MAX_SIDE && pitch >= (size_t)width * 4 &&
              fb->handles[0] && drmPrimeHandleToFD(s->card, fb->handles[0], DRM_CLOEXEC, &file) == 0;
    const uint8_t *map = ok ? mmap(NULL, length, PROT_READ, MAP_SHARED, file, 0) : MAP_FAILED;
    ok = map != MAP_FAILED;
    if (ok) {
        struct dma_buf_sync sync = {.flags = DMA_BUF_SYNC_START | DMA_BUF_SYNC_READ};
        ioctl(file, DMA_BUF_IOCTL_SYNC, &sync);
        for (int y = 0; y < height; ++y) {
            uint8_t *out = s->cursor_rgba + (size_t)y * (size_t)width * 4;
            memcpy(out, map + fb->offsets[0] + (size_t)y * pitch, (size_t)width * 4);
            for (int x = 0; x < width; ++x, out += 4) {
                const uint8_t blue = out[0];
                out[0] = out[2];
                out[2] = blue;
            }
        }
        sync.flags = DMA_BUF_SYNC_END | DMA_BUF_SYNC_READ;
        ioctl(file, DMA_BUF_IOCTL_SYNC, &sync);
        munmap((void *)(uintptr_t)map, length);
        cursor_unpremultiply(s->cursor_rgba, (size_t)width * (size_t)height);
        s->cursor.width = width;
        s->cursor.height = height;
        s->cursor.rgba = s->cursor_rgba;
        ++s->cursor.serial;
    }
    if (file >= 0) close(file);
    close_handles(s->card, fb);
    drmModeFreeFB2(fb);
    return ok;
}

// The buffer may be redrawn under the same number, so a pointer that stays is read again now and then.
static bool update_pointer(struct kms *s, double now) {
    const uint32_t plane = shown_plane(s->card, s->crtc, DRM_PLANE_TYPE_CURSOR);
    drmModePlane *p = plane ? drmModeGetPlane(s->card, plane) : NULL;
    const uint32_t id = p ? p->fb_id : 0;
    drmModeFreePlane(p);
    const bool was = s->cursor.visible;
    if (id) {
        read_plane(s->card, plane, &s->pointer);
        s->cursor.x = (int)s->pointer.values[0];
        s->cursor.y = (int)s->pointer.values[1];
        s->cursor.hot_x = (int)s->pointer.values[2];
        s->cursor.hot_y = (int)s->pointer.values[3];
    }
    if (id && (id != s->cursor_fb || now - s->cursor_read_at >= 0.25)) {
        s->cursor_read_at = now;
        s->cursor_fb = id;
        s->cursor.visible = read_pointer(s, id);
        return s->cursor.visible || was;
    }
    if (!id) {
        s->cursor_fb = 0;
        s->cursor.visible = false;
    }
    return s->cursor.visible != was;
}

static int kms_fd(struct source *source) {
    (void)source;
    return -1;
}

static double kms_deadline(struct source *source) { return ((struct kms *)source)->next; }

// There is no damage report, and a compositor may draw in the same buffer: every period counts.
static int kms_pump(struct source *source, double now, unsigned *presented) {
    struct kms *s = (struct kms *)source;
    *presented = 0;
    if (now < s->next) return 0;
    s->next += s->period;
    if (s->next <= now) s->next = now + s->period;
    *presented = 1;
    return s->cursor_rgba && update_pointer(s, now) ? SOURCE_FRAME | SOURCE_CURSOR : SOURCE_FRAME;
}

// Old X11 setups keep every monitor in one buffer and each one shows a part of it.
static void crop_to_monitor(struct kms *s, struct frame *f) {
    read_plane(s->card, s->plane, &s->shown);
    const int64_t *part = s->shown.values; // 16.16 fixed point
    const int64_t x = part[0] >> 16, y = part[1] >> 16, width = part[2] >> 16, height = part[3] >> 16;
    if (width <= 0 || height <= 0 || x < 0 || y < 0 || x + width > f->width || y + height > f->height) return;
    if (x || y) {
        // Inside a tiled buffer the start of the part is not a byte offset.
        if (f->modifier != DRM_FORMAT_MOD_LINEAR) capture_die("kms-shared-buffer", EXIT_KMS);
        f->offset[0] += (uint32_t)y * f->pitch[0] + (uint32_t)x * 4;
    }
    f->width = (int)width;
    f->height = (int)height;
}

static bool kms_grab(struct source *source, struct frame *f) {
    struct kms *s = (struct kms *)source;
    drmModePlane *p = drmModeGetPlane(s->card, s->plane);
    if (!p || !p->fb_id) {
        // A mode change may move the picture to another plane or CRTC.
        drmModeFreePlane(p);
        if (s->automatic) s->crtc = 0;
        if (active_crtc(s->card, &s->crtc)) s->plane = shown_plane(s->card, s->crtc, DRM_PLANE_TYPE_PRIMARY);
        return false;
    }
    drmModeFB2 *fb = drmModeGetFB2(s->card, p->fb_id);
    drmModeFreePlane(p);
    if (!fb) return false;
    if (!fb->handles[0]) capture_die("kms-permission", EXIT_KMS);
    enum pixel_format format;
    switch (fb->pixel_format) {
    case DRM_FORMAT_XRGB8888: format = PIX_BGRX; break;
    case DRM_FORMAT_ARGB8888: format = PIX_BGRA; break;
    case DRM_FORMAT_XBGR8888: format = PIX_RGBX; break;
    case DRM_FORMAT_ABGR8888: format = PIX_RGBA; break;
    default: capture_die("kms-format", EXIT_KMS);
    }
    close_prime(s);
    *f = (struct frame){.width = (int)fb->width,
                        .height = (int)fb->height,
                        .format = format,
                        .dmabuf = true,
                        .fourcc = fb->pixel_format,
                        .modifier = (fb->flags & DRM_MODE_FB_MODIFIERS) ? fb->modifier : s->unmarked};
    bool ok = true;
    for (int i = 0; i < 4 && fb->handles[i] && ok; ++i) {
        ok = drmPrimeHandleToFD(s->card, fb->handles[i], DRM_CLOEXEC, &s->prime[i]) == 0;
        f->fd[i] = s->prime[i];
        f->offset[i] = fb->offsets[i];
        f->pitch[i] = fb->pitches[i];
        f->planes = i + 1;
    }
    close_handles(s->card, fb);
    drmModeFreeFB2(fb);
    if (ok) crop_to_monitor(s, f);
    return ok;
}

// Real hardware does not tell the hot spot: the corner of the image stands for it.
static bool kms_cursor(struct source *source, struct cursor *c) {
    struct kms *s = (struct kms *)source;
    if (!s->cursor.serial) return false;
    *c = s->cursor;
    return true;
}

static void kms_close(struct source *source) {
    struct kms *s = (struct kms *)source;
    close_prime(s);
    close(s->card);
    free(s->cursor_rgba);
    free(s);
}

static int open_card(int number) {
    char path[32];
    snprintf(path, sizeof path, "/dev/dri/card%d", number);
    const int card = open(path, O_RDWR | O_CLOEXEC);
    if (card < 0) return card;
    drmSetClientCap(card, DRM_CLIENT_CAP_UNIVERSAL_PLANES, 1);
    drmSetClientCap(card, DRM_CLIENT_CAP_ATOMIC, 1); // shows where the pointer is
#ifdef DRM_CLIENT_CAP_CURSOR_PLANE_HOTSPOT
    drmSetClientCap(card, DRM_CLIENT_CAP_CURSOR_PLANE_HOTSPOT, 1);
#endif
    return card;
}

// The first card that shows something. A computer with one card may not call it zero.
static int find_card(uint32_t crtc) {
    int refused = 0;
    for (int n = 0; n < CARDS; ++n) {
        uint32_t shown = crtc;
        const int card = open_card(n);
        if (card < 0) {
            if (errno != ENOENT) refused = errno;
            continue;
        }
        if (active_crtc(card, &shown)) return card;
        close(card);
    }
    errno = refused;
    return -1;
}

bool kms_usable(void) {
    bool usable = false;
    for (int n = 0; n < CARDS && !usable; ++n) {
        const int card = open_card(n);
        if (card < 0) continue;
        uint32_t crtc = 0;
        if (active_crtc(card, &crtc)) {
            drmModePlane *p = drmModeGetPlane(card, shown_plane(card, crtc, DRM_PLANE_TYPE_PRIMARY));
            drmModeFB2 *fb = p ? drmModeGetFB2(card, p->fb_id) : NULL;
            if (fb) {
                usable = fb->handles[0] != 0;
                close_handles(card, fb);
                drmModeFreeFB2(fb);
            }
            drmModeFreePlane(p);
        }
        close(card);
    }
    return usable;
}

struct source *kms_open(const char *selector, const struct source_options *options) {
    char card[8], crtc[16], tail;
    if (sscanf(selector, "card=%7[a-z0-9]:crtc=%15[a-z0-9]%c", card, crtc, &tail) != 2)
        capture_die("selector", EXIT_USAGE);
    char *end;
    const long number = strtol(card, &end, 10);
    const bool any = !strcmp(card, "auto");
    if (!any && (*end || number < 0)) capture_die("selector", EXIT_USAGE);
    struct kms *s = calloc(1, sizeof *s);
    if (!s) return NULL;
    for (int i = 0; i < 4; ++i) s->prime[i] = -1;
    s->shown = (struct plane_values){.names = {"SRC_X", "SRC_Y", "SRC_W", "SRC_H"}};
    // Only virtual machine drivers tell the hot spot.
    s->pointer = (struct plane_values){.names = {"CRTC_X", "CRTC_Y", "HOTSPOT_X", "HOTSPOT_Y"}};
    s->automatic = !strcmp(crtc, "auto");
    if (!s->automatic) s->crtc = (uint32_t)strtoul(crtc, NULL, 10);
    s->card = any ? find_card(s->crtc) : open_card((int)number);
    if (s->card < 0)
        capture_die(errno == EACCES || errno == EPERM ? "kms-permission" : "kms-unavailable", EXIT_KMS);
    if (!active_crtc(s->card, &s->crtc) || !(s->plane = shown_plane(s->card, s->crtc, DRM_PLANE_TYPE_PRIMARY)))
        capture_die("kms-unavailable", EXIT_KMS);
    s->unmarked = unmarked_layout(s->card);
    drmModeCrtc *mode = drmModeGetCrtc(s->card, s->crtc);
    double hz = 0;
    if (mode && mode->mode.htotal && mode->mode.vtotal)
        hz = mode->mode.clock * 1000.0 / ((double)mode->mode.htotal * mode->mode.vtotal);
    drmModeFreeCrtc(mode);
    if (options->cursor_metadata) s->cursor_rgba = malloc(CURSOR_MAX_SIDE * CURSOR_MAX_SIDE * 4);
    s->period = 1.0 / options->fps;
    s->next = now_seconds();
    s->source = (struct source){.name = "kms",
                                .dmabuf = true,
                                .hz = hz,
                                .fd = kms_fd,
                                .deadline = kms_deadline,
                                .pump = kms_pump,
                                .grab = kms_grab,
                                .cursor = kms_cursor,
                                .close = kms_close};
    return &s->source;
}

#else

bool kms_usable(void) { return false; }
struct source *kms_open(const char *selector, const struct source_options *options) {
    (void)selector;
    (void)options;
    capture_die("source-unsupported", EXIT_KMS);
}

#endif
