// X11 screen, monitor or window through XShm, XDamage, XFixes, XRandR and XComposite.
#include "protocol.h"

#ifndef WITHOUT_X11

#include <sys/ipc.h>
#include <sys/shm.h>
#include <X11/Xlib.h>
#include <X11/Xutil.h>
#include <X11/extensions/XShm.h>
#include <X11/extensions/Xcomposite.h>
#include <X11/extensions/Xdamage.h>
#include <X11/extensions/Xfixes.h>
#include <X11/extensions/Xrandr.h>

struct x11 {
    struct source source;
    Display *display;
    Window root, window;       // window is None when the screen is captured
    Pixmap pixmap;
    Visual *visual;
    int depth;
    XImage *image;
    XShmSegmentInfo shm;
    Damage damage;
    int damage_event, fixes_event, randr_event;
    // Wanted region (fixed selector or followed monitor) and the part inside the screen.
    bool region;
    Atom monitor;
    int wanted_x, wanted_y, wanted_w, wanted_h;
    int x, y, width, height;
    int screen_w, screen_h;
    bool mapped, resized, remapped;
    double period, next_poll;
    // Pointer
    uint8_t cursor_rgba[CURSOR_MAX_SIDE * CURSOR_MAX_SIDE * 4];
    struct cursor cursor;
    int pointer_x, pointer_y;
    bool pointer_shown, shape_dirty;
};

static volatile int x_errors;

static int on_error(Display *display, XErrorEvent *event) {
    (void)display;
    (void)event;
    ++x_errors;
    return 0;
}

static int on_io_error(Display *display) {
    (void)display;
    capture_lost("display-lost");
}

// Only a display of this machine: the pictures never cross the network.
bool x11_local_display(const char *selector) {
    return selector && selector[0] == ':' && selector[1] >= '0' && selector[1] <= '9';
}

bool x11_usable(void) {
    const char *name = getenv("DISPLAY");
    if (!x11_local_display(name)) return false;
    Display *d = XOpenDisplay(name);
    if (!d) return false;
    const bool ok = XShmQueryExtension(d);
    XCloseDisplay(d);
    return ok;
}

static double mode_hz(const XRRScreenResources *r, RRMode mode) {
    for (int i = 0; i < r->nmode; ++i) {
        const XRRModeInfo *m = &r->modes[i];
        if (m->id == mode && m->hTotal && m->vTotal)
            return (double)m->dotClock / ((double)m->hTotal * (double)m->vTotal);
    }
    return 0;
}

static double monitor_hz(Display *d, XRRScreenResources *r, const XRRMonitorInfo *m) {
    double hz = 0;
    for (int i = 0; r && i < m->noutput && hz <= 0; ++i) {
        XRROutputInfo *o = XRRGetOutputInfo(d, r, m->outputs[i]);
        if (!o) continue;
        if (o->crtc) {
            XRRCrtcInfo *c = XRRGetCrtcInfo(d, r, o->crtc);
            if (c) {
                hz = mode_hz(r, c->mode);
                XRRFreeCrtcInfo(c);
            }
        }
        XRRFreeOutputInfo(o);
    }
    return hz;
}

static void json_string(FILE *out, const char *text) {
    fputc('"', out);
    for (; *text; ++text) {
        const unsigned char c = (unsigned char)*text;
        if (c == '"' || c == '\\') fprintf(out, "\\%c", c);
        else if (c < 0x20) fprintf(out, "\\u%04x", c);
        else fputc(c, out);
    }
    fputc('"', out);
}

