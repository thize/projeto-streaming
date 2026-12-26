// libavcodec encoders with low latency settings, fed with BT.709 limited range NV12.
#include "protocol.h"
#include <errno.h>
#include <limits.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <unistd.h>
#include <linux/dma-buf.h>
#include <libavcodec/avcodec.h>
#include <libavutil/hwcontext.h>
#include <libavutil/hwcontext_drm.h>
#include <libavutil/imgutils.h>
#include <libavutil/opt.h>
#include <libswscale/swscale.h>
#ifndef WITHOUT_AVFILTER
#include <libavfilter/avfilter.h>
#include <libavfilter/buffersink.h>
#include <libavfilter/buffersrc.h>
#endif

enum backend { BACKEND_X264, BACKEND_NVENC, BACKEND_VAAPI, BACKEND_V4L2 };

struct encoder {
    struct encoder_config config;
    enum backend backend;
    AVCodecContext *codec;
    AVFrame *input;            // what the encoder receives; kept to repeat the picture
    AVFrame *nv12;             // CPU picture before the upload to VA-API
    struct SwsContext *scaler;
    int in_width, in_height;
    enum AVPixelFormat in_format;
    AVBufferRef *device, *frames;
    int64_t pts;
    bool has_picture, gpu_path;
    bool from_dmabuf, unreadable;
#ifndef WITHOUT_AVFILTER
    AVBufferRef *drm_device, *drm_frames;
    AVFilterGraph *graph;
    AVFilterContext *graph_in, *graph_out;
    uint32_t graph_fourcc;
    int graph_width, graph_height;
#endif
};

static enum backend backend_of(const char *name) {
    if (strstr(name, "_nvenc")) return BACKEND_NVENC;
    if (strstr(name, "_vaapi")) return BACKEND_VAAPI;
    if (strstr(name, "_v4l2m2m")) return BACKEND_V4L2;
    return BACKEND_X264;
}

int encoder_codec_id(const char *name) {
    static const char *const names[] = {"h264_nvenc", "hevc_nvenc", "av1_nvenc", "h264_vaapi",
                                        "hevc_vaapi", "av1_vaapi", "h264_v4l2m2m", "libx264"};
    static const int ids[] = {1, 2, 3, 1, 2, 3, 1, 1};
    for (size_t i = 0; i < sizeof ids / sizeof *ids; ++i)
        if (!strcmp(name, names[i])) return ids[i];
    return 0;
}

static enum AVPixelFormat av_format(enum pixel_format f) {
    switch (f) {
    case PIX_BGRA: return AV_PIX_FMT_BGRA;
    case PIX_RGBX: return AV_PIX_FMT_RGB0;
    case PIX_RGBA: return AV_PIX_FMT_RGBA;
    default: return AV_PIX_FMT_BGR0;
    }
}

static void set_rate(struct encoder *e, int kbps) {
    AVCodecContext *c = e->codec;
    e->config.kbps = kbps;
    c->bit_rate = (int64_t)kbps * 1000;
    c->rc_max_rate = c->bit_rate;
    // About one and a half frames, so a keyframe cannot queue behind itself on the link.
    int64_t buffer = (int64_t)kbps * 1500 / e->config.fps;
    c->rc_buffer_size = (int)(buffer < 65536 ? 65536 : buffer);
}

