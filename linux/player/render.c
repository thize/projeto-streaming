// The window: video (DMA-BUF import or CPU upload), letterbox, the other computer's pointer and
// the overlay.
#include <GLES2/gl2.h>
#include <SDL3/SDL_egl.h>
#include <SDL3/SDL_opengles2_gl2ext.h>
#include <drm_fourcc.h>
#include <libavutil/hwcontext.h>
#include <libavutil/hwcontext_drm.h>
#include <libswscale/swscale.h>

#include "player.h"

#ifndef GL_TEXTURE_EXTERNAL_OES
#define GL_TEXTURE_EXTERNAL_OES 0x8D65
#endif

#define SHAPES 32

struct shape {
    uint64_t hash;
    uint16_t width, height, hot_x, hot_y, src_w, src_h;
    SDL_Texture *texture;
};

static struct {
    SDL_Window *window;
    SDL_Renderer *renderer;
    bool dirty, fullscreen;

    SDL_Texture *video;
    SDL_PixelFormat format;
    SDL_Colorspace colorspace;
    int width, height;
    const char *transfer;
    struct SwsContext *scale;
    uint8_t *convert;
    size_t convert_size;

    // DMA-BUF import.
    EGLDisplay display;
    PFNEGLCREATEIMAGEKHRPROC create_image;
    PFNEGLDESTROYIMAGEKHRPROC destroy_image;
    void(GL_APIENTRY *image_target)(GLenum, void *);
    void(GL_APIENTRY *bind_texture)(GLenum, GLuint);
    void(GL_APIENTRY *gen_textures)(GLsizei, GLuint *);
    void(GL_APIENTRY *delete_textures)(GLsizei, const GLuint *);
    GLenum(GL_APIENTRY *gl_error)(void);
    bool modifiers;
    GLuint external;
    AVFrame *held; // the mapped picture on screen

    // Pointer.
    bool sync, visible;
    struct host_pointer host;
    uint64_t active;
    struct shape shapes[SHAPES];
    int shape_count;
    float cursor_x, cursor_y;
    bool cursor_local;
} r = {.visible = true, .transfer = "cpu"};

SDL_Window *render_window(void) {
    return r.window;
}
const char *render_backend(void) {
    const char *name = SDL_GetCurrentVideoDriver();
    return !name || !strcmp(name, "dummy") ? "offscreen" : name;
}
const char *render_renderer(void) {
    const char *name = r.renderer ? SDL_GetRendererName(r.renderer) : NULL;
    return name ? name : "software";
}
const char *render_transfer(void) {
    return r.transfer;
}
void render_video_size(int *w, int *h) {
    *w = r.width;
    *h = r.height;
}
void render_dirty(void) {
    r.dirty = true;
}
bool render_is_dirty(void) {
    return r.dirty;
}
bool render_is_fullscreen(void) {
    return r.fullscreen;
}

void render_toggle_fullscreen(void) {
    r.fullscreen = !r.fullscreen;
    SDL_SetWindowFullscreen(r.window, r.fullscreen);
    r.dirty = true;
}

static bool has_word(const char *list, const char *word) {
    size_t n = strlen(word);
    for (const char *p = list; p && (p = strstr(p, word)); p += n)
        if ((p == list || p[-1] == ' ') && (p[n] == ' ' || !p[n]))
            return true;
    return false;
}