int x11_monitors(const char *display, FILE *out) {
    if (!x11_local_display(display)) capture_die("display-remote", EXIT_DISPLAY);
    Display *d = XOpenDisplay(display);
    if (!d) capture_die("display-unavailable", EXIT_DISPLAY);
    XSetErrorHandler(on_error);
    const Window root = DefaultRootWindow(d);
    int count = 0;
    XRRMonitorInfo *monitors = XRRGetMonitors(d, root, True, &count);
    XRRScreenResources *resources = XRRGetScreenResourcesCurrent(d, root);
    fputc('[', out);
    for (int i = 0; monitors && i < count; ++i) {
        const XRRMonitorInfo *m = &monitors[i];
        char *name = m->name ? XGetAtomName(d, m->name) : NULL;
        fprintf(out, "%s{\"name\":", i ? "," : "");
        json_string(out, name ? name : "screen");
        fprintf(out, ",\"x\":%d,\"y\":%d,\"width\":%d,\"height\":%d,\"hz\":%.0f,\"primary\":%s}", m->x,
                m->y, m->width, m->height, monitor_hz(d, resources, m), m->primary ? "true" : "false");
        if (name) XFree(name);
    }
    fputs("]\n", out);
    if (resources) XRRFreeScreenResources(resources);
    if (monitors) XRRFreeMonitors(monitors);
    XCloseDisplay(d);
    return 0;
}

static void free_image(struct x11 *s) {
    if (!s->image) return;
    XShmDetach(s->display, &s->shm);
    XSync(s->display, False);
    XDestroyImage(s->image);
    shmdt(s->shm.shmaddr);
    s->image = NULL;
}

static bool create_image(struct x11 *s, int width, int height) {
    if (s->image && s->image->width == width && s->image->height == height) return true;
    free_image(s);
    s->image = XShmCreateImage(s->display, s->visual, (unsigned)s->depth, ZPixmap, NULL, &s->shm,
                               (unsigned)width, (unsigned)height);
    if (!s->image) return false;
    if (s->image->bits_per_pixel != 32) capture_die("display-format", EXIT_DISPLAY);
    s->shm.shmid = shmget(IPC_PRIVATE, (size_t)s->image->bytes_per_line * (size_t)height, IPC_CREAT | 0600);
    if (s->shm.shmid < 0) capture_die("shared-memory", EXIT_DISPLAY);
    s->shm.shmaddr = s->image->data = shmat(s->shm.shmid, NULL, 0);
    s->shm.readOnly = False;
    const int before = x_errors;
    const bool attached = s->shm.shmaddr != (void *)-1 && XShmAttach(s->display, &s->shm);
    XSync(s->display, False);
    // Removed now so the kernel frees it however the process ends.
    shmctl(s->shm.shmid, IPC_RMID, NULL);
    if (!attached || x_errors != before) capture_die("shared-memory", EXIT_DISPLAY);
    return true;
}

// Reads where the captured area is now and how fast it refreshes.
static void refresh_geometry(struct x11 *s) {
    Window root;
    int x, y;
    unsigned w, h, border, depth;
    if (XGetGeometry(s->display, s->root, &root, &x, &y, &w, &h, &border, &depth)) {
        s->screen_w = (int)w;
        s->screen_h = (int)h;
    }
    int count = 0;
    XRRMonitorInfo *monitors = XRRGetMonitors(s->display, s->root, True, &count);
    XRRScreenResources *resources = XRRGetScreenResourcesCurrent(s->display, s->root);
    double hz = 0;
    for (int i = 0; monitors && i < count; ++i) {
        const XRRMonitorInfo *m = &monitors[i];
        if (s->monitor && m->name == s->monitor) {
            s->wanted_x = m->x;
            s->wanted_y = m->y;
            s->wanted_w = m->width;
            s->wanted_h = m->height;
        }
        const double rate = monitor_hz(s->display, resources, m);
        const bool ours = s->monitor ? m->name == s->monitor : rate > hz;
        if (ours) hz = rate;
    }
    if (resources) XRRFreeScreenResources(resources);
    if (monitors) XRRFreeMonitors(monitors);
    s->source.hz = hz;

    if (s->window) {
        XWindowAttributes a;
        if (!XGetWindowAttributes(s->display, s->window, &a)) capture_lost("window-closed");
        int wx = 0, wy = 0;
        Window child;
        XTranslateCoordinates(s->display, s->window, s->root, 0, 0, &wx, &wy, &child);
        s->x = wx;
        s->y = wy;
        s->mapped = a.map_state == IsViewable;
        const bool resized = a.width != s->width || a.height != s->height;
        s->width = a.width;
        s->height = a.height;
        if (s->mapped && (resized || !s->pixmap)) {
            if (s->pixmap) XFreePixmap(s->display, s->pixmap);
            s->pixmap = XCompositeNameWindowPixmap(s->display, s->window);
        }
    } else if (s->region) {
        s->x = s->wanted_x < s->screen_w ? s->wanted_x : 0;
        s->y = s->wanted_y < s->screen_h ? s->wanted_y : 0;
        s->width = s->wanted_w < s->screen_w - s->x ? s->wanted_w : s->screen_w - s->x;
        s->height = s->wanted_h < s->screen_h - s->y ? s->wanted_h : s->screen_h - s->y;
        s->mapped = true;
    } else {
        s->x = s->y = 0;
        s->width = s->screen_w;
        s->height = s->screen_h;
        s->mapped = true;
    }
}