static bool open_codec(struct encoder *e, enum AVPixelFormat format, AVBufferRef *frames) {
    const AVCodec *codec = avcodec_find_encoder_by_name(e->config.name);
    if (!codec) return false;
    AVCodecContext *c = e->codec = avcodec_alloc_context3(codec);
    if (!c) return false;
    c->width = e->config.out_width;
    c->height = e->config.out_height;
    c->pix_fmt = format;
    if (frames && !(c->hw_frames_ctx = av_buffer_ref(frames))) return false;
    c->time_base = (AVRational){1, e->config.fps};
    c->framerate = (AVRational){e->config.fps, 1};
    c->colorspace = AVCOL_SPC_BT709;
    c->color_primaries = AVCOL_PRI_BT709;
    c->color_trc = AVCOL_TRC_BT709;
    c->color_range = AVCOL_RANGE_MPEG;
    c->max_b_frames = 0;
    set_rate(e, e->config.kbps);
    const int gop = e->config.fps * 5;
    AVDictionary *options = NULL;
    switch (e->backend) {
    case BACKEND_NVENC:
        // A negative size keeps the endless GOP of the low latency preset.
        c->gop_size = e->config.endless_gop ? -1 : gop;
        av_dict_set(&options, "preset", "p1", 0);
        av_dict_set(&options, "tune", "ull", 0);
        av_dict_set(&options, "rc", "cbr", 0);
        av_dict_set(&options, "zerolatency", "1", 0);
        av_dict_set(&options, "delay", "0", 0);
        av_dict_set(&options, "rc-lookahead", "0", 0);
        av_dict_set(&options, "forced-idr", "1", 0);
        av_dict_set(&options, "multipass", "disabled", 0);
        av_dict_set(&options, "spatial-aq", "0", 0);
        av_dict_set(&options, "no-scenecut", "1", 0);
        break;
    case BACKEND_X264:
        c->gop_size = gop;
        c->thread_count = 4;
        av_dict_set(&options, "preset", "ultrafast", 0);
        av_dict_set(&options, "tune", "zerolatency", 0);
        av_dict_set(&options, "forced-idr", "1", 0);
        av_dict_set(&options, "x264-params",
                    e->config.endless_gop ? "scenecut=0:keyint=infinite" : "scenecut=0", 0);
        break;
    case BACKEND_VAAPI:
        c->gop_size = e->config.endless_gop ? INT_MAX : gop;
        av_dict_set(&options, "rc_mode", "CBR", 0);
        av_dict_set(&options, "async_depth", "1", 0);
        break;
    case BACKEND_V4L2:
        c->gop_size = e->config.endless_gop ? INT_MAX : gop;
        break;
    }
    const int opened = avcodec_open2(c, codec, &options);
    av_dict_free(&options);
    if (opened < 0) {
        char message[128];
        av_strerror(opened, message, sizeof message);
        fprintf(stderr, "encoder_open=%s failed: %s\n", e->config.name, message);
        avcodec_free_context(&e->codec);
        return false;
    }
    return true;
}

static AVFrame *new_picture(int width, int height) {
    AVFrame *f = av_frame_alloc();
    if (!f) return NULL;
    f->format = AV_PIX_FMT_NV12;
    f->width = width;
    f->height = height;
    f->colorspace = AVCOL_SPC_BT709;
    f->color_primaries = AVCOL_PRI_BT709;
    f->color_trc = AVCOL_TRC_BT709;
    f->color_range = AVCOL_RANGE_MPEG;
    if (av_frame_get_buffer(f, 0) < 0) av_frame_free(&f);
    return f;
}

static bool open_vaapi_upload(struct encoder *e) {
    if (e->frames) return true;
    if (!e->device && av_hwdevice_ctx_create(&e->device, AV_HWDEVICE_TYPE_VAAPI,
                                             getenv("STREAM_VAAPI_DEVICE"), NULL, 0) < 0)
        return false;
    e->frames = av_hwframe_ctx_alloc(e->device);
    if (!e->frames) return false;
    AVHWFramesContext *hw = (AVHWFramesContext *)e->frames->data;
    hw->format = AV_PIX_FMT_VAAPI;
    hw->sw_format = AV_PIX_FMT_NV12;
    hw->width = e->config.out_width;
    hw->height = e->config.out_height;
    hw->initial_pool_size = 4;
    if (av_hwframe_ctx_init(e->frames) < 0) {
        av_buffer_unref(&e->frames);
        return false;
    }
    return true;
}

struct encoder *encoder_open(const struct encoder_config *config) {
    struct encoder *e = calloc(1, sizeof *e);
    if (!e) return NULL;
    e->config = *config;
    e->backend = backend_of(config->name);
    bool ok;
    if (e->backend == BACKEND_VAAPI) {
        // The codec opens with the first picture: it needs the surfaces that picture comes in.
        ok = avcodec_find_encoder_by_name(config->name) &&
             av_hwdevice_ctx_create(&e->device, AV_HWDEVICE_TYPE_VAAPI, getenv("STREAM_VAAPI_DEVICE"),
                                    NULL, 0) >= 0;
    } else {
        ok = open_codec(e, AV_PIX_FMT_NV12, NULL);
    }
    if (!ok) {
        encoder_close(e);
        return NULL;
    }
    return e;
}

static void no_free(void *opaque, uint8_t *data) {
    (void)opaque;
    (void)data;
}

