// Video decoding on its own thread: VA-API, then CUDA, then V4L2 M2M, then software. A path that
// fails at any moment hands over to the next one without closing the window.
#include <libavutil/hwcontext.h>
#include <libavutil/opt.h>
#include <libavutil/pixdesc.h>
#include <pthread.h>
#include <unistd.h>

#include "player.h"

#define QUEUE 4
#define KEYFRAME_ASK_MS 500
// A hardware path that never gave a picture is left after this many packets.
#define SILENT_LIMIT 30

atomic_bool g_dmabuf;

static struct {
    pthread_mutex_t lock;
    pthread_cond_t changed;
    AVPacket *queue[QUEUE];
    int head, count;
    bool eof, quit, started;
    pthread_t thread;

    int codec;
    AVCodecParameters *parameters;

    AVFrame *latest;
    int latest_path;

    atomic_bool done, failed;
    atomic_int errors;
    atomic_uint decoded, superseded;
} d = {.lock = PTHREAD_MUTEX_INITIALIZER, .changed = PTHREAD_COND_INITIALIZER};

// Owned by the decoding thread.
static struct {
    AVCodecContext *context;
    AVBufferRef *device;
    int path;
    bool proven, key_pending, key_seen, waiting_key, hw_rejected, with_dmabuf;
    int failed_keys, silent;
    uint64_t asked;
} h;

const char *decoder_name(int path) {
    static const char *names[PATH_COUNT] = {"vaapi", "cuda", "v4l2m2m", "software"};
    return path >= 0 && path < PATH_COUNT ? names[path] : "none";
}

static int g_first_path = PATH_VAAPI;

int decoder_first_path(const char *setting) {
    int first = PATH_VAAPI;
    for (int i = 0; setting && i < PATH_COUNT; i++)
        if (!strcmp(setting, decoder_name(i)))
            first = i;
    g_first_path = first;
    return first;
}

void decoder_configure(int codec, const AVCodecParameters *parameters) {
    d.codec = codec;
    if (parameters) {
        d.parameters = avcodec_parameters_alloc();
        if (d.parameters)
            avcodec_parameters_copy(d.parameters, parameters);
    }
}

static enum AVCodecID codec_id(void) {
    return d.codec == CODEC_H264 ? AV_CODEC_ID_H264 : d.codec == CODEC_HEVC ? AV_CODEC_ID_HEVC : AV_CODEC_ID_AV1;
}

static bool software_format(enum AVPixelFormat f) {
    const AVPixFmtDescriptor *desc = av_pix_fmt_desc_get(f);
    return desc && !(desc->flags & AV_PIX_FMT_FLAG_HWACCEL);
}

static enum AVPixelFormat choose_format(AVCodecContext *context, const enum AVPixelFormat *formats) {
    (void)context;
    enum AVPixelFormat wanted = h.path == PATH_VAAPI  ? AV_PIX_FMT_VAAPI
                                : h.path == PATH_CUDA ? AV_PIX_FMT_CUDA
                                : h.path == PATH_V4L2 && h.with_dmabuf ? AV_PIX_FMT_DRM_PRIME
                                                                       : AV_PIX_FMT_NONE;
    for (const enum AVPixelFormat *f = formats; *f != AV_PIX_FMT_NONE; f++)
        if (*f == wanted)
            return *f;
    if (h.path == PATH_VAAPI || h.path == PATH_CUDA) {
        h.hw_rejected = true;
        return AV_PIX_FMT_NONE;
    }
    for (const enum AVPixelFormat *f = formats; *f != AV_PIX_FMT_NONE; f++)
        if (software_format(*f))
            return *f;
    return AV_PIX_FMT_NONE;
}

static void close_decoder(void) {
    avcodec_free_context(&h.context);
    av_buffer_unref(&h.device);
}