static bool load_shape(struct x11 *s) {
    XFixesCursorImage *c = XFixesGetCursorImage(s->display);
    if (!c) return false;
    const int width = c->width < CURSOR_MAX_SIDE ? c->width : CURSOR_MAX_SIDE;
    const int height = c->height < CURSOR_MAX_SIDE ? c->height : CURSOR_MAX_SIDE;
    bool opaque = false;
    for (int y = 0; y < height; ++y)
        for (int x = 0; x < width; ++x) {
            // XFixes hands out premultiplied ARGB in longs.
            const uint32_t argb = (uint32_t)c->pixels[(size_t)y * c->width + (size_t)x];
            uint8_t *d = s->cursor_rgba + ((size_t)y * (size_t)width + (size_t)x) * 4;
            d[0] = (uint8_t)(argb >> 16);
            d[1] = (uint8_t)(argb >> 8);
            d[2] = (uint8_t)argb;
            d[3] = (uint8_t)(argb >> 24);
            opaque |= d[3] != 0;
        }
    cursor_unpremultiply(s->cursor_rgba, (size_t)width * (size_t)height);
    s->cursor.width = width;
    s->cursor.height = height;
    s->cursor.hot_x = c->xhot;
    s->cursor.hot_y = c->yhot;
    s->cursor.rgba = s->cursor_rgba;
    ++s->cursor.serial;
    s->pointer_shown = opaque;
    XFree(c);
    return true;
}

// True when the pointer moved, changed or left the captured area.
static bool update_cursor(struct x11 *s) {
    bool changed = false;
    if (s->shape_dirty && load_shape(s)) {
        s->shape_dirty = false;
        changed = true;
    }
    Window root, child;
    int root_x = 0, root_y = 0, win_x, win_y;
    unsigned mask;
    const bool here = XQueryPointer(s->display, s->root, &root, &child, &root_x, &root_y, &win_x, &win_y,
                                    &mask);
    const int px = root_x - s->x, py = root_y - s->y;
    const bool visible = here && s->pointer_shown && s->cursor.serial && px >= 0 && py >= 0 &&
                         px < s->width && py < s->height;
    changed |= visible != s->cursor.visible || (visible && (px != s->pointer_x || py != s->pointer_y));
    s->pointer_x = px;
    s->pointer_y = py;
    s->cursor.visible = visible;
    s->cursor.x = px - s->cursor.hot_x;
    s->cursor.y = py - s->cursor.hot_y;
    return changed;
}

static int x11_fd(struct source *source) {
    return ConnectionNumber(((struct x11 *)source)->display);
}

static double x11_deadline(struct source *source) {
    return ((struct x11 *)source)->next_poll;
}