static struct SwsContext *new_scaler(void) {
    struct SwsContext *s = sws_alloc_context();
    if (!s) return NULL;
    s->flags = SWS_BILINEAR | SWS_ACCURATE_RND;
    s->threads = 4;
    return s;
}

static bool scale_into(struct SwsContext *scaler, const struct frame *f, const uint8_t *data,
                       AVFrame *out) {
    AVFrame *in = av_frame_alloc();
    if (!in) return false;
    in->format = av_format(f->format);
    in->width = f->width;
    in->height = f->height;
    in->data[0] = (uint8_t *)data;
    in->linesize[0] = f->stride;
    in->color_range = AVCOL_RANGE_JPEG;
    in->color_primaries = AVCOL_PRI_BT709;
    in->color_trc = AVCOL_TRC_BT709;
    in->buf[0] = av_buffer_create((uint8_t *)data, (size_t)f->stride * (size_t)f->height, no_free,
                                  NULL, AV_BUFFER_FLAG_READONLY);
    const bool ok = in->buf[0] && sws_scale_frame(scaler, out, in) >= 0;
    av_frame_free(&in);
    return ok;
}

void encoder_convert_bt709(const struct frame *f, uint8_t *y, uint8_t *uv, int width, int height) {
    struct SwsContext *s = new_scaler();
    AVFrame *out = new_picture(width, height);
    if (s && out && scale_into(s, f, f->data, out)) {
        av_image_copy_plane(y, width, out->data[0], out->linesize[0], width, height);
        av_image_copy_plane(uv, width, out->data[1], out->linesize[1], width, height / 2);
    }
    av_frame_free(&out);
    sws_free_context(&s);
}

static size_t mapped_size(const struct frame *f) {
    // The last row ends with the picture: the rest of its pitch may be outside the buffer.
    return (size_t)f->offset[0] + (size_t)f->pitch[0] * (size_t)(f->height - 1) + (size_t)f->width * 4;
}

bool frame_map(const struct frame *f, struct frame *out) {
    *out = *f;
    if (!f->dmabuf) return true;
    // The CPU reads only linear buffers. One with no stated layout may be tiled.
    if (f->modifier != 0) return false;
    uint8_t *map = mmap(NULL, mapped_size(f), PROT_READ, MAP_SHARED, f->fd[0], 0);
    if (map == MAP_FAILED) return false;
    struct dma_buf_sync sync = {DMA_BUF_SYNC_START | DMA_BUF_SYNC_READ};
    (void)ioctl(f->fd[0], DMA_BUF_IOCTL_SYNC, &sync);
    out->dmabuf = false;
    out->data = map + f->offset[0];
    out->stride = (int)f->pitch[0];
    return true;
}

void frame_unmap(const struct frame *f, struct frame *out) {
    if (!f->dmabuf) return;
    struct dma_buf_sync sync = {DMA_BUF_SYNC_END | DMA_BUF_SYNC_READ};
    (void)ioctl(f->fd[0], DMA_BUF_IOCTL_SYNC, &sync);
    munmap(out->data - f->offset[0], mapped_size(f));
}

// Fills e->input from a CPU picture or from a linear DMA-BUF.
static bool load_cpu(struct encoder *e, const struct frame *f) {
    struct frame linear;
    e->unreadable = !frame_map(f, &linear);
    if (e->unreadable) return false;
    const enum AVPixelFormat format = av_format(f->format);
    if (e->scaler && (e->in_width != f->width || e->in_height != f->height || e->in_format != format))
        sws_free_context(&e->scaler);
    if (!e->scaler) e->scaler = new_scaler();
    e->in_width = f->width;
    e->in_height = f->height;
    e->in_format = format;

    const bool upload = e->backend == BACKEND_VAAPI;
    AVFrame **target = upload ? &e->nv12 : &e->input;
    if (!*target) *target = new_picture(e->config.out_width, e->config.out_height);
    bool ok = e->scaler && *target && av_frame_make_writable(*target) >= 0 &&
              scale_into(e->scaler, &linear, linear.data, *target);
    frame_unmap(f, &linear);
    if (ok && upload) {
        av_frame_free(&e->input);
        e->input = av_frame_alloc();
        ok = open_vaapi_upload(e) && e->input && av_hwframe_get_buffer(e->frames, e->input, 0) >= 0 &&
             av_hwframe_transfer_data(e->input, e->nv12, 0) >= 0 &&
             av_frame_copy_props(e->input, e->nv12) >= 0 &&
             (e->codec || open_codec(e, AV_PIX_FMT_VAAPI, e->frames));
    }
    return ok;
}