static void probe_dmabuf(void) {
    atomic_store(&g_dmabuf, false);
    if (env_is_one("STREAM_NO_DMABUF") || strcmp(render_renderer(), "opengles2"))
        return;
    r.display = SDL_EGL_GetCurrentDisplay();
    if (!r.display)
        return;
    const char *(EGLAPIENTRY * query)(EGLDisplay, EGLint) =
        (const char *(EGLAPIENTRY *)(EGLDisplay, EGLint))SDL_EGL_GetProcAddress("eglQueryString");
    const GLubyte *(GL_APIENTRY * gl_string)(GLenum) =
        (const GLubyte *(GL_APIENTRY *)(GLenum))SDL_GL_GetProcAddress("glGetString");
    if (!query || !gl_string)
        return;
    const char *egl = query(r.display, EGL_EXTENSIONS);
    const char *gl = (const char *)gl_string(GL_EXTENSIONS);
    if (!has_word(egl, "EGL_EXT_image_dma_buf_import") || !has_word(gl, "GL_OES_EGL_image_external"))
        return;
    r.modifiers = has_word(egl, "EGL_EXT_image_dma_buf_import_modifiers");
    r.create_image = (PFNEGLCREATEIMAGEKHRPROC)SDL_EGL_GetProcAddress("eglCreateImageKHR");
    r.destroy_image = (PFNEGLDESTROYIMAGEKHRPROC)SDL_EGL_GetProcAddress("eglDestroyImageKHR");
    r.image_target = (void(GL_APIENTRY *)(GLenum, void *))SDL_GL_GetProcAddress("glEGLImageTargetTexture2DOES");
    r.bind_texture = (void(GL_APIENTRY *)(GLenum, GLuint))SDL_GL_GetProcAddress("glBindTexture");
    r.gen_textures = (void(GL_APIENTRY *)(GLsizei, GLuint *))SDL_GL_GetProcAddress("glGenTextures");
    r.delete_textures = (void(GL_APIENTRY *)(GLsizei, const GLuint *))SDL_GL_GetProcAddress("glDeleteTextures");
    r.gl_error = (GLenum(GL_APIENTRY *)(void))SDL_GL_GetProcAddress("glGetError");
    atomic_store(&g_dmabuf, r.create_image && r.destroy_image && r.image_target && r.bind_texture &&
                                r.gen_textures && r.delete_textures && r.gl_error);
}

bool render_init(bool fullscreen, bool vsync) {
    // GLES over EGL is what can import DMA-BUF, also on X11.
    SDL_SetHintWithPriority(SDL_HINT_VIDEO_FORCE_EGL, "1", SDL_HINT_DEFAULT);
    SDL_SetHintWithPriority(SDL_HINT_RENDER_DRIVER, "opengles2,opengl,vulkan,software", SDL_HINT_DEFAULT);
    SDL_WindowFlags flags = SDL_WINDOW_RESIZABLE | SDL_WINDOW_HIGH_PIXEL_DENSITY;
    if (fullscreen)
        flags |= SDL_WINDOW_FULLSCREEN;
    r.window = SDL_CreateWindow("Stream", 960, 540, flags);
    if (!r.window)
        return false;
    r.renderer = SDL_CreateRenderer(r.window, NULL);
    if (!r.renderer)
        return false;
    r.fullscreen = fullscreen;
    SDL_SetRenderVSync(r.renderer, vsync ? 1 : 0);
    probe_dmabuf();
    overlay_init(r.renderer);
    r.dirty = true;
    return true;
}

static void drop_video(void) {
    SDL_DestroyTexture(r.video);
    r.video = NULL;
    if (r.external)
        r.delete_textures(1, &r.external);
    r.external = 0;
}

void render_quit(void) {
    overlay_quit();
    for (int i = 0; i < r.shape_count; i++)
        SDL_DestroyTexture(r.shapes[i].texture);
    r.shape_count = 0;
    drop_video();
    av_frame_free(&r.held);
    sws_freeContext(r.scale);
    r.scale = NULL;
    SDL_free(r.convert);
    r.convert = NULL;
    r.convert_size = 0;
    SDL_DestroyRenderer(r.renderer);
    SDL_DestroyWindow(r.window);
    r.renderer = NULL;
    r.window = NULL;
}