static int x11_pump(struct source *source, double now, unsigned *presented) {
    struct x11 *s = (struct x11 *)source;
    int flags = 0;
    bool geometry = false;
    *presented = 0;
    // XPending also flushes and reads what the socket holds.
    for (int budget = 256; budget && XPending(s->display); --budget) {
        XEvent e;
        XNextEvent(s->display, &e);
        if (s->damage && e.type == s->damage_event + XDamageNotify) {
            XDamageSubtract(s->display, s->damage, None, None);
            ++*presented;
            flags |= SOURCE_FRAME;
        } else if (e.type == s->fixes_event + XFixesCursorNotify) {
            s->shape_dirty = true;
        } else if (e.type == s->randr_event + RRScreenChangeNotify) {
            XRRUpdateConfiguration(&e);
            geometry = true;
        } else if (e.type == DestroyNotify && s->window && e.xdestroywindow.window == s->window) {
            capture_lost("window-closed");
        } else if (e.type == ConfigureNotify || e.type == MapNotify || e.type == UnmapNotify) {
            geometry = true;
            s->remapped |= e.type == MapNotify;
        }
    }
    if (geometry || s->resized) {
        const int width = s->width, height = s->height;
        const bool mapped = s->mapped;
        // A remapped window gets a new backing pixmap, even when it left and came back between two pumps.
        if (s->window && (!mapped || s->remapped) && s->pixmap) {
            XFreePixmap(s->display, s->pixmap);
            s->pixmap = None;
            flags |= SOURCE_FRAME;
        }
        s->remapped = false;
        refresh_geometry(s);
        s->resized = false;
        if (width != s->width || height != s->height || mapped != s->mapped) flags |= SOURCE_FRAME;
    }
    if (now >= s->next_poll) {
        // Pointer motion has no event here, so it is read once per period.
        s->next_poll += s->period;
        if (s->next_poll <= now) s->next_poll = now + s->period;
        if (!s->damage) {
            ++*presented;
            flags |= SOURCE_FRAME;
        }
        if (update_cursor(s)) flags |= SOURCE_CURSOR;
    } else if (s->shape_dirty && update_cursor(s)) {
        flags |= SOURCE_CURSOR;
    }
    return flags;
}

static bool x11_grab(struct source *source, struct frame *f) {
    struct x11 *s = (struct x11 *)source;
    if (!s->mapped || s->width < 2 || s->height < 2) return false;
    if (!create_image(s, s->width, s->height)) return false;
    const int before = x_errors;
    const Drawable drawable = s->window ? s->pixmap : s->root;
    const bool got = XShmGetImage(s->display, drawable, s->image, s->window ? 0 : s->x,
                                  s->window ? 0 : s->y, AllPlanes);
    if (!got || x_errors != before) {
        // The screen or window changed size under the request: read it again.
        s->resized = true;
        return false;
    }
    // The colour order comes from the window: the request clears the masks of the image of a pixmap.
    *f = (struct frame){.width = s->width,
                        .height = s->height,
                        .format = s->visual->red_mask == 0xff0000 ? PIX_BGRX : PIX_RGBX,
                        .data = (uint8_t *)s->image->data,
                        .stride = s->image->bytes_per_line};
    return true;
}

static bool x11_cursor(struct source *source, struct cursor *c) {
    struct x11 *s = (struct x11 *)source;
    if (!s->cursor.serial) return false;
    *c = s->cursor;
    return true;
}

static void x11_close(struct source *source) {
    struct x11 *s = (struct x11 *)source;
    free_image(s);
    if (s->pixmap) XFreePixmap(s->display, s->pixmap);
    if (s->damage) XDamageDestroy(s->display, s->damage);
    XCloseDisplay(s->display);
    free(s);
}

struct source *x11_open(const char *kind, const char *selector, const struct source_options *options) {
    if (!x11_local_display(selector)) capture_die("display-remote", EXIT_DISPLAY);
    struct x11 *s = calloc(1, sizeof *s);
    if (!s) return NULL;
    const bool window = !strcmp(kind, "x11-window");
    char name[32];
    const size_t length = strcspn(selector, "+/");
    if (length >= sizeof name) capture_die("selector", EXIT_USAGE);
    memcpy(name, selector, length);
    name[length] = 0;
    if (window) {
        char *end = NULL;
        if (selector[length] == '/') s->window = strtoul(selector + length + 1, &end, 0);
        if (!s->window || *end) capture_die("selector", EXIT_USAGE);
    } else if (selector[length] == '+') {
        char tail;
        if (sscanf(selector + length + 1, "%d,%d,%d,%d%c", &s->wanted_x, &s->wanted_y, &s->wanted_w,
                   &s->wanted_h, &tail) != 4 ||
            s->wanted_x < 0 || s->wanted_y < 0 || s->wanted_w < 2 || s->wanted_h < 2)
            capture_die("selector", EXIT_USAGE);
        s->region = true;
    } else if (selector[length]) {
        capture_die("selector", EXIT_USAGE);
    }