#ifndef WITHOUT_AVFILTER
static enum AVPixelFormat drm_sw_format(uint32_t fourcc) {
    switch (fourcc) {
    case 0x34325241: return AV_PIX_FMT_BGRA; // AR24
    case 0x34324258: return AV_PIX_FMT_RGB0; // XB24
    case 0x34324241: return AV_PIX_FMT_RGBA; // AB24
    default: return AV_PIX_FMT_BGR0;         // XR24
    }
}

static void close_graph(struct encoder *e) {
    avfilter_graph_free(&e->graph);
    av_buffer_unref(&e->drm_frames);
}

static bool open_graph(struct encoder *e, const struct frame *f) {
    if (!e->drm_device) {
        const char *node = getenv("STREAM_VAAPI_DEVICE");
        if (av_hwdevice_ctx_create(&e->drm_device, AV_HWDEVICE_TYPE_DRM,
                                   node ? node : "/dev/dri/renderD128", NULL, 0) < 0)
            return false;
    }
    e->drm_frames = av_hwframe_ctx_alloc(e->drm_device);
    if (!e->drm_frames) return false;
    AVHWFramesContext *hw = (AVHWFramesContext *)e->drm_frames->data;
    hw->format = AV_PIX_FMT_DRM_PRIME;
    hw->sw_format = drm_sw_format(f->fourcc);
    hw->width = f->width;
    hw->height = f->height;
    if (av_hwframe_ctx_init(e->drm_frames) < 0) return false;

    e->graph = avfilter_graph_alloc();
    if (!e->graph) return false;
    e->graph_in = avfilter_graph_alloc_filter(e->graph, avfilter_get_by_name("buffer"), "in");
    AVBufferSrcParameters *p = av_buffersrc_parameters_alloc();
    if (!e->graph_in || !p) {
        av_free(p);
        return false;
    }
    p->format = AV_PIX_FMT_DRM_PRIME;
    p->width = f->width;
    p->height = f->height;
    p->time_base = (AVRational){1, e->config.fps};
    p->hw_frames_ctx = e->drm_frames;
    p->color_range = AVCOL_RANGE_JPEG;
    const int set = av_buffersrc_parameters_set(e->graph_in, p);
    av_free(p);
    if (set < 0 || avfilter_init_dict(e->graph_in, NULL) < 0 ||
        avfilter_graph_create_filter(&e->graph_out, avfilter_get_by_name("buffersink"), "out", NULL,
                                     NULL, e->graph) < 0)
        return false;
    char chain[256];
    snprintf(chain, sizeof chain,
             "hwmap=derive_device=vaapi,scale_vaapi=w=%d:h=%d:format=nv12:out_color_matrix=bt709:"
             "out_color_primaries=bt709:out_color_transfer=bt709:out_range=limited",
             e->config.out_width, e->config.out_height);
    AVFilterInOut *out = avfilter_inout_alloc(), *in = avfilter_inout_alloc();
    bool ok = out && in;
    if (ok) {
        out->name = av_strdup("in");
        out->filter_ctx = e->graph_in;
        in->name = av_strdup("out");
        in->filter_ctx = e->graph_out;
        ok = avfilter_graph_parse_ptr(e->graph, chain, &in, &out, NULL) >= 0 &&
             avfilter_graph_config(e->graph, NULL) >= 0;
    }
    avfilter_inout_free(&in);
    avfilter_inout_free(&out);
    e->graph_fourcc = f->fourcc;
    e->graph_width = f->width;
    e->graph_height = f->height;
    return ok;
}

static void free_descriptor(void *opaque, uint8_t *data) {
    (void)opaque;
    av_free(data);
}