static bool open_path(int path) {
    close_decoder();
    h.path = path;
    h.proven = h.key_pending = h.key_seen = h.hw_rejected = false;
    h.failed_keys = h.silent = 0;
    h.with_dmabuf = atomic_load(&g_dmabuf);

    const AVCodec *codec = NULL;
    if (path == PATH_V4L2) {
        if (d.codec == CODEC_AV1)
            return false;
        codec = avcodec_find_decoder_by_name(d.codec == CODEC_H264 ? "h264_v4l2m2m" : "hevc_v4l2m2m");
    } else if (d.codec == CODEC_AV1) {
        // The native "av1" decoder only drives hardware.
        if (path == PATH_SOFTWARE) {
            codec = avcodec_find_decoder_by_name("libdav1d");
            if (!codec)
                codec = avcodec_find_decoder_by_name("libaom-av1");
        } else {
            codec = avcodec_find_decoder_by_name("av1");
        }
    } else {
        codec = avcodec_find_decoder(codec_id());
    }
    if (!codec)
        return false;
    if (path == PATH_VAAPI || path == PATH_CUDA) {
        enum AVHWDeviceType type = path == PATH_VAAPI ? AV_HWDEVICE_TYPE_VAAPI : AV_HWDEVICE_TYPE_CUDA;
        if (av_hwdevice_ctx_create(&h.device, type, NULL, NULL, 0) < 0)
            return false;
    }
    h.context = avcodec_alloc_context3(codec);
    if (!h.context)
        return false;
    if (d.parameters && avcodec_parameters_to_context(h.context, d.parameters) < 0)
        return false;
    h.context->get_format = choose_format;
    h.context->flags |= AV_CODEC_FLAG_LOW_DELAY;
    h.context->max_pixels = 8192LL * 4320;
    h.context->pkt_timebase = (AVRational){1, 1000000000};
    if (path == PATH_SOFTWARE) {
        // Frame threads would hold pictures back; slices do not.
        long cpus = sysconf(_SC_NPROCESSORS_ONLN);
        h.context->thread_type = FF_THREAD_SLICE;
        h.context->thread_count = cpus >= 8 ? 4 : cpus >= 4 ? 2 : 1;
        if (!strcmp(codec->name, "libdav1d"))
            av_opt_set_int(h.context->priv_data, "max_frame_delay", 1, 0);
    } else {
        h.context->thread_count = 1;
        h.context->extra_hw_frames = 4;
        if (h.device)
            h.context->hw_device_ctx = av_buffer_ref(h.device);
    }
    return avcodec_open2(h.context, codec, NULL) >= 0;
}

static void ask_keyframe(void) {
    uint64_t now = now_ms();
    if (h.asked && now - h.asked < KEYFRAME_ASK_MS)
        return;
    h.asked = now ? now : 1;
    input_request_keyframe();
}

// Opens the first path from `path` on that works. False when none is left.
static bool open_from(int path) {
    for (; path < PATH_COUNT; path++) {
        if (open_path(path))
            return true;
        SAY("decoder_unavailable=%s\n", decoder_name(path));
    }
    close_decoder();
    return false;
}

static bool give_up(const char *reason) {
    SAY("decoder_fallback=%s from=%s reason=%s\n",
        h.path + 1 < PATH_COUNT ? decoder_name(h.path + 1) : "none", decoder_name(h.path), reason);
    if (!open_from(h.path + 1))
        return false;
    h.waiting_key = true;
    return true;
}

// Whether an error means this path cannot go on.
static bool too_many_errors(void) {
    if (h.hw_rejected)
        return true;
    if (!h.key_pending)
        return false;
    // As windows/decode_retry.h: only a whole keyframe that yields no picture counts.
    h.key_pending = false;
    int limit = h.path == PATH_SOFTWARE ? (h.proven ? 1 << 30 : 5) : h.proven ? 3 : 1;
    return ++h.failed_keys >= limit;
}

static void publish(AVFrame *frame) {
    pthread_mutex_lock(&d.lock);
    if (d.latest) {
        av_frame_free(&d.latest);
        atomic_fetch_add(&d.superseded, 1);
    }
    d.latest = frame;
    d.latest_path = h.path;
    pthread_mutex_unlock(&d.lock);
    atomic_fetch_add(&d.decoded, 1);
    wake_main();
}

// 0 on success, a reason when the path has to be left.
static const char *decode_packet(const AVPacket *packet, bool keyframe) {
    if (keyframe)
        h.key_pending = h.key_seen = true;
    int rc = avcodec_send_packet(h.context, packet);
    bool failed = rc < 0 && rc != AVERROR(EAGAIN) && rc != AVERROR_EOF;
    while (!failed) {
        AVFrame *frame = av_frame_alloc();
        if (!frame)
            return "memory";
        rc = avcodec_receive_frame(h.context, frame);
        if (rc < 0) {
            av_frame_free(&frame);
            failed = rc != AVERROR(EAGAIN) && rc != AVERROR_EOF;
            break;
        }
        // NVDEC pictures live in CUDA memory; they reach the screen through the CPU.
        if (frame->format == AV_PIX_FMT_CUDA ||
            (frame->format == AV_PIX_FMT_VAAPI && !atomic_load(&g_dmabuf))) {
            AVFrame *copy = av_frame_alloc();
            if (!copy || av_hwframe_transfer_data(copy, frame, 0) < 0 || av_frame_copy_props(copy, frame) < 0) {
                av_frame_free(&copy);
                av_frame_free(&frame);
                return "transfer";
            }
            av_frame_free(&frame);
            frame = copy;
        }
        h.proven = true;
        h.key_pending = false;
        h.failed_keys = h.silent = 0;
        atomic_store(&d.errors, 0);
        publish(frame);
    }
    if (failed) {
        atomic_fetch_add(&d.errors, 1);
        ask_keyframe();
        if (too_many_errors())
            return "decode_error";
    } else if (!h.proven) {
        // Decoders drop what comes before the parameters without a word. Only after a keyframe is
        // the silence the path's own fault.
        if (!h.key_seen)
            ask_keyframe();
        else if (++h.silent >= (h.path == PATH_SOFTWARE ? 300 : SILENT_LIMIT))
            return "no_picture";
    }
    return NULL;
}