static SDL_FRect video_rect_pixels(void) {
    int w = 0, h = 0;
    SDL_GetRenderOutputSize(r.renderer, &w, &h);
    if (!r.width || !r.height || w <= 0 || h <= 0)
        return (SDL_FRect){0, 0, 0, 0};
    float scale = SDL_min((float)w / r.width, (float)h / r.height);
    float rw = SDL_roundf(r.width * scale), rh = SDL_roundf(r.height * scale);
    return (SDL_FRect){SDL_floorf((w - rw) / 2), SDL_floorf((h - rh) / 2), rw, rh};
}

static float pixel_density(void) {
    int w = 0, ww = 0;
    SDL_GetRenderOutputSize(r.renderer, &w, NULL);
    SDL_GetWindowSize(r.window, &ww, NULL);
    return ww > 0 && w > 0 ? (float)w / ww : 1.0f;
}

SDL_FRect render_video_rect(void) {
    SDL_FRect p = video_rect_pixels();
    float d = pixel_density();
    return (SDL_FRect){p.x / d, p.y / d, p.w / d, p.h / d};
}

static bool is_bt709(const AVFrame *f) {
    return f->colorspace == AVCOL_SPC_BT709 || (f->colorspace == AVCOL_SPC_UNSPECIFIED && f->height >= 720);
}

static bool is_full_range(const AVFrame *f) {
    return f->color_range == AVCOL_RANGE_JPEG || f->format == AV_PIX_FMT_YUVJ420P ||
           f->format == AV_PIX_FMT_YUVJ422P || f->format == AV_PIX_FMT_YUVJ444P;
}

static SDL_Colorspace colorspace_of(const AVFrame *f) {
    if (is_full_range(f))
        return is_bt709(f) ? SDL_COLORSPACE_BT709_FULL : SDL_COLORSPACE_BT601_FULL;
    return is_bt709(f) ? SDL_COLORSPACE_BT709_LIMITED : SDL_COLORSPACE_BT601_LIMITED;
}

static bool video_texture(SDL_PixelFormat format, SDL_Colorspace colorspace, int w, int h, GLuint external) {
    if (r.video && r.format == format && r.colorspace == colorspace && r.width == w && r.height == h &&
        (external != 0) == (r.external != 0))
        return true;
    bool resized = r.width != w || r.height != h;
    SDL_DestroyTexture(r.video);
    SDL_PropertiesID props = SDL_CreateProperties();
    SDL_SetNumberProperty(props, SDL_PROP_TEXTURE_CREATE_FORMAT_NUMBER, format);
    SDL_SetNumberProperty(props, SDL_PROP_TEXTURE_CREATE_ACCESS_NUMBER,
                          external ? SDL_TEXTUREACCESS_STATIC : SDL_TEXTUREACCESS_STREAMING);
    SDL_SetNumberProperty(props, SDL_PROP_TEXTURE_CREATE_WIDTH_NUMBER, w);
    SDL_SetNumberProperty(props, SDL_PROP_TEXTURE_CREATE_HEIGHT_NUMBER, h);
    SDL_SetNumberProperty(props, SDL_PROP_TEXTURE_CREATE_COLORSPACE_NUMBER, colorspace);
    if (external)
        SDL_SetNumberProperty(props, SDL_PROP_TEXTURE_CREATE_OPENGLES2_TEXTURE_NUMBER, external);
    r.video = SDL_CreateTextureWithProperties(r.renderer, props);
    SDL_DestroyProperties(props);
    if (!r.video) {
        SAY("player_render_error=texture %s\n", SDL_GetError());
        return false;
    }
    SDL_SetTextureBlendMode(r.video, SDL_BLENDMODE_NONE);
    SDL_SetTextureScaleMode(r.video, SDL_SCALEMODE_LINEAR);
    r.format = format;
    r.colorspace = colorspace;
    r.width = w;
    r.height = h;
    if (resized)
        input_video_changed();
    return true;
}