// DMA-BUF to VA-API surface without a CPU copy.
static bool load_dmabuf(struct encoder *e, const struct frame *f) {
    if (e->graph && (e->graph_fourcc != f->fourcc || e->graph_width != f->width ||
                     e->graph_height != f->height))
        close_graph(e);
    if (!e->graph && !open_graph(e, f)) {
        close_graph(e);
        return false;
    }
    AVDRMFrameDescriptor *d = av_mallocz(sizeof *d);
    AVFrame *in = av_frame_alloc();
    if (!d || !in) {
        av_free(d);
        av_frame_free(&in);
        return false;
    }
    // One object per plane: modifiers with extra planes may repeat the same buffer.
    d->nb_objects = f->planes;
    d->nb_layers = 1;
    d->layers[0].format = f->fourcc;
    d->layers[0].nb_planes = f->planes;
    for (int i = 0; i < f->planes; ++i) {
        d->objects[i].fd = f->fd[i];
        const off_t size = lseek(f->fd[i], 0, SEEK_END);
        d->objects[i].size = size > 0 ? (size_t)size : 0;
        d->objects[i].format_modifier = f->modifier;
        d->layers[0].planes[i].object_index = i;
        d->layers[0].planes[i].offset = f->offset[i];
        d->layers[0].planes[i].pitch = f->pitch[i];
    }
    in->format = AV_PIX_FMT_DRM_PRIME;
    in->width = f->width;
    in->height = f->height;
    in->pts = e->pts;
    in->color_range = AVCOL_RANGE_JPEG;
    in->data[0] = (uint8_t *)d;
    in->buf[0] = av_buffer_create((uint8_t *)d, sizeof *d, free_descriptor, NULL, 0);
    in->hw_frames_ctx = av_buffer_ref(e->drm_frames);
    if (!in->buf[0]) av_free(d);
    bool ok = in->buf[0] && in->hw_frames_ctx && av_buffersrc_add_frame(e->graph_in, in) >= 0;
    av_frame_free(&in);
    if (!ok) return false;
    av_frame_free(&e->input);
    e->input = av_frame_alloc();
    if (!e->input || av_buffersink_get_frame(e->graph_out, e->input) < 0) return false;
    return e->codec || open_codec(e, AV_PIX_FMT_VAAPI, av_buffersink_get_hw_frames_ctx(e->graph_out));
}
#endif

int encoder_send(struct encoder *e, const struct frame *f, bool keyframe, struct AVPacket *packet) {
    if (f) {
        bool loaded = false;
#ifndef WITHOUT_AVFILTER
        // Each path has its own pool of surfaces, and the codec belongs to one of them.
        if (e->backend == BACKEND_VAAPI && e->codec && e->from_dmabuf != f->dmabuf)
            avcodec_free_context(&e->codec);
        e->from_dmabuf = f->dmabuf;
        if (f->dmabuf && e->backend == BACKEND_VAAPI) {
            loaded = load_dmabuf(e, f);
            e->gpu_path = loaded;
        }
#endif
        if (!loaded) loaded = load_cpu(e, f);
        if (!loaded) return e->unreadable ? -2 : -1;
        e->has_picture = true;
    }
    if (!e->has_picture || !e->codec) return -1;
    e->input->pts = e->pts++;
    e->input->pict_type = keyframe ? AV_PICTURE_TYPE_I : AV_PICTURE_TYPE_NONE;
    if (keyframe) e->input->flags |= AV_FRAME_FLAG_KEY;
    else e->input->flags &= ~AV_FRAME_FLAG_KEY;
    if (avcodec_send_frame(e->codec, e->input) < 0) return -1;
    const int received = avcodec_receive_packet(e->codec, packet);
    if (received == AVERROR(EAGAIN)) return 0;
    return received < 0 ? -1 : 1;
}

bool encoder_has_picture(const struct encoder *e) { return e->has_picture; }

bool encoder_gpu_path(const struct encoder *e) { return e->gpu_path; }

bool encoder_set_rate(struct encoder *e, int kbps) {
    // libx264 changes in place; NVENC too, though FFmpeg adds a keyframe to it.
    if (e->backend != BACKEND_X264 && e->backend != BACKEND_NVENC) return false;
    set_rate(e, kbps);
    return true;
}

void encoder_close(struct encoder *e) {
    if (!e) return;
    avcodec_free_context(&e->codec);
    av_frame_free(&e->input);
    av_frame_free(&e->nv12);
    sws_free_context(&e->scaler);
    av_buffer_unref(&e->frames);
    av_buffer_unref(&e->device);
#ifndef WITHOUT_AVFILTER
    close_graph(e);
    av_buffer_unref(&e->drm_device);
#endif
    free(e);
}