    s->display = XOpenDisplay(name);
    if (!s->display) capture_die("display-unavailable", EXIT_DISPLAY);
    XSetErrorHandler(on_error);
    XSetIOErrorHandler(on_io_error);
    if (!XShmQueryExtension(s->display)) capture_die("shared-memory", EXIT_DISPLAY);
    const int screen = DefaultScreen(s->display);
    s->root = RootWindow(s->display, screen);
    s->visual = DefaultVisual(s->display, screen);
    s->depth = DefaultDepth(s->display, screen);

    int error;
    if (!XFixesQueryExtension(s->display, &s->fixes_event, &error)) capture_die("xfixes", EXIT_DISPLAY);
    int major = 5, minor = 0;
    XFixesQueryVersion(s->display, &major, &minor);
    XFixesSelectCursorInput(s->display, s->root, XFixesDisplayCursorNotifyMask);
    if (XRRQueryExtension(s->display, &s->randr_event, &error))
        XRRSelectInput(s->display, s->root, RRScreenChangeNotifyMask);
    XSelectInput(s->display, s->root, StructureNotifyMask);

    if (window) {
        XWindowAttributes a;
        const int before = x_errors;
        if (!XGetWindowAttributes(s->display, s->window, &a) || x_errors != before)
            capture_die("window-unavailable", EXIT_DISPLAY);
        s->visual = a.visual;
        s->depth = a.depth;
        int event;
        if (!XCompositeQueryExtension(s->display, &event, &error)) capture_die("xcomposite", EXIT_DISPLAY);
        XCompositeRedirectWindow(s->display, s->window, CompositeRedirectAutomatic);
        XSelectInput(s->display, s->window, StructureNotifyMask);
    } else if (s->region) {
        // A region that is exactly one monitor follows that monitor when its mode changes.
        int count = 0;
        XRRMonitorInfo *monitors = XRRGetMonitors(s->display, s->root, True, &count);
        for (int i = 0; monitors && i < count; ++i)
            if (monitors[i].x == s->wanted_x && monitors[i].y == s->wanted_y &&
                monitors[i].width == s->wanted_w && monitors[i].height == s->wanted_h)
                s->monitor = monitors[i].name;
        if (monitors) XRRFreeMonitors(monitors);
    }
    if (XDamageQueryExtension(s->display, &s->damage_event, &error))
        s->damage = XDamageCreate(s->display, window ? s->window : s->root, XDamageReportNonEmpty);
    refresh_geometry(s);
    if (s->width < 2 || s->height < 2) capture_die("display-unavailable", EXIT_DISPLAY);

    s->period = 1.0 / options->fps;
    s->next_poll = now_seconds();
    s->shape_dirty = true;
    s->source = (struct source){.name = window ? "x11-window" : "x11",
                                .hz = s->source.hz,
                                .fd = x11_fd,
                                .deadline = x11_deadline,
                                .pump = x11_pump,
                                .grab = x11_grab,
                                .cursor = x11_cursor,
                                .close = x11_close};
    return &s->source;
}

#else

bool x11_local_display(const char *selector) {
    return selector && selector[0] == ':' && selector[1] >= '0' && selector[1] <= '9';
}
bool x11_usable(void) { return false; }
int x11_monitors(const char *display, FILE *out) {
    (void)display;
    (void)out;
    capture_die("source-unsupported", EXIT_DISPLAY);
}
struct source *x11_open(const char *kind, const char *selector, const struct source_options *options) {
    (void)kind;
    (void)selector;
    (void)options;
    capture_die("source-unsupported", EXIT_DISPLAY);
}

#endif