// One NV12 image over the decoder's own memory; the driver converts to RGB while sampling.
static bool import_prime(const AVFrame *f) {
    const AVDRMFrameDescriptor *desc = (const AVDRMFrameDescriptor *)f->data[0];
    const AVDRMPlaneDescriptor *planes[2];
    if (!desc)
        return false;
    if (desc->nb_layers == 1 && desc->layers[0].format == DRM_FORMAT_NV12 && desc->layers[0].nb_planes == 2) {
        planes[0] = &desc->layers[0].planes[0];
        planes[1] = &desc->layers[0].planes[1];
    } else if (desc->nb_layers == 2 && desc->layers[0].format == DRM_FORMAT_R8 &&
               (desc->layers[1].format == DRM_FORMAT_GR88 || desc->layers[1].format == DRM_FORMAT_RG88)) {
        planes[0] = &desc->layers[0].planes[0];
        planes[1] = &desc->layers[1].planes[0];
    } else {
        return false;
    }
    EGLint a[40];
    int n = 0;
#define ATTR(key, value)                                                                                     \
    do {                                                                                                     \
        a[n++] = (key);                                                                                      \
        a[n++] = (EGLint)(value);                                                                            \
    } while (0)
    ATTR(EGL_WIDTH, f->width);
    ATTR(EGL_HEIGHT, f->height);
    ATTR(EGL_LINUX_DRM_FOURCC_EXT, DRM_FORMAT_NV12);
    static const EGLint keys[2][5] = {
        {EGL_DMA_BUF_PLANE0_FD_EXT, EGL_DMA_BUF_PLANE0_OFFSET_EXT, EGL_DMA_BUF_PLANE0_PITCH_EXT,
         EGL_DMA_BUF_PLANE0_MODIFIER_LO_EXT, EGL_DMA_BUF_PLANE0_MODIFIER_HI_EXT},
        {EGL_DMA_BUF_PLANE1_FD_EXT, EGL_DMA_BUF_PLANE1_OFFSET_EXT, EGL_DMA_BUF_PLANE1_PITCH_EXT,
         EGL_DMA_BUF_PLANE1_MODIFIER_LO_EXT, EGL_DMA_BUF_PLANE1_MODIFIER_HI_EXT},
    };
    for (int i = 0; i < 2; i++) {
        const AVDRMObjectDescriptor *object = &desc->objects[planes[i]->object_index];
        ATTR(keys[i][0], object->fd);
        ATTR(keys[i][1], planes[i]->offset);
        ATTR(keys[i][2], planes[i]->pitch);
        uint64_t modifier = object->format_modifier;
        if (modifier != DRM_FORMAT_MOD_INVALID) {
            if (r.modifiers) {
                ATTR(keys[i][3], modifier & 0xffffffffu);
                ATTR(keys[i][4], modifier >> 32);
            } else if (modifier != DRM_FORMAT_MOD_LINEAR) {
                return false;
            }
        }
    }
    ATTR(EGL_YUV_COLOR_SPACE_HINT_EXT, is_bt709(f) ? EGL_ITU_REC709_EXT : EGL_ITU_REC601_EXT);
    ATTR(EGL_SAMPLE_RANGE_HINT_EXT, is_full_range(f) ? EGL_YUV_FULL_RANGE_EXT : EGL_YUV_NARROW_RANGE_EXT);
    a[n] = EGL_NONE;
#undef ATTR
    SDL_FlushRenderer(r.renderer);
    EGLImageKHR image = r.create_image(r.display, EGL_NO_CONTEXT, EGL_LINUX_DMA_BUF_EXT, NULL, a);
    if (image == EGL_NO_IMAGE_KHR)
        return false;
    if (!r.external) {
        SDL_DestroyTexture(r.video);
        r.video = NULL;
        r.gen_textures(1, &r.external);
    }
    while (r.gl_error() != GL_NO_ERROR) {
    }
    r.bind_texture(GL_TEXTURE_EXTERNAL_OES, r.external);
    r.image_target(GL_TEXTURE_EXTERNAL_OES, image);
    bool ok = r.gl_error() == GL_NO_ERROR;
    r.destroy_image(r.display, image);
    return ok && video_texture(SDL_PIXELFORMAT_EXTERNAL_OES, SDL_COLORSPACE_SRGB, f->width, f->height, r.external);
}