static AVPacket *pop(void) {
    pthread_mutex_lock(&d.lock);
    while (!d.count && !d.eof && !d.quit)
        pthread_cond_wait(&d.changed, &d.lock);
    AVPacket *packet = NULL;
    if (d.count && !d.quit) {
        packet = d.queue[d.head];
        d.head = (d.head + 1) % QUEUE;
        d.count--;
        pthread_cond_broadcast(&d.changed);
    }
    pthread_mutex_unlock(&d.lock);
    return packet;
}

static void *run(void *unused) {
    (void)unused;
    AVPacket *packet;
    while ((packet = pop())) {
        if (atomic_load(&d.failed)) {
            av_packet_free(&packet);
            continue;
        }
        bool keyframe = (packet->flags & AV_PKT_FLAG_KEY) ||
                        is_keyframe_unit(d.codec, packet->data, (size_t)packet->size);
        bool alive = true;
        if (!h.context)
            alive = open_from(g_first_path);
        // The screen stopped taking DMA-BUF: a path that only speaks it has to be reopened.
        else if (h.path == PATH_V4L2 && h.with_dmabuf && !atomic_load(&g_dmabuf)) {
            alive = open_from(PATH_V4L2);
            h.waiting_key = true;
        }
        while (alive) {
            if (h.waiting_key && !keyframe) {
                ask_keyframe();
                break;
            }
            h.waiting_key = false;
            const char *reason = decode_packet(packet, keyframe);
            if (!reason)
                break;
            alive = give_up(reason);
            // A keyframe that one decoder refused is still good for the next.
            if (alive && !keyframe)
                ask_keyframe();
        }
        if (!alive) {
            atomic_store(&d.failed, true);
            SAY("player_decoder_failed=1\n");
            wake_main();
        }
        av_packet_free(&packet);
    }
    close_decoder();
    atomic_store(&d.done, true);
    wake_main();
    return NULL;
}

bool decoder_start(void) {
    d.started = !pthread_create(&d.thread, NULL, run, NULL);
    return d.started;
}

bool decoder_push(AVPacket *packet) {
    pthread_mutex_lock(&d.lock);
    while (d.count == QUEUE && !d.quit)
        pthread_cond_wait(&d.changed, &d.lock);
    bool taken = !d.quit;
    if (taken) {
        d.queue[(d.head + d.count) % QUEUE] = packet;
        d.count++;
        pthread_cond_broadcast(&d.changed);
    }
    pthread_mutex_unlock(&d.lock);
    if (!taken)
        av_packet_free(&packet);
    return taken;
}

void decoder_end(void) {
    pthread_mutex_lock(&d.lock);
    d.eof = true;
    pthread_cond_broadcast(&d.changed);
    pthread_mutex_unlock(&d.lock);
}

void decoder_stop(void) {
    pthread_mutex_lock(&d.lock);
    d.quit = true;
    pthread_cond_broadcast(&d.changed);
    pthread_mutex_unlock(&d.lock);
    if (d.started)
        pthread_join(d.thread, NULL);
    d.started = false;
    for (; d.count; d.count--, d.head = (d.head + 1) % QUEUE)
        av_packet_free(&d.queue[d.head]);
    av_frame_free(&d.latest);
    avcodec_parameters_free(&d.parameters);
}

AVFrame *decoder_take(int *path) {
    pthread_mutex_lock(&d.lock);
    AVFrame *frame = d.latest;
    d.latest = NULL;
    *path = d.latest_path;
    pthread_mutex_unlock(&d.lock);
    return frame;
}

bool decoder_done(void) {
    return atomic_load(&d.done);
}
bool decoder_failed(void) {
    return atomic_load(&d.failed);
}
int decoder_errors(void) {
    return atomic_load(&d.errors);
}
unsigned decoder_count(void) {
    return atomic_load(&d.decoded);
}
unsigned decoder_superseded(void) {
    return atomic_load(&d.superseded);
}