static uint8_t *scratch(size_t size) {
    if (size > r.convert_size) {
        uint8_t *next = SDL_realloc(r.convert, size);
        if (!next)
            return NULL;
        r.convert = next;
        r.convert_size = size;
    }
    return r.convert;
}

// Keeps the top eight bits of each 16-bit sample: P010 stores them high, planar 10 bits low.
static void narrow(uint8_t *dst, const uint8_t *src, int stride, int width, int height, int shift) {
    for (int y = 0; y < height; y++) {
        const uint16_t *in = (const uint16_t *)(src + (ptrdiff_t)y * stride);
        for (int x = 0; x < width; x++)
            dst[(size_t)y * width + x] = (uint8_t)(in[x] >> shift);
    }
}

static bool upload(const AVFrame *f) {
    if (r.external)
        drop_video();
    int w = f->width, h = f->height, cw = (w + 1) / 2, ch = (h + 1) / 2;
    switch (f->format) {
    case AV_PIX_FMT_NV12:
        return video_texture(SDL_PIXELFORMAT_NV12, colorspace_of(f), w, h, 0) &&
               SDL_UpdateNVTexture(r.video, NULL, f->data[0], f->linesize[0], f->data[1], f->linesize[1]);
    case AV_PIX_FMT_YUV420P:
    case AV_PIX_FMT_YUVJ420P:
        return video_texture(SDL_PIXELFORMAT_IYUV, colorspace_of(f), w, h, 0) &&
               SDL_UpdateYUVTexture(r.video, NULL, f->data[0], f->linesize[0], f->data[1], f->linesize[1],
                                    f->data[2], f->linesize[2]);
    case AV_PIX_FMT_P010LE: {
        uint8_t *y = scratch((size_t)w * h + (size_t)cw * 2 * ch);
        if (!y)
            return false;
        uint8_t *uv = y + (size_t)w * h;
        narrow(y, f->data[0], f->linesize[0], w, h, 8);
        narrow(uv, f->data[1], f->linesize[1], cw * 2, ch, 8);
        return video_texture(SDL_PIXELFORMAT_NV12, colorspace_of(f), w, h, 0) &&
               SDL_UpdateNVTexture(r.video, NULL, y, w, uv, cw * 2);
    }
    case AV_PIX_FMT_YUV420P10LE: {
        uint8_t *y = scratch((size_t)w * h + (size_t)cw * ch * 2);
        if (!y)
            return false;
        uint8_t *u = y + (size_t)w * h, *v = u + (size_t)cw * ch;
        narrow(y, f->data[0], f->linesize[0], w, h, 2);
        narrow(u, f->data[1], f->linesize[1], cw, ch, 2);
        narrow(v, f->data[2], f->linesize[2], cw, ch, 2);
        return video_texture(SDL_PIXELFORMAT_IYUV, colorspace_of(f), w, h, 0) &&
               SDL_UpdateYUVTexture(r.video, NULL, y, w, u, cw, v, cw);
    }
    default:
        break;
    }
    // 4:4:4 and the rest become RGB, with the matrix and range of the picture.
    r.scale = sws_getCachedContext(r.scale, w, h, f->format, w, h, AV_PIX_FMT_BGRA, SWS_BILINEAR, NULL, NULL, NULL);
    uint8_t *pixels = scratch((size_t)w * h * 4);
    if (!r.scale || !pixels)
        return false;
    const int *matrix = sws_getCoefficients(is_bt709(f) ? SWS_CS_ITU709 : SWS_CS_ITU601);
    sws_setColorspaceDetails(r.scale, matrix, is_full_range(f), matrix, 1, 0, 1 << 16, 1 << 16);
    uint8_t *planes[4] = {pixels};
    int strides[4] = {w * 4};
    return sws_scale(r.scale, (const uint8_t *const *)f->data, f->linesize, 0, h, planes, strides) == h &&
           video_texture(SDL_PIXELFORMAT_BGRA32, SDL_COLORSPACE_SRGB, w, h, 0) &&
           SDL_UpdateTexture(r.video, NULL, pixels, w * 4);
}

bool render_frame(AVFrame *frame) {
    if (frame->width <= 0 || frame->height <= 0) {
        av_frame_free(&frame);
        return false;
    }
    if (frame->format == AV_PIX_FMT_VAAPI || frame->format == AV_PIX_FMT_DRM_PRIME) {
        AVFrame *mapped = frame;
        if (frame->format == AV_PIX_FMT_VAAPI) {
            mapped = av_frame_alloc();
            if (mapped)
                mapped->format = AV_PIX_FMT_DRM_PRIME;
            if (!mapped || av_hwframe_map(mapped, frame, AV_HWFRAME_MAP_READ) < 0 ||
                av_frame_copy_props(mapped, frame) < 0) {
                av_frame_free(&mapped);
            } else {
                mapped->width = frame->width;
                mapped->height = frame->height;
            }
        }
        if (mapped && atomic_load(&g_dmabuf) && import_prime(mapped)) {
            av_frame_free(&r.held);
            r.held = mapped;
            if (mapped != frame)
                av_frame_free(&frame);
            r.transfer = "dmabuf";
            r.dirty = true;
            return true;
        }
        if (atomic_exchange(&g_dmabuf, false))
            SAY("player_dmabuf=unavailable\n");
        if (mapped != frame)
            av_frame_free(&mapped);
        AVFrame *copy = av_frame_alloc();
        if (!copy || !frame->hw_frames_ctx || av_hwframe_transfer_data(copy, frame, 0) < 0 ||
            av_frame_copy_props(copy, frame) < 0) {
            av_frame_free(&copy);
            av_frame_free(&frame);
            return false;
        }
        av_frame_free(&frame);
        frame = copy;
    }
    bool ok = upload(frame);
    if (ok) {
        r.transfer = "cpu";
        av_frame_free(&r.held);
        r.dirty = true;
    }
    av_frame_free(&frame);
    return ok;
}

static const struct shape *find_shape(uint64_t hash) {
    for (int i = 0; i < r.shape_count; i++)
        if (r.shapes[i].hash == hash)
            return &r.shapes[i];
    return NULL;
}

// A message of the cursor channel. An empty one says the pointer is in the video again.
void render_cursor_message(const uint8_t *data, size_t size) {
    static bool said;
    struct cursor_message m;
    if (!size) {
        r.sync = r.host.told = r.host.held = false;
        r.visible = true;
    } else if (parse_cursor(data, size, &m)) {
        if (m.tag > 5) {
            // It told its traits, and so it also tells when a program takes the pointer.
            r.host.told |= m.tag == 6;
            input_cursor_changed();
            return;
        }
        r.sync = true;
        if (m.tag == 1 && !said) {
            said = true;
            SAY("cursor_sync=1\n");
        } else if (m.tag == 2) {
            r.visible = false;
        } else if (m.tag == 3 && find_shape(m.hash)) {
            r.active = m.hash;
            r.visible = true;
        } else if (m.tag == 4) {
            const struct shape *known = find_shape(m.hash);
            if (known) {
                // The computer counts it as new again, so here it also has to be the last one to leave.
                const struct shape moved = *known;
                const size_t at = (size_t)(known - r.shapes);
                memmove(r.shapes + at, r.shapes + at + 1, sizeof moved * ((size_t)r.shape_count - at - 1));
                r.shapes[r.shape_count - 1] = moved;
            } else {
                SDL_Texture *t = SDL_CreateTexture(r.renderer, SDL_PIXELFORMAT_RGBA32,
                                                   SDL_TEXTUREACCESS_STATIC, m.width, m.height);
                if (!t || !SDL_UpdateTexture(t, NULL, m.rgba, m.width * 4)) {
                    SDL_DestroyTexture(t);
                    return;
                }
                SDL_SetTextureBlendMode(t, SDL_BLENDMODE_BLEND);
                if (r.shape_count == SHAPES) {
                    SDL_DestroyTexture(r.shapes[0].texture);
                    memmove(r.shapes, r.shapes + 1, sizeof(r.shapes[0]) * (SHAPES - 1));
                    r.shape_count--;
                }
                r.shapes[r.shape_count++] =
                    (struct shape){m.hash, m.width, m.height, m.hot_x, m.hot_y, m.src_w, m.src_h, t};
            }
            r.active = m.hash;
            r.visible = true;
        } else if (m.tag == 5) {
            r.host.held = m.held;
            r.host.x = m.x;
            r.host.y = m.y;
        }
    } else {
        return;
    }
    r.dirty = true;
    input_cursor_changed();
}

bool render_cursor_shows(bool relative) {
    return r.sync && r.visible && !relative;
}
bool render_cursor_has_shape(void) {
    return find_shape(r.active) != NULL;
}
struct host_pointer render_host_pointer(void) {
    struct host_pointer host = r.host;
    host.told = host.told && r.sync;
    return host;
}

void render_cursor_at(float x, float y, bool visible) {
    if (r.cursor_x == x && r.cursor_y == y && r.cursor_local == visible)
        return;
    r.cursor_x = x;
    r.cursor_y = y;
    r.cursor_local = visible;
    r.dirty = true;
}

// The shape at the scale of the video on screen, the longer side kept between 12 and 128.
static void draw_cursor(SDL_FRect video) {
    const struct shape *s = find_shape(r.active);
    if (!s || !r.cursor_local || !r.sync || !r.visible)
        return;
    float sx = 1, sy = 1;
    if (s->src_w && s->src_h && video.w > 0 && video.h > 0) {
        sx = video.w / s->src_w;
        sy = video.h / s->src_h;
    }
    float w = s->width * sx, h = s->height * sy, longer = SDL_max(w, h);
    float k = longer < 12 ? 12 / longer : longer > 128 ? 128 / longer : 1;
    w = SDL_max(1.0f, SDL_roundf(w * k));
    h = SDL_max(1.0f, SDL_roundf(h * k));
    float d = pixel_density();
    SDL_FRect at = {r.cursor_x * d - SDL_roundf(s->hot_x * w / s->width),
                    r.cursor_y * d - SDL_roundf(s->hot_y * h / s->height), w, h};
    SDL_RenderTexture(r.renderer, s->texture, NULL, &at);
}

static void compose(void) {
    int w = 0, h = 0;
    SDL_GetRenderOutputSize(r.renderer, &w, &h);
    SDL_SetRenderDrawColor(r.renderer, 0, 0, 0, 255);
    SDL_RenderClear(r.renderer);
    SDL_FRect video = video_rect_pixels();
    if (r.video && video.w > 0)
        SDL_RenderTexture(r.renderer, r.video, NULL, &video);
    draw_cursor(video);
    overlay_draw(r.renderer, w, h);
}

bool render_present(void) {
    r.dirty = false;
    compose();
    if (!SDL_RenderPresent(r.renderer)) {
        SAY("player_render_error=present %s\n", SDL_GetError());
        return false;
    }
    return true;
}

bool render_read_pixel(int x, int y, uint8_t rgb[3]) {
    compose();
    SDL_Rect area = {x, y, 1, 1};
    SDL_Surface *s = SDL_RenderReadPixels(r.renderer, &area);
    Uint8 a;
    bool ok = s && SDL_ReadSurfacePixel(s, 0, 0, &rgb[0], &rgb[1], &rgb[2], &a);
    SDL_DestroySurface(s);
    return ok;
}
